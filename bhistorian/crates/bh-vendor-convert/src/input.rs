//! 输入装载：bugreport zip / `charge_logger.tar` / 解包目录 → 内存成员集合。
//!
//! 归档视为不可信数据：成员只驻内存、不按成员路径落盘、带 `..` 的成员名被跳过，
//! 单成员与合计大小都有上限。tar 用自写的最小 ustar 读取器（512 字节头、`0`/`5`
//! 类型、GNU `L` 长文件名、跳过 pax `x`/`g`；不校验 checksum），不引入新 crate。

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use bh_vendor::sha256_hex;

use crate::error::ConvertError;

/// bugreport 内的厂商私有产物名。
pub const TAR_MEMBER: &str = "charge_logger.tar";
/// 单个成员上限（字节）。
pub const MAX_MEMBER_BYTES: u64 = 64 * 1024 * 1024;
/// 全部有效成员合计上限（字节）。
pub const MAX_TOTAL_BYTES: u64 = 192 * 1024 * 1024;
/// 原始 tar / zip 内 tar 容器上限（先流式筛选有效成员，再应用成员预算）。
pub const MAX_CONTAINER_BYTES: u64 = 512 * 1024 * 1024;

const BLOCK: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// bugreport zip（只读取其中的 [`TAR_MEMBER`]）。
    BugreportZip,
    /// 单独的 `charge_logger.tar`。
    ChargeLoggerTar,
    /// 已解包的目录布局（`charge_logger_a*.csv`、`charge_log/`、`mca_log/`）。
    Directory,
}

impl InputKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            InputKind::BugreportZip => "bugreport_zip",
            InputKind::ChargeLoggerTar => "charge_logger_tar",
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
    pub total_bytes: u64,
    /// 内容身份：按成员名排序后对「成员名 + 长度 + 字节」串联取 SHA-256，
    /// 与归档元数据（mtime/uid）无关。
    pub sha256: String,
}

impl InputBundle {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// 目录内给定目录下的文件（成员名以 `<dir>/` 开头），保持排序。
    pub fn files_under<'a>(&'a self, dir: &'a str) -> impl Iterator<Item = &'a SourceFile> {
        let prefix = format!("{dir}/");
        self.files.iter().filter(move |f| {
            f.name.starts_with(&prefix) || f.name.split('/').any(|part| part == dir)
        })
    }
}

/// 装载输入路径（zip / tar / 目录）。
pub fn load_input(path: &Path) -> Result<InputBundle, ConvertError> {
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
        return load_directory(path, &label);
    }
    let mut head = [0u8; 4];
    let mut file = File::open(path)?;
    let n = file.read(&mut head)?;
    if n == 0 {
        return Ok(empty_bundle(InputKind::ChargeLoggerTar, &label));
    }
    if &head == b"PK\x03\x04" {
        return load_zip(path, &label);
    }
    if n < 4 || head == [0u8; 4] || path.extension().is_some_and(|e| *e == *"tar") {
        let bytes = read_capped(path)?;
        return bundle_from_tar(&bytes, InputKind::ChargeLoggerTar, &label);
    }
    Err(ConvertError::usage(format!(
        "无法识别的输入 {}: 支持 bugreport zip、{TAR_MEMBER} 或解包目录",
        path.display()
    )))
}

fn read_capped(path: &Path) -> Result<Vec<u8>, ConvertError> {
    let len = fs::metadata(path)?.len();
    if len > MAX_CONTAINER_BYTES {
        return Err(ConvertError::usage(format!(
            "输入超过上限: {len} 字节 > {MAX_CONTAINER_BYTES}（{}）",
            path.display()
        )));
    }
    let mut buf = Vec::with_capacity(len as usize);
    File::open(path)?.read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_CONTAINER_BYTES {
        return Err(ConvertError::usage("读取中输入超过大小上限".to_string()));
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
        || is_miui_power_asset(name)
}

fn append_zip_payload<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    prefix: &str,
    out: &mut Vec<SourceFile>,
) -> Result<(), ConvertError> {
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|e| ConvertError::usage(format!("zip 目录项读取失败: {e}")))?;
        if entry.is_dir() || !is_vendor_payload(entry.name()) {
            continue;
        }
        if entry.size() > MAX_MEMBER_BYTES {
            return Err(ConvertError::usage(format!(
                "zip 成员 {} 超过大小上限",
                entry.name()
            )));
        }
        let Some(name) = normalize_name(entry.name()) else {
            continue;
        };
        let mut bytes = Vec::new();
        entry.take(MAX_MEMBER_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MEMBER_BYTES {
            return Err(ConvertError::usage("zip 成员读取超过大小上限"));
        }
        out.push(SourceFile {
            name: if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            },
            bytes,
        });
    }
    Ok(())
}

fn load_zip(path: &Path, label: &str) -> Result<InputBundle, ConvertError> {
    let file = File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| ConvertError::usage(format!("zip 打开失败: {e}")))?;
    let mut hits: Vec<(String, u64)> = Vec::new();
    for i in 0..archive.len() {
        let zf = archive
            .by_index(i)
            .map_err(|e| ConvertError::usage(format!("zip 目录项读取失败: {e}")))?;
        if zf.is_dir() {
            continue;
        }
        let name = zf.name().to_string();
        let base = name.rsplit(['/', '\\']).next().unwrap_or(&name);
        if base == TAR_MEMBER {
            hits.push((name, zf.size()));
        }
    }
    hits.sort();
    let Some((name, size)) = hits.into_iter().next() else {
        let mut files = Vec::new();
        append_zip_payload(&mut archive, "", &mut files)?;
        return finish(InputKind::BugreportZip, label, files);
    };
    if size > MAX_CONTAINER_BYTES {
        return Err(ConvertError::usage(format!(
            "zip 成员 {name} 声明大小 {size} 超过上限 {MAX_CONTAINER_BYTES}"
        )));
    }
    let mut zf = archive
        .by_name(&name)
        .map_err(|e| ConvertError::usage(format!("zip 成员 {name} 读取失败: {e}")))?;
    let mut buf = Vec::new();
    zf.by_ref()
        .take(MAX_CONTAINER_BYTES + 1)
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_CONTAINER_BYTES {
        return Err(ConvertError::usage(format!(
            "zip 成员 {name} 解压后超过上限 {MAX_CONTAINER_BYTES}"
        )));
    }
    drop(zf);
    let bundle = bundle_from_tar(&buf, InputKind::BugreportZip, label)?;
    let mut files = bundle.files;
    append_zip_payload(&mut archive, "bugreport", &mut files)?;
    finish(InputKind::BugreportZip, label, files)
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
            collect_miui_assets(root, &path, depth + 1, out)?;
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
            out.push(SourceFile {
                name: relative,
                bytes: read_capped(&path)?,
            });
        }
    }
    Ok(())
}

fn load_directory(dir: &Path, label: &str) -> Result<InputBundle, ConvertError> {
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
        let bytes = read_capped(&tar)?;
        let bundle = bundle_from_tar(&bytes, InputKind::ChargeLoggerTar, label)?;
        let mut files = bundle.files;
        collect_miui_assets(dir, dir, 0, &mut files)?;
        return finish(InputKind::ChargeLoggerTar, label, files);
    }
    let mut files = Vec::new();
    if !csv.is_empty() {
        for p in csv {
            files.push(SourceFile {
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                bytes: read_capped(&p)?,
            });
        }
        for sub in ["charge_log", "mca_log"] {
            let subdir = dir.join(sub);
            if !subdir.is_dir() {
                continue;
            }
            for p in sorted_entries(&subdir)? {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
                if p.is_file()
                    && name
                        .as_deref()
                        .is_some_and(|n| n.starts_with(&format!("{sub}_")) && n.ends_with(".log"))
                {
                    files.push(SourceFile {
                        name: format!("{sub}/{}", name.unwrap_or_default()),
                        bytes: read_capped(&p)?,
                    });
                }
            }
        }
    }
    collect_miui_assets(dir, dir, 0, &mut files)?;
    finish(InputKind::Directory, label, files)
}

fn empty_bundle(kind: InputKind, label: &str) -> InputBundle {
    InputBundle {
        kind,
        label: label.to_string(),
        files: Vec::new(),
        total_bytes: 0,
        sha256: sha256_hex(&[]),
    }
}

fn finish(
    kind: InputKind,
    label: &str,
    mut files: Vec<SourceFile>,
) -> Result<InputBundle, ConvertError> {
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files.dedup_by(|a, b| a.name == b.name);
    let mut total: u64 = 0;
    let mut hashed: Vec<u8> = Vec::new();
    for f in &files {
        if f.bytes.len() as u64 > MAX_MEMBER_BYTES {
            return Err(ConvertError::usage(format!(
                "成员 {} 大小 {} 超过上限 {MAX_MEMBER_BYTES}",
                f.name,
                f.bytes.len()
            )));
        }
        total += f.bytes.len() as u64;
        hashed.extend_from_slice(f.name.as_bytes());
        hashed.push(0);
        hashed.extend_from_slice(&(f.bytes.len() as u64).to_be_bytes());
        hashed.extend_from_slice(&f.bytes);
    }
    if total > MAX_TOTAL_BYTES {
        return Err(ConvertError::usage(format!(
            "成员合计 {total} 字节超过上限 {MAX_TOTAL_BYTES}"
        )));
    }
    Ok(InputBundle {
        kind,
        label: label.to_string(),
        files,
        total_bytes: total,
        sha256: sha256_hex(&hashed),
    })
}

/// 由 tar 字节构建输入（成员已在内存中）。
pub fn bundle_from_tar(
    bytes: &[u8],
    kind: InputKind,
    label: &str,
) -> Result<InputBundle, ConvertError> {
    let parsed = parse_tar_impl(bytes, true)?;
    let mut files = Vec::new();
    for file in parsed {
        if file.bytes.starts_with(b"PK\x03\x04") {
            if let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(&file.bytes)) {
                append_zip_payload(&mut archive, &file.name, &mut files)?;
            }
        } else {
            files.push(file);
        }
    }
    finish(kind, label, files)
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

/// 最小 tar 读取器：只取普通文件成员；目录、pax 头与其它类型跳过。
fn parse_tar_impl(bytes: &[u8], vendor_only: bool) -> Result<Vec<SourceFile>, ConvertError> {
    let mut files = Vec::new();
    let mut long_name: Option<String> = None;
    let mut off = 0usize;
    let mut first = true;
    while off + BLOCK <= bytes.len() {
        let hdr = &bytes[off..off + BLOCK];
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
        let data_start = off + BLOCK;
        let data_len = usize::try_from(size).map_err(|_| bad_archive("成员长度溢出"))?;
        let Some(padded) = data_len.checked_add(BLOCK - 1).map(|n| n / BLOCK * BLOCK) else {
            return Err(bad_archive("成员长度溢出"));
        };
        let Some(data_end) = data_start.checked_add(padded) else {
            return Err(bad_archive("成员长度溢出"));
        };
        if data_end > bytes.len() {
            return Err(bad_archive("成员数据截断"));
        }
        let data = &bytes[data_start..data_start + data_len];
        off = data_end;
        match typeflag {
            b'5' | b'x' | b'g' => {}
            b'L' => {
                long_name = Some(
                    String::from_utf8_lossy(data)
                        .trim_end_matches('\0')
                        .to_string(),
                );
            }
            b'0' | 0 => {
                let raw = long_name.take().unwrap_or(name);
                // 含 `..` 等不可用路径的成员直接丢弃：调用方只按内容签名识别，不依赖它们。
                if let Some(norm) = normalize_name(&raw) {
                    if !vendor_only || is_vendor_payload(&norm) || data.starts_with(b"PK\x03\x04") {
                        files.push(SourceFile {
                            name: norm,
                            bytes: data.to_vec(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    Ok(files)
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
        )
        .unwrap();
        let b = finish(
            InputKind::ChargeLoggerTar,
            "other",
            vec![mk("a", b"1"), mk("b", b"2")],
        )
        .unwrap();
        assert_eq!(names(&a.files), ["a", "b"]);
        assert_eq!(a.sha256, b.sha256, "内容身份与 kind/label/输入顺序无关");
        let dup = finish(
            InputKind::Directory,
            "d",
            vec![mk("a", b"1"), mk("a", b"999")],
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
        let bundle = load_directory(&root, "synthetic").unwrap();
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
        let big = SourceFile {
            name: "big.bin".into(),
            bytes: vec![0u8; MAX_MEMBER_BYTES as usize + 1],
        };
        let e = finish(InputKind::ChargeLoggerTar, "t", vec![big]).unwrap_err();
        assert_eq!(e.code, crate::exit_code::USAGE);
        assert!(e.message.contains("超过上限"), "{}", e.message);

        // tar 头声明 65 MiB 而数据不存在 → 按截断拒绝，同样退出码 2；不按声明长度分配内存。
        let mut bytes = tar_member("big.bin", b'0', b"");
        let size = format!("{:011o}\0", 65u64 << 20).into_bytes();
        assert_eq!(size.len(), 12);
        bytes[124..136].copy_from_slice(&size);
        bytes.extend(tar_end());
        let e = bundle_from_tar(&bytes, InputKind::ChargeLoggerTar, "t").unwrap_err();
        assert_eq!(e.code, crate::exit_code::USAGE);
    }
}
