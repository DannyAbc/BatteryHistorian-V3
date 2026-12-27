//! bh-provenance —— 来源、原始位置、规则版本、证据链（设计 4.6 / 实施文档 §2）。
//!
//! - `source_id` 以来源内容哈希为主，路径只作展示和定位；
//! - ZIP 条目来源包含容器哈希、规范化条目名和条目内容哈希；
//! - 路径规范化统一分隔符、Unicode 和大小写策略，规范输出不包含机器绝对路径；
//! - 适配器版本属于 provenance，不直接改变同一证据的身份。

pub mod derive;
pub mod source;

pub use derive::{record_id_v1, RecordIdInputs};
pub use source::{
    entry_source_id, normalize_display_path, source_id_from_content, AdapterRef, Locator,
    Provenance, RuleVersion, SourceRef,
};
