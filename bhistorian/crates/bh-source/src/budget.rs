//! 资源预算（设计 §11：ZIP 条目数、单条目和总解压量、压缩比、文本单行长度、总字节）。

/// 默认 ZIP 条目预算：等于 ZIP32 经典条目上限。
///
/// 依据真实 Android bugreport 样本（28,989 条目，ZIP32），4096 过紧；
/// 65,535 留 2.26× 余量，且无需 ZIP64 即可表达。其余预算不变。
pub const DEFAULT_MAX_ENTRIES: u32 = 65_535;

/// 显式覆盖的条目数硬上限（仅 CLI `--max-entries` 可调高至该值）。
pub const MAX_ENTRIES_CEILING: u32 = 262_144;

#[derive(Debug, Clone)]
pub struct SourceBudget {
    /// ZIP 最大条目数。
    pub max_entries: u32,
    /// 单条目最大解压字节。
    pub max_entry_uncompressed: u64,
    /// 总解压字节。
    pub max_total_uncompressed: u64,
    /// 单条目最大压缩比（解压/压缩）。
    pub max_compression_ratio: u64,
    /// 文本单行最大长度（超出为确定性截断 + 警告）。
    pub max_line_len: usize,
    /// 文本容器最大总字节。
    pub max_total_bytes: u64,
}

impl Default for SourceBudget {
    fn default() -> Self {
        // 参照旧 BH 100 MiB 上传上限（SRC-002）：改为可配置预算，登记为有意差异。
        Self {
            max_entries: DEFAULT_MAX_ENTRIES,
            max_entry_uncompressed: 8192 * 1024 * 1024,
            max_total_uncompressed: 8192 * 1024 * 1024,
            max_compression_ratio: 200,
            max_line_len: 1024 * 1024,
            max_total_bytes: 8192 * 1024 * 1024,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_budget_matches_gui_8192_mb() {
        let b = SourceBudget::default();
        assert_eq!(b.max_total_uncompressed, 8192 * 1024 * 1024);
        assert_eq!(b.max_entry_uncompressed, 8192 * 1024 * 1024);
        assert_eq!(b.max_total_bytes, 8192 * 1024 * 1024);
        assert_eq!(b.max_compression_ratio, 200);
    }
}
