//! checkin 语义抽取（engine 公共入口）。
//!
//! ADR-D6 M1 收尾批：编排已下沉 `bh-extract`（engine 与 aosp-bugreport 适配器的
//! 单一事实源）。本模块仅保持 engine 公共 API 与 `EngineError` 错误口径不变：
//! `ExtractError::Source` → `EngineError::Source`；`ExtractError::InvalidRecord` →
//! `EngineError::Store(StoreError::InvalidRecord)`（码 INTERNAL，与下沉前一致）。
//! 语义与 `bh_extract::extract_records` 完全一致（同一份代码）。

use std::path::Path;

use bh_source::SourceBudget;

use crate::EngineError;

pub use bh_extract::ExtractOutcome;

/// 抽取 checkin 语义记录（TXT/ZIP 容器 / 裸 checkin）；委托 bh-extract。
pub fn extract_records(input: &Path, budget: &SourceBudget) -> Result<ExtractOutcome, EngineError> {
    bh_extract::extract_records(input, budget).map_err(map_extract_error)
}

pub fn extract_checkin_records(
    input: &Path,
    budget: &SourceBudget,
) -> Result<ExtractOutcome, EngineError> {
    bh_extract::extract_checkin_records(input, budget).map_err(map_extract_error)
}

pub fn extract_checkin_records_with_package_metadata(
    input: &Path,
    budget: &SourceBudget,
) -> Result<ExtractOutcome, EngineError> {
    match extract_records(input, budget) {
        Err(EngineError::Source(bh_source::SourceError::InputLimit { .. })) => {
            extract_checkin_records(input, budget)
        }
        result => result,
    }
}

fn map_extract_error(e: bh_extract::ExtractError) -> EngineError {
    match e {
        bh_extract::ExtractError::Source(s) => EngineError::Source(s),
        bh_extract::ExtractError::InvalidRecord(m) => {
            EngineError::Store(bh_store::StoreError::InvalidRecord(m))
        }
    }
}

/// P29／M4：vendor 扩展摄入（薄委托 bh-extract → vendor-input 适配器）。
/// 错误保持精确登记码（EngineError::Vendor → CLI exit 2）。
pub fn extract_vendor_extension(
    input: &Path,
    budget: &SourceBudget,
) -> Result<bh_vendor::VendorIngest, EngineError> {
    bh_extract::extract_vendor_extension(input, budget).map_err(EngineError::Vendor)
}
