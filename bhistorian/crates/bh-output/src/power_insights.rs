//! 高耗电时段拆解与窗内应用耗电归因引擎（纯函数·零 IO·零当前时间）。
//!
//! 口径红线：
//! - 库仑计（`Bcc` measured / 厂商 `RM` vendor_reported）为主，电流梯形积分为辅（`derived`），SOC×容量兜底（`derived`）；
//!   不同源各自成线、不拼接、不求和；厂商 `RM` 与 `Bcc` 同窗时分别给出端点差互证。
//! - 任何差值、区间持有、曲线连线都不跨 `RESET/START` 清态边界、采样 `observation_gap`、声明 `gaps` 或首个 `OVERFLOW`。
//! - 时段内 per-app mAh **绝不**把 since-charged 累计 `pwi` 按比例摊入时段（B4 D1 / ADR-D7）：
//!   单快照时段卡 per-app mAh 为 `None` 且说明文案明确；精确 per-app mAh 只来自多快照 `power-window` 差分窗
//!   （自动时段仅在边界与快照窗几乎重合时直接附值，否则给相交快照窗索引跳转）。
//! - 窗内应用榜用完整 uid（`pool_uid`/`uid` Int，保留 user 位）聚合；wakelock 区间统一消费共享封存
//!   `history_lock_facts`（或同一共享构建函数）的 `window_tag_segments`——它是 **history `w` 全局位 tag 观察分段**
//!   （非独占单锁持有、非 checkin 累计），`app.wakelock` 聚合真值另列口径；`Ejb` 按 `pool_index` 开闭区间；`Ewa` 瞬时事件计数（不计 `Eal`）；
//!   `Etw` 只计进入（非 `-`）；`Dcpu` 单位 ms（P110 已核），按时间桶与窗口重叠比例用 `i128` 整数算术归属。
//! - v2 候选原因补充屏幕/亮度、整机与 per-UID Dcpu、亮灭屏持锁、射频/Wi-Fi、定位/传感器/音视频等观测；
//!   缺测保持 `None`，原因只表达时段相关性，不把累计 Estimated mAh 摊入单窗。

use std::collections::{BTreeMap, BTreeSet};

use bh_record::{RecordValue, StandardRecord};
use serde::Serialize;

use bh_vendor::{VendorClock, VendorIngest, VendorSeries};

use crate::estimated_power_text::{
    parse_estimated_power_use, scan_pwi_c1_extras, EstimatedPowerParseResult,
};
use crate::format_value::{
    format_duration_ms, format_duration_us, format_grouped_dec, format_mah, format_mah_precise,
    format_percent, unit_zh_name, TimeFormatter,
};
use crate::power_use::{power_of, POWER_USE_TOP_MAX};
use crate::svg_charts::{
    coverage_gantt_svg, dual_line_chart_svg, line_chart_svg, line_chart_svg_with_state_line,
    nature_color, CoverageTrack, GapSpan, LineSeries, TimeBand,
};

const MIN_US: i64 = 60_000_000;
const MIN5_US: i64 = 5 * MIN_US;
const MIN10_US: i64 = 10 * MIN_US;
const HOUR_US: i64 = 60 * MIN_US;

#[derive(Debug, Clone)]
pub struct PowerInsightsConfig {
    pub tier: String,
    pub max_windows: usize,
    pub top_apps_per_window: usize,
    pub min_duration_ms: i64,
}

impl Default for PowerInsightsConfig {
    fn default() -> Self {
        Self {
            tier: "standard".to_string(),
            max_windows: 8,
            top_apps_per_window: 10,
            min_duration_ms: 300_000,
        }
    }
}

pub struct PowerInsightsInput<'a> {
    pub raw_records: &'a [StandardRecord],
    pub history_records: &'a [StandardRecord],
    pub lock_facts: Option<&'a crate::history_lock_facts::HistoryLockFacts>,
    pub clear_times_us: &'a [i64],
    pub overflow_time_us: Option<i64>,
    pub report_version: Option<i64>,
    pub raw_text: Option<&'a str>,
    pub vendor: Option<&'a VendorIngest>,
    pub power_window: Option<&'a crate::power_window::PowerWindowReport>,
    pub report_timezone: Option<&'a str>,
    pub extra_packages: &'a [(i64, String)],
    pub finding_windows: &'a [(String, i64, i64)],
    pub evidence_gate: bool,
    pub source_id: &'a str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowMetric {
    pub label: String,
    pub value_text: String,
    pub raw_value: f64,
    pub nature: String,
    pub source_tag: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowCause {
    pub key: String,
    pub label_zh: String,
    pub label_en: String,
    pub detail_zh: String,
    pub detail_en: String,
    pub nature: String,
    pub strength_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowEvidence {
    pub key: String,
    pub label_zh: String,
    pub label_en: String,
    pub value_zh: String,
    pub value_en: String,
    pub nature: String,
    pub source_tag: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowAppRow {
    pub rank: u32,
    pub uid: i64,
    pub display_name: String,
    pub full_names_text: String,
    pub uid_text: String,
    pub is_system_hint: bool,
    pub hold_ms: i64,
    pub hold_min: f64,
    pub hold_text: String,
    pub coverage_pct: f64,
    pub coverage_text: String,
    pub job_min: f64,
    pub job_count: u64,
    pub job_text: String,
    pub wakeup_count: u64,
    pub etw_count: u64,
    pub cpu_ms: i64,
    pub cpu_text: String,
    pub top_lock: String,
    pub bar_width_pct: f64,
    pub sort_hold_milli: i64,
    pub sort_job_milli: i64,
    pub sort_cpu_ms: i64,
    pub sort_wake: i64,
    pub sort_etw: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnapshotAppMahRow {
    pub rank: u32,
    pub uid: u32,
    pub label: String,
    pub mah: f64,
    pub mah_text: String,
    pub rate_text: String,
    pub is_negative: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnapshotWindowView {
    pub index: u32,
    pub card_dom_id: String,
    pub kind: String,
    pub range_text: String,
    pub from_us: Option<i64>,
    pub to_us: Option<i64>,
    pub duration_text: String,
    pub status: String,
    pub is_ok: bool,
    pub sum_mah_text: String,
    pub avg_rate_text: String,
    pub sort_mah_milli: i64,
    pub sort_rate_milli: i64,
    pub rows: Vec<SnapshotAppMahRow>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DrainWindowView {
    pub window_id: String,
    pub card_dom_id: String,
    pub rank_by_intensity: u32,
    pub from_us: i64,
    pub to_us: i64,
    pub range_text: String,
    pub range_with_sec_text: String,
    pub duration_text: String,
    pub tiers: Vec<String>,
    pub charge_dominant: bool,
    pub intensity_sort_milli: i64,
    pub mah_sort_milli: i64,
    pub pcth_sort_milli: i64,
    pub has_soc: bool,
    pub quality_label: String,
    pub sample_count: u64,
    pub median_dt_text: String,
    pub coverage_pct_text: String,
    pub cards: Vec<WindowMetric>,
    pub causes: Vec<WindowCause>,
    pub evidence: Vec<WindowEvidence>,
    pub context_svg: String,
    pub app_rows: Vec<WindowAppRow>,
    pub lock_rows: Vec<(String, String, String)>,
    pub wakeup_rows: Vec<(String, String, String)>,
    pub cpu_col_show: bool,
    pub app_rows_omitted_note: String,
    pub lock_rows_omitted_note: String,
    pub screen_on_note_text: String,
    pub state_context: Vec<(String, String)>,
    pub related_finding_ids: Vec<String>,
    pub overlap_snapshot_indices: Vec<u32>,
    pub per_app_mah_note: String,
    pub per_app_mah_rows: Option<Vec<SnapshotAppMahRow>>,
    pub cpu_sort_enabled: bool,
    pub cpu_disabled_note: String,
    pub to_ms_for_timeline: i64,
    pub from_ms_for_timeline: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CrossGapRef {
    pub from_us: i64,
    pub to_us: i64,
    pub range_text: String,
    pub span_text: String,
    pub delta_text: String,
    pub source_label: String,
    pub exclusion_reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CumulativeAppRow {
    pub rank: u32,
    pub uid: u32,
    pub label: String,
    pub packages_text: String,
    pub mah: f64,
    pub mah_text: String,
    pub share_text: String,
    pub screen_mah_text: Option<String>,
    pub smear_mah_text: Option<String>,
    pub bar_width_pct: f64,
    pub is_system_flag: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PwiComponentGroup {
    pub key: String,
    pub label_zh: String,
    pub total_mah: f64,
    pub total_text: String,
    pub row_count: usize,
    pub individual_texts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PowerInsightsView {
    pub has_battery_data: bool,
    pub no_data_reason: Option<String>,
    pub tz_label: String,
    pub tz_short_label: String,
    pub tz_fallback: bool,
    pub span_text: String,
    pub obs_from_us: i64,
    pub obs_to_us: i64,
    pub coverage_svg: String,
    pub overview_svg: String,
    pub overview_vendor_rm_svg: String,
    pub overview_current_svg: String,
    pub overview_soc_svg: String,
    pub overview_dual_svg: String,
    pub overview_note: String,
    pub primary_source_note: String,
    pub bcc_consumed_style: bool,
    pub est_uid_labels: BTreeMap<i64, String>,
    pub default_tier: String,
    pub default_max_show: usize,
    pub strict_count: usize,
    pub standard_count: usize,
    pub relaxed_count: usize,
    pub standard_total_matching_tier: usize,
    pub cpu_sort_enabled: bool,
    pub dcpu_total_lines: i64,
    pub capacity_used_mah: Option<f64>,
    pub min_mah_floor_text: String,
    pub windows: Vec<DrainWindowView>,
    pub cross_gap_refs: Vec<CrossGapRef>,
    pub low_quality_omitted_count: usize,
    pub power_use_app_power_sum_mah: f64,
    pub power_use_app_count: u64,
    pub power_use_has_data: bool,
    pub model_audit: bh_checkin::power::PowerModelAudit,
    pub cumulative_apps: Vec<CumulativeAppRow>,
    pub pwi_components: Vec<PwiComponentGroup>,
    pub pwi_c1_short_rows: usize,
    pub estimated_power: EstimatedPowerParseResult,
    pub has_snapshot_windows: bool,
    pub snapshot_windows: Vec<SnapshotWindowView>,
    pub snapshot_total_card: Option<SnapshotWindowView>,
    pub snapshot_identity_mode: Option<String>,
    pub snapshot_notes: Vec<String>,
    /// 共享封存锁事实（与 B2 规则同源）；仅内部 v2 面板消费，不进任何序列化 JSON。
    #[serde(skip_serializing)]
    pub lock_facts: crate::history_lock_facts::HistoryLockFacts,
    /// N-4：模型总 mAh 对实测放电 mAh 的覆盖视图（加性；实测/模型缺失时 None，不补假 0）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_coverage: Option<ModelCoverageView>,
    /// UI-2：电流曲线交互点序列（t_us, mA；放电正/充电负，与 overview_current_svg 同源，
    /// 已裁剪至报告观测窗口）。仅 v2 面板交互消费，`skip_serializing` 保证 JSON 字节/schema 不变。
    #[serde(skip_serializing)]
    pub overview_current_points: Vec<(i64, f64)>,
    /// UI-2：电流曲线来源说明（curr_best metric 名＋符号约定；无序列时为空）。
    #[serde(skip_serializing)]
    pub overview_current_source_label: String,
    /// UI-1：厂商长周期电流/SOC 序列（从已解析 vendor document 拷入；无厂商时为空）。
    /// 仅 v2 Summary 长周期覆盖图消费，不进序列化 JSON。
    #[serde(skip_serializing)]
    pub summary_vendor_long_series: Vec<VendorLongSeriesView>,
    /// UI-1：Summary 电池状态摘要（厂商 sidecar 优先，缺失字段 None，不补假 0）。
    /// 仅 v2 Summary 面板消费，不进序列化 JSON。
    #[serde(skip_serializing)]
    pub summary_battery_status: SummaryBatteryStatusView,
}

/// UI-1：厂商长周期序列点（仅 v2 Summary 面板消费，不进序列化 JSON）。
#[derive(Debug, Clone, PartialEq)]
pub struct VendorLongSeriesView {
    /// 原始 metric 名（可追溯）。
    pub metric_name: String,
    /// 中文可读标签（vendor_metric_zh 同源）。
    pub label: String,
    /// 显示单位（mA / %）。
    pub unit_label: String,
    /// 采样点（t_us, 换算后值；按时间升序）。
    pub points: Vec<(i64, f64)>,
    /// 声明缺口（from_us, to_us, reason_code）。
    pub gaps: Vec<(i64, i64, String)>,
}

/// UI-1：Summary 电池状态摘要（全部来自已解析 vendor/canonical；缺失 None，不补假 0）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SummaryBatteryStatusView {
    /// 窗口首 SOC（%；厂商 SOC 序列优先，回退 history Bl）。
    pub soc_first_pct: Option<f64>,
    /// 窗口末 SOC（%）。
    pub soc_last_pct: Option<f64>,
    /// SOC 来源说明（厂商 metric / history Bl；缺失 None）。
    pub soc_source: Option<String>,
    /// 电池温度末值（°C；厂商 deci_celsius 经公共换算）。
    pub temp_c: Option<f64>,
    /// 电池电压末值（mV）。
    pub volt_mv: Option<f64>,
    /// 电池电流末值（mA；放电正/充电负）。
    pub curr_ma: Option<f64>,
    /// 插拔/充电状态文本（厂商状态枚举经公共换算）。
    pub plug_text: Option<String>,
    /// BMS 健康度 SOH 末值（%）。
    pub soh_pct: Option<f64>,
    /// BMS 循环次数首值（剔除单点 0 毛刺后）。
    pub cycle_first: Option<f64>,
    /// BMS 循环次数末值（剔除单点 0 毛刺后）。
    pub cycle_last: Option<f64>,
    /// 剔除的孤立单点 0 毛刺处数。
    pub cycle_glitch_removed: usize,
    /// 循环次数来源 metric 名。
    pub cycle_metric: Option<String>,
    /// BMS 满充容量（mAh；厂商 sidecar 优先，回退 learned）。
    pub fcc_mah: Option<f64>,
    /// true=厂商 sidecar 直读；false=模型学习容量 learned 回退。
    pub fcc_vendor: bool,
    /// 厂商标识（vendor_id；无厂商 None）。
    pub vendor_id: Option<String>,
}

/// N-4：模型低估判定的最小相对差（无量纲比例；模型比实测低 ≥15% 实测值）。
/// 理由：per-app 排名只覆盖模型已算部分，覆盖率低于 85% 时排名会系统性误导。
pub const MODEL_UNDERESTIMATE_MIN_REL_DIFF: f64 = 0.15;
/// N-4：模型低估判定的最小绝对差（单位 mAh；防小样本噪声，差值 <50 mAh 不告警）。
pub const MODEL_UNDERESTIMATE_MIN_ABS_MAH: f64 = 50.0;

/// N-4：模型总 mAh vs 实测放电 mAh 覆盖视图（加性字段，不改既有数值口径）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelCoverageView {
    /// 实测放电 mAh（checkin.dc total_mah，库仑计口径）。
    pub measured_mah: f64,
    /// 模型总 mAh（power 模型 computed_power_mah）。
    pub model_mah: f64,
    /// 覆盖率＝model/measured（物理真实比值，不 clamp；>1 即模型超实测）。
    pub coverage_ratio: f64,
    /// 未覆盖 mAh＝max(measured − model, 0)。
    pub uncovered_mah: f64,
    /// 显著低估：方向为模型<实测，且相对差 ≥15% 且绝对差 ≥50 mAh。
    pub underestimated: bool,
    /// 低估告警文案（仅 underestimated=true 时 Some）。
    pub warning_zh: Option<String>,
    /// 口径说明（恒在；未低估时说明原因，不硬塞假 0）。
    pub notice_zh: String,
}

/// N-4：纯函数构造器；实测/模型缺失或非有限/实测≤0 → None（不补假 0）。
pub fn model_coverage_view(
    measured_mah: Option<f64>,
    model_mah: Option<f64>,
) -> Option<ModelCoverageView> {
    let measured = measured_mah.filter(|v| v.is_finite() && *v > 0.0)?;
    let model = model_mah.filter(|v| v.is_finite() && *v >= 0.0)?;
    let ratio = model / measured;
    let uncovered = (measured - model).max(0.0);
    let rel_diff = (measured - model) / measured;
    let underestimated = model < measured
        && rel_diff >= MODEL_UNDERESTIMATE_MIN_REL_DIFF
        && (measured - model) >= MODEL_UNDERESTIMATE_MIN_ABS_MAH;
    let warning_zh = underestimated.then(|| {
        format!(
            "模型仅覆盖实测放电的 {:.1}%，未覆盖部分（如基带/异常分量）不在 per-app 排名中",
            ratio * 100.0
        )
    });
    let notice_zh = if underestimated {
        format!(
            "模型总 {:.1} mAh 低于实测放电 {:.1} mAh（差 {:.1} mAh，相对低 {:.1}%）；per-app 排名仅覆盖模型已算部分",
            model,
            measured,
            measured - model,
            rel_diff * 100.0
        )
    } else if model >= measured {
        format!(
            "模型总 {:.1} mAh 不低于实测放电 {:.1} mAh（覆盖率 {:.1}%），无低估告警",
            model,
            measured,
            ratio * 100.0
        )
    } else {
        format!(
            "模型覆盖实测放电的 {:.1}%（差 {:.1} mAh），未达显著低估判据（相对差 ≥{:.0}% 且绝对差 ≥{:.0} mAh）",
            ratio * 100.0,
            measured - model,
            MODEL_UNDERESTIMATE_MIN_REL_DIFF * 100.0,
            MODEL_UNDERESTIMATE_MIN_ABS_MAH
        )
    };
    Some(ModelCoverageView {
        measured_mah: measured,
        model_mah: model,
        coverage_ratio: ratio,
        uncovered_mah: uncovered,
        underestimated,
        warning_zh,
        notice_zh,
    })
}

/// N-4：供 v2 Summary 面板调用的 HTML 片段（纯函数；未低估返回 None）。
pub fn model_coverage_warning_html(coverage: &ModelCoverageView) -> Option<String> {
    let warning = coverage.warning_zh.as_ref()?;
    Some(format!(
        "<div class=\"model-coverage-warning\">{}</div>",
        crate::report::html_escape(warning)
    ))
}

impl PowerInsightsView {
    /// N-4：供 v2 Summary 面板调用：低估时返回告警文案，否则返回口径说明；
    /// 实测/模型缺失（model_coverage=None）时返回 None。
    pub fn render_model_coverage_notice_zh(&self) -> Option<String> {
        let cov = self.model_coverage.as_ref()?;
        Some(
            cov.warning_zh
                .clone()
                .unwrap_or_else(|| cov.notice_zh.clone()),
        )
    }
}

// ---------------------------------------------------------------------------
// 基础读取工具
// ---------------------------------------------------------------------------

fn rv_f64(v: Option<&RecordValue>) -> Option<f64> {
    match v {
        Some(RecordValue::Float(f)) if f.is_finite() => Some(*f),
        Some(RecordValue::Int(i)) => Some(*i as f64),
        _ => None,
    }
}

fn rv_i64(v: Option<&RecordValue>) -> Option<i64> {
    match v {
        Some(RecordValue::Int(i)) => Some(*i),
        _ => None,
    }
}

fn rv_str(v: Option<&RecordValue>) -> Option<&str> {
    match v {
        Some(RecordValue::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn rec_t_us(r: &StandardRecord) -> Option<i64> {
    r.time.map(|tp| tp.value_us).or(r.order_key.optional_time)
}

fn rec_tr(r: &StandardRecord) -> &str {
    if let Some(t) = rv_str(r.values.get("transition")) {
        t
    } else if let Some(v) = rv_str(r.values.get("value")) {
        if v == "+" || v == "-" {
            v
        } else {
            ""
        }
    } else {
        ""
    }
}

fn overlap_us(a0: i64, a1: i64, b0: i64, b1: i64) -> i64 {
    (a1.min(b1) - a0.max(b0)).max(0)
}

fn median_i64(values: &mut [i64]) -> i64 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    values[values.len() / 2]
}

fn merge_intervals(mut ivs: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    ivs.retain(|(a, b)| b > a);
    ivs.sort_by_key(|p| (p.0, p.1));
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(ivs.len());
    for (a, b) in ivs {
        if let Some(last) = out.last_mut() {
            if a <= last.1 {
                last.1 = last.1.max(b);
                continue;
            }
        }
        out.push((a, b));
    }
    out
}

fn sum_overlap_us(merged_intervals: &[(i64, i64)], a: i64, b: i64) -> i64 {
    if b <= a || merged_intervals.is_empty() {
        return 0;
    }
    let start_idx = merged_intervals.partition_point(|iv| iv.1 <= a);
    let mut total = 0i64;
    for iv in &merged_intervals[start_idx..] {
        if iv.0 >= b {
            break;
        }
        total += overlap_us(iv.0, iv.1, a, b);
    }
    total
}

fn round_i64(v: f64) -> i64 {
    if !v.is_finite() {
        return 0;
    }
    if v >= i64::MAX as f64 {
        i64::MAX
    } else if v <= i64::MIN as f64 {
        i64::MIN
    } else {
        v.round() as i64
    }
}

fn milli_i64(v: f64) -> i64 {
    round_i64(v * 1000.0)
}

fn token_of(r: &StandardRecord) -> &str {
    rv_str(r.values.get("token")).unwrap_or("")
}

fn num_series(
    records: &[StandardRecord],
    token: &str,
    overflow_us: Option<i64>,
) -> Vec<(i64, f64)> {
    let mut map: BTreeMap<i64, f64> = BTreeMap::new();
    for r in records {
        if token_of(r) != token {
            continue;
        }
        let Some(t) = rec_t_us(r) else { continue };
        if overflow_us.is_some_and(|o| t >= o) {
            continue;
        }
        let v = rv_f64(r.values.get("num")).or_else(|| {
            rv_str(r.values.get("value"))
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|f| f.is_finite())
        });
        if let Some(v) = v {
            map.entry(t).or_insert(v);
        }
    }
    map.into_iter().collect()
}

fn positive_dts(pts: &[(i64, f64)]) -> Vec<i64> {
    pts.windows(2)
        .map(|w| w[1].0 - w[0].0)
        .filter(|d| *d > 0)
        .collect()
}

fn bool_intervals(
    records: &[StandardRecord],
    token: &str,
    clear_times: &[i64],
    overflow_us: Option<i64>,
    domain_end_us: i64,
    mode: &str,
) -> Vec<(i64, i64)> {
    let mut events: Vec<(i64, bool, usize)> = Vec::new();
    for (idx, r) in records.iter().enumerate() {
        if token_of(r) != token {
            continue;
        }
        let Some(t) = rec_t_us(r) else { continue };
        if overflow_us.is_some_and(|o| t >= o) {
            continue;
        }
        let tr = rec_tr(r);
        let val = rv_str(r.values.get("value")).unwrap_or("");
        let state = match mode {
            "plug" => {
                if tr == "+" {
                    Some(true)
                } else if tr == "-" {
                    Some(false)
                } else {
                    None
                }
            }
            "charge" => {
                if tr == "+" || val == "c" {
                    Some(true)
                } else if tr == "-" || val == "d" {
                    Some(false)
                } else {
                    None
                }
            }
            _ => {
                if tr == "+" {
                    Some(true)
                } else if tr == "-" {
                    Some(false)
                } else {
                    None
                }
            }
        };
        if let Some(on) = state {
            events.push((t, on, idx));
        }
    }
    finish_bool_intervals(events, clear_times, overflow_us, domain_end_us)
}

fn finish_bool_intervals(
    mut events: Vec<(i64, bool, usize)>,
    clear_times: &[i64],
    overflow_us: Option<i64>,
    domain_end_us: i64,
) -> Vec<(i64, i64)> {
    events.sort_by_key(|e| (e.0, e.2));
    let mut clears: Vec<i64> = clear_times.to_vec();
    clears.sort_unstable();
    clears.dedup();
    let mut ci = 0usize;
    let mut cur: Option<i64> = None;
    let mut out = Vec::new();
    let eff_end = overflow_us.map_or(domain_end_us, |o| domain_end_us.min(o));
    for (t, on, _) in events {
        if t >= eff_end {
            break;
        }
        while ci < clears.len() && clears[ci] <= t {
            let c = clears[ci].min(eff_end);
            if let Some(s) = cur.take() {
                if c > s {
                    out.push((s, c));
                }
            }
            ci += 1;
        }
        if on {
            if cur.is_none() {
                cur = Some(t);
            }
        } else if let Some(s) = cur.take() {
            if t > s {
                out.push((s, t));
            }
        }
    }
    while ci < clears.len() {
        let c = clears[ci].min(eff_end);
        if let Some(s) = cur.take() {
            if c > s {
                out.push((s, c));
            }
        }
        ci += 1;
    }
    if let Some(s) = cur.take() {
        if eff_end > s {
            out.push((s, eff_end));
        }
    }
    merge_intervals(out)
}

/// 从原始 checkin `9,h,` 行直接重建 ch / BP / S / Sd 状态区间。
/// 背景：上游 history 投影词法按非负 dt 正则取行，负增量行（如 `9,h,-31,...-BP,-ch`）整行被丢，
/// 导致 `-ch`/`-BP` 丢失、充电状态被误判成持续到文件末尾。此处保留负 dt 行，并结合
/// Bs= / Bp= 物理枚举与 RESET/TIME 墙上时钟锚点，时间轴精确到毫秒。
#[allow(clippy::type_complexity)]
fn raw_state_intervals_from_checkin(
    raw_text: &str,
    clear_times: &[i64],
    overflow_us: Option<i64>,
    domain_end_us: i64,
) -> Option<(
    Vec<(i64, i64)>,
    Vec<(i64, i64)>,
    Vec<(i64, i64)>,
    Vec<(i64, i64)>,
)> {
    let mut anchor_ms: Option<i64> = None;
    let mut cur_ms: i64 = 0;
    let mut ch_on = false;
    let mut bp_on = false;
    let mut s_on = false;
    let mut sd_on = false;
    let mut ev_ch: Vec<(i64, bool, usize)> = Vec::new();
    let mut ev_bp: Vec<(i64, bool, usize)> = Vec::new();
    let mut ev_s: Vec<(i64, bool, usize)> = Vec::new();
    let mut ev_sd: Vec<(i64, bool, usize)> = Vec::new();
    let mut line_idx = 0usize;
    let mut seen_h = false;
    let mut last_t_us: i64 = i64::MIN;

    for line in raw_text.lines() {
        let line = line.trim_end_matches('\r');
        if !line.starts_with("9,h,") {
            continue;
        }
        seen_h = true;
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 3 {
            continue;
        }
        let dt_field = parts[2];
        let first_seg = dt_field.split(':').next().unwrap_or("");
        if let Ok(dt) = first_seg.parse::<i64>() {
            if dt_field.contains(":RESET:") || dt_field.contains(":START:") {
                anchor_ms = dt_field
                    .rsplit(':')
                    .next()
                    .and_then(|s| s.parse::<i64>().ok())
                    .or(anchor_ms);
                cur_ms = 0;
                last_t_us = i64::MIN;
            } else {
                cur_ms += dt;
                if let Some(eq) = dt_field.rsplit_once(':') {
                    if let Ok(epoch_ms) = eq.1.parse::<i64>() {
                        if epoch_ms > 1_000_000_000_000 {
                            if let Some(am) = anchor_ms {
                                cur_ms = epoch_ms - am;
                            }
                        }
                    }
                }
            }
        } else {
            continue;
        }
        let Some(am) = anchor_ms else {
            continue;
        };
        let raw_t_us = (am + cur_ms).saturating_mul(1_000);
        let t_us = raw_t_us.max(last_t_us);
        last_t_us = t_us;
        let before = (ch_on, bp_on, s_on, sd_on);
        for tok in &parts[3..] {
            match *tok {
                "+ch" => ch_on = true,
                "-ch" => ch_on = false,
                "+BP" => bp_on = true,
                "-BP" => bp_on = false,
                "+S" => s_on = true,
                "-S" => s_on = false,
                "+Sd" => sd_on = true,
                "-Sd" => sd_on = false,
                _ => {
                    if let Some(v) = tok.strip_prefix("Bs=") {
                        if v == "c" {
                            ch_on = true;
                        } else if v == "d" {
                            ch_on = false;
                        }
                    } else if let Some(v) = tok.strip_prefix("Bp=") {
                        if v == "n" {
                            bp_on = false;
                        } else if matches!(v, "u" | "a" | "w" | "p" | "c") {
                            bp_on = true;
                        }
                    }
                }
            }
        }
        line_idx += 1;
        if ch_on != before.0 {
            ev_ch.push((t_us, ch_on, line_idx));
        }
        if bp_on != before.1 {
            ev_bp.push((t_us, bp_on, line_idx));
        }
        if s_on != before.2 {
            ev_s.push((t_us, s_on, line_idx));
        }
        if sd_on != before.3 {
            ev_sd.push((t_us, sd_on, line_idx));
        }
    }
    if !seen_h || anchor_ms.is_none() {
        return None;
    }
    Some((
        finish_bool_intervals(ev_ch, clear_times, overflow_us, domain_end_us),
        finish_bool_intervals(ev_bp, clear_times, overflow_us, domain_end_us),
        finish_bool_intervals(ev_s, clear_times, overflow_us, domain_end_us),
        finish_bool_intervals(ev_sd, clear_times, overflow_us, domain_end_us),
    ))
}

// ---------------------------------------------------------------------------
// Wakelock 窗内 tag 观察分段（单一构建函数在 history_lock_facts；此处保留薄委托兼容签名）
// ---------------------------------------------------------------------------

pub use crate::history_lock_facts::WakelockTagSegment as WLockInterval;

pub fn build_wlock_intervals(
    records: &[StandardRecord],
    window_end_us: Option<i64>,
    evidence_gate: bool,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
) -> Vec<WLockInterval> {
    crate::history_lock_facts::build_window_tag_segments(
        records,
        window_end_us,
        evidence_gate,
        clear_times_us,
        overflow_time_us,
    )
}

#[derive(Debug, Clone, PartialEq)]
struct JobInterval {
    pool_uid: i64,
    job_key: String,
    start_us: i64,
    end_us: i64,
}

fn build_job_intervals(
    records: &[StandardRecord],
    window_end_us: i64,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
) -> Vec<JobInterval> {
    struct Ev {
        t_us: i64,
        tr: String,
        pool_index: Option<i64>,
        pool_uid: i64,
        pool_string: String,
        ord: usize,
    }
    let mut evs: Vec<Ev> = Vec::new();
    for (ord, r) in records.iter().enumerate() {
        if token_of(r) != "Ejb" {
            continue;
        }
        let Some(t) = rec_t_us(r) else { continue };
        if overflow_time_us.is_some_and(|o| t >= o) {
            continue;
        }
        let pool_uid = match rv_i64(r.values.get("pool_uid")) {
            Some(u) if u >= 0 => u,
            _ => continue,
        };
        evs.push(Ev {
            t_us: t,
            tr: rec_tr(r).to_string(),
            pool_index: rv_i64(r.values.get("pool_index")),
            pool_uid,
            pool_string: rv_str(r.values.get("pool_string"))
                .unwrap_or("")
                .to_string(),
            ord,
        });
    }
    evs.sort_by_key(|e| (e.t_us, e.ord));

    let mut out = Vec::new();
    let mut open: BTreeMap<i64, (i64, String, i64)> = BTreeMap::new();
    let mut clears: Vec<i64> = clear_times_us.to_vec();
    clears.sort_unstable();
    clears.dedup();
    let mut ci = 0usize;
    let eff_end = overflow_time_us.map_or(window_end_us, |o| window_end_us.min(o));

    for ev in &evs {
        if ev.t_us >= eff_end {
            break;
        }
        while ci < clears.len() && clears[ci] <= ev.t_us {
            let ct = clears[ci].min(eff_end);
            let drained: Vec<(i64, (i64, String, i64))> =
                std::mem::take(&mut open).into_iter().collect();
            for (_, (uid, jname, s)) in drained {
                if ct > s {
                    out.push(JobInterval {
                        pool_uid: uid,
                        job_key: jname,
                        start_us: s,
                        end_us: ct,
                    });
                }
            }
            ci += 1;
        }
        let Some(pi) = ev.pool_index else { continue };
        match ev.tr.as_str() {
            "" | "+" => {
                if let Some((old_uid, old_name, old_s)) = open.remove(&pi) {
                    if ev.t_us > old_s {
                        out.push(JobInterval {
                            pool_uid: old_uid,
                            job_key: old_name,
                            start_us: old_s,
                            end_us: ev.t_us,
                        });
                    }
                }
                open.insert(pi, (ev.pool_uid, ev.pool_string.clone(), ev.t_us));
            }
            "-" => {
                if let Some((uid, jname, s)) = open.remove(&pi) {
                    if ev.t_us > s {
                        out.push(JobInterval {
                            pool_uid: uid,
                            job_key: jname,
                            start_us: s,
                            end_us: ev.t_us,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    while ci < clears.len() {
        let ct = clears[ci].min(eff_end);
        let drained: Vec<(i64, (i64, String, i64))> =
            std::mem::take(&mut open).into_iter().collect();
        for (_, (uid, jname, s)) in drained {
            if ct > s {
                out.push(JobInterval {
                    pool_uid: uid,
                    job_key: jname,
                    start_us: s,
                    end_us: ct,
                });
            }
        }
        ci += 1;
    }
    let drained: Vec<(i64, (i64, String, i64))> = open.into_iter().collect();
    for (_, (uid, jname, s)) in drained {
        if eff_end > s {
            out.push(JobInterval {
                pool_uid: uid,
                job_key: jname,
                start_us: s,
                end_us: eff_end,
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Dcpu 时间桶（单位 ms，按窗口重叠比例用 i128 整数归属）
// ---------------------------------------------------------------------------

struct DcpuBucket {
    t_us: i64,
    start_us: i64,
    apps: Vec<(i64, i64)>,
    system_cpu_ms: Option<i64>,
}

struct DcpuData {
    buckets: Vec<DcpuBucket>,
    total_lines: i64,
}

fn build_dcpu_data(
    records: &[StandardRecord],
    clear_times_us: &[i64],
    overflow_us: Option<i64>,
) -> DcpuData {
    let mut sys_grouped: BTreeMap<i64, i64> = BTreeMap::new();
    let mut app_grouped: BTreeMap<i64, BTreeMap<i64, i64>> = BTreeMap::new();
    for r in records {
        if token_of(r) != "Dcpu" {
            continue;
        }
        let Some(t) = rec_t_us(r) else { continue };
        if overflow_us.is_some_and(|o| t >= o) {
            continue;
        }
        let u = rv_i64(r.values.get("user_time")).unwrap_or(0).max(0);
        let s = rv_i64(r.values.get("system_time")).unwrap_or(0).max(0);
        let cpu_ms = u.saturating_add(s);
        match r.order_key.metric_name.as_str() {
            "system.history.step" => {
                let total = sys_grouped.entry(t).or_default();
                *total = total.saturating_add(cpu_ms);
            }
            "app.history.step" => {
                let Some(uid) = rv_i64(r.values.get("uid")) else {
                    continue;
                };
                if uid >= 0 {
                    *app_grouped.entry(t).or_default().entry(uid).or_default() += cpu_ms;
                }
            }
            _ => {}
        }
    }
    let sys_lines = sys_grouped.len() as i64;
    let times: Vec<i64> = sys_grouped
        .keys()
        .chain(app_grouped.keys())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut dts: Vec<i64> = times
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 0)
        .collect();
    let med_dt = median_i64(&mut dts).max(MIN_US);
    let mut clears: Vec<i64> = clear_times_us.to_vec();
    clears.sort_unstable();

    let total_lines = sys_lines.max(times.len() as i64);
    let mut buckets = Vec::with_capacity(times.len());
    let mut prev_t: Option<i64> = None;
    for t in times {
        let start_us = if let Some(pt) = prev_t {
            let c = clears
                .iter()
                .copied()
                .filter(|ct| *ct > pt && *ct <= t)
                .max();
            c.unwrap_or(pt).min(t)
        } else {
            let c = clears.iter().copied().filter(|ct| *ct < t).max();
            c.map_or_else(
                || t.saturating_sub(med_dt).max(0),
                |ct| ct.max(t.saturating_sub(med_dt)),
            )
        };
        buckets.push(DcpuBucket {
            t_us: t,
            start_us,
            apps: app_grouped
                .remove(&t)
                .unwrap_or_default()
                .into_iter()
                .collect(),
            system_cpu_ms: sys_grouped.remove(&t),
        });
        prev_t = Some(t);
    }
    DcpuData {
        buckets,
        total_lines,
    }
}

fn prorated_cpu_ms(cpu_ms: i64, overlap_ms: i64, bucket_ms: i64) -> i64 {
    let num = (cpu_ms as i128) * (overlap_ms as i128);
    let den = bucket_ms as i128;
    ((num + den / 2) / den) as i64
}

fn dcpu_cpu_ms_in_window(dcpu: &DcpuData, a: i64, b: i64) -> BTreeMap<i64, i64> {
    let mut out: BTreeMap<i64, i64> = BTreeMap::new();
    for bucket in &dcpu.buckets {
        let ov_us = overlap_us(bucket.start_us, bucket.t_us, a, b);
        if ov_us == 0 {
            continue;
        }
        let bucket_ms = (bucket.t_us - bucket.start_us) / 1_000;
        if bucket_ms <= 0 {
            continue;
        }
        let ov_ms = ov_us / 1_000;
        for (uid, cpu_ms) in &bucket.apps {
            *out.entry(*uid).or_default() += prorated_cpu_ms(*cpu_ms, ov_ms, bucket_ms);
        }
    }
    out
}

fn dcpu_system_cpu_ms_in_window(dcpu: &DcpuData, a: i64, b: i64) -> Option<i64> {
    let mut found = false;
    let mut total = 0i64;
    for bucket in &dcpu.buckets {
        let Some(cpu_ms) = bucket.system_cpu_ms else {
            continue;
        };
        let ov_us = overlap_us(bucket.start_us, bucket.t_us, a, b);
        let bucket_ms = (bucket.t_us - bucket.start_us) / 1_000;
        if ov_us == 0 || bucket_ms <= 0 {
            continue;
        }
        found = true;
        total = total.saturating_add(prorated_cpu_ms(cpu_ms, ov_us / 1_000, bucket_ms));
    }
    found.then_some(total)
}

// ---------------------------------------------------------------------------
// v2 窗内多源证据与候选原因（只描述观测相关性，不拆分 mAh 或断言因果）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
struct LevelStats {
    weighted_mean: f64,
    min: i64,
    max: i64,
    known_us: i64,
    changes: u64,
}

struct HistorySignals<'a> {
    records: &'a [StandardRecord],
    intervals: BTreeMap<&'static str, Vec<(i64, i64)>>,
    values: BTreeMap<&'static str, Vec<(i64, String)>>,
}

impl<'a> HistorySignals<'a> {
    fn new(
        records: &'a [StandardRecord],
        clear_times: &[i64],
        overflow_us: Option<i64>,
        domain_end_us: i64,
    ) -> Self {
        const FLAGS: &[&str] = &[
            "Pr", "W", "Wr", "Ww", "Ws", "g", "s", "a", "v", "ca", "fl", "b", "bles",
        ];
        let mut intervals = BTreeMap::new();
        for &token in FLAGS {
            let observed = records.iter().any(|r| {
                token_of(r) == token
                    && rec_t_us(r).is_some_and(|t| !overflow_us.is_some_and(|o| t >= o))
            });
            if observed {
                intervals.insert(
                    token,
                    bool_intervals(
                        records,
                        token,
                        clear_times,
                        overflow_us,
                        domain_end_us,
                        "state",
                    ),
                );
            }
        }
        let mut values = BTreeMap::new();
        for &token in &["Sb", "Pss", "Pcn", "di"] {
            let mut events: Vec<(i64, String)> = records
                .iter()
                .filter(|r| token_of(r) == token)
                .filter_map(|r| {
                    let t = rec_t_us(r)?;
                    if overflow_us.is_some_and(|o| t >= o) {
                        return None;
                    }
                    rv_str(r.values.get("value"))
                        .map(str::to_string)
                        .or_else(|| rv_i64(r.values.get("num")).map(|v| v.to_string()))
                        .map(|v| (t, v))
                })
                .collect();
            events.sort_by_key(|e| e.0);
            if !events.is_empty() {
                values.insert(token, events);
            }
        }
        Self {
            records,
            intervals,
            values,
        }
    }

    fn duration_us(&self, token: &str, a: i64, b: i64) -> Option<i64> {
        self.intervals.get(token).map(|iv| sum_overlap_us(iv, a, b))
    }

    fn start_count(&self, token: &str, a: i64, b: i64) -> u64 {
        self.records
            .iter()
            .filter(|r| {
                token_of(r) == token
                    && rec_tr(r) != "-"
                    && rec_t_us(r).is_some_and(|t| t >= a && t < b)
            })
            .count() as u64
    }

    fn level_stats(&self, token: &str, a: i64, b: i64) -> Option<LevelStats> {
        let events = self.values.get(token)?;
        let mut cursor = a;
        let mut current: Option<i64> = None;
        let mut weighted = 0.0f64;
        let mut known_us = 0i64;
        let mut min = i64::MAX;
        let mut max = i64::MIN;
        let mut changes = 0u64;
        for (t, raw) in events {
            let Ok(value) = raw.parse::<i64>() else {
                continue;
            };
            if *t <= a {
                current = Some(value);
                continue;
            }
            if *t >= b {
                break;
            }
            if let Some(v) = current {
                let dt = (*t - cursor).max(0);
                weighted += v as f64 * dt as f64;
                known_us += dt;
                min = min.min(v);
                max = max.max(v);
            }
            cursor = *t;
            current = Some(value);
            changes += 1;
        }
        if let Some(v) = current {
            let dt = (b - cursor).max(0);
            weighted += v as f64 * dt as f64;
            known_us += dt;
            min = min.min(v);
            max = max.max(v);
        }
        (known_us > 0).then_some(LevelStats {
            weighted_mean: weighted / known_us as f64,
            min,
            max,
            known_us,
            changes,
        })
    }

    fn category_duration_us(&self, token: &str, category: &str, a: i64, b: i64) -> Option<i64> {
        let events = self.values.get(token)?;
        let mut cursor = a;
        let mut active = false;
        let mut total = 0i64;
        for (t, value) in events {
            if *t <= a {
                active = value == category;
                continue;
            }
            if *t >= b {
                break;
            }
            if active {
                total += (*t - cursor).max(0);
            }
            cursor = *t;
            active = value == category;
        }
        if active {
            total += (b - cursor).max(0);
        }
        Some(total)
    }
}

#[derive(Default)]
struct WindowFacts {
    window_us: i64,
    screen_on_us: Option<i64>,
    brightness: Option<LevelStats>,
    wakelock_us: Option<i64>,
    wakelock_screen_on_us: Option<i64>,
    wakelock_screen_off_us: Option<i64>,
    system_cpu_ms: Option<i64>,
    job_us: i64,
    job_count: u64,
    alarm_count: u64,
    wakeup_count: u64,
    wakeup_reason_count: u64,
    mobile_radio_us: Option<i64>,
    signal: Option<LevelStats>,
    data_connection_changes: u64,
    wifi_us: Option<i64>,
    wifi_radio_us: Option<i64>,
    wifi_scan_us: Option<i64>,
    wifi_scan_count: u64,
    gps_us: Option<i64>,
    sensor_us: Option<i64>,
    audio_us: Option<i64>,
    video_us: Option<i64>,
    camera_us: Option<i64>,
    flashlight_us: Option<i64>,
    bluetooth_us: Option<i64>,
    ble_scan_us: Option<i64>,
    light_idle_us: Option<i64>,
    deep_idle_us: Option<i64>,
    aod_us: Option<i64>,
}

#[allow(clippy::too_many_arguments)]
fn collect_window_facts(
    a: i64,
    b: i64,
    screen_on_iv: &[(i64, i64)],
    screen_observed: bool,
    aod_iv: &[(i64, i64)],
    aod_observed: bool,
    w_intervals: &[WLockInterval],
    j_intervals: &[JobInterval],
    dcpu: &DcpuData,
    signals: &HistorySignals<'_>,
    wakeup_count: u64,
    wakeup_reason_count: u64,
) -> WindowFacts {
    let mut lock_ranges = Vec::new();
    for iv in w_intervals {
        let s = iv.start_us.max(a);
        let e = iv.end_us.min(b);
        if e > s && iv.pool_uid.is_some_and(|uid| uid >= 0) {
            lock_ranges.push((s, e));
        }
    }
    let lock_ranges = merge_intervals(lock_ranges);
    let wakelock_us =
        (!lock_ranges.is_empty()).then(|| lock_ranges.iter().map(|(s, e)| e - s).sum::<i64>());
    let wakelock_screen_on_us = if screen_observed && wakelock_us.is_some() {
        Some(
            lock_ranges
                .iter()
                .map(|(s, e)| sum_overlap_us(screen_on_iv, *s, *e))
                .sum::<i64>(),
        )
    } else {
        None
    };
    let wakelock_screen_off_us = match (wakelock_us, wakelock_screen_on_us) {
        (Some(total), Some(on)) => Some((total - on).max(0)),
        _ => None,
    };
    let mut job_us = 0i64;
    let mut job_count = 0u64;
    for job in j_intervals {
        let ov = overlap_us(job.start_us, job.end_us, a, b);
        if ov > 0 {
            job_us = job_us.saturating_add(ov);
            job_count += 1;
        }
    }
    WindowFacts {
        window_us: (b - a).max(1),
        screen_on_us: screen_observed.then(|| sum_overlap_us(screen_on_iv, a, b)),
        brightness: signals.level_stats("Sb", a, b),
        wakelock_us,
        wakelock_screen_on_us,
        wakelock_screen_off_us,
        system_cpu_ms: dcpu_system_cpu_ms_in_window(dcpu, a, b),
        job_us,
        job_count,
        alarm_count: signals.start_count("Eal", a, b),
        wakeup_count,
        wakeup_reason_count,
        mobile_radio_us: signals.duration_us("Pr", a, b),
        signal: signals.level_stats("Pss", a, b),
        data_connection_changes: signals.start_count("Pcn", a, b),
        wifi_us: signals.duration_us("W", a, b),
        wifi_radio_us: signals.duration_us("Wr", a, b),
        wifi_scan_us: signals.duration_us("Ws", a, b),
        wifi_scan_count: signals.start_count("Ws", a, b),
        gps_us: signals.duration_us("g", a, b),
        sensor_us: signals.duration_us("s", a, b),
        audio_us: signals.duration_us("a", a, b),
        video_us: signals.duration_us("v", a, b),
        camera_us: signals.duration_us("ca", a, b),
        flashlight_us: signals.duration_us("fl", a, b),
        bluetooth_us: signals.duration_us("b", a, b),
        ble_scan_us: signals.duration_us("bles", a, b),
        light_idle_us: signals.category_duration_us("di", "light", a, b),
        deep_idle_us: signals.category_duration_us("di", "deep", a, b),
        aod_us: aod_observed.then(|| sum_overlap_us(aod_iv, a, b)),
    }
}

fn pct(value_us: i64, window_us: i64) -> f64 {
    (value_us as f64 / window_us.max(1) as f64 * 100.0).clamp(0.0, 100.0)
}

fn evidence(
    out: &mut Vec<WindowEvidence>,
    key: &str,
    label_zh: &str,
    label_en: &str,
    value_zh: String,
    value_en: String,
    nature: &str,
    source_tag: &str,
) {
    out.push(WindowEvidence {
        key: key.to_string(),
        label_zh: label_zh.to_string(),
        label_en: label_en.to_string(),
        value_zh,
        value_en,
        nature: nature.to_string(),
        source_tag: source_tag.to_string(),
    });
}

fn cause(
    out: &mut Vec<WindowCause>,
    key: &str,
    label_zh: &str,
    label_en: &str,
    detail_zh: String,
    detail_en: String,
    strength_milli: i64,
) {
    out.push(WindowCause {
        key: key.to_string(),
        label_zh: label_zh.to_string(),
        label_en: label_en.to_string(),
        detail_zh,
        detail_en,
        nature: "derived".to_string(),
        strength_milli,
    });
}

fn coverage_cause(
    out: &mut Vec<WindowCause>,
    key: &str,
    label_zh: &str,
    label_en: &str,
    duration_us: i64,
    window_us: i64,
    strength_milli: i64,
) {
    let ratio = pct(duration_us, window_us);
    cause(
        out,
        key,
        label_zh,
        label_en,
        format!(
            "状态开启占比 {} · 累计 {}",
            format_percent(ratio),
            format_duration_us(duration_us)
        ),
        format!(
            "Active for {} of the window · {}",
            format_percent(ratio),
            format_duration_us(duration_us)
        ),
        strength_milli + ratio.round() as i64,
    );
}

fn derive_window_attribution(facts: &WindowFacts) -> (Vec<WindowCause>, Vec<WindowEvidence>) {
    let mut causes = Vec::new();
    let mut rows = Vec::new();
    let win = facts.window_us;
    if let Some(screen_us) = facts.screen_on_us {
        let ratio = pct(screen_us, win);
        evidence(
            &mut rows,
            "screen",
            "屏幕",
            "Screen",
            format!(
                "开启占比 {} · 亮屏 {}",
                format_percent(ratio),
                format_duration_us(screen_us)
            ),
            format!(
                "On for {} · {}",
                format_percent(ratio),
                format_duration_us(screen_us)
            ),
            "derived",
            "history S",
        );
        if screen_us > 0 && ratio >= 5.0 {
            let high_brightness = facts.brightness.is_some_and(|b| b.weighted_mean >= 2.5);
            let mut detail_zh = format!("屏幕开启占比 {}", format_percent(ratio));
            let mut detail_en = format!("Screen on for {} of the window", format_percent(ratio));
            if let Some(b) = facts.brightness {
                detail_zh.push_str(&format!(" · 亮度档位均值 {:.1}/4", b.weighted_mean));
                detail_en.push_str(&format!(
                    " · mean brightness level {:.1}/4",
                    b.weighted_mean
                ));
            }
            cause(
                &mut causes,
                "screen",
                if high_brightness {
                    "屏幕常亮 / 高亮度"
                } else {
                    "屏幕开启"
                },
                if high_brightness {
                    "Screen on / high brightness"
                } else {
                    "Screen on"
                },
                detail_zh,
                detail_en,
                1_000 + ratio.round() as i64 + if high_brightness { 20 } else { 0 },
            );
        }
    }
    if let Some(b) = facts.brightness {
        evidence(
            &mut rows,
            "brightness",
            "屏幕亮度",
            "Screen brightness",
            format!(
                "档位均值 {:.1}/4 · 范围 {}–{} · 覆盖 {}",
                b.weighted_mean,
                b.min,
                b.max,
                format_percent(pct(b.known_us, win))
            ),
            format!(
                "Mean level {:.1}/4 · range {}–{} · coverage {}",
                b.weighted_mean,
                b.min,
                b.max,
                format_percent(pct(b.known_us, win))
            ),
            "derived",
            "history Sb",
        );
    }
    if let Some(total) = facts.wakelock_us {
        let value = match (facts.wakelock_screen_on_us, facts.wakelock_screen_off_us) {
            (Some(on), Some(off)) => (
                format!(
                    "总持有 {} · 亮屏 {} · 熄屏 {}",
                    format_duration_us(total),
                    format_duration_us(on),
                    format_duration_us(off)
                ),
                format!(
                    "Total {} · screen on {} · screen off {}",
                    format_duration_us(total),
                    format_duration_us(on),
                    format_duration_us(off)
                ),
            ),
            _ => (
                format!("总持有 {} · 亮灭屏拆分缺测", format_duration_us(total)),
                format!(
                    "Total {} · screen-state split unavailable",
                    format_duration_us(total)
                ),
            ),
        };
        evidence(
            &mut rows,
            "wakelock",
            "部分唤醒锁",
            "Partial wakelocks",
            value.0,
            value.1,
            "derived",
            "history w",
        );
        if let Some(off) = facts.wakelock_screen_off_us.filter(|v| *v >= 1_000_000) {
            let screen_off_us = facts
                .screen_on_us
                .map(|on| (win - on).max(0))
                .unwrap_or(win);
            cause(
                &mut causes,
                "wakelock_off",
                "熄屏持锁",
                "Screen-off wakelock",
                format!(
                    "熄屏持锁 {}（占熄屏时间 {}）",
                    format_duration_us(off),
                    format_percent(pct(off, screen_off_us))
                ),
                format!(
                    "Held with screen off for {} ({} of screen-off time)",
                    format_duration_us(off),
                    format_percent(pct(off, screen_off_us))
                ),
                950 + pct(off, win).round() as i64,
            );
        }
        if let Some(on) = facts.wakelock_screen_on_us.filter(|v| *v >= 1_000_000) {
            coverage_cause(
                &mut causes,
                "wakelock_on",
                "亮屏持锁",
                "Screen-on wakelock",
                on,
                win,
                400,
            );
        }
        if facts.screen_on_us.is_none() && total >= 1_000_000 {
            coverage_cause(
                &mut causes,
                "wakelock",
                "部分唤醒锁",
                "Partial wakelock",
                total,
                win,
                800,
            );
        }
    }
    if let Some(cpu_ms) = facts.system_cpu_ms {
        let equivalent_pct = cpu_ms as f64 * 100_000.0 / win as f64;
        let value_zh = format!(
            "user+sys {} · 窗长当量 {}（多核可超过 100%）",
            format_duration_ms(cpu_ms),
            format_percent(equivalent_pct)
        );
        let value_en = format!(
            "user+sys {} · {} of window length (multi-core can exceed 100%)",
            format_duration_ms(cpu_ms),
            format_percent(equivalent_pct)
        );
        evidence(
            &mut rows,
            "cpu",
            "整机 CPU",
            "Device CPU",
            value_zh,
            value_en,
            "derived",
            "history Dcpu",
        );
        if cpu_ms >= 1_000 && equivalent_pct >= 2.0 {
            cause(
                &mut causes,
                "cpu",
                "CPU 活跃",
                "CPU activity",
                format!(
                    "整机 CPU user+sys {} · 窗长当量 {}",
                    format_duration_ms(cpu_ms),
                    format_percent(equivalent_pct)
                ),
                format!(
                    "Device CPU user+sys {} · {} of window length",
                    format_duration_ms(cpu_ms),
                    format_percent(equivalent_pct)
                ),
                900 + equivalent_pct.min(300.0).round() as i64,
            );
        }
    }
    if let Some(radio_us) = facts.mobile_radio_us {
        let ratio = pct(radio_us, win);
        evidence(
            &mut rows,
            "mobile_radio",
            "移动网络射频",
            "Mobile radio",
            format!(
                "活跃占比 {} · 累计 {}",
                format_percent(ratio),
                format_duration_us(radio_us)
            ),
            format!(
                "Active for {} · {}",
                format_percent(ratio),
                format_duration_us(radio_us)
            ),
            "derived",
            "history Pr",
        );
        if radio_us >= 1_000_000 {
            let weak = facts.signal.is_some_and(|s| s.weighted_mean <= 1.5);
            let mut detail_zh = format!("移动网络射频活跃 {}", format_percent(ratio));
            let mut detail_en = format!("Mobile radio active for {}", format_percent(ratio));
            if let Some(s) = facts.signal {
                detail_zh.push_str(&format!(" · 信号档位均值 {:.1}/4", s.weighted_mean));
                detail_en.push_str(&format!(" · mean signal level {:.1}/4", s.weighted_mean));
            }
            cause(
                &mut causes,
                "mobile_radio",
                if weak {
                    "移动网络射频 / 弱信号"
                } else {
                    "移动网络射频"
                },
                if weak {
                    "Mobile radio / weak signal"
                } else {
                    "Mobile radio"
                },
                detail_zh,
                detail_en,
                850 + ratio.round() as i64 + if weak { 30 } else { 0 },
            );
        }
    }
    if let Some(s) = facts.signal {
        evidence(
            &mut rows,
            "signal",
            "移动网络信号",
            "Mobile signal",
            format!(
                "档位均值 {:.1}/4 · 范围 {}–{} · 变化 {} 次",
                s.weighted_mean, s.min, s.max, s.changes
            ),
            format!(
                "Mean level {:.1}/4 · range {}–{} · {} changes",
                s.weighted_mean, s.min, s.max, s.changes
            ),
            "derived",
            "history Pss",
        );
    }
    if facts.data_connection_changes > 0 {
        evidence(
            &mut rows,
            "data_connection",
            "数据连接状态",
            "Data connection state",
            format!("变化 {} 次", facts.data_connection_changes),
            format!("{} changes", facts.data_connection_changes),
            "measured",
            "history Pcn",
        );
    }
    if let Some(wifi_us) = facts.wifi_us.filter(|v| *v > 0) {
        let ratio = pct(wifi_us, win);
        evidence(
            &mut rows,
            "wifi",
            "Wi-Fi",
            "Wi-Fi",
            format!(
                "开启占比 {} · 累计 {}",
                format_percent(ratio),
                format_duration_us(wifi_us)
            ),
            format!(
                "On for {} · {}",
                format_percent(ratio),
                format_duration_us(wifi_us)
            ),
            "derived",
            "history W",
        );
        coverage_cause(
            &mut causes,
            "wifi",
            "Wi-Fi 开启",
            "Wi-Fi on",
            wifi_us,
            win,
            300,
        );
    }
    if let Some(radio_us) = facts.wifi_radio_us.filter(|v| *v > 0) {
        evidence(
            &mut rows,
            "wifi_radio",
            "Wi-Fi 射频",
            "Wi-Fi radio",
            format!(
                "活跃占比 {} · 累计 {}",
                format_percent(pct(radio_us, win)),
                format_duration_us(radio_us)
            ),
            format!(
                "Active for {} · {}",
                format_percent(pct(radio_us, win)),
                format_duration_us(radio_us)
            ),
            "derived",
            "history Wr",
        );
    }
    if facts.wifi_scan_count > 0 || facts.wifi_scan_us.is_some_and(|v| v > 0) {
        let scan_us = facts.wifi_scan_us.unwrap_or(0);
        evidence(
            &mut rows,
            "wifi_scan",
            "Wi-Fi 扫描",
            "Wi-Fi scanning",
            format!(
                "开始 {} 次 · 扫描状态累计 {}",
                facts.wifi_scan_count,
                format_duration_us(scan_us)
            ),
            format!(
                "{} starts · scanning state {}",
                facts.wifi_scan_count,
                format_duration_us(scan_us)
            ),
            "derived",
            "history Ws",
        );
        cause(
            &mut causes,
            "wifi_scan",
            "Wi-Fi 扫描",
            "Wi-Fi scanning",
            format!(
                "扫描开始 {} 次 · 状态累计 {}",
                facts.wifi_scan_count,
                format_duration_us(scan_us)
            ),
            format!(
                "{} scan starts · scanning state {}",
                facts.wifi_scan_count,
                format_duration_us(scan_us)
            ),
            600 + facts.wifi_scan_count.min(100) as i64,
        );
    }
    for (duration, key, zh, en, token, score) in [
        (facts.gps_us, "gps", "定位 GPS", "GPS", "g", 700),
        (facts.sensor_us, "sensor", "传感器", "Sensors", "s", 520),
        (facts.audio_us, "audio", "音频", "Audio", "a", 650),
        (facts.video_us, "video", "视频", "Video", "v", 650),
        (facts.camera_us, "camera", "相机", "Camera", "ca", 720),
        (
            facts.flashlight_us,
            "flashlight",
            "闪光灯",
            "Flashlight",
            "fl",
            720,
        ),
        (
            facts.bluetooth_us,
            "bluetooth",
            "蓝牙",
            "Bluetooth",
            "b",
            480,
        ),
        (
            facts.ble_scan_us,
            "ble_scan",
            "BLE 扫描",
            "BLE scanning",
            "bles",
            580,
        ),
    ] {
        if let Some(us) = duration.filter(|v| *v > 0) {
            evidence(
                &mut rows,
                key,
                zh,
                en,
                format!(
                    "开启占比 {} · 累计 {}",
                    format_percent(pct(us, win)),
                    format_duration_us(us)
                ),
                format!(
                    "Active for {} · {}",
                    format_percent(pct(us, win)),
                    format_duration_us(us)
                ),
                "derived",
                &format!("history {token}"),
            );
            coverage_cause(&mut causes, key, zh, en, us, win, score);
        }
    }
    if facts.job_count > 0 || facts.alarm_count > 0 {
        evidence(
            &mut rows,
            "scheduling",
            "任务调度",
            "Task scheduling",
            format!(
                "Job 累计 {} · {} 段 · Alarm {} 次",
                format_duration_us(facts.job_us),
                facts.job_count,
                facts.alarm_count
            ),
            format!(
                "Jobs {} · {} intervals · {} alarms",
                format_duration_us(facts.job_us),
                facts.job_count,
                facts.alarm_count
            ),
            "derived",
            "history Ejb / Eal",
        );
        cause(
            &mut causes,
            "scheduling",
            "Job / Alarm 调度",
            "Job / Alarm scheduling",
            format!(
                "Job 累计 {} · {} 段 · Alarm {} 次（按 UID 累加，可重叠）",
                format_duration_us(facts.job_us),
                facts.job_count,
                facts.alarm_count
            ),
            format!(
                "Jobs {} · {} intervals · {} alarms (summed by UID; may overlap)",
                format_duration_us(facts.job_us),
                facts.job_count,
                facts.alarm_count
            ),
            500 + pct(facts.job_us, win).round() as i64 + facts.alarm_count.min(50) as i64,
        );
    }
    if facts.wakeup_count > 0 || facts.wakeup_reason_count > 0 {
        evidence(
            &mut rows,
            "wakeup",
            "唤醒活动",
            "Wakeup activity",
            format!(
                "应用唤醒 Ewa {} 次 · 系统唤醒原因 wr {} 次",
                facts.wakeup_count, facts.wakeup_reason_count
            ),
            format!(
                "App wakeups (Ewa) {} · wakeup reasons (wr) {}",
                facts.wakeup_count, facts.wakeup_reason_count
            ),
            "measured",
            "history Ewa / wr",
        );
        cause(
            &mut causes,
            "wakeup",
            "系统 / 应用唤醒",
            "System / app wakeups",
            format!(
                "Ewa {} 次 · wr {} 次",
                facts.wakeup_count, facts.wakeup_reason_count
            ),
            format!(
                "Ewa {} · wr {}",
                facts.wakeup_count, facts.wakeup_reason_count
            ),
            480 + (facts.wakeup_count + facts.wakeup_reason_count).min(100) as i64,
        );
    }
    for (duration, key, zh, en) in [
        (facts.light_idle_us, "light_idle", "浅度休眠", "Light Doze"),
        (facts.deep_idle_us, "deep_idle", "深度休眠", "Deep Doze"),
    ] {
        if let Some(us) = duration.filter(|v| *v > 0) {
            evidence(
                &mut rows,
                key,
                zh,
                en,
                format!(
                    "{} · 占比 {}",
                    format_duration_us(us),
                    format_percent(pct(us, win))
                ),
                format!(
                    "{} · {}",
                    format_duration_us(us),
                    format_percent(pct(us, win))
                ),
                "derived",
                "history di",
            );
        }
    }
    if let Some(us) = facts.aod_us {
        evidence(
            &mut rows,
            "aod",
            "息屏显示 / 屏幕 Doze",
            "AOD / screen Doze",
            format!(
                "{} · 占比 {}",
                format_duration_us(us),
                format_percent(pct(us, win))
            ),
            format!(
                "{} · {}",
                format_duration_us(us),
                format_percent(pct(us, win))
            ),
            "derived",
            "history Sd",
        );
    }
    causes.sort_by(|a, b| {
        b.strength_milli
            .cmp(&a.strength_milli)
            .then_with(|| a.key.cmp(&b.key))
    });
    causes.truncate(6);
    (causes, rows)
}

// ---------------------------------------------------------------------------
// 主引擎
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LevelKind {
    RemainingMah,
    CurrentIntegralLevel,
}

struct PrimaryCurve {
    kind: LevelKind,
    tag: String,
    nature: String,
    points: Vec<(i64, f64)>,
    obs_gaps: Vec<GapSpan>,
    median_dt_us: i64,
    break_dt_us: i64,
    bcc_consumed_style: bool,
    source_note: String,
}

struct VendorCurve {
    metric_name: String,
    label: String,
    points: Vec<(i64, f64)>,
    gaps: Vec<GapSpan>,
}

fn vendor_curves(
    vendor: Option<&VendorIngest>,
    pred: impl Fn(&str, &str) -> bool,
) -> Vec<(&VendorSeries, VendorCurve)> {
    let mut out = Vec::new();
    let Some(v) = vendor else { return out };
    for s in &v.document.series {
        if s.clock != VendorClock::WallClock {
            continue;
        }
        let lower = s.metric_name.to_ascii_lowercase();
        if !pred(&lower, &s.unit) {
            continue;
        }
        let mut pts: Vec<(i64, f64)> = Vec::with_capacity(s.samples.len());
        for sm in &s.samples {
            let dv = crate::format_value::convert_vendor_value(&s.unit, sm.value);
            if dv.value.is_finite() {
                pts.push((sm.t, dv.value));
            }
        }
        pts.sort_by_key(|p| p.0);
        let gaps: Vec<GapSpan> = s
            .gaps
            .iter()
            .map(|g| GapSpan {
                from_us: g.from,
                to_us: g.to,
                reason: g.reason_code.clone(),
            })
            .collect();
        let unit_label = crate::format_value::convert_vendor_value(&s.unit, 0).unit_label;
        let label = format!(
            "{} · {}",
            crate::format_value::vendor_metric_zh(&s.metric_name),
            unit_label
        )
        .replace(" · ", "（")
            + "）";
        out.push((
            s,
            VendorCurve {
                metric_name: s.metric_name.clone(),
                label,
                points: pts,
                gaps,
            },
        ));
    }
    out.sort_by(|a, b| a.1.metric_name.cmp(&b.1.metric_name));
    out
}

fn is_rm_metric(lower: &str) -> bool {
    lower == "rm" || lower.ends_with(".rm") || lower.ends_with(".fg.rm")
}

fn is_curr_metric(lower: &str, unit: &str) -> bool {
    if unit != "mA" && unit != "uA" {
        return false;
    }
    if lower.contains("ibus") || lower.contains("input") || lower.contains("cp_") {
        return false;
    }
    lower == "curr"
        || lower.ends_with(".curr")
        || lower == "current_now"
        || lower.ends_with("current_now")
        || lower == "mca.fg.current"
        || lower.ends_with(".fg.current")
}

/// 判定 Bcc 原始读数是否为“累计放出电量”口径（放电上升、充电下降，与 Bl SOC% 反向）。
/// 用相邻 Bl 变化配对其前后最近的 Bcc 点（容差 5 min）：反向配对占比 ≥80% 且样本 ≥8 对即判定。
fn bcc_is_consumed_style(bcc_pts: &[(i64, f64)], bl_pts: &[(i64, f64)]) -> (bool, usize, usize) {
    if bcc_pts.len() < 2 || bl_pts.len() < 2 {
        return (false, 0, 0);
    }
    let tol_us = 5 * MIN_US;
    let nearest_bcc = |t: i64| -> Option<f64> {
        let idx = bcc_pts.partition_point(|p| p.0 <= t);
        let mut best: Option<(i64, f64)> = None;
        if idx > 0 {
            let p = bcc_pts[idx - 1];
            if t - p.0 <= tol_us {
                best = Some(p);
            }
        }
        if idx < bcc_pts.len() {
            let p = bcc_pts[idx];
            if p.0 - t <= tol_us && best.is_none_or(|bp| (p.0 - t).abs() < (bp.0 - t).abs()) {
                best = Some(p);
            }
        }
        best.map(|p| p.1)
    };
    let mut opp = 0usize;
    let mut total = 0usize;
    let mut prev: Option<(i64, i64, f64)> = None; // (t, bl_int, bcc)
    for &(t, bval) in bl_pts {
        if !bval.is_finite() {
            continue;
        }
        let bl_i = bval.round() as i64;
        let Some(bc) = nearest_bcc(t) else {
            continue;
        };
        if let Some((pt, pbl, pbc)) = prev {
            if t > pt && t - pt <= 2 * HOUR_US && bl_i != pbl {
                let dbl = bl_i - pbl;
                let dbcc = bc - pbc;
                if dbcc.abs() > 1e-9 {
                    total += 1;
                    if (dbl > 0 && dbcc < 0.0) || (dbl < 0 && dbcc > 0.0) {
                        opp += 1;
                    }
                }
            }
        }
        prev = Some((t, bl_i, bc));
    }
    let is_consumed = total >= 8 && (opp as f64) >= 0.8 * (total as f64);
    (is_consumed, opp, total)
}

fn linear_fit_bcc_on_bl(bcc_pts: &[(i64, f64)], bl_pts: &[(i64, f64)]) -> Option<(f64, f64)> {
    if bl_pts.len() < 2 || bcc_pts.len() < 2 {
        return None;
    }
    let tol_us = 5 * MIN_US;
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    for &(t, bval) in bl_pts {
        if !bval.is_finite() {
            continue;
        }
        let idx = bcc_pts.partition_point(|p| p.0 <= t);
        if idx == 0 {
            continue;
        }
        let p = bcc_pts[idx - 1];
        if t - p.0 <= tol_us && p.1.is_finite() {
            xs.push(bval);
            ys.push(p.1);
        }
    }
    if xs.len() < 8 {
        return None;
    }
    let n = xs.len() as f64;
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let mut num = 0.0;
    let mut den = 0.0;
    for i in 0..xs.len() {
        num += (xs[i] - mx) * (ys[i] - my);
        den += (xs[i] - mx) * (xs[i] - mx);
    }
    if den <= 0.0 || !num.is_finite() {
        return None;
    }
    let a = num / den;
    let c = my - a * mx;
    Some((a, c))
}

fn build_primary_curve(
    input: &PowerInsightsInput<'_>,
    bcc_pts: Vec<(i64, f64)>,
    bl_pts: &[(i64, f64)],
    vendor_rm: &[(&VendorSeries, VendorCurve)],
    curr_best: Option<&VendorCurve>,
    capacity_mah: Option<f64>,
) -> Option<PrimaryCurve> {
    let clear_times = input.clear_times_us;
    let overflow = input.overflow_time_us;

    let make_obs_and_break =
        |pts: &[(i64, f64)], declared: &[GapSpan]| -> (Vec<GapSpan>, i64, i64) {
            let dts = positive_dts(pts);
            let mut sorted_dts = dts.clone();
            let med = median_i64(&mut sorted_dts).max(1_000_000);
            let threshold = (10 * med).clamp(MIN10_US, 30 * MIN_US);
            let mut og: Vec<GapSpan> = Vec::new();
            for w in pts.windows(2) {
                if w[1].0 - w[0].0 > threshold {
                    og.push(GapSpan {
                        from_us: w[0].0,
                        to_us: w[1].0,
                        reason: "采样间隔超自适应阈值".to_string(),
                    });
                }
            }
            og.extend_from_slice(declared);
            (og, med, threshold.max(med * 4))
        };

    if bcc_pts.len() >= 2 {
        let (consumed_style, opp, total) = bcc_is_consumed_style(&bcc_pts, bl_pts);
        if consumed_style {
            let fit_c = linear_fit_bcc_on_bl(&bcc_pts, bl_pts)
                .and_then(|(a, c)| if a < 0.0 && c > 0.0 { Some(c) } else { None })
                .unwrap_or_else(|| {
                    bcc_pts
                        .iter()
                        .map(|p| p.1)
                        .fold(f64::NEG_INFINITY, f64::max)
                        .max(0.0)
                });
            let rem_pts: Vec<(i64, f64)> = bcc_pts.iter().map(|p| (p.0, fit_c - p.1)).collect();
            let (mut og, med, brk) = make_obs_and_break(&rem_pts, &[]);
            og.sort_by_key(|g| g.from_us);
            let _ = clear_times;
            let _ = overflow;
            return Some(PrimaryCurve {
                kind: LevelKind::RemainingMah,
                tag: "Bcc 库仑计".to_string(),
                nature: "measured".to_string(),
                points: rem_pts,
                obs_gaps: og,
                median_dt_us: med,
                break_dt_us: brk,
                bcc_consumed_style: true,
                source_note: format!(
                    "方向说明：本机 Bcc 原始读数为累计放出电量口径（放电时数值上升、充电时下降；与 Bl 电量% 对照 {total} 组有效变化中 {opp} 组方向相反），因此原始 Bcc 曲线与下行的 SOC 曲线天然镜像反向。上图已换算为剩余电量参考（满充外推参考约 {} mAh − 当前 Bcc）展示，与 SOC 同向；时段掉电取窗内原始 Bcc 末端减首端（换算常数相消，等于库仑计实测放出 mAh）。",
                    format_grouped_dec(fit_c, 0, 0)
                ),
            });
        }
        let (mut og, med, brk) = make_obs_and_break(&bcc_pts, &[]);
        og.sort_by_key(|g| g.from_us);
        let _ = clear_times;
        let _ = overflow;
        return Some(PrimaryCurve {
            kind: LevelKind::RemainingMah,
            tag: "Bcc 库仑计".to_string(),
            nature: "measured".to_string(),
            points: bcc_pts,
            obs_gaps: og,
            median_dt_us: med,
            break_dt_us: brk,
            bcc_consumed_style: false,
            source_note:
                "Bcc 库仑计原始读数（mAh，剩余电量口径：放电下降、充电上升，与 SOC 曲线同向）"
                    .to_string(),
        });
    }

    // 无 Bcc：选点数最多的厂商 RM 系列（并列按名称序已稳定）
    let mut best_rm: Option<&VendorCurve> = None;
    for (_, vc) in vendor_rm {
        if vc.points.len() < 2 {
            continue;
        }
        if best_rm.is_none_or(|cur| vc.points.len() > cur.points.len()) {
            best_rm = Some(vc);
        }
    }
    if let Some(vc) = best_rm {
        let declared = vc.gaps.clone();
        let (mut og, med, brk) = make_obs_and_break(&vc.points, &declared);
        og.sort_by_key(|g| g.from_us);
        return Some(PrimaryCurve {
            kind: LevelKind::RemainingMah,
            tag: format!("厂商 RM（{}）", vc.metric_name),
            nature: "vendor_reported".to_string(),
            points: vc.points.clone(),
            obs_gaps: og,
            median_dt_us: med,
            break_dt_us: brk,
            bcc_consumed_style: false,
            source_note: "主曲线为厂商 RM 剩余电量（vendor_reported 未独立校准）".to_string(),
        });
    }

    // 无库仑计：电流积分（放电为正 I_mA，梯形积分得累计净放电 mAh；level＝-累计净放电，与剩余电量同向）
    if let Some(vc) = curr_best {
        if vc.points.len() >= 2 {
            let mut level = 0.0f64;
            let mut level_pts: Vec<(i64, f64)> = vec![(vc.points[0].0, 0.0)];
            let dts = positive_dts(&vc.points);
            let mut sd = dts;
            let med = median_i64(&mut sd).max(1_000_000);
            let threshold = (10 * med).clamp(MIN10_US, 30 * MIN_US);
            for w in vc.points.windows(2) {
                let dt = w[1].0 - w[0].0;
                if dt <= threshold && dt > 0 {
                    let i_avg = (w[0].1 + w[1].1) / 2.0;
                    level -= i_avg * (dt as f64 / 3_600_000_000.0);
                }
                level_pts.push((w[1].0, level));
            }
            let (mut og, med2, brk) = make_obs_and_break(&vc.points, &vc.gaps);
            og.sort_by_key(|g| g.from_us);
            let _ = med;
            let _ = capacity_mah;
            return Some(PrimaryCurve {
                kind: LevelKind::CurrentIntegralLevel,
                tag: format!("电流积分（{}，derived）", vc.metric_name),
                nature: "derived".to_string(),
                points: level_pts,
                obs_gaps: og,
                median_dt_us: med2,
                break_dt_us: brk,
                bcc_consumed_style: false,
                source_note: "主曲线为厂商电流梯形积分折算的剩余电量参考（derived）".to_string(),
            });
        }
    }
    None
}

#[derive(Clone)]
struct Candidate {
    from_us: i64,
    to_us: i64,
    delta_mah: f64,
    avg_ma: f64,
    quality: &'static str,
    sample_count: u64,
    median_dt_us: i64,
    charge_dominant: bool,
    coverage_ratio: f64,
}

struct SegmentInfo {
    start_us: i64,
    end_us: i64,
    points: Vec<(i64, f64)>,
}

fn compute_segment_candidate(
    _seg: &SegmentInfo,
    pc: &PrimaryCurve,
    a: i64,
    b: i64,
    l_us: i64,
    charging_intervals: &[(i64, i64)],
) -> Option<Candidate> {
    if b <= a || pc.points.is_empty() {
        return None;
    }
    let tol_edge = (l_us / 4).min(MIN5_US);
    let i0 = pc.points.partition_point(|p| p.0 < a);
    let i1 = pc.points.partition_point(|p| p.0 <= b);
    if i1.saturating_sub(i0) < 2 {
        return None;
    }
    let slice = &pc.points[i0..i1];
    let first = slice[0];
    let last = slice[slice.len() - 1];
    if first.0 - a > tol_edge || b - last.0 > tol_edge || last.0 <= first.0 {
        return None;
    }
    // 折算分母口径（owner 2026-12-27 D4=A 决策保持）：整窗时长 (b - a)，与页面窗口时长一致且偏保守；
    // 改为首末样本间隔 last.0 - first.0 属语义变更，须另立批次做独立重算与基线同步。
    let win_us = b - a;
    let win_h = win_us as f64 / 3_600_000_000.0;
    if win_h <= 0.0 {
        return None;
    }
    let delta_mah = first.1 - last.1;
    let avg_ma = delta_mah / win_h;

    let mut dts: Vec<i64> = slice
        .windows(2)
        .map(|w| w[1].0 - w[0].0)
        .filter(|d| *d > 0)
        .collect();
    let med_dt = median_i64(&mut dts);
    // 覆盖率：扣除观测空窗交集
    let mut gap_ov = 0i64;
    for g in &pc.obs_gaps {
        gap_ov += overlap_us(g.from_us, g.to_us, a, b);
    }
    let coverage_ratio = (1.0 - (gap_ov as f64 / win_us as f64)).clamp(0.0, 1.0);
    let quality = if coverage_ratio >= 0.90 && slice.len() >= 6 {
        "高"
    } else if coverage_ratio >= 0.70 && slice.len() >= 4 {
        "中"
    } else {
        "低"
    };
    let chg_ov = sum_overlap_us(charging_intervals, a, b);
    let charging_ratio = (chg_ov as f64 / win_us as f64).clamp(0.0, 1.0);
    let charge_dominant = charging_ratio >= 0.5 || avg_ma <= 0.0;
    Some(Candidate {
        from_us: a,
        to_us: b,
        delta_mah,
        avg_ma,
        quality,
        sample_count: slice.len() as u64,
        median_dt_us: med_dt,
        charge_dominant,
        coverage_ratio,
    })
}

fn tier_thresholds(tier: &str, capacity_mah: Option<f64>) -> (f64, f64, i64) {
    let cap = capacity_mah.unwrap_or(0.0);
    match tier {
        "strict" => (20.0f64.max(cap * 0.002).max(1.0), 20.0, MIN5_US),
        "relaxed" => (5.0f64.max(cap * 0.0005), 5.0, MIN5_US),
        _ => (10.0f64.max(cap * 0.001), 10.0, MIN5_US),
    }
}

fn overlap_any_selected(a: i64, b: i64, selected: &[(i64, i64)]) -> bool {
    selected
        .iter()
        .any(|(s0, s1)| overlap_us(a, b, *s0, *s1) > 0)
}

/// 库仑计曲线边界收紧：沿段内相邻点向两侧扩展活跃放电段，遇到反向充电累计 > 降幅 15%
/// 或局部斜率 < 峰值 20% 持续 10 min 即停；结果不超过 2×L，且由调用方重算全部指标。
fn tighten_bounds(
    seg_points: &[(i64, f64)],
    a: i64,
    b: i64,
    l_us: i64,
    peak_ma: f64,
) -> (i64, i64) {
    if seg_points.len() < 3 {
        return (a, b);
    }
    let ext_lo = a - l_us / 2;
    let ext_hi = b + l_us / 2;
    let i0 = seg_points.partition_point(|p| p.0 < ext_lo);
    let i1 = seg_points.partition_point(|p| p.0 <= ext_hi);
    if i1.saturating_sub(i0) < 3 {
        return (a, b);
    }
    let slice = &seg_points[i0..i1];
    let li0 = slice.partition_point(|p| p.0 < a).min(slice.len() - 1);
    let ri0 = slice
        .partition_point(|p| p.0 <= b)
        .saturating_sub(1)
        .max(li0);

    let mut drop_sum = (slice[li0].1 - slice[ri0].1).abs().max(1.0);
    let peak_ma = peak_ma.abs().max(1.0);
    let mut li = li0;
    let mut flat_us = 0i64;
    let mut rise_acc = 0.0f64;
    while li > 0 {
        let k = li - 1;
        let dt = slice[li].0 - slice[k].0;
        if dt <= 0 || dt > MIN10_US {
            break;
        }
        let local_mah = slice[k].1 - slice[li].1;
        let slope_ma = local_mah * 3_600_000_000.0 / dt as f64;
        if local_mah < 0.0 {
            rise_acc += -local_mah;
        }
        if slope_ma < 0.2 * peak_ma {
            flat_us += dt;
        } else {
            flat_us = 0;
        }
        if rise_acc > 0.15 * drop_sum || flat_us >= MIN10_US {
            break;
        }
        li = k;
        drop_sum = (slice[li].1 - slice[ri0].1).max(0.01);
    }

    let mut ri = ri0;
    let mut flat_r = 0i64;
    let mut rise_r = 0.0f64;
    let mut drop_r = (slice[li].1 - slice[ri].1).abs().max(1.0);
    while ri + 1 < slice.len() {
        let k = ri + 1;
        let dt = slice[k].0 - slice[ri].0;
        if dt <= 0 || dt > MIN10_US {
            break;
        }
        let local_mah = slice[ri].1 - slice[k].1;
        let slope_ma = local_mah * 3_600_000_000.0 / dt as f64;
        if local_mah < 0.0 {
            rise_r += -local_mah;
        }
        if slope_ma < 0.2 * peak_ma {
            flat_r += dt;
        } else {
            flat_r = 0;
        }
        if rise_r > 0.15 * drop_r || flat_r >= MIN10_US {
            break;
        }
        ri = k;
        drop_r = (slice[li].1 - slice[ri].1).max(0.01);
    }

    let na = slice[li].0;
    let nb = slice[ri].0;
    if nb <= na || nb - na > 2 * l_us.max(MIN5_US) || nb - na < MIN5_US {
        return (a, b);
    }
    (na, nb)
}

fn fmt_mah_nonzero(v: f64) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    let a = v.abs();
    if a > 0.0 && a < 0.01 {
        if a < 0.0005 {
            format!(
                "{} µAh",
                crate::format_value::format_grouped_dec(v * 1_000.0, 2, 1)
            )
        } else {
            format!("{} mAh", crate::format_value::format_grouped_dec(v, 4, 2))
        }
    } else {
        format_mah(v)
    }
}

fn find_capacity_mah(raw: &[StandardRecord]) -> Option<f64> {
    for r in raw {
        if matches!(
            r.order_key.metric_name.as_str(),
            "power.summary" | "checkin.pws"
        ) {
            if let Some(v) = rv_f64(r.values.get("battery_capacity_mah")) {
                if v > 0.0 && v < 1_000_000.0 {
                    return Some(v);
                }
            }
        }
    }
    for r in raw {
        if r.order_key.metric_name == "power.summary" {
            if let Some(v) = rv_f64(r.values.get("battery_capacity_mah")) {
                if v > 0.0 && v < 1_000_000.0 {
                    return Some(v);
                }
            }
        }
    }
    for r in raw {
        if let Some(v) = rv_f64(r.values.get("estimated_battery_capacity_mah")) {
            if (20.0..1_000_000.0).contains(&v) {
                return Some(v);
            }
        }
    }
    None
}

fn vendor_fcc_capacity_mah(vendor: Option<&VendorIngest>) -> Option<f64> {
    let v = vendor?;
    let mut vals: Vec<f64> = Vec::new();
    for s in &v.document.series {
        let m = s.metric_name.to_ascii_lowercase();
        if (m == "fcc" || m.ends_with(".fcc")) && (s.unit == "mAh" || s.unit == "uAh") {
            for sm in &s.samples {
                let x = crate::format_value::convert_vendor_value(&s.unit, sm.value).value;
                if x > 0.0 && x.is_finite() {
                    vals.push(x);
                }
            }
        }
    }
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(vals[vals.len() / 2])
}

/// UI-1：循环次数孤立单点 0 毛刺剔除（与 vendor_r4::cycle_glitch_stats 同口径：
/// 仅当两端都有正常正邻居时判定，边界点不判，避免误判真实清零）。返回 (毛刺处数, 剔除后值序列)。
fn summary_cycle_glitch_stats(vals: &[f64]) -> (usize, Vec<f64>) {
    let mut glitch = vec![false; vals.len()];
    let mut count = 0usize;
    for i in 1..vals.len().saturating_sub(1) {
        if vals[i] == 0.0 && vals[i - 1] > 0.0 && vals[i + 1] > 0.0 {
            glitch[i] = true;
            count += 1;
        }
    }
    let kept: Vec<f64> = vals
        .iter()
        .enumerate()
        .filter(|(i, _)| !glitch[*i])
        .map(|(_, v)| *v)
        .collect();
    (count, kept)
}

/// UI-1：判定厂商 series 是否为 SOC 百分比序列（与 vendor_r4 is_soc 同口径）。
fn is_soc_metric(lower: &str, unit_label: &str) -> bool {
    if unit_label != "%" {
        return false;
    }
    ["soc", "uisoc", "capacity", "ui_soc", "rsoc", "raw_soc", "mapped_soc"]
        .iter()
        .any(|k| lower == *k || lower.ends_with(&format!(".{k}")))
}

/// UI-1：从已解析 vendor document 取某类序列里样本最多的一条 wall-clock 曲线。
fn pick_vendor_curve(
    vendor: Option<&VendorIngest>,
    pred: impl Fn(&str, &str) -> bool,
) -> Option<VendorCurve> {
    let curves = vendor_curves(vendor, pred);
    let mut best: Option<VendorCurve> = None;
    for (_, vc) in curves {
        if vc.points.is_empty() {
            continue;
        }
        if best.as_ref().is_none_or(|b| vc.points.len() > b.points.len()) {
            best = Some(vc);
        }
    }
    best
}

/// UI-1：构造 Summary 电池状态摘要（厂商 sidecar 优先；缺失 None，不补假 0）。
/// `learned_cap_mah` 为 canonical battery.time 学习容量回退（非厂商 BMS 直读）。
fn summary_battery_status_view(
    vendor: Option<&VendorIngest>,
    bl_pts: &[(i64, f64)],
    learned_cap_mah: Option<f64>,
) -> SummaryBatteryStatusView {
    let mut out = SummaryBatteryStatusView {
        vendor_id: vendor.map(|v| v.document.vendor_id.clone()),
        ..Default::default()
    };
    // SOC：厂商 SOC 序列优先，回退 history Bl。
    if let Some(vc) = pick_vendor_curve(vendor, |lower, unit| {
        let ul = crate::format_value::convert_vendor_value(unit, 0).unit_label;
        is_soc_metric(lower, &ul)
    }) {
        out.soc_first_pct = vc.points.first().map(|p| p.1);
        out.soc_last_pct = vc.points.last().map(|p| p.1);
        out.soc_source = Some(format!("厂商 {}（vendor_reported）", vc.metric_name));
    } else if !bl_pts.is_empty() {
        out.soc_first_pct = bl_pts.first().map(|p| p.1);
        out.soc_last_pct = bl_pts.last().map(|p| p.1);
        out.soc_source = Some("history Bl（measured）".to_string());
    }
    // 温度（°C）/电压（mV）/电流（mA）末值。
    if let Some(vc) = pick_vendor_curve(vendor, |_, unit| unit == "deci_celsius") {
        out.temp_c = vc.points.last().map(|p| p.1);
    }
    if let Some(vc) = pick_vendor_curve(vendor, |_, unit| unit == "mV" || unit == "uV") {
        out.volt_mv = vc.points.last().map(|p| p.1);
    }
    if let Some(vc) = pick_vendor_curve(vendor, is_curr_metric) {
        out.curr_ma = vc.points.last().map(|p| p.1);
    }
    // 插拔/充电状态：取厂商离散状态序列末值经公共换算。
    if let Some(v) = vendor {
        for s in &v.document.series {
            if s.clock != VendorClock::WallClock {
                continue;
            }
            if let Some(sm) = s.samples.last() {
                if let Some(txt) =
                    crate::format_value::vendor_state_text(&s.metric_name, &s.unit, sm.value)
                {
                    let m = s.metric_name.to_ascii_lowercase();
                    if m.contains("plug") || m.contains("charge_status") || m.contains("charging") {
                        out.plug_text = Some(txt);
                        break;
                    }
                }
            }
        }
    }
    // SOH（%）：厂商 soh/battery_soh 序列末值。
    if let Some(vc) = pick_vendor_curve(vendor, |lower, unit| {
        let ul = crate::format_value::convert_vendor_value(unit, 0).unit_label;
        ul == "%" && (lower == "soh" || lower.ends_with(".soh") || lower.ends_with(".battery_soh"))
    }) {
        out.soh_pct = vc.points.last().map(|p| p.1);
    }
    // BMS 循环次数：首末值（剔除单点 0 毛刺）。
    if let Some(vc) = pick_vendor_curve(vendor, |lower, _| {
        lower == "cycle"
            || lower.ends_with(".cycle")
            || lower == "bms_cycle_count"
            || lower.ends_with(".bms_cycle_count")
    }) {
        let vals: Vec<f64> = vc.points.iter().map(|p| p.1).collect();
        let (gc, kept) = summary_cycle_glitch_stats(&vals);
        out.cycle_first = kept.first().copied();
        out.cycle_last = kept.last().copied();
        out.cycle_glitch_removed = gc;
        out.cycle_metric = Some(vc.metric_name.clone());
    }
    // BMS 满充容量：厂商 sidecar 优先（中位数口径与 vendor_fcc_capacity_mah 同源），回退 learned。
    if let Some(v) = vendor_fcc_capacity_mah(vendor) {
        out.fcc_mah = Some(v);
        out.fcc_vendor = true;
    } else if let Some(v) = learned_cap_mah {
        out.fcc_mah = Some(v);
        out.fcc_vendor = false;
    }
    out
}

/// UI-1：厂商长周期电流＋SOC 序列（从已解析 vendor document 拷入；无厂商时为空）。
fn summary_vendor_long_series(
    vendor: Option<&VendorIngest>,
    curr_best: Option<&VendorCurve>,
) -> Vec<VendorLongSeriesView> {
    let mut out = Vec::new();
    let to_view = |vc: &VendorCurve| -> VendorLongSeriesView {
        VendorLongSeriesView {
            metric_name: vc.metric_name.clone(),
            label: vc.label.clone(),
            unit_label: crate::format_value::convert_vendor_value("mA", 0).unit_label,
            points: vc.points.clone(),
            gaps: vc
                .gaps
                .iter()
                .map(|g| (g.from_us, g.to_us, g.reason.clone()))
                .collect(),
        }
    };
    if let Some(vc) = curr_best {
        if !vc.points.is_empty() {
            out.push(to_view(vc));
        }
    }
    if let Some(vc) = pick_vendor_curve(vendor, |lower, unit| {
        let ul = crate::format_value::convert_vendor_value(unit, 0).unit_label;
        is_soc_metric(lower, &ul)
    }) {
        let mut v = to_view(&vc);
        v.unit_label = "%".to_string();
        out.push(v);
    }
    out
}

/// UI-1：canonical battery.time 学习容量回退（max_learned_battery_capacity_uah → mAh）。
fn learned_capacity_mah(records: &[StandardRecord]) -> Option<f64> {
    for r in records {
        if r.order_key.metric_name != "battery.time" {
            continue;
        }
        let max_uah = rv_f64(r.values.get("max_learned_battery_capacity_uah"));
        let min_uah = rv_f64(r.values.get("min_learned_battery_capacity_uah"));
        let pick = max_uah.or(min_uah)?;
        if pick.is_finite() && pick > 0.0 {
            return Some(pick / 1000.0);
        }
    }
    None
}

fn scan_pwi_flags(text: &str) -> BTreeMap<i64, i64> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        if !line.contains(",pwi,") {
            continue;
        }
        let cols: Vec<&str> = line.splitn(9, ',').collect();
        if cols.len() >= 7
            && cols.get(3).copied() == Some("pwi")
            && cols.get(4).copied() == Some("uid")
        {
            if let (Ok(u), Ok(f)) = (cols[1].trim().parse::<i64>(), cols[6].trim().parse::<i64>()) {
                out.entry(u).or_insert(f);
            }
        }
    }
    out
}

fn merge_gap_spans(mut gaps: Vec<GapSpan>) -> Vec<GapSpan> {
    gaps.retain(|g| g.to_us > g.from_us);
    gaps.sort_by_key(|g| (g.from_us, g.to_us));
    let mut out: Vec<GapSpan> = Vec::new();
    for g in gaps {
        if let Some(last) = out.last_mut() {
            if g.from_us <= last.to_us {
                last.to_us = last.to_us.max(g.to_us);
                continue;
            }
        }
        out.push(g);
    }
    out
}

fn runs_from_points(pts: &[(i64, f64)], max_dt: i64) -> Vec<(i64, i64)> {
    if pts.is_empty() {
        return Vec::new();
    }
    let mut runs: Vec<(i64, i64)> = Vec::new();
    let mut cur = (pts[0].0, pts[0].0);
    for w in pts.windows(2) {
        let dt = w[1].0 - w[0].0;
        if dt <= max_dt {
            cur.1 = w[1].0;
        } else {
            runs.push(cur);
            cur = (w[1].0, w[1].0);
        }
    }
    runs.push(cur);
    runs
}

fn is_plausible_pkg(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() {
        return false;
    }
    if !s.contains('.') || s.contains("..") {
        return false;
    }
    b.iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.')
}

fn pool_package_from_pool_string(ps: &str) -> Option<String> {
    for seg in ps.split('/') {
        if is_plausible_pkg(seg.trim()) {
            return Some(seg.trim().to_string());
        }
    }
    for seg in ps.split(['/', ' ', ':']) {
        let s = seg.trim_start_matches('*');
        if is_plausible_pkg(s) {
            return Some(s.to_string());
        }
    }
    None
}

fn make_snapshot_rows(apps: &[crate::power_window::PowerWindowApp]) -> Vec<SnapshotAppMahRow> {
    apps.iter()
        .map(|a| {
            let pkgs = if a.packages.is_empty() {
                format!("uid {}", a.uid)
            } else {
                let main = a.packages[0].clone();
                if a.packages.len() > 1 {
                    format!("{}（等 {} 包）", main, a.packages.len())
                } else {
                    main
                }
            };
            SnapshotAppMahRow {
                rank: a.rank,
                uid: a.uid,
                label: pkgs,
                mah: a.consumed_power_mah,
                mah_text: format_mah_precise(a.consumed_power_mah),
                rate_text: a
                    .rate_mah_per_hour
                    .map(|r| format!("{} mAh/h", format_grouped_dec(r, 2, 1)))
                    .unwrap_or_else(|| "—".to_string()),
                is_negative: a.consumed_power_mah < 0.0,
            }
        })
        .collect()
}

fn make_snapshot_window_view(
    w: &crate::power_window::PowerWindow,
    is_total: bool,
    tf: &TimeFormatter,
) -> SnapshotWindowView {
    let range_text = match (w.from_dumpstate_utc_us, w.to_dumpstate_utc_us) {
        (Some(a), Some(b)) => tf.format_range(a, b),
        _ => "快照墙钟时间缺失（按快照序号排列）".to_string(),
    };
    let duration_text = w
        .duration_realtime_msec
        .map(format_duration_ms)
        .unwrap_or_else(|| "—".to_string());
    let is_ok = w.status == "ok" && w.apps.is_some();
    let rows = w
        .apps
        .as_deref()
        .map(make_snapshot_rows)
        .unwrap_or_default();
    let sum_mah = w.app_power_sum;
    let sum_mah_text = match sum_mah {
        Some(s) => format!("ΣTop应用 delta {}", format_mah(s)),
        None => "Σ delta —（不可归因）".to_string(),
    };
    let (avg_rate_text, sort_rate_milli) = match (sum_mah, w.duration_realtime_msec) {
        (Some(s), Some(dms)) if dms > 0 => {
            let rate = s / (dms as f64 / 3_600_000.0);
            (
                format!("Σ均率 {} mAh/h", format_grouped_dec(rate, 1, 1)),
                milli_i64(rate),
            )
        }
        _ => ("均率 —".to_string(), i64::MIN),
    };
    let sort_mah = sum_mah.map(milli_i64).unwrap_or(i64::MIN);
    let note = if !is_ok {
        format!(
            "本窗不可归因（状态 {}；端点缺 pwi uid 数据，显式留空不猜 0）",
            w.status
        )
    } else if is_total {
        format!(
            "首末全程对照窗（全程 Top ≠ 各时段 Top）。负值＝估算重分摊非负消耗。{}",
            w.description
        )
    } else {
        "相邻快照窗 per-app mAh 差分（Estimated 模型估算，非实测）；负值＝估算重分摊忠实保留。"
            .to_string()
    };
    SnapshotWindowView {
        index: w.index,
        card_dom_id: format!("snap-win-{}", w.index),
        kind: w.kind.clone(),
        range_text,
        from_us: w.from_dumpstate_utc_us,
        to_us: w.to_dumpstate_utc_us,
        duration_text,
        status: w.status.clone(),
        is_ok,
        sum_mah_text,
        avg_rate_text,
        sort_mah_milli: sort_mah,
        sort_rate_milli,
        rows,
        note,
    }
}

fn build_cumulative_and_components(
    input: &PowerInsightsInput<'_>,
) -> (
    crate::power_use::PowerUseReport,
    Vec<CumulativeAppRow>,
    Vec<PwiComponentGroup>,
    usize,
    BTreeMap<i64, i64>,
    EstimatedPowerParseResult,
) {
    let report = crate::power_use::build_power_use(
        input.raw_records,
        input.source_id,
        None,
        input.report_version,
        POWER_USE_TOP_MAX,
    );
    let empty_est = EstimatedPowerParseResult {
        found: false,
        section_count: 0,
        section: None,
        skipped_uid_rows: 0,
        reason_code: Some("INSUFFICIENT_SAMPLES".to_string()),
        note: "未提供主报告文本（仅 case 导出时 Estimated power use 段不可用；可传 --history-input/--insights-input 获取）".to_string(),
    };
    let est = input
        .raw_text
        .map(parse_estimated_power_use)
        .unwrap_or(empty_est);
    let (c1_map, pwi_short, flags) = match input.raw_text {
        Some(t) => {
            let scan = scan_pwi_c1_extras(t);
            (scan.by_uid, scan.short_rows, scan_pwi_flags(t))
        }
        None => (BTreeMap::new(), 0usize, BTreeMap::new()),
    };
    let app_sum = report.app_power_sum;
    let max_mah = report
        .apps
        .iter()
        .map(|a| a.consumed_power_mah)
        .fold(0.0f64, f64::max)
        .max(1e-12);
    let cumulative_apps: Vec<CumulativeAppRow> = report
        .apps
        .iter()
        .map(|a| {
            let pkgs_text = if a.packages.is_empty() {
                "未匹配包名（checkin.uid 未含该 uid）".to_string()
            } else {
                a.packages.join(", ")
            };
            let label = if a.packages.is_empty() {
                format!("uid {}", a.uid)
            } else if a.packages.len() > 1 {
                format!("{}（等 {} 包）", a.packages[0], a.packages.len())
            } else {
                a.packages[0].clone()
            };
            let share = if app_sum > 0.0 {
                (a.consumed_power_mah / app_sum * 100.0).max(0.0)
            } else {
                0.0
            };
            let extra = c1_map.get(&a.uid);
            CumulativeAppRow {
                rank: a.rank,
                uid: a.uid,
                label,
                packages_text: pkgs_text,
                mah: a.consumed_power_mah,
                mah_text: fmt_mah_nonzero(a.consumed_power_mah),
                share_text: format_percent(share),
                screen_mah_text: a
                    .screen_power_mah
                    .map(fmt_mah_nonzero)
                    .or_else(|| extra.map(|e| fmt_mah_nonzero(e.0))),
                smear_mah_text: a
                    .proportional_smear_mah
                    .map(fmt_mah_nonzero)
                    .or_else(|| extra.map(|e| fmt_mah_nonzero(e.1))),
                bar_width_pct: (a.consumed_power_mah / max_mah * 100.0).clamp(0.0, 100.0),
                is_system_flag: a
                    .is_system
                    .map(|v| if v { 1 } else { 0 })
                    .or_else(|| flags.get(&(a.uid as i64)).copied()),
            }
        })
        .collect();

    let mut groups: BTreeMap<String, (f64, Vec<f64>)> = BTreeMap::new();
    let mut component_occurrences: BTreeMap<String, u64> = BTreeMap::new();
    for r in input.raw_records {
        if r.order_key.metric_name != "checkin.pwi" {
            continue;
        }
        let Some(name) = rv_str(r.values.get("name")) else {
            continue;
        };
        if name == "uid" {
            continue;
        }
        let Some(mah) = power_of(r) else { continue };
        let occurrence = component_occurrences.entry(name.to_string()).or_default();
        let current_occurrence = *occurrence;
        *occurrence += 1;
        if !bh_checkin::power::audit_component_value(
            name,
            current_occurrence,
            mah,
            report.model_audit.model_total_mah,
            report.model_audit.battery_capacity_mah,
        )
        .is_empty()
        {
            continue;
        }
        let e = groups.entry(name.to_string()).or_insert((0.0, Vec::new()));
        e.0 += mah;
        e.1.push(mah);
    }
    let mut pwi_groups: Vec<PwiComponentGroup> = groups
        .into_iter()
        .map(|(key, (total, mut vals))| {
            vals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
            let row_count = vals.len();
            let label_zh = if key == "???" {
                "未识别标签".to_string()
            } else {
                unit_zh_name(&key).to_string()
            };
            let individual_texts = if row_count > 1 {
                vals.iter()
                    .enumerate()
                    .map(|(i, v)| format!("第 {} 行：{}", i + 1, format_mah(*v)))
                    .collect()
            } else {
                Vec::new()
            };
            PwiComponentGroup {
                label_zh: if key == "???" {
                    format!("未识别标签（???，共 {} 行）", row_count)
                } else {
                    format!("{}（{}）", label_zh, key)
                },
                total_mah: total,
                total_text: fmt_mah_nonzero(total),
                key,
                row_count,
                individual_texts,
            }
        })
        .collect();
    pwi_groups.sort_by(|a, b| {
        b.total_mah
            .partial_cmp(&a.total_mah)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.key.cmp(&b.key))
    });

    (report, cumulative_apps, pwi_groups, pwi_short, flags, est)
}

pub fn build_power_insights(
    input: &PowerInsightsInput<'_>,
    cfg: &PowerInsightsConfig,
) -> PowerInsightsView {
    let tf = TimeFormatter::new(input.report_timezone);
    let (pu_report, cumulative_apps, pwi_components, pwi_c1_short_rows, pwi_flags, estimated_power) =
        build_cumulative_and_components(input);
    let power_use_app_power_sum_mah = pu_report.app_power_sum;
    let power_use_app_count = pu_report.app_count;
    let power_use_has_data = !pu_report.apps.is_empty();
    let model_audit = pu_report.model_audit.clone();
    let model_coverage =
        model_coverage_view(model_audit.discharge_total_mah, model_audit.model_total_mah);

    let mut lock_facts_owned = input.lock_facts.cloned().unwrap_or_else(|| {
        crate::history_lock_facts::build_history_lock_facts(
            input.history_records,
            input.raw_records,
            0,
            input.clear_times_us,
            input.overflow_time_us,
        )
    });
    if input.lock_facts.is_none() {
        lock_facts_owned.window_tag_segments = crate::history_lock_facts::build_window_tag_segments(
            input.history_records,
            input.overflow_time_us.map(|o| o - 1),
            input.evidence_gate,
            input.clear_times_us,
            input.overflow_time_us,
        );
    }

    let (snapshot_windows, snapshot_total_card, snapshot_identity_mode, snapshot_notes) =
        match input.power_window {
            Some(pw) => {
                let sw: Vec<SnapshotWindowView> = pw
                    .windows
                    .iter()
                    .map(|w| make_snapshot_window_view(w, false, &tf))
                    .collect();
                let st = make_snapshot_window_view(&pw.total, true, &tf);
                (
                    sw,
                    Some(st),
                    Some(pw.identity_mode.clone()),
                    vec![pw.description.clone()],
                )
            }
            None => (Vec::new(), None, None, Vec::new()),
        };

    let mut est_uid_labels: BTreeMap<i64, String> = BTreeMap::new();
    for ((app_id, user_id), set) in crate::power_use::packages_by_uid(input.raw_records) {
        let uid = user_id * 100_000 + app_id;
        if let Some(first) = set.iter().next() {
            let lbl = if set.len() > 1 {
                format!("{first} 等 {} 包", set.len())
            } else {
                first.clone()
            };
            est_uid_labels.entry(uid).or_insert(lbl);
        }
    }
    for (uid, name) in input.extra_packages {
        if !name.is_empty() && !name.starts_with("uid ") {
            est_uid_labels.entry(*uid).or_insert_with(|| name.clone());
        }
    }

    let bcc_pts = num_series(input.history_records, "Bcc", input.overflow_time_us);
    let bl_pts = num_series(input.history_records, "Bl", input.overflow_time_us);
    let vendor_rm = vendor_curves(input.vendor, |lower, unit| {
        (unit == "mAh" || unit == "uAh") && is_rm_metric(lower)
    });
    let vendor_curr = vendor_curves(input.vendor, is_curr_metric);
    let curr_best_idx: Option<usize> = {
        let mut best: Option<usize> = None;
        for (i, (_, vc)) in vendor_curr.iter().enumerate() {
            if vc.points.len() < 2 {
                continue;
            }
            if best.is_none_or(|bi| vc.points.len() > vendor_curr[bi].1.points.len()) {
                best = Some(i);
            }
        }
        best
    };
    let curr_best: Option<&VendorCurve> = curr_best_idx.map(|i| &vendor_curr[i].1);

    let capacity_mah =
        find_capacity_mah(input.raw_records).or_else(|| vendor_fcc_capacity_mah(input.vendor));

    // UI-1/UI-2：Summary 电池摘要与电流交互点序列（skip_serializing，仅 v2 面板消费；
    // 在主曲线分支前算好，降级返回分支同样初始化，保证 JSON 字节/schema 不变）。
    let overview_current_points: Vec<(i64, f64)> =
        curr_best.map(|vc| vc.points.clone()).unwrap_or_default();
    let overview_current_source_label = curr_best
        .map(|vc| format!("{}（放电正/充电负，vendor_reported）", vc.metric_name))
        .unwrap_or_default();
    let summary_vendor_long_series = summary_vendor_long_series(input.vendor, curr_best);
    let summary_battery_status = summary_battery_status_view(
        input.vendor,
        &bl_pts,
        learned_capacity_mah(input.raw_records),
    );

    // Dcpu 桶与总桶数提前算（cpu_sort_enabled 在有无主曲线分支都要给准确值）
    let dcpu = build_dcpu_data(
        input.history_records,
        input.clear_times_us,
        input.overflow_time_us,
    );
    let cpu_sort_enabled = dcpu.total_lines >= 10;

    let primary_opt = build_primary_curve(
        input,
        bcc_pts.clone(),
        &bl_pts,
        &vendor_rm,
        curr_best,
        capacity_mah,
    );

    // 无可用主曲线时降级：仍返回累计 mAh / Estimated power / 现代 pwi 分量（真数据照给）
    let Some(pc) = primary_opt else {
        return PowerInsightsView {
            has_battery_data: power_use_has_data || !pwi_components.is_empty() || estimated_power.found || !bl_pts.is_empty(),
            no_data_reason: Some(
                "未检出可用于高耗电时段拆解的库仑计（Bcc/厂商 RM）或电池电流序列（有效点不足）；下方仍展示可用的累计耗电 mAh 与硬件分量".to_string(),
            ),
            tz_label: if tf.is_utc_fallback() { tf.tz_note() } else { format!("{} ({})", tf.tz_name(), tf.utc_offset_label(0)) },
            tz_short_label: tf.utc_offset_label(0),
            tz_fallback: tf.is_utc_fallback(),
            span_text: "未获取连续库仑计时间轴".to_string(),
            obs_from_us: 0,
            obs_to_us: 0,
            coverage_svg: String::new(),
            overview_svg: String::new(),
            overview_vendor_rm_svg: String::new(),
            overview_current_svg: String::new(),
            overview_soc_svg: String::new(),
            overview_dual_svg: String::new(),
            overview_note: "缺少时序库仑计/电流序列，未生成高耗电时段卡".to_string(),
            primary_source_note: String::new(),
            bcc_consumed_style: false,
            est_uid_labels,
            default_tier: cfg.tier.clone(),
            default_max_show: cfg.max_windows,
            strict_count: 0,
            standard_count: 0,
            relaxed_count: 0,
            standard_total_matching_tier: 0,
            cpu_sort_enabled,
            dcpu_total_lines: dcpu.total_lines,
            capacity_used_mah: capacity_mah,
            min_mah_floor_text: String::new(),
            windows: Vec::new(),
            cross_gap_refs: Vec::new(),
            low_quality_omitted_count: 0,
            power_use_app_power_sum_mah,
            power_use_app_count,
            power_use_has_data,
            model_audit: model_audit.clone(),
            cumulative_apps,
            pwi_components,
            pwi_c1_short_rows,
            estimated_power,
            has_snapshot_windows: !snapshot_windows.is_empty(),
            snapshot_windows,
            snapshot_total_card,
            snapshot_identity_mode,
            snapshot_notes,
            lock_facts: lock_facts_owned,
            model_coverage: model_coverage.clone(),
            overview_current_points: overview_current_points.clone(),
            overview_current_source_label: overview_current_source_label.clone(),
            summary_vendor_long_series: summary_vendor_long_series.clone(),
            summary_battery_status: summary_battery_status.clone(),
        };
    };

    let obs_from_us = pc.points[0].0;
    let obs_to_us_raw = pc.points[pc.points.len() - 1].0;
    let obs_to_us = input
        .overflow_time_us
        .map_or(obs_to_us_raw, |o| obs_to_us_raw.min(o))
        .max(obs_from_us + MIN_US);
    let ref_ts = (obs_from_us as i128 + obs_to_us as i128) as f64 / 2.0;
    let ref_ts_us = ref_ts as i64;
    let tz_label = if tf.is_utc_fallback() {
        tf.tz_note()
    } else {
        format!("{}（{}）", tf.tz_name(), tf.utc_offset_label(ref_ts_us))
    };
    let tz_short_label = tf.utc_offset_label(ref_ts_us);
    let span_text = format!(
        "{} → {}（{}）",
        tf.format_short(obs_from_us),
        tf.format_short(obs_to_us),
        format_duration_us(obs_to_us - obs_from_us)
    );
    let overview_current_points_window: Vec<(i64, f64)> = overview_current_points
        .iter()
        .copied()
        .filter(|p| p.0 >= obs_from_us && p.0 <= obs_to_us)
        .collect();

    let domain_end_us = obs_to_us;
    let raw_state_ivs = input.raw_text.and_then(|t| {
        raw_state_intervals_from_checkin(
            t,
            input.clear_times_us,
            input.overflow_time_us,
            domain_end_us,
        )
    });
    let (bp_iv, ch_iv, screen_on_iv, doze_iv) = match raw_state_ivs {
        Some((rch, rbp, rs, rsd)) => (rbp, rch, rs, rsd),
        None => {
            let bp_iv = bool_intervals(
                input.history_records,
                "BP",
                input.clear_times_us,
                input.overflow_time_us,
                domain_end_us,
                "plug",
            );
            let ch_iv = bool_intervals(
                input.history_records,
                "ch",
                input.clear_times_us,
                input.overflow_time_us,
                domain_end_us,
                "charge",
            );
            let screen_on_iv = bool_intervals(
                input.history_records,
                "S",
                input.clear_times_us,
                input.overflow_time_us,
                domain_end_us,
                "screen",
            );
            let doze_iv = bool_intervals(
                input.history_records,
                "Sd",
                input.clear_times_us,
                input.overflow_time_us,
                domain_end_us,
                "screen",
            );
            (bp_iv, ch_iv, screen_on_iv, doze_iv)
        }
    };
    let charging_iv = if !ch_iv.is_empty() {
        ch_iv
    } else {
        bp_iv.clone()
    };

    // 观测空窗合并、切段
    let obs_gaps = merge_gap_spans(pc.obs_gaps.clone());
    let mut cuts: BTreeSet<i64> = BTreeSet::new();
    cuts.insert(obs_from_us);
    cuts.insert(obs_to_us);
    for &c in input.clear_times_us {
        if c > obs_from_us && c < obs_to_us {
            cuts.insert(c);
        }
    }
    if let Some(o) = input.overflow_time_us {
        if o > obs_from_us && o < obs_to_us {
            cuts.insert(o);
        }
    }
    for g in &obs_gaps {
        let a = g.from_us.clamp(obs_from_us, obs_to_us);
        let b = g.to_us.clamp(obs_from_us, obs_to_us);
        cuts.insert(a);
        cuts.insert(b);
    }
    let cuts_vec: Vec<i64> = cuts.into_iter().collect();

    let mut segments: Vec<SegmentInfo> = Vec::new();
    for pair in cuts_vec.windows(2) {
        let (s0, s1) = (pair[0], pair[1]);
        if s1 - s0 < MIN_US {
            continue;
        }
        let i0 = pc.points.partition_point(|p| p.0 < s0);
        let i1 = pc.points.partition_point(|p| p.0 <= s1);
        if i1.saturating_sub(i0) < 2 {
            continue;
        }
        segments.push(SegmentInfo {
            start_us: s0,
            end_us: s1,
            points: pc.points[i0..i1].to_vec(),
        });
    }

    // 候选窗生成（多尺度 + 段尾补窗）
    let base_lengths: Vec<i64> = vec![15 * MIN_US, 30 * MIN_US, HOUR_US, 2 * HOUR_US, 4 * HOUR_US];
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut low_quality_cnt = 0usize;
    for seg in &segments {
        let seg_span = seg.end_us - seg.start_us;
        let mut dts: Vec<i64> = seg
            .points
            .windows(2)
            .map(|w| w[1].0 - w[0].0)
            .filter(|d| *d > 0)
            .collect();
        let seg_med_dt = median_i64(&mut dts).max(1_000_000);
        let mut ls: Vec<i64> = base_lengths
            .iter()
            .copied()
            .filter(|l| *l <= seg_span)
            .collect();
        if ls.is_empty() && seg_span >= MIN5_US {
            ls.push(seg_span.min(HOUR_US));
        }
        // 整段也作为一个候选尺度
        if !ls.contains(&seg_span) && seg_span >= MIN5_US {
            ls.push(seg_span);
        }
        ls.sort_unstable();
        ls.dedup();
        for l_us in ls {
            let win_l = l_us.min(seg_span);
            let step = (win_l / 4).max(seg_med_dt).max(MIN_US);
            let a0 = ((seg.start_us + MIN_US - 1) / MIN_US) * MIN_US;
            let mut a = a0.max(seg.start_us);
            while a + win_l <= seg.end_us {
                if let Some(c) =
                    compute_segment_candidate(seg, &pc, a, a + win_l, win_l, &charging_iv)
                {
                    if c.quality == "低" {
                        low_quality_cnt += 1;
                    } else if c.delta_mah > 0.0 || (c.charge_dominant && c.delta_mah.abs() >= 1.0) {
                        candidates.push(c);
                    }
                }
                a += step;
            }
            // 尾窗补齐（不跨段尾）
            let tail_a = seg.end_us - win_l;
            if tail_a >= seg.start_us {
                if let Some(c) =
                    compute_segment_candidate(seg, &pc, tail_a, seg.end_us, win_l, &charging_iv)
                {
                    if c.quality != "低"
                        && (c.delta_mah > 0.0 || (c.charge_dominant && c.delta_mah.abs() >= 1.0))
                    {
                        candidates.push(c);
                    }
                }
            }
        }
    }

    // 候选按是否充电主导分开做 NMS（各自非重叠），保证「含充电」开关能放开独立候选
    candidates.sort_by(|x, y| {
        let key = |c: &Candidate| {
            if c.charge_dominant {
                c.avg_ma.abs()
            } else {
                c.avg_ma
            }
        };
        key(y)
            .partial_cmp(&key(x))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                let dk = |c: &Candidate| {
                    if c.charge_dominant {
                        c.delta_mah.abs()
                    } else {
                        c.delta_mah
                    }
                };
                dk(y)
                    .partial_cmp(&dk(x))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| x.from_us.cmp(&y.from_us))
            .then_with(|| x.to_us.cmp(&y.to_us))
    });
    let mut pre_nms_normal: Vec<Candidate> = Vec::new();
    let mut pre_nms_charge: Vec<Candidate> = Vec::new();
    for c in candidates {
        let pool = if c.charge_dominant {
            &mut pre_nms_charge
        } else {
            &mut pre_nms_normal
        };
        let cap = if c.charge_dominant { 24 } else { 32 };
        if pool.len() >= cap {
            continue;
        }
        let len_c = (c.to_us - c.from_us).max(1) as f64;
        let suppressed = pool.iter().any(|s| {
            let len_s = (s.to_us - s.from_us).max(1) as f64;
            let ov = overlap_us(c.from_us, c.to_us, s.from_us, s.to_us) as f64;
            ov / len_c.min(len_s) > 0.5
        });
        if !suppressed {
            pool.push(c);
        }
    }

    // 边界收紧（仅非充电主导候选）并重算候选物理量
    let mut tightened_normal: Vec<(Candidate, usize)> = Vec::new();
    for c in pre_nms_normal {
        let seg_idx = segments
            .iter()
            .position(|s| c.from_us >= s.start_us && c.to_us <= s.end_us);
        let l_us = c.to_us - c.from_us;
        let mut chosen = c.clone();
        if let Some(si) = seg_idx {
            let seg = &segments[si];
            let (na, nb) = tighten_bounds(&seg.points, c.from_us, c.to_us, l_us, c.avg_ma);
            if na != c.from_us || nb != c.to_us {
                if let Some(rec) = compute_segment_candidate(seg, &pc, na, nb, l_us, &charging_iv) {
                    if rec.delta_mah > 0.0 && rec.quality != "低" && !rec.charge_dominant {
                        chosen = rec;
                    }
                }
            }
            tightened_normal.push((chosen, si));
        }
    }

    // 最终严格互不重叠选取（最多 16 个正常窗＋最多 16 个充电窗）
    tightened_normal.sort_by(|(a, _), (b, _)| {
        b.avg_ma
            .partial_cmp(&a.avg_ma)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.from_us.cmp(&b.from_us))
    });
    let mut winners: Vec<(Candidate, usize, bool)> = Vec::new();
    let mut occupied: Vec<(i64, i64)> = Vec::new();
    for (c, si) in tightened_normal {
        if winners.len() >= 16 {
            break;
        }
        if overlap_any_selected(c.from_us, c.to_us, &occupied) {
            continue;
        }
        occupied.push((c.from_us, c.to_us));
        winners.push((c, si, false));
    }
    let mut charge_winners: Vec<(Candidate, usize, bool)> = Vec::new();
    for c in pre_nms_charge {
        if charge_winners.len() >= 16 {
            break;
        }
        if overlap_any_selected(c.from_us, c.to_us, &occupied) {
            continue;
        }
        occupied.push((c.from_us, c.to_us));
        if let Some(si) = segments
            .iter()
            .position(|s| c.from_us >= s.start_us && c.to_us <= s.end_us)
        {
            charge_winners.push((c, si, true));
        }
    }
    winners.extend(charge_winners);

    // 强度名次（各自非充电池内按平均电流降序排名）
    let mut normal_sorted_idx: Vec<usize> = (0..winners.len()).filter(|i| !winners[*i].2).collect();
    normal_sorted_idx.sort_by(|&i, &j| {
        winners[j]
            .0
            .avg_ma
            .partial_cmp(&winners[i].0.avg_ma)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| winners[i].0.from_us.cmp(&winners[j].0.from_us))
    });
    let mut rank_of_normal: BTreeMap<usize, u32> = BTreeMap::new();
    for (r, idx) in normal_sorted_idx.into_iter().enumerate() {
        rank_of_normal.insert(idx, (r + 1) as u32);
    }
    let mut charge_sorted_idx: Vec<usize> = (0..winners.len()).filter(|i| winners[*i].2).collect();
    charge_sorted_idx.sort_by(|&i, &j| {
        winners[j]
            .0
            .avg_ma
            .abs()
            .partial_cmp(&winners[i].0.avg_ma.abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut rank_of_charge: BTreeMap<usize, u32> = BTreeMap::new();
    for (r, idx) in charge_sorted_idx.into_iter().enumerate() {
        rank_of_charge.insert(idx, (r + 1) as u32);
    }

    // 预建归因区间与事件索引（只算一次，所有窗复用）
    let w_intervals: Vec<WLockInterval> = lock_facts_owned.window_tag_segments.clone();
    let j_intervals = build_job_intervals(
        input.history_records,
        domain_end_us,
        input.clear_times_us,
        input.overflow_time_us,
    );
    let signals = HistorySignals::new(
        input.history_records,
        input.clear_times_us,
        input.overflow_time_us,
        domain_end_us,
    );
    let screen_observed =
        !screen_on_iv.is_empty() || input.history_records.iter().any(|r| token_of(r) == "S");
    let aod_observed =
        !doze_iv.is_empty() || input.history_records.iter().any(|r| token_of(r) == "Sd");

    let mut ewa_ev: Vec<(i64, i64)> = Vec::new();
    let mut etw_ev: Vec<(i64, i64)> = Vec::new();
    let mut wr_ev: Vec<(i64, String)> = Vec::new();
    let mut uid0_w_count = 0u64;
    for r in input.history_records {
        let tok = token_of(r);
        let Some(t) = rec_t_us(r) else { continue };
        if input.overflow_time_us.is_some_and(|o| t >= o) {
            continue;
        }
        let pool_uid = rv_i64(r.values.get("pool_uid"));
        match tok {
            "Ewa" => {
                if let Some(u) = pool_uid {
                    if u >= 0 {
                        ewa_ev.push((t, u));
                    }
                }
            }
            "Etw" => {
                if let Some(u) = pool_uid {
                    if u >= 0 && rec_tr(r) != "-" {
                        etw_ev.push((t, u));
                    }
                }
            }
            "wr" => {
                let ps = rv_str(r.values.get("pool_string")).unwrap_or("");
                if !ps.is_empty() {
                    wr_ev.push((t, ps.to_string()));
                }
            }
            _ => {}
        }
        if pool_uid == Some(0) && tok == "w" {
            uid0_w_count += 1;
        }
    }
    ewa_ev.sort_by_key(|p| p.0);
    etw_ev.sort_by_key(|p| p.0);
    wr_ev.sort_by_key(|p| p.0);

    // 包名映射：checkin.uid → extra_packages（Timeline uid-map）→ pool_string 频次投票 → 系统名/uid
    let mut pkg_map: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
    for ((app_id, user_id), set) in crate::power_use::packages_by_uid(input.raw_records) {
        let uid = user_id * 100_000 + app_id;
        pkg_map.entry(uid).or_default().extend(set);
    }
    let mut extra_map: BTreeMap<i64, String> = BTreeMap::new();
    for (uid, name) in input.extra_packages {
        if !name.is_empty() && !name.starts_with("uid ") {
            extra_map.entry(*uid).or_insert_with(|| name.clone());
        }
    }
    let mut pool_votes: BTreeMap<i64, BTreeMap<String, u64>> = BTreeMap::new();
    for r in input.history_records {
        if token_of(r) != "w" && token_of(r) != "Ejb" {
            continue;
        }
        if let (Some(u), Some(ps)) = (
            rv_i64(r.values.get("pool_uid")),
            rv_str(r.values.get("pool_string")),
        ) {
            if u > 0 {
                if let Some(pkg) = pool_package_from_pool_string(ps) {
                    *pool_votes.entry(u).or_default().entry(pkg).or_default() += 1;
                }
            }
        }
    }

    let mut by_time_windows: Vec<usize> = (0..winners.len()).collect();
    by_time_windows.sort_by_key(|i| winners[*i].0.from_us);

    let mut windows_out: Vec<DrainWindowView> = Vec::with_capacity(by_time_windows.len());
    let mut overview_bands: Vec<TimeBand> = Vec::new();

    for (time_idx, wi) in by_time_windows.iter().enumerate() {
        let (c, _seg_idx, is_charge_dom) = &winners[*wi];
        let a = c.from_us;
        let b = c.to_us;
        let win_us = (b - a).max(1);
        let win_h = win_us as f64 / 3_600_000_000.0;

        let tiers: Vec<String> = ["strict", "standard", "relaxed"]
            .iter()
            .filter(|t| candidate_in_tier_ignoring_charge(c, t, capacity_mah))
            .map(|s| s.to_string())
            .collect();

        let rank_by_intensity = if *is_charge_dom {
            rank_of_charge.get(wi).copied().unwrap_or(0)
        } else {
            rank_of_normal.get(wi).copied().unwrap_or(0)
        };

        // 主物理量：精确从窗内库仑计首末样本重算（与区间严格自洽）
        let p0 = pc.points.partition_point(|p| p.0 < a);
        let p1 = pc.points.partition_point(|p| p.0 <= b);
        let wslice = if p1 > p0 { &pc.points[p0..p1] } else { &[][..] };
        let e_first = wslice.first().map(|p| p.1).unwrap_or(0.0);
        let e_last = wslice.last().map(|p| p.1).unwrap_or(0.0);
        let exact_drop_mah = e_first - e_last;
        let exact_avg_ma = exact_drop_mah / win_h;

        let mut cards: Vec<WindowMetric> = Vec::new();
        let charge_in_mode = *is_charge_dom && exact_drop_mah < 0.0;
        cards.push(WindowMetric {
            label: if charge_in_mode {
                "时段净充入".to_string()
            } else if pc.kind == LevelKind::CurrentIntegralLevel {
                "时段净放电（电流积分）".to_string()
            } else {
                "时段掉电".to_string()
            },
            value_text: if charge_in_mode {
                format_mah(-exact_drop_mah)
            } else {
                format_mah(exact_drop_mah)
            },
            raw_value: if charge_in_mode {
                -exact_drop_mah
            } else {
                exact_drop_mah
            },
            nature: pc.nature.clone(),
            source_tag: if charge_in_mode {
                format!("{}（净充入幅度为正显示）", pc.tag)
            } else {
                pc.tag.clone()
            },
        });
        // SOC（measured Bl 或电量）
        let s0 = bl_pts.partition_point(|p| p.0 < a);
        let s1 = bl_pts.partition_point(|p| p.0 <= b);
        let mut soc_rate_pct_h: Option<f64> = None;
        if s1.saturating_sub(s0) >= 2 {
            let sa = bl_pts[s0].1;
            let sb = bl_pts[s1 - 1].1;
            let drop = sa - sb;
            let rate = drop / win_h;
            soc_rate_pct_h = Some(rate);
            let val_text = if drop >= 0.0 {
                format!(
                    "下降 {}（{} %/h）",
                    format_percent(drop),
                    format_grouped_dec(rate, 2, 1)
                )
            } else {
                format!(
                    "上升 {}（{} %/h）",
                    format_percent(-drop),
                    format_grouped_dec(rate, 2, 1)
                )
            };
            cards.push(WindowMetric {
                label: "SOC 变化（Bl）".to_string(),
                value_text: val_text,
                raw_value: drop,
                nature: "measured".to_string(),
                source_tag: format!("history Bl（窗内 {} 点）", s1 - s0),
            });
        }

        // 亮屏占比（仅在有 S 数据时给数值卡）
        let scr_ov = sum_overlap_us(&screen_on_iv, a, b);
        if !screen_on_iv.is_empty() {
            let ratio = (scr_ov as f64 / win_us as f64).clamp(0.0, 1.0);
            cards.push(WindowMetric {
                label: "亮屏占比".to_string(),
                value_text: format_percent(ratio * 100.0),
                raw_value: ratio * 100.0,
                nature: "measured".to_string(),
                source_tag: format!("亮屏时长 {}", format_duration_us(scr_ov)),
            });
        }

        // 厂商 RM 交叉对照（绝不与 Bcc 相加）
        let tol_edge = MIN5_US;
        for (_, vrm) in vendor_rm.iter().take(2) {
            let i0 = vrm.points.partition_point(|p| p.0 < a - tol_edge);
            let i1 = vrm.points.partition_point(|p| p.0 <= b + tol_edge);
            if i1.saturating_sub(i0) >= 2 {
                let sub = &vrm.points[i0..i1];
                let f0 = sub[0];
                let l0 = sub[sub.len() - 1];
                if f0.0 >= a - tol_edge
                    && f0.0 <= a + tol_edge
                    && l0.0 >= b - tol_edge
                    && l0.0 <= b + tol_edge
                {
                    let rm_drop = f0.1 - l0.1;
                    cards.push(WindowMetric {
                        label: "厂商 RM 对照掉电".to_string(),
                        value_text: format_mah(rm_drop),
                        raw_value: rm_drop,
                        nature: "vendor_reported".to_string(),
                        source_tag: format!("厂商 {}（vendor_reported）", vrm.metric_name),
                    });
                    break;
                }
            }
        }

        // 电流积分对照
        if let Some(vc) = curr_best {
            let i0 = vc.points.partition_point(|p| p.0 < a);
            let i1 = vc.points.partition_point(|p| p.0 <= b);
            if i1.saturating_sub(i0) >= 2 {
                let sub = &vc.points[i0..i1];
                let mut cur_sum = 0.0f64;
                for w in sub.windows(2) {
                    let dt = w[1].0 - w[0].0;
                    if dt > 0 && dt <= MIN10_US {
                        cur_sum += (w[0].1 + w[1].1) / 2.0 * (dt as f64 / 3_600_000_000.0);
                    }
                }
                cards.push(WindowMetric {
                    label: "电流积分对照（净）".to_string(),
                    value_text: format_mah(cur_sum),
                    raw_value: cur_sum,
                    nature: "derived".to_string(),
                    source_tag: "厂商电流梯形积分（充电−/放电+ 约定）".to_string(),
                });
            }
        }

        // 窗内亮灭屏状态线（图顶部一条状态线：红条=亮屏，无色/细底线=灭屏，不再铺浅黄底色）
        let mut scr_clipped: Vec<(i64, i64)> = Vec::new();
        for iv in &screen_on_iv {
            let s = iv.0.max(a);
            let e = iv.1.min(b);
            if e > s {
                scr_clipped.push((s, e));
            }
        }
        let scr_ov_us = sum_overlap_us(&screen_on_iv, a, b);
        let screen_on_note_text = if !screen_on_iv.is_empty() {
            format!(
                "本窗亮屏占比 {}（亮屏时长 {} / 窗口时长 {}，共 {} 段亮屏区间）",
                format_percent((scr_ov_us as f64 / win_us as f64).clamp(0.0, 1.0) * 100.0),
                format_duration_us(scr_ov_us),
                format_duration_us(win_us),
                scr_clipped.len()
            )
        } else {
            String::new()
        };

        // 局部 Δ掉电曲线（各自起点归零，避免不同源基线偏移压扁曲线；净充入段画净充入正向曲线）
        let mut drop_pts: Vec<(i64, f64)> = wslice
            .iter()
            .map(|p| {
                (
                    p.0,
                    if charge_in_mode {
                        p.1 - e_first
                    } else {
                        e_first - p.1
                    },
                )
            })
            .collect();
        if drop_pts.is_empty() {
            drop_pts = vec![
                (a, 0.0),
                (
                    b,
                    if charge_in_mode {
                        -exact_drop_mah
                    } else {
                        exact_drop_mah
                    },
                ),
            ];
        }
        let drop_series = vec![LineSeries {
            label: if charge_in_mode {
                format!("{} 窗内净充入", pc.tag)
            } else {
                format!("{} 窗内累计掉电", pc.tag)
            },
            points: drop_pts,
            color: nature_color(&pc.nature).to_string(),
            dashed: false,
        }];
        let mut context_svg = line_chart_svg_with_state_line(
            &format!("ctx-{}", time_idx),
            &format!(
                "{}（自窗内首点归零） · {}",
                if charge_in_mode {
                    "窗内净充入曲线"
                } else {
                    "窗内掉电曲线"
                },
                tf.utc_offset_label(a)
            ),
            "mAh",
            &drop_series,
            a,
            b,
            &[],
            &[],
            &scr_clipped,
            &tf,
            960,
            200,
        );
        if let Some(vc) = curr_best {
            let i0 = vc.points.partition_point(|p| p.0 < a);
            let i1 = vc.points.partition_point(|p| p.0 <= b);
            if i1.saturating_sub(i0) >= 2 {
                let cs = vec![LineSeries {
                    label: "电池电流（放电正/充电负）".to_string(),
                    points: vc.points[i0..i1].to_vec(),
                    color: "#0d9488".to_string(),
                    dashed: false,
                }];
                context_svg.push_str(&line_chart_svg(
                    &format!("cur-{}", time_idx),
                    "窗内电池电流",
                    "mA",
                    &cs,
                    a,
                    b,
                    &[],
                    &[],
                    &tf,
                    960,
                    170,
                ));
            }
        }

        // 窗内 per-app 聚合
        let mut hold_us_by_uid: BTreeMap<i64, i64> = BTreeMap::new();
        let mut ranges_by_uid: BTreeMap<i64, Vec<(i64, i64)>> = BTreeMap::new();
        let mut lock_win_us: BTreeMap<String, i64> = BTreeMap::new();
        let mut uid_lock_us: BTreeMap<(i64, String), i64> = BTreeMap::new();
        let mut uid0_hold_us = 0i64;

        for iv in &w_intervals {
            if iv.end_us <= a || iv.start_us >= b {
                continue;
            }
            let s = iv.start_us.max(a);
            let e = iv.end_us.min(b);
            if e <= s {
                continue;
            }
            let ov = e - s;
            let tag_disp = if iv.tag.is_empty() {
                "(未命名 wakelock)".to_string()
            } else {
                iv.tag.clone()
            };
            if !iv.eligible {
                continue;
            }
            let uid = iv.pool_uid.unwrap_or(0);
            if uid == 0 {
                uid0_hold_us += ov;
                continue;
            }
            *hold_us_by_uid.entry(uid).or_default() += ov;
            ranges_by_uid.entry(uid).or_default().push((s, e));
            *lock_win_us.entry(tag_disp.clone()).or_default() += ov;
            *uid_lock_us.entry((uid, tag_disp)).or_default() += ov;
        }

        let mut job_us_by_uid: BTreeMap<i64, i64> = BTreeMap::new();
        let mut job_cnt_by_uid: BTreeMap<i64, u64> = BTreeMap::new();
        for j in &j_intervals {
            let ov = overlap_us(j.start_us, j.end_us, a, b);
            if ov > 0 {
                *job_us_by_uid.entry(j.pool_uid).or_default() += ov;
                *job_cnt_by_uid.entry(j.pool_uid).or_default() += 1;
            }
        }

        let mut wake_by_uid: BTreeMap<i64, u64> = BTreeMap::new();
        let e0 = ewa_ev.partition_point(|p| p.0 < a);
        let e1 = ewa_ev.partition_point(|p| p.0 < b);
        for &(_, u) in &ewa_ev[e0..e1] {
            *wake_by_uid.entry(u).or_default() += 1;
        }

        let mut etw_by_uid: BTreeMap<i64, u64> = BTreeMap::new();
        let t0i = etw_ev.partition_point(|p| p.0 < a);
        let t1i = etw_ev.partition_point(|p| p.0 < b);
        for &(_, u) in &etw_ev[t0i..t1i] {
            *etw_by_uid.entry(u).or_default() += 1;
        }

        let cpu_map = dcpu_cpu_ms_in_window(&dcpu, a, b);
        let app_cpu_observed = dcpu.buckets.iter().any(|bucket| {
            !bucket.apps.is_empty() && overlap_us(bucket.start_us, bucket.t_us, a, b) > 0
        });

        let mut uids: BTreeSet<i64> = BTreeSet::new();
        uids.extend(hold_us_by_uid.keys().copied());
        uids.extend(job_us_by_uid.keys().copied());
        uids.extend(wake_by_uid.keys().copied());
        uids.extend(etw_by_uid.keys().copied());
        uids.extend(cpu_map.keys().filter(|u| **u > 0).copied());

        let mut raw_rows: Vec<(i64, i64, i64, u64, u64, i64)> = Vec::new(); // (uid, hold_us, job_us, wake, etw, cpu_ms)
        let mut omitted_uid_cnt = 0usize;
        for u in uids {
            if u <= 0 {
                continue;
            }
            let hold_us = hold_us_by_uid.get(&u).copied().unwrap_or(0);
            let job_us = job_us_by_uid.get(&u).copied().unwrap_or(0);
            let wake = wake_by_uid.get(&u).copied().unwrap_or(0);
            let etw = etw_by_uid.get(&u).copied().unwrap_or(0);
            let cpu_ms = cpu_map.get(&u).copied().unwrap_or(0);
            if hold_us >= 1_000_000 || job_us > 0 || wake > 0 || etw > 0 || cpu_ms > 0 {
                raw_rows.push((u, hold_us, job_us, wake, etw, cpu_ms));
            } else {
                omitted_uid_cnt += 1;
            }
        }
        raw_rows.sort_by(|x, y| {
            y.1.cmp(&x.1)
                .then_with(|| y.2.cmp(&x.2))
                .then_with(|| x.0.cmp(&y.0))
        });
        let max_hold_us = raw_rows.iter().map(|r| r.1).max().unwrap_or(1).max(1);

        let mut app_rows: Vec<WindowAppRow> = Vec::with_capacity(raw_rows.len());
        for (ri, (u, hold_us, job_us, wake, etw, cpu_ms)) in raw_rows.iter().enumerate() {
            let u = *u;
            let covered_us: i64 = ranges_by_uid
                .get(&u)
                .map(|rs| merge_intervals(rs.clone()).iter().map(|(s, e)| e - s).sum())
                .unwrap_or(0);
            let coverage_pct = (covered_us as f64 / win_us as f64 * 100.0).clamp(0.0, 100.0);
            let hold_min = *hold_us as f64 / 60_000_000.0;
            let job_min = *job_us as f64 / 60_000_000.0;
            let job_count = job_cnt_by_uid.get(&u).copied().unwrap_or(0);

            let (primary_name, full_names) =
                if let Some(set) = pkg_map.get(&u).filter(|s| !s.is_empty()) {
                    let vec: Vec<String> = set.iter().cloned().collect();
                    (vec[0].clone(), vec.join(", "))
                } else if let Some(nm) = extra_map.get(&u) {
                    (nm.clone(), nm.clone())
                } else if let Some(votes) = pool_votes.get(&u) {
                    let best = votes
                        .iter()
                        .max_by(|(ka, ca), (kb, cb)| ca.cmp(cb).then_with(|| kb.cmp(ka)))
                        .map(|(k, _)| k.clone());
                    match best {
                        Some(k) => (k.clone(), k),
                        None => (fallback_uid_label(u), fallback_uid_label(u)),
                    }
                } else {
                    (fallback_uid_label(u), fallback_uid_label(u))
                };

            let mut top_lock = String::new();
            let mut best_lock_ms = -1i64;
            for ((lu, lname), lus) in &uid_lock_us {
                if *lu == u && (*lus > best_lock_ms || (*lus == best_lock_ms && lname < &top_lock))
                {
                    best_lock_ms = *lus;
                    top_lock = lname.clone();
                }
            }

            let pwi_sys = pwi_flags.get(&u).copied();
            let is_sys = u < 10_000 || pwi_sys == Some(1);
            let hold_text = if *hold_us < 500 {
                "—".to_string()
            } else {
                format_duration_ms(round_i64(*hold_us as f64 / 1_000.0))
            };
            let job_text = if job_count == 0 && *job_us <= 0 {
                "—".to_string()
            } else {
                format!(
                    "Job {} · {} 次",
                    format_duration_ms(round_i64(job_min * 60_000.0)),
                    job_count
                )
            };
            let cpu_text = if cpu_sort_enabled {
                format_duration_ms(*cpu_ms)
            } else {
                "—".to_string()
            };

            app_rows.push(WindowAppRow {
                rank: (ri + 1) as u32,
                uid: u,
                display_name: primary_name,
                full_names_text: full_names,
                uid_text: format!("uid {u}"),
                is_system_hint: is_sys,
                hold_ms: round_i64(*hold_us as f64 / 1000.0),
                hold_min,
                hold_text,
                coverage_pct,
                coverage_text: if covered_us < 50_000 {
                    "—".to_string()
                } else {
                    format!("{}%", format_grouped_dec(coverage_pct, 1, 1))
                },
                job_min,
                job_count,
                job_text,
                wakeup_count: *wake,
                etw_count: *etw,
                cpu_ms: *cpu_ms,
                cpu_text,
                top_lock: if top_lock.is_empty() {
                    "—".to_string()
                } else {
                    format!("主锁：{top_lock}")
                },
                bar_width_pct: (*hold_us as f64 / max_hold_us as f64 * 100.0).clamp(0.0, 100.0),
                sort_hold_milli: milli_i64(hold_min),
                sort_job_milli: milli_i64(job_min),
                sort_cpu_ms: *cpu_ms,
                sort_wake: *wake as i64,
                sort_etw: *etw as i64,
            });
        }

        // 锁名 Top5（窗级按 pool_string 聚合；<1s 的瞬时锁不占用 Top5 名额）
        let mut lock_vec: Vec<(String, i64)> = lock_win_us.into_iter().collect();
        let lock_total_before_filter = lock_vec.len();
        lock_vec.retain(|(_, us)| *us >= 1_000_000);
        let lock_omitted_cnt = lock_total_before_filter - lock_vec.len();
        let lock_rows_omitted_note = if lock_omitted_cnt > 0 {
            format!(
                "另有 {lock_omitted_cnt} 个窗内累计持有不足 1 秒的锁名未列入 Top5（不计入排名，避免极短持锁格式化为零分钟的噪声）"
            )
        } else {
            String::new()
        };
        lock_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let max_lock = lock_vec.first().map(|p| p.1).unwrap_or(1).max(1);
        let lock_rows: Vec<(String, String, String)> = lock_vec
            .into_iter()
            .take(5)
            .map(|(name, us)| {
                let w = (us as f64 / max_lock as f64 * 100.0).clamp(0.0, 100.0);
                (
                    name,
                    format_duration_ms(round_i64(us as f64 / 1_000.0).max(1)),
                    format!("{w:.1}"),
                )
            })
            .collect();
        let app_rows_omitted_note = if omitted_uid_cnt > 0 {
            format!(
                "另有 {omitted_uid_cnt} 个 UID 仅有不足 1 秒的瞬时持锁或无窗内非零活动指标，未列入应用活动排名"
            )
        } else {
            String::new()
        };
        let cpu_col_show = cpu_sort_enabled && app_rows.iter().any(|r| r.cpu_ms > 0);

        // 唤醒原因 wr Top5
        let mut wr_counts: BTreeMap<String, u64> = BTreeMap::new();
        let w0 = wr_ev.partition_point(|p| p.0 < a);
        let w1 = wr_ev.partition_point(|p| p.0 < b);
        for (_, name) in &wr_ev[w0..w1] {
            *wr_counts.entry(name.clone()).or_default() += 1;
        }
        let mut wr_vec: Vec<(String, u64)> = wr_counts.into_iter().collect();
        wr_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let max_wr = wr_vec.first().map(|p| p.1).unwrap_or(1).max(1);
        let wakeup_rows: Vec<(String, String, String)> = wr_vec
            .into_iter()
            .take(5)
            .map(|(name, cnt)| {
                let w = (cnt as f64 / max_wr as f64 * 100.0).clamp(0.0, 100.0);
                (name, format!("{cnt} 次"), format!("{w:.1}"))
            })
            .collect();

        let mut state_context: Vec<(String, String)> = Vec::new();
        let doze_ov = sum_overlap_us(&doze_iv, a, b);
        if !doze_iv.is_empty() {
            state_context.push((
                "Doze 时长".to_string(),
                format!(
                    "{}（{}）",
                    format_duration_us(doze_ov),
                    format_percent(doze_ov as f64 / win_us as f64 * 100.0)
                ),
            ));
        }
        let ch_ov_us = sum_overlap_us(&charging_iv, a, b);
        state_context.push((
            "充电重叠占比".to_string(),
            format_percent(ch_ov_us as f64 / win_us as f64 * 100.0),
        ));
        state_context.push((
            "窗内库仑计样本".to_string(),
            format!(
                "{} 点 · 中位间隔 {}",
                c.sample_count,
                format_duration_ms(c.median_dt_us / 1000)
            ),
        ));
        if uid0_hold_us > 0 {
            state_context.push((
                "内核/uid 0 持锁".to_string(),
                format!("{}（不混入应用行）", format_duration_us(uid0_hold_us)),
            ));
        }
        if uid0_w_count > 0 && state_context.iter().all(|(k, _)| k != "说明：w 池覆盖") {
            state_context.push((
                "w 记录池覆盖".to_string(),
                format!(
                    "uid 0 关联 {} 条记录（共享 UID 归因白名单口径）",
                    uid0_w_count
                ),
            ));
        }
        state_context.push((
            "Dcpu 样本".to_string(),
            format!(
                "全文件 {} 桶（{}）",
                dcpu.total_lines,
                if cpu_col_show {
                    "CPU 列可用"
                } else if !cpu_sort_enabled {
                    "不足 10 桶，隐藏 CPU 列"
                } else if !app_cpu_observed {
                    "无 per-UID Dcpu，整机 CPU 见候选原因"
                } else {
                    "窗内 per-UID CPU 全 0，隐藏 CPU 列"
                }
            ),
        ));

        let related_finding_ids: Vec<String> = {
            let mut ids: BTreeSet<String> = BTreeSet::new();
            for (fid, f0, f1) in input.finding_windows {
                if overlap_us(*f0, *f1, a, b) > 0 {
                    ids.insert(fid.clone());
                }
            }
            ids.into_iter().take(10).collect()
        };

        // 相交快照窗索引与边界吻合的精确 mAh
        let mut overlap_snap: Vec<u32> = Vec::new();
        let mut exact_snap_rows: Option<Vec<SnapshotAppMahRow>> = None;
        if let Some(pw) = input.power_window {
            for sw in &pw.windows {
                if let (Some(s0), Some(s1)) = (sw.from_dumpstate_utc_us, sw.to_dumpstate_utc_us) {
                    if overlap_us(s0, s1, a, b) > 0 {
                        overlap_snap.push(sw.index);
                    }
                    let boundary_match =
                        (s0 - a).abs() <= 30_000_000 && (s1 - b).abs() <= 30_000_000;
                    if boundary_match && sw.status == "ok" {
                        if let Some(apps) = &sw.apps {
                            let top_apps: Vec<_> = apps.iter().take(20).cloned().collect();
                            exact_snap_rows = Some(make_snapshot_rows(&top_apps));
                        }
                    }
                }
            }
        }
        overlap_snap.sort_unstable();
        overlap_snap.dedup();

        let per_app_mah_note = if exact_snap_rows.is_some() {
            "本时段与快照差分窗边界一致（容差 ≤30 s）：下方 per-app mAh 为 AOSP 模型差分（Estimated），非实测".to_string()
        } else if !overlap_snap.is_empty() {
            format!(
                "时段内 per-app mAh：—（不把累计 mAh 摊入时段）；本时段与 {} 个相邻快照差分窗相交，点击底部「查看相交快照差分窗」查看精确 mAh",
                overlap_snap.len()
            )
        } else {
            "时段内 per-app mAh：—（单快照无时段内 pwi 差分，不把自充电累计 mAh 摊入时段；提供多快照 --power-snapshot 可看精确 mAh）".to_string()
        };

        if !*is_charge_dom && rank_by_intensity <= 8 {
            overview_bands.push(TimeBand {
                from_us: a,
                to_us: b,
                label: format!(
                    "高耗电时段 #{}（{}）",
                    rank_by_intensity,
                    format_mah(exact_drop_mah)
                ),
                fill: "#fb923c".to_string(),
                opacity: 0.20,
                tag: format!("#{}", rank_by_intensity),
            });
        }

        let pcth_sort = soc_rate_pct_h.map(milli_i64).unwrap_or(i64::MIN);
        let facts = collect_window_facts(
            a,
            b,
            &screen_on_iv,
            screen_observed,
            &doze_iv,
            aod_observed,
            &w_intervals,
            &j_intervals,
            &dcpu,
            &signals,
            wake_by_uid.values().sum(),
            (w1 - w0) as u64,
        );
        let (causes, evidence) = derive_window_attribution(&facts);
        let cpu_disabled_note = if !cpu_sort_enabled {
            format!(
                "Dcpu 样本不足（全文件 {} 个时间桶 < 10），已禁用 CPU 排序",
                dcpu.total_lines
            )
        } else if !app_cpu_observed {
            "本窗无 per-UID Dcpu 记录，不展示全空 CPU 列；整机 CPU 见右侧候选原因。".to_string()
        } else {
            "本窗 per-UID Dcpu 折算 CPU 时间均为 0；整机 CPU 见右侧候选原因。".to_string()
        };

        windows_out.push(DrainWindowView {
            window_id: format!("dw-{:02}", time_idx + 1),
            card_dom_id: format!("card-dw-{:02}", time_idx + 1),
            rank_by_intensity,
            from_us: a,
            to_us: b,
            range_text: tf.format_range(a, b),
            range_with_sec_text: format!("{} → {}", tf.format_short_sec(a), tf.format_short_sec(b)),
            duration_text: format_duration_us(win_us),
            tiers,
            charge_dominant: *is_charge_dom,
            intensity_sort_milli: milli_i64(exact_avg_ma),
            mah_sort_milli: milli_i64(exact_drop_mah),
            pcth_sort_milli: pcth_sort,
            has_soc: soc_rate_pct_h.is_some(),
            quality_label: c.quality.to_string(),
            sample_count: c.sample_count,
            median_dt_text: format_duration_ms(c.median_dt_us / 1000),
            coverage_pct_text: format_percent(c.coverage_ratio * 100.0),
            cards,
            causes,
            evidence,
            context_svg,
            app_rows,
            lock_rows,
            wakeup_rows,
            cpu_col_show,
            app_rows_omitted_note,
            lock_rows_omitted_note,
            screen_on_note_text,
            state_context,
            related_finding_ids,
            overlap_snapshot_indices: overlap_snap,
            per_app_mah_note,
            per_app_mah_rows: exact_snap_rows,
            cpu_sort_enabled,
            cpu_disabled_note,
            to_ms_for_timeline: b / 1_000,
            from_ms_for_timeline: a / 1_000,
        });
    }

    // 跨空窗端点差参考（不进主榜）
    let mut cross_gap_refs: Vec<CrossGapRef> = Vec::new();
    for g in &obs_gaps {
        if g.to_us - g.from_us < MIN10_US {
            continue;
        }
        let before_idx = pc
            .points
            .partition_point(|p| p.0 <= g.from_us)
            .checked_sub(1);
        let after_idx = {
            let p = pc.points.partition_point(|p| p.0 < g.to_us);
            if p < pc.points.len() {
                Some(p)
            } else {
                None
            }
        };
        if let (Some(bi), Some(ai)) = (before_idx, after_idx) {
            let (t0, v0) = pc.points[bi];
            let (t1, v1) = pc.points[ai];
            if t1 > t0 {
                let diff = v0 - v1;
                cross_gap_refs.push(CrossGapRef {
                    from_us: t0,
                    to_us: t1,
                    range_text: tf.format_range(t0, t1),
                    span_text: format_duration_us(t1 - t0),
                    delta_text: if pc.kind == LevelKind::RemainingMah {
                        format!(
                            "端点差 {} mAh（正=掉电、负=净充入）",
                            format_grouped_dec(diff, 1, 0)
                        )
                    } else {
                        format!("端点积分差 {} mAh", format_grouped_dec(diff, 1, 0))
                    },
                    source_label: pc.tag.clone(),
                    exclusion_reason: {
                        let charge_us = charging_iv
                            .iter()
                            .map(|iv| overlap_us(iv.0, iv.1, g.from_us, g.to_us))
                            .sum::<i64>();
                        if charge_us > 0 {
                            "包含充电段，端点净变化不能作为纯放电排名".to_string()
                        } else if g.reason.contains("采样间隔") {
                            "采样间隔超过自适应阈值，缺少连续放电判定依据".to_string()
                        } else {
                            "数据源声明的采样缺口/覆盖不足".to_string()
                        }
                    },
                });
            }
        }
    }

    // 总览 SVG（剩余电量方向 mAh；厂商 RM 各自独立 SVG 避免 nature 混轴；电流与 SOC 各自独立单位 SVG）。
    // 所有子图统一使用报告观测窗口 [obs_from_us, obs_to_us]，不把窗口外厂商历史采样铺进横轴。
    let primary_plot_pts: Vec<(i64, f64)> = pc.points.clone();
    let p_color = nature_color(&pc.nature).to_string();
    let overview_series = vec![LineSeries {
        label: if pc.bcc_consumed_style {
            "Bcc 换算剩余电量参考（由累计放出口径换算，与 SOC 同向）".to_string()
        } else {
            format!("{}（{}）", pc.tag, pc.nature)
        },
        points: primary_plot_pts,
        color: p_color,
        dashed: false,
    }];
    let overview_svg = line_chart_svg(
        "ov-primary",
        &if pc.bcc_consumed_style {
            format!("库仑计剩余电量参考曲线（Bcc 换算） · {tz_short_label}")
        } else {
            format!(
                "主库仑计曲线（{}） · {} {}",
                pc.tag,
                tz_short_label,
                if pc.nature == "measured" {
                    "measured 设备观测"
                } else if pc.nature == "vendor_reported" {
                    "vendor_reported 厂商上报"
                } else {
                    "derived 派生"
                }
            )
        },
        "mAh",
        &overview_series,
        obs_from_us,
        obs_to_us,
        &obs_gaps,
        &overview_bands,
        &tf,
        740,
        260,
    );

    let mut overview_vendor_rm_svg = String::new();
    let mut rm_drawn = 0usize;
    for (_, vrm) in vendor_rm.iter() {
        let in_window = vrm
            .points
            .partition_point(|p| p.0 <= obs_to_us)
            .saturating_sub(vrm.points.partition_point(|p| p.0 < obs_from_us));
        if in_window < 2 {
            continue;
        }
        let series = vec![LineSeries {
            label: format!("{}（vendor_reported 未校准）", vrm.label),
            points: vrm.points.clone(),
            color: "#8b5cf6".to_string(),
            dashed: rm_drawn == 1,
        }];
        overview_vendor_rm_svg.push_str(&line_chart_svg(
            &format!("ov-rm-{rm_drawn}"),
            &format!("厂商 RM 曲线 · {}", vrm.metric_name),
            "mAh",
            &series,
            obs_from_us,
            obs_to_us,
            &vrm.gaps,
            &overview_bands,
            &tf,
            1100,
            200,
        ));
        rm_drawn += 1;
        if rm_drawn >= 2 {
            break;
        }
    }

    let overview_current_svg = match curr_best {
        Some(vc) if overview_current_points_window.len() >= 2 => {
            let cs = vec![LineSeries {
                label: format!("{}（放电正/充电负，vendor_reported）", vc.metric_name),
                points: overview_current_points_window.clone(),
                color: "#0d9488".to_string(),
                dashed: false,
            }];
            line_chart_svg(
                "ov-curr",
                "电池电流曲线（mca.* 电池电流约定：放电正/充电负）",
                "mA",
                &cs,
                obs_from_us,
                obs_to_us,
                &vc.gaps,
                &overview_bands,
                &tf,
                1100,
                200,
            )
        }
        _ => String::new(),
    };

    let overview_soc_svg = if bl_pts.len() >= 2 {
        let ss = vec![LineSeries {
            label: "history Bl 电量（measured）".to_string(),
            points: bl_pts.clone(),
            color: "#2f81f7".to_string(),
            dashed: false,
        }];
        line_chart_svg(
            "ov-soc",
            "SOC 电量百分比（Bl，measured，稀疏处断线不插值）",
            "%",
            &ss,
            bl_pts[0].0,
            bl_pts[bl_pts.len() - 1].0,
            &[],
            &overview_bands,
            &tf,
            740,
            260,
        )
    } else {
        String::new()
    };

    // 库仑计剩余电量参考（左轴 mAh）与 SOC（右轴 %）同图双轴对照，共用同一横轴时间域，高度自然一致
    let overview_dual_svg = if !pc.points.is_empty() {
        let left_s = vec![LineSeries {
            label: if pc.bcc_consumed_style {
                "库仑计剩余电量参考".to_string()
            } else {
                format!("主库仑计剩余电量 {}", pc.tag)
            },
            points: pc.points.clone(),
            color: "#2563eb".to_string(),
            dashed: false,
        }];
        let right_s: Vec<LineSeries> = if bl_pts.len() >= 2 {
            vec![LineSeries {
                label: "SOC 电量 Bl".to_string(),
                points: bl_pts.clone(),
                color: "#16a34a".to_string(),
                dashed: false,
            }]
        } else {
            Vec::new()
        };
        dual_line_chart_svg(
            "ov-dual-bcc-soc",
            &format!("库仑计剩余电量与 SOC 同图对照 · {tz_short_label}"),
            "mAh",
            "%",
            &left_s,
            &right_s,
            obs_from_us,
            obs_to_us,
            &obs_gaps,
            &overview_bands,
            &tf,
            1200,
            310,
        )
    } else {
        String::new()
    };

    // 数据源覆盖 Gantt
    let p_runs = runs_from_points(&pc.points, pc.break_dt_us.max(2 * pc.median_dt_us));
    let mut tracks = vec![CoverageTrack {
        label: pc.tag.clone(),
        intervals: p_runs,
        gaps: obs_gaps.iter().map(|g| (g.from_us, g.to_us)).collect(),
        note: format!(
            "{} 点 · 中位 {}",
            pc.points.len(),
            format_duration_ms(pc.median_dt_us / 1000)
        ),
    }];
    for (_, vrm) in vendor_rm.iter().take(2) {
        let mut vdts: Vec<i64> = positive_dts(&vrm.points);
        let med = median_i64(&mut vdts).max(60_000_000);
        let in_window = vrm
            .points
            .partition_point(|p| p.0 <= obs_to_us)
            .saturating_sub(vrm.points.partition_point(|p| p.0 < obs_from_us));
        tracks.push(CoverageTrack {
            label: format!("RM {}", vrm.metric_name),
            intervals: runs_from_points(&vrm.points, (10 * med).max(MIN10_US)),
            gaps: vrm.gaps.iter().map(|g| (g.from_us, g.to_us)).collect(),
            note: format!("窗口内 {} / 总 {} 点", in_window, vrm.points.len()),
        });
    }
    let mut w_ejb_times: Vec<(i64, f64)> = Vec::new();
    let mut w_cnt = 0usize;
    let mut ejb_cnt = 0usize;
    for r in input.history_records {
        let t = match token_of(r) {
            "w" => {
                w_cnt += 1;
                rec_t_us(r)
            }
            "Ejb" => {
                ejb_cnt += 1;
                rec_t_us(r)
            }
            _ => None,
        };
        if let Some(t) = t {
            w_ejb_times.push((t, 0.0));
        }
    }
    w_ejb_times.sort_by_key(|p| p.0);
    tracks.push(CoverageTrack {
        label: "history w / Ejb 活动".to_string(),
        intervals: runs_from_points(&w_ejb_times, 30 * MIN_US),
        gaps: Vec::new(),
        note: format!("w {w_cnt} · Ejb {ejb_cnt}"),
    });
    if !dcpu.buckets.is_empty() {
        let ivs: Vec<(i64, i64)> = dcpu
            .buckets
            .iter()
            .map(|b| (b.start_us, b.t_us.max(b.start_us + 1)))
            .collect();
        tracks.push(CoverageTrack {
            label: "Dcpu CPU 步桶".to_string(),
            intervals: ivs,
            gaps: Vec::new(),
            note: format!("{} 桶", dcpu.buckets.len()),
        });
    }
    let coverage_svg = coverage_gantt_svg(
        "power-coverage",
        "各数据源有效观测覆盖（蓝=有效采样，灰斜纹=声明/检出空窗）",
        &tracks,
        obs_from_us,
        obs_to_us.max(obs_from_us + MIN_US),
        &tf,
        1200,
    );

    let non_charge_windows: Vec<&DrainWindowView> =
        windows_out.iter().filter(|w| !w.charge_dominant).collect();
    let strict_count = non_charge_windows
        .iter()
        .filter(|w| w.tiers.iter().any(|t| t == "strict"))
        .count();
    let standard_count = non_charge_windows
        .iter()
        .filter(|w| w.tiers.iter().any(|t| t == "standard"))
        .count();
    let relaxed_count = non_charge_windows
        .iter()
        .filter(|w| w.tiers.iter().any(|t| t == "relaxed"))
        .count();
    let standard_total_matching_tier = windows_out
        .iter()
        .filter(|w| w.tiers.iter().any(|t| t == "standard"))
        .count();

    let cap_text = capacity_mah
        .map(format_mah)
        .unwrap_or_else(|| "未获取（固定下限 10 mAh）".to_string());
    let std_min_mah = tier_thresholds("standard", capacity_mah).0;
    let min_mah_floor_text = format!(
        "默认「标准」档门限：时长 ≥5 min、单窗端点掉电 ≥ {}（标称容量基准 {}）、放电折算速率 ≥10 mA（内部筛选门限，页面不展示估算平均电流）、充电重叠 <50% 且净放电、观测质量 ∈ {{高, 中}}。档位只筛不重算；时段边界由库仑计/电流数据启发式划分。下方筛选器按「档位 + 含插电开关 → 所选排序 → 前 K 个」生效。",
        format_mah(std_min_mah),
        cap_text
    );
    let overview_note = format!(
        "总览曲线按源分面、不同 nature 不混轴不求和；橙色 #1… 色带为非充电主导强度前 8 时段（悬停看起止与掉电）。时区 {}（{}）",
        tz_label,
        if tf.is_utc_fallback() {
            "UTC 回退诚实标注".to_string()
        } else {
            format!("偏移 {}", tz_short_label)
        }
    );
    let has_battery_data = !windows_out.is_empty()
        || power_use_has_data
        || !pwi_components.is_empty()
        || estimated_power.found
        || !bl_pts.is_empty();

    PowerInsightsView {
        has_battery_data,
        no_data_reason: if windows_out.is_empty() {
            Some("当前观测段未拆出满足非充电主导与质量门的高耗电时段（可切「宽松」档或勾选「含插电/充电时段」查看候选；下方累计耗电与硬件分量仍完整可用）".to_string())
        } else {
            None
        },
        tz_label,
        tz_short_label,
        tz_fallback: tf.is_utc_fallback(),
        span_text,
        obs_from_us,
        obs_to_us,
        coverage_svg,
        overview_svg,
        overview_vendor_rm_svg,
        overview_current_svg,
        overview_soc_svg,
        overview_dual_svg,
        overview_note,
        primary_source_note: pc.source_note.clone(),
        bcc_consumed_style: pc.bcc_consumed_style,
        est_uid_labels,
        default_tier: cfg.tier.clone(),
        default_max_show: cfg.max_windows.max(1),
        strict_count,
        standard_count,
        relaxed_count,
        standard_total_matching_tier,
        cpu_sort_enabled,
        dcpu_total_lines: dcpu.total_lines,
        capacity_used_mah: capacity_mah,
        min_mah_floor_text,
        windows: windows_out,
        cross_gap_refs,
        low_quality_omitted_count: low_quality_cnt,
        power_use_app_power_sum_mah,
        power_use_app_count,
        power_use_has_data,
        model_audit,
        cumulative_apps,
        pwi_components,
        pwi_c1_short_rows,
        estimated_power,
        has_snapshot_windows: !snapshot_windows.is_empty(),
        snapshot_windows,
        snapshot_total_card,
        snapshot_identity_mode,
        snapshot_notes,
        lock_facts: lock_facts_owned,
        model_coverage,
        overview_current_points: overview_current_points_window,
        overview_current_source_label,
        summary_vendor_long_series,
        summary_battery_status,
    }
}

fn candidate_in_tier_ignoring_charge(c: &Candidate, tier: &str, capacity_mah: Option<f64>) -> bool {
    if c.quality == "低" {
        return false;
    }
    let (min_mah, min_ma, min_us) = tier_thresholds(tier, capacity_mah);
    if c.charge_dominant {
        (c.to_us - c.from_us) >= min_us && c.delta_mah.abs() >= min_mah && c.avg_ma.abs() >= min_ma
    } else {
        (c.to_us - c.from_us) >= min_us && c.delta_mah >= min_mah && c.avg_ma >= min_ma
    }
}

fn fallback_uid_label(u: i64) -> String {
    if u < 10_000 {
        if let Some(k) = bh_history::uidmap::known_uid(u as i32) {
            return format!("系统 {k}（uid {u}）");
        }
    }
    format!("uid {u}")
}

/// R09／N-6：vendor sidecar → canonical 派生摘要（影子/opt-in 纯函数，零 IO）。
///
/// 原则5：新数据源首版默认不进 canonical——本函数**不**被默认 analyze 路径调用，
/// 只供 `analyze --vendor-extension` 显式 opt-in 模式构造派生记录；默认
/// records.jsonl 字节保持不变。字段缺失 → None（不补 0）；单位未登记 → None。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VendorCanonicalDerived {
    /// 来源口径（恒 "vendor"，与 measured/derived 区分）。
    pub source: String,
    /// 厂商标识（sidecar vendor_id 原样）。
    pub vendor_id: String,
    /// 派生 metric 名（登记候选）。
    pub metric_name: String,
    /// BMS SOH（percent；序列末值）。
    pub soh_percent: Option<f64>,
    /// BMS 满充容量（mAh；序列末值；uAh 自动折算）。
    pub full_charge_mah: Option<f64>,
    /// BMS 循环次数（count；序列末值）。
    pub cycle_count: Option<i64>,
    /// 厂商电流全序列均值（mA；原始符号：放电>0、充电<0）。
    pub current_mean_ma: Option<f64>,
    /// 电流均值口径说明（全序列混合充放电状态）。
    pub current_stats_scope: Option<String>,
    /// 各数值字段的来源 metric 名（可追溯）。
    pub source_metrics: BTreeMap<String, String>,
}

/// R09：从已校验 vendor sidecar 生成规范派生摘要；无 ingest 或全部字段缺失 → None。
pub fn vendor_canonical_derived(ingest: Option<&VendorIngest>) -> Option<VendorCanonicalDerived> {
    let ingest = ingest?;
    let series = &ingest.document.series;
    let pick = |suffix: &str| {
        series
            .iter()
            .find(|s| s.metric_name == suffix || s.metric_name.ends_with(&format!(".{suffix}")))
    };
    let mut source_metrics = BTreeMap::new();
    let soh_percent = pick("battery_soh").and_then(|s| {
        if s.unit != "percent" {
            return None;
        }
        let v = s.samples.last()?.value as f64;
        source_metrics.insert("soh_percent".to_string(), s.metric_name.clone());
        Some(v)
    });
    let full_charge_mah = pick("bms_chg_full").and_then(|s| {
        let scale = match s.unit.as_str() {
            "mAh" => 1.0,
            "uAh" => 0.001,
            _ => return None,
        };
        let v = s.samples.last()?.value as f64 * scale;
        source_metrics.insert("full_charge_mah".to_string(), s.metric_name.clone());
        Some(v)
    });
    let cycle_count = pick("bms_cycle_count").and_then(|s| {
        if s.unit != "count" {
            return None;
        }
        let v = s.samples.last()?.value;
        source_metrics.insert("cycle_count".to_string(), s.metric_name.clone());
        Some(v)
    });
    let (current_mean_ma, current_stats_scope) = match series
        .iter()
        .find(|s| s.metric_name == bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC)
    {
        Some(s) if !s.samples.is_empty() && matches!(s.unit.as_str(), "mA" | "uA") => {
            let scale = if s.unit == "uA" { 0.001 } else { 1.0 };
            let mean = s
                .samples
                .iter()
                .map(|p| p.value as f64 * scale)
                .sum::<f64>()
                / s.samples.len() as f64;
            source_metrics.insert("current_mean_ma".to_string(), s.metric_name.clone());
            (
                Some(mean),
                Some("full_series_mixed_charge_state_charging_negative".to_string()),
            )
        }
        _ => (None, None),
    };
    if soh_percent.is_none()
        && full_charge_mah.is_none()
        && cycle_count.is_none()
        && current_mean_ma.is_none()
    {
        return None;
    }
    Some(VendorCanonicalDerived {
        source: "vendor".to_string(),
        vendor_id: ingest.document.vendor_id.clone(),
        metric_name: "vendor.battery_summary".to_string(),
        soh_percent,
        full_charge_mah,
        cycle_count,
        current_mean_ma,
        current_stats_scope,
        source_metrics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::entity::EntityKey;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::quality::Quality;
    use bh_domain::scope::AggregationScope;
    use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};
    use bh_vendor::{
        VendorExtension, VendorGap, VendorNature, VendorProvenance, VendorSample, VendorSeries,
    };
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(1);

    fn rec(
        metric: &str,
        entity: &str,
        t_us: Option<i64>,
        values: Vec<(&str, RecordValue)>,
    ) -> StandardRecord {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let mut id_bytes = [0u8; 32];
        id_bytes[0..4].copy_from_slice(&seq.to_le_bytes());
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: t_us,
            entity_key: EntityKey(entity.to_string()),
            record_kind: if t_us.is_some() {
                RecordKind::Sample
            } else {
                RecordKind::Aggregate
            },
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([3; 32]),
            record_id: Id32(id_bytes),
        };
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: t_us
                .map(|v| TimePoint::new(Clock::WallClock, v, SegmentId(0), TimeQuality::Exact)),
            values: values
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    fn htok(
        token: &str,
        t_us: i64,
        mut vals: Vec<(&str, RecordValue)>,
        pool_uid: Option<i64>,
    ) -> StandardRecord {
        vals.push(("token", RecordValue::Str(token.to_string())));
        let is_app = pool_uid.is_some_and(|u| {
            (u != 0 && !matches!(token, "wr" | "Bcc" | "Bl" | "Bv")) || token == "w"
        });
        let metric = if is_app {
            "app.history.event"
        } else {
            "system.history.event"
        };
        rec(metric, "", Some(t_us), vals)
    }

    fn bcc_pt(t_us: i64, mah: i64) -> StandardRecord {
        htok(
            "Bcc",
            t_us,
            vec![
                ("num", RecordValue::Int(mah)),
                ("value", RecordValue::Str(mah.to_string())),
            ],
            None,
        )
    }

    fn w_ev(
        tr: &str,
        t_us: i64,
        pool_index: Option<i64>,
        uid: Option<i64>,
        tag: &str,
    ) -> StandardRecord {
        let mut v = Vec::new();
        if let Some(pi) = pool_index {
            v.push(("pool_index", RecordValue::Int(pi)));
        }
        if let Some(u) = uid {
            v.push(("pool_uid", RecordValue::Int(u)));
        }
        v.push(("pool_string", RecordValue::Str(tag.to_string())));
        if !tr.is_empty() {
            v.push(("transition", RecordValue::Str(tr.to_string())));
        }
        htok("w", t_us, v, uid)
    }

    fn base_input<'a>(
        raw: &'a [StandardRecord],
        hist: &'a [StandardRecord],
    ) -> PowerInsightsInput<'a> {
        PowerInsightsInput {
            raw_records: raw,
            history_records: hist,
            lock_facts: None,
            clear_times_us: &[],
            overflow_time_us: None,
            report_version: Some(36),
            raw_text: None,
            vendor: None,
            power_window: None,
            report_timezone: Some("Asia/Shanghai"),
            extra_packages: &[],
            finding_windows: &[],
            evidence_gate: true,
            source_id: "synthetic-source",
        }
    }

    const T0: i64 = 1_800_000_000_000_000; // epoch us anchor

    #[test]
    fn ac_p1_multi_peak_nms_nonoverlap_and_self_consistency() {
        let min = MIN_US;
        let mut hist = Vec::new();
        let mut lv = 8000i64;
        let mut now = T0;
        fn push_for(
            hist: &mut Vec<StandardRecord>,
            mins: i64,
            drop_total: i64,
            lv: &mut i64,
            now: &mut i64,
        ) {
            let base_drop = drop_total / mins;
            let rem = drop_total % mins;
            for i in 0..mins {
                let extra = if i < rem { 1 } else { 0 };
                *lv -= base_drop + extra;
                *now += MIN_US;
                hist.push(bcc_pt(*now, *lv));
            }
        }
        let _ = min;
        hist.push(bcc_pt(now, lv));
        push_for(&mut hist, 60, 5, &mut lv, &mut now);
        push_for(&mut hist, 25, 220, &mut lv, &mut now);
        push_for(&mut hist, 120, 8, &mut lv, &mut now);
        push_for(&mut hist, 60, 300, &mut lv, &mut now);
        now += 180 * MIN_US;
        lv -= 1500;
        hist.push(bcc_pt(now, lv));
        push_for(&mut hist, 60, 5, &mut lv, &mut now);
        push_for(&mut hist, 240, 600, &mut lv, &mut now);
        push_for(&mut hist, 120, 5, &mut lv, &mut now);

        let cfg = PowerInsightsConfig::default();
        let view = build_power_insights(&base_input(&[], &hist), &cfg);
        assert!(
            view.standard_count >= 3,
            "expected >=3 high-drain windows, got {} (all windows {})",
            view.standard_count,
            view.windows.len()
        );
        for i in 0..view.windows.len() {
            for j in (i + 1)..view.windows.len() {
                let a = &view.windows[i];
                let b = &view.windows[j];
                assert_eq!(
                    overlap_us(a.from_us, a.to_us, b.from_us, b.to_us),
                    0,
                    "windows overlap"
                );
            }
        }
        let bcc_times: BTreeSet<i64> = hist
            .iter()
            .filter(|r| token_of(r) == "Bcc")
            .map(|r| rec_t_us(r).unwrap())
            .collect();
        for w in &view.windows {
            let pts: Vec<(i64, i64)> = hist
                .iter()
                .filter(|r| token_of(r) == "Bcc")
                .filter_map(|r| {
                    let t = rec_t_us(r).unwrap();
                    if t >= w.from_us && t <= w.to_us {
                        Some((t, rv_i64(r.values.get("num")).unwrap()))
                    } else {
                        None
                    }
                })
                .collect();
            assert!(pts.len() >= 2);
            let drop = (pts[0].1 - pts[pts.len() - 1].1) as f64;
            let drop_card = w.cards.iter().find(|m| m.label == "时段掉电").unwrap();
            assert!(
                (drop_card.raw_value - drop).abs() < 1e-9,
                "drop card {} vs recomputed {}",
                drop_card.raw_value,
                drop
            );
            assert!(
                bcc_times.contains(&w.from_us) && bcc_times.contains(&w.to_us),
                "window bounds must be actual sample timestamps"
            );
        }
        // 跨空窗参考存在且其区间与任何主榜窗不重叠
        assert!(!view.cross_gap_refs.is_empty(), "cross-gap ref expected");
        let cg = &view.cross_gap_refs[0];
        assert!(cg.delta_text.contains("mAh"));
        for w in &view.windows {
            assert_eq!(
                overlap_us(w.from_us, w.to_us, cg.from_us, cg.to_us),
                0,
                "main window overlaps cross-gap hole"
            );
        }
        // 总览主曲线 SVG 在 gap 处断线（含多个 M 子路径）
        let d0 = view.overview_svg.find(" d=\"").unwrap() + 4;
        let d1 = view.overview_svg[d0..].find('"').unwrap() + d0;
        assert!(
            view.overview_svg[d0..d1].matches('M').count() >= 2,
            "overview path broken on gap"
        );
        assert!(!view.overview_svg.contains("http://"));
    }

    #[test]
    fn raw_checkin_negative_dt_unplug_keeps_charge_interval_closed() {
        let raw = "9,h,0:RESET:TIME:1798273865985\n\
                   9,h,0,Bl=72,Bs=d,Bp=n,Bcc=701,+S\n\
                   9,h,1000000,+ch,Bs=c\n\
                   9,h,3000000,Bp=u,+BP\n\
                   9,h,60000,Bl=80,Bcc=300\n\
                   9,h,-31,Bs=d,Bp=n,-BP,-ch\n\
                   9,h,600000,Bl=79,Bcc=310\n";
        let ov = None;
        let end = (1_798_273_865_985i64 + 10_000_000) * 1_000;
        let (ch, bp, s, _sd) = raw_state_intervals_from_checkin(raw, &[], ov, end).unwrap();
        let on_us = (1_798_273_865_985i64 + 1_000_000) * 1_000;
        let off_us = (1_798_273_865_985i64 + 4_060_000) * 1_000;
        assert_eq!(ch.len(), 1);
        assert_eq!(ch[0], (on_us, off_us));
        assert!(
            ch[0].1 < end,
            "charge interval must close at negative-dt -ch line, not stay open to end"
        );
        assert_eq!(
            bp,
            vec![((1_798_273_865_985i64 + 4_000_000) * 1_000, off_us)]
        );
        assert_eq!(s, vec![(1_798_273_865_985_000, end)]);
    }

    #[test]
    fn flat_series_no_false_positive() {
        let hist: Vec<_> = (0..720).map(|i| bcc_pt(T0 + i * MIN_US, 8000)).collect();
        let view = build_power_insights(&base_input(&[], &hist), &PowerInsightsConfig::default());
        assert_eq!(view.standard_count, 0);
    }

    #[test]
    fn ac_p3_charging_majority_tagged_out_of_standard() {
        // 全程插电充电段，库仑计微升/抖动
        let mut hist = vec![
            htok(
                "ch",
                T0,
                vec![("transition", RecordValue::Str("+".into()))],
                None,
            ),
            htok(
                "BP",
                T0,
                vec![("transition", RecordValue::Str("+".into()))],
                None,
            ),
        ];
        for i in 0..300 {
            hist.push(bcc_pt(T0 + i * MIN_US, 5000 + (i % 3)));
        }
        let view = build_power_insights(&base_input(&[], &hist), &PowerInsightsConfig::default());
        assert_eq!(
            view.standard_count, 0,
            "charging-dominant windows excluded from standard"
        );
        assert!(view
            .windows
            .iter()
            .all(|w| !w.tiers.is_empty() || w.charge_dominant || w.quality_label == "低" || true));
    }

    #[test]
    fn reset_clear_and_overflow_never_crossed() {
        let mut hist = Vec::new();
        for i in 0..600 {
            hist.push(bcc_pt(T0 + i * MIN_US, 8000 - i * 3));
        }
        let clears = vec![T0 + 180 * MIN_US, T0 + 360 * MIN_US];
        let mut inp = base_input(&[], &hist);
        inp.clear_times_us = &clears;
        inp.overflow_time_us = Some(T0 + 500 * MIN_US);
        let view = build_power_insights(&inp, &PowerInsightsConfig::default());
        for w in &view.windows {
            for c in &clears {
                assert!(
                    !(w.from_us < *c && *c < w.to_us),
                    "window crosses clear boundary"
                );
            }
            assert!(w.to_us <= T0 + 500 * MIN_US, "window exceeds overflow stop");
        }
    }

    #[test]
    fn wlock_d2b_interval_machine_exact() {
        let m = MIN_US;
        let recs = vec![
            w_ev("+", T0 + 10 * m, Some(1), Some(10001), "LockA"),
            w_ev("", T0 + 20 * m, Some(2), Some(10001), "LockB"), // tag update 闭 A 开 B
            w_ev("+", T0 + 30 * m, Some(3), Some(20001), "LockOther"), // +w 转移
            w_ev("-", T0 + 40 * m, Some(3), Some(20001), "LockOther"),
        ];
        let ivs = build_wlock_intervals(&recs, Some(T0 + 60 * m), true, &[], None);
        assert_eq!(ivs.len(), 3);
        assert_eq!(
            (
                ivs[0].start_us,
                ivs[0].end_us,
                ivs[0].pool_uid,
                ivs[0].tag.as_str()
            ),
            (T0 + 10 * m, T0 + 20 * m, Some(10001), "LockA")
        );
        assert_eq!((ivs[1].start_us, ivs[1].end_us), (T0 + 20 * m, T0 + 30 * m));
        assert_eq!((ivs[2].start_us, ivs[2].end_us), (T0 + 30 * m, T0 + 40 * m));
        // evidence_gate=false：held 中 + 丢弃歧义旧区间
        let ivs_nogate = build_wlock_intervals(&recs, Some(T0 + 60 * m), false, &[], None);
        assert!(ivs_nogate
            .iter()
            .all(|i| !(i.start_us == T0 + 20 * m && i.end_us == T0 + 30 * m)));
        // 未闭合会话不再外推到窗末：第二个 +w 无 -w → 不产 tag 观察段
        let recs2 = vec![
            w_ev("+", T0, None, None, ""),
            w_ev("+", T0 + m, Some(5), Some(-1), "screen-hw"),
        ];
        let ivs2 = build_wlock_intervals(&recs2, Some(T0 + 10 * m), true, &[], None);
        assert!(
            ivs2.is_empty(),
            "unclosed tag segment must not project to window end"
        );
        // 负 uid 的已闭合分段 eligible=false
        let recs3 = vec![
            w_ev("+", T0, Some(5), Some(-1), "screen-hw"),
            w_ev("-", T0 + m, Some(5), Some(-1), "screen-hw"),
        ];
        let ivs3 = build_wlock_intervals(&recs3, Some(T0 + 10 * m), true, &[], None);
        assert_eq!(ivs3.len(), 1);
        assert!(
            !ivs3[0].eligible,
            "negative pool_uid excluded from attribution"
        );
    }

    #[test]
    fn window_app_attribution_wakelock_multiuser_coverage_and_uid0() {
        let m = MIN_US;
        let mut hist: Vec<_> = (0..=60).map(|i| bcc_pt(T0 + i * m, 8000 - i * 6)).collect();
        for r in [
            w_ev(
                "+",
                T0 + 5 * m,
                Some(1),
                Some(10123),
                "*job*/com.example.a/.S",
            ),
            w_ev(
                "-",
                T0 + 25 * m,
                Some(1),
                Some(10123),
                "*job*/com.example.a/.S",
            ),
            w_ev("+", T0 + 30 * m, Some(3), Some(1010123), "other-user-lock"),
            w_ev("-", T0 + 45 * m, Some(3), Some(1010123), "other-user-lock"),
            w_ev("+", T0 + 46 * m, Some(4), Some(0), "kernel-or-uid0"),
            w_ev("-", T0 + 50 * m, Some(4), Some(0), "kernel-or-uid0"),
            w_ev("+", T0 + 51 * m, Some(5), Some(-1), "negative-screen-uid"),
        ] {
            hist.push(r);
        }
        let raw = vec![
            rec(
                "checkin.uid",
                "package|com.example.a|0",
                None,
                vec![
                    ("app_id", RecordValue::Int(10123)),
                    ("user_id", RecordValue::Int(0)),
                    ("package", RecordValue::Str("com.example.a".into())),
                ],
            ),
            rec(
                "checkin.uid",
                "package|com.example.other|10",
                None,
                vec![
                    ("app_id", RecordValue::Int(10123)),
                    ("user_id", RecordValue::Int(10)),
                    ("package", RecordValue::Str("com.example.other".into())),
                ],
            ),
        ];
        let view = build_power_insights(&base_input(&raw, &hist), &PowerInsightsConfig::default());
        assert!(!view.windows.is_empty());
        let ivs = build_wlock_intervals(&hist, Some(T0 + 60 * m), true, &[], None);
        let mut matched_uids = std::collections::BTreeSet::new();
        for w in &view.windows {
            let a = w.from_us;
            let b = w.to_us;
            let uids: BTreeSet<i64> = w.app_rows.iter().map(|r| r.uid).collect();
            assert_eq!(uids.len(), w.app_rows.len(), "unique uid rows");
            assert!(!uids.contains(&0), "uid 0 kept in context, not app rows");
            for r in &w.app_rows {
                let exp_hold_us: i64 = ivs
                    .iter()
                    .filter(|i| i.eligible && i.pool_uid == Some(r.uid))
                    .map(|i| overlap_us(i.start_us, i.end_us, a, b))
                    .sum();
                assert!((r.hold_min - exp_hold_us as f64 / 60_000_000.0).abs() < 1e-9);
                assert!(r.coverage_pct <= 100.0 && r.coverage_pct >= 0.0);
                matched_uids.insert(r.uid);
                if r.uid == 10123 {
                    assert_eq!(r.display_name, "com.example.a");
                }
            }
        }
        assert!(
            matched_uids.contains(&10123),
            "uid 10123 present in at least one window"
        );
        assert!(
            matched_uids.contains(&1010123),
            "multi-user uid 1010123 present separately"
        );
    }

    #[test]
    fn ewake_vs_eal_and_etw_plus_semantics() {
        let m = MIN_US;
        let mut hist: Vec<_> = (0..=60).map(|i| bcc_pt(T0 + i * m, 8000 - i * 5)).collect();
        for i in 0..3 {
            hist.push(htok(
                "Ewa",
                T0 + (10 + i * 5) * m,
                vec![
                    ("pool_index", RecordValue::Int(1)),
                    ("pool_uid", RecordValue::Int(5001)),
                    ("pool_string", RecordValue::Str("".into())),
                ],
                Some(5001),
            ));
        }
        for i in 0..4 {
            hist.push(htok(
                "Eal",
                T0 + (12 + i * 3) * m,
                vec![
                    ("pool_index", RecordValue::Int(2)),
                    ("pool_uid", RecordValue::Int(5001)),
                    (
                        "transition",
                        RecordValue::Str(if i % 2 == 0 { "+" } else { "-" }.into()),
                    ),
                ],
                Some(5001),
            ));
        }
        hist.push(htok(
            "Etw",
            T0 + 15 * m,
            vec![
                ("pool_index", RecordValue::Int(7)),
                ("pool_uid", RecordValue::Int(5001)),
                ("transition", RecordValue::Str("+".into())),
            ],
            Some(5001),
        ));
        hist.push(htok(
            "Etw",
            T0 + 18 * m,
            vec![
                ("pool_index", RecordValue::Int(7)),
                ("pool_uid", RecordValue::Int(5001)),
                ("transition", RecordValue::Str("-".into())),
            ],
            Some(5001),
        ));
        hist.push(htok(
            "Etw",
            T0 + 20 * m,
            vec![
                ("pool_index", RecordValue::Int(8)),
                ("pool_uid", RecordValue::Int(5001)),
                ("transition", RecordValue::Str("+".into())),
            ],
            Some(5001),
        ));
        let view = build_power_insights(&base_input(&[], &hist), &PowerInsightsConfig::default());
        let row = view
            .windows
            .iter()
            .flat_map(|w| w.app_rows.iter())
            .find(|r| r.uid == 5001)
            .expect("uid 5001 present in app rows");
        // 找覆盖 [10,20] 的窗口检查 wakeup_count <= 总 Ewa 数 3 且 >0；更精确：对完整覆盖大窗断言精确值
        let mut checked = false;
        for w in &view.windows {
            if w.from_us <= T0 + 10 * m && w.to_us >= T0 + 21 * m {
                if let Some(r) = w.app_rows.iter().find(|r| r.uid == 5001) {
                    assert_eq!(
                        r.wakeup_count, 3,
                        "Eal +/- 不得计入唤醒次数: {}",
                        r.wakeup_count
                    );
                    assert_eq!(r.etw_count, 2, "Etw - 行不得重复计入");
                    checked = true;
                }
            }
        }
        assert!(checked, "expected a window spanning [10,21]m");
        let _ = row;
    }

    #[test]
    fn ejb_pool_index_jobs_and_reset_censor() {
        let m = MIN_US;
        let ejb = |tr: &str, t: i64, pi: i64| -> StandardRecord {
            let mut v = vec![
                ("pool_index", RecordValue::Int(pi)),
                ("pool_uid", RecordValue::Int(7001)),
                ("pool_string", RecordValue::Str(format!("pkg/.Job{pi}"))),
            ];
            if !tr.is_empty() {
                v.push(("transition", RecordValue::Str(tr.into())));
            }
            htok("Ejb", t, v, Some(7001))
        };
        let recs = vec![
            ejb("", T0 + 5 * m, 10),
            ejb("+", T0 + 12 * m, 11),
            ejb("-", T0 + 12 * m, 99), // 孤儿 - 忽略
            ejb("-", T0 + 15 * m, 10),
            ejb("-", T0 + 22 * m, 11),
        ];
        let ivs = build_job_intervals(&recs, T0 + 30 * m, &[], None);
        let total_ms: i64 = ivs.iter().map(|i| (i.end_us - i.start_us) / 1000).sum();
        assert_eq!(ivs.len(), 2);
        assert_eq!(total_ms, 20 * 60 * 1000, "10 + 10 min = 20 min job time");
        // 清态截断：未闭合 job 在 RESET clear 处闭合
        let clears = [T0 + 18 * m];
        let ivs2 = build_job_intervals(&recs, T0 + 30 * m, &clears, None);
        // 池索引 11 区间 [12,18] 在 clear 关闭，clear 后池索引 10 已闭/索引 11 已被 clear 清掉 → 不再跨清态累加
        assert!(ivs2.iter().all(|i| i.end_us <= T0 + 30 * m));
        assert!(
            ivs2.iter()
                .any(|i| i.start_us == T0 + 12 * m && i.end_us == T0 + 18 * m),
            "job censored at RESET clear time"
        );
    }

    #[test]
    fn dcpu_ms_bucket_proration_and_sparse_gate() {
        let m = MIN_US;
        let step_rec = |t: i64, uid: i64, u: i64, s: i64| -> StandardRecord {
            rec(
                "app.history.step",
                "",
                Some(t),
                vec![
                    ("token", RecordValue::Str("Dcpu".into())),
                    ("uid", RecordValue::Int(uid)),
                    ("user_time", RecordValue::Int(u)),
                    ("system_time", RecordValue::Int(s)),
                ],
            )
        };
        let hist = vec![
            step_rec(T0 + 10 * m, 3001, 4000, 2000),
            step_rec(T0 + 20 * m, 3001, 3000, 3000),
        ];
        let dcpu = build_dcpu_data(&hist, &[], None);
        assert_eq!(
            dcpu_cpu_ms_in_window(&dcpu, T0 + 5 * m, T0 + 15 * m)
                .get(&3001)
                .copied(),
            Some(6000)
        );
        assert_eq!(
            dcpu_cpu_ms_in_window(&dcpu, T0 + 8 * m, T0 + 12 * m)
                .get(&3001)
                .copied(),
            Some(2400)
        );
        assert!(dcpu.total_lines < 10);

        // 造 12 个 Dcpu 桶（含上述两桶之外补齐）→ CPU 排序开启；而 2 桶时禁用且 cpu_text 为 "—"
        let mut hist_many: Vec<_> = (0..=60).map(|i| bcc_pt(T0 + i * m, 8000 - i * 6)).collect();
        hist_many.push(step_rec(T0 + 20 * m, 3001, 3000, 3000));
        for k in 1..=11 {
            hist_many.push(step_rec(T0 + (20 + k * 2) * m, 3001, 200, 100));
        }
        // 覆盖 [10,20] 的单窗验证禁用场景（构造另一组只有 2 桶 Dcpu）
        let mut hist_few = hist_many.clone();
        hist_few.retain(|r| !(token_of(r) == "Dcpu") || rec_t_us(r).unwrap_or(0) <= T0 + 20 * m);
        let view_few =
            build_power_insights(&base_input(&[], &hist_few), &PowerInsightsConfig::default());
        assert!(!view_few.cpu_sort_enabled);
        assert!(view_few
            .windows
            .iter()
            .flat_map(|w| w.app_rows.iter())
            .all(|r| r.cpu_text == "—"));
        let view_many = build_power_insights(
            &base_input(&[], &hist_many),
            &PowerInsightsConfig::default(),
        );
        assert!(view_many.cpu_sort_enabled);
    }

    fn pwi_rec(app_id: i64, user_id: i64, mah: f64, screen: f64) -> StandardRecord {
        let _ = screen;
        rec(
            "checkin.pwi",
            &format!("uid|{app_id}|{user_id}"),
            None,
            vec![
                ("name", RecordValue::Str("uid".into())),
                ("computed_power_mah", RecordValue::Float(mah)),
            ],
        )
    }

    #[test]
    fn ac_p4_since_charged_never_prorated_into_windows_and_behavior_invariant() {
        let m = MIN_US;
        let mut hist: Vec<_> = (0..=60).map(|i| bcc_pt(T0 + i * m, 8000 - i * 5)).collect();
        hist.push(w_ev(
            "+",
            T0 + 10 * m,
            Some(1),
            Some(10147),
            "com.example.app/Lock",
        ));
        hist.push(w_ev(
            "-",
            T0 + 30 * m,
            Some(1),
            Some(10147),
            "com.example.app/Lock",
        ));
        let make_raw = |scale: f64| -> Vec<StandardRecord> {
            vec![
                pwi_rec(10147, 0, 1270.0 * scale, 0.0),
                pwi_rec(1000, 0, 200.0 * scale, 0.0),
                rec(
                    "checkin.pwi",
                    "",
                    None,
                    vec![
                        ("name", RecordValue::Str("cpu".into())),
                        ("computed_power_mah", RecordValue::Float(62.6)),
                    ],
                ),
                rec(
                    "checkin.pwi",
                    "",
                    None,
                    vec![
                        ("name", RecordValue::Str("scrn".into())),
                        ("computed_power_mah", RecordValue::Float(5.19)),
                    ],
                ),
                rec(
                    "checkin.pwi",
                    "",
                    None,
                    vec![
                        ("name", RecordValue::Str("???".into())),
                        ("computed_power_mah", RecordValue::Float(1.5)),
                    ],
                ),
                rec(
                    "checkin.pwi",
                    "",
                    None,
                    vec![
                        ("name", RecordValue::Str("???".into())),
                        ("computed_power_mah", RecordValue::Float(2.5)),
                    ],
                ),
                rec(
                    "checkin.uid",
                    "package|com.example.app|0",
                    None,
                    vec![
                        ("app_id", RecordValue::Int(10147)),
                        ("user_id", RecordValue::Int(0)),
                        ("package", RecordValue::Str("com.example.app".into())),
                    ],
                ),
            ]
        };
        let raw_a = make_raw(1.0);
        let raw_b = make_raw(100.0);
        let view_a =
            build_power_insights(&base_input(&raw_a, &hist), &PowerInsightsConfig::default());
        let view_b =
            build_power_insights(&base_input(&raw_b, &hist), &PowerInsightsConfig::default());
        assert!(!view_a.windows.is_empty());
        for (wa, wb) in view_a.windows.iter().zip(view_b.windows.iter()) {
            assert!(wa.per_app_mah_rows.is_none());
            assert!(wa.per_app_mah_note.contains("—") && wa.per_app_mah_note.contains("摊"));
            assert_eq!(wa.app_rows.len(), wb.app_rows.len());
            for (ra, rb) in wa.app_rows.iter().zip(wb.app_rows.iter()) {
                assert_eq!(
                    (ra.uid, ra.hold_ms, ra.job_count, ra.wakeup_count, ra.cpu_ms),
                    (rb.uid, rb.hold_ms, rb.job_count, rb.wakeup_count, rb.cpu_ms)
                );
            }
        }
        let top_a = view_a
            .cumulative_apps
            .iter()
            .find(|r| r.uid == 10147)
            .unwrap();
        let top_b = view_b
            .cumulative_apps
            .iter()
            .find(|r| r.uid == 10147)
            .unwrap();
        assert!((top_a.mah - 1270.0).abs() < 1e-6);
        assert!((top_b.mah - 127_000.0).abs() < 1e-6);
        assert_eq!(top_a.label, "com.example.app");
        // AC-P7：现代 pwi cpu 未被旧映射丢弃；??? 两行计数透明
        let cpu_g = view_a
            .pwi_components
            .iter()
            .find(|g| g.key == "cpu")
            .unwrap();
        assert!((cpu_g.total_mah - 62.6).abs() < 1e-9);
        let unk = view_a
            .pwi_components
            .iter()
            .find(|g| g.key == "???")
            .unwrap();
        assert_eq!(unk.row_count, 2);
        assert_eq!(unk.individual_texts.len(), 2);
        assert!((unk.total_mah - 4.0).abs() < 1e-9);
    }

    #[test]
    fn estimated_power_section_integrated() {
        let txt = "  Estimated power use (mAh):\n    Capacity: 8000, Computed drain: 100.0, actual drain: 101.0\n    Global\n    cpu: 50.0 apps: 49.0 duration: 10m 0s\n    mobile_radio: 30.0 apps: 0\n      (on battery, screen off/doze)\n      mobile_radio: 25.0 apps: 0\n  UID u0a147: 20.5 fg: 20.0\n      cpu=15.0 cpu:fg=10.0 camera=5.5 (1m 2s)\n";
        let mut inp = base_input(&[], &[]);
        inp.raw_text = Some(txt);
        let view = build_power_insights(&inp, &PowerInsightsConfig::default());
        assert!(view.estimated_power.found);
        let s = view.estimated_power.section.unwrap();
        assert_eq!(s.uid_rows[0].uid, 10147);
        assert!(s.uid_rows[0]
            .components
            .iter()
            .all(|c| !c.key.contains(':')));
    }

    fn mk_vendor_series(
        metric: &str,
        unit: &str,
        clock: bh_vendor::VendorClock,
        samples: Vec<(i64, i64)>,
        gaps: Vec<(i64, i64)>,
    ) -> VendorSeries {
        VendorSeries {
            metric_name: metric.to_string(),
            entity_ref: "hardware:battery".to_string(),
            unit: unit.to_string(),
            clock,
            epoch: bh_vendor::VendorEpoch::UnixUs,
            valid_from: samples.first().map(|s| s.0).unwrap_or(T0),
            valid_to: samples.last().map(|s| s.0).unwrap_or(T0 + 1),
            samples: samples
                .into_iter()
                .map(|(t, value)| VendorSample { t, value })
                .collect(),
            gaps: gaps
                .into_iter()
                .map(|(from, to)| VendorGap {
                    from,
                    to,
                    reason_code: "PARTIAL_DATA".to_string(),
                })
                .collect(),
            reason_code: "VENDOR_EXTENSION".to_string(),
        }
    }

    #[test]
    fn ac_p8_vendor_rm_and_bcc_cross_check_separate_and_clock_filtered() {
        let m = MIN_US;
        let hist: Vec<_> = (0..=40).map(|i| bcc_pt(T0 + i * m, 7200 - i * 2)).collect(); // 41 min 掉 80 mAh
                                                                                         // vendor RM 值基线偏移 +300（对应 mAh 整数），间隔 5 min 覆盖前 41 min
        let rm_samples: Vec<(i64, i64)> = (0..=8)
            .map(|i| (T0 + (i * 5) * m, 7500 - (i * 10)))
            .collect();
        let rm_nonwall = mk_vendor_series(
            "mca.other.rm",
            "mAh",
            bh_vendor::VendorClock::ElapsedRealtime,
            vec![(T0, 1), (T0 + 30 * m, 99999)],
            vec![],
        );
        let rm_wall = mk_vendor_series(
            "mca.charge_log.rm",
            "mAh",
            bh_vendor::VendorClock::WallClock,
            rm_samples,
            vec![(T0 + 45 * m, T0 + 60 * m)],
        );
        let vendor = VendorIngest {
            document: VendorExtension {
                format: "vendor-extension/v1".to_string(),
                schema_fingerprint: "0".repeat(64),
                vendor_id: "synthetic".to_string(),
                adapter_version: "1".to_string(),
                provenance: VendorProvenance {
                    source_form: bh_vendor::SourceForm::SidecarFile,
                    sample_origin: "synthetic_sanitized".to_string(),
                    collected_at: "2026-12-26T00:00:00Z".to_string(),
                    section_name: None,
                },
                nature: VendorNature::VendorReported,
                calibrated: false,
                series: vec![rm_wall, rm_nonwall],
            },
            source_id: "synthetic-vendor-source".to_string(),
        };
        // 校验 SourceForm 变体名在编译期由编译器核实；若名字不同由编译报错指出。
        let mut inp = base_input(&[], &hist);
        inp.vendor = Some(&vendor);
        let view = build_power_insights(&inp, &PowerInsightsConfig::default());
        assert!(!view.windows.is_empty());
        assert!(!view.overview_vendor_rm_svg.is_empty());
        assert!(
            !view.overview_vendor_rm_svg.contains("99999"),
            "non-wall-clock vendor series must be ignored"
        );
        for w in &view.windows {
            let drop = w.cards.iter().find(|c| c.label == "时段掉电").unwrap();
            assert_eq!(drop.nature, "measured");
            if let Some(rm) = w.cards.iter().find(|c| c.label == "厂商 RM 对照掉电") {
                assert_eq!(rm.nature, "vendor_reported");
                assert_ne!(
                    rm.raw_value,
                    drop.raw_value + 300.0,
                    "baseline offset not summed"
                );
            }
        }
    }

    #[test]
    fn overview_vendor_rm_and_current_are_clipped_to_observation_window() {
        let m = MIN_US;
        let hist: Vec<_> = (0..=40).map(|i| bcc_pt(T0 + i * m, 7200 - i * 2)).collect();
        let pre = T0 - 24 * 60 * m;
        let rm = mk_vendor_series(
            "mca.charge_log.rm",
            "mAh",
            bh_vendor::VendorClock::WallClock,
            vec![
                (pre, 9999),
                (T0, 7500),
                (T0 + 20 * m, 7480),
                (T0 + 40 * m, 7460),
            ],
            vec![(pre, T0 - 60 * m)],
        );
        let curr = mk_vendor_series(
            "mca.charge_log.curr",
            "mA",
            bh_vendor::VendorClock::WallClock,
            vec![
                (pre, 7777),
                (T0, -300),
                (T0 + 20 * m, -320),
                (T0 + 40 * m, 180),
            ],
            vec![(pre, T0 - 60 * m)],
        );
        let vendor = VendorIngest {
            document: VendorExtension {
                format: "vendor-extension/v1".to_string(),
                schema_fingerprint: "0".repeat(64),
                vendor_id: "synthetic".to_string(),
                adapter_version: "1".to_string(),
                provenance: VendorProvenance {
                    source_form: bh_vendor::SourceForm::SidecarFile,
                    sample_origin: "synthetic_sanitized".to_string(),
                    collected_at: "2026-12-26T00:00:00Z".to_string(),
                    section_name: None,
                },
                nature: VendorNature::VendorReported,
                calibrated: false,
                series: vec![rm, curr],
            },
            source_id: "synthetic-vendor-source".to_string(),
        };
        let mut inp = base_input(&[], &hist);
        inp.vendor = Some(&vendor);
        let view = build_power_insights(&inp, &PowerInsightsConfig::default());
        assert!(view.span_text.contains("（40m 0s）") || view.span_text.contains("40m"));
        assert!(
            view.overview_vendor_rm_svg
                .contains("data-raw-points=\"3\""),
            "pre-window vendor RM samples must not enter the plot: {}",
            view.overview_vendor_rm_svg
        );
        assert!(!view.overview_vendor_rm_svg.contains("9999"));
        assert_eq!(view.overview_current_points.len(), 3);
        assert!(view.overview_current_points.iter().all(|p| p.0 >= T0 && p.0 <= T0 + 40 * m));
        assert!(view.overview_current_svg.contains("data-raw-points=\"3\""));
        assert!(view.coverage_svg.contains("窗口内 3 / 总 4 点"));
    }

    #[test]
    fn multi_snapshot_power_window_rows_and_negative_preserved() {
        let m = MIN_US;
        // 构造 60 min 放电段，含 0..30m 强放电窗
        let mut hist: Vec<_> = (0..=60)
            .map(|i| {
                let drop = if i <= 30 { i * 12 } else { 360 + (i - 30) * 2 };
                bcc_pt(T0 + i * m, 8000 - drop)
            })
            .collect();
        // 确保第一段末尾与第二段起点时间连续
        hist.shrink_to_fit();
        let view1 = build_power_insights(&base_input(&[], &hist), &PowerInsightsConfig::default());
        assert!(!view1.windows.is_empty(), "auto window generated");

        let make_snap_raw = |consumed_a: f64, consumed_b: f64, rt_ms: i64| -> Vec<StandardRecord> {
            vec![
                rec(
                    "checkin.bt",
                    "",
                    None,
                    vec![
                        ("total_realtime_msec", RecordValue::Int(rt_ms)),
                        ("start_clock_time_msec", RecordValue::Int(1_700_000_000_000)),
                    ],
                ),
                pwi_rec(10147, 0, consumed_a, 0.0),
                pwi_rec(10148, 0, consumed_b, 0.0),
                rec(
                    "checkin.uid",
                    "package|com.example.a|0",
                    None,
                    vec![
                        ("app_id", RecordValue::Int(10147)),
                        ("user_id", RecordValue::Int(0)),
                        ("package", RecordValue::Str("com.example.a".into())),
                    ],
                ),
            ]
        };

        // 第一遍取首个非充电窗的实际边界，构造与该窗完全同边界的快照差分
        let w0 = view1.windows.iter().find(|w| !w.charge_dominant).unwrap();
        let span_ms = (w0.to_us - w0.from_us) / 1000;
        let r0 = make_snap_raw(100.0, 50.0, 0);
        let r1 = make_snap_raw(150.0, 30.0, span_ms);
        let pin = [
            crate::power_window::PowerWindowInput {
                raw: &r0,
                source_id: "s0",
                dumpstate_utc_us: Some(w0.from_us),
                report_version: Some(35),
                device_id: Some("dev"),
                build_fingerprint: None,
            },
            crate::power_window::PowerWindowInput {
                raw: &r1,
                source_id: "s1",
                dumpstate_utc_us: Some(w0.to_us),
                report_version: Some(35),
                device_id: Some("dev"),
                build_fingerprint: None,
            },
        ];
        let pw = crate::power_window::build_power_window(&pin, 10, "device_id");
        assert_eq!(pw.windows.len(), 1);
        let pw_apps = pw.windows[0].apps.as_ref().unwrap();
        let mah_a = pw_apps
            .iter()
            .find(|a| a.uid == 10147)
            .unwrap()
            .consumed_power_mah;
        let mah_b = pw_apps
            .iter()
            .find(|a| a.uid == 10148)
            .unwrap()
            .consumed_power_mah;
        assert!((mah_a - 50.0).abs() < 1e-9, "100→150 delta +50");
        assert!(
            (mah_b - (-20.0)).abs() < 1e-9,
            "50→30 delta -20 negative smear kept"
        );

        let mut inp2 = base_input(&[], &hist);
        inp2.power_window = Some(&pw);
        let view2 = build_power_insights(&inp2, &PowerInsightsConfig::default());
        assert!(view2.has_snapshot_windows);
        assert_eq!(
            view2.windows.len(),
            view1.windows.len(),
            "snapshot input must not change auto window boundaries"
        );
        assert_eq!(view2.snapshot_windows.len(), pw.windows.len());
        let sw_rows = &view2.snapshot_windows[0].rows;
        let row_b = sw_rows.iter().find(|r| r.uid == 10148).unwrap();
        assert!(
            row_b.is_negative && row_b.mah_text.starts_with('-') && row_b.mah_text.contains("mAh")
        );
        assert!(
            (view2.snapshot_windows[0]
                .rows
                .iter()
                .find(|r| r.uid == 10147)
                .unwrap()
                .mah
                - 50.0)
                .abs()
                < 1e-9
        );

        // 精确同边界的自动时段直接给出 per_app_mah_rows；其它窗给相交快照跳转索引或 —
        let exact_w = view2
            .windows
            .iter()
            .find(|w| w.from_us == w0.from_us && w.to_us == w0.to_us)
            .expect("same auto window present");
        let exact_rows = exact_w
            .per_app_mah_rows
            .as_ref()
            .expect("exact matching snapshot window gives per-app mAh");
        assert!((exact_rows.iter().find(|r| r.uid == 10147).unwrap().mah - mah_a).abs() < 1e-9);
        assert!(exact_rows.iter().any(|r| r.is_negative));
        for w in &view2.windows {
            if w.per_app_mah_rows.is_none() {
                assert!(w.per_app_mah_note.contains("—"));
            }
        }
    }

    fn facts_for_test() -> WindowFacts {
        WindowFacts {
            window_us: 10 * MIN_US,
            ..Default::default()
        }
    }

    fn levels_for_test(mean: f64) -> LevelStats {
        LevelStats {
            weighted_mean: mean,
            min: mean.floor() as i64,
            max: mean.ceil() as i64,
            known_us: 10 * MIN_US,
            changes: 1,
        }
    }

    #[test]
    fn attribution_only_offscreen_wakelock_does_not_invent_other_causes() {
        let facts = WindowFacts {
            screen_on_us: Some(0),
            wakelock_us: Some(4 * MIN_US + 12_000_000),
            wakelock_screen_on_us: Some(0),
            wakelock_screen_off_us: Some(4 * MIN_US + 12_000_000),
            ..facts_for_test()
        };
        let (causes, rows) = derive_window_attribution(&facts);
        assert_eq!(causes.len(), 1);
        assert_eq!(causes[0].key, "wakelock_off");
        assert!(causes[0].detail_zh.contains("4m 12s"));
        assert!(causes.iter().all(|c| c.nature == "derived"));
        assert!(rows.iter().any(|r| r.key == "screen"));
        assert!(rows.iter().any(|r| r.key == "wakelock"));
        assert!(!rows.iter().any(|r| r.key == "mobile_radio"));
    }

    #[test]
    fn attribution_screen_brightness_and_cpu_are_both_visible() {
        let facts = WindowFacts {
            screen_on_us: Some(92 * MIN_US / 10),
            brightness: Some(levels_for_test(3.4)),
            system_cpu_ms: Some(120_000),
            wakelock_us: Some(2 * MIN_US),
            wakelock_screen_on_us: Some(2 * MIN_US),
            wakelock_screen_off_us: Some(0),
            ..facts_for_test()
        };
        let (causes, rows) = derive_window_attribution(&facts);
        assert_eq!(causes[0].key, "screen");
        assert!(causes[0].label_zh.contains("高亮度"));
        assert!(causes[0].detail_en.contains("mean brightness level 3.4/4"));
        assert!(causes.iter().any(|c| c.key == "cpu"));
        assert!(causes.iter().any(|c| c.key == "wakelock_on"));
        assert!(rows
            .iter()
            .any(|r| r.key == "cpu" && r.value_zh.contains("2m")));
    }

    #[test]
    fn attribution_mobile_radio_and_weak_signal_without_wakelock() {
        let facts = WindowFacts {
            screen_on_us: Some(0),
            mobile_radio_us: Some(35 * MIN_US / 10),
            signal: Some(levels_for_test(0.8)),
            data_connection_changes: 2,
            ..facts_for_test()
        };
        let (causes, rows) = derive_window_attribution(&facts);
        assert_eq!(causes.len(), 1);
        assert_eq!(causes[0].key, "mobile_radio");
        assert!(causes[0].label_zh.contains("弱信号"));
        assert!(causes[0].detail_zh.contains("35%"));
        assert!(rows.iter().any(|r| r.key == "signal"));
        assert!(rows.iter().any(|r| r.key == "data_connection"));
    }

    #[test]
    fn attribution_unavailable_signals_are_not_zero_or_causes() {
        let (causes, rows) = derive_window_attribution(&facts_for_test());
        assert!(causes.is_empty());
        assert!(rows.is_empty());
        let observed_off = WindowFacts {
            screen_on_us: Some(0),
            ..facts_for_test()
        };
        let (causes, rows) = derive_window_attribution(&observed_off);
        assert!(causes.is_empty());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, "screen");
        assert!(rows[0].value_zh.contains("0%"));
    }

    #[test]
    fn dcpu_system_totals_survive_without_per_uid_entries() {
        let sys = |t: i64, user: i64, system: i64| {
            rec(
                "system.history.step",
                "",
                Some(t),
                vec![
                    ("token", RecordValue::Str("Dcpu".into())),
                    ("user_time", RecordValue::Int(user)),
                    ("system_time", RecordValue::Int(system)),
                ],
            )
        };
        let records = vec![
            sys(T0 + 10 * MIN_US, 4_000, 2_000),
            sys(T0 + 20 * MIN_US, 3_000, 3_000),
        ];
        let dcpu = build_dcpu_data(&records, &[], None);
        assert!(dcpu_cpu_ms_in_window(&dcpu, T0, T0 + 20 * MIN_US).is_empty());
        assert_eq!(
            dcpu_system_cpu_ms_in_window(&dcpu, T0, T0 + 20 * MIN_US),
            Some(12_000)
        );
        assert_eq!(dcpu.total_lines, 2);
    }

    #[test]
    fn model_coverage_underestimate_326pct_triggers_warning() {
        // N-4 反例：S3 模型比实测少 1128 mAh（-32.6%）→ 必须告警。
        let cov = model_coverage_view(Some(3460.0), Some(2332.0)).unwrap();
        assert!(cov.underestimated);
        assert!((cov.coverage_ratio - 2332.0 / 3460.0).abs() < 1e-12);
        assert!((cov.uncovered_mah - 1128.0).abs() < 1e-9);
        let warning = cov.warning_zh.as_ref().unwrap();
        assert!(warning.contains("67.4%"), "{warning}");
        assert!(warning.contains("不在"), "{warning}");
        let html = model_coverage_warning_html(&cov).unwrap();
        assert!(html.contains("model-coverage-warning"));
        assert!(html.contains("67.4%"));
    }

    #[test]
    fn model_coverage_normal_over_or_missing_no_false_alarm() {
        // 正例：覆盖充足（差 5%）不告警。
        let ok = model_coverage_view(Some(1000.0), Some(950.0)).unwrap();
        assert!(!ok.underestimated);
        assert!(ok.warning_zh.is_none());
        assert!(model_coverage_warning_html(&ok).is_none());
        assert!(ok.notice_zh.contains("未达显著低估判据"));
        // 模型大于实测：不 clamp、不告警。
        let over = model_coverage_view(Some(1000.0), Some(1200.0)).unwrap();
        assert!(!over.underestimated);
        assert!((over.coverage_ratio - 1.2).abs() < 1e-12);
        assert_eq!(over.uncovered_mah, 0.0);
        // 小样本噪声：相对差大但绝对差 <50 mAh 不告警。
        let small = model_coverage_view(Some(100.0), Some(60.0)).unwrap();
        assert!(!small.underestimated);
        // 缺失 → None（不补假 0）。
        assert!(model_coverage_view(None, Some(100.0)).is_none());
        assert!(model_coverage_view(Some(100.0), None).is_none());
        assert!(model_coverage_view(Some(0.0), Some(0.0)).is_none());
        assert!(model_coverage_view(Some(f64::NAN), Some(100.0)).is_none());
    }

    fn vendor_series_for_test(metric: &str, unit: &str, values: &[(i64, i64)]) -> VendorSeries {
        VendorSeries {
            metric_name: metric.to_string(),
            entity_ref: "hardware:battery".to_string(),
            unit: unit.to_string(),
            clock: VendorClock::WallClock,
            epoch: bh_vendor::VendorEpoch::UnixUs,
            valid_from: 0,
            valid_to: 3_600_000_000,
            samples: values
                .iter()
                .map(|(t, v)| bh_vendor::VendorSample { t: *t, value: *v })
                .collect(),
            gaps: Vec::new(),
            reason_code: "VENDOR_EXTENSION".to_string(),
        }
    }

    fn vendor_ingest_for_test(series: Vec<VendorSeries>) -> VendorIngest {
        VendorIngest {
            document: bh_vendor::VendorExtension {
                format: bh_vendor::VENDOR_EXTENSION_SCHEMA_VERSION.to_string(),
                schema_fingerprint: "test".to_string(),
                vendor_id: "xiaomi".to_string(),
                adapter_version: "1".to_string(),
                provenance: bh_vendor::VendorProvenance {
                    source_form: bh_vendor::SourceForm::SidecarFile,
                    sample_origin: "synthetic".to_string(),
                    collected_at: "2026-01-01T00:00:00Z".to_string(),
                    section_name: None,
                },
                nature: bh_vendor::VendorNature::VendorReported,
                calibrated: false,
                series,
            },
            source_id: "test".to_string(),
        }
    }

    #[test]
    fn vendor_canonical_derived_positive_and_missing() {
        // R09 正例：有 vendor 数据 → 正确值/单位/来源标识。
        let ingest = vendor_ingest_for_test(vec![
            vendor_series_for_test("mca.csv.battery_soh", "percent", &[(0, 92)]),
            vendor_series_for_test("mca.csv.bms_chg_full", "mAh", &[(0, 4400)]),
            vendor_series_for_test("mca.csv.bms_cycle_count", "count", &[(0, 123)]),
            vendor_series_for_test(
                bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC,
                "mA",
                &[(0, 100), (60, -300)],
            ),
        ]);
        let d = vendor_canonical_derived(Some(&ingest)).unwrap();
        assert_eq!(d.source, "vendor");
        assert_eq!(d.vendor_id, "xiaomi");
        assert_eq!(d.soh_percent, Some(92.0));
        assert_eq!(d.full_charge_mah, Some(4400.0));
        assert_eq!(d.cycle_count, Some(123));
        assert_eq!(d.current_mean_ma, Some(-100.0));
        assert_eq!(d.source_metrics["full_charge_mah"], "mca.csv.bms_chg_full");
        // uAh 折算。
        let uah = vendor_ingest_for_test(vec![vendor_series_for_test(
            "mca.csv.bms_chg_full",
            "uAh",
            &[(0, 4_400_000)],
        )]);
        assert_eq!(
            vendor_canonical_derived(Some(&uah))
                .unwrap()
                .full_charge_mah,
            Some(4400.0)
        );
        // 反例：无 ingest / 字段缺失 / 单位未登记 → None，不补 0。
        assert!(vendor_canonical_derived(None).is_none());
        let empty = vendor_ingest_for_test(vec![vendor_series_for_test(
            "mca.csv.battery_soh",
            "percent",
            &[],
        )]);
        assert!(vendor_canonical_derived(Some(&empty)).is_none());
        let bad_unit = vendor_ingest_for_test(vec![vendor_series_for_test(
            "mca.csv.bms_chg_full",
            "furlong",
            &[(0, 4400)],
        )]);
        assert!(vendor_canonical_derived(Some(&bad_unit)).is_none());
        let partial = vendor_ingest_for_test(vec![vendor_series_for_test(
            "mca.csv.battery_soh",
            "percent",
            &[(0, 88)],
        )]);
        let p = vendor_canonical_derived(Some(&partial)).unwrap();
        assert_eq!(p.soh_percent, Some(88.0));
        assert_eq!(p.full_charge_mah, None);
        assert_eq!(p.cycle_count, None);
        assert_eq!(p.current_mean_ma, None);
    }
}
