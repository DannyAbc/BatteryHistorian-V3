//! 容器识别与来源索引（设计 2.3、5.1；bugreportutils.go Contents/ExtractBugReport 语义迁移）。
//!
//! 有意差异（登记）：
//! - SRC-005：旧 BH 把所有 ZIP 条目读入 `map[string][]byte`；本实现按条目流式解压，
//!   内存中只保留小型索引与元数据。
//! - 文件类型探测按魔数（PK\x03\x04 / PK\x05\x06 为 ZIP，含 NUL 的头部为二进制），
//!   不使用旧 BH 的 http.DetectContentType。
//!
//! 主报告定位（设计 2.3）：
//! - `main-entry.txt`/`main_entry.txt` 显式声明；
//! - 否则要求唯一高置信候选（IsBugReport 特征齐备）——该候选回退仅适用于
//!   v0（无 version.txt）；v1/v2（version.txt 已登记）必须显式声明，缺失给
//!   INPUT_CORRUPT（R2-07 策略 B，2026-11-05）；
//! - 元数据矛盾、主条目缺失或多个高置信候选必须报告，不得静默选择第一个文件。

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256};

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

use crate::budget::{SourceBudget, MAX_ENTRIES_CEILING};
use crate::error::{NoticeKind, ScanNotice, SourceError};
use crate::scan::{scan_reader, TextScan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerKind {
    /// Pre-M 文本容器（单 TXT）。
    Text,
    /// ZIP（v0 / v1 / v2 布局）。
    Zip,
}

/// ZIP 条目角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryRole {
    /// 主报告。
    Main,
    /// 其他 bugreport 高置信候选（未被选中）。
    BugReportCandidate,
    /// 只索引不声明内容分析能力（proto/、FS/、tombstone 及未使用资源）。
    IndexedOnly,
}

/// 条目索引（设计 3.2：来源信息；不驻留原始内容）。
#[derive(Debug, Clone)]
pub struct EntryIndex {
    /// 经 `normalize_zip_entry_name_v1` 规范化的条目名（'/' 分隔）。
    pub name: String,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub sha256: [u8; 32],
    pub role: EntryRole,
}

pub const ZIP_ENTRY_NAME_NORMALIZATION_VERSION: &str = "zip-entry-name/v1";

/// 规范化 ZIP 条目名及 main-entry 声明，供索引、碰撞检测和主条目决议共用。
///
/// v1 策略按组件消除 `.`，拒绝绝对路径、UNC/盘符、空组件和真实 `..`，
/// 但不误伤普通名称中的连续点。D3-F=1（2026-11-05）已冻结为正式契约
/// `zip-entry-name/v1`：Unicode 原样保留、区分大小写，不做 NFC/NFD 归一，
/// 不做大小写折叠。
pub fn normalize_zip_entry_name_v1(raw_name: &str) -> Result<String, SourceError> {
    let reject = |reason: &str| SourceError::InputCorrupt {
        detail: format!(
            "{} rejected ZIP entry name {raw_name:?}: {reason}",
            ZIP_ENTRY_NAME_NORMALIZATION_VERSION
        ),
    };
    let replaced = raw_name.replace('\\', "/");
    if replaced.starts_with('/') {
        return Err(reject("absolute or UNC path"));
    }
    let first = replaced.split('/').next().unwrap_or_default().as_bytes();
    if first.len() >= 2 && first[0].is_ascii_alphabetic() && first[1] == b':' {
        return Err(reject("drive-qualified path"));
    }

    let mut components = Vec::new();
    for component in replaced.split('/') {
        match component {
            "" => return Err(reject("empty path component")),
            "." => {}
            ".." => return Err(reject("parent path traversal")),
            _ => components.push(component),
        }
    }
    if components.is_empty() {
        return Err(reject("path has no file name"));
    }
    Ok(components.join("/"))
}

/// 完整声明 locator（R2-07）：条目名 + 元数据文件内行号（1 起）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaLocator {
    pub entry_name: String,
    pub line_no: u64,
}

impl core::fmt::Display for MetaLocator {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}:{}", self.entry_name, self.line_no)
    }
}

/// 元数据声明（原文 + 完整 locator）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaDeclaration {
    pub raw: String,
    pub locator: MetaLocator,
}

/// bugreport zip 格式版本（R2-07 typed 表达）。
///
/// 证据（AOSP 官方，2026-11-04 取证，详见 Progress 变更记录）：
/// - `cmds/dumpstate/bugreport-format.md`：version.txt 值 = 格式版本串；
///   v1.0（Android N）引入 `version.txt`（值 `1.0`）与 `main-entry.txt`
///   （值 = 扁平 txt 条目名）；v2.0（Android P）引入 `proto/` 布局；
///   官方解析算法：无 version.txt 即 v0（main_entry = entries[0]，本实现按
///   设计 2.3 有意差异改为唯一候选 + 歧义报告）。
/// - `cmds/dumpstate/dumpstate.h`：`VERSION_CURRENT = "2.0"`。
/// - `cmds/dumpstate/dumpstate.cpp`：写 `version.txt`（= 版本串）与
///   `main_entry.txt`（= 主条目名）；规范文档写 `main-entry.txt`（连字符），
///   两种命名均有官方出处。
///
/// 边界（审核返修 D，2026-11-04）：dumpstate.h 的 `VERSION_DEFAULT="default"`
/// 只证明"当前版本"存在请求/配置别名，**未取得其原样写入 version.txt 的证据**，
/// 因此 `default` 作为文件值按未登记值保守拒绝，不构成官方文件词法。
///
/// 中间/实验版本（`1.0-dev1`、`2.0-dev-split-anr`、`1.1` 等，规范明示为开放集）
/// 未登记 → `UNSUPPORTED_VERSION`（保守拒绝，不发明分类规则）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatVersion {
    /// Android N（bugreport-format.md "Version 1.0"）。
    V1_0,
    /// Android P（bugreport-format.md "Version 2.0"）。
    V2_0,
}

impl FormatVersion {
    /// 登记**文件**词表（值 → 版本）。仅含官方出处明确作为 version.txt
    /// 稳定文件内容的值（bugreport-format.md：`1.0`、`2.0`）。
    pub fn parse_registered(value: &str) -> Option<Self> {
        match value {
            "1.0" => Some(FormatVersion::V1_0),
            "2.0" => Some(FormatVersion::V2_0),
            _ => None,
        }
    }
}

/// ZIP 容器元数据（R3-08 收集 / R2-07 typed 校验）：收集全部 main-entry /
/// version 声明（带完整 locator），禁止后值覆盖前值；冲突与畸形给确定错误。
#[derive(Debug, Default, Clone)]
pub struct ContainerMetadata {
    /// 规范化后的 main-entry 声明（原文即规范化名 + 完整 locator）。
    pub declared_main: Vec<MetaDeclaration>,
    /// version.txt 声明（原文 + 完整 locator）。
    pub versions: Vec<MetaDeclaration>,
    /// 出现过的 main 声明文件条目名（空声明判定依据）。
    pub main_meta_files: Vec<String>,
    /// 出现过的 version.txt 条目名。
    pub version_meta_files: Vec<String>,
}

impl ContainerMetadata {
    /// main 声明按规范化名分组（名 → 全部来源 locator），保留重复来源。
    fn main_declaration_sources(&self) -> BTreeMap<&str, Vec<&MetaLocator>> {
        let mut map: BTreeMap<&str, Vec<&MetaLocator>> = BTreeMap::new();
        for d in &self.declared_main {
            map.entry(d.raw.as_str()).or_default().push(&d.locator);
        }
        map
    }

    /// version 声明按原文分组（值 → 全部来源 locator）。
    fn version_declaration_sources(&self) -> BTreeMap<&str, Vec<&MetaLocator>> {
        let mut map: BTreeMap<&str, Vec<&MetaLocator>> = BTreeMap::new();
        for d in &self.versions {
            map.entry(d.raw.as_str()).or_default().push(&d.locator);
        }
        map
    }
}

/// 打开的来源：容器索引 + 主报告扫描结果。
#[derive(Debug)]
pub struct OpenedSource {
    pub display_name: String,
    pub container_kind: ContainerKind,
    /// 容器（整个文件）内容哈希。
    pub container_sha256: [u8; 32],
    pub entries: Vec<EntryIndex>,
    /// 主报告在 entries 中的下标（文本容器恒为 0）。
    pub main_index: usize,
    /// 主报告扫描结果。
    pub scan: TextScan,
    pub notices: Vec<ScanNotice>,
}

/// 嗅探容器类型。
pub fn sniff_kind(head: &[u8]) -> Result<ContainerKind, SourceError> {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Ok(ContainerKind::Zip);
    }
    if head.iter().take(512).any(|b| *b == 0) {
        return Err(SourceError::UnsupportedFormat {
            detail: "binary content is not a supported container".into(),
        });
    }
    Ok(ContainerKind::Text)
}

fn hash_streaming<R: Read>(mut reader: R, budget: &SourceBudget) -> Result<[u8; 32], SourceError> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > budget.max_total_bytes {
            return Err(SourceError::InputLimit {
                detail: format!("file exceeds total byte budget {}", budget.max_total_bytes),
            });
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
}

/// 打开本地文件（TXT 或 ZIP）。
pub fn open_path(path: &Path, budget: &SourceBudget) -> Result<OpenedSource, SourceError> {
    let display_name = crate::source_display_name(path);
    let mut head = [0u8; 4];
    {
        use std::io::Read as _;
        let mut f = std::fs::File::open(path)?;
        let n = f.read(&mut head)?;
        if n == 0 {
            return Err(SourceError::InputCorrupt {
                detail: "empty file".into(),
            });
        }
    }
    match sniff_kind(&head)? {
        ContainerKind::Text => {
            let f = std::fs::File::open(path)?;
            open_text(f, &display_name, budget)
        }
        ContainerKind::Zip => {
            let f = std::fs::File::open(path)?;
            open_zip(f, &display_name, budget)
        }
    }
}

/// 打开文本容器（通用 reader；测试与 ZIP 条目共用入口）。
pub fn open_text<R: Read>(
    reader: R,
    display_name: &str,
    budget: &SourceBudget,
) -> Result<OpenedSource, SourceError> {
    // 扫描同时完成内容哈希（scan_reader 内部 sha256）
    let scan = scan_reader(reader, budget)?;
    if !scan.features.is_bug_report() {
        return Err(SourceError::UnsupportedFormat {
            detail: format!(
                "{display_name} is not a valid bug report (missing dumpstate/fingerprint/sections)"
            ),
        });
    }
    Ok(OpenedSource {
        display_name: display_name.to_string(),
        container_kind: ContainerKind::Text,
        container_sha256: scan.sha256,
        entries: vec![EntryIndex {
            name: display_name.to_string(),
            uncompressed_size: scan.total_bytes,
            compressed_size: scan.total_bytes,
            sha256: scan.sha256,
            role: EntryRole::Main,
        }],
        main_index: 0,
        scan,
        notices: Vec::new(),
    })
}

/// 打开 ZIP 容器：先读 central directory，再按条目流式解压（设计 5.1）。
pub fn open_zip<R: Read + Seek>(
    reader: R,
    display_name: &str,
    budget: &SourceBudget,
) -> Result<OpenedSource, SourceError> {
    // 防御性预算检查：调用方不得用 0 或超过硬上限的值绕过条目预算
    if budget.max_entries == 0 || budget.max_entries > MAX_ENTRIES_CEILING {
        return Err(SourceError::InputLimit {
            detail: format!(
                "zip entry budget {} is invalid (must be 1..={MAX_ENTRIES_CEILING})",
                budget.max_entries
            ),
        });
    }

    // 容器整体哈希：需要顺序读一遍（不驻留）
    let mut r = reader;
    r.seek(SeekFrom::Start(0))?;
    let container_sha256 = hash_streaming(&mut r, budget)?;
    r.seek(SeekFrom::Start(0))?;

    let mut archive = zip::ZipArchive::new(r).map_err(|e| SourceError::InputCorrupt {
        detail: e.to_string(),
    })?;
    if archive.len() as u32 > budget.max_entries {
        return Err(SourceError::InputLimit {
            detail: format!(
                "zip entry count {} exceeds budget {} (override with --max-entries up to {MAX_ENTRIES_CEILING})",
                archive.len(),
                budget.max_entries
            ),
        });
    }

    let mut notices: Vec<ScanNotice> = Vec::new();
    let mut entries: Vec<EntryIndex> = Vec::new();
    let mut candidates: Vec<(usize, TextScan)> = Vec::new();
    let mut metadata = ContainerMetadata::default();
    let mut total_uncompressed: u64 = 0;
    let mut seen_names: HashMap<String, String> = HashMap::new();

    // 第一遍：按条目流式解压 -> 哈希 + 扫描 + 预算/安全检查
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| SourceError::InputCorrupt {
            detail: e.to_string(),
        })?;
        if file.is_dir() {
            continue;
        }

        // 符号链接和加密条目明确拒绝（R-09）
        if let Some(mode) = file.unix_mode() {
            if mode & 0o170000 == 0o120000 {
                return Err(SourceError::InputCorrupt {
                    detail: format!("zip symlink entry rejected: {}", file.name()),
                });
            }
        }
        if file.encrypted() {
            return Err(SourceError::InputCorrupt {
                detail: format!("zip encrypted entry rejected: {}", file.name()),
            });
        }

        let raw_name = file.name().to_string();
        let name = normalize_zip_entry_name_v1(&raw_name)?;
        if let Some(first_raw_name) = seen_names.insert(name.clone(), raw_name.clone()) {
            return Err(SourceError::InputCorrupt {
                detail: format!(
                    "zip entry name collision after {} normalization: {name:?}; original names {first_raw_name:?} and {raw_name:?}",
                    ZIP_ENTRY_NAME_NORMALIZATION_VERSION
                ),
            });
        }
        let declared = file.size();
        if declared > budget.max_entry_uncompressed {
            return Err(SourceError::InputLimit {
                detail: format!("zip entry {name} size {declared} exceeds per-entry budget"),
            });
        }
        let compressed = file.compressed_size();
        // 压缩比用 u128 交叉相乘精确比较，避免整数除法向下取整放宽阈值
        if compressed > 0 {
            let ratio_ok =
                (declared as u128) <= (compressed as u128) * (budget.max_compression_ratio as u128);
            if !ratio_ok {
                return Err(SourceError::InputLimit {
                    detail: format!("zip entry {name} compression ratio exceeds budget"),
                });
            }
        }

        // main-entry.txt / main_entry.txt / version.txt 元数据：受预算约束的小读取
        // （命名证据：bugreport-format.md 规范用 main-entry.txt，dumpstate.cpp 现行写 main_entry.txt）
        if name == "main-entry.txt" || name == "main_entry.txt" || name == "version.txt" {
            let meta_limit = declared.min(64 * 1024); // 元数据文件独立小上限 64KiB
            if declared > meta_limit {
                return Err(SourceError::InputLimit {
                    detail: format!("zip metadata {name} size {declared} exceeds metadata budget"),
                });
            }
            let mut buf = String::new();
            file.read_to_string(&mut buf)
                .map_err(|e| SourceError::InputCorrupt {
                    detail: format!("zip metadata {name}: {e}"),
                })?;
            let actual_bytes = buf.len() as u64;
            total_uncompressed = total_uncompressed
                .checked_add(actual_bytes)
                .ok_or_else(|| SourceError::InputLimit {
                    detail: "total uncompressed overflow".into(),
                })?;
            if total_uncompressed > budget.max_total_uncompressed {
                return Err(SourceError::InputLimit {
                    detail: format!(
                        "total uncompressed {total_uncompressed} exceeds budget {}",
                        budget.max_total_uncompressed
                    ),
                });
            }
            let sha = sha256_bytes(buf.as_bytes());
            if name == "main-entry.txt" || name == "main_entry.txt" {
                // R3-08/R2-07：收集全部非空行声明（带完整 locator），禁止后值覆盖前值；
                // 文件出现本身记录下来（空声明判定依据）
                metadata.main_meta_files.push(name.clone());
                for (line_idx, raw_line) in buf.lines().enumerate() {
                    let trimmed = raw_line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let normalized = normalize_zip_entry_name_v1(trimmed)?;
                    metadata.declared_main.push(MetaDeclaration {
                        raw: normalized,
                        locator: MetaLocator {
                            entry_name: name.clone(),
                            line_no: line_idx as u64 + 1,
                        },
                    });
                }
            } else {
                // R3-08/R2-07：收集全部 version 声明（带完整 locator）
                metadata.version_meta_files.push(name.clone());
                for (line_idx, raw_line) in buf.lines().enumerate() {
                    let trimmed = raw_line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    metadata.versions.push(MetaDeclaration {
                        raw: trimmed.to_string(),
                        locator: MetaLocator {
                            entry_name: name.clone(),
                            line_no: line_idx as u64 + 1,
                        },
                    });
                }
            }
            entries.push(EntryIndex {
                name: name.clone(),
                uncompressed_size: actual_bytes,
                compressed_size: compressed,
                sha256: sha,
                role: EntryRole::IndexedOnly,
            });
            continue;
        }

        // 流式扫描：获得条目哈希、特征与元数据（预算内）
        let mut entry_budget = budget.clone();
        entry_budget.max_total_bytes = budget.max_entry_uncompressed;
        let scan = scan_reader(&mut file, &entry_budget)?;
        total_uncompressed = total_uncompressed
            .checked_add(scan.total_bytes)
            .ok_or_else(|| SourceError::InputLimit {
                detail: "total uncompressed overflow".into(),
            })?;
        if total_uncompressed > budget.max_total_uncompressed {
            return Err(SourceError::InputLimit {
                detail: format!(
                    "total uncompressed {total_uncompressed} exceeds budget {}",
                    budget.max_total_uncompressed
                ),
            });
        }

        let indexed_only = is_indexed_only(&name);
        let role = if scan.features.is_bug_report() && !indexed_only {
            EntryRole::BugReportCandidate
        } else {
            EntryRole::IndexedOnly
        };
        let entry_sha = scan.sha256;
        if role == EntryRole::BugReportCandidate {
            candidates.push((entries.len(), scan));
        }
        entries.push(EntryIndex {
            name,
            uncompressed_size: declared,
            compressed_size: compressed,
            sha256: entry_sha,
            role,
        });
    }

    // 主条目决议（设计 2.3 / R2-07 typed 校验）
    let main_index = resolve_main_entry(&metadata, &candidates, &entries, &mut notices)?;

    // 主条目角色置 Main
    let mut main_scan: Option<TextScan> = None;
    for (idx, scan) in candidates {
        if idx == main_index {
            entries[idx].role = EntryRole::Main;
            main_scan = Some(scan);
        }
    }
    let scan = main_scan.ok_or_else(|| SourceError::UnsupportedFormat {
        detail: "resolved main entry was not scanned".into(),
    })?;

    Ok(OpenedSource {
        display_name: display_name.to_string(),
        container_kind: ContainerKind::Zip,
        container_sha256,
        entries,
        main_index,
        scan,
        notices,
    })
}

/// 受控读取的 ZIP 主条目内容（M1-1 checkin 抽取边界）。
#[derive(Debug)]
pub struct ZipMainEntry {
    /// 规范化主条目名（'/' 分隔；checkin provenance entry_name 口径）。
    pub name: String,
    /// 解压内容（已按索引字节数与 SHA-256 对账）。
    pub bytes: Vec<u8>,
    /// 内容 SHA-256（与条目索引一致；来源 ID 由此派生，不取容器哈希）。
    pub sha256: [u8; 32],
}

/// 受控读取 ZIP 主条目（M1-1）：按 `open_zip` 既定规则（R2-07/R2-10）
/// 定位唯一主报告，再流式解压该条目并以索引声明的字节数与 SHA-256 对账。
///
/// 第二遍回定位按 `normalize_zip_entry_name_v1` 规范化名对账索引名，
/// 不用未规范化名称匹配（open_zip 已拒绝规范化后重名，匹配唯一）；
/// 读取上限 = 索引声明字节数 + 1（open_zip 已校验条目/总解压/压缩比预算），
/// 不无界 `read_to_end`；字节数或哈希对账失败给确定 INPUT_CORRUPT。
pub fn read_zip_main_entry<R: Read + Seek>(
    mut reader: R,
    display_name: &str,
    budget: &SourceBudget,
) -> Result<ZipMainEntry, SourceError> {
    reader.seek(SeekFrom::Start(0))?;
    let opened = open_zip(&mut reader, display_name, budget)?;
    let main = &opened.entries[opened.main_index];
    let name = main.name.clone();
    let expected_size = main.uncompressed_size;
    let expected_sha = main.sha256;

    // 第二遍：按规范化名回定位同一主条目
    reader.seek(SeekFrom::Start(0))?;
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| SourceError::InputCorrupt {
        detail: e.to_string(),
    })?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| SourceError::InputCorrupt {
            detail: e.to_string(),
        })?;
        if file.is_dir() {
            continue;
        }
        let normalized = normalize_zip_entry_name_v1(file.name())?;
        if normalized != name {
            continue;
        }
        // 受控读取：上限 = 索引声明字节数 + 1（超出即对账失败）
        let mut bytes: Vec<u8> = Vec::with_capacity((expected_size + 1).min(1 << 20) as usize);
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let want = (expected_size + 1 - bytes.len() as u64).min(chunk.len() as u64) as usize;
            if want == 0 {
                break;
            }
            let n = file.read(&mut chunk[..want])?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..n]);
        }
        if bytes.len() as u64 != expected_size {
            return Err(SourceError::InputCorrupt {
                detail: format!(
                    "zip main entry {name} byte count mismatch: decompressed {} bytes, index declares {expected_size}",
                    bytes.len()
                ),
            });
        }
        let sha = sha256_bytes(&bytes);
        if sha != expected_sha {
            return Err(SourceError::InputCorrupt {
                detail: format!(
                    "zip main entry {name} sha256 mismatch: decompressed content does not reconcile with entry index"
                ),
            });
        }
        return Ok(ZipMainEntry {
            name,
            bytes,
            sha256: sha,
        });
    }
    Err(SourceError::InputCorrupt {
        detail: format!("resolved main entry {name} not found while re-reading archive"),
    })
}

/// 受控读取主报告原始字节（TXT 或 ZIP 主条目）。
#[derive(Debug)]
pub struct MainEntryBytes {
    pub name: String,
    pub bytes: Vec<u8>,
    pub sha256: [u8; 32],
    pub is_zip: bool,
}

fn zip_budget_for_compressed_container(budget: &SourceBudget, compressed_len: u64) -> SourceBudget {
    let mut zb = budget.clone();
    // `max_total_bytes` 是文本/解压内容预算；ZIP 容器本身只经流式哈希读取，不整读进内存，
    // 也不让压缩包体积触发文本 `max_total_bytes` 上限（解压总预算仍由 open_zip 校验）。
    zb.max_total_bytes = zb.max_total_bytes.max(compressed_len);
    zb
}

/// 流式受控读取主条目：TXT 限 `max_total_bytes` 读取；ZIP 经 `File` + `open_zip` +
/// `read_zip_main_entry`（条目大小与 SHA-256 对账），不整读压缩容器进内存。
pub fn read_main_entry_bytes(
    path: &Path,
    budget: &SourceBudget,
) -> Result<MainEntryBytes, SourceError> {
    use std::io::Read as _;
    let display_name = crate::source_display_name(path);
    let mut file = std::fs::File::open(path)?;
    let mut head = [0u8; 4];
    let n = file.read(&mut head)?;
    if n == 0 {
        return Err(SourceError::InputCorrupt {
            detail: "empty file".to_string(),
        });
    }
    match sniff_kind(&head[..n])? {
        ContainerKind::Text => {
            file.seek(SeekFrom::Start(0))?;
            let mut bytes = Vec::new();
            (&mut file)
                .take(budget.max_total_bytes.saturating_add(1))
                .read_to_end(&mut bytes)?;
            if bytes.is_empty() {
                return Err(SourceError::InputCorrupt {
                    detail: "empty file".to_string(),
                });
            }
            if bytes.len() as u64 > budget.max_total_bytes {
                let size = file
                    .metadata()
                    .map(|m| m.len())
                    .unwrap_or(bytes.len() as u64)
                    .max(bytes.len() as u64);
                return Err(SourceError::InputLimit {
                    detail: format!(
                        "input size {size} exceeds budget {}",
                        budget.max_total_bytes
                    ),
                });
            }
            let sha256 = sha256_bytes(&bytes);
            Ok(MainEntryBytes {
                name: display_name,
                bytes,
                sha256,
                is_zip: false,
            })
        }
        ContainerKind::Zip => {
            let flen = file.metadata()?.len();
            let zb = zip_budget_for_compressed_container(budget, flen);
            file.seek(SeekFrom::Start(0))?;
            let main = read_zip_main_entry(&mut file, &display_name, &zb)?;
            Ok(MainEntryBytes {
                name: main.name,
                bytes: main.bytes,
                sha256: main.sha256,
                is_zip: true,
            })
        }
    }
}

/// 受控读取的一个 ZIP 附加条目。
#[derive(Debug, Clone)]
pub struct ZipNamedEntry {
    pub name: String,
    pub bytes: Vec<u8>,
    pub sha256: [u8; 32],
}

/// 选择性 ZIP 条目读取结果：`entries` 按规范化名升序，`index` 为 open_zip 全量索引。
#[derive(Debug, Clone)]
pub struct ZipSelectedEntries {
    pub entries: Vec<ZipNamedEntry>,
    pub index: Vec<EntryIndex>,
}

/// 按规范化条目名集合选择性读取多个 ZIP 条目（仅返回索引中存在的条目）。
/// 复用 `open_zip` 预算/路径规范化与索引，逐条目按索引字节数 + SHA-256 对账，
/// 并施加独立 `total_read_budget` 总读取预算；缺失条目安全略过。
pub fn read_zip_selected_entries(
    path: &Path,
    names: &std::collections::BTreeSet<String>,
    budget: &SourceBudget,
    total_read_budget: u64,
) -> Result<ZipSelectedEntries, SourceError> {
    read_zip_selected_impl(path, Some(names), None, budget, total_read_budget)
}

/// 按 `(规范化条目名, 声明解压字节数)` 选择器选择性读取 ZIP 条目：按名升序确定性挑选，
/// 最多 `max_selected` 个条目，声明总字节不超过 `total_read_budget`；同样逐条目对账
/// 字节数与 SHA-256 并返回全量索引（供调用方做组统计而无需重复 open_zip）。
pub fn read_zip_selected_matching(
    path: &Path,
    selector: impl Fn(&str, u64) -> bool,
    max_selected: usize,
    budget: &SourceBudget,
    total_read_budget: u64,
) -> Result<ZipSelectedEntries, SourceError> {
    let f = |name: &str, size: u64| selector(name, size);
    read_zip_selected_impl(
        path,
        None,
        Some((&f, max_selected)),
        budget,
        total_read_budget,
    )
}

type SelectedEntryFilter<'a> = (&'a dyn Fn(&str, u64) -> bool, usize);

fn read_zip_selected_impl(
    path: &Path,
    names: Option<&std::collections::BTreeSet<String>>,
    matching: Option<SelectedEntryFilter<'_>>,
    budget: &SourceBudget,
    total_read_budget: u64,
) -> Result<ZipSelectedEntries, SourceError> {
    use std::io::Read as _;
    let display_name = crate::source_display_name(path);
    let mut file = std::fs::File::open(path)?;
    let mut head = [0u8; 4];
    let n = file.read(&mut head)?;
    if n == 0 {
        return Err(SourceError::InputCorrupt {
            detail: "empty file".to_string(),
        });
    }
    if sniff_kind(&head[..n])? != ContainerKind::Zip {
        return Err(SourceError::UnsupportedFormat {
            detail: format!("{display_name} is not a ZIP container"),
        });
    }
    let flen = file.metadata()?.len();
    let zb = zip_budget_for_compressed_container(budget, flen);
    file.seek(SeekFrom::Start(0))?;
    let opened = open_zip(&mut file, &display_name, &zb)?;

    let mut wanted: BTreeMap<String, (u64, [u8; 32])> = BTreeMap::new();
    if let Some(names) = names {
        let by_name: HashMap<&str, &EntryIndex> = opened
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e))
            .collect();
        for raw in names {
            let norm = normalize_zip_entry_name_v1(raw)?;
            if let Some(idx) = by_name.get(norm.as_str()) {
                wanted.insert(norm, (idx.uncompressed_size, idx.sha256));
            }
        }
    } else if let Some((selector, max_selected)) = matching {
        let mut sorted: Vec<&EntryIndex> = opened.entries.iter().collect();
        sorted.sort_by(|a, b| a.name.cmp(&b.name));
        let mut sum: u64 = 0;
        for e in sorted {
            if wanted.len() >= max_selected {
                break;
            }
            if selector(&e.name, e.uncompressed_size) {
                let next_sum = sum.saturating_add(e.uncompressed_size);
                if next_sum > total_read_budget {
                    continue;
                }
                sum = next_sum;
                wanted.insert(e.name.clone(), (e.uncompressed_size, e.sha256));
            }
        }
    }
    let sum_size: u64 = wanted.values().map(|(s, _)| *s).sum();
    if sum_size > total_read_budget {
        return Err(SourceError::InputLimit {
            detail: format!(
                "selected zip entries declared bytes {sum_size} exceed total read budget {total_read_budget}"
            ),
        });
    }

    file.seek(SeekFrom::Start(0))?;
    let mut archive = zip::ZipArchive::new(&mut file).map_err(|e| SourceError::InputCorrupt {
        detail: e.to_string(),
    })?;
    let mut found: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total_read: u64 = 0;
    for i in 0..archive.len() {
        if found.len() == wanted.len() {
            break;
        }
        let mut zf = archive.by_index(i).map_err(|e| SourceError::InputCorrupt {
            detail: e.to_string(),
        })?;
        if zf.is_dir() {
            continue;
        }
        let norm = normalize_zip_entry_name_v1(zf.name())?;
        let Some((expected_size, expected_sha)) = wanted.get(&norm) else {
            continue;
        };
        if found.contains_key(&norm) {
            continue;
        }
        let mut bytes: Vec<u8> = Vec::with_capacity((*expected_size + 1).min(1 << 20) as usize);
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let want = (*expected_size + 1)
                .saturating_sub(bytes.len() as u64)
                .min(chunk.len() as u64) as usize;
            if want == 0 {
                break;
            }
            let r = zf.read(&mut chunk[..want])?;
            if r == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..r]);
        }
        if bytes.len() as u64 != *expected_size {
            return Err(SourceError::InputCorrupt {
                detail: format!(
                    "zip selected entry {norm} byte count mismatch: decompressed {} bytes, index declares {expected_size}",
                    bytes.len()
                ),
            });
        }
        let sha = sha256_bytes(&bytes);
        if &sha != expected_sha {
            return Err(SourceError::InputCorrupt {
                detail: format!("zip selected entry {norm} sha256 mismatch"),
            });
        }
        total_read = total_read.saturating_add(bytes.len() as u64);
        if total_read > total_read_budget {
            return Err(SourceError::InputLimit {
                detail: format!(
                    "selected zip entries read {total_read} exceeds total read budget {total_read_budget}"
                ),
            });
        }
        found.insert(norm, bytes);
    }
    let entries: Vec<ZipNamedEntry> = wanted
        .keys()
        .map(|name| {
            let bytes = found
                .get(name)
                .cloned()
                .ok_or_else(|| SourceError::InputCorrupt {
                    detail: format!("selected zip entry {name} not found while re-reading archive"),
                })?;
            Ok(ZipNamedEntry {
                name: name.clone(),
                sha256: sha256_bytes(&bytes),
                bytes,
            })
        })
        .collect::<Result<Vec<_>, SourceError>>()?;
    Ok(ZipSelectedEntries {
        entries,
        index: opened.entries,
    })
}

/// proto/、FS/、tombstone 及其他归档资源：只索引（设计 2.2）。
fn is_indexed_only(name: &str) -> bool {
    name.starts_with("proto/")
        || name.starts_with("FS/")
        || name.contains("tombstone")
        || name.ends_with(".jar")
        || name.ends_with(".so")
        || name.ends_with(".pb")
}

/// 主报告决议（设计 2.3 / R2-07 typed 校验）：typed 元数据校验先行
/// （version.txt 单值语义、登记词表、版本/布局交叉检查），再按
/// 显式声明优先、否则唯一高置信候选；歧义/缺失/声明冲突必须报告。
/// 候选回退仅限 v0（无 version.txt）；version.txt 已登记而 main 声明文件
/// 均缺失给确定 INPUT_CORRUPT（R2-07 策略 B，2026-11-05）。
///
/// R3-08/R2-07：声明收集全部行（带完整 locator）——完全重复的 main 声明
/// 视为一致并记 notice（不静默覆盖）；相互冲突的声明报
/// `AMBIGUOUS_MAIN_ENTRY`（含双方来源定位），不得静默取第一个或最后一个；
/// 空声明给确定错误，不回退候选选择。
fn resolve_main_entry(
    metadata: &ContainerMetadata,
    candidates: &[(usize, TextScan)],
    entries: &[EntryIndex],
    notices: &mut Vec<ScanNotice>,
) -> Result<usize, SourceError> {
    let declared_version = validate_version_declarations(metadata, notices)?;
    validate_version_layout(declared_version, entries)?;

    let sources = metadata.main_declaration_sources();
    if !metadata.main_meta_files.is_empty() && sources.is_empty() {
        return Err(SourceError::InputCorrupt {
            detail: format!(
                "empty main-entry declaration: {} present but contains no non-blank line",
                metadata.main_meta_files.join(", ")
            ),
        });
    }
    // 策略 B（2026-11-05 定稿）：version.txt 已登记（v1/v2）的容器必须有显式
    // main 声明；main-entry.txt / main_entry.txt 均缺失给确定 INPUT_CORRUPT，
    // 不得回退候选选择。仅 v0（无 version.txt）保留唯一候选回退。
    if metadata.main_meta_files.is_empty() && declared_version.is_some() {
        let (value, loc) = metadata
            .versions
            .first()
            .map(|d| (d.raw.as_str(), d.locator.to_string()))
            .unwrap_or(("?", "version.txt".to_string()));
        return Err(SourceError::InputCorrupt {
            detail: format!(
                "missing main-entry declaration: {loc} declares format version {value:?} but neither main-entry.txt nor main_entry.txt is present in the archive; candidate fallback is only allowed for v0 containers without version.txt"
            ),
        });
    }
    match sources.len() {
        0 => {}
        1 => {
            let (name, locs) = sources.iter().next().unwrap();
            if locs.len() > 1 {
                notices.push(ScanNotice {
                    line_no: None,
                    kind: NoticeKind::LayoutNoticed {
                        detail: format!(
                            "duplicate main-entry declarations collapsed: {name} ({} lines)",
                            locs.len()
                        ),
                    },
                });
            }
            let idx = entries
                .iter()
                .position(|e| e.name == **name)
                .ok_or_else(|| SourceError::InputCorrupt {
                    detail: format!(
                        "declared main entry {name} ({}) not found in archive",
                        locs[0]
                    ),
                })?;
            // 声明的主条目必须是有效 bugreport 候选（R-09：元数据矛盾检查）
            if !candidates.iter().any(|(ci, _)| *ci == idx) {
                return Err(SourceError::InputCorrupt {
                    detail: format!(
                        "declared main entry {name} ({}) is not a valid bug report candidate (metadata contradiction)",
                        locs[0]
                    ),
                });
            }
            return Ok(idx);
        }
        _ => {
            return Err(SourceError::AmbiguousMainEntry {
                candidates: sources
                    .iter()
                    .map(|(name, locs)| format!("{name} ({})", locs[0]))
                    .collect(),
            });
        }
    }
    match candidates.len() {
        0 => Err(SourceError::UnsupportedFormat {
            detail: "archive did not contain a valid bug report".into(),
        }),
        1 => Ok(candidates[0].0),
        _ => Err(SourceError::AmbiguousMainEntry {
            candidates: candidates
                .iter()
                .map(|(i, _)| entries[*i].name.clone())
                .collect(),
        }),
    }
}

/// R2-07：version.txt 声明校验。
///
/// 官方单值语义（bugreport-format.md 解析算法 `version = read("version.txt")`）：
/// - 无 version.txt → v0（Ok(None)）；
/// - 文件存在但无非空行 → `INPUT_CORRUPT`（空声明）；
/// - 多个不同值 → `INPUT_CORRUPT`（冲突，双方 locator 定位）；
/// - 重复同值 → 折叠为一个 + notice（保守接受，记录而非静默）；
/// - 未登记值（含规范明示为开放集的 dev/中间版本）→ `UNSUPPORTED_VERSION`。
fn validate_version_declarations(
    metadata: &ContainerMetadata,
    notices: &mut Vec<ScanNotice>,
) -> Result<Option<FormatVersion>, SourceError> {
    if metadata.version_meta_files.is_empty() {
        return Ok(None);
    }
    let sources = metadata.version_declaration_sources();
    if sources.is_empty() {
        return Err(SourceError::InputCorrupt {
            detail: format!(
                "empty version declaration: {} present but contains no non-blank line",
                metadata.version_meta_files.join(", ")
            ),
        });
    }
    if sources.len() > 1 {
        let parts: Vec<String> = sources
            .iter()
            .map(|(value, locs)| format!("{value:?} ({})", locs[0]))
            .collect();
        return Err(SourceError::InputCorrupt {
            detail: format!("conflicting version declarations: {}", parts.join(" vs ")),
        });
    }
    let (value, locs) = sources.iter().next().unwrap();
    if locs.len() > 1 {
        notices.push(ScanNotice {
            line_no: None,
            kind: NoticeKind::LayoutNoticed {
                detail: format!(
                    "duplicate version declarations collapsed: {value} ({} lines)",
                    locs.len()
                ),
            },
        });
    }
    match FormatVersion::parse_registered(value) {
        Some(v) => Ok(Some(v)),
        None => Err(SourceError::UnsupportedVersion {
            detail: format!(
                "unsupported bugreport format version {value:?} at {} (registered file values: \"1.0\", \"2.0\"; AOSP bugreport-format.md)",
                locs[0]
            ),
        }),
    }
}

/// R2-07：版本/布局交叉检查（证据：`proto/` 布局引入于格式 2.0，
/// bugreport-format.md "Version 2.0 … files will be stored in proto/…"）。
fn validate_version_layout(
    declared: Option<FormatVersion>,
    entries: &[EntryIndex],
) -> Result<(), SourceError> {
    if declared == Some(FormatVersion::V1_0) && entries.iter().any(|e| e.name.starts_with("proto/"))
    {
        return Err(SourceError::InputCorrupt {
            detail: "version/layout contradiction: proto/ entries present in a 1.0-format container (proto/ layout introduced in format 2.0, AOSP bugreport-format.md)".into(),
        });
    }
    Ok(())
}

#[derive(Debug)]
pub struct CheckinEntryBytes {
    pub name: String,
    pub bytes: Vec<u8>,
    pub sha256: [u8; 32],
    pub meta: crate::metadata::BugReportMeta,
    pub is_bare: bool,
}

/// Read only the checkin body while hashing/scanning the complete main report.
pub fn read_checkin_entry_bytes(
    path: &Path,
    budget: &SourceBudget,
) -> Result<CheckinEntryBytes, SourceError> {
    if let Some(entry) = read_declared_zip_section(path, budget, "CHECKIN BATTERYSTATS")? {
        return Ok(entry);
    }
    let main = read_main_entry_bytes(path, budget)?;
    let scan = scan_reader(main.bytes.as_slice(), budget)?;
    if scan.features.is_bug_report() {
        let (start, end) =
            crate::checkin_byte_range(&scan).ok_or_else(|| SourceError::UnsupportedFormat {
                detail: "bug report has no CHECKIN BATTERYSTATS section".into(),
            })?;
        return Ok(CheckinEntryBytes {
            name: main.name,
            bytes: main.bytes[start as usize..end as usize].to_vec(),
            sha256: main.sha256,
            meta: scan.meta,
            is_bare: false,
        });
    }
    Ok(CheckinEntryBytes {
        name: main.name,
        bytes: main.bytes,
        sha256: main.sha256,
        meta: scan.meta,
        is_bare: true,
    })
}

/// Read history records from CHECKIN BATTERYSTATS while preserving the complete main-report source hash.
pub fn read_history_entry_bytes(
    path: &Path,
    budget: &SourceBudget,
) -> Result<CheckinEntryBytes, SourceError> {
    let entry = read_checkin_entry_bytes(path, budget)?;
    if !entry.is_bare
        && !entry.bytes.windows(4).any(|window| window == b"9,h,")
        && !entry.bytes.windows(6).any(|window| window == b"9,hsp,")
    {
        return Err(SourceError::UnsupportedFormat {
            detail: "bug report CHECKIN BATTERYSTATS section has no history records".into(),
        });
    }
    Ok(entry)
}

fn read_declared_zip_section(
    path: &Path,
    budget: &SourceBudget,
    section_needle: &str,
) -> Result<Option<CheckinEntryBytes>, SourceError> {
    let mut file = std::fs::File::open(path)?;
    let mut head = [0u8; 4];
    let n = file.read(&mut head)?;
    if n == 0 || sniff_kind(&head[..n])? != ContainerKind::Zip {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(0))?;
    let mut archive = zip::ZipArchive::new(&mut file).map_err(|e| SourceError::InputCorrupt {
        detail: e.to_string(),
    })?;
    if archive.len() as u64 > budget.max_entries as u64 {
        return Err(SourceError::InputLimit {
            detail: format!(
                "zip entry count {} exceeds budget {}",
                archive.len(),
                budget.max_entries
            ),
        });
    }
    let mut metadata = ContainerMetadata::default();
    let mut entries: Vec<EntryIndex> = Vec::new();
    let mut zip_indices = Vec::new();
    let mut seen_names = HashMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| SourceError::InputCorrupt {
            detail: e.to_string(),
        })?;
        if entry.is_dir() {
            continue;
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
            || entry.encrypted()
        {
            return Err(SourceError::InputCorrupt {
                detail: format!("zip symlink/encrypted entry rejected: {}", entry.name()),
            });
        }
        let raw_name = entry.name().to_string();
        let name = normalize_zip_entry_name_v1(&raw_name)?;
        if seen_names.insert(name.clone(), raw_name.clone()).is_some() {
            return Err(SourceError::InputCorrupt {
                detail: format!("zip entry name collision after normalization: {name}"),
            });
        }
        let declared = entry.size();
        let compressed = entry.compressed_size();
        let is_meta = matches!(
            name.as_str(),
            "main-entry.txt" | "main_entry.txt" | "version.txt"
        );
        if is_meta {
            if declared > 64 * 1024 {
                return Err(SourceError::InputLimit {
                    detail: format!("zip metadata {name} exceeds 64 KiB"),
                });
            }
            let mut text = String::new();
            entry.read_to_string(&mut text)?;
            if name == "version.txt" {
                metadata.version_meta_files.push(name.clone());
            } else {
                metadata.main_meta_files.push(name.clone());
            }
            for (line_idx, line) in text.lines().enumerate() {
                let value = line.trim();
                if value.is_empty() {
                    continue;
                }
                let declaration = MetaDeclaration {
                    raw: if name == "version.txt" {
                        value.to_string()
                    } else {
                        normalize_zip_entry_name_v1(value)?
                    },
                    locator: MetaLocator {
                        entry_name: name.clone(),
                        line_no: line_idx as u64 + 1,
                    },
                };
                if name == "version.txt" {
                    metadata.versions.push(declaration);
                } else {
                    metadata.declared_main.push(declaration);
                }
            }
        }
        entries.push(EntryIndex {
            name,
            uncompressed_size: declared,
            compressed_size: compressed,
            sha256: [0; 32],
            role: EntryRole::IndexedOnly,
        });
        zip_indices.push(i);
    }
    if metadata.main_meta_files.is_empty() && metadata.version_meta_files.is_empty() {
        return Ok(None);
    }
    let mut notices = Vec::new();
    let version = validate_version_declarations(&metadata, &mut notices)?;
    validate_version_layout(version, &entries)?;
    let sources = metadata.main_declaration_sources();
    if metadata.main_meta_files.is_empty() && version.is_some() {
        return Err(SourceError::InputCorrupt {
            detail: "missing main-entry declaration for versioned ZIP".into(),
        });
    }
    if sources.is_empty() {
        return Err(SourceError::InputCorrupt {
            detail: "empty main-entry declaration".into(),
        });
    }
    if sources.len() != 1 {
        return Err(SourceError::AmbiguousMainEntry {
            candidates: sources.keys().map(|name| (*name).to_string()).collect(),
        });
    }
    let name = (*sources.keys().next().unwrap()).to_string();
    let main_index = entries
        .iter()
        .position(|entry| entry.name == name)
        .ok_or_else(|| SourceError::InputCorrupt {
            detail: format!("declared main entry {name} not found in archive"),
        })?;
    let declared_size = entries[main_index].uncompressed_size;
    let compressed_size = entries[main_index].compressed_size;
    if compressed_size > 0
        && declared_size as u128 > compressed_size as u128 * budget.max_compression_ratio as u128
    {
        return Err(SourceError::InputLimit {
            detail: format!("zip entry {name} compression ratio exceeds budget"),
        });
    }
    let mut scan_budget = budget.clone();
    scan_budget.max_total_bytes = budget.max_total_uncompressed;
    let mut main =
        archive
            .by_index(zip_indices[main_index])
            .map_err(|e| SourceError::InputCorrupt {
                detail: e.to_string(),
            })?;
    let scan = scan_reader(&mut main, &scan_budget)?;
    if scan.total_bytes != declared_size {
        return Err(SourceError::InputCorrupt {
            detail: format!("zip main entry {name} byte count mismatch"),
        });
    }
    if !scan.features.is_bug_report() {
        return Err(SourceError::InputCorrupt {
            detail: format!("declared main entry {name} is not a valid bug report"),
        });
    }
    let Some((start, end)) = scan
        .sections
        .find_containing(section_needle)
        .map(|section| (section.body_start_byte, section.body_end_byte))
    else {
        if section_needle == "HISTORY" {
            return Ok(None);
        }
        return Err(SourceError::UnsupportedFormat {
            detail: format!("bug report has no {section_needle} section"),
        });
    };
    let length = end
        .checked_sub(start)
        .ok_or_else(|| SourceError::InputCorrupt {
            detail: "invalid checkin byte range".into(),
        })?;
    if length > budget.max_entry_uncompressed {
        return Err(SourceError::InputLimit {
            detail: format!(
                "checkin section size {length} exceeds materialization budget {}",
                budget.max_entry_uncompressed
            ),
        });
    }
    drop(main);
    let mut main =
        archive
            .by_index(zip_indices[main_index])
            .map_err(|e| SourceError::InputCorrupt {
                detail: e.to_string(),
            })?;
    let mut remaining = start;
    let mut chunk = [0u8; 64 * 1024];
    while remaining > 0 {
        let want = remaining.min(chunk.len() as u64) as usize;
        let read = main.read(&mut chunk[..want])?;
        if read == 0 {
            return Err(SourceError::InputCorrupt {
                detail: "unexpected EOF before checkin section".into(),
            });
        }
        remaining -= read as u64;
    }
    let mut bytes = Vec::with_capacity(length.min(16 * 1024 * 1024) as usize);
    main.take(length).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != length {
        return Err(SourceError::InputCorrupt {
            detail: "unexpected EOF inside checkin section".into(),
        });
    }
    if section_needle == "HISTORY" && !bytes.windows(6).any(|window| window == b",vers,") {
        if let Some(vers_line) = scan.vers_line {
            let mut with_version = vers_line.into_bytes();
            with_version.push(b'\n');
            with_version.extend_from_slice(&bytes);
            bytes = with_version;
        }
    }
    Ok(Some(CheckinEntryBytes {
        name,
        bytes,
        sha256: scan.sha256,
        meta: scan.meta,
        is_bare: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    use crate::budget::DEFAULT_MAX_ENTRIES;
    use crate::scan::checkin_byte_range;

    const SAMPLE: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,l,vers,21,21,21\n\
9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400\n\
------ SECTION DUMPSYS ------\n\
some dump content\n";

    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::SimpleFileOptions = Default::default();
            for (name, content) in files {
                writer.start_file(*name, opts).unwrap();
                writer.write_all(content).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    /// 1 个合法主报告 + `extra` 个无关小条目（用于条目预算边界）。
    fn make_zip_with_entry_count(extra: usize) -> Vec<u8> {
        use std::io::Write;
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::SimpleFileOptions = Default::default();
            writer.start_file("bugreport.txt", opts).unwrap();
            writer.write_all(SAMPLE.as_bytes()).unwrap();
            for i in 0..extra {
                writer
                    .start_file(format!("extra/{i:05}.txt"), opts)
                    .unwrap();
                writer.write_all(b"x\n").unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn text_container_parses() {
        let budget = SourceBudget::default();
        let opened = open_text(SAMPLE.as_bytes(), "a.txt", &budget).unwrap();
        assert_eq!(opened.container_kind, ContainerKind::Text);
        assert!(opened.scan.features.is_bug_report());
        assert!(opened.scan.checkin.is_some());
    }

    #[test]
    fn flexible_whitespace_fingerprint_text_accepted() {
        // R3-07：完整入口反例——灵活空白 fingerprint 不再返回 UNSUPPORTED_FORMAT
        let sample = SAMPLE.replacen("Build fingerprint:", "Build   fingerprint:", 1);
        let budget = SourceBudget::default();
        let opened = open_text(sample.as_bytes(), "a.txt", &budget).unwrap();
        assert!(opened.scan.features.is_bug_report());
        assert_eq!(
            opened.scan.meta.build_fingerprint.as_deref(),
            Some("google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys")
        );
    }

    #[test]
    fn flexible_whitespace_fingerprint_zip_accepted() {
        // R3-07：ZIP 入口同样接受灵活空白
        let sample = SAMPLE.replacen("Build fingerprint:", "Build\t fingerprint:", 1);
        let budget = SourceBudget::default();
        let zip_bytes = make_zip(&[("bugreport.txt", sample.as_bytes())]);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap();
        assert!(opened.scan.features.is_bug_report());
        assert!(opened.scan.meta.build_fingerprint.is_some());
    }

    #[test]
    fn fingerprint_missing_means_not_bugreport() {
        // R3-07：缺 fingerprint 特征 → 整体不是 bugreport
        let sample = SAMPLE.replacen(
            "Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n",
            "",
            1,
        );
        let budget = SourceBudget::default();
        let err = open_text(sample.as_bytes(), "a.txt", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
    }

    // ── R2-03：fingerprint 识别链完整入口负例（2026-11-04）──
    // 三特征（dumpstate／fingerprint／section）同时成立的要求不变；
    // 以下均断言完整入口结果（open_text／open_zip），不只断言 meta 字段。
    // 正常单空格输入行为由 text_container_parses／flexible_whitespace_* 保持不变。

    /// 空 fingerprint（`''`）→ 不构成特征 → 完整入口拒绝（TXT 与 ZIP 一致）。
    #[test]
    fn empty_fingerprint_rejected_at_entry() {
        let sample = SAMPLE.replacen(
            "Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'",
            "Build fingerprint: ''",
            1,
        );
        let budget = SourceBudget::default();
        let err = open_text(sample.as_bytes(), "a.txt", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        let zip_bytes = make_zip(&[("bugreport.txt", sample.as_bytes())]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
    }

    /// 缺引号 fingerprint → 不构成特征 → 完整入口拒绝（TXT 与 ZIP 一致）。
    #[test]
    fn unquoted_fingerprint_rejected_at_entry() {
        let sample = SAMPLE.replacen(
            "Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'",
            "Build fingerprint: google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys",
            1,
        );
        let budget = SourceBudget::default();
        let err = open_text(sample.as_bytes(), "a.txt", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        let zip_bytes = make_zip(&[("bugreport.txt", sample.as_bytes())]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
    }

    /// 缺 dumpstate → 三特征不齐 → 完整入口拒绝。
    #[test]
    fn missing_dumpstate_rejected_at_entry() {
        // R2-03 审核返修 A：缺 dumpstate 的 TXT 与 ZIP 完整入口都必须拒绝
        let sample = SAMPLE.replacen("== dumpstate: 2015-05-28 19:50:27\n", "", 1);
        let budget = SourceBudget::default();
        let err = open_text(sample.as_bytes(), "a.txt", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        let zip_bytes = make_zip(&[("bugreport.txt", sample.as_bytes())]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
    }

    /// 缺 section 头（全部）→ 三特征不齐 → 完整入口拒绝。
    #[test]
    fn missing_section_rejected_at_entry() {
        let sample = SAMPLE
            .replace(
                "------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n",
                "",
            )
            .replace("------ SECTION DUMPSYS ------\n", "");
        let budget = SourceBudget::default();
        let err = open_text(sample.as_bytes(), "a.txt", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        // 任意文本不得被扩大成可识别（fingerprint+dumpstate 无 section 同样拒绝）
        let no_section = SAMPLE
            .replace(
                "------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n",
                "",
            )
            .replace("------ SECTION DUMPSYS ------\n", "");
        let zip_bytes = make_zip(&[("bugreport.txt", no_section.as_bytes())]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
    }

    #[test]
    fn zip_and_text_agree_on_scan() {
        let budget = SourceBudget::default();
        let text = open_text(SAMPLE.as_bytes(), "a.txt", &budget).unwrap();
        let zip_bytes = make_zip(&[("bugreport.txt", SAMPLE.as_bytes())]);
        let zipped = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap();

        assert_eq!(text.scan.meta, zipped.scan.meta);
        assert_eq!(text.scan.sections, zipped.scan.sections);
        assert_eq!(
            checkin_byte_range(&text.scan),
            checkin_byte_range(&zipped.scan)
        );
        assert_eq!(text.scan.sha256, zipped.scan.sha256);
    }

    #[test]
    fn declared_main_entry_wins() {
        let budget = SourceBudget::default();
        let zip_bytes = make_zip(&[
            ("main-entry.txt", b"nested/real.txt\n"),
            ("nested/real.txt", SAMPLE.as_bytes()),
            ("other.txt", SAMPLE.as_bytes()),
        ]);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap();
        assert_eq!(opened.entries[opened.main_index].name, "nested/real.txt");
    }

    #[test]
    fn ambiguous_candidates_reported() {
        let budget = SourceBudget::default();
        let zip_bytes = make_zip(&[
            ("one.txt", SAMPLE.as_bytes()),
            ("two.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert!(matches!(err, SourceError::AmbiguousMainEntry { .. }));
    }

    #[test]
    fn missing_declared_main_reported() {
        let budget = SourceBudget::default();
        let zip_bytes = make_zip(&[
            ("main-entry.txt", b"nope.txt\n"),
            ("x.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert!(matches!(err, SourceError::InputCorrupt { .. }));
    }

    #[test]
    fn no_bug_report_in_zip() {
        let budget = SourceBudget::default();
        let zip_bytes = make_zip(&[("readme.txt", b"hello\n")]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
    }

    #[test]
    fn path_traversal_rejected() {
        let budget = SourceBudget::default();
        let zip_bytes = make_zip(&[("../evil.txt", SAMPLE.as_bytes())]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert!(matches!(err, SourceError::InputCorrupt { .. }));
    }

    // ── P1-6：ZIP 条目预算（默认 65,535 / 显式上限 262,144） ──

    #[test]
    fn budget_entry_constants_frozen() {
        assert_eq!(SourceBudget::default().max_entries, 65_535);
        assert_eq!(DEFAULT_MAX_ENTRIES, 65_535);
        assert_eq!(MAX_ENTRIES_CEILING, 262_144);
    }

    #[test]
    fn default_budget_accepts_4097_entry_zip() {
        let budget = SourceBudget::default();
        let zip_bytes = make_zip_with_entry_count(4096);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap();
        assert_eq!(opened.entries.len(), 4097);
        assert_eq!(opened.entries[opened.main_index].name, "bugreport.txt");
    }

    #[test]
    fn explicit_4096_budget_rejects_4097_entry_zip() {
        let budget = SourceBudget {
            max_entries: 4096,
            ..Default::default()
        };
        let zip_bytes = make_zip_with_entry_count(4096);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        let SourceError::InputLimit { detail } = err else {
            panic!("expected INPUT_LIMIT");
        };
        assert!(detail.contains("4097"), "{detail}");
        assert!(detail.contains("4096"), "{detail}");
    }

    #[test]
    fn zero_or_above_ceiling_entry_budget_rejected_defensively() {
        let zip_bytes = make_zip(&[("bugreport.txt", SAMPLE.as_bytes())]);
        for max_entries in [0, MAX_ENTRIES_CEILING + 1] {
            let budget = SourceBudget {
                max_entries,
                ..Default::default()
            };
            let err = open_zip(Cursor::new(zip_bytes.clone()), "a.zip", &budget).unwrap_err();
            assert_eq!(err.code(), "INPUT_LIMIT", "max_entries={max_entries}");
        }
    }

    #[test]
    fn compression_ratio_budget_rejects_high_ratio_entry() {
        // 1 MiB 全零 deflate 后压缩比远超 200：zip bomb 防护不得放松
        let zeros = vec![0u8; 1024 * 1024];
        let zip_bytes = make_zip(&[("bomb.txt", &zeros)]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "INPUT_LIMIT");
    }

    #[test]
    fn total_uncompressed_budget_rejected_across_entries() {
        let first = [b'a'; 100];
        let second = [b'b'; 100];
        let zip_bytes = make_zip(&[("a.txt", &first), ("b.txt", &second)]);
        let budget = SourceBudget {
            max_total_uncompressed: 100,
            ..Default::default()
        };
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert_eq!(err.code(), "INPUT_LIMIT");
    }

    #[test]
    fn zip_symlink_entry_rejected() {
        use std::io::Write;
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::SimpleFileOptions = Default::default();
            writer.start_file("real.txt", opts).unwrap();
            writer.write_all(SAMPLE.as_bytes()).unwrap();
            writer.add_symlink("link", "real.txt", opts).unwrap();
            writer.finish().unwrap();
        }
        let err = open_zip(
            Cursor::new(cursor.into_inner()),
            "a.zip",
            &SourceBudget::default(),
        )
        .unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");
    }

    /// 将 ZIP 的 general purpose flag bit 0（加密）置位。
    /// zip crate 未启用写加密特性，用字节补丁构造仅用于读取路径的反例。
    fn mark_entries_encrypted(zip: &mut [u8]) {
        let mut i = 0;
        while i + 10 <= zip.len() {
            if zip[i..i + 4] == *b"PK\x03\x04" {
                let flags = u16::from_le_bytes([zip[i + 6], zip[i + 7]]) | 1;
                zip[i + 6..i + 8].copy_from_slice(&flags.to_le_bytes());
                i += 4;
            } else if zip[i..i + 4] == *b"PK\x01\x02" {
                let flags = u16::from_le_bytes([zip[i + 8], zip[i + 9]]) | 1;
                zip[i + 8..i + 10].copy_from_slice(&flags.to_le_bytes());
                i += 4;
            } else {
                i += 1;
            }
        }
    }

    #[test]
    fn zip_encrypted_entry_rejected() {
        let mut zip_bytes = make_zip(&[("bugreport.txt", SAMPLE.as_bytes())]);
        mark_entries_encrypted(&mut zip_bytes);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");
    }

    #[test]
    fn zip_name_v1_rejects_unsafe_or_ambiguous_components() {
        for raw in [
            "../evil.txt",
            "a/../evil.txt",
            "..\\evil.txt",
            "/absolute.txt",
            "\\\\server\\share\\evil.txt",
            "C:/evil.txt",
            "C:\\evil.txt",
            "C:evil.txt",
            "a//b.txt",
            "a/",
            "",
            ".",
            "./",
        ] {
            assert!(
                normalize_zip_entry_name_v1(raw).is_err(),
                "unsafe or ambiguous name accepted: {raw:?}"
            );
        }
        assert_eq!(
            normalize_zip_entry_name_v1("foo..bar.txt").unwrap(),
            "foo..bar.txt"
        );
        assert_eq!(
            normalize_zip_entry_name_v1("dir/name...txt").unwrap(),
            "dir/name...txt"
        );
        assert_eq!(
            normalize_zip_entry_name_v1("./a/./b.txt").unwrap(),
            "a/b.txt"
        );
        assert_eq!(normalize_zip_entry_name_v1("a\\b.txt").unwrap(), "a/b.txt");
    }

    /// D3-F=1（2026-11-05 冻结）漂移测试：版本常量变化即失败。
    #[test]
    fn zip_entry_name_normalization_version_is_frozen_v1() {
        assert_eq!(ZIP_ENTRY_NAME_NORMALIZATION_VERSION, "zip-entry-name/v1");
    }

    #[test]
    fn zip_name_v1_preserves_unicode_and_case() {
        assert_ne!(
            normalize_zip_entry_name_v1("\u{00e9}.txt").unwrap(),
            normalize_zip_entry_name_v1("e\u{0301}.txt").unwrap()
        );
        assert_ne!(
            normalize_zip_entry_name_v1("Report.txt").unwrap(),
            normalize_zip_entry_name_v1("report.txt").unwrap()
        );
    }

    #[test]
    fn zip_allows_literal_double_dots() {
        for name in ["foo..bar.txt", "dir/name...txt"] {
            let zip_bytes = make_zip(&[(name, SAMPLE.as_bytes())]);
            let opened =
                open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
            assert_eq!(opened.entries[opened.main_index].name, name);
        }
    }

    #[test]
    fn zip_rejects_separator_collision_with_both_raw_names() {
        let zip_bytes = make_zip(&[
            ("a\\b.txt", SAMPLE.as_bytes()),
            ("a/b.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        let SourceError::InputCorrupt { detail } = err else {
            panic!("expected INPUT_CORRUPT");
        };
        assert!(detail.contains(&format!("{:?}", "a\\b.txt")), "{detail}");
        assert!(detail.contains(&format!("{:?}", "a/b.txt")), "{detail}");
    }

    #[test]
    fn zip_rejects_dot_component_collision_with_both_raw_names() {
        let zip_bytes = make_zip(&[("./a.txt", SAMPLE.as_bytes()), ("a.txt", SAMPLE.as_bytes())]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        let SourceError::InputCorrupt { detail } = err else {
            panic!("expected INPUT_CORRUPT");
        };
        assert!(detail.contains(&format!("{:?}", "./a.txt")), "{detail}");
        assert!(detail.contains(&format!("{:?}", "a.txt")), "{detail}");
    }

    #[test]
    fn declared_main_and_entries_share_v1_normalization() {
        let zip_bytes = make_zip(&[
            ("main-entry.txt", b"nested\\./real.txt\n"),
            ("nested/real.txt", SAMPLE.as_bytes()),
            ("other.txt", SAMPLE.as_bytes()),
        ]);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
        assert_eq!(opened.entries[opened.main_index].name, "nested/real.txt");
    }

    // ── R3-08：typed 元数据反例 ──

    #[test]
    fn duplicate_same_main_declarations_accepted() {
        // 完全重复声明视为一致：接受并记 notice（不静默覆盖，R2-07 保守规则）
        let zip_bytes = make_zip(&[
            ("main-entry.txt", b"real.txt\nreal.txt\n"),
            ("real.txt", SAMPLE.as_bytes()),
            ("other.txt", SAMPLE.as_bytes()),
        ]);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
        assert_eq!(opened.entries[opened.main_index].name, "real.txt");
        assert!(
            opened.notices.iter().any(|n| matches!(
                &n.kind,
                NoticeKind::LayoutNoticed { detail }
                    if detail.contains("duplicate main-entry declarations collapsed")
            )),
            "重复 main 声明必须记录 notice"
        );
    }

    #[test]
    fn conflicting_main_declarations_reported_with_locators() {
        // 相互冲突的 main-entry 声明必须报告并定位两个来源，不得静默取一行（R2-07）
        let zip_bytes = make_zip(&[
            ("main-entry.txt", b"one.txt\ntwo.txt\n"),
            ("one.txt", SAMPLE.as_bytes()),
            ("two.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        match err {
            SourceError::AmbiguousMainEntry { candidates } => {
                assert_eq!(
                    candidates,
                    vec![
                        "one.txt (main-entry.txt:1)".to_string(),
                        "two.txt (main-entry.txt:2)".to_string()
                    ]
                );
            }
            other => panic!("expected AMBIGUOUS_MAIN_ENTRY, got {other:?}"),
        }
    }

    #[test]
    fn empty_main_declaration_rejected_without_fallback() {
        // R2-07：空 main 声明给确定错误，不得静默回退成候选选择
        let zip_bytes = make_zip(&[
            ("main-entry.txt", b"\n  \n"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        match err {
            SourceError::InputCorrupt { detail } => {
                assert!(detail.contains("empty main-entry declaration"), "{detail}");
            }
            other => panic!("expected INPUT_CORRUPT, got {other:?}"),
        }
    }

    #[test]
    fn main_declaration_non_candidate_rejected_with_locator() {
        // 声明指向非候选 → 元数据矛盾，错误含完整 locator（R2-07）
        let zip_bytes = make_zip(&[
            ("main_entry.txt", b"not-a-report.txt\n"),
            ("not-a-report.txt", b"hello\n"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        match err {
            SourceError::InputCorrupt { detail } => {
                assert!(
                    detail.contains("not a valid bug report candidate")
                        && detail.contains("main_entry.txt:1"),
                    "{detail}"
                );
            }
            other => panic!("expected INPUT_CORRUPT, got {other:?}"),
        }
    }

    // ── R2-07：version.txt typed 校验（AOSP bugreport-format.md 证据） ──

    #[test]
    fn version_conflicting_declarations_rejected_with_both_locators() {
        let zip_bytes = make_zip(&[
            ("version.txt", b"1.0\n2.0\n"),
            ("main-entry.txt", b"real.txt\n"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        match err {
            SourceError::InputCorrupt { detail } => {
                assert!(
                    detail.contains("conflicting version declarations"),
                    "{detail}"
                );
                assert!(
                    detail.contains("version.txt:1") && detail.contains("version.txt:2"),
                    "冲突错误必须定位两个来源: {detail}"
                );
            }
            other => panic!("expected INPUT_CORRUPT, got {other:?}"),
        }
    }

    #[test]
    fn version_duplicate_declarations_collapsed_with_notice() {
        let zip_bytes = make_zip(&[
            ("version.txt", b"2.0\n2.0\n"),
            ("main-entry.txt", b"real.txt\n"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
        assert_eq!(opened.entries[opened.main_index].name, "real.txt");
        assert!(
            opened.notices.iter().any(|n| matches!(
                &n.kind,
                NoticeKind::LayoutNoticed { detail }
                    if detail.contains("duplicate version declarations collapsed")
            )),
            "重复 version 声明必须记录 notice"
        );
    }

    #[test]
    fn version_unknown_value_unsupported_version() {
        // 未登记值（含规范明示为开放集的 dev/中间版本）→ UNSUPPORTED_VERSION；
        // "default" 只是 dumpstate.h 的请求/配置别名，未证明会写入 version.txt
        // （审核返修 D）：按未登记文件值保守拒绝
        for value in ["3.0-dev-split-anr", "1.0-dev2", "v9", "banana", "default"] {
            let zip_bytes = make_zip(&[
                ("version.txt", value.as_bytes()),
                ("main-entry.txt", b"real.txt\n"),
                ("real.txt", SAMPLE.as_bytes()),
            ]);
            let err =
                open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
            assert_eq!(
                err.code(),
                "UNSUPPORTED_VERSION",
                "{value} 应报 UNSUPPORTED_VERSION"
            );
        }
    }

    #[test]
    fn version_dev_intermediate_values_rejected_with_locator() {
        // 策略 A（2026-11-05 定稿）：官方证据中出现的 dev/中间版本代表值
        // （1.0-dev1、2.0-dev-split-anr、1.1）按未登记文件值保守拒绝
        // UNSUPPORTED_VERSION：不映射最近稳定版，也不原样透传。
        for value in ["1.0-dev1", "2.0-dev-split-anr", "1.1"] {
            let zip_bytes = make_zip(&[
                ("version.txt", value.as_bytes()),
                ("main-entry.txt", b"real.txt\n"),
                ("real.txt", SAMPLE.as_bytes()),
            ]);
            let err =
                open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
            assert_eq!(
                err.code(),
                "UNSUPPORTED_VERSION",
                "{value} 应保守拒绝为 UNSUPPORTED_VERSION"
            );
            let msg = err.to_string();
            assert!(
                msg.contains(value) && msg.contains("version.txt:1"),
                "{value} 错误必须含值与完整 locator: {msg}"
            );
        }
    }

    #[test]
    fn version_empty_declaration_rejected() {
        let zip_bytes = make_zip(&[
            ("version.txt", b"\n  \n"),
            ("main-entry.txt", b"real.txt\n"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        match err {
            SourceError::InputCorrupt { detail } => {
                assert!(detail.contains("empty version declaration"), "{detail}");
            }
            other => panic!("expected INPUT_CORRUPT, got {other:?}"),
        }
    }

    #[test]
    fn version_layout_contradiction_rejected() {
        // 1.0 格式容器不得含 proto/ 布局（proto/ 引入于 2.0，bugreport-format.md）
        let zip_bytes = make_zip(&[
            ("version.txt", b"1.0\n"),
            ("main-entry.txt", b"real.txt\n"),
            ("proto/svc.proto", b"x"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        match err {
            SourceError::InputCorrupt { detail } => {
                assert!(detail.contains("version/layout contradiction"), "{detail}");
            }
            other => panic!("expected INPUT_CORRUPT, got {other:?}"),
        }
    }

    #[test]
    fn conflicting_main_declarations_across_metadata_names_reported() {
        // R2-07 审核返修 C：冲突跨两种官方条目名（main-entry.txt / main_entry.txt），
        // 必须 AMBIGUOUS_MAIN_ENTRY 且各自完整 locator，不得后值覆盖前值
        let zip_bytes = make_zip(&[
            ("main-entry.txt", b"aaa.txt\n"),
            ("main_entry.txt", b"bbb.txt\n"),
            ("aaa.txt", SAMPLE.as_bytes()),
            ("bbb.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        match err {
            SourceError::AmbiguousMainEntry { candidates } => {
                assert_eq!(
                    candidates,
                    vec![
                        "aaa.txt (main-entry.txt:1)".to_string(),
                        "bbb.txt (main_entry.txt:1)".to_string()
                    ]
                );
            }
            other => panic!("expected AMBIGUOUS_MAIN_ENTRY, got {other:?}"),
        }
    }

    // ── R2-07 策略 B（2026-11-05）：version.txt 已登记但 main 声明缺失 ──

    #[test]
    fn v1_missing_main_declaration_rejected_without_candidate_fallback() {
        // v1 完整入口：version.txt=1.0 + 唯一高置信候选，但 main-entry.txt /
        // main_entry.txt 均缺失 → INPUT_CORRUPT（含有效定位），不得回退候选
        let zip_bytes = make_zip(&[
            ("version.txt", b"1.0\n"),
            ("real.txt", SAMPLE.as_bytes()),
            ("other.txt", b"hello\n"),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");
        let msg = err.to_string();
        assert!(
            msg.contains("missing main-entry declaration")
                && msg.contains("main-entry.txt")
                && msg.contains("main_entry.txt"),
            "{msg}"
        );
        assert!(
            msg.contains("version.txt:1") && msg.contains("1.0"),
            "错误必须含有效定位与诊断: {msg}"
        );
    }

    #[test]
    fn v2_missing_main_declaration_rejected_without_candidate_fallback() {
        // v2 完整入口：version.txt=2.0 + proto/ 布局 + 唯一高置信候选，但
        // main-entry.txt / main_entry.txt 均缺失 → INPUT_CORRUPT，不得回退候选
        let zip_bytes = make_zip(&[
            ("version.txt", b"2.0\n"),
            ("proto/svc.proto", b"x"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");
        let msg = err.to_string();
        assert!(
            msg.contains("missing main-entry declaration")
                && msg.contains("main-entry.txt")
                && msg.contains("main_entry.txt"),
            "{msg}"
        );
        assert!(
            msg.contains("version.txt:1") && msg.contains("2.0"),
            "错误必须含有效定位与诊断: {msg}"
        );
    }

    #[test]
    fn v0_candidate_fallback_without_version_preserved() {
        // 对照：无 version.txt 的 v0 候选回退保持原行为（唯一候选即主报告）
        let zip_bytes = make_zip(&[("real.txt", SAMPLE.as_bytes()), ("other.txt", b"hello\n")]);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
        assert_eq!(opened.entries[opened.main_index].name, "real.txt");
    }

    #[test]
    fn unregistered_version_precedes_missing_main_declaration() {
        // 未登记版本 + main 声明缺失：版本校验先行 → UNSUPPORTED_VERSION
        //（不因策略 B 的缺失检查改判 INPUT_CORRUPT）
        let zip_bytes = make_zip(&[
            ("version.txt", b"1.0-dev1\n"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let err = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_VERSION");
    }

    // ── R2-07：正常路径（v0 / v1 两种官方命名 / v2 布局） ──

    #[test]
    fn v1_metadata_both_official_namings_accepted() {
        // 规范文档写 main-entry.txt（连字符）；dumpstate.cpp 现行写 main_entry.txt（下划线）
        for meta_name in ["main-entry.txt", "main_entry.txt"] {
            let zip_bytes = make_zip(&[
                ("version.txt", b"1.0\n"),
                (meta_name, b"real.txt\n"),
                ("real.txt", SAMPLE.as_bytes()),
            ]);
            let opened =
                open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
            assert_eq!(opened.entries[opened.main_index].name, "real.txt");
        }
    }

    #[test]
    fn v2_layout_with_version_accepted() {
        // v2 布局（proto/ 条目）+ 版本 2.0 + main 声明
        let zip_bytes = make_zip(&[
            ("version.txt", b"2.0\n"),
            ("main_entry.txt", b"real.txt\n"),
            ("proto/svc.proto", b"x"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
        assert_eq!(opened.entries[opened.main_index].name, "real.txt");
    }

    #[test]
    fn version_blank_lines_ignored_around_single_value() {
        let zip_bytes = make_zip(&[
            ("version.txt", b"\n  \n2.0\n"),
            ("main-entry.txt", b"real.txt\n"),
            ("real.txt", SAMPLE.as_bytes()),
        ]);
        let opened = open_zip(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
        assert_eq!(opened.entries[opened.main_index].name, "real.txt");
    }

    // ── M1-1：受控读取主条目（read_zip_main_entry） ──

    #[test]
    fn read_zip_main_entry_reconciles_bytes_and_sha256() {
        let zip_bytes = make_zip(&[
            ("version.txt", b"1.0\n"),
            ("main-entry.txt", b"real.txt\n"),
            ("real.txt", SAMPLE.as_bytes()),
            ("other.txt", b"hello\n"),
        ]);
        let main =
            read_zip_main_entry(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
        assert_eq!(main.name, "real.txt");
        assert_eq!(main.bytes, SAMPLE.as_bytes());
        assert_eq!(main.sha256, sha256_bytes(SAMPLE.as_bytes()));
    }

    #[test]
    fn read_zip_main_entry_resolves_normalized_explicit_main() {
        // 声明与条目经规范化对账回定位（不绕过 R2-10/R2-07）
        let zip_bytes = make_zip(&[
            ("main_entry.txt", b"nested\\./real.txt\n"),
            ("nested/real.txt", SAMPLE.as_bytes()),
            ("other.txt", SAMPLE.as_bytes()),
        ]);
        let main =
            read_zip_main_entry(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default()).unwrap();
        assert_eq!(main.name, "nested/real.txt");
        assert_eq!(main.bytes, SAMPLE.as_bytes());
    }

    #[test]
    fn read_zip_main_entry_surfaces_open_zip_resolution_errors() {
        // 声明指向不存在条目：open_zip 规则先行，受控读取不得绕过
        let zip_bytes = make_zip(&[
            ("main-entry.txt", b"nope.txt\n"),
            ("x.txt", SAMPLE.as_bytes()),
        ]);
        let err = read_zip_main_entry(Cursor::new(zip_bytes), "a.zip", &SourceBudget::default())
            .unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");
    }

    #[test]
    fn read_zip_main_entry_budget_error_surfaces() {
        // 条目预算反例不得回归：单条目超预算在 open_zip 阶段即报 INPUT_LIMIT
        let budget = SourceBudget {
            max_entry_uncompressed: 8,
            ..Default::default()
        };
        let zip_bytes = make_zip(&[("real.txt", SAMPLE.as_bytes())]);
        let err = read_zip_main_entry(Cursor::new(zip_bytes), "a.zip", &budget).unwrap_err();
        assert_eq!(err.code(), "INPUT_LIMIT");
    }

    fn write_temp_zip(name: &str, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
        let bytes = make_zip(entries);
        let p = std::env::temp_dir().join(format!(
            "bh-source-ctrl-{name}-{}-{}.zip",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn read_main_entry_bytes_zip_and_txt_streaming() {
        let mut big_main = SAMPLE.as_bytes().to_vec();
        let mut st = 0x1234_5678u32;
        for i in 0..200_000 {
            st = st.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            big_main.push(b'!' + ((st >> 24) % 90) as u8);
            if i % 100 == 99 {
                big_main.push(b'\n');
            }
        }
        let entries: Vec<(&str, &[u8])> =
            vec![("main-entry.txt", b"real.txt\n"), ("real.txt", &big_main)];
        let p = write_temp_zip("main", &entries);
        // 文本 max_total_bytes 故意小于压缩 ZIP 容器大小：压缩容器不被该预算拒绝。
        let budget = SourceBudget {
            max_total_bytes: 4096,
            ..Default::default()
        };
        let m = read_main_entry_bytes(&p, &budget).unwrap();
        assert!(m.is_zip);
        assert_eq!(m.name, "real.txt");
        assert_eq!(m.bytes, big_main);
        assert_eq!(m.sha256, sha256_bytes(&big_main));
        std::fs::remove_file(&p).unwrap();

        let txt_p = p.with_extension("txt");
        std::fs::write(&txt_p, b"hello text").unwrap();
        let t = read_main_entry_bytes(&txt_p, &SourceBudget::default()).unwrap();
        assert!(!t.is_zip);
        assert_eq!(t.bytes, b"hello text");
        let small = SourceBudget {
            max_total_bytes: 4,
            ..Default::default()
        };
        assert_eq!(
            read_main_entry_bytes(&txt_p, &small).unwrap_err().code(),
            "INPUT_LIMIT"
        );
        std::fs::remove_file(&txt_p).unwrap();
    }

    #[test]
    fn read_zip_selected_entries_normalizes_reconciles_and_budgets() {
        let p = write_temp_zip(
            "sel",
            &[
                ("main-entry.txt", b"real.txt\n"),
                ("real.txt", SAMPLE.as_bytes()),
                ("dumpstate_board.txt", b"board data"),
                ("FS/data/tombstones/tombstone_00", b"tomb body"),
                ("FS/data/tombstones/tombstone_00.pb", b"\x00\x01binary"),
            ],
        );
        let names: std::collections::BTreeSet<String> = [
            "./dumpstate_board.txt".to_string(),
            "FS/data/tombstones/tombstone_00".to_string(),
            "FS/data/tombstones/missing".to_string(),
            "FS/../escape".to_string(),
        ]
        .into_iter()
        .collect();
        // 含 `..` 的路径规范化拒绝。
        let err =
            read_zip_selected_entries(&p, &names, &SourceBudget::default(), 1024).unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");

        let names_ok: std::collections::BTreeSet<String> = [
            "./dumpstate_board.txt".to_string(),
            "FS/data/tombstones/tombstone_00".to_string(),
            "FS/data/tombstones/missing".to_string(),
            "FS/data/tombstones/tombstone_00.pb".to_string(),
        ]
        .into_iter()
        .collect();
        let out = read_zip_selected_entries(&p, &names_ok, &SourceBudget::default(), 1024).unwrap();
        assert_eq!(out.entries.len(), 3);
        assert!(out.index.len() >= 5);
        assert!(out
            .entries
            .iter()
            .any(|e| e.name == "dumpstate_board.txt" && e.bytes == b"board data"));
        assert!(out
            .entries
            .iter()
            .any(|e| e.name == "FS/data/tombstones/tombstone_00.pb"));

        let err =
            read_zip_selected_entries(&p, &names_ok, &SourceBudget::default(), 10).unwrap_err();
        assert_eq!(err.code(), "INPUT_LIMIT");
        let m = read_zip_selected_matching(
            &p,
            |name, _size| name.starts_with("FS/data/tombstones/") && !name.ends_with(".pb"),
            5,
            &SourceBudget::default(),
            1024,
        )
        .unwrap();
        assert_eq!(m.entries.len(), 1);
        assert_eq!(m.entries[0].name, "FS/data/tombstones/tombstone_00");
        assert!(m.index.len() >= 5);
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn sniffing() {
        assert_eq!(sniff_kind(b"PK\x03\x04rest").unwrap(), ContainerKind::Zip);
        assert_eq!(sniff_kind(b"text content").unwrap(), ContainerKind::Text);
        assert!(sniff_kind(&[0x00, 0x01, 0x02]).is_err());
    }

    fn history_temp_file(tag: &str, text: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bh-history-input-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.txt");
        std::fs::write(&path, text).unwrap();
        path
    }

    fn make_history_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::SimpleFileOptions = Default::default();
            for (name, content) in files {
                writer.start_file(*name, opts).unwrap();
                writer.write_all(content).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    const HISTORY_REPORT: &str = "== dumpstate: 2026-07-19 02:25:41\n\
[persist.sys.timezone]: [Asia/Shanghai]\n\
Build fingerprint: 'google/example/example:15/TEST/1:user/release-keys'\n\
------ PERFLOCK HISTORY (/proc/perflock_records) ------\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,35,200,X,Y\n\
9,hsp,1,1000,\"example\"\n\
9,h,0:RESET:TIME:1000\n\
9,h,5,+Ewl=1\n\
------ SECTION DUMPSYS ------\n\
trailer\n";

    #[test]
    fn history_uses_checkin_body_and_device_timezone_instead_of_early_history_section() {
        let path = history_temp_file("checkin", HISTORY_REPORT);
        let entry = read_history_entry_bytes(&path, &SourceBudget::default()).unwrap();
        let body = String::from_utf8_lossy(&entry.bytes);
        assert!(body.contains("9,hsp,1,1000"));
        assert!(body.contains("9,h,5,+Ewl=1"));
        assert!(!body.contains("PERFLOCK HISTORY"));
        assert_eq!(entry.meta.timezone.as_deref(), Some("Asia/Shanghai"));
        assert!(!entry.is_bare);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn history_declared_zip_uses_nested_checkin_body() {
        let path = history_temp_file("zip", HISTORY_REPORT);
        let zip = make_history_zip(&[
            ("version.txt", b"2.0\n"),
            ("main_entry.txt", b"nested/main.txt\n"),
            ("nested/main.txt", HISTORY_REPORT.as_bytes()),
        ]);
        std::fs::write(&path, zip).unwrap();
        let entry = read_history_entry_bytes(&path, &SourceBudget::default()).unwrap();
        let body = String::from_utf8_lossy(&entry.bytes);
        assert!(body.contains("9,hsp,1,1000"));
        assert!(body.contains("9,h,5,+Ewl=1"));
        assert_eq!(entry.name, "nested/main.txt");
        assert_eq!(entry.meta.timezone.as_deref(), Some("Asia/Shanghai"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn complete_report_without_history_records_is_an_error() {
        let text = HISTORY_REPORT
            .replace("9,hsp,1,1000,\"example\"\n", "")
            .replace("9,h,0:RESET:TIME:1000\n", "")
            .replace("9,h,5,+Ewl=1\n", "");
        let path = history_temp_file("empty", &text);
        let err = read_history_entry_bytes(&path, &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn prop_sniff_kind_deterministic_and_magic_precedence(
            head in prop::collection::vec(any::<u8>(), 0..=1024),
        ) {
            let k1 = sniff_kind(&head);
            let k2 = sniff_kind(&head);
            prop_assert_eq!(k1.is_ok(), k2.is_ok());
            let zip_magic = head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06");
            if zip_magic {
                prop_assert!(matches!(k1, Ok(ContainerKind::Zip)));
                prop_assert!(matches!(k2, Ok(ContainerKind::Zip)));
            } else if head.iter().take(512).any(|b| *b == 0) {
                prop_assert!(k1.is_err());
            } else {
                prop_assert!(matches!(k1, Ok(ContainerKind::Text)));
            }
        }

        #[test]
        fn prop_zip_entry_name_normalized_invariants(raw in any::<String>()) {
            let r1 = normalize_zip_entry_name_v1(&raw).ok();
            let r2 = normalize_zip_entry_name_v1(&raw).ok();
            prop_assert_eq!(&r1, &r2);
            if let Some(out) = r1 {
                prop_assert!(!out.starts_with('/'));
                prop_assert!(!out.contains('\\'));
                prop_assert!(!out.is_empty());
                for comp in out.split('/') {
                    prop_assert!(!comp.is_empty() && comp != "." && comp != "..");
                }
            }
        }
    }
}
