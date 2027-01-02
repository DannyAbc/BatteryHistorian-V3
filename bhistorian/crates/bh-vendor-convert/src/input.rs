//! 输入装载：bugreport zip / `charge_logger.tar` / `thermal_log.tar` / 板级与主
//! bugreport 文本 / 解包目录 → 内存成员集合。
//!
//! 归档视为不可信数据：成员只驻内存、不按成员路径落盘、带 `..` 的成员名被跳过。
//! 预算只计「实际读取的目标 section 字节」（`charge_logger_a*.csv`、
//! `charge_log_*.log` / `mca_log_*.log`、`thermal_log_*.csv`、`dumpstate_board.txt`、
//! MIUI power 资产、主 bugreport 文本内流式截取的 smartpower/greezer dumpsys 段，
//! 以及嵌套 zip 内的目标成员）；无关大成员直接流式跳过，不计预算、不读入内存。
//! CSV 主 section 始终优先读取，其余目标成员在预算不足时跳过并显式登记
//! （见 [`LoadBudget`] 与 [`InputBundle::truncated`]）。
//! 单成员与原始容器仍有硬性防爆上限。tar 用自写的最小 ustar 读取器（512 字节头、
//! `0`/`5` 类型、GNU `L` 长文件名、跳过 pax `x`/`g`；不校验 checksum）；嵌套 zip 按
//! 流式局部头逐条展开、只读取目标 entry，仅在流式不支持（如数据描述符）时回退整包
//! 展开。主 bugreport 文本（可达数百 MB）整文件流式扫描、只把目标 dumpsys 段与
//! dumpstate 头行驻内存，整文件尺寸不受单成员上限约束（段字节仍受上限与预算约束）。
//! 不引入新 crate。

use std::fs::{self, File};
use std::io::Read;

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use bh_vendor::sha256_hex;

use crate::error::ConvertError;

/// bugreport 内的厂商私有产物名。
pub const TAR_MEMBER: &str = "charge_logger.tar";
/// 热日志 tar（内含 `thermal_log_YYYY_MM_DD.csv`）。
pub const THERMAL_TAR_MEMBER: &str = "thermal_log.tar";
/// 板级日志文本（THERMAL DUMP LOG 时序＋Charger 电源快照段）。
pub const BOARD_MEMBER: &str = "dumpstate_board.txt";
/// 主 bugreport 文本内截取的 dumpsys 段成员名后缀（`<txt 名>/smartpower` 等）。
pub const SMARTPOWER_SECTION: &str = "smartpower";
pub const GREEZER_SECTION: &str = "greezer";
pub const DUMPSTATE_HEADER_SECTION: &str = "dumpstate-header";
/// 单个成员硬上限（字节，防爆保护，与 section 预算无关）。
pub const MAX_MEMBER_BYTES: u64 = 512 * 1024 * 1024;
/// 目标 section 读取总预算默认值（字节）；CLI `--max-uncompressed-mb` 可调。
pub const DEFAULT_MAX_SECTION_BYTES: u64 = 8192 * 1024 * 1024;
/// 原始 tar / zip 内 tar 容器硬上限（先流式筛选有效成员，再应用 section 预算）。
pub const MAX_CONTAINER_BYTES: u64 = 512 * 1024 * 1024;
/// CLI `--max-uncompressed-mb` 的取值上限（MiB），与 bhistorian 主 CLI 一致。
pub const MAX_UNCOMPRESSED_MB_CEILING: u64 = 8192;

const BLOCK: usize = 512;

/// 装载预算。`max_section_bytes` 是软预算：只统计实际读取的目标 section 字节，
/// CSV 主 section（`charge_logger_a*.csv`）始终读取，其余目标成员在预算不足时
/// 跳过并登记到 [`InputBundle::truncated`]；超预算不拒绝装载。
/// `max_member_bytes` / `max_container_bytes` 是硬性防爆上限，超过即报错（退出码 2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadBudget {
    /// 目标 section 读取总预算（字节）。
    pub max_section_bytes: u64,
    /// 单成员硬上限（字节）。
    pub max_member_bytes: u64,
    /// 原始容器硬上限（字节）。
    pub max_container_bytes: u64,
}

impl Default for LoadBudget {
    fn default() -> Self {
        Self {
            max_section_bytes: DEFAULT_MAX_SECTION_BYTES,
            max_member_bytes: MAX_MEMBER_BYTES,
            max_container_bytes: MAX_CONTAINER_BYTES,
        }
    }
}

impl LoadBudget {
    /// CLI `--max-uncompressed-mb <N>`：只调整目标 section 总预算，防爆硬上限不变。
    pub fn from_uncompressed_mb(mb: u64) -> Self {
        Self {
            max_section_bytes: mb * 1024 * 1024,
            ..Self::default()
        }
    }
}

/// 因 section 预算不足被跳过的目标成员（显式截断登记，进报告）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TruncatedMember {
    pub name: String,
    pub declared_bytes: u64,
}

/// 装载过程中的预算记账。
struct Loader {
    budget: LoadBudget,
    /// 实际读取的目标 section 字节（含之后可能被去重丢弃的成员）。
    read: u64,
    truncated: Vec<TruncatedMember>,
}

impl Loader {
    fn new(budget: LoadBudget) -> Self {
        Self {
            budget,
            read: 0,
            truncated: Vec::new(),
        }
    }

    /// CSV 主 section：SOH / 满充 / 设计容量 / 循环次数等汇总统计的来源，始终优先读取。
    fn is_primary_csv(name: &str) -> bool {
        let base = name.rsplit('/').next().unwrap_or(name);
        base.starts_with("charge_logger_a") && base.ends_with(".csv")
    }

    fn wants(&self, name: &str, size: u64) -> bool {
        Self::is_primary_csv(name)
            || size <= self.budget.max_section_bytes.saturating_sub(self.read)
    }

    fn skip_budget<R: Read>(
        &mut self,
        reader: &mut R,
        name: &str,
        size: u64,
    ) -> Result<(), ConvertError> {
        skip_exact(reader, size)?;
        self.truncated.push(TruncatedMember {
            name: name.to_string(),
            declared_bytes: size,
        });
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// bugreport zip（读取其中的厂商 tar、板级文本与主文本目标段）。
    BugreportZip,
    /// 单独的 `charge_logger.tar`。
    ChargeLoggerTar,
    /// 单独的 `thermal_log.tar`。
    ThermalLogTar,
    /// 单独的板级文本 `dumpstate_board.txt`。
    BoardText,
    /// 单独的主 bugreport 文本（只截取目标 dumpsys 段）。
    BugreportText,
    /// 已解包的目录布局（`charge_logger_a*.csv`、`charge_log/`、`mca_log/` 等）。
    Directory,
}

impl InputKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            InputKind::BugreportZip => "bugreport_zip",
            InputKind::ChargeLoggerTar => "charge_logger_tar",
            InputKind::ThermalLogTar => "thermal_log_tar",
            InputKind::BoardText => "board_text",
            InputKind::BugreportText => "bugreport_text",
            InputKind::Directory => "directory",
        }
    }
}

/// 一个内存成员。
#[derive(Debug, Clone)]
pub struct SourceFile {
    /// 规范化成员路径：去掉前导 `./`，`/` 分隔。
    pub name: String,
    pub bytes: Vec<u8>,
}

impl SourceFile {
    pub fn basename(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }
}

/// 已装载的输入。
#[derive(Debug, Clone)]
pub struct InputBundle {
    pub kind: InputKind,
    /// 展示用标签（输入路径的文件名或目录名）。
    pub label: String,
    /// 按成员名排序，无重名。
    pub files: Vec<SourceFile>,
    /// 实际装载（去重后）的目标 section 字节合计。
    pub total_bytes: u64,
    /// 内容身份：按成员名排序后对「成员名 + 长度 + 字节」串联取 SHA-256，
    /// 与归档元数据（mtime/uid）无关。
    pub sha256: String,
    /// 本次装载使用的预算。
    pub budget: LoadBudget,
    /// 因预算不足被跳过的目标成员（截断声明）。
    pub truncated: Vec<TruncatedMember>,
}

impl InputBundle {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// 目标 section 读取字节是否超过预算（CSV 优先读取可能导致超出；不视为错误）。
    pub fn over_budget(&self) -> bool {
        self.total_bytes > self.budget.max_section_bytes
    }

    /// 目录内给定目录下的文件（成员名以 `<dir>/` 开头），保持排序。
    pub fn files_under<'a>(&'a self, dir: &'a str) -> impl Iterator<Item = &'a SourceFile> {
        let prefix = format!("{dir}/");
        self.files.iter().filter(move |f| {
            f.name.starts_with(&prefix) || f.name.split('/').any(|part| part == dir)
        })
    }
}

/// 装载输入路径（zip / tar / 目录），使用默认预算。
pub fn load_input(path: &Path) -> Result<InputBundle, ConvertError> {
    load_input_with_budget(path, LoadBudget::default())
}

/// 装载输入路径（zip / tar / 目录），使用给定预算。
pub fn load_input_with_budget(
    path: &Path,
    budget: LoadBudget,
) -> Result<InputBundle, ConvertError> {
    if !path.exists() {
        return Err(ConvertError::usage(format!(
            "输入不存在: {}",
            path.display()
        )));
    }
    let label = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    if path.is_dir() {
        return load_directory(path, &label, budget);
    }
    let mut head = [0u8; 4];
    let mut file = File::open(path)?;
    let n = file.read(&mut head)?;
    if n == 0 {
        return Ok(empty_bundle(InputKind::ChargeLoggerTar, &label, budget));
    }
    if &head == b"PK\x03\x04" {
        return load_zip(path, &label, budget);
    }
    if path.extension().is_some_and(|e| *e == *"txt") {
        let base = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if base == BOARD_MEMBER {
            let mut loader = Loader::new(budget);
            let mut files = Vec::new();
            append_board_file(path, &mut files, &mut loader)?;
            return finish(InputKind::BoardText, &label, files, loader);
        }
        if is_bugreport_text_name(&base) {
            let mut loader = Loader::new(budget);
            let mut files = Vec::new();
            let file = File::open(path)?;
            scan_bugreport_text(
                std::io::BufReader::new(file),
                &base,
                &mut files,
                &mut loader,
            )?;
            return finish(InputKind::BugreportText, &label, files, loader);
        }
    }
    if n < 4 || head == [0u8; 4] || path.extension().is_some_and(|e| *e == *"tar") {
        let kind = if label == THERMAL_TAR_MEMBER {
            InputKind::ThermalLogTar
        } else {
            InputKind::ChargeLoggerTar
        };
        return load_tar_file(path, kind, &label, budget);
    }
    Err(ConvertError::usage(format!(
        "无法识别的输入 {}: 支持 bugreport zip、{TAR_MEMBER} 或解包目录",
        path.display()
    )))
}

fn read_capped(path: &Path, limit: u64) -> Result<Vec<u8>, ConvertError> {
    let len = fs::metadata(path)?.len();
    if len > limit {
        return Err(ConvertError::usage(format!(
            "输入超过上限: {len} 字节 > {limit}（{}）",
            path.display()
        )));
    }
    let mut buf = Vec::with_capacity(len as usize);
    File::open(path)?.read_to_end(&mut buf)?;
    if buf.len() as u64 > limit {
        return Err(ConvertError::usage(format!(
            "读取中输入超过大小上限 {limit}"
        )));
    }
    Ok(buf)
}

fn is_miui_power_asset(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    let lower = normalized.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    (lower.contains("fs/data/miuilog/power/battery-stats/") && base.ends_with(".xm"))
        || (base.starts_with("power_log_") && base.ends_with(".log"))
        || (lower.contains("powerinsight")
            && matches!(base.rsplit('.').next(), Some("log" | "txt" | "json" | "db")))
}

pub fn is_miui_power_asset_name(name: &str) -> bool {
    is_miui_power_asset(name)
}

fn is_vendor_payload(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    (base.starts_with("charge_logger_a") && base.ends_with(".csv"))
        || ((base.starts_with("charge_log_") || base.starts_with("mca_log_"))
            && base.ends_with(".log"))
        || (base.starts_with("thermal_log_") && base.ends_with(".csv"))
        || base == BOARD_MEMBER
        || is_miui_power_asset(name)
}

/// 主 bugreport 文本成员名（`bugreport-<device>-<build>-<ts>.txt`）。
fn is_bugreport_text_name(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.starts_with("bugreport-") && base.ends_with(".txt")
}

/// 流式扫描主 bugreport 文本：只截取 dumpstate 头行与 smartpower/greezer 两个
/// dumpsys 段（段止于各自的 duration 行或下一个 `DUMP OF SERVICE` 头）。
/// 整文件不落内存；截取的段按目标成员计预算与单成员硬上限。
fn scan_bugreport_text<R: std::io::BufRead>(
    reader: R,
    txt_name: &str,
    out: &mut Vec<SourceFile>,
    loader: &mut Loader,
) -> Result<(), ConvertError> {
    let mut header: Option<String> = None;
    let mut current: Option<(&'static str, Vec<u8>)> = None;
    let finish_section = |current: &mut Option<(&'static str, Vec<u8>)>,
                              out: &mut Vec<SourceFile>,
                              loader: &mut Loader|
     -> Result<(), ConvertError> {
        if let Some((kind, bytes)) = current.take() {
            let name = format!("{txt_name}/{kind}");
            let size = bytes.len() as u64;
            if size > loader.budget.max_member_bytes {
                return Err(ConvertError::usage(format!(
                    "主文本段 {name} 大小 {size} 超过上限 {}",
                    loader.budget.max_member_bytes
                )));
            }
            if loader.wants(&name, size) {
                loader.read += size;
                out.push(SourceFile { name, bytes });
            } else {
                loader.truncated.push(TruncatedMember {
                    name,
                    declared_bytes: size,
                });
            }
        }
        Ok(())
    };
    let mut reader = reader;
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        // 主文本可能含二进制字节：与 decoders::text 同一 lossy 策略。
        let raw = String::from_utf8_lossy(&buf);
        let l = raw.trim_end_matches(['\r', '\n']);
        if header.is_none() && l.starts_with("== dumpstate: ") {
            header = Some(l.to_string());
        }
        if let Some((kind, buf)) = current.as_mut() {
            let next_service = l.starts_with("DUMP OF SERVICE ");
            let duration_end = l.starts_with("---------")
                && l.contains(&format!("was the duration of dumpsys {kind},"));
            if next_service || duration_end {
                if duration_end {
                    buf.extend_from_slice(l.as_bytes());
                    buf.push(b'\n');
                }
                finish_section(&mut current, out, loader)?;
                if next_service {
                    // 下一段不是目标段时直接跳过；目标段在下方统一开启。
                }
            } else {
                if buf.len() as u64 > loader.budget.max_member_bytes {
                    return Err(ConvertError::usage(format!(
                        "主文本段 {txt_name}/{kind} 超过上限 {}",
                        loader.budget.max_member_bytes
                    )));
                }
                buf.extend_from_slice(l.as_bytes());
                buf.push(b'\n');
                continue;
            }
        }
        if l == "DUMP OF SERVICE smartpower:" {
            current = Some((SMARTPOWER_SECTION, format!("{l}\n").into_bytes()));
        } else if l == "DUMP OF SERVICE greezer:" {
            current = Some((GREEZER_SECTION, format!("{l}\n").into_bytes()));
        }
    }
    finish_section(&mut current, out, loader)?;
    if let Some(h) = header {
        let name = format!("{txt_name}/{DUMPSTATE_HEADER_SECTION}");
        let bytes = format!("{h}\n").into_bytes();
        let size = bytes.len() as u64;
        if loader.wants(&name, size) {
            loader.read += size;
            out.push(SourceFile { name, bytes });
        } else {
            loader.truncated.push(TruncatedMember {
                name,
                declared_bytes: size,
            });
        }
    }
    Ok(())
}

/// 按中央目录展开 zip 内目标成员（顶层 bugreport zip 与嵌套 zip 回退路径共用）。
fn append_zip_payload<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    prefix: &str,
    out: &mut Vec<SourceFile>,
    loader: &mut Loader,
) -> Result<(), ConvertError> {
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|e| ConvertError::usage(format!("zip 目录项读取失败: {e}")))?;
        // 板级文本由 load_zip/load_directory 显式读取（保持成员名不带前缀），这里跳过避免重复。
        let base = entry.name().rsplit(['/', '\\']).next().unwrap_or(entry.name());
        if entry.is_dir() || base == BOARD_MEMBER || !is_vendor_payload(entry.name()) {
            continue;
        }
        let Some(name) = normalize_name(entry.name()) else {
            continue;
        };
        let full = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let size = entry.size();
        if size > loader.budget.max_member_bytes {
            return Err(ConvertError::usage(format!(
                "zip 成员 {} 大小 {size} 超过上限 {}",
                entry.name(),
                loader.budget.max_member_bytes
            )));
        }
        if !loader.wants(&full, size) {
            loader.truncated.push(TruncatedMember {
                name: full,
                declared_bytes: size,
            });
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .take(loader.budget.max_member_bytes + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > loader.budget.max_member_bytes {
            return Err(ConvertError::usage("zip 成员读取超过大小上限".to_string()));
        }
        loader.read += bytes.len() as u64;
        out.push(SourceFile { name: full, bytes });
    }
    Ok(())
}

/// 读取板级文本成员（整文件驻内存，受单成员硬上限与 section 预算约束）。
fn append_board_file(
    path: &Path,
    out: &mut Vec<SourceFile>,
    loader: &mut Loader,
) -> Result<(), ConvertError> {
    let size = fs::metadata(path)?.len();
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| BOARD_MEMBER.to_string());
    if !loader.wants(&name, size) {
        loader.truncated.push(TruncatedMember {
            name,
            declared_bytes: size,
        });
        return Ok(());
    }
    let bytes = read_capped(path, loader.budget.max_member_bytes)?;
    loader.read += bytes.len() as u64;
    out.push(SourceFile { name, bytes });
    Ok(())
}

fn load_zip(path: &Path, label: &str, budget: LoadBudget) -> Result<InputBundle, ConvertError> {
    let mut loader = Loader::new(budget);
    let file = File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| ConvertError::usage(format!("zip 打开失败: {e}")))?;
    let mut tar_hits: Vec<(String, u64)> = Vec::new();
    let mut board_hits: Vec<(String, u64)> = Vec::new();
    let mut text_hits: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let zf = archive
            .by_index(i)
            .map_err(|e| ConvertError::usage(format!("zip 目录项读取失败: {e}")))?;
        if zf.is_dir() {
            continue;
        }
        let name = zf.name().to_string();
        let base = name.rsplit(['/', '\\']).next().unwrap_or(&name);
        if base == TAR_MEMBER || base == THERMAL_TAR_MEMBER {
            tar_hits.push((name, zf.size()));
        } else if base == BOARD_MEMBER {
            board_hits.push((name, zf.size()));
        } else if is_bugreport_text_name(base) {
            text_hits.push(name);
        }
    }
    tar_hits.sort();
    board_hits.sort();
    text_hits.sort();
    let mut files = Vec::new();
    let has_tar = !tar_hits.is_empty();
    for (name, size) in tar_hits {
        if size > loader.budget.max_container_bytes {
            return Err(ConvertError::usage(format!(
                "zip 成员 {name} 声明大小 {size} 超过容器上限 {}",
                loader.budget.max_container_bytes
            )));
        }
        let parsed = {
            let zf = archive
                .by_name(&name)
                .map_err(|e| ConvertError::usage(format!("zip 成员 {name} 读取失败: {e}")))?;
            parse_tar_reader(zf, true, &mut loader)?
        };
        files.extend(finish_tar_payload(parsed, &mut loader)?);
    }
    if let Some((name, size)) = board_hits.into_iter().next() {
        if size > loader.budget.max_member_bytes {
            return Err(ConvertError::usage(format!(
                "zip 成员 {name} 大小 {size} 超过上限 {}",
                loader.budget.max_member_bytes
            )));
        }
        if loader.wants(&name, size) {
            let zf = archive
                .by_name(&name)
                .map_err(|e| ConvertError::usage(format!("zip 成员 {name} 读取失败: {e}")))?;
            let mut bytes = Vec::new();
            zf.take(loader.budget.max_member_bytes + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > loader.budget.max_member_bytes {
                return Err(ConvertError::usage("zip 成员读取超过大小上限".to_string()));
            }
            loader.read += bytes.len() as u64;
            files.push(SourceFile { name, bytes });
        } else {
            loader.truncated.push(TruncatedMember {
                name,
                declared_bytes: size,
            });
        }
    }
    if let Some(name) = text_hits.into_iter().next() {
        let zf = archive
            .by_name(&name)
            .map_err(|e| ConvertError::usage(format!("zip 成员 {name} 读取失败: {e}")))?;
        scan_bugreport_text(std::io::BufReader::new(zf), &name, &mut files, &mut loader)?;
    }
    let prefix = if has_tar { "bugreport" } else { "" };
    append_zip_payload(&mut archive, prefix, &mut files, &mut loader)?;
    finish(InputKind::BugreportZip, label, files, loader)
}

/// 把 `--extra` 输入装载的成员并入主输入（重名保留先出现者；预算沿用主输入）。
pub fn merge_bundles(
    primary: InputBundle,
    extras: Vec<InputBundle>,
) -> Result<InputBundle, ConvertError> {
    let mut files = primary.files;
    let mut truncated = primary.truncated;
    let mut read = primary.total_bytes;
    for e in extras {
        files.extend(e.files);
        truncated.extend(e.truncated);
        read += e.total_bytes;
    }
    let loader = Loader {
        budget: primary.budget,
        read,
        truncated,
    };
    finish(primary.kind, &primary.label, files, loader)
}

fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>, ConvertError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ConvertError::usage(format!("目录读取失败 {}: {e}", dir.display())))?
        .into_iter()
        .map(|e| e.path())
        .collect();
    entries.sort();
    Ok(entries)
}

fn collect_miui_assets(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<SourceFile>,
    loader: &mut Loader,
) -> Result<(), ConvertError> {
    if depth > 16 {
        return Ok(());
    }
    for path in sorted_entries(dir)? {
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            collect_miui_assets(root, &path, depth + 1, out, loader)?;
            continue;
        }
        if !metadata.is_file() {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .map_err(|e| ConvertError::usage(format!("目录成员路径归一化失败: {e}")))?
            .to_string_lossy()
            .replace('\\', "/");
        if is_miui_power_asset(&relative) {
            let size = metadata.len();
            if loader.wants(&relative, size) {
                let bytes = read_capped(&path, loader.budget.max_member_bytes)?;
                loader.read += bytes.len() as u64;
                out.push(SourceFile {
                    name: relative,
                    bytes,
                });
            } else {
                loader.truncated.push(TruncatedMember {
                    name: relative,
                    declared_bytes: size,
                });
            }
        }
    }
    Ok(())
}

/// 目录内的板级/热日志/主文本资产（与 charge_logger 布局并存）。
fn collect_board_thermal_assets(
    dir: &Path,
    out: &mut Vec<SourceFile>,
    loader: &mut Loader,
) -> Result<(), ConvertError> {
    for p in sorted_entries(dir)? {
        if !p.is_file() {
            continue;
        }
        let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if name == THERMAL_TAR_MEMBER {
            let size = fs::metadata(&p)?.len();
            if size > loader.budget.max_container_bytes {
                return Err(ConvertError::usage(format!(
                    "成员 {name} 声明大小 {size} 超过容器上限 {}",
                    loader.budget.max_container_bytes
                )));
            }
            let parsed = parse_tar_reader(File::open(&p)?, true, loader)?;
            out.extend(finish_tar_payload(parsed, loader)?);
        } else if name == BOARD_MEMBER {
            append_board_file(&p, out, loader)?;
        } else if name.starts_with("thermal_log_") && name.ends_with(".csv") {
            let size = fs::metadata(&p)?.len();
            if loader.wants(&name, size) {
                let bytes = read_capped(&p, loader.budget.max_member_bytes)?;
                loader.read += bytes.len() as u64;
                out.push(SourceFile { name, bytes });
            } else {
                loader.truncated.push(TruncatedMember {
                    name,
                    declared_bytes: size,
                });
            }
        } else if is_bugreport_text_name(&name) {
            let file = File::open(&p)?;
            scan_bugreport_text(std::io::BufReader::new(file), &name, out, loader)?;
        }
    }
    Ok(())
}

fn load_directory(
    dir: &Path,
    label: &str,
    budget: LoadBudget,
) -> Result<InputBundle, ConvertError> {
    let mut loader = Loader::new(budget);
    let mut tar: Option<PathBuf> = None;
    let mut csv: Vec<PathBuf> = Vec::new();
    for p in sorted_entries(dir)? {
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
        match name.as_deref() {
            Some(TAR_MEMBER) => tar = Some(p),
            Some(n) if n.starts_with("charge_logger_a") && n.ends_with(".csv") => csv.push(p),
            _ => {}
        }
    }
    if let Some(tar) = tar {
        let (mut files, mut loader) = parse_tar_file(&tar, budget)?;
        collect_miui_assets(dir, dir, 0, &mut files, &mut loader)?;
        collect_board_thermal_assets(dir, &mut files, &mut loader)?;
        return finish(InputKind::ChargeLoggerTar, label, files, loader);
    }
    let mut files = Vec::new();
    if !csv.is_empty() {
        for p in csv {
            let bytes = read_capped(&p, loader.budget.max_member_bytes)?;
            loader.read += bytes.len() as u64;
            files.push(SourceFile {
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                bytes,
            });
        }
        for sub in ["charge_log", "mca_log"] {
            let subdir = dir.join(sub);
            if !subdir.is_dir() {
                continue;
            }
            for p in sorted_entries(&subdir)? {
                let fname = p.file_name().map(|n| n.to_string_lossy().into_owned());
                if p.is_file()
                    && fname
                        .as_deref()
                        .is_some_and(|n| n.starts_with(&format!("{sub}_")) && n.ends_with(".log"))
                {
                    let name = format!("{sub}/{}", fname.unwrap_or_default());
                    let size = fs::metadata(&p)?.len();
                    if loader.wants(&name, size) {
                        let bytes = read_capped(&p, loader.budget.max_member_bytes)?;
                        loader.read += bytes.len() as u64;
                        files.push(SourceFile { name, bytes });
                    } else {
                        loader.truncated.push(TruncatedMember {
                            name,
                            declared_bytes: size,
                        });
                    }
                }
            }
        }
    }
    collect_miui_assets(dir, dir, 0, &mut files, &mut loader)?;
    collect_board_thermal_assets(dir, &mut files, &mut loader)?;
    finish(InputKind::Directory, label, files, loader)
}

fn empty_bundle(kind: InputKind, label: &str, budget: LoadBudget) -> InputBundle {
    InputBundle {
        kind,
        label: label.to_string(),
        files: Vec::new(),
        total_bytes: 0,
        sha256: sha256_hex(&[]),
        budget,
        truncated: Vec::new(),
    }
}

fn finish(
    kind: InputKind,
    label: &str,
    mut files: Vec<SourceFile>,
    loader: Loader,
) -> Result<InputBundle, ConvertError> {
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files.dedup_by(|a, b| a.name == b.name);
    let mut total: u64 = 0;
    let mut hasher = Sha256::new();
    for f in &files {
        if f.bytes.len() as u64 > loader.budget.max_member_bytes {
            return Err(ConvertError::usage(format!(
                "成员 {} 大小 {} 超过上限 {}",
                f.name,
                f.bytes.len(),
                loader.budget.max_member_bytes
            )));
        }
        total += f.bytes.len() as u64;
        hasher.update(f.name.as_bytes());
        hasher.update([0]);
        hasher.update((f.bytes.len() as u64).to_be_bytes());
        hasher.update(&f.bytes);
    }
    // section 预算是软预算：超预算不拒绝装载（CSV 优先读取），截断与超预算在报告中显式声明。
    Ok(InputBundle {
        kind,
        label: label.to_string(),
        files,
        total_bytes: total,
        sha256: format!("{:x}", hasher.finalize()),
        budget: loader.budget,
        truncated: loader.truncated,
    })
}

fn parse_tar_file(path: &Path, budget: LoadBudget) -> Result<(Vec<SourceFile>, Loader), ConvertError> {
    let mut loader = Loader::new(budget);
    let parsed = parse_tar_reader(File::open(path)?, true, &mut loader)?;
    let files = finish_tar_payload(parsed, &mut loader)?;
    Ok((files, loader))
}

fn load_tar_file(
    path: &Path,
    kind: InputKind,
    label: &str,
    budget: LoadBudget,
) -> Result<InputBundle, ConvertError> {
    let (files, loader) = parse_tar_file(path, budget)?;
    finish(kind, label, files, loader)
}

fn finish_tar_payload(
    parsed: Vec<SourceFile>,
    loader: &mut Loader,
) -> Result<Vec<SourceFile>, ConvertError> {
    let mut files = Vec::new();
    for file in parsed {
        if file.bytes.starts_with(b"PK\x03\x04") {
            if let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(&file.bytes)) {
                append_zip_payload(&mut archive, &file.name, &mut files, loader)?;
            }
        } else {
            files.push(file);
        }
    }
    Ok(files)
}

/// 由 tar 字节构建输入（成员已在内存中），使用默认预算。
pub fn bundle_from_tar(
    bytes: &[u8],
    kind: InputKind,
    label: &str,
) -> Result<InputBundle, ConvertError> {
    bundle_from_tar_with_budget(bytes, kind, label, LoadBudget::default())
}

/// 由 tar 字节构建输入（成员已在内存中），使用给定预算。
pub fn bundle_from_tar_with_budget(
    bytes: &[u8],
    kind: InputKind,
    label: &str,
    budget: LoadBudget,
) -> Result<InputBundle, ConvertError> {
    let mut loader = Loader::new(budget);
    let parsed = parse_tar_reader(std::io::Cursor::new(bytes), true, &mut loader)?;
    let files = finish_tar_payload(parsed, &mut loader)?;
    finish(kind, label, files, loader)
}

fn bad_archive(msg: &str) -> ConvertError {
    ConvertError::usage(format!("tar 归档无效: {msg}"))
}

fn field_str(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn octal(field: &[u8]) -> Result<u64, ConvertError> {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        return Err(bad_archive("不支持 base-256 数值字段"));
    }
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    let s = std::str::from_utf8(&field[..end]).map_err(|_| bad_archive("数值字段非 UTF-8"))?;
    let s = s.trim_matches(|c: char| c == ' ');
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).map_err(|_| bad_archive("数值字段非八进制"))
}

/// 成员路径规范化：去掉前导 `./` 与空段；含 `..`、反斜杠或控制字符的路径被拒绝。
pub(crate) fn normalize_name(raw: &str) -> Option<String> {
    if raw.chars().any(|c| c == '\\' || c.is_control()) {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn skip_exact<R: Read>(reader: &mut R, len: u64) -> Result<(), ConvertError> {
    let copied = std::io::copy(&mut reader.take(len), &mut std::io::sink())?;
    if copied != len {
        return Err(bad_archive("成员数据截断"));
    }
    Ok(())
}

fn read_payload<R: Read>(reader: &mut R, len: u64, limit: u64) -> Result<Vec<u8>, ConvertError> {
    if len > limit {
        return Err(ConvertError::usage(format!(
            "成员大小 {len} 超过上限 {limit}"
        )));
    }
    let mut bytes = Vec::with_capacity(len.min(1024 * 1024) as usize);
    reader.take(len).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != len {
        return Err(bad_archive("成员数据截断"));
    }
    Ok(bytes)
}

/// 流式读取时记录已消费字节，供不支持的 zip 布局回退整包展开。
struct RecordingTake<R: Read> {
    inner: R,
    spool: Vec<u8>,
}

impl<R: Read> Read for RecordingTake<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.spool.extend_from_slice(&buf[..n]);
        Ok(n)
    }
}

/// 流式展开 tar 内的嵌套 zip：按局部头逐条读取，只把目标 entry 读入内存，
/// 非目标 entry 直接跳过压缩字节（不解压、不计预算）。遇到流式不支持的布局
/// （如数据描述符）时，用已记录字节加剩余字节回退到中央目录展开。
/// 调用前已保证 `size <= max_member_bytes`；`magic` 是已读出的前缀字节。
fn expand_nested_zip<R: Read>(
    reader: &mut R,
    zip_name: &str,
    size: u64,
    magic: Vec<u8>,
    out: &mut Vec<SourceFile>,
    loader: &mut Loader,
) -> Result<(), ConvertError> {
    let prefix_len = magic.len() as u64;
    // 局部头魔数已作为探测前缀读出，回放给流式读取器。
    let mut stream = RecordingTake {
        inner: std::io::Cursor::new(magic).chain(reader.take(size - prefix_len)),
        spool: Vec::new(),
    };
    let mut fallback = false;
    loop {
        match zip::read::read_zipfile_from_stream(&mut stream) {
            Ok(None) => break,
            Ok(Some(mut entry)) => {
                let raw = entry.name().to_string();
                let declared = entry.size();
                let wanted = !entry.is_dir() && is_vendor_payload(&raw);
                let Some(norm) = normalize_name(&raw) else {
                    continue;
                };
                let name = format!("{zip_name}/{norm}");
                if !wanted {
                    continue;
                }
                if declared > loader.budget.max_member_bytes {
                    return Err(ConvertError::usage(format!(
                        "zip 成员 {name} 大小 {declared} 超过上限 {}",
                        loader.budget.max_member_bytes
                    )));
                }
                if !loader.wants(&name, declared) {
                    loader.truncated.push(TruncatedMember {
                        name,
                        declared_bytes: declared,
                    });
                    continue;
                }
                let mut bytes = Vec::new();
                entry
                    .by_ref()
                    .take(loader.budget.max_member_bytes + 1)
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 > loader.budget.max_member_bytes {
                    return Err(ConvertError::usage("zip 成员读取超过大小上限".to_string()));
                }
                loader.read += bytes.len() as u64;
                out.push(SourceFile { name, bytes });
            }
            // 流式 zip 可能没有中央目录：Take 耗尽即正常结束。
            Err(zip::result::ZipError::Io(e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break
            }
            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                fallback = true;
                break;
            }
            Err(e) => {
                return Err(ConvertError::usage(format!(
                    "嵌套 zip {zip_name} 流式读取失败: {e}"
                )))
            }
        }
    }
    if fallback {
        let mut rest = Vec::new();
        stream.inner.read_to_end(&mut rest)?;
        stream.spool.extend_from_slice(&rest);
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(stream.spool))
            .map_err(|e| ConvertError::usage(format!("嵌套 zip {zip_name} 展开失败: {e}")))?;
        append_zip_payload(&mut archive, zip_name, out, loader)?;
    } else {
        let consumed = stream.spool.len() as u64;
        stream.spool = Vec::new();
        skip_exact(&mut stream.inner, size - consumed)?;
    }
    Ok(())
}

/// 最小流式 tar 读取器：只取普通文件成员；目录、pax 头与其它类型跳过。
/// 非目标成员与超预算的非 CSV 目标成员直接跳过，不读入内存、不计 section 预算。
fn parse_tar_reader<R: Read>(
    mut reader: R,
    vendor_only: bool,
    loader: &mut Loader,
) -> Result<Vec<SourceFile>, ConvertError> {
    let mut files = Vec::new();
    let mut long_name: Option<String> = None;
    let mut first = true;
    loop {
        let mut hdr = [0u8; BLOCK];
        let count = reader.read(&mut hdr)?;
        if count == 0 {
            break;
        }
        if count < BLOCK {
            reader
                .read_exact(&mut hdr[count..])
                .map_err(|_| bad_archive("成员头截断"))?;
        }
        if hdr.iter().all(|&b| b == 0) {
            break;
        }
        if first {
            if hdr[257..262] != *b"ustar" {
                return Err(bad_archive("缺少 ustar 魔数"));
            }
            first = false;
        }
        let size = octal(&hdr[124..136])?;
        let typeflag = hdr[156];
        let mut name = field_str(&hdr[0..100]);
        let prefix = field_str(&hdr[345..500]);
        if !prefix.is_empty() {
            name = format!("{prefix}/{name}");
        }
        let padded = size
            .checked_add(BLOCK as u64 - 1)
            .map(|value| value / BLOCK as u64 * BLOCK as u64)
            .ok_or_else(|| bad_archive("成员长度溢出"))?;
        let skip_data = padded - size;
        match typeflag {
            b'5' | b'x' | b'g' => skip_exact(&mut reader, size)?,
            b'L' => {
                let data = read_payload(&mut reader, size, 64 * 1024)?;
                long_name = Some(
                    String::from_utf8_lossy(&data)
                        .trim_end_matches('\0')
                        .to_string(),
                );
            }
            b'0' | 0 => {
                let raw = long_name.take().unwrap_or(name);
                let normalized = normalize_name(&raw);
                let wanted = normalized
                    .as_deref()
                    .is_some_and(|name| !vendor_only || is_vendor_payload(name));
                if wanted {
                    let name = normalized.expect("wanted 成员名已规范化");
                    if loader.wants(&name, size) {
                        let bytes = read_payload(&mut reader, size, loader.budget.max_member_bytes)?;
                        loader.read += bytes.len() as u64;
                        files.push(SourceFile { name, bytes });
                    } else {
                        loader.skip_budget(&mut reader, &name, size)?;
                    }
                } else if vendor_only
                    && normalized
                        .as_deref()
                        .is_some_and(|name| name.ends_with(".zip"))
                {
                    let zip_name = normalized.expect("zip name was normalized");
                    let prefix_len = size.min(4);
                    let magic = read_payload(&mut reader, prefix_len, 4)?;
                    if magic.starts_with(b"PK\x03\x04") {
                        if size > loader.budget.max_member_bytes {
                            return Err(ConvertError::usage(format!(
                                "成员大小 {size} 超过上限 {}",
                                loader.budget.max_member_bytes
                            )));
                        }
                        expand_nested_zip(
                            &mut reader,
                            &zip_name,
                            size,
                            magic,
                            &mut files,
                            loader,
                        )?;
                    } else {
                        skip_exact(&mut reader, size - prefix_len)?;
                    }
                } else {
                    skip_exact(&mut reader, size)?;
                }
            }
            _ => skip_exact(&mut reader, size)?,
        }
        skip_exact(&mut reader, skip_data)?;
    }
    Ok(files)
}

#[cfg(test)]
fn parse_tar_impl(bytes: &[u8], vendor_only: bool) -> Result<Vec<SourceFile>, ConvertError> {
    parse_tar_reader(
        std::io::Cursor::new(bytes),
        vendor_only,
        &mut Loader::new(LoadBudget::default()),
    )
}

#[cfg(test)]
pub(crate) mod test_support {
    //! 测试用：手写 512 字节 ustar 头（checksum 留空格，读取器不校验）。

    fn octal_field(len: usize, v: u64) -> Vec<u8> {
        let s = format!("{v:o}");
        let mut f = vec![b'0'; len];
        let start = len - 1 - s.len();
        f[start..len - 1].copy_from_slice(s.as_bytes());
        f[len - 1] = 0;
        f
    }

    /// 构造一个成员（头 + 数据 + 补齐）。`name` ≤ 100 字节。
    pub(crate) fn tar_member(name: &str, typeflag: u8, data: &[u8]) -> Vec<u8> {
        let mut h = vec![0u8; 512];
        h[0..name.len()].copy_from_slice(name.as_bytes());
        h[100..108].copy_from_slice(b"0000644\0");
        h[108..116].copy_from_slice(b"0000000\0");
        h[116..124].copy_from_slice(b"0000000\0");
        h[124..136].copy_from_slice(&octal_field(12, data.len() as u64));
        h[136..148].copy_from_slice(&octal_field(12, 0));
        h[148..156].copy_from_slice(b"        ");
        h[156] = typeflag;
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        let mut out = h;
        out.extend_from_slice(data);
        let pad = (512 - data.len() % 512) % 512;
        out.extend(std::iter::repeat_n(0, pad));
        out
    }

    /// 两个零块结尾。
    pub(crate) fn tar_end() -> Vec<u8> {
        vec![0u8; 1024]
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{tar_end, tar_member};
    use super::*;

    fn parse(members: &[Vec<u8>]) -> Result<Vec<SourceFile>, ConvertError> {
        let mut bytes = Vec::new();
        for m in members {
            bytes.extend_from_slice(m);
        }
        bytes.extend(tar_end());
        parse_tar_impl(&bytes, false)
    }

    fn names(files: &[SourceFile]) -> Vec<&str> {
        files.iter().map(|f| f.name.as_str()).collect()
    }

    fn small_budget() -> LoadBudget {
        LoadBudget::from_uncompressed_mb(1)
    }

    fn tar_of(members: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for m in members {
            bytes.extend_from_slice(m);
        }
        bytes.extend(tar_end());
        bytes
    }

    #[test]
    fn regular_and_directory_members() {
        let files = parse(&[
            tar_member("./", b'5', b""),
            tar_member("./charge_log", b'5', b""),
            tar_member("./charge_logger_a.csv", b'0', b"a,b\n"),
            tar_member("./charge_log/x.log", b'0', b"12345"),
        ])
        .unwrap();
        // parse_tar 保持归档顺序；排序由 finish 负责。
        assert_eq!(names(&files), ["charge_logger_a.csv", "charge_log/x.log"]);
        assert_eq!(files[0].bytes, b"a,b\n");
        assert_eq!(files[1].bytes, b"12345");
    }

    #[test]
    fn empty_input_yields_no_files() {
        assert!(parse_tar_impl(&[], false).unwrap().is_empty());
        assert!(parse(&[]).unwrap().is_empty());
    }

    #[test]
    fn traversal_and_control_names_are_skipped() {
        let files = parse(&[
            tar_member("../etc/passwd", b'0', b"x"),
            tar_member("a/../b", b'0', b"x"),
            tar_member("ok.txt", b'0', b"y"),
            tar_member("./", b'5', b""),
        ])
        .unwrap();
        assert_eq!(names(&files), ["ok.txt"]);
        assert!(normalize_name("a\\b").is_none());
        assert!(normalize_name("").is_none());
    }

    #[test]
    fn gnu_long_name_and_pax_headers() {
        let long = "mca_log/mca_log_00_261225_185456_with_a_very_long_name_exceeding_one_hundred_bytes_for_testing.log";
        let files = parse(&[
            tar_member("././@LongLink", b'L', format!("{long}\0").as_bytes()),
            tar_member("./mca_log/short", b'0', b"data"),
            tar_member("pax_header", b'x', b"17 path=ignored\n"),
            tar_member("global", b'g', b""),
        ])
        .unwrap();
        assert_eq!(names(&files), [long]);
        assert_eq!(files[0].bytes, b"data");
    }

    #[test]
    fn truncated_member_is_an_error() {
        let mut bytes = tar_member("big", b'0', &[7u8; 1000]);
        bytes.truncate(512 + 300);
        assert!(parse_tar_impl(&bytes, false).is_err());
    }

    #[test]
    fn non_tar_bytes_are_an_error() {
        assert!(parse_tar_impl(&[b'x'; 1024], false).is_err());
    }

    #[test]
    fn finish_sorts_dedupes_and_hashes_content_only() {
        let mk = |name: &str, bytes: &[u8]| SourceFile {
            name: name.to_string(),
            bytes: bytes.to_vec(),
        };
        let a = finish(
            InputKind::Directory,
            "d",
            vec![mk("b", b"2"), mk("a", b"1")],
            Loader::new(LoadBudget::default()),
        )
        .unwrap();
        let b = finish(
            InputKind::ChargeLoggerTar,
            "other",
            vec![mk("a", b"1"), mk("b", b"2")],
            Loader::new(LoadBudget::default()),
        )
        .unwrap();
        assert_eq!(names(&a.files), ["a", "b"]);
        assert_eq!(a.sha256, b.sha256, "内容身份与 kind/label/输入顺序无关");
        let dup = finish(
            InputKind::Directory,
            "d",
            vec![mk("a", b"1"), mk("a", b"999")],
            Loader::new(LoadBudget::default()),
        )
        .unwrap();
        assert_eq!(dup.files.len(), 1);
        assert_eq!(dup.files[0].bytes, b"1", "重名保留先出现者");
    }

    #[test]
    fn bundle_from_tar_skips_unrelated_large_members() {
        let mut tar = tar_member("unrelated/huge.log", b'0', &vec![7u8; 1024]);
        tar.extend(tar_member("charge_logger_a.csv", b'0', b"date,time\n"));
        tar.extend(tar_end());
        let bundle =
            bundle_from_tar(&tar, InputKind::ChargeLoggerTar, "charge_logger.tar").unwrap();
        assert_eq!(bundle.files.len(), 1);
        assert_eq!(bundle.files[0].name, "charge_logger_a.csv");
    }

    #[test]
    fn nested_zip_exposes_registered_vendor_payloads() {
        use std::io::Write as _;
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options: zip::write::SimpleFileOptions = Default::default();
            writer
                .start_file("inner/charge_logger_a.csv", options)
                .unwrap();
            writer.write_all(b"date,time\n").unwrap();
            writer
                .start_file("inner/mca_log/mca_log_00_test.log", options)
                .unwrap();
            writer.write_all(b"sample").unwrap();
            writer.finish().unwrap();
        }
        let mut tar = tar_member("nested.zip", b'0', cursor.get_ref());
        tar.extend(tar_end());
        let bundle =
            bundle_from_tar(&tar, InputKind::ChargeLoggerTar, "charge_logger.tar").unwrap();
        assert_eq!(bundle.files.len(), 2);
        assert!(bundle
            .files
            .iter()
            .any(|f| f.name == "nested.zip/inner/charge_logger_a.csv"));
        assert!(bundle.files_under("mca_log").any(|f| f.bytes == b"sample"));
    }

    #[test]
    fn directory_discovers_miui_assets_without_decoding_them() {
        let root =
            std::path::PathBuf::from(format!("target/miui-directory-test-{}", std::process::id()));
        let nested = root.join("fs/data/miuilog/power/battery-stats");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("unknown.xm"), b"unknown").unwrap();
        std::fs::write(root.join("unrelated.bin"), b"ignored").unwrap();
        let bundle = load_directory(&root, "synthetic", LoadBudget::default()).unwrap();
        assert_eq!(bundle.files.len(), 1);
        assert_eq!(
            bundle.files[0].name,
            "fs/data/miuilog/power/battery-stats/unknown.xm"
        );
        let hits = crate::registry::probe_all(&bundle);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].status, crate::probe::FamilyStatus::Unsupported);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn oversized_member_is_usage_error() {
        // 内存成员超过单成员上限 → 用法错误（退出码 2），在取哈希之前拒绝。
        // tar 头声明 65 MiB 而数据不存在 → 按截断拒绝，同样退出码 2；不按声明长度分配内存。
        let mut bytes = tar_member("big.bin", b'0', b"");
        let size = format!("{:011o}\0", 65u64 << 20).into_bytes();
        assert_eq!(size.len(), 12);
        bytes[124..136].copy_from_slice(&size);
        bytes.extend(tar_end());
        let e = bundle_from_tar(&bytes, InputKind::ChargeLoggerTar, "t").unwrap_err();
        assert_eq!(e.code, crate::exit_code::USAGE);
        assert!(MAX_MEMBER_BYTES > 64 * 1024 * 1024);
        assert!(DEFAULT_MAX_SECTION_BYTES >= 8192 * 1024 * 1024);
    }

    #[test]
    fn streaming_tar_skips_unrelated_members_and_reads_vendor_csv() {
        let mut bytes = tar_member("unrelated/huge.log", b'0', &[7u8; 2048]);
        bytes.extend(tar_member(
            "charge_logger_a.csv",
            b'0',
            b"date,time
",
        ));
        bytes.extend(tar_end());
        let files = parse_tar_reader(
            std::io::Cursor::new(bytes),
            true,
            &mut Loader::new(LoadBudget::default()),
        )
        .unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "charge_logger_a.csv");
        assert_eq!(
            files[0].bytes,
            b"date,time
"
        );
    }

    /// 反例（N-2 复现）：1 MiB 预算下，8 MiB 非目标成员不得吃掉预算，CSV 完整读出。
    #[test]
    fn non_target_members_do_not_consume_section_budget() {
        let csv = b"date,time,capacity\n2026/01/02,09:00:00,50\n";
        let tar = tar_of(&[
            tar_member("unrelated/huge.log", b'0', &vec![7u8; 8 * 1024 * 1024]),
            tar_member("charge_logger_a.csv", b'0', csv),
        ]);
        let bundle = bundle_from_tar_with_budget(
            &tar,
            InputKind::ChargeLoggerTar,
            "charge_logger.tar",
            small_budget(),
        )
        .unwrap();
        assert_eq!(bundle.files.len(), 1);
        assert_eq!(bundle.files[0].bytes, csv);
        assert_eq!(bundle.total_bytes, csv.len() as u64);
        assert!(bundle.truncated.is_empty(), "非目标成员不算截断");
        assert!(!bundle.over_budget());
    }

    /// 反例（N-2 复现）：超预算的非 CSV 目标日志被跳过并登记，CSV 不受影响。
    #[test]
    fn budget_skips_secondary_logs_but_keeps_csv() {
        let csv = b"date,time,capacity\n2026/01/02,09:00:00,50\n";
        let tar = tar_of(&[
            tar_member(
                "charge_log/charge_log_260102_090000.log",
                b'0',
                &vec![b'x'; 2 * 1024 * 1024],
            ),
            tar_member("charge_logger_a.csv", b'0', csv),
        ]);
        let bundle = bundle_from_tar_with_budget(
            &tar,
            InputKind::ChargeLoggerTar,
            "charge_logger.tar",
            small_budget(),
        )
        .unwrap();
        assert_eq!(names(&bundle.files), ["charge_logger_a.csv"]);
        assert_eq!(bundle.files[0].bytes, csv);
        assert_eq!(bundle.truncated.len(), 1);
        assert_eq!(
            bundle.truncated[0].name,
            "charge_log/charge_log_260102_090000.log"
        );
        assert_eq!(bundle.truncated[0].declared_bytes, 2 * 1024 * 1024);
        assert!(!bundle.over_budget());
    }

    /// CSV 主 section 优先：即使日志先读走大部分预算，CSV 仍完整读取（允许超预算）。
    #[test]
    fn csv_is_read_even_when_budget_is_exhausted() {
        let csv = vec![b'c'; 600 * 1024];
        let tar = tar_of(&[
            tar_member(
                "charge_log/charge_log_260102_090000.log",
                b'0',
                &vec![b'x'; 800 * 1024],
            ),
            tar_member("charge_logger_a.csv", b'0', &csv),
        ]);
        let bundle = bundle_from_tar_with_budget(
            &tar,
            InputKind::ChargeLoggerTar,
            "charge_logger.tar",
            small_budget(),
        )
        .unwrap();
        assert_eq!(bundle.files.len(), 2);
        assert!(
            bundle
                .files
                .iter()
                .any(|f| f.name == "charge_logger_a.csv" && f.bytes == csv),
            "CSV 完整读出"
        );
        assert!(bundle.over_budget());
        assert!(bundle.truncated.is_empty());

        // 反向顺序：CSV 先读满预算后，日志被跳过并登记。
        let tar = tar_of(&[
            tar_member("charge_logger_a.csv", b'0', &csv),
            tar_member(
                "charge_log/charge_log_260102_090000.log",
                b'0',
                &vec![b'x'; 800 * 1024],
            ),
        ]);
        let bundle = bundle_from_tar_with_budget(
            &tar,
            InputKind::ChargeLoggerTar,
            "charge_logger.tar",
            small_budget(),
        )
        .unwrap();
        assert_eq!(names(&bundle.files), ["charge_logger_a.csv"]);
        assert_eq!(bundle.truncated.len(), 1);
        assert!(!bundle.over_budget(), "仅 CSV 600 KiB，未超 1 MiB 预算");
    }

    /// 嵌套 zip 流式展开：非目标大 entry 与超预算日志不计预算，目标 CSV 完整。
    #[test]
    fn nested_zip_streams_only_target_entries() {
        use std::io::Write as _;
        let csv = b"date,time,capacity\n2026/01/02,09:00:00,50\n";
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options: zip::write::SimpleFileOptions = Default::default();
            writer.start_file("junk/huge.bin", options).unwrap();
            writer.write_all(&vec![0u8; 4 * 1024 * 1024]).unwrap();
            writer
                .start_file("inner/mca_log/mca_log_00_test.log", options)
                .unwrap();
            writer.write_all(&vec![b'x'; 2 * 1024 * 1024]).unwrap();
            writer
                .start_file("inner/charge_logger_a.csv", options)
                .unwrap();
            writer.write_all(csv).unwrap();
            writer.finish().unwrap();
        }
        let tar = tar_of(&[tar_member("nested.zip", b'0', cursor.get_ref())]);
        let bundle = bundle_from_tar_with_budget(
            &tar,
            InputKind::ChargeLoggerTar,
            "charge_logger.tar",
            small_budget(),
        )
        .unwrap();
        assert_eq!(
            names(&bundle.files),
            ["nested.zip/inner/charge_logger_a.csv"]
        );
        assert_eq!(bundle.files[0].bytes, csv);
        assert_eq!(bundle.total_bytes, csv.len() as u64);
        assert_eq!(bundle.truncated.len(), 1);
        assert_eq!(
            bundle.truncated[0].name,
            "nested.zip/inner/mca_log/mca_log_00_test.log"
        );
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// 手写单 entry STORED zip：局部头带数据描述符标志（尺寸留在描述符里），
    /// 流式读取器不支持这种布局，用于验证回退路径。
    fn zip_with_data_descriptor(name: &str, data: &[u8]) -> Vec<u8> {
        let crc = crc32(data);
        let n = name.len() as u16;
        let sz = data.len() as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0008u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"PK\x07\x08");
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&sz.to_le_bytes());
        out.extend_from_slice(&sz.to_le_bytes());
        let cd_offset = out.len() as u32;
        let mut cd = Vec::new();
        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0x0008u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&sz.to_le_bytes());
        cd.extend_from_slice(&sz.to_le_bytes());
        cd.extend_from_slice(&n.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    /// 数据描述符 zip（流式写入器产物）回退整包展开，目标成员不丢。
    #[test]
    fn nested_zip_with_data_descriptor_falls_back() {
        let zip = zip_with_data_descriptor("inner/charge_logger_a.csv", b"date,time\n");
        let tar = tar_of(&[tar_member("nested.zip", b'0', &zip)]);
        let bundle =
            bundle_from_tar(&tar, InputKind::ChargeLoggerTar, "charge_logger.tar").unwrap();
        assert_eq!(bundle.files.len(), 1);
        assert_eq!(bundle.files[0].name, "nested.zip/inner/charge_logger_a.csv");
        assert_eq!(bundle.files[0].bytes, b"date,time\n");
    }

    /// 默认预算能容纳大目标 section（N-2：1.23 GB 目标字节不再被 1 GiB 硬顶拒绝）。
    #[test]
    fn default_budget_accepts_large_target_sections() {
        assert!(DEFAULT_MAX_SECTION_BYTES > 1_237_912_185);
        let budget = LoadBudget::default();
        assert_eq!(budget.max_section_bytes, 8192 * 1024 * 1024);
        assert_eq!(budget.max_member_bytes, MAX_MEMBER_BYTES);
        assert_eq!(budget.max_container_bytes, MAX_CONTAINER_BYTES);
        assert_eq!(
            LoadBudget::from_uncompressed_mb(1).max_section_bytes,
            1024 * 1024
        );
    }

    const SYNTH_BOARD: &str = "------ THERMAL DUMP LOG (/data/vendor/thermal/thermal.dump: 2027-01-02 11:20:26) ------\n01-02 11:20:26[COMMON][current 608000][brigntness 1435][battery 32900]\n------ Charger Battery current_now (/sys/class/power_supply/battery/current_now) ------\n1182000\n";

    const SYNTH_MAIN: &str = "========================================================\n== dumpstate: 2027-01-02 11:19:57\n========================================================\nDUMP OF SERVICE other:\nirrelevant line\nDUMP OF SERVICE smartpower:\nsmart power (smartpower):\nUsageStats:\n#com.miui.home dur:66H vis=100ms top=90ms launch=2\n--------- 0.1s was the duration of dumpsys smartpower, ending at: 2027-01-02 11:21:26\nDUMP OF SERVICE greezer:\nGreezer History : \n2027-01-02T11:20:00.000000 - FZ uid = 10001 pid = [ 1 ]  reason : screen_off caller : 1 resCtrl:SENSOR\n--------- 0.05s was the duration of dumpsys greezer, ending at: 2027-01-02 11:20:55\nDUMP OF SERVICE input_method:\nirrelevant tail\n";

    fn synth_thermal_tar() -> Vec<u8> {
        let csv = b"date,time,flag\n2027-01-02,11:20:25,4\n";
        let mut bytes = tar_member(
            "data/vendor/thermal/log/thermal_log_2027_01_02.csv",
            b'0',
            csv,
        );
        bytes.extend(tar_member("unrelated/huge.bin", b'0', &[7u8; 2048]));
        bytes.extend(tar_end());
        bytes
    }

    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::path::PathBuf::from(format!(
            "target/vendor-input-test-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write as _;
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options: zip::write::SimpleFileOptions = Default::default();
            for (name, data) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(data).unwrap();
            }
            writer.finish().unwrap();
        }
        std::fs::write(path, cursor.get_ref()).unwrap();
    }

    /// zip 内板级文本/thermal tar/主文本目标段一并装载；无关大成员不计预算。
    #[test]
    fn zip_loads_board_thermal_tar_and_main_text_sections() {
        let dir = tmp_dir("zip-new-assets");
        let zip_path = dir.join("bugreport-test.zip");
        let thermal_tar = synth_thermal_tar();
        write_zip(
            &zip_path,
            &[
                ("dumpstate_board.txt", SYNTH_BOARD.as_bytes()),
                ("thermal_log.tar", &thermal_tar),
                (
                    "bugreport-test-CP2A-2027-01-02-11-19-57.txt",
                    SYNTH_MAIN.as_bytes(),
                ),
                ("junk/huge.bin", &vec![0u8; 4 * 1024 * 1024]),
            ],
        );
        let bundle = load_input_with_budget(&zip_path, small_budget()).unwrap();
        let names = names(&bundle.files);
        assert!(names.contains(&"dumpstate_board.txt"));
        assert!(names.contains(&"data/vendor/thermal/log/thermal_log_2027_01_02.csv"));
        assert!(names.contains(&"bugreport-test-CP2A-2027-01-02-11-19-57.txt/smartpower"));
        assert!(names.contains(&"bugreport-test-CP2A-2027-01-02-11-19-57.txt/greezer"));
        assert!(names.contains(&"bugreport-test-CP2A-2027-01-02-11-19-57.txt/dumpstate-header"));
        let sp = bundle
            .files
            .iter()
            .find(|f| f.basename() == "smartpower")
            .unwrap();
        let sp_text = String::from_utf8_lossy(&sp.bytes);
        assert!(sp_text.starts_with("DUMP OF SERVICE smartpower:"));
        assert!(sp_text.contains("ending at: 2027-01-02 11:21:26"));
        assert!(!sp_text.contains("DUMP OF SERVICE greezer"));
        assert!(!sp_text.contains("irrelevant"));
        // 4 MiB 无关成员不占 1 MiB 预算；目标段全部读出。
        assert!(!bundle.over_budget());
        assert!(bundle.truncated.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 主文本段超预算：登记截断，不读入内存成员；板级文本不受影响。
    #[test]
    fn main_text_sections_over_budget_are_truncated() {
        let dir = tmp_dir("main-budget");
        let big_section = format!(
            "== dumpstate: 2027-01-02 11:19:57\nDUMP OF SERVICE smartpower:\n{}\n--------- 0.1s was the duration of dumpsys smartpower, ending at: 2027-01-02 11:21:26\n",
            "x".repeat(2 * 1024 * 1024)
        );
        let zip_path = dir.join("bugreport-test.zip");
        write_zip(
            &zip_path,
            &[
                ("dumpstate_board.txt", SYNTH_BOARD.as_bytes()),
                ("bugreport-test-2027-01-02-11-19-57.txt", big_section.as_bytes()),
            ],
        );
        let bundle = load_input_with_budget(&zip_path, small_budget()).unwrap();
        assert!(bundle.files.iter().any(|f| f.name == "dumpstate_board.txt"));
        assert!(bundle.files.iter().all(|f| f.basename() != "smartpower"));
        assert!(bundle
            .truncated
            .iter()
            .any(|t| t.name.ends_with("/smartpower") && t.declared_bytes > 2 * 1024 * 1024));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 目录布局：板级文本 + thermal tar + 主文本与 charge_logger 布局并存。
    #[test]
    fn directory_loads_board_and_thermal_and_main_text() {
        let dir = tmp_dir("dir-new-assets");
        std::fs::write(dir.join("dumpstate_board.txt"), SYNTH_BOARD).unwrap();
        std::fs::write(dir.join("thermal_log.tar"), synth_thermal_tar()).unwrap();
        std::fs::write(
            dir.join("bugreport-test-2027-01-02-11-19-57.txt"),
            SYNTH_MAIN,
        )
        .unwrap();
        std::fs::write(dir.join("charge_logger_a.csv"), b"date,time\n").unwrap();
        let bundle = load_input(&dir).unwrap();
        let names = names(&bundle.files);
        assert!(names.contains(&"dumpstate_board.txt"));
        assert!(names.contains(&"charge_logger_a.csv"));
        assert!(names.iter().any(|n| n.ends_with("thermal_log_2027_01_02.csv")));
        assert!(names.iter().any(|n| n.ends_with("/greezer")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 单文件输入：板级文本 / 主文本 / thermal tar。
    #[test]
    fn single_file_inputs_board_main_and_thermal_tar() {
        let dir = tmp_dir("single-file");
        let board = dir.join("dumpstate_board.txt");
        std::fs::write(&board, SYNTH_BOARD).unwrap();
        let b = load_input(&board).unwrap();
        assert_eq!(b.kind, InputKind::BoardText);
        assert_eq!(b.files.len(), 1);

        let main = dir.join("bugreport-test-2027-01-02-11-19-57.txt");
        std::fs::write(&main, SYNTH_MAIN).unwrap();
        let b = load_input(&main).unwrap();
        assert_eq!(b.kind, InputKind::BugreportText);
        assert!(b.files.iter().any(|f| f.basename() == "smartpower"));
        assert!(b.files.iter().any(|f| f.basename() == "greezer"));
        assert!(b.files.iter().any(|f| f.basename() == "dumpstate-header"));

        let tar = dir.join("thermal_log.tar");
        std::fs::write(&tar, synth_thermal_tar()).unwrap();
        let b = load_input(&tar).unwrap();
        assert_eq!(b.kind, InputKind::ThermalLogTar);
        assert_eq!(b.files.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// --extra 合并：重名保留先出现者，内容身份重算。
    #[test]
    fn merge_bundles_dedupes_and_rehashes() {
        let a = bundle_from_tar(
            &tar_of(&[tar_member("charge_logger_a.csv", b'0', b"a,b\n")]),
            InputKind::ChargeLoggerTar,
            "charge_logger.tar",
        )
        .unwrap();
        let b = bundle_from_tar(
            &tar_of(&[
                tar_member("charge_logger_a.csv", b'0', b"DIFFERENT\n"),
                tar_member("dumpstate_board.txt", b'0', SYNTH_BOARD.as_bytes()),
            ]),
            InputKind::ChargeLoggerTar,
            "extra.tar",
        )
        .unwrap();
        let merged = merge_bundles(a.clone(), vec![b]).unwrap();
        assert_eq!(merged.files.len(), 2);
        assert_eq!(merged.files[0].bytes, b"a,b\n", "重名保留主输入");
        assert_ne!(merged.sha256, a.sha256);
        assert_eq!(merged.kind, a.kind);
    }

    /// 主文本含非 UTF-8 字节：lossy 读取，不报 I/O 错误（真机 bugreport 含二进制字节）。
    #[test]
    fn main_text_with_invalid_utf8_is_read_lossy() {
        let dir = tmp_dir("main-binary");
        let mut bytes = SYNTH_MAIN.as_bytes().to_vec();
        bytes.extend_from_slice(&[0xff, 0xfe, 0x00, b'\n']);
        let path = dir.join("bugreport-test-2027-01-02-11-19-57.txt");
        std::fs::write(&path, bytes).unwrap();
        let b = load_input(&path).unwrap();
        assert!(b.files.iter().any(|f| f.basename() == "smartpower"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 主文本扫描：无 duration 行时段止于下一个 DUMP OF SERVICE。
    #[test]
    fn main_text_section_ends_at_next_service_without_duration() {
        let dir = tmp_dir("main-no-duration");
        let text = "== dumpstate: 2027-01-02 11:19:57\nDUMP OF SERVICE greezer:\nGreezer History : \n2027-01-02T11:20:00.000000 - SCREEN ON!\nDUMP OF SERVICE next:\nbody\n";
        let path = dir.join("bugreport-test-2027-01-02-11-19-57.txt");
        std::fs::write(&path, text).unwrap();
        let b = load_input(&path).unwrap();
        let gz = b.files.iter().find(|f| f.basename() == "greezer").unwrap();
        let t = String::from_utf8_lossy(&gz.bytes);
        assert!(t.contains("SCREEN ON!"));
        assert!(!t.contains("DUMP OF SERVICE next"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
