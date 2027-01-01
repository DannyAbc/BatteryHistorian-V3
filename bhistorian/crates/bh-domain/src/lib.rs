//! bh-domain —— 核心数据语义（设计文档 §4）。
//!
//! 职责：时间域、单位、数据性质、实体、统计范围、ID 类型、规范排序全序。
//! 依赖规则（设计 7.2）：本 crate 不依赖 IO、store、UI 或 OS。
//!
//! 实现红线（设计 §14 / 实施文档 §7）：
//! - 禁止把未知、缺失和不可用映射为 0；
//! - 禁止用 f64 累加规范计数、时长和能量；
//! - 规范存储使用整数，十进制输入直接解析到目标单位。

pub mod entity;
pub mod ids;
pub mod jobtag;
pub mod order;
pub mod quality;
pub mod scope;
pub mod time;
pub mod units;

pub use entity::{EntityKey, EntityKind, EntityRef, PackageName, UserId};
pub use jobtag::is_job_component_or_tag;
pub use ids::{RecordId, RecordKind, SourceId};
pub use order::CanonicalOrderKey;
pub use quality::{DataNature, EvidenceStrength, ParseQuality, Quality, ReasonCode};
pub use scope::{AggregationScope, AggregationScopeKind};
pub use time::{Clock, ClockAnchor, SegmentId, TimePoint, TimeQuality, TimeSpan};
pub use units::{CanonicalUnit, UnitsError};
