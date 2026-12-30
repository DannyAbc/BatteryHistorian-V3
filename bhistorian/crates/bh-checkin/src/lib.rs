//! bh-checkin —— checkin 行级语义解析（C1，交接任务 2）。
//!
//! M0 骨架之上新增 draft 解析器（`parse` 模块）：读取 checkin 段行，
//! 产出 `bh_record::StandardRecord` 与有界 notice（`notice` 模块）。
//!
//! 状态口径：draft（D3=3：C2 及前置验证后才冻结）。D5=2 已决策（2026-11-04）：
//! 宽容解析 + 浮点保真，不截断、不舍入。本 crate 的记录身份、scope 取值
//! （since_charged）不构成冻结承诺；已实测支持的行类型以跑出的测试与验收
//! 登记为准（禁止事项 #1）。

pub mod layout;
pub mod names;
pub mod notice;
pub mod parse;
pub mod power;
pub mod projection;
pub mod wakeupreason;

pub use notice::{CheckinNotice, CheckinNoticeCollector, CheckinNoticeKind, CheckinNoticeTotals};
pub use parse::{
    parse_checkin_text, scrub_job_name, user_activity_name, CheckinParseContext,
    CheckinParseOutput, CheckinStats, TypeStat,
};
pub use projection::{
    project_job_pairs, project_records, projection_coverage, JobPairProjection, ProjectionContext,
    ProjectionCoverage,
};
pub use wakeupreason::{
    decode_wakeup_reason, find_subsystem, go_quote, is_supported_device, mapping_counts,
    DecodedWakeupReason, FindResult, WakeupReasonError,
};
