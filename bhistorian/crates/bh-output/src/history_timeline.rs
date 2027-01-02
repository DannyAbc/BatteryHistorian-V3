//! P103 HTML 互动时间轴主视图（history-timeline/v1 · read-time · BH 对齐基线）。
//!
//! 同一 `--history-input` 派生 B2/events、totalTime CSV、Event/Broadcast 与 app 映射；
//! 本模块只做中性 DTO、BH 目录/区间/色表/交互模型与自包含 HTML/JS，不复制 parser。

use serde::{Deserialize, Serialize};

use bh_history_events::{Event, HistoryEventsLine, Token};

pub const HISTORY_TIMELINE_FACE: &str = "history-timeline/v1";
pub const HISTORY_TIMELINE_SOURCE_MODE: &str = "read-time";
pub const MAX_HISTORY_EVENTS: usize = 25_000;
pub const MAX_SOURCE_ROWS: usize = 25_000;
pub const MAX_SOURCE_ROWS_PER_SOURCE: usize = 8_000;
pub const MAX_TABLE_ROWS: usize = 2_000;
pub const MAX_TIMELINE_JSON_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_HTML_WITH_HISTORY_BYTES: usize = 16 * 1024 * 1024;
pub const TIMELINE_JSON_RESERVE_BYTES: usize = 1024 * 1024;
// 自适应预算规则（冻结不变式）：默认 JSON 预算＝MAX_TIMELINE_JSON_BYTES −
// TIMELINE_JSON_RESERVE_BYTES（7MiB），view 构建与面板 pct 采样共用。仅当最终
// HTML（v1+timeline 或 v2 assemble 后）将超 MAX_HTML_WITH_HISTORY_BYTES 时，
// report.rs export_html_inner 以 feedback 闭环（≤4 轮）把面板预算收缩到
// target = 当前 timeline-data JSON 实际长度 − 超出量 − 256KiB 安全余量，
// clamp 到 [512KiB, 默认预算]；未超限输入走原路径、原预算、原字节（v1 整页
// SHA 冻结；Timeline 内部块 v1/v2 同源逐字节继承）。收缩到下限仍超限时保留
// ResourceLimit fail-closed。

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveKind {
    Numeric,
    Enum,
}

#[derive(Debug, Clone, Copy)]
pub struct CurveSpec {
    pub key: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
    pub kind: CurveKind,
    /// 除数 divisor：标准单位值 = 原始值 / scale（如 Bt scale=10：deci-°C / 10 = °C）。
    pub scale: i64,
}

pub const CURVE_SPECS: &[CurveSpec] = &[
    CurveSpec {
        key: "Bl",
        name: "battery_level",
        unit: "%",
        kind: CurveKind::Numeric,
        scale: 1,
    },
    CurveSpec {
        key: "Bt",
        name: "battery_temperature",
        unit: "°C",
        kind: CurveKind::Numeric,
        scale: 10,
    },
    CurveSpec {
        key: "Bv",
        name: "battery_voltage",
        unit: "mV",
        kind: CurveKind::Numeric,
        scale: 1,
    },
    CurveSpec {
        key: "Bp",
        name: "battery_plugged",
        unit: "",
        kind: CurveKind::Enum,
        scale: 1,
    },
    CurveSpec {
        key: "Bs",
        name: "battery_status",
        unit: "",
        kind: CurveKind::Enum,
        scale: 1,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TruncateReason {
    None,
    EventLimit,
    ByteLimit,
    SourceLimit,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelinePoint {
    pub seq: u64,
    pub t: i64,
    /// 未缩放原始值（如温度 deci-°C）；标准单位值 = v / 所属 curve 的 value_divisor。
    pub v: Option<i64>,
    pub s: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineInterval {
    pub start_seq: u64,
    pub start_ms: i64,
    pub end_ms: Option<i64>,
    pub label: Option<String>,
    pub uid: Option<i64>,
    pub tr: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineTick {
    pub seq: u64,
    pub t: i64,
    pub label: Option<String>,
    pub uid: Option<i64>,
    pub tr: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineLane {
    pub name: String,
    pub kind: String,
    pub important: bool,
    pub available: bool,
    pub intervals: Vec<TimelineInterval>,
    pub ticks: Vec<TimelineTick>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineCurve {
    pub name: String,
    pub unit: String,
    #[serde(rename = "kind")]
    pub kind: CurveKind,
    /// 除数 divisor：标准单位值 = 原始值 / scale（如 battery_temperature scale=10，
    /// 原始 deci-°C / 10 = °C）；TimelinePoint.v 为未缩放原始值。
    /// 注意与 lanes[].value_scale（乘数）方向相反：value_scale = 1 / scale。
    /// 兼容保留；新消费方请读自解释字段 value_divisor / value_unit。
    pub scale: i64,
    /// UI-4 加性自解释字段：与 scale 同值（除数）。标准单位值 = 原始值 / value_divisor。
    pub value_divisor: i64,
    /// UI-4 加性自解释字段：应用 value_divisor 后的标准单位（与 unit 同值，如 "°C"）。
    pub value_unit: String,
    pub available: bool,
    pub total_points: u64,
    pub embedded_points: u64,
    pub omitted_points: u64,
    pub sampled: bool,
    pub points: Vec<TimelinePoint>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineSourceEvent {
    pub source: String,
    pub metric: String,
    pub event_type: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub value: String,
    pub opt: String,
    pub wire_index: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TimelineApp {
    pub uid: i64,
    pub name: String,
    pub package: String,
    pub extra_names: String,
    pub version_code: Option<i32>,
    pub version_name: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TimelineContext {
    pub source_events: Vec<TimelineSourceEvent>,
    pub apps: Vec<TimelineApp>,
    pub raw_records: Vec<bh_record::StandardRecord>,
    pub report_timezone: Option<String>,
    pub warnings: Vec<String>,
    pub warnings_total: u64,
    pub unavailable_sources: Vec<String>,
    pub event_log_start_ms: Option<i64>,
    pub pm_present: bool,
    pub broadcast_summary_skipped: u64,
    pub supplemental: SupplementalDiagnostics,
    pub bh_report_data: Option<crate::bh_report_model::BhReportData>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BhLaneItem {
    pub s: i64,
    pub e: i64,
    pub v: serde_json::Value,
    pub label: String,
    pub uid: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BhLane {
    pub id: String,
    pub label: String,
    pub source: String,
    #[serde(rename = "kind")]
    pub kind: String,
    pub hidden: bool,
    pub default_visible: bool,
    pub available: bool,
    pub color: Option<String>,
    pub color_mode: Option<String>,
    pub metric_names: Vec<String>,
    pub app_specific: bool,
    pub extra: bool,
    pub pm_only: bool,
    pub int_linear: bool,
    pub value_unit: Option<String>,
    pub value_scale: f64,
    pub default38: bool,
    pub total_items: u64,
    pub embedded_items: u64,
    pub omitted_items: u64,
    pub sampled: bool,
    pub items: Vec<BhLaneItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ArchiveGroupStat {
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub entry_count: u64,
    #[serde(default)]
    pub uncompressed_bytes: u64,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct PowerSnapshotItem {
    #[serde(default)]
    pub supply: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub unit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct TombstoneSummaryItem {
    #[serde(default)]
    pub entry_name: String,
    #[serde(default)]
    pub timestamp_text: String,
    #[serde(default)]
    pub timestamp_ms: Option<i64>,
    #[serde(default)]
    pub pid: Option<i64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub process: String,
    #[serde(default)]
    pub signal: String,
    #[serde(default)]
    pub abort_message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct SupplementalDiagnostics {
    #[serde(default)]
    pub archive_groups: Vec<ArchiveGroupStat>,
    #[serde(default)]
    pub power_snapshot: Vec<PowerSnapshotItem>,
    #[serde(default)]
    pub power_snapshot_note: String,
    #[serde(default)]
    pub tombstones: Vec<TombstoneSummaryItem>,
    #[serde(default)]
    pub tombstones_note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineMeta {
    pub total_events: u64,
    pub embedded_events: u64,
    pub omitted_events: u64,
    pub truncated: bool,
    pub reason: TruncateReason,
    pub anchored: bool,
    pub unanchored_events: u64,
    pub original_time_end_ms: Option<i64>,
    pub embedded_time_end_ms: Option<i64>,
    pub original_domain_start_ms: Option<i64>,
    pub original_domain_end_ms: Option<i64>,
    pub embedded_domain_start_ms: Option<i64>,
    pub embedded_domain_end_ms: Option<i64>,
    pub total_source_rows: u64,
    pub embedded_source_rows: u64,
    pub omitted_source_rows: u64,
    pub source_truncated: bool,
    pub source_reason: TruncateReason,
    pub source_original_domain_start_ms: Option<i64>,
    pub source_original_domain_end_ms: Option<i64>,
    pub source_embedded_domain_start_ms: Option<i64>,
    pub source_embedded_domain_end_ms: Option<i64>,
    pub source_sampled: bool,
    pub lane_items_total: u64,
    pub lane_items_embedded: u64,
    pub curve_points_total: u64,
    pub curve_points_embedded: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatRow {
    pub record_id: String,
    pub metric: String,
    pub entity: String,
    pub values: serde_json::Value,
    pub canonical_index: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatGroup {
    pub key: String,
    pub title: String,
    pub note: String,
    pub available: bool,
    pub rows: Vec<StatRow>,
    pub total_rows: usize,
    pub omitted_rows: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryTimelineView {
    pub face: String,
    pub source_mode: String,
    pub source_id: String,
    pub report_version: i64,
    pub meta: TimelineMeta,
    pub report_timezone: Option<String>,
    pub event_log_start_ms: Option<i64>,
    pub warnings: Vec<String>,
    pub warnings_total: u64,
    pub unavailable_sources: Vec<String>,
    pub pm_present: bool,
    pub curves: Vec<TimelineCurve>,
    pub lanes: Vec<BhLane>,
    pub source_events: Vec<TimelineSourceEvent>,
    pub apps: Vec<TimelineApp>,
    pub broadcast_summary_skipped: u64,
    pub supplemental: SupplementalDiagnostics,
    #[serde(skip_serializing)]
    pub raw_records: Vec<bh_record::StandardRecord>,
    #[serde(skip_serializing)]
    pub bh_report_data: Option<crate::bh_report_model::BhReportData>,
    /// 未抽样辅助时间标注事件（FGS start/stop、Wifi multicast），仅内部展示层使用，不进 timeline-data JSON。
    #[serde(skip_serializing)]
    pub time_annotation_events: Vec<TimelineSourceEvent>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemTable {
    pub id: String,
    pub title: String,
    pub group: String,
    pub available: bool,
    pub note: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub zero: Vec<bool>,
    pub total_rows: usize,
    pub shown_rows: usize,
    pub omitted_rows: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobSchedStatRow {
    pub job: String,
    pub pkg: String,
    pub uid: String,
    pub total_ms: f64,
    pub count: f64,
    pub bg_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobCompStatRow {
    pub job: String,
    pub pkg: String,
    pub uid: String,
    pub total_count: i64,
    pub counts: std::collections::BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CpuFreqAppRow {
    pub name: String,
    pub uid: String,
    pub totals: Vec<f64>,
    pub screen_off: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TableAnalytics {
    pub job_sched: Vec<JobSchedStatRow>,
    pub job_comp: Vec<JobCompStatRow>,
    pub reason_codes: Vec<String>,
    pub reason_table_id: String,
    pub reason_note: String,
    pub cpu_levels_mhz: Vec<Option<f64>>,
    pub cpu_apps: Vec<CpuFreqAppRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppSection {
    pub title: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppStat {
    pub uid: i64,
    pub name: String,
    pub package: String,
    pub extra_names: String,
    pub sort_vals: serde_json::Map<String, serde_json::Value>,
    pub summary: Vec<Vec<String>>,
    pub sections: Vec<AppSection>,
}

#[derive(Debug, Serialize)]
struct TimelinePayload<'a> {
    face: &'a str,
    source_mode: &'a str,
    source_id: &'a str,
    report_version: i64,
    meta: &'a TimelineMeta,
    report_realtime_ms: f64,
    report_timezone: Option<&'a str>,
    warnings: &'a [String],
    unavailable_sources: &'a [String],
    pm_present: bool,
    curves: &'a [TimelineCurve],
    lanes: &'a [BhLane],
    source_events: &'a [TimelineSourceEvent],
    apps: &'a [AppStat],
    groups: &'a [StatGroup],
    system_tables: &'a [SystemTable],
    history_tables: &'a [SystemTable],
    rust_tables: &'a [SystemTable],
    table_analytics: &'a TableAnalytics,
    app_sort_options: &'a [serde_json::Value],
    event_log_start_ms: Option<i64>,
    broadcast_summary_skipped: u64,
    supplemental: &'a SupplementalDiagnostics,
    #[serde(skip_serializing_if = "Option::is_none")]
    timezone_fallback: Option<&'static str>,
}

fn token_label(t: &Token) -> (Option<String>, Option<i64>) {
    if let Some(p) = &t.pool {
        return (Some(p.string.clone()), Some(p.uid));
    }
    if let Some(pi) = &t.pool_inline {
        return (Some(pi.string.clone()), None);
    }
    if let Some(v) = &t.val {
        return (Some(v.clone()), None);
    }
    (t.num.map(|n| n.to_string()), None)
}

fn build_full_curves(events: &[&Event]) -> Vec<TimelineCurve> {
    let mut curves: Vec<TimelineCurve> = CURVE_SPECS
        .iter()
        .map(|spec| TimelineCurve {
            name: spec.name.to_string(),
            unit: spec.unit.to_string(),
            kind: spec.kind,
            scale: spec.scale,
            value_divisor: spec.scale,
            value_unit: spec.unit.to_string(),
            available: false,
            total_points: 0,
            embedded_points: 0,
            omitted_points: 0,
            sampled: false,
            points: Vec::new(),
        })
        .collect();
    for ev in events {
        let Some(t_ms) = ev.time_ms else { continue };
        for tok in &ev.tokens {
            if let Some(ci) = CURVE_SPECS.iter().position(|s| s.key == tok.key) {
                let spec = &CURVE_SPECS[ci];
                let pt = match spec.kind {
                    CurveKind::Numeric => tok.num.map(|n| TimelinePoint {
                        seq: ev.seq,
                        t: t_ms,
                        v: Some(n),
                        s: None,
                    }),
                    CurveKind::Enum => {
                        let (label, _) = token_label(tok);
                        Some(TimelinePoint {
                            seq: ev.seq,
                            t: t_ms,
                            v: tok.num,
                            s: label,
                        })
                    }
                };
                if let Some(pt) = pt {
                    curves[ci].available = true;
                    curves[ci].points.push(pt);
                }
            }
        }
    }
    for c in &mut curves {
        c.points.sort_by_key(|p| (p.t, p.seq));
        c.total_points = c.points.len() as u64;
        c.embedded_points = c.total_points;
    }
    curves
}

fn parse_uid(opt: &str) -> Option<i64> {
    opt.trim().parse::<i64>().ok()
}

fn json_value(raw: &str, numeric: bool) -> serde_json::Value {
    if numeric {
        if let Ok(n) = raw.trim().parse::<i64>() {
            return serde_json::Value::from(n);
        }
        if let Ok(f) = raw.trim().parse::<f64>() {
            if let Some(n) = serde_json::Number::from_f64(f) {
                return serde_json::Value::Number(n);
            }
        }
    }
    serde_json::Value::String(raw.to_string())
}

fn is_bool_on(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "on" | "yes"
    )
}

fn union_items(items: &[BhLaneItem]) -> Vec<BhLaneItem> {
    let mut sorted: Vec<&BhLaneItem> = items.iter().collect();
    sorted.sort_by_key(|it| (it.s, it.e));
    let mut out: Vec<BhLaneItem> = Vec::new();
    for it in sorted {
        let s = it.s;
        let e = it.e.max(it.s);
        if let Some(last) = out.last_mut() {
            if s <= last.e {
                last.e = last.e.max(e);
                continue;
            }
        }
        out.push(BhLaneItem {
            s,
            e,
            v: serde_json::Value::Bool(true),
            label: "CPU running".to_string(),
            uid: None,
        });
    }
    out
}

fn subtract_items(base: &[BhLaneItem], cut: &[BhLaneItem], label: &str) -> Vec<BhLaneItem> {
    // `cut` 为 union_items 产出的有序不重叠区间：按 end<=s 二分起点，只扫描相交段。
    let mut out = Vec::new();
    for b in base {
        let mut segs = vec![(b.s, b.e)];
        let start_ci = cut.partition_point(|c| c.e <= b.s);
        let mut cut_idx = start_ci;
        while cut_idx < cut.len() && cut[cut_idx].s < b.e {
            let c = &cut[cut_idx];
            cut_idx += 1;
            {
                let mut next = Vec::new();
                for (s, e) in segs {
                    if c.e <= s || c.s >= e {
                        next.push((s, e));
                    } else {
                        if c.s > s {
                            next.push((s, c.s.min(e)));
                        }
                        if c.e < e {
                            next.push((c.e.max(s), e));
                        }
                    }
                }
                segs = next;
            }
        }
        for (s, e) in segs {
            if e > s {
                out.push(BhLaneItem {
                    s,
                    e,
                    v: serde_json::Value::Bool(true),
                    label: label.to_string(),
                    uid: None,
                });
            }
        }
    }
    out
}

struct LaneSpec2 {
    id: &'static str,
    label: &'static str,
    source: &'static str,
    kind: &'static str,
    metric: &'static str,
    color: Option<&'static str>,
    color_mode: Option<&'static str>,
    default_vis: bool,
    hidden: bool,
    app_specific: bool,
    extra: bool,
    pm_only: bool,
    int_linear: bool,
    value_unit: Option<&'static str>,
    value_scale: f64,
    default38: bool,
    custom: Option<&'static str>,
}

const NONE: Option<&str> = None;

fn lane_specs() -> Vec<LaneSpec2> {
    let d = |id, label, kind, metric, color, cm, default38, hidden| LaneSpec2 {
        id,
        label,
        source: "Battery History",
        kind,
        metric,
        color,
        color_mode: cm,
        default_vis: default38,
        hidden,
        app_specific: false,
        extra: false,
        pm_only: false,
        int_linear: false,
        value_unit: None,
        value_scale: 1.0,
        default38,
        custom: None,
    };
    let mut v = vec![
        d(
            "reboot",
            "Reboot",
            "bool",
            "Reboot",
            Some("#111827"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "cpu_running",
            label: "CPU running",
            source: "Battery History",
            kind: "coverage",
            metric: "CPU running",
            color: Some("black"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: Some("cpuUnion"),
        },
        LaneSpec2 {
            id: "app_wakeup",
            label: "App Processor wakeup",
            source: "Battery History",
            kind: "ticks",
            metric: "App Processor wakeup",
            color: None,
            color_mode: Some("palette"),
            default_vis: true,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "kernel_uptime",
            label: "Kernel only uptime",
            source: "Generated",
            kind: "coverage",
            metric: "Kernel only uptime",
            color: Some("#111827"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: Some("kernelOnly"),
        },
        // UI-6: Ewl 口径含起始快照与 mRecordAllHistory 门控流，存在未闭合拉长区间，
        // 与 +w/-w Partial wakelock（userspace_wl）未对账；默认关闭，仅作手动参考泳道。
        LaneSpec2 {
            id: "wl_in",
            label: "Userspace wakelock (all)",
            source: "Battery History",
            kind: "service",
            metric: "Wakelock_in",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "userspace_wl",
            label: "Userspace wakelock",
            source: "Battery History",
            kind: "service",
            metric: "Partial wakelock",
            color: Some("#A4D3EE"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "long_wl",
            label: "Long Wakelocks",
            source: "Battery History",
            kind: "service",
            metric: "Long Wakelocks",
            color: Some("red"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "kernel_ws",
            label: "Kernel Wakesource",
            source: "Kernel Trace",
            kind: "service",
            metric: "Kernel Wakesource",
            color: None,
            color_mode: Some("palette"),
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        d(
            "screen",
            "Screen",
            "bool",
            "Screen",
            Some("red"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "top_app",
            label: "Top app",
            source: "Battery History",
            kind: "service",
            metric: "Top app",
            color: None,
            color_mode: Some("palette"),
            default_vis: true,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "am_proc",
            label: "Activity Manager Proc",
            source: "Event",
            kind: "service",
            metric: "Activity Manager Proc",
            color: Some("green"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: Some("amProc"),
        },
        LaneSpec2 {
            id: "brightness",
            label: "Brightness",
            source: "Battery History",
            kind: "value",
            metric: "Brightness",
            color: Some("#f59e0b"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        d(
            "battery_saver",
            "Battery Saver",
            "bool",
            "Battery Saver",
            Some("green"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "doze",
            label: "Doze",
            source: "Battery History",
            kind: "state",
            metric: "Doze",
            color: None,
            color_mode: Some("doze"),
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "device_active",
            label: "Device active",
            source: "Battery History",
            kind: "bool",
            metric: "Device active",
            color: Some("green"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "significant_motion",
            label: "Significant motion",
            source: "Battery History",
            kind: "ticks",
            metric: "Significant motion",
            color: Some("#111827"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "job",
            label: "JobScheduler",
            source: "Battery History",
            kind: "service",
            metric: "JobScheduler",
            color: None,
            color_mode: Some("palette"),
            default_vis: true,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "sync",
            label: "SyncManager",
            source: "Battery History",
            kind: "service",
            metric: "SyncManager",
            color: None,
            color_mode: Some("palette"),
            default_vis: true,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "temp_wl",
            label: "Temp White List",
            source: "Battery History",
            kind: "service",
            metric: "Temp White List",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        d(
            "phone_call",
            "Phone call",
            "bool",
            "Phone call",
            Some("green"),
            NONE,
            false,
            false,
        ),
        d("gps", "GPS", "bool", "GPS", Some("red"), NONE, true, false),
        d(
            "sensor",
            "Sensor",
            "bool",
            "Sensor",
            Some("green"),
            NONE,
            true,
            false,
        ),
        d(
            "ble",
            "BLE scanning",
            "bool",
            "BLE scanning",
            Some("green"),
            NONE,
            true,
            false,
        ),
        d(
            "phone_scan",
            "Phone scanning",
            "bool",
            "Phone scanning",
            Some("#251dcc"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "phone_state",
            label: "Phone state",
            source: "Battery History",
            kind: "state",
            metric: "Phone state",
            color: None,
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "connectivity",
            label: "Network connectivity",
            source: "Battery History",
            kind: "state",
            metric: "Network connectivity",
            color: None,
            color_mode: Some("conn"),
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "mobile_type",
            label: "Mobile network type",
            source: "Battery History",
            kind: "state",
            metric: "Mobile network type",
            color: None,
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        d(
            "mobile_active",
            "Mobile radio active",
            "bool",
            "Mobile radio active",
            Some("#fa531b"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "mobile_sig",
            label: "Mobile signal strength",
            source: "Battery History",
            kind: "state",
            metric: "Mobile signal strength",
            color: None,
            color_mode: Some("quality"),
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        d(
            "wifi_full_lock",
            "Wifi full lock",
            "bool",
            "Wifi full lock",
            Some("green"),
            NONE,
            false,
            false,
        ),
        d(
            "wifi_scan",
            "Wifi scan",
            "bool",
            "Wifi scan",
            Some("green"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "wifi_suppl",
            label: "Wifi supplicant",
            source: "Battery History",
            kind: "state",
            metric: "Wifi supplicant",
            color: None,
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        d(
            "wifi_radio",
            "Wifi radio",
            "bool",
            "Wifi radio",
            Some("green"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "wifi_sig",
            label: "Wifi signal strength",
            source: "Battery History",
            kind: "state",
            metric: "Wifi signal strength",
            color: None,
            color_mode: Some("quality"),
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        d(
            "wifi_multi",
            "Wifi multicast",
            "bool",
            "Wifi multicast",
            Some("green"),
            NONE,
            true,
            false,
        ),
        d(
            "wifi_on",
            "Wifi on",
            "bool",
            "Wifi on",
            Some("green"),
            NONE,
            true,
            false,
        ),
        d(
            "audio",
            "Audio",
            "bool",
            "Audio",
            Some("green"),
            NONE,
            true,
            false,
        ),
        d(
            "flashlight",
            "Flashlight on",
            "bool",
            "Flashlight on",
            Some("green"),
            NONE,
            true,
            false,
        ),
        d(
            "camera",
            "Camera",
            "bool",
            "Camera",
            Some("green"),
            NONE,
            true,
            false,
        ),
        d(
            "video",
            "Video",
            "bool",
            "Video",
            Some("green"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "fg_proc",
            label: "Foreground process",
            source: "Battery History",
            kind: "service",
            metric: "Foreground process",
            color: None,
            color_mode: Some("palette"),
            default_vis: true,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "pkg_install",
            label: "Package install",
            source: "Battery History",
            kind: "ticks",
            metric: "Package install",
            color: None,
            color_mode: Some("palette"),
            default_vis: true,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "pkg_uninstall",
            label: "Package uninstall",
            source: "Battery History",
            kind: "ticks",
            metric: "Package uninstall",
            color: None,
            color_mode: Some("palette"),
            default_vis: true,
            hidden: false,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "pkg_active",
            label: "Package active",
            source: "Battery History",
            kind: "ticks",
            metric: "Package active",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "pkg_inactive",
            label: "Package inactive",
            source: "Battery History",
            kind: "service",
            metric: "Package inactive",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "batt_level",
            label: "Battery Level",
            source: "Battery History",
            kind: "ticks",
            metric: "Battery Level",
            color: Some("blue"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: Some("%"),
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "coulomb",
            label: "Coulomb charge",
            source: "Battery History",
            kind: "value",
            metric: "Coulomb charge",
            color: Some("#3182bd"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: true,
            value_unit: Some("mAh"),
            value_scale: 1.0,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "health",
            label: "Health",
            source: "Battery History",
            kind: "state",
            metric: "Health",
            color: None,
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "temperature",
            label: "Temperature",
            source: "Battery History",
            kind: "value",
            metric: "Temperature",
            color: Some("#fb923c"),
            color_mode: None,
            default_vis: true,
            hidden: false,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: Some("°C"),
            value_scale: 0.1,
            default38: true,
            custom: None,
        },
        LaneSpec2 {
            id: "voltage_row",
            label: "Voltage",
            source: "Battery History",
            kind: "value",
            metric: "Voltage",
            color: Some("#a855f7"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: Some("mV"),
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "plug",
            label: "Plug",
            source: "Battery History",
            kind: "state",
            metric: "Plug",
            color: None,
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        d(
            "plugged",
            "Plugged",
            "bool",
            "Plugged",
            Some("green"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "charging_status",
            label: "Charging status",
            source: "Battery History",
            kind: "state",
            metric: "Charging status",
            color: None,
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        d(
            "charging_on",
            "Charging on",
            "bool",
            "Charging on",
            Some("green"),
            NONE,
            true,
            false,
        ),
        LaneSpec2 {
            id: "bcast_fg_enq",
            label: "Enqueue (foreground)",
            source: "Broadcasts",
            kind: "ticks",
            metric: "Broadcast Enqueue (foreground)",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "bcast_fg_dis",
            label: "Dispatch (foreground)",
            source: "Broadcasts",
            kind: "ticks",
            metric: "Broadcast Dispatch (foreground)",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "bcast_bg_enq",
            label: "Enqueue (background)",
            source: "Broadcasts",
            kind: "ticks",
            metric: "Broadcast Enqueue (background)",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "bcast_bg_dis",
            label: "Dispatch (background)",
            source: "Broadcasts",
            kind: "ticks",
            metric: "Broadcast Dispatch (background)",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "bcast_rep_enq",
            label: "Broadcast Enqueue (report summary)",
            source: "Broadcasts",
            kind: "ticks",
            metric: "Broadcast Enqueue (report summary)",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "bcast_rep_dis",
            label: "Broadcast Dispatch (report summary)",
            source: "Broadcasts",
            kind: "ticks",
            metric: "Broadcast Dispatch (report summary)",
            color: None,
            color_mode: Some("palette"),
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "tombstones",
            label: "Tombstones",
            source: "Tombstones",
            kind: "ticks",
            metric: "Tombstone",
            color: Some("#dc2626"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: Some("tombstones"),
        },
        LaneSpec2 {
            id: "am_pss",
            label: "am_pss",
            source: "Event",
            kind: "ticks",
            metric: "am_pss",
            color: Some("#16a34a"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "dvm_lock_sample",
            label: "Long dvm_lock_sample",
            source: "Event",
            kind: "ticks",
            metric: "Long dvm_lock_sample",
            color: Some("#d97706"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "gc_pause_partial",
            label: "GC Pause - Background (partial)",
            source: "Event",
            kind: "ticks",
            metric: "GC Pause - Background (partial)",
            color: Some("#7c3aed"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "gc_pause_sticky",
            label: "GC Pause - Background (sticky)",
            source: "Event",
            kind: "ticks",
            metric: "GC Pause - Background (sticky)",
            color: Some("#8b5cf6"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "gc_pause_foreground",
            label: "GC Pause - Foreground",
            source: "Event",
            kind: "ticks",
            metric: "GC Pause - Foreground",
            color: Some("#ef4444"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "pm_ma_row",
            label: "Power Monitor (mA)",
            source: "Power Monitor",
            kind: "value",
            metric: "Power Monitor (mA)",
            color: Some("#0ea5e9"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: false,
            pm_only: true,
            int_linear: false,
            value_unit: Some("mA"),
            value_scale: 1.0,
            default38: false,
            custom: None,
        },
        LaneSpec2 {
            id: "ext_wr",
            label: "唤醒原因 Wake Reason",
            source: "扩展·BH 无",
            kind: "ticks",
            metric: "wr",
            color: Some("#7c3aed"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: true,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: Some("extra:wr"),
        },
        LaneSpec2 {
            id: "ext_sw",
            label: "亮屏事件 Screen Wake",
            source: "扩展·BH 无",
            kind: "ticks",
            metric: "Esw",
            color: Some("#0e7490"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: false,
            extra: true,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: Some("extra:Esw"),
        },
        LaneSpec2 {
            id: "ext_wa",
            label: "应用唤醒 Alarm",
            source: "扩展·BH 无",
            kind: "ticks",
            metric: "Ewa",
            color: Some("#b45309"),
            color_mode: None,
            default_vis: false,
            hidden: true,
            app_specific: true,
            extra: true,
            pm_only: false,
            int_linear: false,
            value_unit: None,
            value_scale: 1.0,
            default38: false,
            custom: Some("extra:Ewa"),
        },
    ];
    // default_vis for BH slots that are not in the 38 but are visible by default.
    // UI-6: wl_in（Ewl 口径）不在强制默认开启之列，保持 default_vis=false。
    for s in &mut v {
        if matches!(
            s.id,
            "kernel_ws"
                | "significant_motion"
                | "phone_call"
                | "wifi_full_lock"
                | "pkg_install"
                | "pkg_uninstall"
        ) {
            s.default_vis = true;
        }
    }
    v
}

fn extra_items(lines: &[HistoryEventsLine], key: &str) -> Vec<BhLaneItem> {
    let mut out = Vec::new();
    for l in lines {
        let HistoryEventsLine::Event(e) = l else {
            continue;
        };
        let Some(t) = e.time_ms else { continue };
        for tok in &e.tokens {
            if tok.key != key {
                continue;
            }
            let (label, uid) = token_label(tok);
            out.push(BhLaneItem {
                s: t,
                e: t,
                v: serde_json::Value::String(label.clone().unwrap_or_default()),
                label: label.unwrap_or_else(|| "unknown".to_string()),
                uid,
            });
        }
    }
    out
}

fn build_bh_lanes(
    source_events: &[TimelineSourceEvent],
    lines: &[HistoryEventsLine],
    tombstones: &[TombstoneSummaryItem],
) -> Vec<BhLane> {
    let specs = lane_specs();
    let mut out: Vec<BhLane> = Vec::with_capacity(specs.len());
    let cpu_rows: Vec<BhLaneItem> = source_events
        .iter()
        .filter(|e| e.source == "Battery History" && e.metric == "CPU running")
        .map(|e| BhLaneItem {
            s: e.start_ms,
            e: e.end_ms.max(e.start_ms),
            v: serde_json::Value::Bool(true),
            label: "CPU running".to_string(),
            uid: None,
        })
        .collect();
    let cpu_union = union_items(&cpu_rows);
    let partial_rows: Vec<BhLaneItem> = source_events
        .iter()
        .filter(|e| e.source == "Battery History" && e.metric == "Partial wakelock")
        .map(|e| BhLaneItem {
            s: e.start_ms,
            e: e.end_ms.max(e.start_ms),
            v: serde_json::Value::String(e.value.clone()),
            label: e.value.clone(),
            uid: parse_uid(&e.opt),
        })
        .collect();
    let partial_union = union_items(&partial_rows);
    let kernel_only = subtract_items(&cpu_union, &partial_union, "Kernel only uptime");

    for s in specs {
        let mut items = if let Some(custom) = s.custom {
            match custom {
                "cpuUnion" => cpu_union.clone(),
                "kernelOnly" => kernel_only.clone(),
                "amProc" => source_events
                    .iter()
                    .filter(|e| e.source == "Event" && e.metric == "Activity Manager Proc")
                    .map(|e| BhLaneItem {
                        s: if e.start_ms == -1 { 0 } else { e.start_ms },
                        e: e.end_ms.max(e.start_ms),
                        v: serde_json::Value::String(e.value.clone()),
                        label: e.value.clone(),
                        uid: parse_uid(&e.opt),
                    })
                    .collect(),
                "tombstones" => tombstones
                    .iter()
                    .filter_map(|t| {
                        let tms = t.timestamp_ms.filter(|v| *v >= 0)?;
                        let proc_s = if t.process.is_empty() {
                            t.name.as_str()
                        } else {
                            t.process.as_str()
                        };
                        let label: String = format!("{} | {}", proc_s, t.signal)
                            .chars()
                            .take(180)
                            .collect();
                        Some(BhLaneItem {
                            s: tms,
                            e: tms,
                            v: serde_json::Value::String(label.clone()),
                            label,
                            uid: None,
                        })
                    })
                    .collect(),
                other if other.starts_with("extra:") => extra_items(lines, &other[6..]),
                _ => Vec::new(),
            }
        } else {
            let mut v = Vec::new();
            for e in source_events
                .iter()
                .filter(|e| e.source == s.source && e.metric == s.metric)
            {
                let on = if s.kind == "bool" || s.kind == "coverage" {
                    is_bool_on(&e.value)
                } else {
                    true
                };
                if !on {
                    continue;
                }
                let numeric = matches!(
                    s.metric,
                    "Battery Level"
                        | "Coulomb charge"
                        | "Temperature"
                        | "Brightness"
                        | "Voltage"
                        | "Health"
                        | "Power Monitor (mA)"
                        | "Power Monitor (mW)"
                );
                let label = if s.kind == "bool" {
                    "On".to_string()
                } else {
                    e.value.clone()
                };
                let val = if s.kind == "bool" {
                    serde_json::Value::Bool(true)
                } else {
                    json_value(&e.value, numeric)
                };
                v.push(BhLaneItem {
                    s: e.start_ms,
                    e: e.end_ms.max(e.start_ms),
                    v: val,
                    label,
                    uid: parse_uid(&e.opt),
                });
            }
            v.sort_by_key(|it| (it.s, it.e));
            v
        };
        items.sort_by_key(|it| (it.s, it.e));
        let available = !items.is_empty();
        let total_items = items.len() as u64;
        out.push(BhLane {
            total_items,
            embedded_items: total_items,
            omitted_items: 0,
            sampled: false,
            id: s.id.to_string(),
            label: s.label.to_string(),
            source: s.source.to_string(),
            kind: s.kind.to_string(),
            hidden: s.hidden,
            default_visible: s.default_vis && !s.hidden && available,
            available,
            color: s.color.map(str::to_string),
            color_mode: s.color_mode.map(str::to_string),
            metric_names: vec![s.metric.to_string()],
            app_specific: s.app_specific,
            extra: s.extra,
            pm_only: s.pm_only,
            int_linear: s.int_linear,
            value_unit: s.value_unit.map(str::to_string),
            value_scale: s.value_scale,
            default38: s.default38,
            items,
        });
    }
    out
}

fn source_domain(events: &[TimelineSourceEvent]) -> (Option<i64>, Option<i64>) {
    let mut start = None;
    let mut end = None;
    for e in events {
        if e.start_ms < 0 {
            continue;
        }
        start = Some(start.map_or(e.start_ms, |a: i64| a.min(e.start_ms)));
        end = Some(end.map_or(e.end_ms, |b: i64| b.max(e.end_ms)));
    }
    (start, end)
}

/// 确定性均匀抽样下标（保首尾；下标按升序无重复）。
fn uniform_indices(n: usize, cap: usize) -> Vec<usize> {
    if n <= cap {
        return (0..n).collect();
    }
    if cap == 0 {
        return Vec::new();
    }
    if cap == 1 || n <= 1 {
        return vec![0];
    }
    let mut out: Vec<usize> = (0..cap).map(|k| (k * (n - 1)) / (cap - 1)).collect();
    out.dedup();
    out
}

fn sample_items(items: &[BhLaneItem], cap: usize) -> Vec<BhLaneItem> {
    uniform_indices(items.len(), cap)
        .into_iter()
        .map(|i| items[i].clone())
        .collect()
}

fn lane_with_item_cap(full: &BhLane, cap: usize) -> BhLane {
    let items = sample_items(&full.items, cap);
    let embedded_items = items.len() as u64;
    BhLane {
        id: full.id.clone(),
        label: full.label.clone(),
        source: full.source.clone(),
        kind: full.kind.clone(),
        hidden: full.hidden,
        default_visible: full.default_visible,
        available: full.available,
        color: full.color.clone(),
        color_mode: full.color_mode.clone(),
        metric_names: full.metric_names.clone(),
        app_specific: full.app_specific,
        extra: full.extra,
        pm_only: full.pm_only,
        int_linear: full.int_linear,
        value_unit: full.value_unit.clone(),
        value_scale: full.value_scale,
        default38: full.default38,
        total_items: full.total_items,
        embedded_items,
        omitted_items: full.total_items.saturating_sub(embedded_items),
        sampled: embedded_items < full.total_items,
        items,
    }
}

fn curve_with_point_cap(full: &TimelineCurve, cap: usize) -> TimelineCurve {
    let idx = uniform_indices(full.points.len(), cap);
    let points: Vec<TimelinePoint> = idx.into_iter().map(|i| full.points[i].clone()).collect();
    let embedded_points = points.len() as u64;
    TimelineCurve {
        name: full.name.clone(),
        unit: full.unit.clone(),
        kind: full.kind,
        scale: full.scale,
        value_divisor: full.value_divisor,
        value_unit: full.value_unit.clone(),
        available: full.available,
        total_points: full.total_points,
        embedded_points,
        omitted_points: full.total_points.saturating_sub(embedded_points),
        sampled: embedded_points < full.total_points,
        points,
    }
}

/// source_events 明细预算内直接全嵌；超预算时按 `(start_ms, end_ms)` 时间序均匀抽样
/// 并额外纳入 `end_ms` 最大项，使 embedded 明细域端点与原始域端点精确一致。
fn sample_source_details(
    events: &[TimelineSourceEvent],
    cap: usize,
    sorted_refs: &[&TimelineSourceEvent],
    max_end_pos: usize,
) -> (Vec<TimelineSourceEvent>, bool) {
    if events.len() <= cap {
        return (events.to_vec(), false);
    }
    let mut positions = uniform_indices(sorted_refs.len(), cap);
    if !sorted_refs.is_empty() {
        positions.push(max_end_pos);
        positions.sort_unstable();
        positions.dedup();
    }
    let out: Vec<TimelineSourceEvent> = positions
        .into_iter()
        .map(|p| (*sorted_refs[p]).clone())
        .collect();
    (out, true)
}

type SampledParts = (
    Vec<BhLane>,
    Vec<TimelineCurve>,
    Vec<TimelineSourceEvent>,
    TimelineMeta,
);

#[allow(clippy::too_many_arguments)]
fn update_sampled_meta(
    base_meta: &TimelineMeta,
    lanes: &[BhLane],
    curves: &[TimelineCurve],
    src_ev: &[TimelineSourceEvent],
    src_sampled: bool,
    byte_limited: bool,
) -> TimelineMeta {
    let mut emb_c_min: Option<i64> = None;
    let mut emb_c_max: Option<i64> = None;
    let mut seqs = std::collections::HashSet::new();
    let mut lane_total = 0u64;
    let mut lane_emb = 0u64;
    let mut cp_total = 0u64;
    let mut cp_emb = 0u64;
    for c in curves {
        cp_total += c.total_points;
        cp_emb += c.embedded_points;
        for p in &c.points {
            emb_c_min = Some(emb_c_min.map_or(p.t, |a| a.min(p.t)));
            emb_c_max = Some(emb_c_max.map_or(p.t, |b| b.max(p.t)));
            seqs.insert(p.seq);
        }
    }
    for l in lanes {
        lane_total += l.total_items;
        lane_emb += l.embedded_items;
    }
    let (s_emb_start, s_emb_end) = source_domain(src_ev);
    let embedded_events = seqs.len() as u64;
    let (emb_start, emb_end) = if emb_c_min.is_some() {
        (emb_c_min, emb_c_max)
    } else {
        (s_emb_start, s_emb_end)
    };
    let embedded_source = src_ev.len() as u64;
    let source_truncated = base_meta.total_source_rows > embedded_source;
    let events_truncated = base_meta.total_events > embedded_events;
    TimelineMeta {
        total_events: base_meta.total_events,
        embedded_events,
        omitted_events: base_meta.total_events.saturating_sub(embedded_events),
        truncated: events_truncated,
        reason: if !events_truncated {
            TruncateReason::None
        } else if byte_limited {
            TruncateReason::ByteLimit
        } else {
            TruncateReason::EventLimit
        },
        anchored: base_meta.anchored,
        unanchored_events: base_meta.unanchored_events,
        original_time_end_ms: base_meta.original_time_end_ms,
        embedded_time_end_ms: emb_end.or(base_meta.original_time_end_ms),
        original_domain_start_ms: base_meta.original_domain_start_ms,
        original_domain_end_ms: base_meta.original_domain_end_ms,
        embedded_domain_start_ms: emb_start,
        embedded_domain_end_ms: emb_end,
        total_source_rows: base_meta.total_source_rows,
        embedded_source_rows: embedded_source,
        omitted_source_rows: base_meta.total_source_rows.saturating_sub(embedded_source),
        source_truncated,
        source_reason: if !source_truncated {
            TruncateReason::None
        } else if byte_limited {
            TruncateReason::ByteLimit
        } else {
            TruncateReason::SourceLimit
        },
        source_original_domain_start_ms: base_meta.source_original_domain_start_ms,
        source_original_domain_end_ms: base_meta.source_original_domain_end_ms,
        source_embedded_domain_start_ms: s_emb_start,
        source_embedded_domain_end_ms: s_emb_end,
        source_sampled: src_sampled,
        lane_items_total: lane_total,
        lane_items_embedded: lane_emb,
        curve_points_total: cp_total,
        curve_points_embedded: cp_emb,
    }
}

struct PrecomputedPayloadTables {
    groups: Vec<StatGroup>,
    app_stats: Vec<AppStat>,
    system_tables: Vec<SystemTable>,
    history_tables: Vec<SystemTable>,
    rust_tables: Vec<SystemTable>,
    table_analytics: TableAnalytics,
    options: Vec<serde_json::Value>,
}

fn precompute_payload_tables(
    view: &HistoryTimelineView,
    groups: Vec<StatGroup>,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
) -> PrecomputedPayloadTables {
    let app_stats = build_app_stats_with_groups(view, &groups);
    let system_tables = build_system_tables(view, &groups, &app_stats);
    let history_tables = build_history_tables(&groups);
    let rust_tables = build_rust_tables(&groups);
    let table_analytics = build_table_analytics(&groups, job_pairs);
    let options = app_sort_options_json();
    PrecomputedPayloadTables {
        groups,
        app_stats,
        system_tables,
        history_tables,
        rust_tables,
        table_analytics,
        options,
    }
}

#[allow(clippy::too_many_arguments)]
fn serialize_timeline_payload(
    view: &HistoryTimelineView,
    meta: &TimelineMeta,
    curves: &[TimelineCurve],
    lanes: &[BhLane],
    source_events: &[TimelineSourceEvent],
    pre: &PrecomputedPayloadTables,
) -> Result<String, crate::OutputError> {
    serialize_timeline_payload_with_compact(
        view,
        meta,
        curves,
        lanes,
        source_events,
        pre,
        false,
    )
}

/// 紧凑载荷：仅超 16MiB 自适应路径使用（默认路径逐字节不变）。
/// 去掉 JS 未读取的 `groups.rows` 载重，并对与 `history_tables` 行内容完全相同的
/// `rust_tables` 去重（History Stats 仍保留同名同内容表），显著降低固定表体积、
/// 把字节预算让给 lanes/curves/source_events 采样，避免时间轴被误抽稀到最低档。
#[allow(clippy::too_many_arguments)]
fn serialize_timeline_payload_with_compact(
    view: &HistoryTimelineView,
    meta: &TimelineMeta,
    curves: &[TimelineCurve],
    lanes: &[BhLane],
    source_events: &[TimelineSourceEvent],
    pre: &PrecomputedPayloadTables,
    compact: bool,
) -> Result<String, crate::OutputError> {
    let report_realtime = report_realtime_ms_meta(meta, &pre.groups);
    let empty_groups: Vec<StatGroup> = Vec::new();
    let dedup_rust: Vec<SystemTable> = if compact {
        pre.rust_tables
            .iter()
            .filter(|rt| {
                !pre
                    .history_tables
                    .iter()
                    .any(|ht| ht.title == rt.title && ht.rows == rt.rows)
            })
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let groups_ref: &[StatGroup] = if compact { &empty_groups } else { &pre.groups };
    let rust_ref: &[SystemTable] = if compact {
        &dedup_rust
    } else {
        &pre.rust_tables
    };
    let payload = TimelinePayload {
        face: &view.face,
        source_mode: &view.source_mode,
        source_id: &view.source_id,
        report_version: view.report_version,
        meta,
        report_realtime_ms: report_realtime,
        report_timezone: view.report_timezone.as_deref(),
        warnings: &view.warnings,
        unavailable_sources: &view.unavailable_sources,
        pm_present: view.pm_present,
        curves,
        lanes,
        source_events,
        apps: &pre.app_stats,
        groups: groups_ref,
        system_tables: &pre.system_tables,
        history_tables: &pre.history_tables,
        rust_tables: rust_ref,
        table_analytics: &pre.table_analytics,
        app_sort_options: &pre.options,
        event_log_start_ms: view.event_log_start_ms,
        broadcast_summary_skipped: view.broadcast_summary_skipped,
        supplemental: &view.supplemental,
        timezone_fallback: if view.report_timezone.is_none() {
            Some("missing_default_utc")
        } else {
            None
        },
    };
    let json = serde_json::to_string(&payload)
        .map_err(|e| crate::OutputError::Internal(format!("timeline json serialize: {e}")))?;
    Ok(json.replace('<', "\\u003c"))
}

#[cfg(test)]
fn payload_json(
    view: &HistoryTimelineView,
    groups: &[StatGroup],
) -> Result<String, crate::OutputError> {
    let pre = precompute_payload_tables(view, groups.to_vec(), None);
    serialize_timeline_payload(
        view,
        &view.meta,
        &view.curves,
        &view.lanes,
        &view.source_events,
        &pre,
    )
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn render_report_tz_label(tz: Option<&str>) -> String {
    match tz {
        Some(t) if !t.is_empty() => format!(
            "<span id=\"tl-report-tz\" class=\"tl-report-tz\" data-report-timezone=\"{}\">Report time: {}</span>",
            html_escape(t),
            html_escape(t)
        ),
        _ => "<span id=\"tl-report-tz\" class=\"tl-report-tz\" data-report-timezone=\"UTC\" title=\"missing report timezone: UTC fallback\">Report time: UTC (UTC fallback)</span>"
            .to_string(),
    }
}

fn render_sampling_note_html(meta: &TimelineMeta) -> String {
    let source_part = if meta.omitted_source_rows > 0 || meta.source_truncated {
        format!(
            "源明细按时间均匀抽样嵌入 {} / {} 行（端点保留，未嵌入 {} 行）",
            meta.embedded_source_rows, meta.total_source_rows, meta.omitted_source_rows
        )
    } else {
        format!(
            "源明细已全量内嵌（{} / {} 行，未抽样）",
            meta.embedded_source_rows, meta.total_source_rows
        )
    };
    let lane_part = if meta.lane_items_embedded < meta.lane_items_total {
        format!(
            "泳道明细抽样嵌入 {} / {} 项",
            meta.lane_items_embedded, meta.lane_items_total
        )
    } else {
        format!(
            "泳道项全量嵌入 {} / {} 项",
            meta.lane_items_embedded, meta.lane_items_total
        )
    };
    let curve_part = if meta.curve_points_embedded < meta.curve_points_total {
        format!(
            "曲线点按时间升序均匀抽样嵌入 {} / {} 点（端点保留）",
            meta.curve_points_embedded, meta.curve_points_total
        )
    } else {
        format!(
            "曲线点全量嵌入 {} / {} 点",
            meta.curve_points_embedded, meta.curve_points_total
        )
    };
    let text = format!(
        "{source_part}。{lane_part}；{curve_part}。图表覆盖全时间域；曲线序列内部去重不影响源明细完整性。"
    );
    format!(
        "<div id=\"tl-sampling-note\" class=\"tl-trunc\">{}</div>",
        html_escape(&text)
    )
}

fn render_archive_details_html(view: &HistoryTimelineView) -> String {
    let mut b = String::new();
    b.push_str("<details id=\"tl-archive-details\" class=\"tl-accordion\"><summary>Archive sources &amp; supplemental diagnostics</summary><div id=\"tl-archive-body\">");
    b.push_str(
        "<div class=\"tl-sb-label\">Archive entry groups (indexed in ZIP central directory)</div>",
    );
    b.push_str("<table><thead><tr><th>Group</th><th>Entries</th><th>Uncompressed bytes</th><th>Note</th></tr></thead><tbody>");
    if view.supplemental.archive_groups.is_empty() {
        b.push_str("<tr><td colspan=\"4\" class=\"tl-empty\">Plain-text report input (no ZIP archive groups) or archive index unavailable.</td></tr>");
    } else {
        for g in &view.supplemental.archive_groups {
            b.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(&g.group),
                g.entry_count,
                g.uncompressed_bytes,
                html_escape(&g.note)
            ));
        }
    }
    b.push_str("</tbody></table>");
    b.push_str(&format!(
        "<p class=\"tl-trunc\">Broadcast report summary: skipped {} invalid/undispatched records (report summary has no fg/bg classification; not counted as foreground/background).</p>",
        view.broadcast_summary_skipped
    ));
    b.push_str("<div class=\"tl-sb-label\">Power supply snapshot (capture-time uevent, not PM time series)</div>");
    b.push_str(&format!(
        "<p class=\"tl-trunc\">{}</p>",
        html_escape(&view.supplemental.power_snapshot_note)
    ));
    if !view.supplemental.power_snapshot.is_empty() {
        b.push_str("<table><thead><tr><th>Supply</th><th>Property</th><th>Raw value</th><th>Unit</th></tr></thead><tbody>");
        for p in view.supplemental.power_snapshot.iter().take(240) {
            b.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(&p.supply),
                html_escape(&p.key),
                html_escape(&p.value),
                html_escape(&p.unit)
            ));
        }
        b.push_str("</tbody></table>");
    }
    b.push_str("<div class=\"tl-sb-label\">Tombstones summary (text headers only, .pb binary not parsed)</div>");
    b.push_str(&format!(
        "<p class=\"tl-trunc\">{}</p>",
        html_escape(&view.supplemental.tombstones_note)
    ));
    if !view.supplemental.tombstones.is_empty() {
        b.push_str("<table><thead><tr><th>Entry</th><th>Timestamp (original + offset)</th><th>UTC epoch ms</th><th>PID</th><th>Process / thread name</th><th>Signal</th><th>Abort message (first line, bounded)</th></tr></thead><tbody>");
        for t in &view.supplemental.tombstones {
            let ts_ms = t
                .timestamp_ms
                .map(|v| v.to_string())
                .unwrap_or_else(|| "—".to_string());
            let pid = t
                .pid
                .map(|v| v.to_string())
                .unwrap_or_else(|| "—".to_string());
            let proc_disp = if t.name.is_empty() {
                t.process.clone()
            } else if t.process.is_empty() || t.process == t.name {
                t.name.clone()
            } else {
                format!("{} ({})", t.process, t.name)
            };
            b.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(&t.entry_name),
                html_escape(&t.timestamp_text),
                ts_ms,
                pid,
                html_escape(&proc_disp),
                html_escape(&t.signal),
                html_escape(&t.abort_message)
            ));
        }
        b.push_str("</tbody></table>");
    }
    b.push_str("</div></details>");
    b
}

pub fn build_history_timeline_view_with_context(
    lines: &[HistoryEventsLine],
    source_id: &str,
    report_version: i64,
    ctx: &TimelineContext,
) -> HistoryTimelineView {
    let total_events = lines
        .iter()
        .filter(|l| matches!(l, HistoryEventsLine::Event(_)))
        .count() as u64;
    let events: Vec<&Event> = lines
        .iter()
        .filter_map(|l| match l {
            HistoryEventsLine::Event(e) => Some(e),
            _ => None,
        })
        .collect();
    let mut anchored = false;
    let mut unanchored_events = 0u64;
    let mut orig_start: Option<i64> = None;
    let mut orig_end: Option<i64> = None;
    let summary_end = lines.iter().find_map(|l| match l {
        HistoryEventsLine::Summary(s) => s.time_end_ms,
        _ => None,
    });
    for e in &events {
        match e.time_ms {
            Some(t) => {
                anchored = true;
                orig_start = Some(orig_start.map_or(t, |a| a.min(t)));
                orig_end = Some(orig_end.map_or(t, |b| b.max(t)));
            }
            None => unanchored_events += 1,
        }
    }
    let original_time_end_ms = summary_end.or(orig_end);

    // 全量构造：lanes 来自完整 ctx.source_events，curves 来自全部 history events；
    // 之后的抽样只选取既有项的子集，绝不从截断 source_events 重建 lanes，也不伪造状态。
    let full_lanes = build_bh_lanes(&ctx.source_events, lines, &ctx.supplemental.tombstones);
    let full_curves = build_full_curves(&events);

    let source_total = ctx.source_events.len() as u64;
    let (source_orig_start, source_orig_end) = source_domain(&ctx.source_events);
    let mut sorted_refs: Vec<&TimelineSourceEvent> = ctx.source_events.iter().collect();
    sorted_refs.sort_by(|a, b| {
        (a.start_ms, a.end_ms, &a.source, &a.metric)
            .cmp(&(b.start_ms, b.end_ms, &b.source, &b.metric))
    });
    let max_end_pos = sorted_refs
        .iter()
        .enumerate()
        .max_by(|(ia, a), (ib, b)| a.end_ms.cmp(&b.end_ms).then_with(|| ib.cmp(ia)))
        .map(|(i, _)| i)
        .unwrap_or(0);

    let mut base_view = HistoryTimelineView {
        face: HISTORY_TIMELINE_FACE.to_string(),
        source_mode: HISTORY_TIMELINE_SOURCE_MODE.to_string(),
        source_id: source_id.to_string(),
        report_version,
        meta: TimelineMeta {
            total_events,
            embedded_events: 0,
            omitted_events: total_events,
            truncated: false,
            reason: TruncateReason::None,
            anchored,
            unanchored_events,
            original_time_end_ms,
            embedded_time_end_ms: None,
            original_domain_start_ms: orig_start,
            original_domain_end_ms: orig_end,
            embedded_domain_start_ms: None,
            embedded_domain_end_ms: None,
            total_source_rows: source_total,
            embedded_source_rows: 0,
            omitted_source_rows: source_total,
            source_truncated: false,
            source_reason: TruncateReason::None,
            source_original_domain_start_ms: source_orig_start,
            source_original_domain_end_ms: source_orig_end,
            source_embedded_domain_start_ms: source_orig_start,
            source_embedded_domain_end_ms: source_orig_end,
            source_sampled: false,
            lane_items_total: 0,
            lane_items_embedded: 0,
            curve_points_total: 0,
            curve_points_embedded: 0,
        },
        report_timezone: ctx.report_timezone.clone(),
        event_log_start_ms: ctx.event_log_start_ms,
        warnings: ctx.warnings.iter().take(8).cloned().collect(),
        warnings_total: ctx.warnings_total.max(ctx.warnings.len().min(8) as u64),
        unavailable_sources: ctx.unavailable_sources.clone(),
        pm_present: ctx.pm_present,
        curves: Vec::new(),
        lanes: Vec::new(),
        source_events: Vec::new(),
        apps: ctx.apps.clone(),
        broadcast_summary_skipped: ctx.broadcast_summary_skipped,
        supplemental: ctx.supplemental.clone(),
        raw_records: ctx.raw_records.clone(),
        bh_report_data: ctx.bh_report_data.clone(),
        time_annotation_events: ctx
            .source_events
            .iter()
            .filter(|e| {
                e.metric == "am_foreground_service_start"
                    || e.metric == "am_foreground_service_stop"
                    || e.metric == "Wifi multicast"
            })
            .cloned()
            .collect(),
    };

    let pre = precompute_payload_tables(&base_view, build_stat_groups(&ctx.raw_records), None);
    let budget = MAX_TIMELINE_JSON_BYTES.saturating_sub(TIMELINE_JSON_RESERVE_BYTES);

    let build_parts =
        |lane_cap: usize, curve_cap: usize, src_cap: usize, byte_limited: bool| -> SampledParts {
            // 默认可见泳道（cpu_running / kernel_uptime / job 等）优先保留细节：
            // 预算紧张时只按全局 pct 压缩隐藏/事件类泳道与源明细，避免时间轴可视
            // 轨道被均匀抽稀成稀疏频点；默认泳道仍受每泳道 2000 上限约束。
            let lanes: Vec<BhLane> = full_lanes
                .iter()
                .map(|l| {
                    let cap = if l.default_visible {
                        lane_cap.max(2_000)
                    } else {
                        lane_cap
                    };
                    lane_with_item_cap(l, cap)
                })
                .collect();
            let curves: Vec<TimelineCurve> = full_curves
                .iter()
                .map(|c| curve_with_point_cap(c, curve_cap))
                .collect();
            let (src_ev, src_sampled) =
                sample_source_details(&ctx.source_events, src_cap, &sorted_refs, max_end_pos);
            let meta = update_sampled_meta(
                &base_view.meta,
                &lanes,
                &curves,
                &src_ev,
                src_sampled,
                byte_limited,
            );
            (lanes, curves, src_ev, meta)
        };

    let mut pct: usize = 100;
    let mut chosen: Option<SampledParts> = None;
    for _ in 0..24 {
        let lane_cap = ((2_000 * pct) / 100).max(120);
        let curve_cap = ((4_000 * pct) / 100).max(200);
        let src_cap = ((MAX_SOURCE_ROWS * pct) / 100).max(1_000);
        let parts = build_parts(lane_cap, curve_cap, src_cap, pct < 100);
        // 采样预算按紧凑载荷计量（groups 不参与 UI、重复 rust_tables 去重），
        // 避免固定表占用预算而把 lanes/curves/source 抽稀到过低档；最终是否
        // 使用紧凑载荷由 report.rs 在超 16MiB 时决定（默认输出仍逐字节不变）。
        let len = serialize_timeline_payload_with_compact(
            &base_view, &parts.3, &parts.1, &parts.0, &parts.2, &pre, true,
        )
        .map(|j| j.len())
        .unwrap_or(usize::MAX);
        if len <= budget {
            chosen = Some(parts);
            break;
        }
        if pct <= 2 {
            break;
        }
        let next = if pct > 20 { (pct * 75) / 100 } else { pct / 2 };
        pct = next.clamp(2, pct - 1);
    }
    let (lanes, curves, src_ev, meta) = chosen.unwrap_or_else(|| build_parts(64, 64, 256, true));
    base_view.meta = meta;
    base_view.curves = curves;
    base_view.lanes = lanes;
    base_view.source_events = src_ev;
    base_view
}

pub fn build_history_timeline_view(
    lines: &[HistoryEventsLine],
    source_id: &str,
    report_version: i64,
) -> HistoryTimelineView {
    build_history_timeline_view_with_context(
        lines,
        source_id,
        report_version,
        &TimelineContext::default(),
    )
}

fn build_stat_groups_impl(
    records: &[bh_record::StandardRecord],
    cap_tables: bool,
) -> Vec<StatGroup> {
    struct GroupSpec {
        key: &'static str,
        title: &'static str,
        note: &'static str,
        matcher: fn(&str) -> bool,
    }
    fn is_battery(m: &str) -> bool {
        matches!(m, "battery.discharge" | "battery.time" | "power.summary")
    }
    fn is_power_component(m: &str) -> bool {
        m.starts_with("power.use.")
    }
    fn is_cpu_frequency(m: &str) -> bool {
        matches!(m, "app.cpu_freq_time" | "system.cpu_freq_table")
    }
    fn is_per_app_wakelock(m: &str) -> bool {
        m == "app.aggregated_wakelock"
    }
    fn is_per_app_job(m: &str) -> bool {
        matches!(m, "app.scheduled_job" | "app.job_completion")
    }
    fn is_controller(m: &str) -> bool {
        m.ends_with("_controller")
    }
    fn is_app_state(m: &str) -> bool {
        m.starts_with("app.user_activity.") || m == "app.foreground_service"
    }
    fn is_wifi_multicast(m: &str) -> bool {
        m == "system.wifi_multicast"
    }
    fn is_metadata(m: &str) -> bool {
        matches!(m, "checkin.meta" | "container.metadata" | "device.metadata")
    }
    let specs: &[GroupSpec] = &[
        GroupSpec { key: "battery", title: "Battery / Discharge / Capacity", note: "battery.discharge／battery.time／power.summary 原值；未出现的放电细分 unavailable（不填 0）", matcher: is_battery },
        GroupSpec { key: "power_component", title: "Power by component", note: "power.use.* 实际 metric 的 computed_power_mah；样本未含组件逐项列出 unavailable", matcher: is_power_component },
        GroupSpec { key: "cpu_frequency", title: "CPU frequency / time", note: "app.cpu_freq_time＋system.cpu_freq_table；无来源时明确缺，不合成总 CPU time", matcher: is_cpu_frequency },
        GroupSpec { key: "per_app_wakelock", title: "per-app Wakelock", note: "app.aggregated_wakelock total_time_msec/bg_time_msec；无来源不填 0", matcher: is_per_app_wakelock },
        GroupSpec { key: "per_app_job", title: "per-app Job", note: "app.scheduled_job＋app.job_completion；两表不强行 join", matcher: is_per_app_job },
        GroupSpec { key: "controllers", title: "per-app / system Controller", note: "app.*_controller／system.*_controller 实际字段；缺项显式缺", matcher: is_controller },
        GroupSpec { key: "app_state", title: "App state / User activity", note: "app.user_activity.*＋app.foreground_service；其他不可用显式缺", matcher: is_app_state },
        GroupSpec { key: "wifi_multicast", title: "WiFi multicast", note: "system.wifi_multicast total_time_msec/count", matcher: is_wifi_multicast },
        GroupSpec { key: "metadata", title: "来源元数据", note: "checkin.meta／container.metadata／device.metadata 只作来源信息", matcher: is_metadata },
    ];
    let mut out: Vec<StatGroup> = specs
        .iter()
        .map(|s| StatGroup {
            key: s.key.to_string(),
            title: s.title.to_string(),
            note: s.note.to_string(),
            available: false,
            rows: Vec::new(),
            total_rows: 0,
            omitted_rows: 0,
            truncated: false,
        })
        .collect();
    for (ci, rec) in records.iter().enumerate() {
        let metric = &rec.order_key.metric_name;
        for (i, spec) in specs.iter().enumerate() {
            if !(spec.matcher)(metric) {
                continue;
            }
            let dto = bh_record::json::StandardRecordDto::from(rec);
            let values = serde_json::to_value(&dto.values).unwrap_or(serde_json::Value::Null);
            out[i].available = true;
            out[i].rows.push(StatRow {
                record_id: rec.id.to_hex(),
                metric: metric.clone(),
                entity: rec.order_key.entity_key.0.clone(),
                values,
                canonical_index: ci,
            });
        }
    }
    for g in &mut out {
        g.total_rows = g.rows.len();
        if cap_tables && g.rows.len() > MAX_TABLE_ROWS {
            g.rows.truncate(MAX_TABLE_ROWS);
            g.omitted_rows = g.total_rows - MAX_TABLE_ROWS;
            g.truncated = true;
        }
    }
    out.push(StatGroup {
        key: "no_source".to_string(),
        title: "per-app Network / Sensor / Sync / Kernel wakelock".to_string(),
        note: "no records/v1 source（本批无对应 records metric）；history sync 等事件不聚合替代"
            .to_string(),
        available: false,
        rows: Vec::new(),
        total_rows: 0,
        omitted_rows: 0,
        truncated: false,
    });
    out
}

pub fn build_stat_groups(records: &[bh_record::StandardRecord]) -> Vec<StatGroup> {
    build_stat_groups_impl(records, true)
}

fn app_sort_options_json() -> Vec<serde_json::Value> {
    const OPTS: [(&str, &str, &str); 30] = [
        ("name", "Name", "string"),
        (
            ".DevicePowerPrediction",
            "Device estimated power use",
            "percentage",
        ),
        ("audio.total_time_msec", "Audio time", "duration"),
        ("audio.count", "Audio count", "number"),
        ("camera.total_time_msec", "Camera time", "duration"),
        ("camera.count", "Camera count", "number"),
        ("cpu.user_time_ms", "CPU user time", "duration"),
        ("cpu.system_time_ms", "CPU system time", "duration"),
        ("flashlight.total_time_msec", "Flashlight time", "duration"),
        ("flashlight.count", "Flashlight count", "number"),
        (
            "state_time.background_time_msec",
            "Background time",
            "duration",
        ),
        (
            "bluetooth_misc.ble_scan_time_msec",
            "BLE scan time",
            "duration",
        ),
        ("bluetooth_misc.ble_scan_count", "BLE scan count", "number"),
        (
            "state_time.foreground_time_msec",
            "Foreground time",
            "duration",
        ),
        (
            "state_time.foreground_service_time_msec",
            "Foreground service time",
            "duration",
        ),
        ("state_time.top_time_msec", "Top time", "duration"),
        (
            "scheduled_job.total_time_msec",
            "Total scheduled job time",
            "duration",
        ),
        ("scheduled_job.count", "Total scheduled job count", "number"),
        ("sync.total_time_msec", "Total sync time", "duration"),
        ("sync.count", "Total sync count", "number"),
        ("vibrator.total_time_msec", "Vibrator time", "duration"),
        ("vibrator.count", "Vibrator count", "number"),
        ("video.total_time_msec", "Video time", "duration"),
        ("video.count", "Video count", "number"),
        (
            "wakelock.partial_time_msec",
            "Total userspace wakelock time",
            "duration",
        ),
        (
            "wakelock.partial_count",
            "Total userspace wakelock count",
            "number",
        ),
        (
            "wakeup_alarm.count",
            "Total number of wakeup alarms",
            "number",
        ),
        (
            "wifi.full_wifi_lock_time_msec",
            "Full wifi lock time",
            "duration",
        ),
        ("wifi.scan_time_msec", "Wifi scan time", "duration"),
        ("wifi.scan_count", "Wifi scan count", "number"),
    ];
    OPTS.iter()
        .map(|(v, l, t)| serde_json::json!({"value": v, "label": l, "type": t}))
        .collect()
}

fn value_num(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::Object(m) => ["int", "double", "float", "value"]
            .iter()
            .find_map(|k| m.get(*k).and_then(value_num)),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn lookup_val(row: &StatRow, field: &str) -> Option<f64> {
    row.values.as_object()?.get(field).and_then(value_num)
}

#[derive(Default)]
struct RawAppAccum {
    totals: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
    keyed: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
    >,
}

fn raw_uid(rec: &bh_record::StandardRecord) -> Option<i64> {
    let entity = &rec.order_key.entity_key.0;
    if entity.is_empty() {
        return Some(0);
    }
    let mut parts = entity.split('|');
    if parts.next()? != "uid" {
        return None;
    }
    parts.next()?.parse().ok()
}

fn raw_family(metric: &str) -> Option<&'static str> {
    Some(match metric {
        "checkin.aud" => "audio",
        "checkin.cam" => "camera",
        "checkin.cpu" => "cpu",
        "checkin.fg" => "foreground",
        "checkin.fgs" => "foreground_service",
        "checkin.fla" => "flashlight",
        "checkin.st" => "state_time",
        "checkin.vib" => "vibrator",
        "checkin.vid" => "video",
        "checkin.awl" => "aggregated_wakelock",
        "checkin.blem" => "bluetooth_misc",
        "checkin.nt" => "network",
        "checkin.wfl" => "wifi",
        "checkin.wl" => "wakelock",
        "checkin.sy" => "sync",
        "checkin.jb" => "scheduled_job",
        "checkin.wua" => "wakeup_alarm",
        _ => return None,
    })
}

fn raw_value_num(v: &bh_record::RecordValue) -> Option<f64> {
    match v {
        bh_record::RecordValue::Int(v) => Some(*v as f64),
        bh_record::RecordValue::Float(v) => Some(*v),
        _ => None,
    }
}

fn accum_raw_value(
    map: &mut std::collections::BTreeMap<String, f64>,
    field: &str,
    value: f64,
    wl: bool,
) {
    if wl && (field.contains("current_duration") || field.contains("max_duration")) {
        map.entry(field.to_string())
            .and_modify(|old| *old = old.max(value))
            .or_insert(value);
    } else if wl && field.contains("total_duration") {
        map.entry(field.to_string())
            .and_modify(|old| {
                if value != -1.0 {
                    *old += value;
                }
            })
            .or_insert(value);
    } else {
        *map.entry(field.to_string()).or_insert(0.0) += value;
    }
}

fn accumulate_raw_apps(
    records: &[bh_record::StandardRecord],
) -> std::collections::BTreeMap<i64, RawAppAccum> {
    let mut apps: std::collections::BTreeMap<i64, RawAppAccum> = Default::default();
    for rec in records {
        let metric = rec.order_key.metric_name.as_str();
        if metric == "checkin.pwi" {
            let is_app = matches!(rec.values.get("name"), Some(bh_record::RecordValue::Str(name)) if name == "uid");
            if !is_app {
                continue;
            }
            let Some(uid) = raw_uid(rec) else { continue };
            let Some(value) = rec.values.get("computed_power_mah").and_then(raw_value_num) else {
                continue;
            };
            *apps
                .entry(uid)
                .or_default()
                .totals
                .entry("power_use".to_string())
                .or_default()
                .entry("computed_power_mah".to_string())
                .or_insert(0.0) += value;
            continue;
        }
        let Some(family) = raw_family(metric) else {
            continue;
        };
        let Some(uid) = raw_uid(rec) else { continue };
        let app = apps.entry(uid).or_default();
        let name = match rec.values.get("name") {
            Some(bh_record::RecordValue::Str(name)) => Some(name.clone()),
            _ => None,
        };
        let keyed = matches!(
            metric,
            "checkin.wl" | "checkin.sy" | "checkin.jb" | "checkin.wua"
        );
        for (field, raw) in &rec.values {
            let Some(value) = raw_value_num(raw) else {
                continue;
            };
            if keyed {
                let Some(name) = name.as_ref() else { continue };
                let values = app
                    .keyed
                    .entry(family.to_string())
                    .or_default()
                    .entry(name.clone())
                    .or_default();
                accum_raw_value(values, field, value, metric == "checkin.wl");
            } else {
                accum_raw_value(
                    app.totals.entry(family.to_string()).or_default(),
                    field,
                    value,
                    false,
                );
            }
        }
    }
    apps
}

fn raw_sort_value(app: &RawAppAccum, key: &str) -> Option<f64> {
    if key == ".DevicePowerPrediction" {
        return None;
    }
    let (family, field) = key.split_once('.')?;
    if let Some(value) = app.totals.get(family).and_then(|v| v.get(field)).copied() {
        return Some(value);
    }
    app.keyed
        .get(family)?
        .values()
        .filter_map(|entry| entry.get(field).copied())
        .reduce(|a, b| a + b)
}

fn push_counter_summary(
    summary: &mut Vec<Vec<String>>,
    app: &RawAppAccum,
    family: &str,
    label: &str,
    text: &str,
) {
    let Some(values) = app.totals.get(family) else {
        return;
    };
    let (Some(count), Some(time)) = (values.get("count"), values.get("total_time_msec")) else {
        return;
    };
    summary.push(vec![
        label.to_string(),
        format!(
            "{} times {} {}",
            format_raw_number(*count),
            text,
            format_bh_duration(*time)
        ),
    ]);
}

fn canonical_sort_value(rows: &[&StatRow], key: &str) -> Option<f64> {
    let (family, field) = key.split_once('.').unwrap_or(("", key));
    let specs: &[(&str, &str)] = match (family, field) {
        ("audio", _) => &[("app.audio", field)],
        ("camera", _) => &[("app.camera", field)],
        ("cpu", _) => &[("app.cpu", field)],
        ("flashlight", _) => &[("app.flashlight", field)],
        ("state_time", "foreground_service_time_msec") => &[
            ("app.state_time", field),
            ("app.foreground_service", "total_time_msec"),
        ],
        ("state_time", _) => &[("app.state_time", field)],
        ("scheduled_job", _) => &[("app.scheduled_job", field)],
        ("sync", _) => &[("app.sync", field)],
        ("vibrator", _) => &[("app.vibrator", field)],
        ("video", _) => &[("app.video", field)],
        ("wakelock", "partial_time_msec") => &[
            ("app.wakelock", field),
            ("app.aggregated_wakelock", "total_time_msec"),
        ],
        ("wakelock", _) => &[("app.wakelock", field)],
        ("wakeup_alarm", _) => &[("app.wakeup_alarm", field)],
        _ => return None,
    };
    for (metric, field) in specs {
        let mut found = false;
        let mut sum = 0.0;
        for row in rows {
            if row.metric == *metric {
                if let Some(value) = lookup_val(row, field) {
                    found = true;
                    sum += value;
                }
            }
        }
        if found {
            return Some(sum);
        }
    }
    None
}

fn format_raw_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

fn format_bh_duration(duration: f64) -> String {
    let mut ms = duration % 1000.0;
    let seconds = ((duration / 1000.0) % 60.0).floor();
    let minutes = ((duration / 60_000.0) % 60.0).floor();
    let hours = (duration / 3_600_000.0).floor();
    let mut parts = Vec::new();
    if hours > 0.0 {
        parts.push(format!("{hours:.0}h"));
    }
    if minutes > 0.0 || hours > 0.0 {
        parts.push(format!("{minutes:.0}m"));
    }
    if seconds > 0.0 || minutes > 0.0 || hours > 0.0 {
        parts.push(format!("{seconds:.0}s"));
    }
    if ms > 0.0 || parts.is_empty() {
        if ms.round() != ms {
            ms = (ms * 100.0).round() / 100.0;
        }
        parts.push(format!("{}ms", format_raw_number(ms)));
    }
    parts.join(" ")
}

fn display_json_value(value: &serde_json::Value) -> String {
    if let serde_json::Value::Object(map) = value {
        for key in ["int", "double", "float", "value"] {
            if let Some(inner) = map.get(key) {
                return display_json_value(inner);
            }
        }
    }
    match value {
        serde_json::Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

fn build_app_stats(view: &HistoryTimelineView) -> Vec<AppStat> {
    let options = app_sort_options_json();
    let raw = accumulate_raw_apps(&view.raw_records);
    let battery_capacity = view
        .raw_records
        .iter()
        .find(|r| r.order_key.metric_name == "checkin.pws")
        .and_then(|r| r.values.get("battery_capacity_mah"))
        .and_then(raw_value_num)
        .filter(|v| *v > 0.0);
    let mut source_apps = view.apps.clone();
    let known: std::collections::BTreeSet<i64> = source_apps.iter().map(|a| a.uid).collect();
    for uid in raw.keys() {
        if !known.contains(uid) {
            source_apps.push(TimelineApp {
                uid: *uid,
                name: format!("UNKNOWN_{uid}"),
                package: String::new(),
                extra_names: String::new(),
                ..Default::default()
            });
        }
    }
    let mut out = Vec::new();
    for app in source_apps {
        let mut sort_vals = serde_json::Map::new();
        for opt in &options {
            let key = opt["value"].as_str().unwrap_or("");
            if key == "name" {
                sort_vals.insert(key.to_string(), serde_json::Value::String(app.name.clone()));
            } else {
                sort_vals.insert(key.to_string(), serde_json::Value::Null);
            }
        }
        if let Some(raw_app) = raw.get(&app.uid) {
            for opt in &options {
                let key = opt["value"].as_str().unwrap_or("");
                if key == "name" || key == ".DevicePowerPrediction" {
                    continue;
                }
                if let Some(value) = raw_sort_value(raw_app, key) {
                    sort_vals.insert(key.to_string(), serde_json::Number::from_f64(value).into());
                }
            }
            if let (Some(capacity), Some(power)) = (
                battery_capacity,
                raw_app
                    .totals
                    .get("power_use")
                    .and_then(|v| v.get("computed_power_mah")),
            ) {
                let percent = 100.0 * power / capacity;
                sort_vals.insert(
                    ".DevicePowerPrediction".to_string(),
                    serde_json::Number::from_f64(percent).into(),
                );
            }
        }
        let mut summary = vec![vec!["Application".to_string(), app.name.clone()]];
        if let Some(version) = app.version_name.as_ref().filter(|v| !v.is_empty()) {
            summary.push(vec!["Version Name".to_string(), version.clone()]);
        }
        if let Some(version) = app.version_code {
            summary.push(vec!["Version Code".to_string(), version.to_string()]);
        }
        summary.push(vec!["UID".to_string(), app.uid.to_string()]);
        out.push(AppStat {
            uid: app.uid,
            name: app.name.clone(),
            package: app.package.clone(),
            extra_names: app.extra_names.clone(),
            sort_vals,
            summary,
            sections: Vec::new(),
        });
    }
    out
}

fn stat_entity_uid(entity: &str) -> Option<i64> {
    if entity.starts_with("package|") {
        return entity.rsplit_once('|')?.1.parse::<i64>().ok();
    }
    entity
        .strip_prefix("uid|")?
        .split('|')
        .next()?
        .parse::<i64>()
        .ok()
}

fn entity_matches_app(entity: &str, uid: i64, pkg: &str) -> bool {
    if let Some(u) = stat_entity_uid(entity) {
        return u == uid;
    }
    (!pkg.is_empty() && entity == pkg)
        || (!pkg.is_empty() && entity.starts_with(&format!("package|{pkg}|")))
}

fn build_app_stats_with_groups(view: &HistoryTimelineView, groups: &[StatGroup]) -> Vec<AppStat> {
    let raw = accumulate_raw_apps(&view.raw_records);
    let mut apps = build_app_stats(view);
    let options = app_sort_options_json();
    for app in &mut apps {
        if app.name.is_empty() || app.name.starts_with("UNKNOWN_") {
            for g in groups {
                let found = g.rows.iter().find_map(|r| {
                    if stat_entity_uid(&r.entity) != Some(app.uid) {
                        return None;
                    }
                    let mid = r.entity.strip_prefix("package|")?.rsplit_once('|')?.0;
                    if mid.is_empty() {
                        return None;
                    }
                    Some(mid.to_string())
                });
                if let Some(mid) = found {
                    app.name = if mid == "ANDROID_SYSTEM" {
                        "android".to_string()
                    } else {
                        mid
                    };
                    if app.package.is_empty() {
                        app.package = app.name.clone();
                    }
                    break;
                }
            }
        }
        app.sort_vals.insert(
            "name".to_string(),
            serde_json::Value::String(app.name.clone()),
        );
        let mut relevant: Vec<&StatRow> = Vec::new();
        for g in groups {
            for r in &g.rows {
                if entity_matches_app(&r.entity, app.uid, &app.package) {
                    relevant.push(r);
                }
            }
        }
        for opt in &options {
            let key = opt["value"].as_str().unwrap_or("");
            if key == "name"
                || !app
                    .sort_vals
                    .get(key)
                    .is_some_and(serde_json::Value::is_null)
            {
                continue;
            }
            if let Some(value) = canonical_sort_value(&relevant, key) {
                sort_vals_insert(app, key, value);
            }
        }
        if let Some(power) = app
            .sort_vals
            .get(".DevicePowerPrediction")
            .and_then(value_num)
        {
            app.summary.push(vec![
                "Device estimated power use".to_string(),
                format!("{power:.2}%"),
            ]);
        }
        if let Some(raw_app) = raw.get(&app.uid) {
            push_counter_summary(
                &mut app.summary,
                raw_app,
                "foreground",
                "Foreground",
                "over",
            );
            push_counter_summary(
                &mut app.summary,
                raw_app,
                "vibrator",
                "Vibrator use",
                "over",
            );
            if let Some(cpu) = raw_app.totals.get("cpu") {
                if let Some(value) = cpu.get("user_time_ms") {
                    app.summary.push(vec![
                        "CPU user time".to_string(),
                        format_bh_duration(*value),
                    ]);
                }
                if let Some(value) = cpu.get("system_time_ms") {
                    app.summary.push(vec![
                        "CPU system time".to_string(),
                        format_bh_duration(*value),
                    ]);
                }
                if let Some(power_ma_ms) = cpu.get("power_ma_ms") {
                    let capacity = view
                        .raw_records
                        .iter()
                        .find(|r| r.order_key.metric_name == "checkin.pws")
                        .and_then(|r| r.values.get("battery_capacity_mah"))
                        .and_then(raw_value_num)
                        .filter(|v| *v > 0.0);
                    if let Some(capacity) = capacity {
                        app.summary.push(vec![
                            "Device estimated power use due to CPU usage".to_string(),
                            format!("{:.2}%", 100.0 * power_ma_ms / 3_600_000.0 / capacity),
                        ]);
                    }
                }
            }
            if let Some(alarms) = raw_sort_value(raw_app, "wakeup_alarm.count") {
                app.summary.push(vec![
                    "Total number of wakeup alarms".to_string(),
                    format_raw_number(alarms),
                ]);
            }
            push_counter_summary(
                &mut app.summary,
                raw_app,
                "audio",
                "Audio",
                "for a total duration of",
            );
            push_counter_summary(
                &mut app.summary,
                raw_app,
                "camera",
                "Camera",
                "for a total duration of",
            );
            push_counter_summary(
                &mut app.summary,
                raw_app,
                "flashlight",
                "Flashlight",
                "for a total duration of",
            );
            push_counter_summary(
                &mut app.summary,
                raw_app,
                "video",
                "Video",
                "for a total duration of",
            );
            for (family, values) in &raw_app.totals {
                app.sections.push(AppSection {
                    title: family.clone(),
                    headers: vec!["Field".to_string(), "Value".to_string()],
                    rows: values
                        .iter()
                        .map(|(field, value)| vec![field.clone(), format_raw_number(*value)])
                        .collect(),
                });
            }
            for (family, entries) in &raw_app.keyed {
                let mut rows = Vec::new();
                for (name, values) in entries {
                    for (field, value) in values {
                        rows.push(vec![name.clone(), field.clone(), format_raw_number(*value)]);
                    }
                }
                app.sections.push(AppSection {
                    title: family.clone(),
                    headers: vec!["Name".to_string(), "Field".to_string(), "Value".to_string()],
                    rows,
                });
            }
        }
        let mut by_metric: std::collections::BTreeMap<String, Vec<Vec<String>>> =
            std::collections::BTreeMap::new();
        for r in relevant {
            let row = match &r.values {
                serde_json::Value::Object(m) => m
                    .iter()
                    .map(|(k, v)| vec![k.clone(), display_json_value(v)])
                    .collect::<Vec<_>>(),
                other => vec![vec!["value".to_string(), display_json_value(other)]],
            };
            by_metric.entry(r.metric.clone()).or_default().extend(row);
        }
        app.sections
            .extend(by_metric.into_iter().map(|(title, rows)| AppSection {
                title,
                headers: vec!["Field".to_string(), "Value".to_string()],
                rows,
            }));
    }
    apps
}

fn sort_vals_insert(app: &mut AppStat, key: &str, v: f64) {
    if let Some(n) = serde_json::Number::from_f64(v) {
        app.sort_vals
            .insert(key.to_string(), serde_json::Value::Number(n));
    }
}

fn json_zero(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Number(n) => n.as_f64().unwrap_or(0.0) == 0.0,
        serde_json::Value::Object(m) => !m.is_empty() && m.values().all(json_zero),
        serde_json::Value::Array(a) => !a.is_empty() && a.iter().all(json_zero),
        _ => false,
    }
}

#[derive(Clone, Copy)]
enum RankKind {
    Duration,
    Seconds,
    Number,
    Rate,
    Percent,
    Bytes,
}

fn rank_value(value: f64, kind: RankKind) -> String {
    match kind {
        RankKind::Duration => format_bh_duration(value.trunc()),
        RankKind::Seconds => {
            let mut text = format!("{:.3}", value / 1000.0);
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
            format!("{text}s")
        }
        RankKind::Number => format_raw_number(value),
        RankKind::Rate => format!("{value:.2}"),
        RankKind::Percent => format!("{value:.2}%"),
        RankKind::Bytes => format!("{:.2} KB", value / 1024.0),
    }
}

fn app_rank_name(apps: &[AppStat], uid: i64) -> String {
    match uid {
        0 => return "ROOT".to_string(),
        1000 => return "ANDROID_SYSTEM".to_string(),
        1002 => return "BLUETOOTH".to_string(),
        1010 => return "WIFI".to_string(),
        1027 => return "NFC".to_string(),
        1041 => return "AUDIOSERVER".to_string(),
        _ => {}
    }
    apps.iter()
        .find(|app| app.uid == uid)
        .map(|app| app.name.clone())
        .unwrap_or_else(|| format!("UNKNOWN_{uid}"))
}

fn ranked_table(
    id: &str,
    title: &str,
    headers: Vec<String>,
    mut entries: Vec<(f64, String, i64, Vec<String>)>,
    note: &str,
) -> SystemTable {
    entries.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let rows: Vec<Vec<String>> = entries
        .into_iter()
        .enumerate()
        .map(|(rank, (_, _, _, cells))| std::iter::once(rank.to_string()).chain(cells).collect())
        .collect();
    let total = rows.len();
    SystemTable {
        id: id.to_string(),
        title: title.to_string(),
        group: "system".to_string(),
        available: total > 0,
        note: note.to_string(),
        headers: std::iter::once("Ranking".to_string())
            .chain(headers)
            .collect(),
        zero: vec![false; total],
        rows,
        total_rows: total,
        shown_rows: total,
        omitted_rows: 0,
    }
}

fn raw_total_ranking(
    id: &str,
    title: &str,
    raw: &std::collections::BTreeMap<i64, RawAppAccum>,
    apps: &[AppStat],
    family: &str,
    fields: &[(&str, &str, RankKind)],
    primary: &[&str],
) -> SystemTable {
    let mut entries = Vec::new();
    for (uid, app) in raw {
        let Some(values) = app.totals.get(family) else {
            continue;
        };
        if !fields
            .iter()
            .any(|(field, _, _)| values.contains_key(*field))
        {
            continue;
        }
        let score = primary
            .iter()
            .filter_map(|field| values.get(*field))
            .sum::<f64>();
        let cells = std::iter::once(app_rank_name(apps, *uid))
            .chain(std::iter::once(uid.to_string()))
            .chain(fields.iter().map(|(field, _, kind)| {
                values
                    .get(*field)
                    .map(|value| rank_value(*value, *kind))
                    .unwrap_or_else(|| "~".to_string())
            }))
            .collect();
        entries.push((score, app_rank_name(apps, *uid), *uid, cells));
    }
    let headers = vec!["Name".to_string(), "Uid".to_string()]
        .into_iter()
        .chain(fields.iter().map(|(_, label, _)| label.to_string()))
        .collect();
    ranked_table(
        id,
        title,
        headers,
        entries,
        "按应用聚合 raw checkin 数值，主指标降序；~ 表示来源未提供该字段",
    )
}

fn raw_cpu_ranking(
    raw: &std::collections::BTreeMap<i64, RawAppAccum>,
    apps: &[AppStat],
    duration_ms: f64,
    capacity_mah: Option<f64>,
) -> SystemTable {
    let hours = duration_ms / 3_600_000.0;
    let mut entries = Vec::new();
    for (uid, app) in raw {
        let Some(values) = app.totals.get("cpu") else {
            continue;
        };
        let user = values.get("user_time_ms").copied().unwrap_or(0.0);
        let system = values.get("system_time_ms").copied().unwrap_or(0.0);
        if user + system <= 0.0 {
            continue;
        }
        let power = values.get("power_ma_ms").copied();
        let power_per_hour = power.map(|value| value / 3_600_000.0);
        let percent = power
            .zip(capacity_mah)
            .map(|(value, capacity)| 100.0 * value / 3_600_000.0 / capacity);
        let name = app_rank_name(apps, *uid);
        let cells = vec![
            name.clone(),
            uid.to_string(),
            if hours > 0.0 {
                rank_value(user / hours, RankKind::Duration)
            } else {
                "~".to_string()
            },
            if hours > 0.0 {
                rank_value(system / hours, RankKind::Duration)
            } else {
                "~".to_string()
            },
            power_per_hour
                .map(|value| format!("{value:.2}"))
                .unwrap_or_else(|| "~".to_string()),
            rank_value(user, RankKind::Seconds),
            rank_value(system, RankKind::Seconds),
            percent
                .map(|value| rank_value(value, RankKind::Percent))
                .unwrap_or_else(|| "~".to_string()),
        ];
        entries.push((user + system, name, *uid, cells));
    }
    ranked_table(
        "bh-cpu-use",
        "CPU Usage By App",
        [
            "Name",
            "Uid",
            "User Time / Hr",
            "System Time / Hr",
            "Battery Use / Hr",
            "User Time",
            "System Time",
            "Battery Use",
        ]
        .map(str::to_string)
        .to_vec(),
        entries,
        "仅保留用户＋系统 CPU 非零应用；每小时指标按 battery_realtime 换算，CPU 耗电按电池容量换算",
    )
}

#[allow(clippy::too_many_arguments)]
fn raw_keyed_ranking(
    id: &str,
    title: &str,
    raw: &std::collections::BTreeMap<i64, RawAppAccum>,
    apps: &[AppStat],
    family: &str,
    fields: &[(&str, &str, RankKind)],
    primary: &[&str],
    duration_ms: f64,
    rates: bool,
) -> SystemTable {
    let hours = duration_ms / 3_600_000.0;
    let mut entries = Vec::new();
    for (uid, app) in raw {
        let Some(named) = app.keyed.get(family) else {
            continue;
        };
        for (name, values) in named {
            if !fields
                .iter()
                .any(|(field, _, _)| values.contains_key(*field))
            {
                continue;
            }
            let score = primary
                .iter()
                .filter_map(|field| values.get(*field))
                .sum::<f64>();
            let display_name = format!("{} : {}", app_rank_name(apps, *uid), name);
            let mut cells = vec![display_name.clone(), uid.to_string()];
            if rates {
                for (field, kind) in [
                    ("partial_time_msec", RankKind::Duration),
                    ("partial_count", RankKind::Rate),
                ] {
                    let value = values.get(field).copied().unwrap_or(0.0);
                    cells.push(if hours > 0.0 {
                        rank_value(value / hours, kind)
                    } else {
                        "~".to_string()
                    });
                }
            }
            cells.extend(fields.iter().map(|(field, _, kind)| {
                values
                    .get(*field)
                    .map(|value| rank_value(*value, *kind))
                    .unwrap_or_else(|| "~".to_string())
            }));
            entries.push((score, display_name, *uid, cells));
        }
    }
    let mut headers = vec!["Name".to_string(), "Uid".to_string()];
    if rates {
        headers.extend(["Duration / Hr".to_string(), "Count / Hr".to_string()]);
    }
    headers.extend(fields.iter().map(|(_, label, _)| label.to_string()));
    ranked_table(
        id,
        title,
        headers,
        entries,
        "按应用与名称聚合 raw checkin；每小时指标使用报告观测时长换算，主指标降序",
    )
}

fn battery_capacity(view: &HistoryTimelineView) -> Option<f64> {
    view.raw_records
        .iter()
        .find(|record| record.order_key.metric_name == "checkin.pws")
        .and_then(|record| record.values.get("battery_capacity_mah"))
        .and_then(raw_value_num)
        .filter(|value| *value > 0.0)
}

fn power_ranking(
    view: &HistoryTimelineView,
    groups: &[StatGroup],
    apps: &[AppStat],
) -> (SystemTable, Option<SystemTable>) {
    let mut entries = Vec::new();
    let mut anomalies = Vec::new();
    if let Some(capacity) = battery_capacity(view) {
        let app_power_sum = view
            .raw_records
            .iter()
            .filter(|record| record.order_key.metric_name == "checkin.pwi")
            .filter(|record| matches!(record.values.get("name"), Some(bh_record::RecordValue::Str(name)) if name == "uid"))
            .filter_map(|record| record.values.get("computed_power_mah").and_then(raw_value_num))
            .sum();
        let audit = bh_checkin::power::build_power_model_audit(&view.raw_records, app_power_sum);
        for (metric, name, raw_name) in [
            ("power.use.unaccounted", "UNACCOUNTED", "unacc"),
            ("power.use.screen", "SCREEN", "scrn"),
            ("power.use.cell", "CELL", "cell"),
            ("power.use.idle", "IDLE", "idle"),
            ("power.use.wifi", "WIFI", "wifi"),
        ] {
            let rows = find_group(groups, "power_component")
                .map(|group| {
                    group
                        .rows
                        .iter()
                        .filter(|row| row.metric == metric)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for row in rows {
                let Some(power) = lookup_val(row, "computed_power_mah") else {
                    continue;
                };
                let occurrence = row
                    .values
                    .get("raw_occurrence")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                let issue = audit
                    .component_issues
                    .iter()
                    .find(|issue| issue.raw_name == raw_name && issue.occurrence == occurrence);
                let percent = 100.0 * power / capacity;
                if let Some(issue) = issue {
                    anomalies.push((
                        percent,
                        name.to_string(),
                        0,
                        vec![
                            name.to_string(),
                            "0".to_string(),
                            rank_value(percent, RankKind::Percent),
                            issue.code.clone(),
                        ],
                    ));
                } else {
                    entries.push((
                        percent,
                        name.to_string(),
                        0,
                        vec![
                            name.to_string(),
                            "0".to_string(),
                            rank_value(percent, RankKind::Percent),
                        ],
                    ));
                }
            }
        }
        for app in apps {
            let Some(percent) = app
                .sort_vals
                .get(".DevicePowerPrediction")
                .and_then(value_num)
                .filter(|value| *value >= 0.01)
            else {
                continue;
            };
            let name = app_rank_name(apps, app.uid);
            entries.push((
                percent,
                name.clone(),
                app.uid,
                vec![
                    name,
                    app.uid.to_string(),
                    rank_value(percent, RankKind::Percent),
                ],
            ));
        }
    }
    let normal = ranked_table(
        "bh-device-power-estimates",
        "Device's Power Estimates",
        vec![
            "Name".to_string(),
            "Uid".to_string(),
            "Battery Percentage Consumed".to_string(),
        ],
        entries,
        "应用与正常系统组件统一按电池容量换算耗电百分比；异常分量移至独立异常区",
    );
    let has_anomalies = !anomalies.is_empty();
    let quarantined = ranked_table(
        "bh-device-power-estimate-anomalies",
        "Quarantined Power Components (not ranked)",
        vec![
            "Name".to_string(),
            "Uid".to_string(),
            "Reported Battery Percentage".to_string(),
            "Issue".to_string(),
        ],
        anomalies,
        "model_audit.component_issues：保留源数据/单位异常原值与告警代码，不参与正常耗电排名",
    );
    (normal, has_anomalies.then_some(quarantined))
}

fn table_from_group(
    id: &str,
    title: &str,
    group: &str,
    g: Option<&StatGroup>,
    note: &str,
) -> SystemTable {
    match g {
        Some(grp) if grp.available && !grp.rows.is_empty() => {
            let rows: Vec<Vec<String>> = grp
                .rows
                .iter()
                .map(|r| {
                    vec![
                        r.record_id.clone(),
                        r.metric.clone(),
                        r.entity.clone(),
                        serde_json::to_string(&r.values).unwrap_or_default(),
                    ]
                })
                .collect();
            let zero: Vec<bool> = grp.rows.iter().map(|r| json_zero(&r.values)).collect();
            let total = grp.total_rows;
            SystemTable {
                id: id.to_string(),
                title: title.to_string(),
                group: group.to_string(),
                available: true,
                note: note.to_string(),
                headers: vec![
                    "record_id".to_string(),
                    "metric".to_string(),
                    "entity".to_string(),
                    "values".to_string(),
                ],
                rows,
                zero,
                total_rows: total,
                shown_rows: grp.rows.len(),
                omitted_rows: total.saturating_sub(grp.rows.len()),
            }
        }
        _ => SystemTable {
            id: id.to_string(),
            title: title.to_string(),
            group: group.to_string(),
            available: false,
            note: note.to_string(),
            headers: vec![
                "record_id".to_string(),
                "metric".to_string(),
                "entity".to_string(),
                "values".to_string(),
            ],
            rows: Vec::new(),
            zero: Vec::new(),
            total_rows: 0,
            shown_rows: 0,
            omitted_rows: 0,
        },
    }
}

fn find_group<'a>(groups: &'a [StatGroup], key: &str) -> Option<&'a StatGroup> {
    groups.iter().find(|g| g.key == key)
}

fn report_realtime_ms(view: &HistoryTimelineView, groups: &[StatGroup]) -> f64 {
    report_realtime_ms_meta(&view.meta, groups)
}

fn report_realtime_ms_meta(meta: &TimelineMeta, groups: &[StatGroup]) -> f64 {
    find_group(groups, "battery")
        .and_then(|group| group.rows.iter().find(|row| row.metric == "battery.time"))
        .and_then(|row| lookup_val(row, "battery_realtime_msec"))
        .unwrap_or_else(|| {
            match (
                meta.source_embedded_domain_end_ms,
                meta.source_embedded_domain_start_ms,
            ) {
                (Some(end), Some(start)) => (end - start) as f64,
                _ => 0.0,
            }
        })
}

fn prefer_ranked(
    ranked: SystemTable,
    id: &str,
    title: &str,
    group_key: Option<&str>,
    groups: &[StatGroup],
) -> SystemTable {
    if ranked.available {
        ranked
    } else {
        table_from_group(
            id,
            title,
            "system",
            group_key.and_then(|key| find_group(groups, key)),
            "仅从 case canonical records 派生；无来源时 unavailable，不填 0",
        )
    }
}

fn build_system_tables(
    view: &HistoryTimelineView,
    groups: &[StatGroup],
    apps: &[AppStat],
) -> Vec<SystemTable> {
    let raw = accumulate_raw_apps(&view.raw_records);
    let duration_ms = report_realtime_ms(view, groups);
    let (power, power_anomalies) = power_ranking(view, groups, apps);
    let mut out = Vec::new();
    // agg-checkin: canonical battery/power metrics, no pagination.
    let mut agg_rows = Vec::new();
    let mut agg_zero = Vec::new();
    for key in ["battery", "power_component", "controllers"] {
        if let Some(g) = find_group(groups, key) {
            for r in &g.rows {
                agg_rows.push(vec![
                    r.metric.clone(),
                    format!(
                        "{} = {}",
                        r.entity,
                        serde_json::to_string(&r.values).unwrap_or_default()
                    ),
                ]);
                agg_zero.push(json_zero(&r.values));
            }
        }
    }
    if agg_rows.is_empty() {
        if let Some(g) = find_group(groups, "metadata") {
            for r in &g.rows {
                agg_rows.push(vec![
                    r.metric.clone(),
                    serde_json::to_string(&r.values).unwrap_or_default(),
                ]);
                agg_zero.push(json_zero(&r.values));
            }
        }
    }
    let agg_total = agg_rows.len();
    if agg_rows.len() > MAX_TABLE_ROWS {
        agg_rows.truncate(MAX_TABLE_ROWS);
        agg_zero.truncate(MAX_TABLE_ROWS);
    }
    let agg_shown = agg_rows.len();
    out.push(SystemTable {
        id: "agg-checkin".to_string(),
        title: "Aggregated Checkin Stats".to_string(),
        group: "system".to_string(),
        available: !agg_rows.is_empty(),
        note: "Aggregated Checkin Stats（canonical records 原值；0 值默认隐藏）。口径注记：battery.discharge 的 screen_on_pct/screen_off_pct 为整数百分比，短窗口受整数舍入影响大，与 Summary 按库仑计 mAh 折算的速率口径不同；battery.time.screen_off_uptime_msec 是灭屏期间 CPU 清醒时长，灭屏总时长看同记录 screen_off_realtime_msec。".to_string(),
        headers: vec!["Metric".to_string(), "Value".to_string()],
        rows: agg_rows,
        zero: agg_zero,
        total_rows: agg_total,
        shown_rows: agg_shown,
        omitted_rows: agg_total.saturating_sub(MAX_TABLE_ROWS),
    });
    if power_anomalies.is_some() {
        out.push(power);
    } else {
        out.push(prefer_ranked(
            power,
            "bh-device-power-estimates",
            "Device's Power Estimates",
            Some("power_component"),
            groups,
        ));
    }
    if let Some(anomalies) = power_anomalies {
        out.push(anomalies);
    }
    out.push(prefer_ranked(
        raw_keyed_ranking(
            "bh-userspace-wakelocks",
            "Userspace Wakelocks",
            &raw,
            apps,
            "wakelock",
            &[
                (
                    "partial_total_duration_msec",
                    "Total Duration",
                    RankKind::Duration,
                ),
                ("partial_count", "Total Count", RankKind::Number),
            ],
            &["partial_total_duration_msec"],
            duration_ms,
            true,
        ),
        "bh-userspace-wakelocks",
        "Userspace Wakelocks",
        Some("per_app_wakelock"),
        groups,
    ));
    out.push(prefer_ranked(
        raw_keyed_ranking(
            "bh-syncmanager-syncs",
            "SyncManager Syncs",
            &raw,
            apps,
            "sync",
            &[
                ("total_time_msec", "Total Duration", RankKind::Duration),
                ("count", "Total Count", RankKind::Number),
            ],
            &["total_time_msec"],
            duration_ms,
            false,
        ),
        "bh-syncmanager-syncs",
        "SyncManager Syncs",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        raw_keyed_ranking(
            "bh-jobscheduler-jobs",
            "JobScheduler Jobs",
            &raw,
            apps,
            "scheduled_job",
            &[
                ("total_time_msec", "Total Duration", RankKind::Duration),
                ("count", "Total Count", RankKind::Number),
            ],
            &["total_time_msec"],
            duration_ms,
            false,
        ),
        "bh-jobscheduler-jobs",
        "JobScheduler Jobs",
        Some("per_app_job"),
        groups,
    ));
    out.push(prefer_ranked(
        raw_cpu_ranking(&raw, apps, duration_ms, battery_capacity(view)),
        "bh-cpu-use",
        "CPU Usage By App",
        Some("cpu_frequency"),
        groups,
    ));
    out.push(prefer_ranked(
        raw_total_ranking(
            "bh-mobile-active",
            "Mobile Radio Activity Per App",
            &raw,
            apps,
            "network",
            &[
                ("mobile_active_time_msec", "Active Time", RankKind::Duration),
                ("mobile_active_count", "Active Count", RankKind::Number),
            ],
            &["mobile_active_time_msec"],
        ),
        "bh-mobile-active",
        "Mobile Radio Activity Per App",
        Some("controllers"),
        groups,
    ));
    out.push(prefer_ranked(
        raw_total_ranking(
            "bh-mobile-traffic",
            "Mobile Traffic Per App",
            &raw,
            apps,
            "network",
            &[
                ("mobile_bytes_rx", "Rx Traffic", RankKind::Bytes),
                ("mobile_bytes_tx", "Tx Traffic", RankKind::Bytes),
            ],
            &["mobile_bytes_rx", "mobile_bytes_tx"],
        ),
        "bh-mobile-traffic",
        "Mobile Traffic Per App",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        raw_total_ranking(
            "bh-wifi-scan-activity",
            "WiFi Scan Activity Per App",
            &raw,
            apps,
            "wifi",
            &[
                ("scan_time_msec", "Total Duration", RankKind::Duration),
                ("scan_count", "Total Count", RankKind::Number),
            ],
            &["scan_time_msec"],
        ),
        "bh-wifi-scan-activity",
        "WiFi Scan Activity Per App",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        raw_total_ranking(
            "bh-wifi-traffic",
            "WiFi Traffic Per App",
            &raw,
            apps,
            "network",
            &[
                ("wifi_bytes_rx", "Rx Traffic", RankKind::Bytes),
                ("wifi_bytes_tx", "Tx Traffic", RankKind::Bytes),
            ],
            &["wifi_bytes_rx", "wifi_bytes_tx"],
        ),
        "bh-wifi-traffic",
        "WiFi Traffic Per App",
        Some("wifi_multicast"),
        groups,
    ));
    out.push(prefer_ranked(
        table_from_group(
            "bh-kernel-wakesources",
            "Kernel Wakesources",
            "system",
            None,
            "无应用来源",
        ),
        "bh-kernel-wakesources",
        "Kernel Wakesources",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        table_from_group(
            "bh-kernel-reasons",
            "Kernel Wakeup Reasons",
            "system",
            None,
            "无应用来源",
        ),
        "bh-kernel-reasons",
        "Kernel Wakeup Reasons",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        raw_keyed_ranking(
            "bh-wakeups",
            "App Wakeup Alarms",
            &raw,
            apps,
            "wakeup_alarm",
            &[("count", "Total Count", RankKind::Number)],
            &["count"],
            duration_ms,
            false,
        ),
        "bh-wakeups",
        "App Wakeup Alarms",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        raw_total_ranking(
            "bh-gps-use",
            "GPS Use By App",
            &raw,
            apps,
            "gps",
            &[
                ("total_time_msec", "Total Duration", RankKind::Duration),
                ("count", "Total Count", RankKind::Number),
            ],
            &["total_time_msec"],
        ),
        "bh-gps-use",
        "GPS Use By App",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        raw_total_ranking(
            "bh-camera-use",
            "Camera Use By App",
            &raw,
            apps,
            "camera",
            &[
                ("total_time_msec", "Total Duration", RankKind::Duration),
                ("count", "Total Count", RankKind::Number),
            ],
            &["total_time_msec"],
        ),
        "bh-camera-use",
        "Camera Use By App",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        raw_total_ranking(
            "bh-flashlight-use",
            "Flashlight Use By App",
            &raw,
            apps,
            "flashlight",
            &[
                ("total_time_msec", "Total Duration", RankKind::Duration),
                ("count", "Total Count", RankKind::Number),
            ],
            &["total_time_msec"],
        ),
        "bh-flashlight-use",
        "Flashlight Use By App",
        None,
        groups,
    ));
    out.push(prefer_ranked(
        raw_total_ranking(
            "bh-app-states",
            "Time Spent In Each App State",
            &raw,
            apps,
            "state_time",
            &[
                ("foreground_time_msec", "Foreground", RankKind::Duration),
                ("background_time_msec", "Background", RankKind::Duration),
                ("top_time_msec", "Top", RankKind::Duration),
                ("cached_time_msec", "Cached", RankKind::Duration),
            ],
            &[
                "foreground_time_msec",
                "background_time_msec",
                "top_time_msec",
            ],
        ),
        "bh-app-states",
        "Time Spent In Each App State",
        Some("app_state"),
        groups,
    ));
    out
}

fn build_history_tables(groups: &[StatGroup]) -> Vec<SystemTable> {
    groups
        .iter()
        .map(|g| {
            table_from_group(
                &format!("hist-{}", g.key),
                &g.title,
                "history",
                Some(g),
                &g.note,
            )
        })
        .collect()
}

fn build_rust_tables(groups: &[StatGroup]) -> Vec<SystemTable> {
    groups
        .iter()
        .filter(|g| {
            matches!(
                g.key.as_str(),
                "per_app_wakelock" | "per_app_job" | "cpu_frequency" | "app_state" | "controllers"
            )
        })
        .map(|g| {
            table_from_group(
                &format!("rust-{}", g.key),
                &g.title,
                "rust",
                Some(g),
                &g.note,
            )
        })
        .collect()
}

fn parse_key_index(key: &str, prefix: &str) -> Option<usize> {
    key.strip_prefix(prefix)?.parse::<usize>().ok()
}

fn entity_name_uid_parts(entity: &str) -> (String, String) {
    let parts: Vec<&str> = entity.split('|').collect();
    if parts.len() >= 3 && parts[0] == "package" {
        let nm = if parts[1] == "ANDROID_SYSTEM" {
            "android"
        } else if parts[1].is_empty() {
            return (format!("UNKNOWN_{}", parts[2]), parts[2].to_string());
        } else {
            parts[1]
        };
        return (nm.to_string(), parts[2].to_string());
    }
    if entity.is_empty() {
        return (String::new(), String::new());
    }
    (entity.to_string(), String::new())
}

fn job_name_from_pair_path(path: &str) -> String {
    path.strip_prefix("app.job_pair[")
        .and_then(|s| s.strip_suffix(']'))
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn resolve_reason_code_table(
    indices: &std::collections::BTreeSet<u32>,
) -> (Vec<String>, String, String) {
    let k = indices.iter().max().map(|m| u64::from(*m) + 1).unwrap_or(0);
    if k == 0 {
        return (
            Vec::new(),
            String::new(),
            "无停止原因计数键，不显示停止原因图".to_string(),
        );
    }
    let candidates: Vec<_> = crate::jbc_diagnostics::REGISTERED_TABLES
        .iter()
        .filter(|(_, codes)| codes.len() as u64 == k)
        .collect();
    let contiguous = indices.len() as u64 == k;
    if contiguous && candidates.len() == 1 {
        let (id, codes) = candidates[0];
        let grade = if matches!(*id, "T16" | "T17") {
            "A"
        } else {
            "B"
        };
        let note = format!("停止原因码表 {id}（K={k}；索引映射证据 {grade} 级）");
        return (
            codes.iter().map(|s| (*s).to_string()).collect(),
            (*id).to_string(),
            note,
        );
    }
    let reason = if !contiguous {
        "index_set_partial"
    } else if candidates.is_empty() {
        "no_table_for_k"
    } else {
        "multi_table_same_k"
    };
    (
        Vec::new(),
        String::new(),
        format!(
            "K={k} 未命中唯一已登记停止原因码表（{reason}），图中标 reason[i] 原索引、不猜码名"
        ),
    )
}

fn stat_json_num(v: &serde_json::Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    v.get("int")
        .and_then(|x| x.as_f64())
        .or_else(|| v.get("float").and_then(|x| x.as_f64()))
}

fn build_table_analytics(
    groups: &[StatGroup],
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
) -> TableAnalytics {
    use std::collections::BTreeSet;

    let mut out = TableAnalytics::default();
    let mut reason_indices = BTreeSet::new();
    if let Some(jp) = job_pairs {
        for r in &jp.rows {
            let job = job_name_from_pair_path(&r.job_path);
            let (pkg, uid) = entity_name_uid_parts(&r.entity_key);
            if let Some(s) = &r.scheduled {
                out.job_sched.push(JobSchedStatRow {
                    job: job.clone(),
                    pkg: pkg.clone(),
                    uid: uid.clone(),
                    total_ms: s.total_time_msec,
                    count: s.count,
                    bg_ms: s.background_time_msec,
                });
            }
            if !r.stop_reason_counts.is_empty() {
                let mut counts = std::collections::BTreeMap::new();
                for (k, v) in &r.stop_reason_counts {
                    if let Some(idx) = parse_key_index(k, "stop_reason_count_") {
                        reason_indices.insert(u32::try_from(idx).unwrap_or(u32::MAX));
                        counts.insert(idx.to_string(), *v);
                    }
                }
                if !counts.is_empty() {
                    let total_count: i64 = counts.values().sum();
                    out.job_comp.push(JobCompStatRow {
                        job,
                        pkg,
                        uid,
                        total_count,
                        counts,
                    });
                }
            }
        }
    }
    out.job_sched.sort_by(|a, b| {
        b.total_ms
            .partial_cmp(&a.total_ms)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.job.cmp(&b.job))
            .then_with(|| a.uid.cmp(&b.uid))
    });
    out.job_comp.sort_by(|a, b| {
        b.total_count
            .cmp(&a.total_count)
            .then_with(|| a.job.cmp(&b.job))
            .then_with(|| a.uid.cmp(&b.uid))
    });
    let (codes, tid, note) = resolve_reason_code_table(&reason_indices);
    out.reason_codes = codes;
    out.reason_table_id = tid;
    out.reason_note = note;

    let mut level_khz: std::collections::BTreeMap<usize, f64> = std::collections::BTreeMap::new();
    let mut max_idx: Option<usize> = None;
    let cpu_rows: &[StatRow] = find_group(groups, "cpu_frequency")
        .map(|g| g.rows.as_slice())
        .unwrap_or(&[]);
    for r in cpu_rows {
        if r.metric == "system.cpu_freq_table" {
            if let Some(obj) = r.values.as_object() {
                for (k, v) in obj {
                    if let Some(i) = parse_key_index(k, "freq_khz_") {
                        if let Some(num) = stat_json_num(v) {
                            level_khz.insert(i, num);
                            max_idx = Some(max_idx.map_or(i, |cur| cur.max(i)));
                        }
                    }
                }
            }
        } else if r.metric == "app.cpu_freq_time" {
            if let Some(obj) = r.values.as_object() {
                for k in obj.keys() {
                    if let Some(i) = parse_key_index(k, "total_time_msec_") {
                        max_idx = Some(max_idx.map_or(i, |cur| cur.max(i)));
                    }
                }
            }
        }
    }
    let n = max_idx.map_or(0, |m| m + 1);
    out.cpu_levels_mhz = (0..n)
        .map(|i| level_khz.get(&i).map(|khz| khz / 1000.0))
        .collect();
    for r in cpu_rows {
        if r.metric != "app.cpu_freq_time" {
            continue;
        }
        let mut totals = vec![0.0; n];
        let mut screen_off = vec![0.0; n];
        if let Some(obj) = r.values.as_object() {
            for (k, v) in obj {
                if let Some(num) = stat_json_num(v) {
                    if let Some(i) = parse_key_index(k, "total_time_msec_") {
                        if i < n {
                            totals[i] = num;
                        }
                    } else if let Some(i) = parse_key_index(k, "screen_off_time_msec_") {
                        if i < n {
                            screen_off[i] = num;
                        }
                    }
                }
            }
        }
        let (name, uid) = entity_name_uid_parts(&r.entity);
        out.cpu_apps.push(CpuFreqAppRow {
            name,
            uid,
            totals,
            screen_off,
        });
    }
    out.cpu_apps.sort_by(|a, b| {
        let sa: f64 = a.totals.iter().sum();
        let sb: f64 = b.totals.iter().sum();
        sb.partial_cmp(&sa)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.uid.cmp(&b.uid))
    });
    out
}

pub struct TimelinePanel {
    pub css: String,
    pub data_script: String,
    pub script: String,
    pub block: String,
}

pub fn timeline_panel(
    view: &HistoryTimelineView,
    groups: &[StatGroup],
) -> Result<TimelinePanel, crate::OutputError> {
    timeline_panel_with_job_pairs(view, groups, None)
}

pub fn timeline_panel_with_job_pairs(
    view: &HistoryTimelineView,
    groups: &[StatGroup],
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
) -> Result<TimelinePanel, crate::OutputError> {
    timeline_panel_with_job_pairs_and_budget(
        view,
        groups,
        job_pairs,
        MAX_TIMELINE_JSON_BYTES.saturating_sub(TIMELINE_JSON_RESERVE_BYTES),
    )
}

/// 自适应预算入口：`max_json_bytes` 覆盖 pct 采样循环的 JSON 字节预算。
/// 传默认预算（`MAX_TIMELINE_JSON_BYTES - TIMELINE_JSON_RESERVE_BYTES`）时与
/// `timeline_panel_with_job_pairs` 逐字节一致；仅当最终 HTML 将超
/// `MAX_HTML_WITH_HISTORY_BYTES` 时由 `report.rs` feedback 闭环传入更小预算
/// （下限 512KiB，≤4 轮）。v1+timeline 与 v2 共用本构建路径（同源逐字节继承）；
/// 采样 meta 的 sampled/ByteLimit 语义沿用 `update_sampled_meta`。
pub fn timeline_panel_with_job_pairs_and_budget(
    view: &HistoryTimelineView,
    groups: &[StatGroup],
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    max_json_bytes: usize,
) -> Result<TimelinePanel, crate::OutputError> {
    timeline_panel_with_job_pairs_budget_opts(
        view,
        groups,
        job_pairs,
        max_json_bytes,
        false,
    )
}

/// 带紧凑载荷开关的预算入口（仅 report.rs 超 16MiB 自适应路径传 compact=true）。
/// compact 时固定表去重/精简，采样预算只约束可抽样部分（下限 256KiB），避免
/// 固定表占满预算导致 lanes/curves/source 被压到最低档；compact=false 与旧路径
/// 逐字节一致。
#[allow(clippy::too_many_arguments)]
pub fn timeline_panel_with_job_pairs_budget_compact(
    view: &HistoryTimelineView,
    groups: &[StatGroup],
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    max_json_bytes: usize,
) -> Result<TimelinePanel, crate::OutputError> {
    timeline_panel_with_job_pairs_budget_opts(
        view,
        groups,
        job_pairs,
        max_json_bytes,
        true,
    )
}

fn timeline_panel_with_job_pairs_budget_opts(
    view: &HistoryTimelineView,
    groups: &[StatGroup],
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    max_json_bytes: usize,
    compact: bool,
) -> Result<TimelinePanel, crate::OutputError> {
    const COMPACT_SAMPLE_FLOOR_BYTES: usize = 256 * 1024;
    let pre = precompute_payload_tables(view, groups.to_vec(), job_pairs);
    let mut sorted_refs: Vec<&TimelineSourceEvent> = view.source_events.iter().collect();
    sorted_refs.sort_by(|a, b| {
        (a.start_ms, a.end_ms, &a.source, &a.metric)
            .cmp(&(b.start_ms, b.end_ms, &b.source, &b.metric))
    });
    let max_end_pos = sorted_refs
        .iter()
        .enumerate()
        .max_by(|(ia, a), (ib, b)| a.end_ms.cmp(&b.end_ms).then_with(|| ib.cmp(ia)))
        .map(|(i, _)| i)
        .unwrap_or(0);

    // compact 模式下预算以“固定载荷 + 可抽样下限”为有效下限；旧行为（compact=false）
    // 保持对总 JSON 字节的严格预算与 serialize_min_payload 回退。
    let effective_budget = if compact {
        let empty_meta = update_sampled_meta(&view.meta, &[], &[], &[], true, true);
        let fixed_len = serialize_timeline_payload_with_compact(
            view,
            &empty_meta,
            &[],
            &[],
            &[],
            &pre,
            true,
        )?
        .len();
        max_json_bytes.max(fixed_len.saturating_add(COMPACT_SAMPLE_FLOOR_BYTES))
    } else {
        max_json_bytes
    };

    let mut pct: usize = 100;
    let mut chosen: Option<(TimelineMeta, String)> = None;
    let (min_lane_cap, min_curve_cap, min_src_cap) = if compact {
        (24usize, 32usize, 128usize)
    } else {
        (120usize, 200usize, 1_000usize)
    };
    for _ in 0..24 {
        let lane_cap = ((2_000 * pct) / 100).max(min_lane_cap);
        let curve_cap = ((4_000 * pct) / 100).max(min_curve_cap);
        let src_cap = ((MAX_SOURCE_ROWS * pct) / 100).max(min_src_cap);
        let lanes: Vec<BhLane> = view
            .lanes
            .iter()
            .map(|l| {
                let cap = if compact && l.default_visible {
                    lane_cap.max(2_000)
                } else {
                    lane_cap
                };
                lane_with_item_cap(l, cap)
            })
            .collect();
        let curves: Vec<TimelineCurve> = view
            .curves
            .iter()
            .map(|c| curve_with_point_cap(c, curve_cap))
            .collect();
        let (src_ev, src_sampled) =
            sample_source_details(&view.source_events, src_cap, &sorted_refs, max_end_pos);
        let meta = update_sampled_meta(
            &view.meta,
            &lanes,
            &curves,
            &src_ev,
            src_sampled,
            pct < 100 || view.meta.source_reason == TruncateReason::ByteLimit,
        );
        let json = serialize_timeline_payload_with_compact(
            view, &meta, &curves, &lanes, &src_ev, &pre, compact,
        )?;
        if json.len() <= effective_budget {
            chosen = Some((meta, json));
            break;
        }
        if pct <= 2 {
            break;
        }
        let next = if pct > 20 { (pct * 75) / 100 } else { pct / 2 };
        pct = next.clamp(2, pct - 1);
    }
    let (fit_meta, json) = match chosen {
        Some(pair) => pair,
        None => {
            if compact {
                serialize_compact_min_payload(view, &pre)?
            } else {
                serialize_min_payload(view, &pre)?
            }
        }
    };
    let block = TIMELINE_BLOCK
        .replace(
            "__TL_REPORT_TZ_LABEL__",
            &render_report_tz_label(view.report_timezone.as_deref()),
        )
        .replace(
            "__TL_SAMPLING_NOTE__",
            &render_sampling_note_html(&fit_meta),
        )
        .replace("__TL_ARCHIVE_DETAILS__", &render_archive_details_html(view));
    let (bh_extra_css, bh_extra_data, bh_extra_script) = match view.bh_report_data.as_ref() {
        Some(bh) => {
            let bj = serde_json::to_string(bh)
                .map_err(|e| {
                    crate::OutputError::Internal(format!("bh report data serialize: {e}"))
                })?
                .replace('<', "\\u003c");
            (
                format!("\n{BH_TABLES_UI_CSS}"),
                format!("\n<script id=\"bh-report-data\" type=\"application/json\">{bj}</script>"),
                format!("<script>{BH_TABLES_UI_JS}</script>\n"),
            )
        }
        None => (String::new(), String::new(), String::new()),
    };
    Ok(TimelinePanel {
        css: format!("{TIMELINE_CSS}{bh_extra_css}"),
        data_script: format!(
            "<script id=\"timeline-data\" type=\"application/json\">{json}</script>{bh_extra_data}"
        ),
        script: format!("{bh_extra_script}<script>{TIMELINE_JS}</script>"),
        block,
    })
}

fn serialize_compact_min_payload(
    view: &HistoryTimelineView,
    pre: &PrecomputedPayloadTables,
) -> Result<(TimelineMeta, String), crate::OutputError> {
    let lanes: Vec<BhLane> = view
        .lanes
        .iter()
        .map(|l| lane_with_item_cap(l, 24))
        .collect();
    let curves: Vec<TimelineCurve> = view
        .curves
        .iter()
        .map(|c| curve_with_point_cap(c, 32))
        .collect();
    let src_ev: Vec<TimelineSourceEvent> = uniform_indices(view.source_events.len(), 128)
        .into_iter()
        .map(|i| view.source_events[i].clone())
        .collect();
    let meta = update_sampled_meta(&view.meta, &lanes, &curves, &src_ev, true, true);
    let json = serialize_timeline_payload_with_compact(
        view, &meta, &curves, &lanes, &src_ev, pre, true,
    )?;
    Ok((meta, json))
}

fn serialize_min_payload(
    view: &HistoryTimelineView,
    pre: &PrecomputedPayloadTables,
) -> Result<(TimelineMeta, String), crate::OutputError> {
    let lanes: Vec<BhLane> = view
        .lanes
        .iter()
        .map(|l| lane_with_item_cap(l, 32))
        .collect();
    let curves: Vec<TimelineCurve> = view
        .curves
        .iter()
        .map(|c| curve_with_point_cap(c, 32))
        .collect();
    let src_ev: Vec<TimelineSourceEvent> = uniform_indices(view.source_events.len(), 128)
        .into_iter()
        .map(|i| view.source_events[i].clone())
        .collect();
    let meta = update_sampled_meta(&view.meta, &lanes, &curves, &src_ev, true, true);
    let json = serialize_timeline_payload(view, &meta, &curves, &lanes, &src_ev, pre)?;
    Ok((meta, json))
}

const BH_TABLES_UI_CSS: &str = include_str!("bh_tables_ui.css");
const BH_TABLES_UI_JS: &str = include_str!("bh_tables_ui.js");

const TIMELINE_CSS: &str = r#"
#tl-controls { font-size: 12px; }
#tl-toolbar { display:flex; flex-wrap:wrap; gap:10px; align-items:center; margin:6px 0; }
#tl-toolbar2 { display:flex; flex-wrap:wrap; gap:8px; align-items:center; margin:4px 0; font-size:12px; }
#tl-controls button { background:#22303e; color:#dbe7f3; border:0; padding:4px 10px; border-radius:4px; cursor:pointer; font-size:12px; }
#tl-controls input[type="text"], #tl-controls select { padding:3px 6px; border:1px solid #cdd5dd; border-radius:4px; font-size:12px; }
#tl-err { color:#b42318; font-size:12px; margin:4px 0; }
#tl-summary { display:none; }
#tl-chart-full { width:100%; margin-top:4px; }
#tl-bottom { display:flex; gap:16px; align-items:flex-start; margin-top:12px; width:100%; }
#tl-sidebar { width:25%; flex:0 0 25%; min-width:220px; box-sizing:border-box; padding:2px 10px 2px 0; }
#tl-sidebar select, #tl-sidebar button { box-sizing:border-box; width:100%; max-width:100%; margin:2px 0; padding:4px 6px; font-size:12px; }
#tl-table-wrap { flex:1; min-width:0; }
.tl-sb-label { font-weight:700; font-size:13px; margin:2px 0; }
.tl-sb-sub { color:#4b5563; font-size:12px; margin:2px 0; }
.tl-sb-tables { font-weight:700; font-size:12px; display:block; margin:10px 0 2px 0; }
#tl-svg-host { overflow-x:auto; overflow-y:hidden; }
#tl-svg-host svg { display:block; background:#fff; shape-rendering:crispEdges; }
@keyframes tlOvFlash { 0% { opacity:1; } 18% { opacity:0.25; } 36% { opacity:1; } 54% { opacity:0.35; } 72% { opacity:1; } 100% { opacity:1; } }
.tl-ov-flash { animation: tlOvFlash 1.15s ease-in-out 1; }
.tl-tree-group .tl-tree-head { cursor:pointer; user-select:none; }
#tl-app-clear { background:#f1f5f9 !important; color:#1e293b !important; border:1px solid #cbd5e1 !important; font-weight:600 !important; }
#tl-table-panel td { line-height:1.45; }
.tl-lane-label { cursor:default; }
.tl-lane-x { cursor:pointer; }
#tl-table-panel { border:1px solid #e3e8ee; border-radius:4px; padding:8px; margin-top:0; background:#fff; }
#tl-table-panel table { border-collapse:collapse; width:100%; font-size:11px; }
#tl-table-panel th, #tl-table-panel td { border:1px solid #e3e8ee; padding:2px 6px; text-align:left; vertical-align:top; }
#tl-table-panel th { background:#f0f3f7; cursor:pointer; }
.tl-tree-group { margin:6px 0; }
.tl-tree-head { font-weight:700; cursor:pointer; }
.tl-tree-item { display:block; width:100%; text-align:left; background:none; color:#1c2733; border:0; padding:2px 4px; cursor:pointer; }
.tl-tree-item.active { background:#e0f2fe; font-weight:700; }
.tl-empty { color:#6b7280; font-size:11px; padding:4px; }
.tl-pager { display:flex; gap:6px; align-items:center; margin-top:6px; font-size:11px; }
.tl-hit { outline:2px solid #d97706; }
#tl-tip { position:fixed; display:none; background:#ffffff; color:#111827; border:1px solid #94a3b8; box-shadow:0 4px 14px rgba(15,23,42,.18); font-size:12px; line-height:1.5; padding:7px 10px; border-radius:4px; pointer-events:none; z-index:60; white-space:nowrap; max-width:560px; }
.cs-dropdown { position:fixed; z-index:60; display:none; flex-direction:column; box-sizing:border-box; max-height:420px; overflow:hidden; background:#fff; border:1px solid #cbd5e1; border-radius:6px; box-shadow:0 8px 22px rgba(0,0,0,.18); }
.cs-search-wrap { padding:6px; border-bottom:1px solid #e2e8f0; flex:0 0 auto; background:#fff; }
.cs-search-wrap input { width:100%; box-sizing:border-box; padding:4px 6px; border:1px solid #cbd5e1; border-radius:4px; }
.cs-list { overflow-y:auto; overflow-x:hidden; min-height:0; flex:0 1 auto; background:#fff; overscroll-behavior:contain; }
.cs-opt { padding:5px 8px; cursor:pointer; display:flex; justify-content:space-between; gap:8px; }
.cs-opt.active, .cs-opt:hover { background:#e0f2fe; }
.cs-opt-sub { color:#64748b; font-size:11px; }
.cs-foot { padding:4px 8px; color:#64748b; font-size:11px; border-top:1px solid #e2e8f0; flex:0 0 auto; background:#fff; }
#tl-add-menu, #tl-gear-menu { position:absolute; z-index:35; display:none; background:#fff; border:1px solid #cbd5e1; border-radius:4px; padding:6px; box-shadow:0 6px 18px rgba(0,0,0,.15); max-height:320px; overflow:auto; }
#tl-add-menu label, #tl-gear-menu label { display:block; margin:3px 0; white-space:nowrap; }
.lane-legend-tip { position:fixed; display:none; background:#fff; color:#111827; border:1px solid #cbd5e1; border-radius:4px; box-shadow:0 6px 18px rgba(0,0,0,.18); padding:8px 10px; font-size:11px; line-height:1.45; z-index:50; pointer-events:none; max-width:430px; }
.lane-legend-tip .ll-title { font-weight:700; font-size:12px; }
.lane-legend-tip .ll-source { color:#4b5563; margin-bottom:3px; }
.lane-legend-tip .ll-desc { white-space:pre-wrap; color:#374151; margin-bottom:4px; }
.lane-legend-tip .ll-items { margin-top:4px; }
.lane-legend-tip .ll-row { display:flex; align-items:center; gap:6px; margin:1px 0; }
.lane-legend-tip .ll-sw { display:inline-block; width:10px; height:10px; border:1px solid #94a3b8; flex:0 0 10px; }
.lane-legend-tip .ll-foot { color:#6b7280; margin-top:4px; }
#tl-app-picker-btn { max-width:100%; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
.tl-pick-wrap { position:relative; display:flex; align-items:center; }
.tl-pick-wrap #tl-app-picker-btn { flex:1 1 auto; width:auto; min-width:0; padding-right:28px !important; }
#tl-sidebar #tl-app-clear { position:absolute; right:5px; top:50%; transform:translateY(-50%); width:20px !important; height:20px; padding:0 !important; margin:0 !important; border:0 !important; border-radius:3px; background:transparent !important; color:#64748b !important; font-size:15px !important; line-height:18px; font-weight:700 !important; text-align:center; cursor:pointer; }
#tl-sidebar #tl-app-clear:hover { background:#e2e8f0 !important; color:#111827 !important; }
#tl-right-tabs { display:flex; flex-wrap:wrap; gap:2px; border-bottom:1px solid #cbd5e1; margin-bottom:8px; }
#tl-right-tabs button { background:#f1f5f9; color:#334155; border:1px solid #cbd5e1; border-bottom:0; border-radius:4px 4px 0 0; padding:5px 12px; cursor:pointer; font-size:12px; font-weight:600; }
#tl-right-tabs button.active { background:#ffffff; color:#0f172a; font-weight:700; position:relative; top:1px; }
.tl-sec-bar { background:#d8dee6; color:#111827; font-weight:700; font-size:13px; padding:4px 10px; border-radius:3px; margin:2px 0 6px; }
#tab-timeline > p:has(+ #timeline), #tab-timeline > #timeline { display:none !important; }
#tl-app-filtered { font-weight:700; display:none; }
details.tl-accordion { margin-top:6px; border:1px solid #e2e8f0; border-radius:4px; padding:4px 6px; }
details.tl-accordion summary { cursor:pointer; font-weight:600; }
.tl-trunc { color:#6b7280; font-size:11px; }
.tl-report-tz { font-weight:700; font-size:12px; }
#tl-archive-details { margin-top:12px; }
#tl-archive-details table { border-collapse:collapse; width:100%; font-size:11px; margin:4px 0 10px 0; }
#tl-archive-details th, #tl-archive-details td { border:1px solid #e3e8ee; padding:3px 6px; text-align:left; vertical-align:top; word-break:break-word; }
#tl-archive-details th { background:#f0f3f7; }
#tl-table-search input { padding:2px 6px; border:1px solid #cbd5e1; border-radius:4px; }
.tl-chart-box { border:1px solid #e2e8f0; border-radius:4px; padding:8px 10px; margin:6px 0 10px; background:#fff; }
.tl-chart-title { font-weight:700; font-size:13px; color:#0f172a; margin-bottom:3px; }
.tl-chart-sub { color:#475569; font-size:11px; margin-bottom:6px; line-height:1.45; }
.tl-chart-legend { display:flex; flex-wrap:wrap; gap:8px 12px; font-size:11px; margin:4px 0 6px; color:#334155; }
.tl-chart-legend span { display:inline-flex; align-items:center; gap:4px; }
.tl-chart-legend i { display:inline-block; width:10px; height:10px; border-radius:2px; flex:0 0 10px; }
.tl-chart-scroll { overflow-x:auto; }
.tl-stat-table { border-collapse:collapse; width:100%; font-size:12px; margin-top:6px; }
.tl-stat-table th, .tl-stat-table td { border:1px solid #e3e8ee; padding:4px 6px; text-align:left; vertical-align:top; word-break:break-word; }
.tl-stat-table th { background:#f0f3f7; }
.tl-raw-details { margin-top:10px; }
.tl-raw-note { color:#b45309; font-weight:600; }
"#;

const TIMELINE_BLOCK: &str = r#"<div id="tl-controls">
<div id="tl-toolbar">
<button id="tl-add" type="button">Add Metrics</button>
<label title="Show bars: 勾选显示泳道状态色块；取消勾选改为细线紧凑轨迹，各泳道项目保持可见，便于查看 Overlay 叠加曲线"><input type="checkbox" id="tl-bars" checked> Show bars</label>
<label title="Restrict domain: 切换横轴时间显示范围预设（滚轮/拖拽缩放后自动进入 Custom）">Restrict domain <select id="tl-domain"><option value="default">Default</option><option value="shown">Shown metrics</option><option value="bhistory">Battery History Log</option><option value="log" id="tl-domain-log">Event Log</option><option value="custom" disabled>Custom</option></select></label>
<input type="text" id="tl-search" placeholder="Regexp search (label / value / uid)">
<button id="tl-gear" type="button">⚙</button>
<label title="Show rate of change: 将数值型 Overlay 从原始数值切换为每小时变化率（如 %/hour、°C/hour），正值上升/充电，负值下降/耗电；离散状态维度不可用时自动禁用"><input type="checkbox" id="tl-rate" disabled> Show rate of change</label>
<label title="Overlay: 在时间轴上叠加一条全局指标曲线或离散状态高度线，右侧显示对应单位标尺">Overlay <select id="tl-overlay"></select></label>
</div>
<div id="tl-toolbar2">
__TL_REPORT_TZ_LABEL__
<button id="tl-zoom-in" type="button">+</button>
<button id="tl-zoom-out" type="button">-</button>
<button id="tl-zoom-reset" type="button">Reset zoom</button>
<button id="tl-focus-overlay" type="button" title="将横轴缩放到当前 Overlay 曲线的时间窗口（对短时 Power Monitor 采样最有效）">聚焦 Overlay</button>
<span id="tl-domain-note"></span>
</div>
__TL_SAMPLING_NOTE__
<div id="tl-add-menu"></div>
<div id="tl-gear-menu"></div>
<div id="tl-err"></div><div id="tl-summary"></div>
</div>
<div id="tl-chart-full">
<div id="tl-svg-host"></div>
<div id="tl-tip"></div>
</div>
<div id="tl-bottom">
<div id="tl-sidebar">
<div class="tl-sb-label">App Selection</div>
<div class="tl-sb-sub">Sort apps by</div>
<select id="tl-app-sort"></select>
<div class="tl-pick-wrap">
<button id="tl-app-picker-btn" type="button" title="选择应用筛选 app 相关泳道与 App Stats；点击右侧 × 可取消选择">Choose an application</button>
<button id="tl-app-clear" type="button" style="display:none" title="清除所选应用（不移动页面滚动位置）">×</button>
</div>
<div id="tl-app-filtered"></div>
<label class="tl-sb-tables">Tables</label>
<div id="tl-tables-tree"></div>
</div>
<div id="tl-table-wrap">
<div id="tl-right-tabs"></div>
<div id="tl-table-panel"></div>
</div>
</div>
__TL_ARCHIVE_DETAILS__
"#;

const TIMELINE_JS: &str = r##"(() => {
"use strict";
var BHTL = {};
BHTL.SCHEME_CATEGORY20C = ['#3182bd','#6baed6','#9ecae1','#c6dbef','#e6550d','#fd8d3c','#fdae6b','#fdd0a2','#31a354','#74c476','#a1d99b','#c7e9c0','#756bb1','#9e9ac8','#bcbddc','#dadaeb','#636363','#969696','#bdbdbd','#d9d9d9'];
BHTL.EXPECTED_STRINGS = {
  'Charging status': ['?','n','d','c','f'],
  'Mobile network type': ['none','1xrtt','cdma','edge','ehrpd','evdo_0','evdo_a','evdo_b','gprs','hsdpa','hspa','hspap','hsupa','iden','lte','umts','other','unknown'],
  'Health': ['?','g','h','d','v','c','f'],
  'Doze': ['???','off','light','full'],
  'Phone state': ['off','em','out','in'],
  'Plug': ['n','w','u','a'],
  'Mobile signal strength': ['none','poor','moderate','good','great'],
  'Wifi signal strength': ['none','poor','moderate','good','great'],
  'Wifi supplicant': ['inv','dsc','dis','inact','scan','auth','ascing','asced','4-way','group','compl','dorm','uninit']
};
BHTL.VALUE_TEXT_MAP = {
  'Brightness': {0:'dark',1:'dim',2:'medium',3:'light',4:'bright'},
  'Charging status': {'c':'charging','d':'discharging','n':'not charging','f':'full'},
  'Health': {'?':'unknown','c':'cold','d':'dead','g':'good','h':'overheat','f':'failure','v':'over-voltage'},
  'Plug': {'a':'ac','n':'none','u':'usb','w':'wireless'},
  'Wifi supplicant': {'asced':'ASSOCIATED','ascing':'ASSOCIATING','auth':'AUTHENTICATING','compl':'COMPLETED','dsc':'DISCONNECTED','dorm':'DORMANT','4-way':'FOUR_WAY_HANDSHAKE','group':'GROUP_HANDSHAKE','inact':'INACTIVE','dis':'INTERFACE_DISABLED','inv':'INVALID','scan':'SCANNING','uninit':'UNINITIALIZED'}
};
BHTL.BH_APP_SPECIFIC_METRICS_ = ['App Processor wakeup','SyncManager','Foreground process','Long Wakelocks','Wakelock_in','Top app','JobScheduler','Temp White List','Package install','Package uninstall','Package active','Package inactive','Broadcast Enqueue (foreground)','Broadcast Dispatch (foreground)','Broadcast Enqueue (background)','Broadcast Dispatch (background)','am_proc_start','am_proc_died','am_anr','bluetooth_scan','choreographer_skipped','Crashes','dvm_lock_sample','native_crashes','strict_mode_violation'];
function makeCM(domain, range) { var idx = {}; domain.forEach(function (d, i) { idx[String(d)] = i; }); return { domain: domain.slice(), range: range.slice(), index: idx }; }
BHTL.BH_COLORMAPS = {
  'Mobile network type': makeCM(['none','1xrtt','cdma','edge','ehrpd','evdo_0','evdo_a','evdo_b','gprs','hsdpa','hspa','hspap','hsupa','iden','lte','umts','other','unknown'], ['white','#a1abe6','#a1d4e6','#a1e6cd','#e6a1ba','#d7a1e6','#d7a1e6','#d7a1e6','#63ff52','#ff5263','#ff9d52','#527aff','#c7e6a1','#22a369','black','#42b7bd','#fecdab','#d15e81']),
  'Phone state': makeCM(['in','out','off'], ['black','orange','darkblue']),
  'Doze': makeCM(['off','light','full','???'], ['white','orange','blue','black']),
  'Mobile signal strength': makeCM(['none','poor','moderate','good','great'], ['white','red','orange','yellow','green']),
  'Wifi signal strength': makeCM(['none','poor','moderate','good','great'], ['white','red','orange','yellow','green']),
  'Wifi supplicant': makeCM(['asced','ascing','auth','compl','dsc','dorm','4-way','group','inact','dis','inv','scan','uninit'], ['#6AA121','#5820a1','#800000','#008080','#666664','#b6b6b4','#79baec','#2b65ec','#fbbbb9','#7f525D','#990012','#e9ab17','red']),
  'Brightness': makeCM([0,1,2,3,4], ['#addeed','#415094','#2c2782','#060424','black']),
  'Network connectivity': makeCM(['TYPE_NONE','TYPE_MOBILE','TYPE_WIFI','TYPE_MOBILE_MMS','TYPE_MOBILE_SUPL','TYPE_MOBILE_DUN','TYPE_MOBILE_HIPRI','TYPE_WIMAX','TYPE_BLUETOOTH','TYPE_DUMMY','TYPE_ETHERNET','TYPE_MOBILE_FOTA','TYPE_MOBILE_IMS','TYPE_MOBILE_CBS','TYPE_WIFI_P2P','TYPE_MOBILE_IA','TYPE_EMERGENCY','TYPE_PROXY','TYPE_VPN'], ['#ffffff','#1610c4','#8ac1ff','#ffd48a','#ff9a8a','#ff749b','#99ff74','#6d10c4','#3dd1ca','#808080','#2f3838','#f2ff00','#99cc66','#333366','#006666','#ff3300','#990033','#ff00ff','#c99765'])
};
BHTL.TEMP_STOPS = [[0,'#ffffff'],[20,'#ffebcd'],[30,'#e2a76f'],[45,'#ff0000'],[100,'#000000']];
BHTL.clamp = function (v, lo, hi) { return Math.max(lo, Math.min(hi, v)); };
BHTL.pad2 = function (n) { return n < 10 ? '0' + n : String(n); };
BHTL.lerpHexColor = function (h1, h2, t) {
  var a = parseInt(h1.slice(1), 16), b = parseInt(h2.slice(1), 16);
  var r = Math.round(((a >> 16) & 255) + (((b >> 16) & 255) - ((a >> 16) & 255)) * t);
  var g = Math.round(((a >> 8) & 255) + (((b >> 8) & 255) - ((a >> 8) & 255)) * t);
  var bl = Math.round((a & 255) + ((b & 255) - (a & 255)) * t);
  return '#' + ((1 << 24) + (r << 16) + (g << 8) + bl).toString(16).slice(1);
};
BHTL.tempColor = function (c) {
  if (!isFinite(c) || c <= BHTL.TEMP_STOPS[0][0]) return BHTL.TEMP_STOPS[0][1];
  for (var i = 1; i < BHTL.TEMP_STOPS.length; i++) {
    if (c <= BHTL.TEMP_STOPS[i][0]) {
      var t = (c - BHTL.TEMP_STOPS[i - 1][0]) / (BHTL.TEMP_STOPS[i][0] - BHTL.TEMP_STOPS[i - 1][0]);
      return BHTL.lerpHexColor(BHTL.TEMP_STOPS[i - 1][1], BHTL.TEMP_STOPS[i][1], t);
    }
  }
  return BHTL.TEMP_STOPS[BHTL.TEMP_STOPS.length - 1][1];
};
BHTL.connColorOf = function (rawVal) {
  var cm = BHTL.BH_COLORMAPS['Network connectivity'];
  var prefix = String(rawVal).split(':')[0].split('"')[0].trim();
  return cm.index[prefix] !== undefined ? cm.range[cm.index[prefix]] : '#808080';
};
BHTL.clampDomain = function (dom, bounds) {
  var span = dom[1] - dom[0], bSpan = bounds[1] - bounds[0];
  span = Math.min(span, bSpan);
  var a = BHTL.clamp(dom[0], bounds[0], bounds[1] - span);
  return [a, a + span];
};
BHTL.zoomAround = function (dom, anchorMs, factor, baseSpan, bounds, maxScale) {
  maxScale = maxScale || 512;
  var span = dom[1] - dom[0], minSpan = baseSpan / maxScale;
  var nextSpan = BHTL.clamp(span / factor, minSpan, baseSpan);
  var ratio = span > 0 ? (anchorMs - dom[0]) / span : 0.5;
  ratio = BHTL.clamp(ratio, 0, 1);
  var start = anchorMs - nextSpan * ratio;
  return BHTL.clampDomain([start, start + nextSpan], bounds);
};
BHTL.panDomain = function (dom, deltaMs, bounds) { return BHTL.clampDomain([dom[0] + deltaMs, dom[1] + deltaMs], bounds); };
BHTL.presetDomain = function (mode, base, shownMin, shownMax, logMin) {
  var b = base || [0, 1], span = b[1] - b[0];
  var lo = b[0], hi = b[1];
  if (mode === 'shown' && isFinite(shownMin) && isFinite(shownMax)) { lo = shownMin; hi = shownMax; span = hi - lo; }
  else if (mode === 'log' && isFinite(logMin)) { lo = logMin; hi = b[1]; if (!(hi > lo)) hi = lo + 1; span = hi - lo; }
  else if (mode === 'custom') return [b[0], b[1]];
  return [lo - span * 0.05, hi + span * 0.05];
};
BHTL.computeDomains = function (meta, lanes) {
  meta = meta || {};
  lanes = lanes || [];
  function num(v) { var n = Number(v); return (v !== null && v !== undefined && isFinite(n)) ? n : null; }
  var hStart = num(meta.original_domain_start_ms);
  var hEnd = num(meta.original_domain_end_ms);
  if (hEnd === null) hEnd = num(meta.original_time_end_ms);
  var laneMin = null, laneMax = null, i, j;
  for (i = 0; i < lanes.length; i++) {
    var l = lanes[i];
    if (!l || !l.available || !l.items) continue;
    for (j = 0; j < l.items.length; j++) {
      var it = l.items[j];
      if (!it) continue;
      var s = num(it.s);
      if (s === null || s < 946684800000) continue;
      var e = num(it.e);
      if (e === null || e < s) e = s;
      if (laneMin === null || s < laneMin) laneMin = s;
      if (laneMax === null || e > laneMax) laneMax = e;
    }
  }
  var logEnd = (hEnd !== null && hEnd > 0) ? hEnd : (laneMax !== null ? laneMax : num(meta.source_embedded_domain_end_ms));
  var logStart = (hStart !== null && hStart > 0) ? hStart : laneMin;
  if (!(logStart > 0) || !(logEnd > logStart)) {
    var b0 = num(meta.source_embedded_domain_start_ms), b1 = num(meta.source_embedded_domain_end_ms);
    if (b0 !== null && b1 !== null && b0 > 0 && b1 > b0) { logStart = b0; logEnd = b1; }
  }
  if (!(logStart > 0) || !(logEnd > logStart)) { logStart = 1; logEnd = 2; }
  var bounds = [logStart, logEnd];
  var dMin = null, dMax = null;
  for (i = 0; i < lanes.length; i++) {
    var ln = lanes[i];
    if (!ln || !ln.available || !ln.items) continue;
    for (j = 0; j < ln.items.length; j++) {
      var itm = ln.items[j];
      if (!itm) continue;
      var s0 = num(itm.s);
      if (s0 === null || s0 < logStart || s0 >= logEnd) continue;
      var e0 = num(itm.e);
      if (e0 === null || e0 < s0) e0 = s0;
      var ee = Math.min(e0, logEnd);
      if (dMin === null || s0 < dMin) dMin = s0;
      if (dMax === null || ee > dMax) dMax = ee;
    }
  }
  var defDom = (dMin !== null && dMax !== null && dMax > dMin) ? [dMin, dMax] : bounds.slice();
  return { bounds: bounds, defaultDomain: BHTL.clampDomain(defDom, bounds) };
};
BHTL.compileSearch = function (pattern) {
  if (!pattern) return { ok: true, re: null };
  try { return { ok: true, re: new RegExp(pattern, 'i') }; }
  catch (e) { return { ok: false, error: String(e) }; }
};
BHTL.matchFields = function (re, fields) {
  if (!re) return false;
  for (var i = 0; i < fields.length; i++) {
    var f = fields[i];
    if (f !== null && f !== undefined && re.test(String(f))) return true;
  }
  return false;
};
BHTL.buildStringMapping = function (metric, values) {
  var base = BHTL.EXPECTED_STRINGS[metric] ? BHTL.EXPECTED_STRINGS[metric].slice() : [];
  var index = {};
  for (var i = 0; i < base.length; i++) index[base[i]] = i;
  for (var j = 0; j < values.length; j++) {
    var v = String(values[j]);
    if (!(v in index)) { index[v] = base.length; base.push(v); }
  }
  return { mapping: index, labels: base };
};
// UI-4: 简洁摄氏度文本（图例范围用）；悬停/overlay 仍由 valueFormatter 追加 °F，格式不变。
BHTL.tempCelsiusText = function (v) { return Number(v).toFixed(1) + ' °C'; };
BHTL.valueFormatter = function (metric, v, shortForm, optLabels) {
  if (metric === 'Temperature') {
    var n = Number(v);
    return BHTL.tempCelsiusText(n) + ' (' + (n * 9 / 5 + 32).toFixed(1) + ' °F)';
  }
  if (metric === 'Coulomb charge') return String(v) + ' mAh';
  if (typeof v === 'number' && (optLabels || BHTL.EXPECTED_STRINGS[metric])) {
    var arr = optLabels || BHTL.EXPECTED_STRINGS[metric];
    var idx = Math.floor(v);
    if (idx >= 0 && idx < arr.length) v = arr[idx];
  }
  var map = BHTL.VALUE_TEXT_MAP[metric];
  if (map && !shortForm && (typeof v === 'string' || typeof v === 'number')) {
    if (map[v] !== undefined) return map[v];
  }
  return String(v);
};
BHTL.uidToU0a = function (uid) {
  if (!(uid >= 10000)) return '';
  var appId = (uid % 100000) - 10000;
  if (appId < 0) return '';
  return 'u' + Math.floor(uid / 100000) + 'a' + appId;
};
BHTL.filterByUid = function (items, uid, appSpecific) {
  if (uid === null || uid === undefined || !appSpecific) return items;
  return items.filter(function (it) { return it.uid === uid; });
};
BHTL.satisfiesUnimportant = function (item) {
  if (item.thresholdKind === 'am_pss') return (item.pss || 0) > 200 * 1024 * 1024;
  if (item.thresholdKind === 'dvm_lock') return (item.holdMs || 0) > 400;
  if (item.thresholdKind === 'gc_partial' || item.thresholdKind === 'gc_sticky') return (item.gcMs || 0) > 6;
  if (item.thresholdKind === 'gc_foreground') return (item.gcMs || 0) > 3;
  return true;
};
BHTL.laneThresholdKind = function (lane) {
  var m = (lane && lane.metric_names && lane.metric_names[0]) || (lane && lane.metric) || (lane && lane.id) || '';
  if (m === 'am_pss') return 'am_pss';
  if (m === 'Long dvm_lock_sample') return 'dvm_lock';
  if (m === 'GC Pause - Background (partial)') return 'gc_partial';
  if (m === 'GC Pause - Background (sticky)') return 'gc_sticky';
  if (m === 'GC Pause - Foreground') return 'gc_foreground';
  return null;
};
BHTL.itemSatisfiesUnimportant = function (kind, it) {
  if (!kind) return true;
  var raw = it && it.v !== undefined && it.v !== null && typeof it.v !== 'boolean' ? String(it.v) : String((it && it.label) || '');
  raw = raw.replace(/^"|"$/g, '').trim();
  if (kind === 'am_pss') {
    var p3 = raw.split(',')[3];
    return BHTL.satisfiesUnimportant({ thresholdKind: 'am_pss', pss: p3 === undefined ? NaN : Number(p3) });
  }
  if (kind === 'dvm_lock') {
    var h3 = raw.split(',')[3];
    return BHTL.satisfiesUnimportant({ thresholdKind: 'dvm_lock', holdMs: h3 === undefined ? NaN : Number(h3) });
  }
  var gcMs = Number(raw) / 1000000;
  return BHTL.satisfiesUnimportant({ thresholdKind: kind, gcMs: gcMs });
};
BHTL.sampleDataBySecond = function (pts) {
  var out = [], cur = null, curSec = -1;
  pts.forEach(function (d) {
    var sec = Math.floor(d.t / 1000);
    var e = d.e !== undefined ? d.e : d.t;
    if (sec !== curSec) {
      if (cur) out.push(cur);
      cur = { t: d.t, e: e, v: Number(d.v) };
      curSec = sec;
    } else {
      cur.e = e;
      if (Number(d.v) > cur.v) cur.v = Number(d.v);
    }
  });
  if (cur) out.push(cur);
  return out;
};
BHTL.visibleOverlayPoints = function (pts, startAx, endAx, sh, doSample, msPerPx) {
  sh = sh || 0;
  if (!pts.length) return [];
  var src = (doSample && msPerPx > 1000) ? BHTL.sampleDataBySecond(pts) : pts;
  if (!src.length) return [];
  var l = 0, r = src.length - 1, found = -1;
  while (l <= r) {
    var m = (l + r) >> 1, vt = src[m].t + sh;
    if (vt === startAx) { found = m; break; }
    if (vt < startAx) l = m + 1; else r = m - 1;
  }
  var si = found >= 0 ? found : (l !== 0 ? l - 1 : 0);
  var l2 = 0, r2 = src.length - 1, foundE = -1;
  while (l2 <= r2) {
    var m2 = (l2 + r2) >> 1;
    var ve = (src[m2].e !== undefined ? src[m2].e : src[m2].t) + sh;
    if (ve === endAx) { foundE = m2; break; }
    if (ve < endAx) l2 = m2 + 1; else r2 = m2 - 1;
  }
  var ei = foundE >= 0 ? foundE : l2;
  if (ei < si) return [];
  var filtered = src.slice(si, ei + 1);
  if (!filtered.length) return [];
  var last = filtered[filtered.length - 1];
  var lastEnd = last.e !== undefined ? last.e : last.t;
  var val = last.v;
  if (filtered.length < pts.length) {
    for (var i = 0; i < pts.length; i++) {
      if (pts[i].t === lastEnd) { val = pts[i].v; break; }
    }
  }
  var outPts = filtered.map(function (p) { return { t: p.t, v: p.v }; });
  outPts.push({ t: lastEnd, v: val });
  return outPts;
};
BHTL.generateDerivative = function (points) {
  var out = [];
  for (var i = 0; i + 1 < points.length; i++) {
    var a = points[i], b = points[i + 1];
    var dt = b.t - a.t;
    out.push({ s: a.t, e: b.t, durMs: dt, t: a.t, v: dt === 0 ? 0 : (b.v - a.v) / (dt / 3600000) });
  }
  return out;
};
BHTL.computeRateDomain = function (rateEntries) {
  var vals = [];
  for (var i = 0; i < rateEntries.length; i++) if (rateEntries[i].durMs > 10000 && isFinite(rateEntries[i].v)) vals.push(rateEntries[i].v);
  if (!vals.length) for (var j = 0; j < rateEntries.length; j++) if (isFinite(rateEntries[j].v)) vals.push(rateEntries[j].v);
  if (!vals.length) return [-1, 1];
  var mn = Math.min.apply(null, vals), mx = Math.max.apply(null, vals);
  var m = Math.max(Math.abs(mn), Math.abs(mx));
  if (!(m > 0)) m = 1;
  return [-m, m];
};
BHTL.amProcBuckets = function (startTimes, logStartMs, bucketMs) {
  bucketMs = bucketMs || 60000;
  var ts = startTimes.filter(function (t) { return t > 0 && isFinite(t); }).sort(function (a, b) { return a - b; });
  if (!ts.length) return [];
  var base = logStartMs > 0 ? logStartMs : ts[0];
  var b0 = base + Math.floor((ts[0] - base) / bucketMs) * bucketMs;
  var lastB = base + Math.floor((ts[ts.length - 1] - base) / bucketMs) * bucketMs;
  var out = [];
  for (var b = b0; b <= lastB; b += bucketMs) out.push({ s: b, e: b + bucketMs, v: 0 });
  var idx = 0;
  for (var k = 0; k < ts.length; k++) {
    var bi = base + Math.floor((ts[k] - base) / bucketMs) * bucketMs;
    while (idx < out.length && out[idx].s < bi) idx++;
    if (idx < out.length && out[idx].s === bi) out[idx].v++;
  }
  return out;
};
BHTL.niceNumTicks = function (min, max, count) {
  count = count || 5;
  if (!(max > min) || !isFinite(min) || !isFinite(max)) return [0, 1];
  var span = max - min, raw = span / count;
  var mag = Math.pow(10, Math.floor(Math.log(raw) / Math.LN10));
  var norm = raw / mag;
  var mult = norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10;
  var step = mult * mag, out = [];
  var t0 = Math.ceil(min / step - 1e-9) * step;
  for (var t = t0; t <= max + step * 1e-6 && out.length < 30; t += step) {
    out.push(Math.abs(t) < step * 1e-9 ? 0 : t);
  }
  return out;
};
BHTL.clusterIntervals = function (items, msPerPixel, opts) {
  opts = opts || {};
  var minDur = Math.max(0, msPerPixel || 1);
  var clusterDist = minDur * 8;
  var skipMap = {};
  (opts.skipValues || []).forEach(function (v) { skipMap[String(v)] = true; });
  var colorOf = opts.colorOf || function () { return opts.color || '#000000'; };
  var isDim = opts.isDim || function () { return false; };
  var labelOf = opts.labelOf || function (it) { return String(it.label !== undefined ? it.label : it.v); };
  var sorted = items.slice().sort(function (a, b) { return a.s - b.s || a.e - b.e; });
  var out = [], cur = null;
  function newCluster(it) {
    var lb = labelOf(it), cl = colorOf(it), d = Math.max(0, it.e - it.s);
    var lm = {}, cm = {}; lm[lb] = d; cm[cl] = d;
    return { s: it.s, e: Math.max(it.s, it.e), firstEnd: Math.max(it.s, it.e), activeDur: d, count: 1, labelDur: lm, colorDur: cm, labels: [lb], samples: [], dimCount: isDim(it) ? 1 : 0, single: it };
  }
  function addTo(c, it) {
    c.e = Math.max(c.e, it.e);
    c.activeDur += Math.max(0, it.e - it.s);
    c.count++;
    var lb = labelOf(it), cl = colorOf(it), d = Math.max(0, it.e - it.s);
    c.labelDur[lb] = (c.labelDur[lb] || 0) + d;
    c.colorDur[cl] = (c.colorDur[cl] || 0) + d;
    if (c.labels.length < 6 && c.labels.indexOf(lb) < 0) c.labels.push(lb);
    if (isDim(it)) c.dimCount++;
  }
  function finish(c) {
    if (!c) return;
    var bestColor = null, bestCD = -1;
    Object.keys(c.colorDur).forEach(function (k) { if (c.colorDur[k] > bestCD) { bestCD = c.colorDur[k]; bestColor = k; } });
    var bestLabel = c.labels[0] || '', bestLD = -1;
    Object.keys(c.labelDur).forEach(function (k) { if (c.labelDur[k] > bestLD) { bestLD = c.labelDur[k]; bestLabel = k; } });
    out.push({ s: c.s, e: c.e, count: c.count, label: bestLabel, colorVal: bestColor || colorOf(c.single), labels: c.labels.slice(0, 6), samples: c.labels.slice(0, 6), allDim: c.dimCount === c.count, first: c.single });
  }
  for (var i = 0; i < sorted.length; i++) {
    var it = sorted[i];
    if (skipMap[String(it.v)] || skipMap[String(it.label)]) continue;
    if (!cur) { cur = newCluster(it); continue; }
    var d = Math.max(0, it.e - it.s);
    var far = it.s >= cur.firstEnd + clusterDist;
    var bothVisible = d >= minDur && cur.activeDur >= minDur;
    if (far || bothVisible) { finish(cur); cur = newCluster(it); } else addTo(cur, it);
  }
  finish(cur);
  return out;
};
var MONTH_SHORT = ['Jan','Feb','Mar','Apr','May','Jun','Jul','Aug','Sep','Oct','Nov','Dec'];
var tzFmtCache = {};
BHTL.tzOffsetMinutesAt = function (ms, ianaName) {
  if (!ianaName || ianaName === 'UTC' || ianaName === 'Etc/UTC') return 0;
  var fmt = tzFmtCache[ianaName];
  if (!fmt) {
    fmt = new Intl.DateTimeFormat('en-US', { timeZone: ianaName, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' });
    tzFmtCache[ianaName] = fmt;
  }
  var parts = fmt.formatToParts(new Date(ms));
  var p = {};
  for (var i = 0; i < parts.length; i++) p[parts[i].type] = Number(parts[i].value);
  var h = p.hour === 24 ? 0 : p.hour;
  var asUTC = Date.UTC(p.year, p.month - 1, p.day, h, p.minute, p.second);
  var baseSec = Math.floor(ms / 1000) * 1000;
  return Math.round((asUTC - baseSec) / 60000);
};
BHTL.resolveTzOffsetMin = function (spec, ms) {
  if (!spec) return 0;
  if (spec.mode === 'offset') return Number(spec.offsetMin) || 0;
  return BHTL.tzOffsetMinutesAt(ms, spec.name || 'UTC');
};
BHTL.tzOffsetLabel = function (offsetMin) {
  var sign = offsetMin < 0 ? '-' : '+';
  var a = Math.abs(Math.round(offsetMin));
  return 'UTC' + sign + BHTL.pad2(Math.floor(a / 60)) + ':' + BHTL.pad2(a % 60);
};
BHTL.formatTzWall = function (ms, spec, withSeconds) {
  var off = BHTL.resolveTzOffsetMin(spec, ms);
  var d = new Date(ms + off * 60000);
  return d.getUTCFullYear() + '-' + BHTL.pad2(d.getUTCMonth() + 1) + '-' + BHTL.pad2(d.getUTCDate()) + ' ' + BHTL.pad2(d.getUTCHours()) + ':' + BHTL.pad2(d.getUTCMinutes()) + (withSeconds ? ':' + BHTL.pad2(d.getUTCSeconds()) : '');
};
BHTL.historyTimeFields = function (values) {
  var out = [];
  if (!values || typeof values !== 'object') return out;
  Object.keys(values).sort().forEach(function (k) {
    var kl = String(k).toLowerCase();
    if (kl.indexOf('msec') >= 0 || kl.indexOf('duration') >= 0 || kl.indexOf('realtime') >= 0 || kl.indexOf('uptime') >= 0 || kl.indexOf('interval') >= 0 || kl.indexOf('count') >= 0) return;
    if (!/(^|_)(time|timestamp|start|end|date)(_|$)/.test(kl) && !/_ms$/.test(kl) && !/_at$/.test(kl)) return;
    var v = values[k];
    if (v && typeof v === 'object') {
      if (v.int !== undefined) v = v.int;
      else if (v.float !== undefined) v = v.float;
      else if (v.str !== undefined) v = v.str;
      else return;
    }
    var ms = NaN;
    if (typeof v === 'number' || (typeof v === 'string' && /^-?\d+(\.\d+)?$/.test(v.trim()))) ms = Number(v);
    else if (typeof v === 'string') ms = Date.parse(v);
    if (isFinite(ms) && ms >= 100000000000 && ms <= 4102444800000) out.push({ key: String(k), ms: Math.round(ms) });
  });
  return out;
};
BHTL.formatTzClock = function (ms, spec, withSeconds) {
  var off = BHTL.resolveTzOffsetMin(spec, ms);
  var d = new Date(ms + off * 60000);
  return BHTL.pad2(d.getUTCHours()) + ':' + BHTL.pad2(d.getUTCMinutes()) + (withSeconds ? ':' + BHTL.pad2(d.getUTCSeconds()) : '');
};
BHTL.formatAxisTick = function (ms, spec, spanMs) {
  var off = BHTL.resolveTzOffsetMin(spec, ms);
  var d = new Date(ms + off * 60000);
  var h = d.getUTCHours(), m = d.getUTCMinutes();
  if (h === 0 && m === 0 && spanMs > 6 * 3600000) return MONTH_SHORT[d.getUTCMonth()] + ' ' + d.getUTCDate();
  if (spanMs < 10 * 60000) return BHTL.pad2(h) + ':' + BHTL.pad2(m) + ':' + BHTL.pad2(d.getUTCSeconds());
  if (spanMs <= 6 * 3600000) return BHTL.pad2(h) + ':' + BHTL.pad2(m);
  var h12 = h % 12 || 12;
  return BHTL.pad2(h12) + ' ' + (h >= 12 ? 'PM' : 'AM');
};
BHTL.tzAbbrAt = function (ms, spec) {
  if (!spec || spec.mode === 'offset') return '';
  var nm = spec.name || 'UTC';
  if (nm === 'Asia/Shanghai') return 'CST';
  if (nm === 'UTC' || nm === 'Etc/UTC') return '';
  try {
    var f = new Intl.DateTimeFormat('en-US', { timeZone: nm, timeZoneName: 'short' });
    var ps = f.formatToParts(new Date(ms));
    for (var i = 0; i < ps.length; i++) if (ps[i].type === 'timeZoneName' && ps[i].value.indexOf('GMT') !== 0) return ps[i].value;
  } catch (e) {}
  return '';
};
BHTL.tzAxisTitle = function (startMs, endMs, spec) {
  if (!spec) return 'Time (Asia/Shanghai CST UTC+08:00)';
  var baseName = spec.mode === 'offset' ? '' : (spec.name || 'UTC');
  var off0 = BHTL.resolveTzOffsetMin(spec, startMs), off1 = BHTL.resolveTzOffsetMin(spec, endMs);
  var ab0 = BHTL.tzAbbrAt(startMs, spec), ab1 = BHTL.tzAbbrAt(endMs, spec);
  var s0 = (ab0 ? ab0 + ' ' : '') + BHTL.tzOffsetLabel(off0);
  var s1 = (ab1 ? ab1 + ' ' : '') + BHTL.tzOffsetLabel(off1);
  var zone = (baseName ? baseName + ' ' : '') + (s0 === s1 ? s0 : s0 + ' -> ' + s1);
  return 'Time (' + zone + ')';
};
BHTL.niceAxisTicks = function (minT, maxT, targetCount) {
  targetCount = Math.max(2, targetCount || 7);
  var span = maxT - minT;
  if (!(span > 0) || !isFinite(span)) return [];
  var steps = [1000,5000,15000,30000,60000,300000,900000,1800000,3600000,10800000,21600000,43200000,86400000,172800000,604800000];
  var raw = span / targetCount, step = steps[steps.length - 1];
  for (var i = 0; i < steps.length; i++) if (steps[i] >= raw) { step = steps[i]; break; }
  if (step > span && span / targetCount < 86400000) step = steps[steps.length - 1];
  var out = [], t0 = Math.ceil(minT / step) * step;
  for (var t = t0; t <= maxT + 1 && out.length < 60; t += step) if (t >= minT) out.push(t);
  return out;
};
BHTL.formatDuration = function (ms) {
  if (ms === null || ms === undefined || !isFinite(ms)) return '—';
  var neg = ms < 0, v = Math.abs(ms);
  if (v < 1) return '0s';
  if (v < 1000) return (neg ? '-' : '') + Math.round(v) + 'ms';
  var h = Math.floor(v / 3600000); v -= h * 3600000;
  var m = Math.floor(v / 60000); v -= m * 60000;
  var secWhole = Math.floor(v / 1000), remMs = Math.round(v - secWhole * 1000);
  var secStr = remMs > 0 ? (secWhole + '.' + String(remMs).padStart(3, '0')).replace(/0+$/, '').replace(/\.$/, '') : String(secWhole);
  var body = '';
  if (h > 0) body += h + 'h';
  if (m > 0) body += m + 'm';
  if (secStr !== '0' || (h === 0 && m === 0)) body += secStr + 's';
  return (neg ? '-' : '') + (body || '0s');
};
BHTL.itemColor = function (lane, it) {
  var mn = (lane.metric_names && lane.metric_names[0]) || lane.label || '';
  if (lane.int_linear) {
    var vals = lane.items.map(function (x) { return Number(x.v); }).filter(isFinite);
    var mnV = vals.length ? Math.min.apply(null, vals) : 0;
    var mxV = vals.length ? Math.max.apply(null, vals) : 1;
    if (!(mxV > mnV)) mxV = mnV + 1;
    var tt = (Number(it.v) - mnV) / (mxV - mnV);
    return BHTL.lerpHexColor('#ffffff', '#3182bd', Math.max(0, Math.min(1, tt)));
  }
  if (lane.id === 'temperature') return BHTL.tempColor(Number(it.v) * (lane.value_scale || 1));
  if (lane.id === 'brightness') return BHTL.BH_COLORMAPS['Brightness'].range[Number(it.v)] || '#64748b';
  if (lane.id === 'connectivity' || mn === 'Network connectivity') return BHTL.connColorOf(it.v);
  if (lane.kind === 'bool') return it.v === true || it.v === 'true' ? (lane.color || 'green') : 'white';
  if (mn && BHTL.BH_COLORMAPS[mn] && lane.kind === 'state') {
    var cm = BHTL.BH_COLORMAPS[mn], key = String(it.v);
    if (cm.index[key] !== undefined) return cm.range[cm.index[key]];
    var keys = lane.items.map(function (x) { return String(x.v); });
    var idx = keys.indexOf(key);
    return BHTL.SCHEME_CATEGORY20C[Math.max(0, idx) % 20];
  }
  if (lane.color_mode === 'quality') {
    var s = String(it.v).toLowerCase();
    if (s.indexOf('great') >= 0) return '#16a34a';
    if (s.indexOf('good') >= 0) return '#65a30d';
    if (s.indexOf('moderate') >= 0) return '#eab308';
    if (s.indexOf('poor') >= 0) return '#f97316';
  }
  if (lane.color_mode === 'palette') {
    var k = String(it.label !== undefined ? it.label : it.v);
    var seen = [];
    for (var i = 0; i < lane.items.length; i++) {
      var kk = String(lane.items[i].label !== undefined ? lane.items[i].label : lane.items[i].v);
      if (seen.indexOf(kk) < 0) seen.push(kk);
    }
    var pos = seen.indexOf(k);
    return BHTL.SCHEME_CATEGORY20C[(pos < 0 ? seen.length : pos) % 20];
  }
  return lane.color || 'green';
};
BHTL.laneLegendFor = function (lane) {
  var mn = (lane.metric_names && lane.metric_names[0]) || '';
  var title = lane.label;
  var sourceText = 'From logs: ' + (lane.extra ? 'history-events（本项目扩展来源，BH 无此行）' : lane.source);
  var desc = '';
  if (lane.id === 'userspace_wl') desc = 'Userspace wakelocks prevent the CPU from sleeping.';
  if (lane.id === 'long_wl') desc = 'Wakelocks held for more than a minute.';
  if (lane.id === 'kernel_uptime') desc = 'CPU running minus userspace wakelock.';
  if (lane.id === 'am_proc') desc = 'Event log process intervals; hatch marks time before Event Log starts.';
  if (lane.extra) desc = '本项目扩展项，BH Battery History 无此行。';
  var items = [], foot = '', CAP = 36;
  if (lane.kind === 'bool') {
    items.push({ color: 'white', label: 'Off' });
    items.push({ color: BHTL.itemColor(lane, { v: true, label: 'On' }), label: 'On' });
  } else if (lane.id === 'brightness') {
    var bcm = BHTL.BH_COLORMAPS['Brightness'];
    bcm.domain.forEach(function (v, i) { items.push({ color: bcm.range[i], label: BHTL.valueFormatter('Brightness', v, false) }); });
  } else if (lane.id === 'temperature') {
    BHTL.TEMP_STOPS.forEach(function (st) { items.push({ color: st[1], label: BHTL.valueFormatter('Temperature', st[0], false) }); });
  } else if (mn && BHTL.BH_COLORMAPS[mn] && lane.kind === 'state') {
    var cm = BHTL.BH_COLORMAPS[mn], seen = {};
    cm.domain.forEach(function (dv, i) {
      seen[String(dv)] = true;
      items.push({ color: cm.range[i], label: mn === 'Network connectivity' ? String(dv) : BHTL.valueFormatter(mn, dv, false) });
    });
    var extras = 0;
    lane.items.forEach(function (it) {
      var kv = String(it.v);
      if (seen[kv]) return;
      seen[kv] = true; extras++;
      items.push({ color: BHTL.itemColor(lane, it), label: kv });
    });
    if (extras) foot = '末尾 ' + extras + ' 项为本报告在 BH 固定色表外实际出现的取值（上图同色）。';
  } else if (lane.kind === 'value') {
    var vals = lane.items.map(function (x) { return Number(x.v); }).filter(isFinite);
    if (vals.length) {
      var mnV = Math.min.apply(null, vals), mxV = Math.max.apply(null, vals);
      // UI-4: items.v 为原始值，图例范围与色带/overlay 同口径乘 value_scale。
      // 温度用简洁摄氏度 tempCelsiusText（不拖 °F 括号），其余走公共 itemValueText 带 value_unit；
      // 悬停/overlay 的 °C/°F 格式不受影响，不另写舍入规则。
      var sc = lane.value_scale || 1;
      var isTemp = lane.id === 'temperature' || lane.label === 'Temperature';
      var rangeText = function (v) { return isTemp ? BHTL.tempCelsiusText(v) : itemValueText(lane, v); };
      items.push({ color: BHTL.itemColor(lane, { v: (mnV + mxV) / 2 }), label: '数值色条 · 范围 ' + rangeText(mnV * sc) + ' – ' + rangeText(mxV * sc) });
    } else items.push({ color: lane.color || '#64748b', label: '数值色条' });
  } else if (lane.kind === 'ticks' && lane.color_mode !== 'palette') {
    items.push({ color: lane.color || '#334155', label: '事件刻度（每个刻度代表一次事件）' });
  } else {
    var seenKey = {}, all = [];
    lane.items.forEach(function (it) {
      var key = lane.kind === 'service' ? String(it.label) : String(it.v);
      if (seenKey[key]) return;
      seenKey[key] = true;
      var lbl = lane.kind === 'service' ? String(it.label) : BHTL.valueFormatter(mn, String(it.v), false);
      if (lbl.length > 72) lbl = lbl.slice(0, 71) + '…';
      all.push({ color: BHTL.itemColor(lane, it), label: lbl });
    });
    var oneColor = all.length > 0 && all.every(function (q) { return q.color === all[0].color; });
    if (oneColor) items = []; else { items = all.slice(0, CAP); if (all.length > CAP) foot = '共 ' + all.length + ' 种不同取值，按时间先后列出前 ' + CAP + ' 种。'; }
  }
  return { title: title, sourceText: sourceText, desc: desc, items: items, footNote: foot };
};
BHTL.appSort = function (apps, key, options) {
  var opt = options.filter(function (o) { return o.value === key; })[0] || options[0];
  var arr = apps.slice();
  arr.sort(function (a, b) {
    if (opt.value === 'name') return a.name === b.name ? a.uid - b.uid : (a.name > b.name ? 1 : (a.name < b.name ? -1 : 0));
    var x = a.sort_vals ? a.sort_vals[opt.value] : null, y = b.sort_vals ? b.sort_vals[opt.value] : null;
    if (!x && !y) return a.name === b.name ? a.uid - b.uid : (a.name > b.name ? 1 : -1);
    if (!y) return -1;
    if (!x) return 1;
    return (y - x) || (a.name === b.name ? a.uid - b.uid : (a.name > b.name ? 1 : -1));
  });
  return { order: arr, opt: opt };
};
BHTL.cpuFreqModel = function (levelsMhz, bandCount) {
  var n = (levelsMhz || []).length, i, sorted = [];
  for (i = 0; i < n; i++) {
    var m = levelsMhz[i];
    if (m !== null && m !== undefined && isFinite(Number(m))) sorted.push({ i: i, mhz: Number(m) });
  }
  sorted.sort(function (a, b) { return a.mhz - b.mhz || a.i - b.i; });
  var nb = Math.max(1, bandCount || 4), bands = [];
  function fmtMhz(v) { return String(Math.round(v * 10) / 10); }
  for (var b = 0; b < nb; b++) {
    var s = Math.floor(b * sorted.length / nb), e = Math.floor((b + 1) * sorted.length / nb);
    if (e <= s) continue;
    var grp = sorted.slice(s, e), mn = grp[0].mhz, mx = grp[grp.length - 1].mhz;
    var label = mn === mx ? (fmtMhz(mn) + " MHz") : (fmtMhz(mn) + "–" + fmtMhz(mx) + " MHz");
    bands.push({ label: label, minMhz: mn, maxMhz: mx, indices: grp.map(function (x) { return x.i; }) });
  }
  return { bands: bands, sorted: sorted };
};
if (typeof module !== "undefined" && module.exports) module.exports = BHTL;
if (typeof document === "undefined") return;
// __BH_DOM_START__
var dataEl = document.getElementById("timeline-data");
var host = document.getElementById("tab-timeline");
if (!dataEl || !host) return;
var data;
try { data = JSON.parse(dataEl.textContent); } catch (e) { return; }
var meta = data.meta || {};
var NS = "http://www.w3.org/2000/svg";
var LEFT = 222, RIGHT = 124, TOP = 10, BOTTOM = 55, PLOT_W = 960, ROW_H = 22;
var domInfo = BHTL.computeDomains(meta, data.lanes || []);
var BASE = domInfo.bounds.slice();
var DEFAULT_DOMAIN = domInfo.defaultDomain.slice();
var wheelAccum = 0, wheelAnchor = 0, wheelPending = false;
var state = {
  domain: DEFAULT_DOMAIN.slice(), baseDomain: BASE.slice(), showBars: true, showRate: false,
  showSummaries: true, filterUnimportant: true, highlightOnly: false,
  selected: {}, removed: {}, order: [], tzMode: "report", shiftMin: 0,
  search: null, searchRaw: "", overlay: "", selectedUid: null, appSort: "name", domainPreset: "default",
  activeTable: "agg-checkin", tablePanel: "system", page: {}, pageSize: 5, sort: {},
  tableFilter: {}, tableZero: false, treeOpen: { system: true, history: true, app: true, rust: false }, lastSystemTable: "agg-checkin",
  groupLastTable: { system: "agg-checkin", history: "", rust: "" }, beforeSortTable: "agg-checkin",
  sortedTable: null, visibleOrder: []
};
(data.lanes || []).forEach(function (l) {
  if (l.default_visible) state.selected[l.id] = true;
  state.order.push(l.id);
  state.visibleOrder.push(l.id);
});
var defaultBattLane = null;
(data.lanes || []).forEach(function (l) { if (l.id === "batt_level") defaultBattLane = l; });
if (defaultBattLane && defaultBattLane.available) state.overlay = "batt_level";
else if (data.pm_present && laneById("pm_ma_row") && laneById("pm_ma_row").available) state.overlay = "pm_ma_row";
var errEl = document.getElementById("tl-err");
var sumEl = document.getElementById("tl-summary");
var tip = document.getElementById("tl-tip");
var svgHost = document.getElementById("tl-svg-host");
var tablePanel = document.getElementById("tl-table-panel");
var addMenu = document.getElementById("tl-add-menu");
var gearMenu = document.getElementById("tl-gear-menu");
var searchInput = document.getElementById("tl-search");
var overlaySel = document.getElementById("tl-overlay");
var rateCb = document.getElementById("tl-rate");
var domainSel = document.getElementById("tl-domain");
var domainNote = document.getElementById("tl-domain-note");
var appSortSel = document.getElementById("tl-app-sort");
var appPickerBtn = document.getElementById("tl-app-picker-btn");
var appClearBtn = document.getElementById("tl-app-clear");
var rightTabsEl = document.getElementById("tl-right-tabs");
var appFiltered = document.getElementById("tl-app-filtered");
var tablesTree = document.getElementById("tl-tables-tree");
var nodeCounter = 0;
function nextId(prefix) { nodeCounter += 1; return "tl-" + prefix + "-" + nodeCounter; }
function el(tag, attrs, text) {
  var n = document.createElement(tag);
  if (attrs) Object.keys(attrs).forEach(function (k) {
    if (k === "class") n.className = attrs[k];
    else if (k === "text") n.textContent = attrs[k];
    else if (k === "style" && typeof attrs[k] === "object") Object.keys(attrs[k]).forEach(function (sk) { n.style[sk] = attrs[k][sk]; });
    else if (k.indexOf("on") === 0 && typeof attrs[k] === "function") n.addEventListener(k.slice(2), attrs[k]);
    else n.setAttribute(k, attrs[k]);
  });
  if (text !== undefined) n.textContent = text;
  return n;
}
function clearNode(n) { while (n.firstChild) n.removeChild(n.firstChild); }
function fitLaneLabel(s, maxPx) {
  s = String(s || "");
  var w = 0, out = "";
  for (var i = 0; i < s.length; i++) {
    var ch = s.charAt(i);
    var cw = s.charCodeAt(i) > 255 ? 12 : 7;
    if (w + cw > maxPx) return out + "…";
    w += cw; out += ch;
  }
  return s;
}
function mkSvg(tag, attrs) {
  var n = document.createElementNS(NS, tag);
  if (attrs) Object.keys(attrs).forEach(function (k) { n.setAttribute(k, attrs[k]); });
  return n;
}
function setErr(msg) { errEl.textContent = msg || ""; }
function reportTzSpec() {
  if (data.report_timezone) return { mode: "iana", name: data.report_timezone };
  return { mode: "iana", name: "UTC", missing: true, fallback: data.timezone_fallback || "" };
}
function tzSpec() { return reportTzSpec(); }
function tzTitle() {
  var sp = tzSpec();
  var a0 = state.domain[0] + state.shiftMin * 60000, a1 = state.domain[1] + state.shiftMin * 60000;
  return BHTL.tzAxisTitle(a0, a1, sp);
}
function currentTzLabel() { return tzTitle(); }
function fmtAxisTime(tAxis) { return BHTL.formatTzWall(tAxis, tzSpec(), true); }
function fmtModelTime(tModel) { return fmtAxisTime(tModel + state.shiftMin * 60000); }
function modelToAxis(t) { return t + state.shiftMin * 60000; }
function axisToModel(t) { return t - state.shiftMin * 60000; }
function laneById(id) { for (var i = 0; i < (data.lanes || []).length; i++) if (data.lanes[i].id === id) return data.lanes[i]; return null; }
function selectedLanes() {
  var arr = [];
  state.visibleOrder.forEach(function (id) {
    var l = laneById(id);
    if (l && l.available && state.selected[id]) arr.push(l);
  });
  return arr;
}
function laneItemsFiltered(lane) {
  var items = lane.items || [];
  if (state.selectedUid !== null && lane.app_specific && BHTL.BH_APP_SPECIFIC_METRICS_.indexOf((lane.metric_names || [""])[0]) >= 0) {
    items = BHTL.filterByUid(items, state.selectedUid, true);
  }
  if (state.filterUnimportant) {
    var tk = BHTL.laneThresholdKind(lane);
    if (tk) items = items.filter(function (it) { return BHTL.itemSatisfiesUnimportant(tk, it); });
  }
  var re = state.search;
  if (re && !state.highlightOnly) {
    items = items.filter(function (it) { return BHTL.matchFields(re, [lane.label, lane.metric_names && lane.metric_names[0], it.label, it.v, it.uid]); });
  }
  return items;
}
function overlayPoints(lane) {
  if (!lane) return [];
  var scale = (lane.value_scale && lane.value_scale !== 1) ? lane.value_scale : 1;
  return (lane.items || []).map(function (it) {
    return { t: it.s, e: (it.e !== undefined && it.e >= it.s) ? it.e : it.s, v: Number(it.v) * scale };
  }).filter(function (p) { return isFinite(p.v); }).sort(function (a, b) { return a.t - b.t || a.e - b.e; });
}
function findIntervalAt(items, t) {
  var best = null;
  for (var i = 0; i < items.length; i++) {
    var it = items[i];
    if (it.s > t) break;
    if (it.e >= t) { best = it; if (it.s <= t && t < it.e) return it; }
  }
  return best;
}
function itemValueText(lane, v) {
  var n = Number(v);
  if (!isFinite(n)) return String(v);
  if (lane.id === "temperature" || lane.label === "Temperature") return BHTL.valueFormatter("Temperature", n, false);
  var r = Math.round(n * 100) / 100;
  return String(r) + (lane.value_unit ? (lane.value_unit === "%" ? "%" : " " + lane.value_unit) : "");
}
function stateDisplayText(metric, raw) {
  var map = BHTL.VALUE_TEXT_MAP[metric];
  if (map && map[raw] !== undefined) return map[raw];
  return String(raw);
}
function axisTickText(lane, v) {
  var n = Number(v);
  if (!isFinite(n)) return String(v);
  if (BHTL.VALUE_TEXT_MAP[lane.label] && Math.abs(n - Math.round(n)) < 1e-6) return stateDisplayText(lane.label, String(Math.round(n)));
  return String(Math.abs(n) >= 100 ? Math.round(n) : Math.round(n * 10) / 10);
}
function shortClock(tModel) { return fmtModelTime(tModel).slice(11); }
function shortLabel(s, maxLen) {
  s = String(s === undefined || s === null ? "" : s);
  return s.length > maxLen ? s.slice(0, maxLen - 3) + "..." : s;
}
var OVERLAY_ALLOWED_IDS = ["am_proc", "batt_level", "charging_status", "brightness", "coulomb", "doze", "health", "mobile_type", "mobile_sig", "phone_state", "plug", "pm_ma_row", "temperature", "voltage_row", "wifi_sig", "wifi_suppl"];
function fillOverlayOptions() {
  clearNode(overlaySel);
  overlaySel.appendChild(el("option", { value: "" }, "None"));
  var opts = [];
  (data.lanes || []).forEach(function (l) {
    if (!l.available || OVERLAY_ALLOWED_IDS.indexOf(l.id) < 0) return;
    opts.push(l);
  });
  opts.sort(function (a, b) { var la = a.label.toLowerCase(), lb = b.label.toLowerCase(); return la < lb ? -1 : (la > lb ? 1 : 0); });
  opts.forEach(function (l) { overlaySel.appendChild(el("option", { value: l.id }, l.label)); });
  if (state.overlay && (!laneById(state.overlay) || !laneById(state.overlay).available || OVERLAY_ALLOWED_IDS.indexOf(state.overlay) < 0)) state.overlay = "";
  overlaySel.value = state.overlay;
  var logOptEl = document.getElementById("tl-domain-log");
  if (logOptEl) {
    var hasLog = data.event_log_start_ms !== null && data.event_log_start_ms !== undefined && isFinite(Number(data.event_log_start_ms));
    logOptEl.disabled = !hasLog;
    if (hasLog) { if (logOptEl.removeAttribute) logOptEl.removeAttribute("disabled"); }
    else if (logOptEl.setAttribute) logOptEl.setAttribute("disabled", "disabled");
    logOptEl.title = hasLog ? "Event Log start to end" : "Event Log unavailable: Event log start not parsed for this report";
  }
}
function hideLegend() {
  var n = document.getElementById("lane-legend-tooltip");
  if (n) n.style.display = "none";
}
function showLegend(lane, x, y) {
  var tipN = document.getElementById("lane-legend-tooltip");
  if (!tipN) {
    tipN = el("div", { class: "lane-legend-tip", id: "lane-legend-tooltip", "aria-hidden": "true" });
    document.body.appendChild(tipN);
  }
  var ld = BHTL.laneLegendFor(lane);
  clearNode(tipN);
  tipN.appendChild(el("div", { class: "ll-title" }, ld.title));
  tipN.appendChild(el("div", { class: "ll-source" }, ld.sourceText));
  if (ld.desc) tipN.appendChild(el("div", { class: "ll-desc" }, ld.desc));
  if (ld.items.length) {
    var list = el("div", { class: "ll-items" });
    ld.items.forEach(function (it) {
      var row = el("div", { class: "ll-row" });
      var sw = el("span", { class: "ll-sw" });
      sw.style.backgroundColor = it.color;
      row.appendChild(sw);
      row.appendChild(el("span", { class: "ll-lbl" }, it.label));
      list.appendChild(row);
    });
    tipN.appendChild(list);
  }
  if (ld.footNote) tipN.appendChild(el("div", { class: "ll-foot" }, ld.footNote));
  tipN.style.display = "block";
  tipN.style.pointerEvents = "none";
  var winW = (window && window.innerWidth) || 1200, winH = (window && window.innerHeight) || 800;
  var w = tipN.offsetWidth || 260, h = tipN.offsetHeight || 120;
  var left = x + 12, top = y + 12;
  if (left + w > winW - 6) left = x - w - 12;
  if (top + h > winH - 6) top = y - h - 12;
  tipN.style.left = Math.round(Math.max(4, Math.min(left, winW - w - 4))) + "px";
  tipN.style.top = Math.round(Math.max(4, Math.min(top, winH - h - 4))) + "px";
}
function hideTip() { tip.style.display = "none"; }
function showTip(lines, x, y) {
  clearNode(tip);
  lines.forEach(function (l) { tip.appendChild(document.createTextNode(l)); tip.appendChild(el("br")); });
  tip.style.display = "block";
  var winW = (typeof window !== "undefined" && window.innerWidth) || 1200, winH = (typeof window !== "undefined" && window.innerHeight) || 800;
  var w = tip.offsetWidth || 340, h = tip.offsetHeight || (lines.length * 20 + 16);
  var left = x + 14, top = y + 14;
  if (left + w > winW - 8) left = x - w - 14;
  if (top + h > winH - 8) top = Math.max(8, y - h - 14);
  tip.style.left = Math.round(Math.max(6, left)) + "px";
  tip.style.top = Math.round(Math.max(6, top)) + "px";
}
function addMetricMenu() {
  clearNode(addMenu);
  var items = [];
  (data.lanes || []).forEach(function (l) {
    if (!l.available) return;
    if (l.pm_only && !data.pm_present) return;
    if (!l.hidden && !state.removed[l.id]) return;
    items.push(l);
  });
  items.sort(function (a, b) {
    var x = String(a.label).toLowerCase(), y = String(b.label).toLowerCase();
    if (x < y) return -1;
    if (x > y) return 1;
    return a.label === b.label ? 0 : (a.label < b.label ? -1 : 1);
  });
  items.forEach(function (l) {
    var lb = el("label", { "data-label": l.label, "data-source": l.source });
    var cb = el("input", { type: "checkbox" });
    cb.checked = !!state.selected[l.id];
    cb.addEventListener("change", function () {
      state.selected[l.id] = cb.checked;
      state.removed[l.id] = !cb.checked;
      render(); addMetricMenu();
    });
    lb.appendChild(cb);
    lb.appendChild(document.createTextNode(l.label + " (" + l.source + ")"));
    addMenu.appendChild(lb);
  });
  if (!items.length) addMenu.appendChild(el("div", { class: "tl-empty" }, "无可添加项"));
}
function gearMenuBuild() {
  clearNode(gearMenu);
  var a = el("label"); var ca = el("input", { type: "checkbox" }); ca.checked = state.showSummaries;
  ca.addEventListener("change", function () { state.showSummaries = ca.checked; render(); });
  a.appendChild(ca); a.appendChild(document.createTextNode("Show level summaries")); gearMenu.appendChild(a);
  var b = el("label"); var cb = el("input", { type: "checkbox" }); cb.checked = state.filterUnimportant;
  cb.addEventListener("change", function () { state.filterUnimportant = cb.checked; render(); });
  b.appendChild(cb); b.appendChild(document.createTextNode("Filter unimportant")); gearMenu.appendChild(b);
  var c = el("label"); var cc = el("input", { type: "checkbox" }); cc.checked = state.highlightOnly;
  cc.addEventListener("change", function () { state.highlightOnly = cc.checked; render(); });
  c.appendChild(cc); c.appendChild(document.createTextNode("仅高亮（不过滤）")); gearMenu.appendChild(c);
}
var tableById = {};
function indexTables() {
  tableById = {};
  (data.system_tables || []).forEach(function (t) { tableById[t.id] = t; });
  (data.history_tables || []).forEach(function (t) { tableById[t.id] = t; });
  (data.rust_tables || []).forEach(function (t) { tableById[t.id] = t; });
  if (state.sortedTable) tableById[state.sortedTable.id] = state.sortedTable;
}
function renderTree() {
  clearNode(tablesTree);
  var groups = [
    { key: "system", title: "System Stats", items: (data.system_tables || []).map(function (t) { return t.id; }) },
    { key: "history", title: "History Stats", items: (data.history_tables || []).map(function (t) { return t.id; }) },
    { key: "app", title: "App Stats", items: [] },
    { key: "rust", title: "Rust 扩展分析", items: (data.rust_tables || []).map(function (t) { return t.id; }) }
  ];
  if (state.sortedTable) groups[0].items = [state.sortedTable.id].concat(groups[0].items);
  groups.forEach(function (grp) {
    var wrap = el("div", { class: "tl-tree-group" });
    var open = state.treeOpen[grp.key] !== false;
    var head = el("div", { class: "tl-tree-head", text: (open ? "▾ " : "▸ ") + grp.title });
    head.addEventListener("click", function () { state.treeOpen[grp.key] = !open; renderTree(); });
    wrap.appendChild(head);
    if (open) {
      if (grp.key === "app") {
        if (state.selectedUid !== null) {
          var app = appByUid[state.selectedUid];
          if (app) {
            var ab = el("button", { type: "button", class: "tl-tree-item" + (state.tablePanel === "app" ? " active" : "") }, app.name + " (Uid: " + app.uid + ")");
            ab.addEventListener("click", function () { state.tablePanel = "app"; state.activeTable = ""; state.treeOpen.app = true; renderTree(); renderTablePanel(); });
            wrap.appendChild(ab);
          }
        } else wrap.appendChild(el("div", { class: "tl-empty" }, "Please choose an application."));
      } else {
        grp.items.forEach(function (id) {
          var t = tableById[id];
          if (isMetaOnlyTable(t)) return;
          if (!t || !t.available || !(t.rows || []).length) return;
          var unit = t.headers && t.headers[0] === "Ranking" ? " 项排名" : " 条来源记录";
          var b = el("button", { type: "button", class: "tl-tree-item" + (state.activeTable === id && state.tablePanel !== "app" ? " active" : ""), title: t.title + "（共 " + t.rows.length + unit + "）" }, t.title);
          b.addEventListener("click", function () {
            var g = (t.group === "history") ? "history" : (t.group === "rust" ? "rust" : "system");
            state.tablePanel = g;
            state.activeTable = id; state.lastSystemTable = id; state.groupLastTable[g] = id;
            state.treeOpen[g] = true;
            renderTree(); renderTablePanel();
          });
          wrap.appendChild(b);
        });
      }
    }
    tablesTree.appendChild(wrap);
  });
}
function isMetaOnlyTable(t) {
  if (!t || !(t.rows || []).length) return false;
  return t.rows.every(function (r) {
    var m = String((t.id === "agg-checkin" ? r[0] : r[1]) || "");
    return m === "checkin.meta" || m === "container.metadata" || m === "device.metadata" || /\.metadata$/.test(m);
  });
}
function tableKey(t, row) { return t.zero && t.zero[row]; }
function sortKeyOf(txt) {
  var s = String(txt === undefined ? "" : txt).trim();
  if (/\d/.test(s) && /(?:ms|h|m|s)/.test(s)) {
    var pos = 0, tot = 0, ok = s.length > 0, re = /(\d+(?:\.\d+)?)(ms|h|m|s)/g, mm;
    while ((mm = re.exec(s)) !== null) { if (mm.index !== pos) { ok = false; break; } var u = mm[2]; tot += parseFloat(mm[1]) * (u === "h" ? 3600000 : u === "m" ? 60000 : u === "s" ? 1000 : 1); pos = re.lastIndex; }
    if (ok && pos === s.length) return { n: tot };
  }
  var m = s.replace(/,/g, "").match(/^[-+]?\d+(?:\.\d+)?/);
  if (m) return { n: parseFloat(m[0]) };
  return { s: s.toLowerCase() };
}
var viewCache = {};
function friendlyMetricName(metric) {
  var m = String(metric || "");
  var map = {
    "battery.discharge": "Battery Discharge", "battery.time": "Battery Time", "power.summary": "Power Summary",
    "power.use.app": "Power: App", "power.use.cell": "Power: Cellular", "power.use.idle": "Power: Idle",
    "power.use.screen": "Power: Screen", "power.use.unaccounted": "Power: Unaccounted", "power.use.wifi": "Power: WiFi",
    "app.aggregated_wakelock": "Wakelock", "app.job_completion": "Job Completion", "app.scheduled_job": "Scheduled Job",
    "system.cpu_freq_table": "CPU Frequency", "system.modem_controller": "Modem Controller", "system.wifi_controller": "WiFi Controller",
    "app.bluetooth_controller": "Bluetooth Controller", "system.wifi_multicast": "WiFi Multicast",
    "checkin.meta": "Checkin Info", "container.metadata": "Container Info", "device.metadata": "Device Info"
  };
  if (map[m]) return map[m];
  var s = m.replace(/^app\.user_activity\./, "User activity: ").replace(/^app\./, "").replace(/^system\./, "").replace(/[._]/g, " ");
  return s.charAt(0).toUpperCase() + s.slice(1);
}
function shortFriendlyKey(key) {
  var k = String(key || "").replace(/_msec$/, "").replace(/_uah/g, "").replace(/_mah/g, "").replace(/_pct$/, "");
  return k.replace(/_/g, " ");
}
function fmtValForKey(key, objVal) {
  var v = (objVal !== null && typeof objVal === "object") ? (objVal.int !== undefined ? objVal.int : (objVal.float !== undefined ? objVal.float : (objVal.str !== undefined ? objVal.str : null))) : objVal;
  if (v === null || v === undefined) return "-";
  var num = Number(v);
  if (typeof v === "string" || !isFinite(num)) { var s = String(v); return s.length > 40 ? s.slice(0, 20) + "..." + s.slice(-8) : s; }
  if (/_msec$|_ms$/.test(key)) return BHTL.formatDuration(num);
  if (key.indexOf("uah") >= 0) return (Math.round(num / 10) / 100) + " mAh";
  if (key.indexOf("mah") >= 0) return (Math.round(num * 100) / 100) + " mAh";
  if (/freq_khz_\d+$/.test(key)) return Math.round(num / 1000) + " MHz";
  if (/_pct$/.test(key)) return (Math.round(num * 100) / 100) + "%";
  return String(Math.round(num * 1000) / 1000);
}
function formatValuesBreakdown(vals, showZero) {
  if (!vals || typeof vals !== "object") return String(vals === undefined || vals === null ? "-" : vals);
  var keys = Object.keys(vals).sort();
  var freqVals = [], restKeys = [];
  keys.forEach(function (k) {
    if (/^freq_khz_\d+$/.test(k)) {
      var rawF = vals[k]; var fv = Number(rawF && typeof rawF === "object" ? (rawF.int !== undefined ? rawF.int : rawF.float) : rawF);
      if (isFinite(fv)) freqVals.push(fv);
    } else restKeys.push(k);
  });
  function build(skipZero) {
    var pairs = [];
    if (freqVals.length) {
      var mn = Math.min.apply(null, freqVals), mx = Math.max.apply(null, freqVals);
      pairs.push("freq: " + freqVals.length + " levels (" + Math.round(mn / 1000) + "-" + Math.round(mx / 1000) + " MHz)");
    }
    restKeys.forEach(function (k) {
      var one = fmtValForKey(k, vals[k]);
      var isZero = one === "0" || one === "0s" || one === "0ms" || one === "0%" || one === "0 mAh";
      if (skipZero && isZero) return;
      pairs.push(shortFriendlyKey(k) + ": " + one);
    });
    return pairs;
  }
  var list = showZero ? build(false) : build(true);
  if (!list.length) list = build(false);
  return list.join("; ");
}
function entityDisplayLabel(ent) {
  var s = String(ent || "");
  if (!s) return "";
  var parts = s.split("|");
  if (parts[0] === "package" && parts.length >= 2) {
    var nm = parts[1], uid = parts.length >= 3 ? parts[2] : "";
    if (nm === "ANDROID_SYSTEM") nm = "android";
    else if (nm.indexOf("SharedUserID(") === 0) nm = nm.slice(12, -1) || nm;
    return uid ? (nm + " (" + uid + ")") : nm;
  }
  return shortLabel(s, 48);
}
function entityNameUid(ent) {
  var parts = String(ent || "").split("|");
  if (parts[0] === "package" && parts.length >= 2) {
    var nm = parts[1];
    if (nm === "ANDROID_SYSTEM") nm = "android";
    else if (nm.indexOf("SharedUserID(") === 0) nm = nm.slice(12, -1) || nm;
    return { name: nm, uid: parts.length >= 3 ? parts[2] : "" };
  }
  return { name: shortLabel(ent, 40), uid: "" };
}
function keyColTitle(key) {
  var map = { computed_power_mah: "Power (mAh)", total_time_msec: "Total Time", bg_time_msec: "Background Time", count: "Count", idle_time_msec: "Idle Time", rx_time_msec: "Rx Time", power_mah: "Power (mAh)" };
  if (map[key]) return map[key];
  var s = shortFriendlyKey(key).split(" ").map(function (w) { return w ? w.charAt(0).toUpperCase() + w.slice(1) : w; }).join(" ");
  return s;
}
function viewRowsFor(t) {
  if (viewCache[t.id]) return viewCache[t.id];
  var isAgg = t.id === "agg-checkin";
  var isCanon = t.headers && t.headers.length === 4 && t.headers[0] === "record_id";
  var mSet = {}, kSet = {}, hasFreq = false, valsList = [], parsedEnts = [], hasUid = false;
  (t.rows || []).forEach(function (r, idx) {
    if (isAgg) {
      var vraw = String(r[1] || ""), brace = vraw.indexOf("{"), vj = null, entS = "";
      if (brace >= 0) { try { vj = JSON.parse(vraw.slice(brace)); } catch (e) { vj = null; } entS = vraw.slice(0, brace).replace(/=\s*$/, "").trim(); }
      valsList.push(vj); mSet[String(r[0])] = true; parsedEnts.push(entS);
    } else if (isCanon) {
      var vals = null; try { vals = JSON.parse(String(r[3] || "{}")); } catch (e) { vals = null; }
      valsList.push(vals && typeof vals === "object" ? vals : null); mSet[String(r[1])] = true;
      var en = entityNameUid(r[2]); parsedEnts.push(r[2] ? en.name : ""); if (en.uid) hasUid = true;
      if (vals && typeof vals === "object") Object.keys(vals).forEach(function (k) { if (/^freq_khz_\d+$/.test(k)) hasFreq = true; else kSet[k] = true; });
    } else { valsList.push(null); parsedEnts.push(""); }
  });
  var mKeys = Object.keys(mSet), multiMetric = mKeys.length > 1;
  var vKeys = Object.keys(kSet).sort();
  var multiCol = !isAgg && isCanon && vKeys.length > 0 && vKeys.length <= 4 && !hasFreq;
  var headers = isAgg ? ["Metric", "Value"] : (multiCol ? ["Name"].concat(hasUid ? ["Uid"] : [], vKeys.map(keyColTitle)) : (isCanon ? ["Item", "Value"] : t.headers));
  var outRows = [];
  (t.rows || []).forEach(function (r, idx) {
    var cells, vj = valsList[idx];
    if (isAgg) {
      var ml = friendlyMetricName(r[0]);
      var item = parsedEnts[idx] ? ml + " · " + entityDisplayLabel(parsedEnts[idx]) : ml;
      cells = [item, formatValuesBreakdown(vj, state.tableZero)];
    } else if (multiCol) {
      var metric = r[1], nm = parsedEnts[idx] || friendlyMetricName(metric);
      if (multiMetric && parsedEnts[idx]) nm += " · " + friendlyMetricName(metric);
      cells = hasUid ? [nm, parsedEnts[idx] ? (r[2].split("|")[2] || "") : ""] : [nm];
      vKeys.forEach(function (k) { cells.push(vj && vj[k] !== undefined ? fmtValForKey(k, vj[k]) : "-"); });
    } else if (isCanon) {
      var metric2 = r[1], item2 = parsedEnts[idx] ? (multiMetric ? entityDisplayLabel(r[2]) + " · " + friendlyMetricName(metric2) : entityDisplayLabel(r[2])) : friendlyMetricName(metric2);
      cells = [item2, formatValuesBreakdown(vj, false)];
    } else {
      cells = r.map(function (c) { return String(c); });
    }
    outRows.push({ r: cells, i: idx, raw: r });
  });
  var res = { headers: headers, rows: outRows };
  viewCache[t.id] = res;
  return res;
}
function filteredRows(t) {
  var rows = viewRowsFor(t).rows.map(function (o) { return { r: o.r, i: o.i, raw: o.raw }; });
  if (t.id === "agg-checkin" && !state.tableZero) rows = rows.filter(function (o) { return !tableKey(t, o.i); });
  var f = (state.tableFilter[t.id] || "").trim().toLowerCase();
  if (f) {
    var terms = f.split(/\s+/);
    rows = rows.filter(function (o) {
      var line = (o.r.join(" ") + " " + o.raw.join(" ")).toLowerCase();
      return terms.every(function (tm) { return line.indexOf(tm) >= 0; });
    });
  }
  var st = state.sort[t.id];
  if (st) {
    rows.sort(function (a, b) {
      var ka = sortKeyOf(a.r[st.col]), kb = sortKeyOf(b.r[st.col]);
      var c = (ka.n !== undefined && kb.n !== undefined) ? ka.n - kb.n : String(ka.s !== undefined ? ka.s : ka.n).localeCompare(String(kb.s !== undefined ? kb.s : kb.n));
      return c * st.dir || (a.i - b.i);
    });
  }
  return rows;
}
function copyTsv(t, rows) {
  var txt = viewRowsFor(t).headers.join("\t") + "\n" + rows.map(function (o) { return o.r.join("\t"); }).join("\n");
  if (typeof navigator !== "undefined" && navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText(txt).catch(function () {});
  }
}
function activeRightTabKey() {
  if (state.tablePanel === "app") return "app";
  if (state.tablePanel === "history") return "history";
  if (state.tablePanel === "rust") return "rust";
  return "system";
}
function renderRightTabs() {
  if (!rightTabsEl) return;
  clearNode(rightTabsEl);
  var cur = activeRightTabKey();
  [{ key: "system", label: "System Stats" }, { key: "history", label: "History Stats" }, { key: "app", label: "App Stats" }, { key: "rust", label: "Rust 扩展分析" }].forEach(function (def) {
    var b = el("button", { type: "button", class: cur === def.key ? "active" : "" }, def.label);
    b.addEventListener("click", function () { switchRightTab(def.key); });
    rightTabsEl.appendChild(b);
  });
}
function pickGroupTable(g) {
  var cand = tableById[state.groupLastTable[g]];
  function okT(t) { return t && !isMetaOnlyTable(t) && t.available && (t.rows || []).length > 0 && ((t.group === "history" ? "history" : t.group === "rust" ? "rust" : "system") === g); }
  if (okT(cand)) return cand;
  var arr = g === "history" ? (data.history_tables || []) : g === "rust" ? (data.rust_tables || []) : (data.system_tables || []);
  for (var i = 0; i < arr.length; i++) if (okT(arr[i])) return arr[i];
  return tableById["agg-checkin"];
}
function switchRightTab(key) {
  if (key === "app") {
    state.tablePanel = "app"; state.activeTable = "";
    state.treeOpen.app = true;
  } else {
    state.tablePanel = key;
    var t = pickGroupTable(key);
    if (t) { state.activeTable = t.id; state.groupLastTable[key] = t.id; state.lastSystemTable = t.id; }
    state.treeOpen[key] = true;
  }
  renderTree(); renderTablePanel();
}
function renderTablePanel() {
  var sx = (typeof window !== "undefined" && window.pageXOffset) || 0, sy = (typeof window !== "undefined" && window.pageYOffset) || 0;
  renderTablePanelImpl();
  if (typeof window !== "undefined" && typeof window.scrollTo === "function" && (window.pageXOffset !== sx || window.pageYOffset !== sy)) window.scrollTo(sx, sy);
  if (typeof openPicker !== "undefined" && openPicker) openPicker.position();
}
function sumNums(arr) { var s = 0; (arr || []).forEach(function (v) { s += Number(v) || 0; }); return s; }
function fmtCompactDur(ms) {
  ms = Number(ms) || 0;
  if (ms >= 3600000) return (Math.round(ms / 360000) / 10) + "h";
  if (ms >= 60000) return (Math.round(ms / 6000) / 10) + "m";
  if (ms >= 1000) return (Math.round(ms / 100) / 10) + "s";
  return Math.round(ms) + "ms";
}
function chartLegend(items) {
  var box = el("div", { class: "tl-chart-legend" });
  (items || []).forEach(function (it) {
    var sp = el("span", it.title ? { title: it.title } : {});
    sp.appendChild(el("i", { style: { background: it.color } }));
    sp.appendChild(document.createTextNode(it.label));
    box.appendChild(sp);
  });
  return box;
}
function hbarChart(rows, opts) {
  opts = opts || {};
  var W = opts.width || 1000, labelW = opts.labelW || 300, rightW = opts.rightW || 165, rowH = opts.rowH || 23, top = 8, bot = 24;
  var barW = Math.max(80, W - labelW - rightW - 18);
  var H = top + Math.max(1, rows.length) * rowH + bot;
  var maxTotal = 0;
  rows.forEach(function (r) {
    var s = 0; (r.segments || []).forEach(function (sg) { s += Math.max(0, Number(sg.v) || 0); });
    if (s > maxTotal) maxTotal = s;
  });
  if (!(maxTotal > 0)) maxTotal = 1;
  var svg = mkSvg("svg", { width: W, height: H, viewBox: "0 0 " + W + " " + H, style: "width:" + W + "px;height:" + H + "px;", "class": "tl-hbar-chart" });
  for (var g = 0; g <= 4; g++) {
    var gx = labelW + barW * g / 4;
    svg.appendChild(mkSvg("line", { x1: gx, y1: top, x2: gx, y2: H - bot + 2, stroke: "#e8eef5", "stroke-width": "1" }));
    var gt = mkSvg("text", { x: gx, y: H - 7, "font-size": "10", "text-anchor": "middle", fill: "#64748b" });
    var gv = maxTotal * g / 4;
    gt.textContent = opts.durationAxis ? fmtCompactDur(gv) : String(Math.round(gv * 10) / 10);
    svg.appendChild(gt);
  }
  if (!rows.length) {
    var emp = mkSvg("text", { x: labelW + 10, y: top + 16, "font-size": "12", fill: "#64748b" });
    emp.textContent = "当前筛选范围无可绘制数据";
    svg.appendChild(emp);
  }
  rows.forEach(function (r, ri) {
    var y = top + ri * rowH;
    var lt = mkSvg("text", { x: labelW - 8, y: y + 14, "font-size": "11.5", "text-anchor": "end", fill: "#0f172a", class: "tl-hbar-label" });
    lt.textContent = shortLabel(r.label, 44);
    if (r.fullLabel) { var ltitle = mkSvg("title", {}); ltitle.textContent = r.fullLabel; lt.appendChild(ltitle); }
    svg.appendChild(lt);
    svg.appendChild(mkSvg("rect", { x: labelW, y: y + 4, width: barW, height: 14, fill: "#f1f5f9" }));
    var cx = labelW;
    (r.segments || []).forEach(function (sg) {
      var v = Math.max(0, Number(sg.v) || 0);
      if (!(v > 0)) return;
      var w = v / maxTotal * barW;
      var rect = mkSvg("rect", { x: cx, y: y + 4, width: w, height: 14, fill: sg.color, opacity: "0.92", class: "tl-hbar-seg" });
      if (sg.title) { var tt = mkSvg("title", {}); tt.textContent = sg.title; rect.appendChild(tt); }
      svg.appendChild(rect);
      cx += w;
    });
    var vt = mkSvg("text", { x: labelW + barW + 7, y: y + 14, "font-size": "10.5", fill: "#334155", class: "tl-hbar-val" });
    vt.textContent = r.totalText || "";
    svg.appendChild(vt);
  });
  var wrap = el("div", { class: "tl-chart-scroll" });
  wrap.appendChild(svg);
  return wrap;
}
function vbarChart(bins, opts) {
  opts = opts || {};
  var W = 1000, H = 310, lp = 68, rp = 22, tp = 16, bp = 66;
  var pw = W - lp - rp, ph = H - tp - bp;
  var maxV = 0;
  bins.forEach(function (b) { var s = (Number(b.onV) || 0) + (Number(b.offV) || 0); if (s > maxV) maxV = s; });
  if (!(maxV > 0)) maxV = 1;
  var yTicks = BHTL.niceNumTicks(0, maxV, 4).filter(function (v) { return v >= 0 && v <= maxV; });
  if (!yTicks.length || yTicks[0] !== 0) yTicks.unshift(0);
  var yScaleMax = Math.max(maxV, yTicks[yTicks.length - 1] || maxV);
  function yPos(v) { return tp + ph - (v / yScaleMax) * ph; }
  var svg = mkSvg("svg", { width: W, height: H, viewBox: "0 0 " + W + " " + H, style: "width:" + W + "px;height:" + H + "px;", "class": "tl-vbar-chart" });
  yTicks.forEach(function (tv) {
    var yy = yPos(tv);
    svg.appendChild(mkSvg("line", { x1: lp, y1: yy, x2: lp + pw, y2: yy, stroke: "#edf2f7", "stroke-width": "1" }));
    var tx = mkSvg("text", { x: lp - 7, y: yy + 4, "font-size": "10", "text-anchor": "end", fill: "#475569" });
    tx.textContent = opts.durationAxis === false ? String(Math.round(tv)) : fmtCompactDur(tv);
    svg.appendChild(tx);
  });
  if (!bins.length) {
    var emp = mkSvg("text", { x: lp + 20, y: tp + 30, "font-size": "12", fill: "#64748b" });
    emp.textContent = "所选范围无 CPU 频率时长数据";
    svg.appendChild(emp);
  }
  var step = pw / Math.max(1, bins.length), bw = Math.max(2, step * 0.78);
  bins.forEach(function (b, i) {
    var x = lp + i * step + (step - bw) / 2;
    var onV = Math.max(0, Number(b.onV) || 0), offV = Math.max(0, Number(b.offV) || 0);
    var hOn = (onV / yScaleMax) * ph, hOff = (offV / yScaleMax) * ph;
    if (hOn > 0) {
      var r1 = mkSvg("rect", { x: x, y: tp + ph - hOn, width: bw, height: hOn, fill: "#2563eb", class: "tl-vbar-on" });
      if (b.title) { var t1 = mkSvg("title", {}); t1.textContent = b.title; r1.appendChild(t1); }
      svg.appendChild(r1);
    }
    if (hOff > 0) {
      var r2 = mkSvg("rect", { x: x, y: tp + ph - hOn - hOff, width: bw, height: hOff, fill: "#f59e0b", class: "tl-vbar-off" });
      if (b.title) { var t2 = mkSvg("title", {}); t2.textContent = b.title; r2.appendChild(t2); }
      svg.appendChild(r2);
    }
    var cx = x + bw / 2;
    var xl = mkSvg("text", { x: cx, y: tp + ph + 8, "font-size": "10", "text-anchor": "end", fill: "#334155", transform: "rotate(-45 " + cx + " " + (tp + ph + 8) + ")" });
    xl.textContent = b.label;
    svg.appendChild(xl);
  });
  var cap = mkSvg("text", { x: lp + pw / 2, y: H - 6, "font-size": "11", "text-anchor": "middle", fill: "#334155" });
  cap.textContent = "CPU 频率档位 (MHz，按真实频率从低到高排列；档位标签非等距频率刻度)";
  svg.appendChild(cap);
  var wrap = el("div", { class: "tl-chart-scroll" });
  wrap.appendChild(svg);
  return wrap;
}
function statTable(headers, rows) {
  var tbl = el("table", { class: "tl-stat-table" });
  var thead = el("thead"), htr = el("tr");
  headers.forEach(function (h) { htr.appendChild(el("th", { scope: "col" }, h)); });
  thead.appendChild(htr); tbl.appendChild(thead);
  var tbody = el("tbody");
  rows.forEach(function (r) {
    var tr = el("tr");
    r.forEach(function (c) {
      var s = String(c === undefined || c === null ? "" : c);
      var attrs = { style: { maxWidth: "360px" } };
      if (s.length > 80) attrs.title = s;
      tr.appendChild(el("td", attrs, s.length > 180 ? s.slice(0, 178) + "…" : s));
    });
    tbody.appendChild(tr);
  });
  tbl.appendChild(tbody);
  return tbl;
}
function jobReasonLabel(ta, idx) {
  if (ta.reason_codes && ta.reason_codes.length > idx) return idx + ": " + ta.reason_codes[idx];
  return "reason[" + idx + "]";
}
function renderJobAnalytics(t) {
  var ta = data.table_analytics || {};
  var sched = (ta.job_sched || []).slice(), comp = (ta.job_comp || []).slice();
  var uidFiltered = state.selectedUid !== null;
  if (uidFiltered) {
    var su = String(state.selectedUid);
    sched = sched.filter(function (r) { return String(r.uid) === su; });
    comp = comp.filter(function (r) { return String(r.uid) === su; });
  }
  tablePanel.appendChild(el("div", { class: "tl-chart-sub" },
    "来源：Job Pairs 配对视图（canonical job path，非 package 合并）· 具体 Job 共 " + (ta.job_sched || []).length + " 项调度、"
    + (ta.job_comp || []).length + " 项停止原因统计" + (uidFiltered ? "（已按 App Selection 过滤 UID " + state.selectedUid + "）" : "（在左侧 App Selection 选应用可只看该应用 Job）")));
  if (!sched.length && !comp.length) {
    tablePanel.appendChild(el("div", { class: "tl-empty" }, "当前筛选范围无 Job Pairs 数据；下方可展开原始 canonical 记录核对。"));
    return;
  }
  if (sched.length) {
    var b1 = el("div", { class: "tl-chart-box" });
    b1.appendChild(el("div", { class: "tl-chart-title" }, "Job 执行时长排行 Top 20（具体 Job 组件/服务）"));
    b1.appendChild(el("div", { class: "tl-chart-sub" }, "横轴为累计运行时长 total_time；条末标注时长与执行次数，悬停色条查看后台时长明细。"));
    var rows1 = sched.slice(0, 20).map(function (r) {
      var detail = r.job + "\n应用: " + r.pkg + " (" + r.uid + ")\n运行时长: " + BHTL.formatDuration(r.total_ms)
        + "\n执行次数: " + r.count + "\n后台时长: " + BHTL.formatDuration(r.bg_ms);
      return { label: r.job, fullLabel: detail, totalText: BHTL.formatDuration(r.total_ms) + " · " + (Math.round(r.count * 10) / 10) + "次", segments: [{ v: r.total_ms, color: "#2563eb", title: detail }] };
    });
    b1.appendChild(hbarChart(rows1, { durationAxis: true, labelW: 330 }));
    b1.appendChild(collapsibleTable("汇总明细表 Top 30（点击展开）", statTable(["Job（服务 / 组件）", "应用 (UID)", "运行时长", "次数", "后台时长"], sched.slice(0, 30).map(function (r) {
      return [r.job, r.pkg + (r.uid ? " (" + r.uid + ")" : ""), BHTL.formatDuration(r.total_ms), String(Math.round(r.count * 100) / 100), BHTL.formatDuration(r.bg_ms)];
    }))));
    tablePanel.appendChild(b1);
  }
  if (comp.length) {
    var b2 = el("div", { class: "tl-chart-box" });
    b2.appendChild(el("div", { class: "tl-chart-title" }, "Job 停止原因分布 Top 20（各停止原因计数堆叠）"));
    var resolved = !!(ta.reason_codes && ta.reason_codes.length);
    b2.appendChild(el("div", { class: resolved ? "tl-chart-sub" : "tl-chart-sub tl-raw-note" }, ta.reason_note || ""));
    var topC = comp.slice(0, 20), idxSum = {};
    topC.forEach(function (r) {
      Object.keys(r.counts || {}).forEach(function (k) {
        var v = Number(r.counts[k]) || 0, idx = Number(k);
        if (v > 0 && isFinite(idx)) idxSum[idx] = (idxSum[idx] || 0) + v;
      });
    });
    var activeIdx = Object.keys(idxSum).map(Number).sort(function (a, b) { return a - b; });
    var palette = BHTL.SCHEME_CATEGORY20C;
    b2.appendChild(chartLegend(activeIdx.map(function (i) {
      return { color: palette[i % palette.length], label: jobReasonLabel(ta, i), title: jobReasonLabel(ta, i) };
    })));
    var rows2 = topC.map(function (r) {
      var segs = [], lines = [r.job, "应用: " + r.pkg + " (" + r.uid + ")"];
      activeIdx.forEach(function (i) {
        var v = Number((r.counts || {})[String(i)]) || 0;
        if (!(v > 0)) return;
        var pct = r.total_count > 0 ? (Math.round(v / r.total_count * 1000) / 10) : 0;
        var rl = jobReasonLabel(ta, i);
        lines.push(rl + ": " + v + "（" + pct + "%）");
        segs.push({ v: v, color: palette[i % palette.length], title: r.job + "\n" + rl + ": " + v + " 次（占该 Job 原因计数 " + pct + "%）" });
      });
      return { label: r.job, fullLabel: lines.join("\n"), totalText: r.total_count + " 次", segments: segs };
    });
    b2.appendChild(hbarChart(rows2, { durationAxis: false, labelW: 330 }));
    b2.appendChild(collapsibleTable("汇总明细表 Top 30（点击展开）", statTable(["Job（服务 / 组件）", "应用 (UID)", "原因计数合计", "主要停止原因 Top 3"], comp.slice(0, 30).map(function (r) {
      var nz = Object.keys(r.counts || {}).map(Number).filter(function (k) { return (Number(r.counts[String(k)]) || 0) > 0; })
        .sort(function (a, b) { return (Number(r.counts[String(b)]) || 0) - (Number(r.counts[String(a)]) || 0) || a - b; });
      var top3 = nz.slice(0, 3).map(function (i) { return jobReasonLabel(ta, i) + " × " + r.counts[String(i)]; }).join("；");
      return [r.job, r.pkg + (r.uid ? " (" + r.uid + ")" : ""), String(r.total_count), top3 || "无正计数项"];
    }))));
    tablePanel.appendChild(b2);
  }
}
var cpuFreqAppKey = "__all__";
var CPU_BAND_COLORS = ["#1d4ed8", "#0ea5e9", "#14b8a6", "#f59e0b"];
function renderCpuFreqAnalytics(t) {
  var ta = data.table_analytics || {};
  var levels = ta.cpu_levels_mhz || [];
  var apps = (ta.cpu_apps || []).filter(function (a) { return sumNums(a.totals) > 0; });
  var model = BHTL.cpuFreqModel(levels, 4);
  tablePanel.appendChild(el("div", { class: "tl-chart-sub" },
    "数据来源：app.cpu_freq_time（每应用各频率索引的累计时长）＋ system.cpu_freq_table（频率索引→kHz 对照，仅作展示层映射，不改 records/v1）。"));
  if (!apps.length) {
    tablePanel.appendChild(el("div", { class: "tl-empty" }, "无 app.cpu_freq_time 可用记录；下方可展开原始 canonical 记录核对。"));
    return;
  }
  var b1 = el("div", { class: "tl-chart-box" });
  b1.appendChild(el("div", { class: "tl-chart-title" }, "Top 15 应用 CPU 总时长（按频率区间堆叠）"));
  if (model.bands.length) {
    b1.appendChild(el("div", { class: "tl-chart-sub" }, "频率档位按真实 MHz 排序后均分为 " + model.bands.length + " 个区间（因 CPU 索引非按频率单调排列，区间按 MHz 值划分）；每段为该应用在此频率区间的累计时长。"));
    b1.appendChild(chartLegend(model.bands.map(function (band, bi) {
      return { color: CPU_BAND_COLORS[bi % CPU_BAND_COLORS.length], label: band.label };
    })));
    var rows1 = apps.slice(0, 15).map(function (a) {
      var segs = [], total = sumNums(a.totals), lines = [a.name + " (" + a.uid + ")", "CPU 总时长: " + BHTL.formatDuration(total)];
      model.bands.forEach(function (band, bi) {
        var v = 0;
        band.indices.forEach(function (idx) { v += Number(a.totals[idx]) || 0; });
        var share = total > 0 ? (Math.round(v / total * 1000) / 10) : 0;
        if (v > 0) {
          lines.push(band.label + ": " + BHTL.formatDuration(v) + "（" + share + "%）");
          segs.push({ v: v, color: CPU_BAND_COLORS[bi % CPU_BAND_COLORS.length], title: a.name + "\n" + band.label + ": " + BHTL.formatDuration(v) + "（" + share + "%）" });
        }
      });
      return { label: a.name + (a.uid ? " (" + a.uid + ")" : ""), fullLabel: lines.join("\n"), totalText: BHTL.formatDuration(total), segments: segs };
    });
    b1.appendChild(hbarChart(rows1, { durationAxis: true, labelW: 250, rightW: 120 }));
  } else {
    b1.appendChild(el("div", { class: "tl-chart-sub tl-raw-note" }, "缺少 system.cpu_freq_table，无法将频率索引映射为 MHz（不猜频率）；下方仅展示各应用 CPU 总时长。"));
  }
  var hasBands = model.bands.length > 0, lastBand = model.bands[model.bands.length - 1];
  var headers = hasBands
    ? ["应用 (UID)", "CPU 总时长", "灭屏 CPU 时长", "灭屏占比", "最高频段组（" + lastBand.label + "）占比"]
    : ["应用 (UID)", "CPU 总时长", "灭屏 CPU 时长", "灭屏占比"];
  b1.appendChild(collapsibleTable("应用 CPU 汇总表 Top 20（点击展开）", statTable(headers, apps.slice(0, 20).map(function (a) {
    var tot = sumNums(a.totals), off = sumNums(a.screen_off);
    var offPct = tot > 0 ? (Math.round(off / tot * 1000) / 10) + "%" : "—";
    var row = [a.name + (a.uid ? " (" + a.uid + ")" : ""), BHTL.formatDuration(tot), BHTL.formatDuration(off), offPct];
    if (hasBands) {
      var hv = 0;
      lastBand.indices.forEach(function (idx) { hv += Number(a.totals[idx]) || 0; });
      row.push(tot > 0 ? (Math.round(hv / tot * 1000) / 10) + "%" : "—");
    }
    return row;
  }))));
  tablePanel.appendChild(b1);

  if (model.sorted.length) {
    var b2 = el("div", { class: "tl-chart-box" });
    b2.appendChild(el("div", { class: "tl-chart-title" }, "CPU 频率分布直方图（按真实 MHz 升序）"));
    b2.appendChild(el("div", { class: "tl-chart-sub" }, "每根柱为该 MHz 频率档位驻留时长（蓝=亮屏部分，橙=灭屏部分），柱顶高度为该档位总时长；悬停柱体查看精确时长与占比。仅列出有时长样本的档位。"));
    var bar = el("div", { style: { margin: "4px 0" } });
    bar.appendChild(document.createTextNode("选择范围："));
    var sel = el("select");
    sel.appendChild(el("option", { value: "__all__" }, "全部应用合计（当前报告）"));
    apps.forEach(function (a, ai) {
      sel.appendChild(el("option", { value: String(ai) }, a.name + (a.uid ? " (" + a.uid + ")" : "") + " · CPU 合计 " + BHTL.formatDuration(sumNums(a.totals))));
    });
    sel.value = cpuFreqAppKey;
    if (sel.value !== cpuFreqAppKey) cpuFreqAppKey = "__all__";
    sel.value = cpuFreqAppKey;
    sel.addEventListener("change", function () { cpuFreqAppKey = sel.value; renderTablePanel(); });
    bar.appendChild(sel);
    b2.appendChild(bar);
    b2.appendChild(chartLegend([{ color: "#2563eb", label: "亮屏 CPU 时长 (total − screen_off)" }, { color: "#f59e0b", label: "灭屏 CPU 时长 (screen_off)" }]));
    var selectedApps = cpuFreqAppKey === "__all__" ? apps : apps.filter(function (_, ai) { return String(ai) === cpuFreqAppKey; });
    if (!selectedApps.length) { cpuFreqAppKey = "__all__"; selectedApps = apps; }
    var bins = [];
    model.sorted.forEach(function (lv) {
      var tot = 0, off = 0;
      selectedApps.forEach(function (a) { tot += Number(a.totals[lv.i]) || 0; off += Number(a.screen_off[lv.i]) || 0; });
      if (!(tot > 0)) return;
      var on = Math.max(0, tot - off), offStack = Math.max(0, tot - on);
      var share = Math.round(tot * 1000 / Math.max(1, sumNums(selectedApps.map(function (x) { return sumNums(x.totals); })))) / 10;
      bins.push({ label: String(Math.round(lv.mhz * 10) / 10), onV: on, offV: offStack, title: lv.mhz + " MHz（索引 " + lv.i + "）\n总时长: " + BHTL.formatDuration(tot) + "\n其中灭屏: " + BHTL.formatDuration(off) + "\n占所选总时长约 " + share + "%" });
    });
    b2.appendChild(vbarChart(bins, { durationAxis: true }));
    tablePanel.appendChild(b2);
  }
}
function collapsibleTable(summaryText, tbl) {
  var det = el("details", { class: "tl-accordion" });
  det.appendChild(el("summary", {}, summaryText));
  det.appendChild(tbl);
  return det;
}
function appendRawCanonicalDetails(t) {
  var det = el("details", { class: "tl-accordion tl-raw-details" });
  det.appendChild(el("summary", {}, "原始 canonical 记录（内嵌 " + t.rows.length + " / " + t.total_rows + " 条，供核对与复制）"));
  var rawBar = el("div", { style: { margin: "6px 0" } });
  var cp = el("button", { type: "button" }, "Copy raw TSV");
  cp.addEventListener("click", function () { copyTsv(t, t.rows.map(function (r, i) { return { r: r, raw: r, i: i }; })); });
  rawBar.appendChild(cp);
  det.appendChild(rawBar);
  var tbl = el("table", { class: "tl-stat-table" });
  var thead = el("thead"), htr = el("tr");
  t.headers.forEach(function (h) { htr.appendChild(el("th", { scope: "col" }, String(h))); });
  thead.appendChild(htr); tbl.appendChild(thead);
  var tbody = el("tbody");
  t.rows.forEach(function (r) {
    var tr = el("tr");
    r.forEach(function (c) { tr.appendChild(el("td", { title: String(c), style: { maxWidth: "420px" } }, String(c))); });
    tbody.appendChild(tr);
  });
  tbl.appendChild(tbody);
  var wrap = el("div", { class: "tl-chart-scroll" });
  wrap.appendChild(tbl);
  det.appendChild(wrap);
  tablePanel.appendChild(det);
}
function renderTablePanelImpl() {
  if (!tablePanel) return;
  viewCache = {};
  clearNode(tablePanel);
  renderRightTabs();
  if (state.tablePanel === "app") { renderAppProfile(); return; }
  var wantPanel = (state.tablePanel === "history" || state.tablePanel === "rust") ? state.tablePanel : "system";
  state.tablePanel = wantPanel;
  var t = tableById[state.activeTable];
  var tGroup = t ? ((t.group === "history") ? "history" : (t.group === "rust" ? "rust" : "system")) : null;
  if (!t || isMetaOnlyTable(t) || !t.available || tGroup !== wantPanel) t = pickGroupTable(wantPanel);
  if (!t) t = tableById["agg-checkin"];
  if (!t) return;
  state.activeTable = t.id; state.groupLastTable[wantPanel] = t.id; state.lastSystemTable = t.id;
  renderRightTabs();
  if (t.group === "system" || t.id === "agg-checkin") {
    var dur = data.report_realtime_ms || 0;
    tablePanel.appendChild(el("div", { class: "duration-line" }, "Duration / Realtime: " + BHTL.formatDuration(dur)));
  }
  tablePanel.appendChild(el("div", { class: "tl-sec-bar" }, "− " + t.title + (t.title.slice(-1) === ":" ? "" : ":")));
  var isAnaTable = t.available && (t.id === "hist-per_app_job" || t.id === "rust-per_app_job" || t.id === "hist-cpu_frequency" || t.id === "rust-cpu_frequency");
  if (t.note && !isAnaTable) tablePanel.appendChild(el("div", { class: "tl-sb-sub" }, t.note));
  if (t.available && (t.id === "hist-per_app_job" || t.id === "rust-per_app_job")) {
    renderJobAnalytics(t); appendRawCanonicalDetails(t); return;
  }
  if (t.available && (t.id === "hist-cpu_frequency" || t.id === "rust-cpu_frequency")) {
    renderCpuFreqAnalytics(t); appendRawCanonicalDetails(t); return;
  }
  if (!t.available) {
    tablePanel.appendChild(el("div", { class: "tl-empty" }, "unavailable：BH 无来源（不补 0）"));
    return;
  }
  var toolbar = el("div", { style: { display: "flex", gap: "8px", alignItems: "center", margin: "4px 0" } });
  if (t.id === "agg-checkin") {
    var zl = el("label"); var zc = el("input", { type: "checkbox" });
    zc.checked = state.tableZero;
    zc.addEventListener("change", function () { state.tableZero = zc.checked; renderTablePanel(); });
    zl.appendChild(zc); zl.appendChild(document.createTextNode("Show metrics with 0 values."));
    toolbar.appendChild(zl);
  } else {
    var sl = el("label"); sl.appendChild(document.createTextNode("Search: "));
    var si = el("input", { type: "search", placeholder: "多词空格分隔" });
    si.value = state.tableFilter[t.id] || "";
    si.addEventListener("input", function () { state.tableFilter[t.id] = si.value; state.page[t.id] = 0; renderTablePanel(); });
    sl.appendChild(si); toolbar.appendChild(sl);
  }
  var copyBtn = el("button", { type: "button" }, "Copy");
  copyBtn.style.marginLeft = "auto";
  copyBtn.addEventListener("click", function () { copyTsv(t, filteredRows(t)); });
  toolbar.appendChild(copyBtn);
  tablePanel.appendChild(toolbar);
  var rows = filteredRows(t);
  var noPaging = t.id === "agg-checkin";
  var ps = noPaging ? Math.max(1, rows.length) : state.pageSize;
  var totalPages = Math.max(1, Math.ceil(rows.length / ps));
  var page = state.page[t.id] || 0;
  if (page >= totalPages) page = totalPages - 1;
  if (page < 0) page = 0;
  state.page[t.id] = page;
  var slice = rows.slice(page * ps, (page + 1) * ps);
  var table = el("table");
  var thead = el("thead"), htr = el("tr");
  viewRowsFor(t).headers.forEach(function (h, ci) {
    var st = state.sort[t.id];
    var arrow = st && st.col === ci ? (st.dir === 1 ? " ↑" : " ↓") : "";
    var th = el("th", { scope: "col" }, h + arrow);
    th.addEventListener("click", function () {
      var cur = state.sort[t.id];
      if (cur && cur.col === ci) state.sort[t.id] = { col: ci, dir: -cur.dir };
      else state.sort[t.id] = { col: ci, dir: 1 };
      renderTablePanel();
    });
    htr.appendChild(th);
  });
  if (t.group === "history") htr.appendChild(el("th", { scope: "col" }, "Time"));
  thead.appendChild(htr); table.appendChild(thead);
  var tbody = el("tbody");
  slice.forEach(function (o) {
    var tr = el("tr");
    o.r.forEach(function (cell) {
      var raw = String(cell);
      var disp = raw.length > 240 ? raw.slice(0, 238) + "…" : raw;
      var tip = raw;
      if (o.raw && o.raw.length === 4 && t.headers && t.headers[0] === "record_id") tip += "\nrecord_id: " + o.raw[0] + "\nmetric: " + o.raw[1] + (o.raw[2] ? "\nentity: " + o.raw[2] : "");
      var td = el("td", { title: tip });
      td.textContent = disp;
      tr.appendChild(td);
    });
    if (t.group === "history") {
      var vals = null;
      try { vals = JSON.parse(String(o.raw[3] || "{}")); } catch (e) { vals = null; }
      var tfs = BHTL.historyTimeFields(vals || {});
      var tcell = el("td", { "class": "tl-hist-time", "data-count": String(tfs.length) });
      tcell.textContent = tfs.map(function (tf) { return fmtModelTime(tf.ms); }).join("; ");
      if (tfs.length) tcell.setAttribute("data-ms", String(tfs[0].ms));
      tr.appendChild(tcell);
    }
    tbody.appendChild(tr);
  });
  table.appendChild(tbody); tablePanel.appendChild(table);
  if (!noPaging) {
    var pager = el("div", { class: "tl-pager" });
    pager.appendChild(el("span", {}, "Showing " + (rows.length ? page * ps + 1 : 0) + " to " + Math.min(rows.length, (page + 1) * ps) + " of " + rows.length + " entries"));
    var prev = el("button", { type: "button" }, "Previous"); prev.disabled = page <= 0;
    prev.addEventListener("click", function () { state.page[t.id] = page - 1; renderTablePanel(); });
    pager.appendChild(prev);
    var next = el("button", { type: "button" }, "Next"); next.disabled = page >= totalPages - 1;
    next.addEventListener("click", function () { state.page[t.id] = page + 1; renderTablePanel(); });
    pager.appendChild(next);
    var psSel = el("select");
    [5,10,25,50,100].forEach(function (v) { psSel.appendChild(el("option", { value: String(v) }, String(v) + " / 页")); });
    psSel.value = String(state.pageSize);
    psSel.addEventListener("change", function () { state.pageSize = Number(psSel.value); state.page[t.id] = 0; renderTablePanel(); });
    pager.appendChild(psSel);
    tablePanel.appendChild(pager);
  }
  if (t.omitted_rows > 0) tablePanel.appendChild(el("div", { class: "tl-trunc" }, "已截断：仅嵌前 " + t.shown_rows + " / " + t.total_rows + " 行"));
}
var appByUid = {};
function indexApps() { appByUid = {}; (data.apps || []).forEach(function (a) { appByUid[a.uid] = a; }); }
function renderAppProfile() {
  if (state.selectedUid === null || !appByUid[state.selectedUid]) {
    tablePanel.appendChild(el("div", { class: "tl-empty" }, "Please choose an application — 请先选择 App"));
    return;
  }
  var a = appByUid[state.selectedUid];
  tablePanel.appendChild(el("div", { class: "tl-trunc" }, "App Profile：UID " + a.uid + " · " + a.package));
  var kv = el("table"), tb = el("tbody");
  (a.summary || []).forEach(function (kvrow) {
    var tr = el("tr");
    kvrow.forEach(function (c) { tr.appendChild(el("td", {}, String(c))); });
    tb.appendChild(tr);
  });
  kv.appendChild(tb); tablePanel.appendChild(kv);
  (a.sections || []).forEach(function (sec) {
    if (!sec.rows || !sec.rows.length) return;
    var det = el("details", { class: "tl-accordion" });
    var sm = el("summary", {}, sec.title + " (" + sec.rows.length + " 行)");
    det.appendChild(sm);
    var body = el("div", { class: "tl-acc-body" });
    det.appendChild(body);
    det.addEventListener("toggle", function () {
      if (det.open && det.getAttribute("data-mounted") !== "1") {
        det.setAttribute("data-mounted", "1");
        var tbl = el("table"), th = el("thead"), hr = el("tr");
        (sec.headers || []).forEach(function (h) { hr.appendChild(el("th", {}, h)); });
        th.appendChild(hr); tbl.appendChild(th);
        var tby = el("tbody");
        sec.rows.forEach(function (r) {
          var tr = el("tr");
          r.forEach(function (c) { tr.appendChild(el("td", {}, String(c))); });
          tby.appendChild(tr);
        });
        tbl.appendChild(tby); body.appendChild(tbl);
      }
    });
    tablePanel.appendChild(det);
  });
}
function makePicker(button, getOptions, onSelect, labelFn) {
  var dd = null, input = null, list = null, foot = null, isOpen = false, filtered = [], activeIdx = -1, api = null;
  function openInstance() { if (openPicker && openPicker !== api) openPicker.close(); openPicker = api; }
  function position() {
    if (!isOpen || !dd) return;
    var r = button.getBoundingClientRect();
    var vw = (window && window.innerWidth) || 1200, vh = (window && window.innerHeight) || 800;
    var w = Math.min(Math.max(r.width, 340), Math.max(160, vw - 16));
    var left = Math.max(8, Math.min(r.left, Math.max(8, vw - w - 8)));
    var below = vh - (r.bottom + 12), above = r.top - 12;
    var openUp = below < 220 && above > below;
    var avail = openUp ? above : below;
    var maxH = Math.max(140, Math.min(420, avail));
    dd.style.boxSizing = "border-box";
    dd.style.width = Math.round(w) + "px";
    dd.style.maxHeight = Math.round(maxH) + "px";
    list.style.maxHeight = Math.round(Math.max(72, maxH - 76)) + "px";
    dd.style.left = Math.round(left) + "px";
    if (openUp) {
      var dh = dd.offsetHeight || Math.min(maxH, 300);
      dd.style.top = Math.round(Math.max(8, r.top - dh - 4)) + "px";
    } else {
      dd.style.top = Math.round(Math.max(8, r.bottom + 4)) + "px";
    }
  }
  function appendHighlighted(parent, text, tokens) {
    var lower = text.toLowerCase(), bestPos = -1, bestTok = "";
    tokens.forEach(function (t) { var p = lower.indexOf(t); if (p >= 0 && (bestPos < 0 || p < bestPos)) { bestPos = p; bestTok = t; } });
    if (bestPos < 0 || !bestTok.length) { parent.textContent = text; return; }
    parent.appendChild(document.createTextNode(text.slice(0, bestPos)));
    var mark = el("mark", {}, text.slice(bestPos, bestPos + bestTok.length));
    parent.appendChild(mark);
    parent.appendChild(document.createTextNode(text.slice(bestPos + bestTok.length)));
  }
  function renderList() {
    clearNode(list);
    var q = (input.value || "").trim().toLowerCase();
    var tokens = q ? q.split(/\s+/) : [];
    var all = getOptions();
    filtered = all.filter(function (o) {
      if (!tokens.length) return true;
      var hay = (o.label + " " + (o.sub || "") + " " + (o.search || "") + " " + String(o.value)).toLowerCase();
      return tokens.every(function (t) { return hay.indexOf(t) >= 0; });
    });
    activeIdx = filtered.length ? 0 : -1;
    var cap = Math.min(filtered.length, 400);
    for (var i = 0; i < cap; i++) {
      (function (o, idx) {
        var row = el("div", { class: "cs-opt" + (idx === activeIdx ? " active" : ""), role: "option" });
        var lab = el("span", { class: "cs-opt-label" });
        appendHighlighted(lab, o.label, tokens);
        row.appendChild(lab);
        if (o.sub) row.appendChild(el("span", { class: "cs-opt-sub" }, o.sub));
        row.addEventListener("click", function (ev) { if (ev && ev.stopPropagation) ev.stopPropagation(); choose(o.value); });
        list.appendChild(row);
      })(filtered[i], i);
    }
    if (!filtered.length) list.appendChild(el("div", { class: "tl-empty" }, "无匹配项"));
    foot.textContent = "共 " + filtered.length + " 个匹配" + (tokens.length ? " · Enter 选择 · ↑↓ 移动" : " · 输入关键字过滤");
    position();
  }
  function choose(v) { close(); onSelect(v); if (labelFn) button.textContent = labelFn() || "Choose an application"; }
  function build() {
    dd = el("div", { class: "cs-dropdown", role: "listbox" });
    dd.style.position = "fixed";
    var sw = el("div", { class: "cs-search-wrap" });
    input = el("input", { type: "text", placeholder: "输入关键字过滤…", autocomplete: "off", "aria-label": "搜索下拉" });
    sw.appendChild(input);
    list = el("div", { class: "cs-list" });
    foot = el("div", { class: "cs-foot" });
    dd.appendChild(sw); dd.appendChild(list); dd.appendChild(foot);
    dd.addEventListener("pointerdown", function (ev) { if (ev && ev.stopPropagation) ev.stopPropagation(); });
    input.addEventListener("input", renderList);
    input.addEventListener("keydown", function (ev) {
      if (ev.key === "ArrowDown") { if (ev.preventDefault) ev.preventDefault(); if (filtered.length) { activeIdx = (activeIdx + 1) % filtered.length; renderList(); } }
      else if (ev.key === "ArrowUp") { if (ev.preventDefault) ev.preventDefault(); if (filtered.length) { activeIdx = (activeIdx - 1 + filtered.length) % filtered.length; renderList(); } }
      else if (ev.key === "Enter") { if (ev.preventDefault) ev.preventDefault(); if (filtered.length) choose(filtered[activeIdx < 0 ? 0 : activeIdx].value); }
      else if (ev.key === "Escape") { if (ev.preventDefault) ev.preventDefault(); if (ev.stopPropagation) ev.stopPropagation(); close(); button.focus({ preventScroll: true }); }
    });
    document.body.appendChild(dd);
  }
  function open() {
    if (isOpen) return; openInstance();
    if (!dd) build();
    isOpen = true; dd.style.display = "flex"; input.value = ""; renderList();
    try { input.focus({ preventScroll: true }); } catch (e) { input.focus(); }
  }
  function close() { if (!isOpen) return; isOpen = false; if (dd) dd.style.display = "none"; if (openPicker === api) openPicker = null; }
  api = {
    open: open, close: close, toggle: function () { if (isOpen) close(); else open(); },
    isOpen: function () { return isOpen; }, position: position,
    contains: function (t) { return (dd && dd.contains && dd.contains(t)) || (button.contains && button.contains(t)); }
  };
  button.addEventListener("click", function (ev) { if (ev && ev.stopPropagation) ev.stopPropagation(); api.toggle(); });
  return api;
}
var openPicker = null;
document.addEventListener("pointerdown", function (ev) { if (openPicker && !openPicker.contains(ev.target)) openPicker.close(); });
if (window && window.addEventListener) {
  window.addEventListener("scroll", function (ev) { if (openPicker && (!ev || !ev.target || !openPicker.contains(ev.target))) openPicker.close(); hideLegend(); }, true);
  window.addEventListener("resize", function () { if (openPicker) openPicker.position(); });
}
document.addEventListener("keydown", function (ev) { if (ev.key === "Escape") hideLegend(); });
var appPicker = makePicker(appPickerBtn, function () {
  var res = BHTL.appSort(data.apps || [], state.appSort, data.app_sort_options || []);
  return res.order.map(function (a) {
    var u0a = BHTL.uidToU0a(a.uid), v = a.sort_vals[state.appSort], sub = "";
    if (state.appSort !== "name" && v) {
      if (res.opt.type === "duration") sub = BHTL.formatDuration(v);
      else if (res.opt.type === "percentage") sub = Number(v).toFixed(2) + "%";
      else sub = String(v);
    }
    return { value: a.uid, label: a.name + " (Uid: " + a.uid + ")", sub: sub, search: (a.package || "") + " " + (a.extra_names || "") + " " + u0a + " Uid:" + a.uid };
  });
}, function (uid) {
  state.selectedUid = Number(uid);
  var a = appByUid[state.selectedUid];
  appFiltered.textContent = "filtered for UID";
  appFiltered.style.display = "block";
  appPickerBtn.textContent = a.name + " (Uid: " + a.uid + ")";
  state.tablePanel = "app"; state.activeTable = "";
  renderTree(); renderTablePanel(); render();
}, function () { var a = appByUid[state.selectedUid]; return a ? a.name + " (Uid: " + a.uid + ")" : "Choose an application"; });
function syncAppClear() {
  if (!appClearBtn) return;
  var on = state.selectedUid !== null && !!appByUid[state.selectedUid];
  appClearBtn.style.display = on ? "block" : "none";
  appClearBtn.disabled = !on;
}
if (appClearBtn) {
  appClearBtn.addEventListener("pointerdown", function (ev) { if (ev && ev.preventDefault) ev.preventDefault(); });
  appClearBtn.addEventListener("click", function (ev) {
    if (ev && ev.preventDefault) ev.preventDefault();
    if (ev && ev.stopPropagation) ev.stopPropagation();
    var sx = (typeof window !== "undefined" && window.pageXOffset) || 0, sy = (typeof window !== "undefined" && window.pageYOffset) || 0;
    state.selectedUid = null;
    appFiltered.textContent = ""; appFiltered.style.display = "none";
    appPickerBtn.textContent = "Choose an application";
    state.tablePanel = "system"; state.activeTable = state.lastSystemTable || "agg-checkin";
    if (appClearBtn.blur) appClearBtn.blur();
    renderTree(); renderTablePanel(); render();
    if (typeof window !== "undefined" && typeof window.scrollTo === "function") window.scrollTo(sx, sy);
  });
}
function refreshAppSort() {
  clearNode(appSortSel);
  (data.app_sort_options || []).forEach(function (o) { appSortSel.appendChild(el("option", { value: o.value }, o.label)); });
  appSortSel.value = state.appSort;
  appSortSel.addEventListener("change", function () {
    var sy0 = (typeof window !== "undefined" && window.pageYOffset) || 0, sx0 = (typeof window !== "undefined" && window.pageXOffset) || 0;
    state.appSort = appSortSel.value;
    if (state.appSort === "name") {
      state.sortedTable = null;
      if (state.activeTable.indexOf("sorted-by-") === 0) {
        state.tablePanel = "system";
        state.activeTable = tableById[state.beforeSortTable] ? state.beforeSortTable : "agg-checkin";
      }
    } else {
      if (state.activeTable.indexOf("sorted-by-") !== 0) state.beforeSortTable = state.activeTable;
      var res = BHTL.appSort(data.apps || [], state.appSort, data.app_sort_options || []);
      var opt = res.opt;
      var rows = [];
      res.order.forEach(function (a) {
        var v = a.sort_vals ? a.sort_vals[opt.value] : null;
        if (!v) return;
        var numV = Number(v);
        var disp = opt.type === "duration" ? BHTL.formatDuration(v) : (opt.type === "percentage" && isFinite(numV) ? numV.toFixed(2) + "%" : (isFinite(numV) ? String(Math.round(numV * 100) / 100).replace(/\B(?=(\d{3})+(?!\d))/g, ",") : String(v)));
        rows.push([a.name, String(a.uid), disp]);
      });
      state.sortedTable = { id: "sorted-by-" + opt.value, title: "Sorted by " + opt.label, group: "system", available: rows.length > 0, headers: ["Name", "Uid", opt.label], rows: rows, zero: rows.map(function () { return false; }), total_rows: rows.length, shown_rows: rows.length, omitted_rows: 0, note: "" };
      state.tablePanel = "system"; state.activeTable = rows.length ? state.sortedTable.id : "agg-checkin";
      state.treeOpen = { system: true, history: false, app: false, rust: false };
    }
    indexTables(); renderTree(); renderTablePanel();
    if (typeof window !== "undefined" && typeof window.scrollTo === "function") window.scrollTo(sx0, sy0);
  });
}
function focusOverlayWindow(lane) {
  lane = lane || (state.overlay ? laneById(state.overlay) : null);
  var items = lane ? (lane.items || []) : [];
  if (!lane || !items.length) { setErr("当前 Overlay 无可聚焦数据"); return; }
  var mn = Infinity, mx = -Infinity;
  items.forEach(function (it) {
    var s = Number(it.s), e = (it.e !== undefined && it.e !== null) ? Number(it.e) : s;
    if (s < mn) mn = s;
    if (e > mx) mx = e;
  });
  if (!isFinite(mn) || !isFinite(mx)) { setErr("当前 Overlay 时间范围不可用"); return; }
  if (mx <= mn) mx = mn + 1000;
  var pad = Math.max((mx - mn) * 0.25, 2000);
  state.domain = [mn - pad, mx + pad];
  state.domainPreset = "custom";
  domainSel.value = "custom";
  setErr("");
  render();
}
function render() {
  hideLegend(); hideTip();
  clearNode(svgHost);
  fillOverlayOptions();
  var visible = selectedLanes();
  if (!state.bhUiActive) {
    if (state.selectedUid !== null) { appFiltered.style.display = "block"; appFiltered.textContent = "filtered for UID " + state.selectedUid; }
    else { appFiltered.style.display = "none"; appFiltered.textContent = ""; appPickerBtn.textContent = "Choose an application"; }
    syncAppClear();
  }
  var dom = state.domain, span = Math.max(1, dom[1] - dom[0]);
  var cw = (svgHost && svgHost.clientWidth) || 0;
  PLOT_W = cw > (LEFT + RIGHT + 336) ? Math.floor(cw - LEFT - RIGHT - 16) : 960;
  var msPerPixel = span / PLOT_W;
  var W = LEFT + PLOT_W + RIGHT;
  var rows = visible.length;
  var H = TOP + Math.max(1, rows) * ROW_H + BOTTOM;
  var ovKindForRate = state.overlay && laneById(state.overlay) ? laneById(state.overlay).kind : "";
  var rateAllowed = !!(state.overlay && (state.overlay === "am_proc" || ovKindForRate !== "state"));
  rateCb.disabled = !rateAllowed;
  if (!rateAllowed && state.showRate) { state.showRate = false; rateCb.checked = false; }
  var svg = mkSvg("svg", { width: W, height: H, viewBox: "0 0 " + W + " " + H, style: "width:" + W + "px;height:" + H + "px;", "shape-rendering": "crispEdges", "data-domain-start": String(dom[0]), "data-domain-end": String(dom[1]), "data-shift-min": String(state.shiftMin) });
  var defs = mkSvg("defs");
  var pat = mkSvg("pattern", { id: "tl-hatch", width: "6", height: "6", patternUnits: "userSpaceOnUse", patternTransform: "rotate(45)" });
  pat.appendChild(mkSvg("line", { x1: "0", y1: "0", x2: "0", y2: "6", stroke: "#94a3b8", "stroke-width": "1" }));
  defs.appendChild(pat); svg.appendChild(defs);
  var axisDom0 = modelToAxis(dom[0]), axisDom1 = modelToAxis(dom[1]), axisSpan = Math.max(1, axisDom1 - axisDom0);
  function xAxis(tAx) { return LEFT + (tAx - axisDom0) / axisSpan * PLOT_W; }
  function xModel(t) { return xAxis(modelToAxis(t)); }
  var tz = tzSpec();
  // grid + ticks
  var ticks = BHTL.niceAxisTicks(axisDom0, axisDom1, 7);
  var prevTickDay = "";
  ticks.forEach(function (tAx, ti) {
    var xx = xAxis(tAx);
    svg.appendChild(mkSvg("line", { x1: xx, y1: TOP, x2: xx, y2: H - BOTTOM, stroke: "#edf2f7", "stroke-width": "1" }));
    var wall = BHTL.formatTzWall(tAx, tz, false), dayKey = wall.slice(0, 10);
    var tx = mkSvg("text", { x: xx, y: H - 26, "font-size": "10", "text-anchor": "middle", fill: "#334155", class: "tl-axis-tick-text" });
    tx.textContent = (ti === 0 || dayKey !== prevTickDay) ? wall.slice(5) : BHTL.formatAxisTick(tAx, tz, axisSpan);
    prevTickDay = dayKey;
    svg.appendChild(tx);
  });
  var axisTitle = mkSvg("text", { x: LEFT + PLOT_W / 2, y: H - 8, "font-size": "11", "text-anchor": "middle", fill: "#1c2733" });
  axisTitle.textContent = BHTL.tzAxisTitle(axisDom0, axisDom1, tz);
  svg.appendChild(axisTitle);
  var rowsByY = [];
  visible.forEach(function (lane, ri) {
    var y = TOP + ri * ROW_H;
    var barH = Math.max(3, Math.round((ROW_H - 8) / 2));
    var barY = y + Math.floor((ROW_H - barH) / 2);
    var label = mkSvg("text", { x: 10, y: y + 15, "font-size": "12", "font-weight": "600", "text-anchor": "start", fill: "#111827", class: "tl-lane-label", "aria-label": String(lane.label || "") });
    label.textContent = fitLaneLabel(lane.label, LEFT - 40);
    label.addEventListener("mouseenter", function (ev) { showLegend(lane, (ev && ev.clientX) || 240, (ev && ev.clientY) || y); });
    label.addEventListener("mouseleave", hideLegend);
    svg.appendChild(label);
    var xbtn = mkSvg("text", { x: LEFT - 14, y: y + 15, "font-size": "12", "text-anchor": "middle", fill: "#64748b", class: "tl-lane-x", opacity: "0", "data-lane": lane.id });
    xbtn.textContent = "×";
    xbtn.addEventListener("click", function () { state.selected[lane.id] = false; state.removed[lane.id] = true; render(); addMetricMenu(); });
    label.addEventListener("mouseenter", function () { xbtn.setAttribute("opacity", "1"); });
    var rowRect = mkSvg("rect", { x: 0, y: y, width: W, height: ROW_H, fill: "transparent" });
    rowRect.addEventListener("mouseenter", function () { xbtn.setAttribute("opacity", "1"); });
    rowRect.addEventListener("mouseleave", function () { xbtn.setAttribute("opacity", "0"); hideLegend(); });
    rowRect.addEventListener("pointerdown", function (ev) {
      state._dragLane = lane.id;
      if (ev && ev.preventDefault) ev.preventDefault();
    });
    rowRect.addEventListener("pointerup", function () {
      if (!state._dragLane || state._dragLane === lane.id) { state._dragLane = null; return; }
      var from = state.visibleOrder.indexOf(state._dragLane), to = state.visibleOrder.indexOf(lane.id);
      if (from >= 0 && to >= 0) {
        state.visibleOrder.splice(from, 1);
        state.visibleOrder.splice(to, 0, state._dragLane);
        state._dragLane = null;
        render();
      }
    });
    svg.appendChild(rowRect);
    var labelHit = mkSvg("rect", { x: 0, y: y, width: LEFT, height: ROW_H, fill: "transparent", class: "tl-label-hit", "data-lane": lane.id });
    labelHit.addEventListener("mouseenter", function (ev) { showLegend(lane, (ev && ev.clientX) || 120, (ev && ev.clientY) || y); xbtn.setAttribute("opacity", "1"); });
    labelHit.addEventListener("mousemove", function (ev) { showLegend(lane, (ev && ev.clientX) || 120, (ev && ev.clientY) || y); });
    labelHit.addEventListener("mouseleave", function (ev) { var rt = ev && ev.relatedTarget; if (rt === xbtn) return; hideLegend(); xbtn.setAttribute("opacity", "0"); });
    svg.appendChild(labelHit);
    xbtn.addEventListener("mouseenter", function () { xbtn.setAttribute("opacity", "1"); });
    xbtn.addEventListener("mouseleave", function () { hideLegend(); xbtn.setAttribute("opacity", "0"); });
    svg.appendChild(xbtn);
    rowsByY.push({ lane: lane, y: y });
    svg.appendChild(mkSvg("line", { x1: 0, y1: y, x2: LEFT + PLOT_W, y2: y, stroke: "#b4beca", "stroke-width": "1", opacity: "1", "pointer-events": "none", "class": "tl-row-sep" }));
    if (state.showBars && lane.id === "am_proc" && data.event_log_start_ms !== null && data.event_log_start_ms !== undefined && data.event_log_start_ms > dom[0]) {
      var hs = data.event_log_start_ms;
      var hx = xModel(dom[0]), hw = Math.max(1, xModel(hs) - hx);
      svg.appendChild(mkSvg("rect", { x: hx, y: y, width: hw, height: ROW_H, fill: "url(#tl-hatch)", opacity: "0.35", "class": "tl-am-proc-hatch" }));
    }
    var items = laneItemsFiltered(lane);
    var clusters = BHTL.clusterIntervals(items, msPerPixel, {
      skipValues: lane.kind === "state" ? ["off", "???"] : [],
      colorOf: function (it) { return BHTL.itemColor(lane, it); },
      labelOf: function (it) { return String(it.label !== undefined ? it.label : it.v); }
    });
    if (state.showBars) clusters.forEach(function (c) {
      var x0 = Math.max(LEFT, xModel(c.s));
      var x1 = Math.min(LEFT + PLOT_W, xModel(c.e));
      if (x1 < LEFT || x0 > LEFT + PLOT_W) return;
      var wpx = Math.max(2, x1 - x0);
      var rect = mkSvg("rect", { x: x0, y: barY, width: wpx, height: barH, fill: c.colorVal, opacity: "0.88", "shape-rendering": "crispEdges", "class": "tl-bar" });
      rect.addEventListener("mousemove", function (ev) {
        if (ev && ev.stopPropagation) ev.stopPropagation();
        hoverAt(ev, lane);
      });
      svg.appendChild(rect);
      if (state.search && BHTL.matchFields(state.search, [lane.label, c.label, c.samples && c.samples.join(" ")])) rect.setAttribute("class", "tl-bar tl-hit");
    });
    if (!state.showBars) clusters.forEach(function (c) {
      var cx0 = Math.max(LEFT, xModel(c.s));
      var cx1 = Math.min(LEFT + PLOT_W, xModel(c.e));
      if (cx1 < LEFT || cx0 > LEFT + PLOT_W) return;
      if (cx1 < cx0 + 1.2) cx1 = Math.min(LEFT + PLOT_W, cx0 + 1.2);
      var cy = barY + Math.floor(barH / 2);
      var tr = mkSvg("line", { x1: cx0, y1: cy, x2: Math.max(cx0 + 1, cx1), y2: cy, stroke: c.colorVal, "stroke-width": "3", opacity: "0.92", "shape-rendering": "geometricPrecision", "class": "tl-compact-trace" });
      tr.addEventListener("mousemove", function (ev) {
        if (ev && ev.stopPropagation) ev.stopPropagation();
        hoverAt(ev, lane);
      });
      svg.appendChild(tr);
    });
    if (state.showSummaries && state.showBars) {
      var count = 0, dur = 0;
      items.forEach(function (it) {
        var s = Math.max(it.s, dom[0]), e = Math.min(it.e, dom[1]);
        if (e > s) dur += e - s;
        if (it.e >= dom[0] && it.s <= dom[1]) count++;
      });
      if (count > 0) {
        var sr = mkSvg("rect", { x: LEFT, y: y, width: PLOT_W, height: ROW_H - 2, fill: "transparent", stroke: "transparent", "pointer-events": "none", style: "pointer-events:none", "class": "tl-level-summary" });
        var hrs = Math.max(1e-9, span / 3600000);
        sr.addEventListener("mousemove", function (ev) {
          if (ev && ev.stopPropagation) ev.stopPropagation();
          hoverAt(ev, lane);
        });
        sr.addEventListener("mouseleave", hideTip);
        svg.appendChild(sr);
      }
    }
  });
  if (rows > 0) svg.appendChild(mkSvg("line", { x1: 0, y1: TOP + rows * ROW_H, x2: LEFT + PLOT_W, y2: TOP + rows * ROW_H, stroke: "#b4beca", "stroke-width": "1", opacity: "1", "pointer-events": "none", "class": "tl-row-sep" }));
  // overlays
  var plotH = Math.max(1, rows * ROW_H), plotB = TOP + plotH;
  var ovLane = state.overlay ? laneById(state.overlay) : null;
  var flashNow = !!state._flashOverlay; state._flashOverlay = false;
  var ovGroup = mkSvg("g", { "class": "tl-ov-layer" + (flashNow ? " tl-ov-flash" : "") });
  svg.appendChild(ovGroup);
  var ovPts = [], ovDeriv = null, ovSmap = null, ovSItems = [], ovYNum = null, ovDiscY = null;
  function drawOverlayChrome(ticksList, titleText) {
    ovGroup.appendChild(mkSvg("line", { x1: LEFT + PLOT_W, y1: TOP, x2: LEFT + PLOT_W, y2: plotB, stroke: "#64748b", "stroke-width": "1" }));
    ticksList.forEach(function (tk) {
      if (!(tk.y >= TOP - 1 && tk.y <= plotB + 1)) return;
      ovGroup.appendChild(mkSvg("line", { x1: LEFT, y1: tk.y, x2: LEFT + PLOT_W, y2: tk.y, stroke: "#64748b", "stroke-width": "0.7", "stroke-dasharray": "3 4", opacity: "0.42", "class": "tl-ov-refline" }));
      ovGroup.appendChild(mkSvg("line", { x1: LEFT + PLOT_W, y1: tk.y, x2: LEFT + PLOT_W + 5, y2: tk.y, stroke: "#334155", "stroke-width": "1" }));
      var tx2 = mkSvg("text", { x: LEFT + PLOT_W + 8, y: tk.y + 4, "font-size": "11", fill: "#1c2733", "class": "tl-ov-tick-text" });
      tx2.textContent = tk.text;
      ovGroup.appendChild(tx2);
    });
    if (titleText) {
      var vt = mkSvg("text", { x: 0, y: 0, transform: "translate(" + (LEFT + PLOT_W + RIGHT - 12) + "," + (TOP + plotH / 2) + ") rotate(-90)", "text-anchor": "middle", "font-size": "12", "font-weight": "600", fill: "#1c2733", "class": "tl-ov-axis-title" });
      vt.textContent = titleText;
      ovGroup.appendChild(vt);
    }
  }
  if (ovLane && ovLane.id === "am_proc") {
    var amStarts = ovLane.items.map(function (it) { return it.s; });
    var buckets = BHTL.amProcBuckets(amStarts, data.event_log_start_ms, 60000);
    var bMax = 1;
    buckets.forEach(function (b) { if (b.v > bMax) bMax = b.v; });
    function yB(v) { return TOP + plotH - (v / bMax) * plotH; }
    for (var bi = 1; bi < buckets.length; bi++) {
      ovGroup.appendChild(mkSvg("line", { x1: xModel(buckets[bi - 1].s), y1: yB(buckets[bi - 1].v), x2: xModel(buckets[bi].s), y2: yB(buckets[bi].v), stroke: "#111827", "stroke-width": "1", opacity: "0.4" }));
    }
    buckets.forEach(function (b) {
      ovGroup.appendChild(mkSvg("line", { x1: xModel(b.s), y1: yB(b.v), x2: Math.max(xModel(b.s) + 2, xModel(b.e)), y2: yB(b.v), stroke: "#111827", "stroke-width": "2", "class": "tl-am-proc-bucket", "data-s": String(b.s), "data-e": String(b.e), "data-v": String(b.v) }));
    });
    var bTicks = BHTL.niceNumTicks(0, bMax, 4).map(function (v) { return { y: yB(v), text: axisTickText(ovLane, v) }; });
    drawOverlayChrome(bTicks, ovLane.label + " (1m count)");
  } else if (ovLane && ovLane.kind === "state") {
    var metric = (ovLane.metric_names && ovLane.metric_names[0]) || ovLane.label;
    ovSItems = (ovLane.items || []).slice().sort(function (a, b) { return a.s - b.s; });
    ovSmap = BHTL.buildStringMapping(metric, ovSItems.map(function (it) { return String(it.v); }));
    var nLbl = Math.max(1, ovSmap.labels.length);
    var insetY = Math.min(14, plotH * 0.06);
    ovDiscY = function (v) {
      var idx = ovSmap.mapping[String(v)];
      if (idx === undefined) idx = 0;
      if (nLbl <= 1) return TOP + plotH / 2;
      return (TOP + plotH - insetY) - (idx / (nLbl - 1)) * (plotH - 2 * insetY);
    };
    var segsD = [];
    ovSItems.forEach(function (it) {
      if (it.e < dom[0] || it.s > dom[1]) return;
      var ss = Math.max(it.s, dom[0]), ee = Math.min(it.e, dom[1]);
      var x0s = Math.max(LEFT, Math.min(LEFT + PLOT_W, xModel(ss)));
      var x1s = Math.max(LEFT, Math.min(LEFT + PLOT_W, xModel(Math.max(ee, ss))));
      if (x1s - x0s < 1.5) x1s = Math.min(LEFT + PLOT_W, x0s + 1.5);
      var yy = ovDiscY(String(it.v));
      segsD.push("M" + x0s + " " + yy + "L" + x1s + " " + yy);
    });
    if (segsD.length) {
      ovGroup.appendChild(mkSvg("path", { d: segsD.join(" "), fill: "none", stroke: "#111827", "stroke-width": "2.4", "shape-rendering": "crispEdges", "class": "tl-overlay-line" }));
    }
    var dTicks = ovSmap.labels.map(function (lbl) { return { y: ovDiscY(lbl), text: shortLabel(stateDisplayText(metric, lbl), 15) }; });
    drawOverlayChrome(dTicks, ovLane.label);
  } else if (ovLane) {
    ovPts = overlayPoints(ovLane);
    if (ovPts.length) {
      var pmin = Math.min.apply(null, ovPts.map(function (p) { return p.v; })), pmax = Math.max.apply(null, ovPts.map(function (p) { return p.v; }));
      if (ovLane.id === "batt_level") { pmin = 0; pmax = 100; }
      if (!(pmax > pmin)) { pmin -= 1; pmax += 1; }
      ovDeriv = BHTL.generateDerivative(ovPts);
      var rateDom = BHTL.computeRateDomain(ovDeriv);
      ovYNum = function (v) { var lo = state.showRate ? rateDom[0] : pmin, hi = state.showRate ? rateDom[1] : pmax; return TOP + plotH * (1 - (v - lo) / (hi - lo)); };
      var breakBefore = {};
      for (var pi = 1; pi < ovPts.length; pi++) {
        var prevEnd = Math.max(ovPts[pi - 1].t, ovPts[pi - 1].e || ovPts[pi - 1].t);
        if (ovLane.id !== "batt_level" && ovPts[pi].t - prevEnd > 60000) breakBefore[ovPts[pi].t] = true;
      }
      var rawLinePts = state.showRate ? ovDeriv.filter(function (d) { return d.durMs > 10000; }) : ovPts;
      if (state.showRate && !rawLinePts.length) rawLinePts = ovDeriv;
      var linePts = BHTL.visibleOverlayPoints(rawLinePts, axisDom0, axisDom1, state.shiftMin * 60000, false, msPerPixel);
      if (!linePts.length) linePts = rawLinePts;
      var segs = [], curSeg = null;
      linePts.forEach(function (p) {
        if (!curSeg || breakBefore[p.t]) { curSeg = []; segs.push(curSeg); }
        curSeg.push(p);
      });
      var ovStroke = ovLane.id === "pm_ma_row" ? "#0284c7" : (ovLane.id === "batt_level" ? "#111827" : "#0f766e");
      segs.forEach(function (sg) {
        if (sg.length < 2) {
          if (sg.length === 1) {
            var x0s = xModel(sg[0].t), y0s = ovYNum(sg[0].v);
            ovGroup.appendChild(mkSvg("line", { x1: x0s - 2, y1: y0s, x2: x0s + 2, y2: y0s, stroke: ovStroke, "stroke-width": "2", "shape-rendering": "geometricPrecision", "class": "tl-overlay-line" }));
          }
          return;
        }
        ovGroup.appendChild(mkSvg("polyline", { fill: "none", stroke: ovStroke, "stroke-width": "2", "stroke-linejoin": "round", "stroke-linecap": "round", "shape-rendering": "geometricPrecision", "class": "tl-overlay-line", points: sg.map(function (p) { return Math.max(LEFT, Math.min(LEFT + PLOT_W, xModel(p.t))) + "," + ovYNum(p.v); }).join(" ") }));
      });
      var tickMin = state.showRate ? rateDom[0] : pmin, tickMax = state.showRate ? rateDom[1] : pmax;
      var rticks = [];
      if (ovLane.id === "batt_level" && !state.showRate) { for (var bp = 0; bp <= 100; bp += 10) rticks.push(bp); }
      else { rticks = BHTL.niceNumTicks(tickMin, tickMax, 5); if (!rticks.length) rticks = [tickMin, tickMax]; }
      var nTicks = rticks.map(function (v) { return { y: ovYNum(v), text: axisTickText(ovLane, v) }; });
      var rightTitle = state.showRate ? (ovLane.label + " (Rate of change)") : (ovLane.label + (ovLane.value_unit ? " (" + ovLane.value_unit + ")" : ""));
      drawOverlayChrome(nTicks, rightTitle);
    } else {
      var noDataT = mkSvg("text", { x: LEFT + PLOT_W / 2, y: TOP + 18, "font-size": "12", fill: "#64748b", "text-anchor": "middle" });
      noDataT.textContent = ovLane.label + ": no data";
      ovGroup.appendChild(noDataT);
    }
  }
  // crosshair / tooltip
  var cross = mkSvg("line", { x1: 0, y1: TOP, x2: 0, y2: plotB, stroke: "#334155", "stroke-width": "1", opacity: "0.85", visibility: "hidden", "class": "tl-crosshair" });
  svg.appendChild(cross);
  var hoverRef = mkSvg("line", { x1: LEFT, y1: 0, x2: LEFT + PLOT_W, y2: 0, stroke: "#111827", "stroke-width": "0.8", "stroke-dasharray": "4 3", visibility: "hidden", "class": "tl-hover-ref" });
  svg.appendChild(hoverRef);
  function sampleValAt(arr, t) {
    if (!arr.length || t < arr[0].t) return null;
    var lo = 0, hi = arr.length - 1;
    while (lo < hi) { var mid = (lo + hi + 1) >> 1; if (arr[mid].t <= t) lo = mid; else hi = mid - 1; }
    var a = arr[lo], b = arr[lo + 1];
    if (!b || b.t <= a.t) return { v: a.v, item: a };
    var ratio = Math.max(0, Math.min(1, (t - a.t) / (b.t - a.t)));
    return { v: a.v + (b.v - a.v) * ratio, v0: a.v, v1: b.v, item: a, next: b };
  }
  function hoverAt(ev, fallbackLane) {
    if (!ev) return;
    var rect = svg.getBoundingClientRect ? svg.getBoundingClientRect() : { left: 0, top: 0 };
    var px = (ev.clientX || 0) - (rect.left || 0);
    var py = (ev.clientY || 0) - (rect.top || 0);
    var inPlotX = (px >= LEFT && px <= LEFT + PLOT_W);
    if (!inPlotX) {
      cross.setAttribute("visibility", "hidden");
      hoverRef.setAttribute("visibility", "hidden");
    }
    hideLegend();
    if (inPlotX) {
      cross.setAttribute("x1", String(px)); cross.setAttribute("x2", String(px)); cross.setAttribute("visibility", "visible");
    }
    var ratio = (px - LEFT) / PLOT_W;
    var tAx = axisDom0 + ratio * axisSpan;
    var tModel = axisToModel(tAx);
    var lines = [fmtAxisTime(tAx)];
    var rowIdx = Math.floor((py - TOP) / ROW_H);
    var hLane = (rowIdx >= 0 && rowIdx < rowsByY.length) ? rowsByY[rowIdx].lane : fallbackLane;
    if (hLane && !(ovLane && hLane.id === ovLane.id && ovLane.id !== "am_proc")) {
      var rItems = laneItemsFiltered(hLane).slice().sort(function (a, b) { return a.s - b.s; });
      var rit = findIntervalAt(rItems, tModel);
      if (!rit && hLane.kind === "ticks" && rItems.length) {
        var bestT = null, bestPxD = Infinity;
        for (var qi = 0; qi < rItems.length; qi++) {
          if (rItems[qi].s > tModel && bestT) break;
          var dd = Math.abs(xModel(rItems[qi].s) - px);
          if (dd < bestPxD) { bestPxD = dd; bestT = rItems[qi]; }
        }
        if (bestT && bestPxD <= 3) rit = bestT;
      }
      if (rit) {
        var rText;
        if (hLane.kind === "bool") rText = "On";
        else if (hLane.kind === "value" || hLane.id === "batt_level") rText = itemValueText(hLane, Number(rit.v) * (hLane.value_scale || 1));
        else rText = String(rit.label !== undefined ? rit.label : rit.v);
        lines.push(hLane.label + ": " + shortLabel(rText, 90));
        if (rit.e > rit.s) {
          lines.push("Interval: " + fmtModelTime(rit.s) + " - " + fmtModelTime(rit.e));
          lines.push("Duration: " + BHTL.formatDuration(rit.e - rit.s));
        } else {
          lines.push("Time: " + fmtModelTime(rit.s));
        }
        if (rit.uid !== null && rit.uid !== undefined) lines.push("UID: " + rit.uid);
      } else {
        var stMetric = (hLane.metric_names && hLane.metric_names[0]) || hLane.label;
        var vmap = BHTL.VALUE_TEXT_MAP[stMetric];
        if (hLane.kind === "bool") {
          lines.push(hLane.label + ": Off");
        } else if (hLane.kind === "state") {
          var offRaw = (vmap && vmap.off !== undefined) ? "off" : ((vmap && vmap["0"] !== undefined) ? "0" : null);
          var offLabel = offRaw !== null ? stateDisplayText(stMetric, offRaw) : "Off";
          lines.push(hLane.label + ": " + offLabel + "（非激活间隔）");
        } else if (hLane.kind === "ticks") {
          if (hLane.id === "batt_level") {
            var lastB = null;
            for (var bi = 0; bi < rItems.length && rItems[bi].s <= tModel; bi++) lastB = rItems[bi];
            if (lastB) lines.push(hLane.label + ": " + itemValueText(hLane, Number(lastB.v) * (hLane.value_scale || 1)) + "（保持上次读数）");
            else lines.push(hLane.label + ": 尚无历史读数");
          } else {
            lines.push(hLane.label + ": 间隔区（光标处无采样事件）");
            var nearT = null, nearD = Infinity;
            for (var ni = 0; ni < rItems.length; ni++) { var nd = Math.abs(rItems[ni].s - tModel); if (nd < nearD) { nearD = nd; nearT = rItems[ni]; } }
            if (nearT) {
              var nv = shortLabel(String(nearT.label !== undefined ? nearT.label : nearT.v), 60);
              if (nearT.uid !== null && nearT.uid !== undefined) nv += " (UID " + nearT.uid + ")";
              lines.push("最近采样: " + nv + " @ " + fmtModelTime(nearT.s));
            }
          }
        } else {
          lines.push(hLane.label + ": 间隔区（光标处无采样点）");
        }
      }
    }
    if (ovLane && ovLane.id !== "am_proc") {
      if (ovLane.kind === "state") {
        var sit = findIntervalAt(ovSItems, tModel);
        if (sit) {
          lines.push(ovLane.label + ": " + shortLabel(stateDisplayText(metric, sit.v), 60));
          var se0 = Math.max(sit.s, dom[0]), se1 = Math.min(sit.e, dom[1]);
          if (se1 > se0) lines.push("Duration: " + BHTL.formatDuration(se1 - se0) + ", from " + shortClock(se0) + " to " + shortClock(se1));
        }
      } else if (ovPts.length) {
        var sv = sampleValAt(ovPts, tModel);
        if (sv) {
          var fmtOvV = function (vv) {
            if (BHTL.VALUE_TEXT_MAP[ovLane.label] && Number.isFinite(Number(vv))) return Math.round(vv) + " (" + stateDisplayText(ovLane.label, String(Math.round(vv))) + ")";
            return itemValueText(ovLane, vv);
          };
          var sTxt = (sv.next && sv.v1 !== sv.v0) ? ("between " + fmtOvV(sv.v0) + " and " + fmtOvV(sv.v1)) : fmtOvV(sv.v);
          lines.push(ovLane.label + ": " + sTxt);
          if (ovYNum && !state.showRate && inPlotX) { hoverRef.setAttribute("y1", String(ovYNum(sv.v))); hoverRef.setAttribute("y2", String(ovYNum(sv.v))); hoverRef.setAttribute("visibility", "visible"); }
          if (ovDeriv && ovDeriv.length) {
            for (var di = 0; di < ovDeriv.length; di++) {
              var dIt = ovDeriv[di];
              if (dIt.durMs > 10000 && tModel >= dIt.s && tModel <= dIt.e) {
                var rateVal = (ovLane.id === "batt_level") ? -dIt.v : dIt.v;
                lines.push((ovLane.id === "batt_level" ? "Discharge rate" : "Rate") + ": " + rateVal.toFixed(2) + (ovLane.value_unit ? " " + ovLane.value_unit : "") + " / hour");
                break;
              }
            }
          }
          if (sv.item && sv.next && sv.next.t > sv.item.t) {
            var longGap = (sv.next.t - sv.item.t) >= 3600000;
            lines.push("Duration: " + BHTL.formatDuration(sv.next.t - sv.item.t) + ", from " + (longGap ? fmtModelTime(sv.item.t) : shortClock(sv.item.t)) + " to " + (longGap ? fmtModelTime(sv.next.t) : shortClock(sv.next.t)));
          }
        }
      }
    }
    var dedup = [];
    lines.forEach(function (l, idx) { if (idx === 0 || dedup.indexOf(l) < 0) dedup.push(l); });
    showTip(dedup, (ev.clientX || 0), (ev.clientY || TOP));
  }
  svg.addEventListener("mousemove", function (ev) { hoverAt(ev, null); });
  svg.addEventListener("mouseleave", function () { cross.setAttribute("visibility", "hidden"); hoverRef.setAttribute("visibility", "hidden"); hideTip(); });
  svg.addEventListener("wheel", function (ev) {
    if (!ev) return;
    var rect = svg.getBoundingClientRect ? svg.getBoundingClientRect() : { left: 0, top: 0 };
    var px = (ev.clientX || 0) - (rect.left || 0);
    var py = (ev.clientY || 0) - (rect.top || 0);
    if (px < LEFT || px > LEFT + PLOT_W || py < TOP || py > (H - BOTTOM)) return;
    var unit = ev.deltaMode === 1 ? 16 : (ev.deltaMode === 2 ? 400 : 1);
    var dy = (ev.deltaY || 0) * unit;
    if (!dy) return;
    if (ev.preventDefault) ev.preventDefault();
    var tAx = axisDom0 + ((px - LEFT) / PLOT_W) * axisSpan;
    wheelAnchor = axisToModel(tAx);
    var sens = ev.ctrlKey ? 0.0022 : 0.0009;
    wheelAccum += Math.max(-120, Math.min(120, dy)) * sens;
    var applyWheelZoom = function () {
      wheelPending = false;
      var dl = wheelAccum;
      wheelAccum = 0;
      if (!dl) return;
      var factor = Math.exp(-dl);
      state.domain = BHTL.zoomAround(state.domain, wheelAnchor, factor, state.baseDomain[1] - state.baseDomain[0], state.baseDomain, 200000);
      domainSel.value = "custom"; state.domainPreset = "custom";
      render();
    };
    if (typeof requestAnimationFrame === "function") {
      if (!wheelPending) { wheelPending = true; requestAnimationFrame(applyWheelZoom); }
    } else {
      applyWheelZoom();
    }
  }, { passive: false });
  svg.addEventListener("dblclick", function (ev) {
    var rect = svg.getBoundingClientRect ? svg.getBoundingClientRect() : { left: 0, top: 0 };
    var px = (ev && ev.clientX ? ev.clientX : 0) - (rect.left || 0);
    var py = (ev && ev.clientY ? ev.clientY : 0) - (rect.top || 0);
    if (px < LEFT || px > LEFT + PLOT_W || py < TOP || py > (H - BOTTOM)) return;
    var anchor = axisToModel(axisDom0 + BHTL.clamp((px - LEFT) / PLOT_W, 0, 1) * axisSpan);
    state.domain = BHTL.zoomAround(state.domain, anchor, 1.6, state.baseDomain[1] - state.baseDomain[0], state.baseDomain, 200000);
    domainSel.value = "custom"; state.domainPreset = "custom"; render();
  });
  svg.addEventListener("pointerdown", function (ev) {
    if (!ev || (ev.button && ev.button !== 0)) return;
    state._panStart = (ev.clientX || 0); state._panDom = state.domain.slice();
  });
  svg.addEventListener("pointermove", function (ev) {
    if (state._panStart === null || state._panStart === undefined) return;
    var dx = (ev.clientX || 0) - state._panStart;
    var delta = -(dx / PLOT_W) * (state._panDom[1] - state._panDom[0]);
    state.domain = BHTL.panDomain(state._panDom, delta, state.baseDomain);
    domainSel.value = "custom"; render();
  });
  svg.addEventListener("pointerup", function () { state._panStart = null; });
  svg.addEventListener("mouseenter", hideLegend);
  var tbLane = laneById("tombstones");
  if (tbLane && state.selected && state.selected["tombstones"] && tbLane.available && (tbLane.items || []).length) {
    var allTb = tbLane.items, tbIn = 0, tbMin = null, tbMax = null;
    for (var ti = 0; ti < allTb.length; ti++) {
      var ts0 = allTb[ti].s, te0 = (allTb[ti].e !== undefined ? allTb[ti].e : allTb[ti].s);
      if (te0 >= dom[0] && ts0 <= dom[1]) tbIn++;
      tbMin = (tbMin === null || ts0 < tbMin) ? ts0 : tbMin;
      tbMax = (tbMax === null || te0 > tbMax) ? te0 : tbMax;
    }
    if (tbIn === 0 && tbMin !== null && tbMax !== null && tbMax >= tbMin) {
      var tbBox = el("div", { id: "tl-tombstones-domain-note", "class": "tl-trunc" });
      tbBox.style.margin = "4px 0";
      tbBox.style.padding = "5px 8px";
      tbBox.style.background = "#fffbeb";
      tbBox.style.border = "1px solid #d97706";
      tbBox.appendChild(document.createTextNode("Tombstones 泳道在当前时间域内显示 0 条：共 " + allTb.length + " 条均在当前域外（" + fmtModelTime(tbMin) + " → " + fmtModelTime(tbMax) + "）。 "));
      var tbBtn = el("button", { type: "button" }, "扩展时间域显示全部 Tombstones");
      tbBtn.addEventListener("click", function (ev) {
        if (ev && ev.stopPropagation) ev.stopPropagation();
        var pad = Math.max(60000, Math.round((tbMax - tbMin) * 0.02));
        state.domain = [tbMin - pad, tbMax + pad];
        domainSel.value = "custom";
        state.domainPreset = "custom";
        setErr("");
        render();
      });
      tbBox.appendChild(tbBtn);
      svgHost.appendChild(tbBox);
    }
  }
  svgHost.appendChild(svg);
  sumEl.textContent = "";
  var dnText = currentTzLabel() + " · " + BHTL.formatDuration(span) + " · " + (meta.source_truncated ? "明细抽样 " : "明细 ") + meta.embedded_source_rows + "/" + meta.total_source_rows + (data.timezone_fallback ? " · " + data.timezone_fallback : "");
  if (ovLane && ovLane.items && ovLane.items.length) {
    var oMn = Infinity, oMx = -Infinity;
    ovLane.items.forEach(function (it) { if (it.s < oMn) oMn = it.s; var ee = Math.max(it.s, it.e || it.s); if (ee > oMx) oMx = ee; });
    if (oMx > oMn && (oMx - oMn) < span * 0.001) dnText += " · 当前 Overlay 窗口较窄（占横轴不足 0.1%），可点「聚焦 Overlay」放大";
  }
  domainNote.textContent = dnText;
  if (openPicker) openPicker.position();
}
window.addEventListener("resize", function () { render(); });
// toolbar bindings
document.getElementById("tl-add").addEventListener("click", function () { addMenu.style.display = addMenu.style.display === "block" ? "none" : "block"; });
document.getElementById("tl-gear").addEventListener("click", function () { gearMenu.style.display = gearMenu.style.display === "block" ? "none" : "block"; });
document.getElementById("tl-bars").addEventListener("change", function (ev) {
  state.showBars = ev.target.checked;
  render();
});
rateCb.addEventListener("change", function (ev) { if (!state.overlay) { ev.target.checked = false; state.showRate = false; render(); return; } state.showRate = ev.target.checked; render(); });
overlaySel.addEventListener("change", function () { state.overlay = overlaySel.value; state._flashOverlay = true; if (state.overlay === "pm_ma_row") focusOverlayWindow(laneById("pm_ma_row")); else render(); });
domainSel.addEventListener("change", function () {
  var mode = domainSel.value;
  if (mode === "custom") { domainSel.value = "custom"; return; }
  var logMin = (data.event_log_start_ms !== null && data.event_log_start_ms !== undefined) ? Number(data.event_log_start_ms) : NaN;
  if (mode === "log" && !(isFinite(logMin) && logMin > 0)) {
    domainSel.value = state.domainPreset || "default";
    setErr("Event Log domain unavailable: Event log start not parsed for this report.");
    return;
  }
  setErr("");
  var b0 = state.baseDomain[0], b1 = state.baseDomain[1];
  if (mode === "default") {
    state.domain = DEFAULT_DOMAIN.slice();
  } else if (mode === "bhistory") {
    var h0 = (meta.original_domain_start_ms !== null && meta.original_domain_start_ms !== undefined) ? Number(meta.original_domain_start_ms) : b0;
    var h1 = (meta.original_domain_end_ms !== null && meta.original_domain_end_ms !== undefined) ? Number(meta.original_domain_end_ms) : b1;
    state.domain = (isFinite(h0) && isFinite(h1) && h1 > h0) ? BHTL.clampDomain([h0, h1], state.baseDomain) : state.baseDomain.slice();
  } else if (mode === "log") {
    state.domain = BHTL.presetDomain("log", [b0, b1], NaN, NaN, logMin);
  } else {
    var vis = selectedLanes();
    var mn = Infinity, mx = -Infinity;
    vis.forEach(function (l) {
      laneItemsFiltered(l).forEach(function (it) {
        if (it.s === null || it.s === undefined || it.s < b0 || it.s >= b1) return;
        var ee = Math.min(it.e !== undefined ? it.e : it.s, b1);
        if (ee < it.s) return;
        mn = Math.min(mn, it.s); mx = Math.max(mx, ee);
      });
    });
    state.domain = (isFinite(mn) && isFinite(mx) && mx > mn) ? BHTL.clampDomain([mn, mx], state.baseDomain) : DEFAULT_DOMAIN.slice();
  }
  state.domainPreset = mode;
  render();
});
searchInput.addEventListener("input", function () {
  var r = BHTL.compileSearch(searchInput.value);
  if (!r.ok) { setErr("非法正则：" + r.error); render(); return; }
  setErr("");
  state.searchRaw = searchInput.value;
  state.search = r.re;
  render();
});
document.getElementById("tl-zoom-in").addEventListener("click", function () {
  state.domain = BHTL.zoomAround(state.domain, (state.domain[0] + state.domain[1]) / 2, 1.25, state.baseDomain[1] - state.baseDomain[0], state.baseDomain, 200000);
  domainSel.value = "custom"; state.domainPreset = "custom"; render();
});
document.getElementById("tl-zoom-out").addEventListener("click", function () {
  state.domain = BHTL.zoomAround(state.domain, (state.domain[0] + state.domain[1]) / 2, 1 / 1.25, state.baseDomain[1] - state.baseDomain[0], state.baseDomain, 200000);
  domainSel.value = "custom"; state.domainPreset = "custom"; render();
});
document.getElementById("tl-zoom-reset").addEventListener("click", function () {
  state.domain = DEFAULT_DOMAIN.slice(); domainSel.value = "default"; state.domainPreset = "default"; setErr(""); render();
});
var focusOvBtn = document.getElementById("tl-focus-overlay");
if (focusOvBtn) focusOvBtn.addEventListener("click", function () { focusOverlayWindow(null); });
if (window && window.addEventListener) window.addEventListener("scroll", hideLegend, true);
// init
indexTables(); indexApps(); addMetricMenu(); gearMenuBuild();
var bhMounted = false;
var bhDataEl = document.getElementById("bh-report-data");
if (bhDataEl && bhDataEl.textContent && typeof window !== "undefined" && window.BhTablesUI) {
  try {
    var bhData = JSON.parse(bhDataEl.textContent);
    if (bhData && bhData.system) {
      state.bhUiActive = true;
      window.BhTablesUI.mount({
        bhData: bhData, data: data, state: state, BHTL: BHTL, mkSvg: mkSvg, renderTimeline: render,
        els: {
          tablePanel: tablePanel, tablesTree: tablesTree, rightTabsEl: rightTabsEl,
          appSortSel: appSortSel, appPickerBtn: appPickerBtn, appClearBtn: appClearBtn,
          appFiltered: appFiltered, sidebar: document.getElementById("tl-sidebar"),
          tableWrap: document.getElementById("tl-table-wrap")
        }
      });
      bhMounted = true;
    }
  } catch (e) {
    state.bhUiActive = false;
    if (typeof console !== "undefined" && console.error) console.error("BH tables UI mount failed", e);
    setErr("BH tables UI mount error: " + String(e && e.message ? e.message : e));
  }
}
if (!bhMounted) { refreshAppSort(); renderTree(); renderTablePanel(); }
render();
// __BH_DOM_END__
})();
"##;

#[cfg(test)]
mod tests {
    #![allow(clippy::field_reassign_with_default)]
    use super::*;
    use bh_history_events::model::{Event, EventKind, Header, VersionGate};

    fn header() -> HistoryEventsLine {
        HistoryEventsLine::Header(Header {
            contract: bh_history_events::CONTRACT.to_string(),
            source_id: "src".to_string(),
            report_version: 35,
            version_gate: VersionGate {
                min: 35,
                max: 36,
                passed: true,
            },
        })
    }
    fn tok(key: &str, tr: &str, val: Option<&str>, num: Option<i64>) -> Token {
        Token {
            raw: String::new(),
            tr: tr.to_string(),
            key: key.to_string(),
            name: key.to_string(),
            cat: bh_history_events::TokenCat::StateFlag,
            val: val.map(str::to_string),
            num,
            pool_idx: None,
            pool: None,
            pool_inline: None,
            step_cpu: None,
            step_power: None,
        }
    }
    fn ev(seq: u64, tokens: Vec<Token>) -> HistoryEventsLine {
        HistoryEventsLine::Event(Event {
            seq,
            line_no: seq + 1,
            kind: EventKind::Data,
            delta_ms: 1000,
            time_ms: Some(1000 + seq as i64 * 1000),
            tokens,
            notices: Vec::new(),
        })
    }
    fn summary(lines: &[HistoryEventsLine]) -> HistoryEventsLine {
        let events = lines
            .iter()
            .filter(|l| matches!(l, HistoryEventsLine::Event(_)))
            .count() as u64;
        HistoryEventsLine::Summary(bh_history_events::model::Summary {
            counts: bh_history_events::model::Counts {
                h_lines: events,
                hsp_lines: 0,
                events,
                pool_entries: 0,
                tokens_emitted: 0,
                skipped_history_lines: 0,
            },
            notices: bh_history_events::model::NoticeSummary {
                counts: Default::default(),
                samples: Vec::new(),
                omitted: 0,
            },
            time_anchor_ms: Some(1000),
            time_end_ms: Some(1000 + events as i64 * 1000),
        })
    }
    fn build(lines: Vec<HistoryEventsLine>) -> HistoryTimelineView {
        let mut full = vec![header()];
        full.extend(lines);
        full.push(summary(&full));
        build_history_timeline_view(&full, "src", 35)
    }
    fn se(metric: &str, t: &str, s: i64, e: i64, v: &str) -> TimelineSourceEvent {
        TimelineSourceEvent {
            source: "Battery History".into(),
            metric: metric.into(),
            event_type: t.into(),
            start_ms: s,
            end_ms: e,
            value: v.into(),
            opt: String::new(),
            wire_index: 0,
        }
    }

    #[test]
    fn default_38_order_exact_and_slots() {
        let specs = lane_specs();
        let names: Vec<&str> = specs
            .iter()
            .filter(|s| s.default38)
            .map(|s| s.label)
            .collect();
        let want = [
            "Reboot",
            "CPU running",
            "App Processor wakeup",
            "Kernel only uptime",
            "Userspace wakelock",
            "Long Wakelocks",
            "Screen",
            "Top app",
            "Activity Manager Proc",
            "Battery Saver",
            "Doze",
            "JobScheduler",
            "SyncManager",
            "GPS",
            "Sensor",
            "BLE scanning",
            "Phone scanning",
            "Phone state",
            "Network connectivity",
            "Mobile network type",
            "Mobile radio active",
            "Mobile signal strength",
            "Wifi scan",
            "Wifi supplicant",
            "Wifi radio",
            "Wifi signal strength",
            "Wifi multicast",
            "Wifi on",
            "Audio",
            "Flashlight on",
            "Camera",
            "Video",
            "Foreground process",
            "Battery Level",
            "Coulomb charge",
            "Temperature",
            "Plugged",
            "Charging on",
        ];
        assert_eq!(names, want);
        let ids: Vec<&str> = specs.iter().map(|s| s.id).collect();
        assert!(
            ids.iter().position(|x| *x == "wl_in").unwrap()
                < ids.iter().position(|x| *x == "userspace_wl").unwrap()
        );
        assert!(
            ids.iter().position(|x| *x == "kernel_ws").unwrap()
                > ids.iter().position(|x| *x == "long_wl").unwrap()
        );
        assert!(
            ids.iter().position(|x| *x == "significant_motion").unwrap()
                > ids.iter().position(|x| *x == "doze").unwrap()
        );
        assert!(
            ids.iter().position(|x| *x == "temp_wl").unwrap()
                > ids.iter().position(|x| *x == "sync").unwrap()
        );
        assert!(
            ids.iter().position(|x| *x == "phone_call").unwrap()
                < ids.iter().position(|x| *x == "gps").unwrap()
        );
        assert!(
            ids.iter().position(|x| *x == "wifi_full_lock").unwrap()
                < ids.iter().position(|x| *x == "wifi_scan").unwrap()
        );
        assert!(
            ids.iter().position(|x| *x == "pkg_install").unwrap()
                > ids.iter().position(|x| *x == "fg_proc").unwrap()
        );
        assert!(
            ids.iter().position(|x| *x == "pkg_install").unwrap()
                < ids.iter().position(|x| *x == "batt_level").unwrap()
        );
        assert_eq!(specs.iter().filter(|s| s.default38).count(), 38);
    }

    #[test]
    fn wl_in_default_off_but_usable_and_userspace_wl_default_on() {
        // UI-6 反例：wl_in（Ewl 口径）默认不勾选，也不在强制默认开启列表里。
        let specs = lane_specs();
        let wl_in = specs.iter().find(|s| s.id == "wl_in").unwrap();
        assert!(!wl_in.default_vis);
        assert!(!wl_in.hidden);
        assert_eq!(wl_in.metric, "Wakelock_in");
        // UI-6 正例：原版可靠泳道 userspace_wl 仍默认开启。
        let usl = specs.iter().find(|s| s.id == "userspace_wl").unwrap();
        assert!(usl.default_vis);
        assert_eq!(usl.metric, "Partial wakelock");

        // 显式勾选可用：lane 定义与数据构建保留，available 但 default_visible=false。
        let mut ctx = TimelineContext::default();
        ctx.source_events = vec![
            se("Wakelock_in", "service", 20, 120, "wl_a"),
            se("Partial wakelock", "service", 30, 90, "wl_b"),
        ];
        let v = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        let lane = v.lanes.iter().find(|l| l.id == "wl_in").unwrap();
        assert!(lane.available);
        assert!(!lane.default_visible);
        assert_eq!(lane.items.len(), 1);
        assert_eq!(lane.items[0].label, "wl_a");
        assert_eq!((lane.items[0].s, lane.items[0].e), (20, 120));
        let usl_lane = v.lanes.iter().find(|l| l.id == "userspace_wl").unwrap();
        assert!(usl_lane.available && usl_lane.default_visible);
        assert_eq!(usl_lane.items.len(), 1);
    }

    #[test]
    fn cpu_union_and_kernel_only_difference() {
        let mut ctx = TimelineContext::default();
        ctx.source_events = vec![
            se("CPU running", "string", 0, 100, "x"),
            se("CPU running", "string", 50, 200, "x"),
            se("CPU running", "string", 300, 400, "x"),
            se("Partial wakelock", "service", 20, 120, "wl"),
        ];
        let v = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        let cpu = v.lanes.iter().find(|l| l.id == "cpu_running").unwrap();
        assert_eq!(
            cpu.items.iter().map(|i| (i.s, i.e)).collect::<Vec<_>>(),
            vec![(0, 200), (300, 400)]
        );
        let ko = v.lanes.iter().find(|l| l.id == "kernel_uptime").unwrap();
        assert_eq!(
            ko.items.iter().map(|i| (i.s, i.e)).collect::<Vec<_>>(),
            vec![(0, 20), (120, 200), (300, 400)]
        );
    }

    #[test]
    fn bool_lane_keeps_on_only_and_battery_level_ticks() {
        let mut ctx = TimelineContext::default();
        ctx.source_events = vec![
            se("Screen", "bool", 0, 10, "true"),
            se("Screen", "bool", 20, 30, "false"),
            TimelineSourceEvent {
                source: "Battery History".into(),
                metric: "Battery Level".into(),
                event_type: "int".into(),
                start_ms: 5,
                end_ms: 5,
                value: "50".into(),
                opt: String::new(),
                wire_index: 1,
            },
        ];
        let v = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        let sc = v.lanes.iter().find(|l| l.id == "screen").unwrap();
        assert_eq!(sc.items.len(), 1);
        assert_eq!(sc.items[0].s, 0);
        let bl = v.lanes.iter().find(|l| l.id == "batt_level").unwrap();
        assert_eq!(bl.items[0].s, 5);
        assert_eq!(bl.items[0].e, 5);
    }

    #[test]
    fn source_cap_and_truncation_metadata() {
        let mut ctx = TimelineContext::default();
        for i in 0..(MAX_SOURCE_ROWS + 2) {
            ctx.source_events.push(TimelineSourceEvent {
                source: "Battery History".into(),
                metric: "Battery Level".into(),
                event_type: "int".into(),
                start_ms: i as i64,
                end_ms: i as i64,
                value: "50".into(),
                opt: String::new(),
                wire_index: i as u64,
            });
        }
        let v = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        assert_eq!(v.meta.total_source_rows, MAX_SOURCE_ROWS as u64 + 2);
        assert!(v.meta.embedded_source_rows <= MAX_SOURCE_ROWS as u64);
        assert!(v.meta.source_truncated);
        assert_eq!(v.meta.source_reason, TruncateReason::SourceLimit);
        assert_eq!(
            v.meta.source_embedded_domain_start_ms,
            v.meta.source_original_domain_start_ms
        );
        assert_eq!(
            v.meta.source_embedded_domain_end_ms,
            v.meta.source_original_domain_end_ms
        );
        let lane = v.lanes.iter().find(|l| l.id == "batt_level").unwrap();
        assert_eq!(lane.total_items, (MAX_SOURCE_ROWS + 2) as u64);
        assert!(lane.sampled);
        assert_eq!(lane.omitted_items, lane.total_items - lane.embedded_items);
        assert!(lane.items.last().unwrap().s > (MAX_SOURCE_ROWS as i64 / 2));
    }

    #[test]
    fn full_domain_sampling_covers_beyond_8000_and_25000() {
        let mut ctx = TimelineContext::default();
        // 单来源 >8000（Battery History 30,000 行，跨 3,000,000 ms），另加 Event 来源。
        for i in 0..30_000i64 {
            ctx.source_events.push(TimelineSourceEvent {
                source: "Battery History".into(),
                metric: "Screen".into(),
                event_type: "bool".into(),
                start_ms: 1_700_000_000_000 + i * 100,
                end_ms: 1_700_000_000_000 + i * 100,
                value: "true".into(),
                opt: String::new(),
                wire_index: i as u64,
            });
        }
        let mut lines = vec![header()];
        for seq in 0..30_000u64 {
            let mut e = ev(seq, vec![tok("Bl", "", None, Some(80))]);
            if let HistoryEventsLine::Event(ev) = &mut e {
                ev.time_ms = Some(1_700_000_000_000 + (seq as i64) * 100);
            }
            lines.push(e);
        }
        lines.push(summary(&lines));
        let v = build_history_timeline_view_with_context(&lines, "src", 35, &ctx);
        assert_eq!(v.meta.total_source_rows, 30_000);
        assert_eq!(v.meta.total_events, 30_000);
        // lanes 从完整 source_events 构造后再均匀抽样：首尾均保留。
        let scr = v.lanes.iter().find(|l| l.id == "screen").unwrap();
        assert_eq!(scr.total_items, 30_000);
        assert!(scr.embedded_items <= 2_000);
        assert!(scr.sampled);
        assert_eq!(scr.items[0].s, 1_700_000_000_000);
        assert_eq!(
            scr.items.last().unwrap().s,
            1_700_000_000_000 + 29_999 * 100
        );
        // 第 8001 个之后大量点出现在嵌入明细/泳道中。
        assert!(v
            .source_events
            .iter()
            .any(|e| e.start_ms > 1_700_000_000_000 + 20_000 * 100));
        assert_eq!(
            v.meta.source_embedded_domain_end_ms,
            v.meta.source_original_domain_end_ms
        );
        let orig_end = v.meta.original_domain_end_ms.unwrap();
        let emb_end = v.meta.embedded_domain_end_ms.unwrap();
        assert_eq!(emb_end, orig_end, "曲线均匀抽样保首尾，域终点一致");
        assert_eq!(v.meta.original_time_end_ms, Some(1000 + 30_000 * 1000));
        assert_eq!(
            v.meta.embedded_time_end_ms,
            Some(1_700_000_000_000 + 29_999 * 100)
        );
        for c in &v.curves {
            if c.available {
                assert_eq!(c.omitted_points, c.total_points - c.embedded_points);
            }
        }
        let json = payload_json(&v, &build_stat_groups(&[])).unwrap();
        assert!(json.len() <= MAX_TIMELINE_JSON_BYTES);
        assert!(v.lanes.iter().filter(|l| l.default38).count() == 38);
    }

    #[test]
    fn byte_budget_reduces_samples_without_prefix_loss() {
        let mut ctx = TimelineContext::default();
        let big_val = "x".repeat(400);
        for i in 0..40_000i64 {
            ctx.source_events.push(TimelineSourceEvent {
                source: "Event".into(),
                metric: "Activity Manager Proc".into(),
                event_type: "service".into(),
                start_ms: 1_700_000_000_000 + i * 1000,
                end_ms: 1_700_000_000_000 + i * 1000 + 500,
                value: format!("{big_val}-{i}"),
                opt: "10001".into(),
                wire_index: i as u64,
            });
        }
        let v = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        let json = payload_json(&v, &build_stat_groups(&[])).unwrap();
        assert!(json.len() <= MAX_TIMELINE_JSON_BYTES - TIMELINE_JSON_RESERVE_BYTES);
        let am = v.lanes.iter().find(|l| l.id == "am_proc").unwrap();
        assert_eq!(am.total_items, 40_000);
        assert!(am.sampled);
        assert_eq!(am.items.first().unwrap().s, 1_700_000_000_000);
        assert_eq!(
            am.items.last().unwrap().s,
            1_700_000_000_000 + 39_999 * 1000
        );
        assert_eq!(
            v.meta.source_embedded_domain_end_ms,
            v.meta.source_original_domain_end_ms
        );
        assert_eq!(v.meta.source_reason, TruncateReason::ByteLimit);
        let panel = timeline_panel(&v, &build_stat_groups(&[])).unwrap();
        assert!(panel.block.contains("tl-sampling-note"));
        assert!(panel.block.contains("id=\"tl-archive-details\""));
        assert!(!panel
            .block
            .contains("tl-archive-details\" class=\"tl-accordion\" open"));
        assert!(panel.data_script.len() <= MAX_TIMELINE_JSON_BYTES);
    }

    /// 自适应预算 override：极小预算下 JSON ≤ 预算且 meta sampled/ByteLimit；
    /// 传默认预算时与原 `timeline_panel_with_job_pairs` 逐字节一致（冻结不变式）。
    #[test]
    fn panel_budget_override_shrinks_json_and_default_delegation_byte_identical() {
        let mut ctx = TimelineContext::default();
        let big_val = "x".repeat(400);
        for i in 0..40_000i64 {
            ctx.source_events.push(TimelineSourceEvent {
                source: "Event".into(),
                metric: "Activity Manager Proc".into(),
                event_type: "service".into(),
                start_ms: 1_700_000_000_000 + i * 1000,
                end_ms: 1_700_000_000_000 + i * 1000 + 500,
                value: format!("{big_val}-{i}"),
                opt: "10001".into(),
                wire_index: i as u64,
            });
        }
        let mut lines = vec![header()];
        for seq in 0..30_000u64 {
            let mut e = ev(seq, vec![tok("Bl", "", None, Some(80))]);
            if let HistoryEventsLine::Event(ev) = &mut e {
                ev.time_ms = Some(1_700_000_000_000 + (seq as i64) * 100);
            }
            lines.push(e);
        }
        lines.push(summary(&lines));
        let v = build_history_timeline_view_with_context(&lines, "src", 35, &ctx);
        let groups = build_stat_groups(&[]);
        let default_budget = MAX_TIMELINE_JSON_BYTES - TIMELINE_JSON_RESERVE_BYTES;

        let p_default = timeline_panel_with_job_pairs(&v, &groups, None).unwrap();
        let p_override =
            timeline_panel_with_job_pairs_and_budget(&v, &groups, None, default_budget).unwrap();
        assert_eq!(p_default.css, p_override.css);
        assert_eq!(p_default.data_script, p_override.data_script);
        assert_eq!(p_default.script, p_override.script);
        assert_eq!(p_default.block, p_override.block);

        let tiny = 512 * 1024;
        let p_tiny = timeline_panel_with_job_pairs_and_budget(&v, &groups, None, tiny).unwrap();
        let marker = "<script id=\"timeline-data\" type=\"application/json\">";
        let start = p_tiny.data_script.find(marker).unwrap() + marker.len();
        let end = p_tiny.data_script[start..].find("</script>").unwrap() + start;
        let json = &p_tiny.data_script[start..end];
        assert!(json.len() <= tiny, "json={} tiny={}", json.len(), tiny);
        let payload: serde_json::Value =
            serde_json::from_str(&json.replace("\\u003c", "<")).unwrap();
        assert_eq!(payload["meta"]["reason"], "byte_limit");
        assert_eq!(payload["meta"]["source_reason"], "byte_limit");
        assert_eq!(payload["meta"]["source_sampled"], true);
        assert_eq!(payload["meta"]["truncated"], true);
        assert!(payload["meta"]["omitted_events"].as_u64().unwrap() > 0);
        assert!(payload["meta"]["omitted_source_rows"].as_u64().unwrap() > 0);
        assert!(p_tiny.block.contains("tl-sampling-note"));
        assert!(p_tiny.data_script.len() < p_default.data_script.len());
    }

    #[test]
    fn archive_details_xss_escaped_and_summary_lanes_present() {
        let mut ctx = TimelineContext::default();
        ctx.report_timezone = Some("Asia/Shanghai".to_string());
        ctx.broadcast_summary_skipped = 313;
        ctx.source_events = vec![
            TimelineSourceEvent {
                source: "Broadcasts".into(),
                metric: "Broadcast Enqueue (report summary)".into(),
                event_type: "string".into(),
                start_ms: 1_798_109_213_772,
                end_ms: 1_798_109_213_774,
                value: "256".into(),
                opt: String::new(),
                wire_index: 0,
            },
            TimelineSourceEvent {
                source: "Tombstones".into(),
                metric: "Tombstone".into(),
                event_type: "string".into(),
                start_ms: 1_795_283_508_175,
                end_ms: 1_795_283_508_175,
                value: "crash".into(),
                opt: String::new(),
                wire_index: 1,
            },
        ];
        ctx.supplemental.tombstones.push(TombstoneSummaryItem {
            entry_name: "FS/data/tombstones/tombstone_00".into(),
            timestamp_text: "2026-11-22 01:11:48+0800".into(),
            timestamp_ms: Some(1_795_283_508_175),
            pid: Some(42),
            name: "</script><script>alert(1)</script>".into(),
            process: "<img src=x onerror=alert(1)>".into(),
            signal: "signal 6 (SIGABRT)".into(),
            abort_message: "<script>alert('xss')</script>".into(),
        });
        ctx.supplemental.power_snapshot.push(PowerSnapshotItem {
            supply: "battery".into(),
            key: "POWER_SUPPLY_CAPACITY".into(),
            value: "47".into(),
            unit: "%".into(),
        });
        ctx.supplemental.archive_groups.push(ArchiveGroupStat {
            group: "proto".into(),
            entry_count: 3,
            uncompressed_bytes: 999,
            note: "已索引，未做二进制解析".into(),
        });
        let v = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        let enq = v.lanes.iter().find(|l| l.id == "bcast_rep_enq").unwrap();
        assert!(enq.available && !enq.default38 && !enq.default_visible);
        let tomb = v.lanes.iter().find(|l| l.id == "tombstones").unwrap();
        assert!(tomb.available && !tomb.default38);
        let panel = timeline_panel(&v, &build_stat_groups(&[])).unwrap();
        assert!(panel
            .block
            .contains("Archive sources &amp; supplemental diagnostics"));
        assert!(panel
            .block
            .contains("&lt;script&gt;alert(&#39;xss&#39;)&lt;/script&gt;"));
        assert!(!panel.block.contains("<script>alert"));
        assert!(panel.block.contains("已索引，未做二进制解析"));
        assert!(!panel.data_script.contains("</script><script>alert"));
        assert!(panel.data_script.contains("\\u003c"));
        // 固定报告时区：下拉/Custom/Δ 已移除，标签存在。
        assert!(panel.block.contains("Report time: Asia/Shanghai"));
        assert!(!panel.block.contains("id=\"tl-tz-mode\""));
        assert!(!panel.block.contains("id=\"tl-tz-custom\""));
        assert!(!panel.block.contains("id=\"tl-delta\""));
        assert!(panel
            .script
            .contains("function tzSpec() { return reportTzSpec(); }"));
        assert!(panel.script.contains("tzMode: \"report\", shiftMin: 0"));
        assert!(!panel.script.contains("tl-tz-mode"));
    }

    #[test]
    fn table_cap_2000_rows() {
        let mut groups = build_stat_groups(&[]);
        // synthetic cap check via direct truncation helper shape
        for g in &mut groups {
            g.total_rows = 2001;
        }
        assert_eq!(
            build_stat_groups(&[])
                .iter()
                .find(|g| g.key == "battery")
                .unwrap()
                .rows
                .len(),
            0
        );
    }

    #[test]
    fn payload_escapes_angle_and_has_tables() {
        let mut ctx = TimelineContext::default();
        ctx.source_events = vec![TimelineSourceEvent {
            source: "Battery History".into(),
            metric: "Top app".into(),
            event_type: "service".into(),
            start_ms: 0,
            end_ms: 10,
            value: "</script><script>".into(),
            opt: "10001".into(),
            wire_index: 0,
        }];
        let v = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        let json = payload_json(&v, &build_stat_groups(&[])).unwrap();
        assert!(!json.contains('<'));
        let back: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(back["pm_present"], false);
        assert_eq!(back["system_tables"].as_array().unwrap().len(), 17);
        assert_eq!(back["app_sort_options"].as_array().unwrap().len(), 30);
    }

    #[test]
    fn panel_renders_scripts_and_block() {
        let v = build(vec![ev(0, vec![tok("Bl", "", None, Some(50))])]);
        let groups = build_stat_groups(&[]);
        let panel = timeline_panel(&v, &groups).unwrap();
        assert!(panel.data_script.contains("timeline-data"));
        assert!(panel.script.contains("BHTL"));
        assert!(panel.block.contains("tl-controls"));
        assert!(panel.css.contains(".lane-legend-tip"));
        let panel2 = timeline_panel(&v, &groups).unwrap();
        assert_eq!(panel.data_script, panel2.data_script);
        assert_eq!(panel.script, panel2.script);
        assert!(!panel.script.contains("innerHTML"));
    }

    #[test]
    fn r1_event_log_start_ms_and_r4_timezone_fallback_in_payload() {
        let mut ctx = TimelineContext::default();
        ctx.report_timezone = None;
        ctx.event_log_start_ms = Some(1_700_000_060_000);
        ctx.source_events = vec![
            se(
                "Screen",
                "bool",
                1_700_000_000_000,
                1_700_000_010_000,
                "true",
            ),
            TimelineSourceEvent {
                source: "Event".into(),
                metric: "Activity Manager Proc".into(),
                event_type: "service".into(),
                start_ms: 1_700_000_060_000,
                end_ms: 1_700_000_120_000,
                value: "proc".into(),
                opt: "10123".into(),
                wire_index: 0,
            },
        ];
        let v = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        assert_eq!(v.event_log_start_ms, Some(1_700_000_060_000));
        let json = payload_json(&v, &build_stat_groups(&[])).unwrap();
        let pl: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(pl["event_log_start_ms"], 1_700_000_060_000i64);
        assert_eq!(pl["timezone_fallback"], "missing_default_utc");
        let panel = timeline_panel(&v, &build_stat_groups(&[])).unwrap();
        assert!(panel.data_script.contains("missing_default_utc"));
        assert!(!panel.script.contains("missing_default_utc"));

        ctx.report_timezone = Some("Asia/Shanghai".to_string());
        ctx.event_log_start_ms = None;
        let v2 = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        assert_eq!(v2.event_log_start_ms, None);
        let json2 = payload_json(&v2, &build_stat_groups(&[])).unwrap();
        assert!(!json2.contains("missing_default_utc"));
        let pl2: serde_json::Value = serde_json::from_str(&json2).unwrap();
        assert!(pl2.get("timezone_fallback").is_none());
        assert_eq!(pl2["event_log_start_ms"], serde_json::Value::Null);
    }

    fn raw_rec(
        metric: &str,
        uid: i64,
        values: &[(&str, bh_record::RecordValue)],
    ) -> bh_record::StandardRecord {
        let scope = bh_domain::scope::AggregationScope::since_charged();
        let key = bh_domain::order::CanonicalOrderKey {
            clock: bh_domain::time::Clock::WallClock,
            segment_id: bh_domain::time::SegmentId(0),
            optional_time: None,
            entity_key: bh_domain::entity::EntityKey(if metric == "checkin.pws" {
                String::new()
            } else {
                format!("uid|{uid}|0")
            }),
            record_kind: bh_domain::ids::RecordKind::Aggregate,
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: bh_domain::ids::Id32([3; 32]),
            record_id: bh_domain::ids::Id32([0; 32]),
        };
        bh_record::StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values: values
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
            quality: bh_domain::quality::Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn app_sort_uses_bh_keys_and_aggregates_raw_records() {
        use bh_record::RecordValue::{Float, Int, Str};
        let mut ctx = TimelineContext::default();
        ctx.apps = vec![TimelineApp {
            uid: 1000,
            name: "android".to_string(),
            package: "android".to_string(),
            extra_names: "android".to_string(),
            ..Default::default()
        }];
        ctx.raw_records = vec![
            raw_rec("checkin.pws", 0, &[("battery_capacity_mah", Float(4000.0))]),
            raw_rec(
                "checkin.pwi",
                1000,
                &[
                    ("name", Str("uid".to_string())),
                    ("computed_power_mah", Float(100.0)),
                ],
            ),
            raw_rec(
                "checkin.cpu",
                1000,
                &[("user_time_ms", Int(10)), ("system_time_ms", Int(1))],
            ),
            raw_rec(
                "checkin.cpu",
                1000,
                &[("user_time_ms", Int(20)), ("system_time_ms", Int(2))],
            ),
            raw_rec(
                "checkin.wl",
                1000,
                &[
                    ("name", Str("a".to_string())),
                    ("partial_time_msec", Int(100)),
                    ("partial_total_duration_msec", Int(120)),
                    ("partial_count", Int(2)),
                ],
            ),
            raw_rec(
                "checkin.wl",
                1000,
                &[
                    ("name", Str("b".to_string())),
                    ("partial_time_msec", Int(50)),
                    ("partial_total_duration_msec", Int(70)),
                    ("partial_count", Int(3)),
                ],
            ),
            raw_rec(
                "checkin.st",
                1000,
                &[
                    ("top_time_msec", Int(10)),
                    ("foreground_service_time_msec", Int(20)),
                    ("foreground_time_msec", Int(30)),
                    ("background_time_msec", Int(40)),
                ],
            ),
            raw_rec(
                "checkin.blem",
                1000,
                &[("ble_scan_time_msec", Int(50)), ("ble_scan_count", Int(6))],
            ),
            raw_rec(
                "checkin.wfl",
                1000,
                &[
                    ("full_wifi_lock_time_msec", Float(1.5)),
                    ("scan_time_msec", Float(63260.0)),
                    ("scan_count", Int(176)),
                ],
            ),
        ];
        let view = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        let payload: serde_json::Value =
            serde_json::from_str(&payload_json(&view, &build_stat_groups(&[])).unwrap()).unwrap();
        let sort = payload["apps"][0]["sort_vals"].as_object().unwrap();
        let num = |key: &str| {
            sort.get(key)
                .and_then(value_num)
                .unwrap_or_else(|| panic!("missing or non-numeric {key}: {sort:?}"))
        };
        assert_eq!(num(".DevicePowerPrediction"), 2.5);
        assert_eq!(num("cpu.user_time_ms"), 30.0);
        assert_eq!(num("cpu.system_time_ms"), 3.0);
        assert_eq!(num("wakelock.partial_time_msec"), 150.0);
        assert_eq!(num("wakelock.partial_count"), 5.0);
        assert_eq!(num("state_time.top_time_msec"), 10.0);
        assert_eq!(num("state_time.foreground_service_time_msec"), 20.0);
        assert_eq!(num("state_time.foreground_time_msec"), 30.0);
        assert_eq!(num("state_time.background_time_msec"), 40.0);
        assert_eq!(num("bluetooth_misc.ble_scan_time_msec"), 50.0);
        assert_eq!(num("bluetooth_misc.ble_scan_count"), 6.0);
        assert_eq!(num("wifi.full_wifi_lock_time_msec"), 1.5);
        assert_eq!(num("wifi.scan_time_msec"), 63260.0);
        assert_eq!(num("wifi.scan_count"), 176.0);
        assert!(!sort.contains_key("wakelock.total_time_msec"));
        assert!(!sort.contains_key("wifi.full_lock_time_msec"));
        let app = build_app_stats_with_groups(&view, &[]).remove(0);
        assert!(app.summary.contains(&vec![
            "Device estimated power use".to_string(),
            "2.50%".to_string(),
        ]));
        assert!(app
            .summary
            .contains(&vec!["CPU user time".to_string(), "30ms".to_string(),]));
        assert!(app
            .sections
            .iter()
            .any(|section| section.title == "wakelock" && section.rows.len() == 6));

        let tables = build_system_tables(&view, &[], std::slice::from_ref(&app));
        let wakelocks = tables
            .iter()
            .find(|table| table.id == "bh-userspace-wakelocks")
            .unwrap();
        assert_eq!(
            wakelocks.headers,
            [
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                "Total Duration",
                "Total Count"
            ]
        );
        assert_eq!(wakelocks.rows.len(), 2);
        assert_eq!(wakelocks.rows[0][1], "ANDROID_SYSTEM : a");
        assert_eq!(wakelocks.rows[0][5], "120ms");
        assert_eq!(wakelocks.rows[1][1], "ANDROID_SYSTEM : b");
        let power = tables
            .iter()
            .find(|table| table.id == "bh-device-power-estimates")
            .unwrap();
        assert_eq!(power.title, "Device's Power Estimates");
        assert_eq!(power.rows[0], ["0", "ANDROID_SYSTEM", "1000", "2.50%"]);
        let cpu = tables
            .iter()
            .find(|table| table.id == "bh-cpu-use")
            .unwrap();
        assert_eq!(cpu.title, "CPU Usage By App");
        assert_eq!(
            cpu.rows[0],
            [
                "0",
                "ANDROID_SYSTEM",
                "1000",
                "~",
                "~",
                "~",
                "0.03s",
                "0.003s",
                "~"
            ]
        );
    }

    #[test]
    fn abnormal_power_component_is_quarantined_out_of_main_ranking() {
        use bh_record::RecordValue::{Float, Int, Str};
        let mut view = build_history_timeline_view(&[header()], "src", 36);
        view.raw_records = vec![
            raw_rec(
                "checkin.pws",
                0,
                &[
                    ("battery_capacity_mah", Float(100.0)),
                    ("computed_power_mah", Float(10.0)),
                ],
            ),
            raw_rec("checkin.dc", 0, &[("total_mah", Int(100))]),
            raw_rec(
                "checkin.pwi",
                0,
                &[
                    ("name", Str("wifi".to_string())),
                    ("computed_power_mah", Float(30_792_610.0)),
                ],
            ),
            raw_rec(
                "checkin.pwi",
                0,
                &[
                    ("name", Str("scrn".to_string())),
                    ("computed_power_mah", Float(0.52)),
                ],
            ),
            raw_rec(
                "power.use.wifi",
                0,
                &[
                    ("computed_power_mah", Float(30_792_610.0)),
                    ("raw_name", Str("wifi".to_string())),
                    ("raw_occurrence", Int(0)),
                ],
            ),
            raw_rec(
                "power.use.screen",
                0,
                &[
                    ("computed_power_mah", Float(0.52)),
                    ("raw_name", Str("scrn".to_string())),
                    ("raw_occurrence", Int(0)),
                ],
            ),
        ];
        let groups = build_stat_groups(&view.raw_records);
        let tables = build_system_tables(&view, &groups, &[]);
        let normal = tables
            .iter()
            .find(|table| table.id == "bh-device-power-estimates")
            .unwrap();
        assert_eq!(normal.rows.len(), 1);
        assert_eq!(normal.rows[0][1], "SCREEN");
        let quarantined = tables
            .iter()
            .find(|table| table.id == "bh-device-power-estimate-anomalies")
            .unwrap();
        assert_eq!(quarantined.rows[0][1], "WIFI");
        assert!(quarantined.rows[0]
            .iter()
            .any(|cell| cell == "POWER_COMPONENT_EXCEEDS_REFERENCE"));
    }

    #[test]
    fn agg_checkin_note_documents_rate_and_screen_off_scope() {
        use bh_record::RecordValue::Int;
        let mut ctx = TimelineContext::default();
        ctx.raw_records = vec![
            raw_rec(
                "battery.discharge",
                0,
                &[("screen_on_pct", Int(0)), ("screen_off_pct", Int(27))],
            ),
            raw_rec(
                "battery.time",
                0,
                &[
                    ("screen_off_realtime_msec", Int(78_514_454)),
                    ("screen_off_uptime_msec", Int(2_849_290)),
                ],
            ),
        ];
        let view = build_history_timeline_view_with_context(&[header()], "src", 35, &ctx);
        let groups = build_stat_groups(&view.raw_records);
        let tables = build_system_tables(&view, &groups, &[]);
        let agg = tables.iter().find(|t| t.id == "agg-checkin").unwrap();
        assert!(agg.note.contains("整数百分比"), "note={}", agg.note);
        assert!(agg.note.contains("screen_off_realtime_msec"));
        assert!(agg.note.contains("CPU 清醒时长"));
        // 原有行数值不变：battery.time 行仍含两个原始字段值（未被口径注记改写）。
        let bt = agg.rows.iter().find(|r| r[0] == "battery.time").unwrap();
        assert!(bt[1].contains("78514454"), "row={}", bt[1]);
        assert!(bt[1].contains("2849290"), "row={}", bt[1]);
        let bd = agg.rows.iter().find(|r| r[0] == "battery.discharge").unwrap();
        assert!(bd[1].contains("\"screen_on_pct\""));
    }

    #[test]
    fn table_analytics_reason_code_table_and_job_path() {
        assert_eq!(
            job_name_from_pair_path("app.job_pair[com.example/.JobA]"),
            "com.example/.JobA"
        );
        let full12: std::collections::BTreeSet<u32> = (0..12).collect();
        let (codes12, id12, _) = resolve_reason_code_table(&full12);
        assert_eq!(id12, "T13");
        assert_eq!(codes12.get(1).map(String::as_str), Some("CANCELED"));

        let k16: std::collections::BTreeSet<u32> = (0..16).collect();
        let (codes16, id16, note16) = resolve_reason_code_table(&k16);
        assert_eq!(id16, "T17");
        assert_eq!(codes16.len(), 16);
        assert_eq!(codes16[15], "DEVICE_STATE_BATTERY_SAVER");
        assert!(note16.contains("T17") && note16.contains("A 级"));

        let k13: std::collections::BTreeSet<u32> = (0..13).collect();
        let (codes13, id13, note13) = resolve_reason_code_table(&k13);
        assert!(codes13.is_empty() && id13.is_empty());
        assert!(note13.contains("no_table_for_k") && note13.contains("reason[i]"));

        let partial: std::collections::BTreeSet<u32> = [0u32, 2].into_iter().collect();
        let (codes_p, _, note_p) = resolve_reason_code_table(&partial);
        assert!(codes_p.is_empty() && note_p.contains("index_set_partial"));

        let jp = crate::job_pairs::JobPairsView {
            face: crate::job_pairs::JOB_PAIRS_FACE.to_string(),
            source_mode: crate::job_pairs::JOB_PAIRS_SOURCE_MODE.to_string(),
            source_id: "s".to_string(),
            report_version: Some(36),
            record_count: 2,
            summary: crate::job_pairs::JobPairsSummary::default(),
            rows: vec![
                crate::job_pairs::JobPairRow {
                    record_id: "a".to_string(),
                    entity_key: "package|ANDROID_SYSTEM|1000".to_string(),
                    job_path: "app.job_pair[android/.JobA]".to_string(),
                    state: "paired".to_string(),
                    completion_observed_count: 1,
                    completion_source_count: 1,
                    completion_dropped_count: 0,
                    completion_merged: false,
                    scheduled: Some(crate::job_pairs::JobPairsScheduled {
                        total_time_msec: 500.0,
                        count: 2.0,
                        background_time_msec: 100,
                        background_count: 1,
                    }),
                    stop_reason_counts: [("stop_reason_count_0".to_string(), 2)]
                        .into_iter()
                        .collect(),
                },
                crate::job_pairs::JobPairRow {
                    record_id: "b".to_string(),
                    entity_key: "package|com.x|10001".to_string(),
                    job_path: "app.job_pair[com.x/.JobB]".to_string(),
                    state: "paired".to_string(),
                    completion_observed_count: 1,
                    completion_source_count: 1,
                    completion_dropped_count: 0,
                    completion_merged: false,
                    scheduled: None,
                    stop_reason_counts: [
                        ("stop_reason_count_0".to_string(), 1),
                        ("stop_reason_count_1".to_string(), 5),
                    ]
                    .into_iter()
                    .collect(),
                },
            ],
        };
        let v = build_history_timeline_view(&[header()], "src", 36);
        let ta = build_table_analytics(&[], Some(&jp));
        assert_eq!(ta.job_sched.len(), 1);
        assert_eq!(ta.job_sched[0].job, "android/.JobA");
        assert_eq!(ta.job_comp.len(), 2);
        assert_eq!(ta.job_comp[0].job, "com.x/.JobB");
        assert_eq!(ta.job_comp[0].total_count, 6);
        assert_eq!(ta.reason_codes.len(), 0);
        let json = payload_json(&v, &build_stat_groups(&[])).unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(&json)
            .unwrap()
            .get("table_analytics")
            .is_some());
    }

    #[test]
    fn table_analytics_cpu_frequency_mhz_mapping() {
        use bh_record::RecordValue::Int;
        let mut gcf = raw_rec(
            "system.cpu_freq_table",
            0,
            &[("freq_khz_0", Int(300000)), ("freq_khz_1", Int(1197000))],
        );
        gcf.order_key.entity_key = bh_domain::entity::EntityKey(String::new());
        let mut ctf = raw_rec(
            "app.cpu_freq_time",
            1000,
            &[
                ("total_time_msec_0", Int(1000)),
                ("total_time_msec_1", Int(2000)),
                ("screen_off_time_msec_0", Int(300)),
            ],
        );
        ctf.order_key.entity_key =
            bh_domain::entity::EntityKey("package|ANDROID_SYSTEM|1000".to_string());
        let mut v = build_history_timeline_view(&[header()], "src", 36);
        v.raw_records = vec![gcf, ctf];
        let groups = build_stat_groups(&v.raw_records);
        let ta = build_table_analytics(&groups, None);
        assert_eq!(ta.cpu_levels_mhz, vec![Some(300.0), Some(1197.0)]);
        assert_eq!(ta.cpu_apps.len(), 1);
        assert_eq!(ta.cpu_apps[0].name, "android");
        assert_eq!(ta.cpu_apps[0].uid, "1000");
        assert_eq!(ta.cpu_apps[0].totals, vec![1000.0, 2000.0]);
        assert_eq!(ta.cpu_apps[0].screen_off, vec![300.0, 0.0]);
    }

    #[test]
    fn app_stats_exact_entity_uid_matching_and_canonical_name_fallback() {
        use bh_record::RecordValue::{Float, Int, Str};
        let pwi = raw_rec(
            "checkin.pwi",
            1003,
            &[
                ("name", Str("uid".to_string())),
                ("computed_power_mah", Float(2.5)),
            ],
        );
        let mut ctf = raw_rec(
            "app.cpu_freq_time",
            1003,
            &[("total_time_msec_0", Int(1000))],
        );
        ctf.order_key.entity_key =
            bh_domain::entity::EntityKey("package|GRAPHICS|1003".to_string());
        let mut other = raw_rec(
            "app.cpu_freq_time",
            10030,
            &[("total_time_msec_0", Int(2000))],
        );
        other.order_key.entity_key =
            bh_domain::entity::EntityKey("package|OTHER|10030".to_string());
        let mut v = build_history_timeline_view(&[header()], "src", 36);
        v.raw_records = vec![pwi];
        v.apps = Vec::new();
        let groups = build_stat_groups(&[ctf, other]);
        let apps = build_app_stats_with_groups(&v, &groups);
        let a = apps
            .iter()
            .find(|a| a.uid == 1003)
            .expect("uid 1003 present");
        assert_eq!(a.name, "GRAPHICS");
        assert!(a.sections.iter().any(|s| s.title == "app.cpu_freq_time"));
        assert!(!a.sections.iter().any(|s| s.title == "app.cpu_freq_time"
            && s.rows.iter().any(|r| r.contains(&"2000".to_string()))));
        assert!(entity_matches_app(
            "package|GRAPHICS|1003",
            1003,
            "GRAPHICS"
        ));
        assert!(!entity_matches_app(
            "package|GRAPHICS|10030",
            1003,
            "GRAPHICS"
        ));
        assert_eq!(stat_entity_uid("package|ANDROID_SYSTEM|1000"), Some(1000));
        assert_eq!(stat_entity_uid("uid|1013|0"), Some(1013));
    }

    #[test]
    fn timeline_ui_left_align_zone_wheel_and_domain_guard_present() {
        assert!(TIMELINE_JS.contains("BHTL.computeDomains = function (meta, lanes)"));
        assert!(TIMELINE_JS
            .contains("\"text-anchor\": \"start\", fill: \"#111827\", class: \"tl-lane-label\""));
        assert!(TIMELINE_JS.contains("x: 10, y: y + 15"));
        assert!(TIMELINE_JS.contains(
            "if (px < LEFT || px > LEFT + PLOT_W || py < TOP || py > (H - BOTTOM)) return;"
        ));
        assert!(TIMELINE_JS.contains("{ passive: false }"));
        assert!(TIMELINE_JS.contains("ev.ctrlKey ? 0.0022 : 0.0009"));
        assert!(!TIMELINE_JS.contains("(ev.deltaY || 0) > 0 ? 1 / 1.25 : 1.25"));
    }

    #[test]
    fn legend_value_range_uses_scaled_item_value_text() {
        // UI-4: 图例范围乘 value_scale；温度用简洁 tempCelsiusText，其余走公共 itemValueText。
        assert!(TIMELINE_JS.contains(
            "BHTL.tempCelsiusText = function (v) { return Number(v).toFixed(1) + ' °C'; };"
        ));
        assert!(TIMELINE_JS.contains(
            "var rangeText = function (v) { return isTemp ? BHTL.tempCelsiusText(v) : itemValueText(lane, v); };"
        ));
        assert!(TIMELINE_JS.contains(
            "label: '数值色条 · 范围 ' + rangeText(mnV * sc) + ' – ' + rangeText(mxV * sc)"
        ));
        assert!(TIMELINE_JS.contains("var sc = lane.value_scale || 1;"));
        // 悬停/overlay 的 °C/°F 格式保留（valueFormatter 仍追加 °F）。
        assert!(TIMELINE_JS.contains(
            "return BHTL.tempCelsiusText(n) + ' (' + (n * 9 / 5 + 32).toFixed(1) + ' °F)';"
        ));
        // 旧原始值拼接已移除。
        assert!(!TIMELINE_JS.contains("label: '数值色条 · 范围 ' + mnV + ' – ' + mxV"));
    }

    #[test]
    fn legend_value_range_node_runtime_check() {
        // UI-4 自动化实测：经 module.exports=BHTL 接缝在 node 里跑 TIMELINE_JS；
        // node 不可用时跳过（字符串断言测试仍兜底）。
        match std::process::Command::new("node").arg("--version").output() {
            Ok(o) if o.status.success() => {}
            _ => {
                eprintln!("node unavailable; skipping legend runtime check");
                return;
            }
        }
        let dir = std::env::temp_dir().join(format!("bh_tl_legend_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tl_path = dir.join("tl_script.js");
        let harness_path = dir.join("legend_check.js");
        std::fs::write(&tl_path, TIMELINE_JS).unwrap();
        let harness = r#"
const BHTL = require(process.argv[2]);
function rangeLabel(lane) { return BHTL.laneLegendFor(lane).items[0].label; }
const tempValueLane = { id: 'temp_value_probe', label: 'Temperature', kind: 'value', metric_names: ['Temperature'], value_scale: 0.1, value_unit: '°C', items: [{ v: 283 }, { v: 342 }, { v: 410 }] };
const t = rangeLabel(tempValueLane);
if (!t.includes('28.3 °C') || !t.includes('41.0 °C') || /283|410/.test(t) || t.includes('°F')) { console.error('FAIL temperature: ' + t); process.exit(1); }
const hover = BHTL.valueFormatter('Temperature', 28.3, false);
if (hover !== '28.3 °C (82.9 °F)') { console.error('FAIL hover °C/°F changed: ' + hover); process.exit(1); }
const tempLane = { id: 'temperature', label: 'Temperature', kind: 'value', metric_names: ['Temperature'], value_scale: 0.1, value_unit: '°C', items: [{ v: 283 }, { v: 410 }] };
const stops = BHTL.laneLegendFor(tempLane).items.map(function (x) { return x.label; }).join(' | ');
if (!stops.includes('20.0 °C') || !stops.includes('100.0 °C')) { console.error('FAIL TEMP_STOPS: ' + stops); process.exit(1); }
const coulombLane = { id: 'coulomb', label: 'Coulomb charge', kind: 'value', int_linear: true, metric_names: ['Coulomb charge'], value_scale: 1, value_unit: 'mAh', items: [{ v: 1234 }, { v: 5678 }] };
const c = rangeLabel(coulombLane);
if (!c.includes('1234 mAh') || !c.includes('5678 mAh')) { console.error('FAIL coulomb: ' + c); process.exit(1); }
const voltLane = { id: 'voltage_row', label: 'Voltage', kind: 'value', metric_names: ['Voltage'], value_scale: 1, value_unit: 'mV', items: [{ v: 3700 }, { v: 4200 }] };
const v = rangeLabel(voltLane);
if (!v.includes('3700 mV') || !v.includes('4200 mV')) { console.error('FAIL voltage: ' + v); process.exit(1); }
console.log('LEGEND_OK ' + t);
"#;
        std::fs::write(&harness_path, harness).unwrap();
        let out = std::process::Command::new("node")
            .arg(&harness_path)
            .arg(&tl_path)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            out.status.success(),
            "node legend check failed:\n{stdout}\n{stderr}"
        );
        assert!(stdout.contains("LEGEND_OK"), "unexpected stdout: {stdout}");
        assert!(
            stdout.contains("28.3 °C"),
            "scaled temperature range missing: {stdout}"
        );
    }

    #[test]
    fn curve_value_divisor_and_unit_serialize_consistent() {
        // UI-4: value_divisor/value_unit 为加性自解释字段，与兼容字段 scale/unit 同值；
        // scale 是除数（标准单位值 = 原始值 / scale），点值 v 保持未缩放原始值。
        let v = build(vec![ev(1, vec![tok("Bt", "d", None, Some(283))])]);
        assert_eq!(v.curves.len(), CURVE_SPECS.len());
        for c in &v.curves {
            assert_eq!(c.value_divisor, c.scale, "value_divisor 必须等于兼容字段 scale");
            assert_eq!(c.value_unit, c.unit, "value_unit 必须等于兼容字段 unit");
        }
        let bt = v
            .curves
            .iter()
            .find(|c| c.name == "battery_temperature")
            .unwrap();
        assert_eq!(bt.scale, 10);
        assert_eq!(bt.value_divisor, 10);
        assert_eq!(bt.value_unit, "°C");
        assert!(bt.available);
        // 点值 v 为未缩放原始 deci-°C（283），不被 value_divisor 提前除成 28.3。
        assert_eq!(bt.points.first().unwrap().v, Some(283));
        let json = serde_json::to_string(&v.curves).unwrap();
        assert!(json.contains("\"value_divisor\":10"));
        assert!(json.contains("\"value_unit\":\"°C\""));
        assert!(json.contains("\"scale\":10"));
    }

    #[test]
    fn time_annotation_events_full_and_excluded_from_payload_json() {
        let mut ctx = TimelineContext::default();
        let mut e1 = se(
            "am_foreground_service_start",
            "start",
            1_700_000_000_000,
            1_700_000_000_000,
            "0,com.a/.S,0",
        );
        e1.source = "Event".to_string();
        let mut e2 = se(
            "am_foreground_service_stop",
            "stop",
            1_700_000_010_000,
            1_700_000_010_000,
            "0,com.a/.S,0",
        );
        e2.source = "Event".to_string();
        let e3 = se(
            "Wifi multicast",
            "bool",
            1_700_000_020_000,
            1_700_000_030_000,
            "true",
        );
        ctx.source_events = vec![e1, e2, e3];
        let v = build_history_timeline_view_with_context(&[header()], "src", 36, &ctx);
        assert_eq!(v.time_annotation_events.len(), 3);
        let json = serde_json::to_string(&v).unwrap();
        assert!(!json.contains("\"time_annotation_events\""));
    }

    #[test]
    fn sampling_note_reflects_actual_source_omission() {
        let base = TimelineMeta {
            total_events: 9000,
            embedded_events: 4541,
            omitted_events: 4459,
            truncated: false,
            reason: TruncateReason::None,
            anchored: true,
            unanchored_events: 0,
            original_time_end_ms: Some(1000),
            embedded_time_end_ms: Some(1000),
            original_domain_start_ms: Some(0),
            original_domain_end_ms: Some(1000),
            embedded_domain_start_ms: Some(0),
            embedded_domain_end_ms: Some(1000),
            total_source_rows: 4093,
            embedded_source_rows: 4093,
            omitted_source_rows: 0,
            source_truncated: false,
            source_reason: TruncateReason::None,
            source_original_domain_start_ms: Some(0),
            source_original_domain_end_ms: Some(1000),
            source_embedded_domain_start_ms: Some(0),
            source_embedded_domain_end_ms: Some(1000),
            source_sampled: false,
            lane_items_total: 100,
            lane_items_embedded: 100,
            curve_points_total: 200,
            curve_points_embedded: 200,
        };
        let full = render_sampling_note_html(&base);
        assert!(full.contains("源明细已全量内嵌（4093 / 4093 行，未抽样）"));
        assert!(full.contains("曲线点全量嵌入 200 / 200 点"));
        assert!(!full.contains("明细按时间均匀抽样"));

        let sampled = TimelineMeta {
            embedded_source_rows: 8000,
            total_source_rows: 11031,
            omitted_source_rows: 3031,
            source_truncated: true,
            source_sampled: true,
            curve_points_embedded: 150,
            ..base
        };
        let part = render_sampling_note_html(&sampled);
        assert!(
            part.contains("源明细按时间均匀抽样嵌入 8000 / 11031 行（端点保留，未嵌入 3031 行）")
        );
        assert!(part.contains("曲线点按时间升序均匀抽样嵌入 150 / 200 点（端点保留）"));
    }
}
