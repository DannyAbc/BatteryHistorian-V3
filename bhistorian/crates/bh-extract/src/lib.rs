//! bh-extract（ADR-D6 M1 收尾批）：checkin 语义抽取编排的**单一事实源**。
//!
//! 由 bh-engine 下沉而来（设计 7.2 分层）：把「输入 → bh-checkin 解析 → 实体映射 →
//! records/v1 投影」的编排独立成解析层 crate，使 engine 与内置适配器（aosp-bugreport）
//! 共用同一份代码——等价性由构造保证，而非事后对拍。
//!
//! 依赖规则（设计 7.2）：只依赖解析层 bh-domain / bh-provenance / bh-record / bh-source /
//! bh-checkin / bh-history；**禁止依赖 engine / store / query / UI**。
//! 错误以本 crate 的 `ExtractError` 表达，由调用方（engine）映射回各自口径。

pub mod entity;
pub mod extract;
pub mod vendor;

pub use entity::{build_entity_mapping, RawUidDecl};
pub use extract::{extract_checkin_records, extract_records, ExtractOutcome};
pub use vendor::extract_vendor_extension;

/// 抽取错误（与 engine `EngineError` 解耦）：来源错误 + 记录校验失败。
///
/// 错误码口径与下沉前一致：`Source` 透传 `SourceError::code()`；
/// `InvalidRecord` 对应原 `EngineError::Store(StoreError::InvalidRecord)`，码为 `INTERNAL`。
#[derive(Debug)]
pub enum ExtractError {
    /// 容器/来源层错误（打开、 sniff、预算、格式不支持等）。
    Source(bh_source::SourceError),
    /// records/v1 信封校验失败（原 bh_store::StoreError::InvalidRecord 口径）。
    InvalidRecord(String),
}

impl ExtractError {
    /// 稳定错误码（contracts/error-codes.json）。
    pub fn code(&self) -> &'static str {
        match self {
            ExtractError::Source(e) => e.code(),
            ExtractError::InvalidRecord(_) => "INTERNAL",
        }
    }
}

impl std::fmt::Display for ExtractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExtractError::Source(e) => write!(f, "{e}"),
            ExtractError::InvalidRecord(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for ExtractError {}

impl From<bh_source::SourceError> for ExtractError {
    fn from(e: bh_source::SourceError) -> Self {
        ExtractError::Source(e)
    }
}
