//! history-events/v1 面模型（P61/B2；NDJSON 四行型：header/pool_entry/event/summary）。
//!
//! schema 由生成链产出并签入（`examples/gen_history_events_schema.rs`），防漂移测试
//! 见 lib.rs `history_events_schema_generation_is_stable`。
//! 可选字段 `skip_serializing_if`（P58 窗面先例）：None 时 JSON 省略。

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Serialize;

use crate::tokens::TokenCat;

/// NDJSON 行（internally tagged `type`）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HistoryEventsLine {
    /// 首行：契约/来源/版本门。
    Header(Header),
    /// hsp 池定义行（顺序消解；后定义覆盖＋notice）。
    PoolEntry(PoolEntry),
    /// h 事件行。
    Event(Event),
    /// 末行：计数＋notice 汇总（有界 samples）。
    Summary(Summary),
}

/// 版本门（D2 保守政策：vers≥35 起步；P26 登记上界 36）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct VersionGate {
    pub min: i64,
    pub max: i64,
    pub passed: bool,
}

/// 首行 header。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Header {
    /// 恒 "history-events/v1"。
    pub contract: String,
    /// 主报告内容域分离哈希（与 extract-records 同口径）。
    pub source_id: String,
    pub report_version: i64,
    pub version_gate: VersionGate,
}

/// hsp 池定义（`9,hsp,<idx>,<uid>,"<string>"`）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PoolEntry {
    pub line_no: u64,
    pub index: i64,
    pub uid: i64,
    /// 引号剥离后字符串（`""` 逃逸还原；MIUI 包名＝数据非词法键，P47 keep 政策）。
    pub string: String,
    /// 同 idx 后定义覆盖前定义（冻结 idx_map.insert 口径；notice POOL_DUPLICATE）。
    pub replaced: bool,
}

/// h 行事件类别（冻结 lex.rs HistoryEvent 对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Data,
    ResetTime,
    Time,
    Start,
    Shutdown,
    Overflow,
}

/// 池引用消解结果。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PoolRef {
    pub uid: i64,
    pub string: String,
}

/// 池溢出内联标签（A14+ checkin 写出：`<uid>:"<string>"`，"" 逃逸；
/// BatteryStats-lineage21 :6856-6864/:7122-7126/:7157-7160 主源）。
/// uid_raw 保留 wire 词素（UserHandle.formatUid 可产 u0a123 形，不反推整数）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PoolInline {
    pub uid_raw: String,
    pub string: String,
}

/// Dcpu 步详情（user:system[/uid:u:s]*）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StepCpu {
    pub user_time: i64,
    pub system_time: i64,
    pub apps: Vec<StepCpuApp>,
}

/// Dcpu per-uid 项。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StepCpuApp {
    pub uid: i64,
    pub user_time: i64,
    pub system_time: i64,
}

/// Dpst 步详情（6 int＋可选 subsystem 尾串；续值整 part i64 含负号——
/// wire 保真口径，冻结状态机 key-parse 符号码属冻结 lane 零改动，registry 登记）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StepPower {
    pub user_time: i64,
    pub system_time: i64,
    pub io_wait_time: i64,
    pub irq_time: i64,
    pub soft_irq_time: i64,
    pub idle_time: i64,
    /// subsystem 尾串 raw（"Empty" 或 "SubsystemPowerState …"；无则省略）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subsystem: Option<String>,
    /// 续值解析失败/不足时的剩余 raw（notice 伴生；显式安全分歧）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unparsed_tail: Option<String>,
}

/// 结构化 token（未登记 key 不入列——UNKNOWN_TOKEN notice＋skip）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Token {
    /// 原始 part 词素（保真）。
    pub raw: String,
    /// 迁移符号 ""/"+"//"-"。
    pub tr: String,
    pub key: String,
    /// AOSP 长名（token 表主源锚点）。
    pub name: String,
    pub cat: TokenCat,
    /// =值 raw 词素（无值省略）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub val: Option<String>,
    /// int_detail 解析值（失败省略＋notice）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num: Option<i64>,
    /// 池索引（pool_event/wake_reason/w 带值；解析失败省略＋notice）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_idx: Option<i64>,
    /// 池消解结果（未解析省略＋UNRESOLVED_POOL/POOL_OVERFLOW_SENTINEL notice）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool: Option<PoolRef>,
    /// 池溢出内联标签（A14+ wire 自带 uid:"string"；完整消解，无 notice）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_inline: Option<PoolInline>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_cpu: Option<StepCpu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_power: Option<StepPower>,
}

/// 行内 notice（注册码集合见 lib.rs；零新错误码——notice 非错误出口）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Notice {
    pub code: String,
    pub detail: String,
}

/// h 事件行。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Event {
    /// 0 起始发射序（确定）。
    pub seq: u64,
    /// 1 起始物理行号。
    pub line_no: u64,
    pub kind: EventKind,
    pub delta_ms: i64,
    /// 锚点＋delta 重建（首个 RESET:TIME/TIME 前 null；start/overflow 不加 delta，
    /// data/shutdown wrapping_add——冻结 analyze_data 口径；简锚点语义非 fix_timeline）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_ms: Option<i64>,
    /// 结构化 token 列（空列显式 []——schema required 一致性，schemars 0.8 对
    /// Vec skip 不降 required；显式空列与面「空值显式」哲学一致）。
    pub tokens: Vec<Token>,
    /// 行内 notice（空列显式 []）。
    pub notices: Vec<Notice>,
}

/// 计数（确定序）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Counts {
    /// 匹配 `^9,h,\d+` 的行数（含发射的全部事件行）。
    pub h_lines: u64,
    pub hsp_lines: u64,
    pub events: u64,
    pub pool_entries: u64,
    pub tokens_emitted: u64,
    /// `9,h,`/`9,hsp,` 前缀但词法/字段解析失败（负 delta/畸形/溢出；V4 根因口径）。
    pub skipped_history_lines: u64,
}

/// notice 样本（有界）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct NoticeSample {
    pub line_no: u64,
    pub code: String,
    pub detail: String,
}

/// notice 汇总（counts 全量＋samples 前 20＋omitted）。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct NoticeSummary {
    pub counts: BTreeMap<String, u64>,
    pub samples: Vec<NoticeSample>,
    pub omitted: u64,
}

/// 末行 summary。
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Summary {
    pub counts: Counts,
    pub notices: NoticeSummary,
    /// 首个 RESET:TIME/TIME 锚点（无则省略）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_anchor_ms: Option<i64>,
    /// 末事件时刻（无锚点则省略）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_end_ms: Option<i64>,
}
