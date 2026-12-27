//! 厂商扩展摄入编排（P29／M4，ADR-D6 选项 3）。
//!
//! 薄委托 vendor-input 适配器（唯一可信摄入适配器）；不经 checkin 编排
//! （extract_records），不改既有语义。错误保持 bh-vendor 精确登记码
//! （SCHEMA_FINGERPRINT_MISMATCH/INPUT_CORRUPT/INPUT_LIMIT/INPUT_IO），
//! 由 engine 映射为 EngineError::Vendor（CLI exit 2）。
//!
//! 依赖规则（设计 7.2）：同 bh-extract，禁依赖 engine/store/query/UI。

use std::path::Path;

use bh_source::SourceBudget;
use bh_vendor::{VendorError, VendorIngest};

/// 摄入 vendor-extension/v1 契约文档（有界读取→严格校验→canonical 身份）。
pub fn extract_vendor_extension(
    input: &Path,
    budget: &SourceBudget,
) -> Result<VendorIngest, VendorError> {
    vendor_input::VendorInputAdapter.ingest(input, budget)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REF: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/vendor/synthetic-vendor-ref.json"
    );

    /// 签入参考样本（合成脱敏）经完整摄入链；幂等重试。
    #[test]
    fn reference_fixture_ingests() {
        let ing = extract_vendor_extension(Path::new(REF), &SourceBudget::default()).unwrap();
        assert_eq!(ing.document.series.len(), 2);
        assert_eq!(ing.document.vendor_id, "synthetic-vendor");
        assert!(!ing.document.calibrated);
        assert!(ing.document.has_gaps());
        assert_eq!(ing.source_id.len(), 64);
        let ing2 = extract_vendor_extension(Path::new(REF), &SourceBudget::default()).unwrap();
        assert_eq!(ing, ing2, "同一输入重试幂等");
    }

    #[test]
    fn missing_file_is_io_code() {
        let e = extract_vendor_extension(
            Path::new("no-such-vendor-file.json"),
            &SourceBudget::default(),
        )
        .unwrap_err();
        assert_eq!(e.code(), "INPUT_IO");
    }
}
