//! 来源引用、原始位置与规则版本。

use bh_domain::ids::{Id32, SourceId};
use sha2::{Digest, Sha256};

/// 来源引用。展示路径不含机器绝对路径。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceRef {
    pub source_id: SourceId,
    /// 规范化展示名（相对路径或文件名；统一 '/' 分隔符）。
    pub display_name: String,
    /// ZIP 条目名（容器内来源）。
    pub entry: Option<String>,
}

/// 原始位置（设计 5.1：ZIP 条目内 offset 指解压后字节位置）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Locator {
    /// 解压后字节偏移。
    pub byte_offset: Option<u64>,
    /// 1 起始行号。
    pub line_no: Option<u64>,
}

/// 适配器引用（版本属于 provenance，不改变记录身份）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AdapterRef {
    pub name: String,
    pub version: String,
}

/// 规则版本（兼容档案 bh-compat / aosp-current / restricted 的版本化）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuleVersion {
    pub ruleset: String,
    pub version: u32,
}

/// 证据链（设计 4.4 Envelope.provenance）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub source: SourceRef,
    pub locator: Locator,
    pub adapter: AdapterRef,
    pub rule: Option<RuleVersion>,
}

/// 路径规范化：统一分隔符；绝对路径只保留最终文件名（规范输出不含机器绝对路径）。
pub fn normalize_display_path(path: &str) -> String {
    let unified = path.replace('\\', "/");
    if unified.starts_with('/')
        || unified
            .split('/')
            .next()
            .map(|first| first.ends_with(':'))
            .unwrap_or(false)
    {
        // 绝对路径（POSIX 或 Windows 盘符）：只保留文件名。
        match unified.rsplit('/').next() {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => unified,
        }
    } else {
        unified
    }
}

/// 普通文件来源 ID：域分离哈希(内容 SHA-256)。路径不参与身份。
pub fn source_id_from_content(content_sha256: &[u8; 32]) -> SourceId {
    let mut h = Sha256::new();
    h.update(b"bh-source-file/v1");
    h.update(content_sha256);
    Id32(h.finalize().into())
}

/// ZIP 条目来源 ID：域分离哈希(容器内容哈希 || 条目名 || 条目内容哈希)。
pub fn entry_source_id(
    container_sha256: &[u8; 32],
    entry_name: &str,
    entry_sha256: &[u8; 32],
) -> SourceId {
    let mut h = Sha256::new();
    h.update(b"bh-source-entry/v1");
    h.update(container_sha256);
    h.update((entry_name.len() as u64).to_be_bytes());
    h.update(entry_name.as_bytes());
    h.update(entry_sha256);
    Id32(h.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_path_normalization() {
        assert_eq!(
            normalize_display_path("testdata/bugreport/a.txt"),
            "testdata/bugreport/a.txt"
        );
        assert_eq!(
            normalize_display_path("testdata\\bugreport\\a.txt"),
            "testdata/bugreport/a.txt"
        );
        assert_eq!(
            normalize_display_path("D:\\Users\\x\\report.txt"),
            "report.txt"
        );
        assert_eq!(normalize_display_path("/home/x/report.txt"), "report.txt");
    }

    #[test]
    fn source_id_ignores_path_but_not_content() {
        let c1 = [1u8; 32];
        let c2 = [2u8; 32];
        assert_eq!(source_id_from_content(&c1), source_id_from_content(&c1));
        assert_ne!(source_id_from_content(&c1), source_id_from_content(&c2));
    }

    /// D3-F=1（2026-11-05 冻结）固定向量：同时钉住 `bh-source-file/v1` 与
    /// `bh-source-entry/v1` 域标签漂移。
    ///
    /// 向量由独立 Python hashlib 计算，见
    /// `target/d3-freeze-v1-2026-11-05/{vectors.py,vectors.log}`。
    #[test]
    fn source_id_domain_labels_frozen_vectors() {
        assert_eq!(
            source_id_from_content(&[1u8; 32]).to_hex(),
            "b8a3e16dc1862400f964a5e96323e3aa05303aa229c230651d63a799d62e934a"
        );
        assert_eq!(
            entry_source_id(&[7u8; 32], "main.txt", &[7u8; 32]).to_hex(),
            "0eaf83e084042ceb8f2005fdcea55dc6b4c73b111d03388407aecff0655cda7c"
        );
    }

    #[test]
    fn entry_source_id_domain_separated_from_file_id() {
        let c = [7u8; 32];
        assert_ne!(
            source_id_from_content(&c),
            entry_source_id(&c, "main.txt", &c)
        );
        assert_ne!(
            entry_source_id(&c, "a.txt", &c),
            entry_source_id(&c, "b.txt", &c)
        );
        assert_eq!(
            entry_source_id(&c, "a.txt", &c),
            entry_source_id(&c, "a.txt", &c)
        );
    }
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn prop_normalize_display_path_no_backslash_and_idempotent(s in any::<String>()) {
            let n1 = normalize_display_path(&s);
            prop_assert!(!n1.contains('\\'));
            prop_assert_eq!(normalize_display_path(&n1), n1);
        }

        #[test]
        fn prop_entry_id_length_framing_injective_and_domain_separated(
            c1 in prop::collection::vec(any::<u8>(), 32..=32),
            c2 in prop::collection::vec(any::<u8>(), 32..=32),
            n1 in any::<String>(),
            n2 in any::<String>(),
            h1 in prop::collection::vec(any::<u8>(), 32..=32),
            h2 in prop::collection::vec(any::<u8>(), 32..=32),
        ) {
            let ca: [u8; 32] = c1.try_into().unwrap();
            let cb: [u8; 32] = c2.try_into().unwrap();
            let ha: [u8; 32] = h1.try_into().unwrap();
            let hb: [u8; 32] = h2.try_into().unwrap();
            prop_assume!((ca, &n1, ha) != (cb, &n2, hb));
            let a_hex = entry_source_id(&ca, &n1, &ha).to_hex();
            let b_hex = entry_source_id(&cb, &n2, &hb).to_hex();
            prop_assert_ne!(&a_hex, &b_hex);
            prop_assert_eq!(&a_hex, &entry_source_id(&ca, &n1, &ha).to_hex());
            prop_assert_eq!(a_hex.len(), 64);
            prop_assert!(a_hex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
            prop_assert_ne!(&entry_source_id(&ca, &n1, &ha), &source_id_from_content(&ca));
        }
    }
}
