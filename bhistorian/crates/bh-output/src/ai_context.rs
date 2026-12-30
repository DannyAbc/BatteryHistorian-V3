//! ai-context/v1（P27／M2 最小版；P32 升格完整版，Design §3.5＋路线 §5）。
//!
//! AI 接入地基：有界、脱敏、确定性的分析结果上下文。
//! - 默认 ≤64KiB；含 bounded capabilities＋summary＋top 指标＋观测窗口＋
//!   capability-detail 摘要（P26）＋series nature 摘要（ADR-D6）＋
//!   **findings 有界摘要（P32：A 类异常信号＋证据引用，≤10）**；
//! - 记录 truncated/选择规则/被省略证据范围/可继续查询的 finding/record ID；
//! - 默认禁止完整 logcat/checkin/history/厂商行（只输出有界统计与 ID，不嵌原始长文本）；
//! - 确定性：无当前时间/随机 ID/机器绝对路径；两次运行字节一致；
//! - 工具不内置模型 SDK 与网络调用（解析/统计不调用 AI）；
//! - 版本不变（ai-context/v1）：P27 findings 预留槽无类型约束，P32 类型化为加性升格。

use std::path::Path;

use bh_store::CaseReader;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{analysis_window, OutputError, SummaryWindow};

/// 契约版本（ai-context/v1）。
pub const AI_CONTEXT_SCHEMA_VERSION: &str = "ai-context/v1";
/// 默认/最大字节预算（64KiB）。
pub const AI_CONTEXT_MAX_BYTES: usize = 65536;
/// series nature 摘要上限。
const SERIES_LIMIT: usize = 50;
/// 可继续查询 record ID 上限。
const CONTINUE_ID_LIMIT: usize = 50;
/// top metrics 上限。
const TOP_METRICS_LIMIT: usize = 10;
/// findings 摘要上限（P32）。
const FINDINGS_LIMIT: usize = 10;
/// 可继续查询 finding ID 上限（P32）。
const FINDING_ID_CONTINUE_LIMIT: usize = 50;

/// case 身份摘要（不含机器绝对路径）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextCase {
    /// records.jsonl 内容 SHA-256（manifest 原样值）。
    pub records_sha256: String,
    /// 记录数。
    pub record_count: u64,
}

/// capability-detail 有界摘要（不嵌逐字段全表；缺口计数＋类别级状态）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilityDetailSummary {
    /// 兼容档案（bh-compat/aosp-current/restricted）。
    pub compat_profile: String,
    /// 观测 reportVersion（无有效 vers 为 null）。
    pub report_version: Option<i64>,
    /// unsupported 字段级条目数。
    pub unsupported_fields: u64,
    /// partial 条目数。
    pub partial_entries: u64,
    /// complete 条目数。
    pub complete_entries: u64,
    /// 类别级状态。v2 中表示实际投影状态；v1 中仅为历史布局状态。
    pub category_status: Vec<(String, String)>,
    /// v2 单独保留布局状态，避免与记录是否实际发射混淆。
    pub layout_category_status: Vec<(String, String)>,
    /// v2 的实际投影状态是否可用；v1 旧 case 为 false。
    pub projection_status_known: bool,
    /// 逐字段缺口是否被省略（预算截断时 true；完整表见 case capability-detail.json）。
    pub field_detail_omitted: bool,
}

/// summary 有界摘要。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextSummary {
    /// 观测窗口（from/to/axis）。
    pub window: SummaryWindow,
    pub window_kind: String,
    /// 记录数。
    pub record_count: u64,
    /// top metrics（计数降序＋字典序 tie-break，前 N）。
    pub top_metrics: Vec<(String, u64)>,
}

/// series nature 摘要（着色/标注依据；ADR-D6）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesNatureSummary {
    /// series 标识。
    pub series_id: String,
    /// 数据性质（measured/estimated/vendor_reported/derived）。
    pub nature: String,
}

/// 被省略证据范围与继续查询入口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OmittedInfo {
    /// 被省略证据范围说明（固定口径文本）。
    pub evidence_range: String,
    /// 可继续查询的 record ID（canonical 序前 N；evidence/export 命令消费）。
    pub record_ids_continue: Vec<String>,
    /// 可继续查询的 finding ID（P32；findings 稳定序前 N；evidence --finding 消费）。
    pub finding_ids_continue: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiVendorCurrentWindow {
    pub selection: String,
    pub from_us: i64,
    pub to_us: i64,
    pub sample_count: u64,
    pub discharge_sample_count: u64,
    pub charging_sample_count: u64,
    pub discharge_mean_ma: Option<f64>,
    pub discharge_median_ma: Option<f64>,
    pub charging_mean_ma: Option<f64>,
    pub charging_median_ma: Option<f64>,
    pub min_discharge_ma: Option<f64>,
    pub max_discharge_ma: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiVendorCurrentAudit {
    pub metric_name: String,
    pub status: String,
    pub sample_count: u64,
    pub discharge_sample_count: u64,
    pub coverage_ratio: Option<f64>,
    pub median_ma: Option<f64>,
    pub mean_ma: Option<f64>,
    pub model_average_ma: Option<f64>,
    pub vendor_to_model_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_selection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_start_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_end_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charging_sample_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charging_mean_ma: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charging_median_ma: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peak_windows: Vec<AiVendorCurrentWindow>,
}

pub type PowerFacts = AiPowerFacts;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiPowerFacts {
    pub model_total_mah: Option<f64>,
    pub battery_capacity_mah: Option<f64>,
    pub discharge_total_mah: Option<f64>,
    pub app_power_sum_mah: Option<f64>,
    pub coverage_ratio: Option<f64>,
    pub discharge_window: Option<crate::DischargeWindow>,
    pub screen_on_realtime_msec: Option<f64>,
    pub screen_off_realtime_msec: Option<f64>,
    pub screen_doze_time_msec: Option<f64>,
    pub screen_on_discharge_mah: Option<f64>,
    pub screen_off_discharge_mah: Option<f64>,
    pub screen_on_drain_rate_mah_per_hour: Option<f64>,
    pub screen_off_drain_rate_mah_per_hour: Option<f64>,
    pub screen_on_drain_rate_pct_per_hour: Option<f64>,
    pub screen_off_drain_rate_pct_per_hour: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor_current_audit: Option<AiVendorCurrentAudit>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiMetricRow {
    pub metric_name: String,
    pub value_field: String,
    pub value: f64,
    pub entity_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub record_id: String,
}

fn numeric(rec: &bh_record::StandardRecord, key: &str) -> Option<f64> {
    match rec.values.get(key) {
        Some(bh_record::RecordValue::Int(v)) => Some(*v as f64),
        Some(bh_record::RecordValue::Float(v)) if v.is_finite() => Some(*v),
        _ => None,
    }
}

fn first_numeric(records: &[bh_record::StandardRecord], metric: &str, key: &str) -> Option<f64> {
    records
        .iter()
        .find(|r| r.order_key.metric_name == metric)
        .and_then(|r| numeric(r, key))
}

fn top_metric_rows(
    records: &[bh_record::StandardRecord],
    metric: &str,
    fields: &[&str],
) -> Vec<AiMetricRow> {
    let mut rows: Vec<_> = records
        .iter()
        .filter(|r| r.order_key.metric_name == metric)
        .flat_map(|r| {
            fields.iter().filter_map(move |field| {
                let value = numeric(r, field)?;
                if !value.is_finite() || value < 0.0 {
                    return None;
                }
                let label = match r.values.get("name") {
                    Some(bh_record::RecordValue::Str(name)) if !name.is_empty() => {
                        Some(name.clone())
                    }
                    _ => None,
                };
                Some(AiMetricRow {
                    metric_name: metric.to_string(),
                    value_field: (*field).to_string(),
                    value,
                    entity_key: r.order_key.entity_key.0.clone(),
                    label,
                    record_id: r.id.to_hex(),
                })
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        b.value
            .total_cmp(&a.value)
            .then_with(|| a.record_id.cmp(&b.record_id))
            .then_with(|| a.value_field.cmp(&b.value_field))
    });
    rows.truncate(5);
    rows
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiVendorSeries {
    pub metric_name: String,
    pub unit: String,
    pub sample_count: u64,
    pub sampled: bool,
    pub first_t_us: i64,
    pub first_value: i64,
    pub last_t_us: i64,
    pub last_value: i64,
    pub min_value: i64,
    pub max_value: i64,
    pub mean_value: f64,
    pub median_value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discharging_mean_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discharging_median_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charging_mean_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charging_median_value: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiVendorSummary {
    pub nature: String,
    pub calibrated: bool,
    pub vendor_id: String,
    pub series: Vec<AiVendorSeries>,
}

fn mean_and_median(values: &mut Vec<f64>) -> (Option<f64>, Option<f64>) {
    if values.is_empty() {
        return (None, None);
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    let median = if values.len() % 2 == 0 {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    };
    (Some(mean), Some(median))
}

fn current_stats(
    samples: &[bh_vendor::VendorSample],
    scale: f64,
    selection: &str,
    from_us: i64,
    to_us: i64,
) -> AiVendorCurrentWindow {
    let mut discharge: Vec<f64> = samples
        .iter()
        .filter(|sample| sample.value > 0)
        .map(|sample| sample.value as f64 * scale)
        .collect();
    let mut charging: Vec<f64> = samples
        .iter()
        .filter(|sample| sample.value < 0)
        .map(|sample| -(sample.value as f64) * scale)
        .collect();
    let min_discharge = discharge.iter().copied().reduce(f64::min);
    let max_discharge = discharge.iter().copied().reduce(f64::max);
    let (discharge_mean_ma, discharge_median_ma) = mean_and_median(&mut discharge);
    let (charging_mean_ma, charging_median_ma) = mean_and_median(&mut charging);
    AiVendorCurrentWindow {
        selection: selection.to_string(),
        from_us,
        to_us,
        sample_count: samples.len() as u64,
        discharge_sample_count: discharge.len() as u64,
        charging_sample_count: charging.len() as u64,
        discharge_mean_ma,
        discharge_median_ma,
        charging_mean_ma,
        charging_median_ma,
        min_discharge_ma: min_discharge,
        max_discharge_ma: max_discharge,
    }
}

fn peak_current_windows(series: &bh_vendor::VendorSeries) -> Vec<AiVendorCurrentWindow> {
    const SPAN_US: i64 = 3_600_000_000;
    let scale = if series.unit == "uA" { 0.001 } else { 1.0 };
    let samples = &series.samples;
    let Some(first) = samples.first() else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for end in 0..samples.len() {
        let to = samples[end].t;
        if to < first.t + SPAN_US {
            continue;
        }
        let from = to - SPAN_US;
        let start = samples.partition_point(|sample| sample.t < from);
        let stats = current_stats(
            &samples[start..=end],
            scale,
            "automatic_peak_discharge",
            from,
            to,
        );
        if stats.discharge_sample_count >= 2 {
            candidates.push(stats);
        }
    }
    candidates.sort_by(|a, b| {
        b.discharge_mean_ma
            .unwrap_or(0.0)
            .total_cmp(&a.discharge_mean_ma.unwrap_or(0.0))
            .then_with(|| {
                b.discharge_median_ma
                    .unwrap_or(0.0)
                    .total_cmp(&a.discharge_median_ma.unwrap_or(0.0))
            })
            .then_with(|| b.to_us.cmp(&a.to_us))
    });
    let mut selected: Vec<AiVendorCurrentWindow> = Vec::new();
    for candidate in candidates {
        if selected
            .iter()
            .any(|window| candidate.from_us < window.to_us && candidate.to_us > window.from_us)
        {
            continue;
        }
        selected.push(candidate);
        if selected.len() == 3 {
            break;
        }
    }
    selected
}

fn vendor_summary(ingest: &bh_vendor::VendorIngest) -> AiVendorSummary {
    fn priority(name: &str) -> usize {
        let name = name.to_ascii_lowercase();
        [
            "battery_soh",
            "bms_chg_full",
            ".fcc",
            "cycle_count",
            "current",
            "voltage",
            "capacity",
            ".rm",
        ]
        .iter()
        .position(|part| name.ends_with(part) || name.contains(part))
        .unwrap_or(100)
    }
    let mut series: Vec<_> = ingest.document.series.iter().collect();
    series.sort_by(|a, b| {
        priority(&a.metric_name)
            .cmp(&priority(&b.metric_name))
            .then_with(|| a.metric_name.cmp(&b.metric_name))
    });
    AiVendorSummary {
        nature: "vendor_reported".to_string(),
        calibrated: ingest.document.calibrated,
        vendor_id: ingest.document.vendor_id.clone(),
        series: series
            .into_iter()
            .take(12)
            .filter_map(|s| {
                let first = s.samples.first()?;
                let last = s.samples.last()?;
                let mut values: Vec<i64> = s.samples.iter().map(|sample| sample.value).collect();
                values.sort_unstable();
                let sample_count = values.len();
                let mean_value =
                    values.iter().map(|v| *v as f64).sum::<f64>() / sample_count as f64;
                let median_value = if sample_count % 2 == 0 {
                    (values[sample_count / 2 - 1] as f64 + values[sample_count / 2] as f64) / 2.0
                } else {
                    values[sample_count / 2] as f64
                };
                let is_current =
                    s.metric_name == bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC;
                let (discharging_mean_value, discharging_median_value) = is_current
                    .then(|| {
                        mean_and_median(
                            &mut s
                                .samples
                                .iter()
                                .filter(|sample| sample.value > 0)
                                .map(|sample| sample.value as f64)
                                .collect(),
                        )
                    })
                    .unwrap_or((None, None));
                let (charging_mean_value, charging_median_value) = is_current
                    .then(|| {
                        mean_and_median(
                            &mut s
                                .samples
                                .iter()
                                .filter(|sample| sample.value < 0)
                                .map(|sample| -(sample.value as f64))
                                .collect(),
                        )
                    })
                    .unwrap_or((None, None));
                Some(AiVendorSeries {
                    metric_name: s.metric_name.clone(),
                    unit: s.unit.clone(),
                    sample_count: sample_count as u64,
                    sampled: s.reason_code == "PARTIAL_DATA",
                    first_t_us: first.t,
                    first_value: first.value,
                    last_t_us: last.t,
                    last_value: last.value,
                    min_value: values[0],
                    max_value: values[sample_count - 1],
                    mean_value,
                    median_value,
                    stats_scope: Some("full_series_mixed_charge_state".to_string()),
                    discharging_mean_value,
                    discharging_median_value,
                    charging_mean_value,
                    charging_median_value,
                })
            })
            .collect(),
    }
}

pub fn vendor_current_audit(
    ingest: Option<&bh_vendor::VendorIngest>,
    window: &SummaryWindow,
    discharge_total_mah: Option<f64>,
    total_realtime_msec: Option<f64>,
    custom_window: Option<(i64, i64)>,
) -> Option<AiVendorCurrentAudit> {
    let series =
        ingest?.document.series.iter().find(|series| {
            series.metric_name == bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC
        })?;
    let model_average_ma = if custom_window.is_none() {
        match (discharge_total_mah, total_realtime_msec) {
            (Some(mah), Some(ms)) if mah > 0.0 && ms > 0.0 => Some(mah / (ms / 3_600_000.0)),
            _ => None,
        }
    } else {
        None
    };
    let mut audit = AiVendorCurrentAudit {
        metric_name: series.metric_name.clone(),
        status: "window_unavailable".to_string(),
        sample_count: 0,
        discharge_sample_count: 0,
        coverage_ratio: None,
        median_ma: None,
        mean_ma: None,
        model_average_ma,
        vendor_to_model_ratio: None,
        peak_windows: peak_current_windows(series),
        ..Default::default()
    };
    if series.clock != bh_vendor::VendorClock::WallClock
        || series.entity_ref != "hardware:battery"
        || !matches!(series.unit.as_str(), "mA" | "uA")
    {
        audit.status = "identity_or_unit_mismatch".to_string();
        return Some(audit);
    }
    let target = match custom_window {
        Some((from, to)) if to > from => Some((from, to)),
        Some(_) => {
            audit.status = "invalid_custom_window".to_string();
            return Some(audit);
        }
        None => {
            if window.axis.as_deref() != Some("wall_clock") {
                return Some(audit);
            }
            match (window.from, window.to) {
                (Some(from), Some(to)) if to > from => Some((from, to)),
                _ => {
                    let end = window.to?;
                    let duration = total_realtime_msec.filter(|ms| *ms > 0.0)? as i64;
                    Some((end.checked_sub(duration.checked_mul(1000)?)?, end))
                }
            }
        }
    };
    let Some((from, to)) = target else {
        return Some(audit);
    };
    let samples: Vec<_> = series
        .samples
        .iter()
        .filter(|sample| sample.t >= from && sample.t <= to)
        .cloned()
        .collect();
    let scale = if series.unit == "uA" { 0.001 } else { 1.0 };
    let stats = current_stats(
        &samples,
        scale,
        if custom_window.is_some() {
            "custom"
        } else {
            "analysis_window"
        },
        from,
        to,
    );
    audit.sample_count = stats.sample_count;
    audit.discharge_sample_count = stats.discharge_sample_count;
    audit.charging_sample_count = Some(stats.charging_sample_count);
    audit.charging_mean_ma = stats.charging_mean_ma;
    audit.charging_median_ma = stats.charging_median_ma;
    audit.median_ma = stats.discharge_median_ma;
    audit.mean_ma = stats.discharge_mean_ma;
    audit.window_selection = Some(stats.selection);
    audit.window_start_us = Some(from);
    audit.window_end_us = Some(to);
    if let (Some(first), Some(last)) = (samples.first(), samples.last()) {
        let span = (last.t - first.t).max(0);
        let missing: i64 = series
            .gaps
            .iter()
            .map(|gap| {
                let start = gap.from.max(first.t);
                let end = gap.to.min(last.t);
                (end - start).max(0)
            })
            .sum();
        audit.coverage_ratio = Some((span - missing).max(0) as f64 / (to - from) as f64);
    }
    let covered = audit.coverage_ratio.is_some_and(|ratio| ratio >= 0.8);
    if !covered {
        audit.status = "insufficient_coverage".to_string();
    } else if audit.discharge_sample_count < 2 {
        audit.status = "insufficient_discharge_samples".to_string();
    } else {
        audit.status = "compared".to_string();
        audit.vendor_to_model_ratio = match (audit.median_ma, model_average_ma) {
            (Some(vendor), Some(model)) if vendor > 0.0 && model > 0.0 => Some(vendor / model),
            _ => None,
        };
    }
    Some(audit)
}

pub fn apply_vendor_current_audit(
    facts: &mut PowerFacts,
    ingest: Option<&bh_vendor::VendorIngest>,
    window: &SummaryWindow,
    custom_window: Option<(i64, i64)>,
) {
    facts.vendor_current_audit = vendor_current_audit(
        ingest,
        window,
        facts.discharge_total_mah,
        facts
            .discharge_window
            .as_ref()
            .map(|window| window.duration_ms as f64),
        custom_window,
    );
    if let Some(ratio) = facts
        .vendor_current_audit
        .as_ref()
        .and_then(|audit| audit.vendor_to_model_ratio)
    {
        if !(1.0 / 3.0..=3.0).contains(&ratio) {
            facts.warnings.push("VENDOR_CURRENT_MODEL_GAP".to_string());
        }
    }
}

/// ai-context/v1 报告。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "ai-context-v1",
    description = "bhistorian AI 上下文（ai-context/v1，有界·脱敏·确定性；P32 findings 有界摘要）"
)]
pub struct AiContext {
    /// 报告版本，必须为 "ai-context/v1"。
    #[schemars(schema_with = "ai_context_version_schema")]
    pub schema_version: String,
    /// case 身份摘要。
    pub case: AiContextCase,
    /// capabilities/v1 原样（冻结契约，有界）。
    pub capabilities: bh_store::CaseCapabilities,
    /// capability-detail 有界摘要（旧 case 无文件 → null）。
    pub capability_detail: Option<CapabilityDetailSummary>,
    /// summary 有界摘要（含观测窗口）。
    pub summary: AiContextSummary,
    pub power_facts: AiPowerFacts,
    pub core_metric_rows: Vec<AiMetricRow>,
    /// series nature 摘要（预算内前 N）。
    pub series_natures: Vec<SeriesNatureSummary>,
    /// findings 有界摘要（P32：A 类异常信号＋证据引用，稳定序前 N；无信号为空数组）。
    pub findings: Vec<crate::findings::FindingSummary>,
    /// 是否发生预算截断。
    pub truncated: bool,
    /// 选择规则（固定口径文本）。
    pub selection_rules: String,
    /// 被省略证据范围与继续查询入口。
    pub omitted: OmittedInfo,
    /// 可选 job-pairs 摘要（显式 read-time 或 case 封存副本；None 时 serde 省略字段；
    /// 旧反序列化兼容——缺失该字段按 None 处理）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_pairs: Option<crate::job_pairs::AiContextJobPairs>,
    /// P78：可选 read-time history-findings 摘要（None 时 serde 省略字段，默认 JSON
    /// 字节不变；旧反序列化兼容——缺失该字段按 None 处理）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_findings: Option<crate::history_findings_view::AiContextHistoryFindings>,
    /// P84：可选 read-time jbc-diagnostics 摘要（None 时 serde 省略字段，默认 JSON
    /// 字节不变；旧反序列化兼容——缺失该字段按 None 处理）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jbc_diagnostics: Option<crate::jbc_diagnostics_view::AiContextJbcDiagnostics>,
    /// P85：可选 read-time ctf 摘要（None 时 serde 省略字段，默认 JSON 字节不变；
    /// 旧反序列化兼容——缺失该字段按 None 处理）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ctf: Option<crate::cpu_frequency::AiContextCtf>,
    /// P85：可选 read-time gcf 摘要（None 时 serde 省略字段，默认 JSON 字节不变；
    /// 旧反序列化兼容——缺失该字段按 None 处理）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gcf: Option<crate::cpu_frequency::AiContextGcf>,
    /// P86：可选 read-time awl 摘要（None 时 serde 省略字段，默认 JSON 字节不变；
    /// 旧反序列化兼容——缺失该字段按 None 处理）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub awl: Option<crate::aggregated_wakelock::AiContextAggregatedWakelock>,
    /// P87：可选 read-time fgs 摘要（None 时 serde 省略字段，默认 JSON 字节不变；
    /// 旧反序列化兼容——缺失该字段按 None 处理）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fgs: Option<crate::fgs_wmct::AiContextFgsWmct>,
    /// P87：可选 read-time wmct 摘要（None 时 serde 省略字段，默认 JSON 字节不变；
    /// 旧反序列化兼容——缺失该字段按 None 处理）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wmct: Option<crate::fgs_wmct::AiContextFgsWmct>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor_reported: Option<AiVendorSummary>,
}

fn ai_context_version_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(
            AI_CONTEXT_SCHEMA_VERSION.to_string(),
        )]),
        metadata: Some(Box::new(Metadata {
            description: Some("报告版本，必须为 \"ai-context/v1\"。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// 固定选择规则文本（确定性口径）。
const SELECTION_RULES: &str =
    "canonical order (CanonicalOrderKey); top_metrics by count desc then name asc (limit 10); \
     series_natures by series_id asc (limit 50); record_ids_continue canonical order (limit 50); \
     findings by (rule_id, entity_key, metric_name, first evidence id) asc (limit 10, evidence ids 3 each); \
     finding_ids_continue findings order (limit 50); \
     power_facts use projected power.summary/power.use.app/battery.time/battery.discharge; screen rates use dc mAh and realtime, percent rates additionally use battery capacity; core_metric_rows emits every listed field per record, value desc then record_id and value_field asc (5 per metric); \
     vendor_reported keeps bounded endpoint/min/max/mean/median values with units and calibrated=false; sampled=true means time-bucket downsampling; vendor_current_audit consumes only battery.current.charging_negative with WallClock/hardware:battery/mA-or-uA identity, requires >=80% window coverage and >=2 discharge samples before comparison, and never replaces model values; \
     budget trim order: findings -> series_natures -> field detail -> continue ids; \
     no raw logcat/checkin/history/vendor rows";

/// P74：job_pairs Some 时追加的选择／预算规则（None 保持 SELECTION_RULES 原文）。
const JOB_PAIRS_SELECTION_RULES: &str =
    "job_pairs read-time (job-pairs/v1): rows selected by priority \
     (invalid_only or dropped>0) -> (scheduled_only or completion_only) -> merged -> paired, \
     then total_time_msec desc within the same tier, tie-break canonical order_key (default limit 8, CLI 0..64); selection is not an anomaly verdict; \
     omitted_count = record_count - selected_count; \
     budget trim order: job_pairs.rows 8 -> 4 -> 0 before findings -> series_natures -> field detail -> continue ids";

/// P78：history_findings Some 时追加的选择／预算规则（None 时上述原文不变）。
const HISTORY_FINDINGS_SELECTION_RULES: &str =
    "history_findings read-time (findings/v1): B2 rows are the canonical findings prefix \
     (limit 8, evidence ids 3 each), no numeric re-ranking; selection is not an anomaly verdict; \
     findings_total = matched findings before the 64 cap, omitted_count = findings_total - selected_count; \
     object truncated marks the B2 64 cap only (never AI budget trim); \
     budget trim order: history_findings.rows 8 -> 4 -> 0 first, then job_pairs -> findings -> series_natures -> field detail -> continue ids";

/// P84：jbc_diagnostics Some 时追加的选择／预算规则（None 时上述原文不变）。
const JBC_DIAGNOSTICS_SELECTION_RULES: &str =
    "jbc_diagnostics read-time (jbc-diagnostics/v1): rows are the canonical \
     stop_reason_share index prefix (limit 8); stop_reason_total = derived rows, \
     omitted_count = stop_reason_total - selected_count; \
     budget trim order: jbc_diagnostics.rows 8 -> 4 -> 0 first, then \
     history_findings -> job_pairs -> findings -> series_natures -> field detail -> continue ids";

/// P85：ctf Some 时追加的选择／预算规则（None 时上述原文不变）。
const CTF_SELECTION_RULES: &str =
    "ctf read-time (records/v1 app.cpu_freq_time): rows are the canonical flattened \
     frequency rows prefix (limit 8), no numeric re-ranking; record_total = app records, \
     frequency_row_total = flattened rows, selected_count = rows.len(), \
     omitted_count = frequency_row_total - selected_count; \
     budget trim order: ctf.rows 8 -> 4 -> 0 first, then gcf -> jbc_diagnostics -> \
     history_findings -> job_pairs -> findings -> series_natures -> field detail -> continue ids";

/// P85：gcf Some 时追加的选择／预算规则（None 时上述原文不变）。
const GCF_SELECTION_RULES: &str =
    "gcf read-time (records/v1 system.cpu_freq_table): rows are the canonical freq_khz \
     index prefix (limit 8), no numeric re-ranking; record_total = gcf records, \
     frequency_row_total = frequency keys, selected_count = rows.len(), \
     omitted_count = frequency_row_total - selected_count; \
     budget trim order: gcf.rows 8 -> 4 -> 0 after ctf and before jbc_diagnostics -> \
     history_findings -> job_pairs -> findings -> series_natures -> field detail -> continue ids";

/// P86：awl Some 时追加的选择／预算规则（None 时上述原文不变）。
const AWL_SELECTION_RULES: &str =
    "awl read-time (records/v1 app.aggregated_wakelock): rows are the canonical aggregated \
     per-uid prefix (limit 8), no numeric re-ranking; record_total = app.aggregated_wakelock \
     records, selected_count = rows.len(), omitted_count = record_total - selected_count; \
     since reset aggregated records, UID aggregation per P67, no diagnostics/device verdict; \
     AOSP version evidence per P67 (12/13/14 tag verified, 15/16 constant continuity inferred), \
     not upgraded; budget trim order: awl.rows 8 -> 4 -> 0 first, then ctf -> gcf -> \
     jbc_diagnostics -> history_findings -> job_pairs -> findings -> series_natures -> \
     field detail -> continue ids";

/// P87：fgs Some 时追加的选择／预算规则（None 时上述原文不变）。
const FGS_SELECTION_RULES: &str =
    "fgs read-time (records/v1 app.foreground_service): rows are the canonical per-uid \
     prefix (limit 8), no numeric re-ranking; record_total = app.foreground_service \
     records, selected_count = rows.len(), omitted_count = record_total - selected_count; \
     per-uid aggregation per P69, distinct from st.procState, no energy/diagnostics/device \
     verdict; AOSP version evidence per P69, not upgraded; \
     budget trim order: fgs.rows 8 -> 4 -> 0 first, then wmct -> awl -> ctf -> gcf -> \
     jbc_diagnostics -> history_findings -> job_pairs -> findings -> series_natures -> \
     field detail -> continue ids";

/// P87：wmct Some 时追加的选择／预算规则（None 时上述原文不变）。
const WMCT_SELECTION_RULES: &str =
    "wmct read-time (records/v1 system.wifi_multicast): rows are the canonical prefix \
     (limit 8), no numeric re-ranking; record_total = system.wifi_multicast records, \
     selected_count = rows.len(), omitted_count = record_total - selected_count; \
     last-row replacement and empty system entity per P69, no per-uid wmct, \
     no energy/diagnostics/device verdict; AOSP version evidence per P69, not upgraded; \
     budget trim order: wmct.rows 8 -> 4 -> 0 after fgs and before awl -> ctf -> gcf -> \
     jbc_diagnostics -> history_findings -> job_pairs -> findings -> series_natures -> \
     field detail -> continue ids";

fn detail_summary(
    detail: &bh_store::CapabilityDetail,
    omit_fields: bool,
) -> CapabilityDetailSummary {
    let mut unsupported_fields = 0u64;
    let mut partial_entries = 0u64;
    let mut complete_entries = 0u64;
    let mut category_status: Vec<(String, String)> = Vec::new();
    for e in &detail.entries {
        match e.status {
            bh_store::CapabilityStatus::Unsupported => unsupported_fields += 1,
            bh_store::CapabilityStatus::Partial => partial_entries += 1,
            bh_store::CapabilityStatus::Complete => complete_entries += 1,
        }
        if let Some(f) = &e.field {
            if !f.contains('.') {
                category_status.push((f.clone(), format!("{:?}", e.status).to_lowercase()));
            }
        }
    }
    CapabilityDetailSummary {
        compat_profile: detail
            .entries
            .first()
            .map(|e| format!("{:?}", e.compat_profile).to_lowercase())
            .unwrap_or_else(|| "restricted".to_string()),
        report_version: detail.entries.first().and_then(|e| e.report_version),
        unsupported_fields,
        partial_entries,
        complete_entries,
        layout_category_status: category_status.clone(),
        category_status,
        projection_status_known: false,
        field_detail_omitted: omit_fields,
    }
}

fn detail_summary_v2(
    detail: &bh_store::CapabilityDetailV2,
    omit_fields: bool,
) -> CapabilityDetailSummary {
    let mut unsupported_fields = 0u64;
    let mut partial_entries = 0u64;
    let mut complete_entries = 0u64;
    let mut layout_category_status = Vec::new();
    let mut category_status = Vec::new();
    for entry in &detail.entries {
        match entry.layout_status {
            bh_store::CapabilityStatus::Unsupported => unsupported_fields += 1,
            bh_store::CapabilityStatus::Partial => partial_entries += 1,
            bh_store::CapabilityStatus::Complete => complete_entries += 1,
        }
        if let Some(field) = &entry.field {
            if !field.contains('.') {
                layout_category_status.push((
                    field.clone(),
                    format!("{:?}", entry.layout_status).to_lowercase(),
                ));
                if let Some(projection) = &entry.projection {
                    category_status.push((
                        field.clone(),
                        format!("{:?}", projection.status).to_lowercase(),
                    ));
                }
            }
        }
    }
    CapabilityDetailSummary {
        compat_profile: format!("{:?}", detail.compat_profile()).to_lowercase(),
        report_version: detail.report_version(),
        unsupported_fields,
        partial_entries,
        complete_entries,
        category_status,
        layout_category_status,
        projection_status_known: true,
        field_detail_omitted: omit_fields,
    }
}

/// 派生 ai-context（确定性；预算截断按固定顺序）。显式 job-pairs 缺席时读取 case 封存副本。
pub fn derive_power_facts(
    records: &[bh_record::StandardRecord],
    _window: &SummaryWindow,
) -> PowerFacts {
    let model_total_mah = first_numeric(records, "power.summary", "computed_power_mah");
    let discharge_total_mah = first_numeric(records, "battery.discharge", "total_mah");
    let app_power_sum_mah = first_numeric(records, "power.use.app", "computed_power_mah");
    let battery_capacity_mah = first_numeric(records, "power.summary", "battery_capacity_mah")
        .or_else(|| first_numeric(records, "battery.time", "estimated_battery_capacity_mah"));
    let coverage_ratio = match (app_power_sum_mah, model_total_mah.filter(|v| *v > 0.0)) {
        (Some(app), Some(total)) => Some(app / total),
        _ => None,
    };
    let total_realtime = first_numeric(records, "battery.time", "total_realtime_msec");
    let screen_off_realtime = first_numeric(records, "battery.time", "screen_off_realtime_msec");
    let screen_on_realtime = match (total_realtime, screen_off_realtime) {
        (Some(total), Some(off)) if total >= off => Some(total - off),
        _ => None,
    };
    let screen_doze_time = first_numeric(records, "battery.time", "screen_doze_time_msec");
    let screen_off_discharge = first_numeric(records, "battery.discharge", "total_mah_screen_off");
    let screen_on_discharge = match (discharge_total_mah, screen_off_discharge) {
        (Some(total), Some(off)) if total >= off => Some(total - off),
        _ => None,
    };
    let rate = |mah: Option<f64>, duration: Option<f64>| match (mah, duration) {
        (Some(mah), Some(duration)) if duration > 0.0 => Some(mah / (duration / 3_600_000.0)),
        _ => None,
    };
    let screen_on_rate = rate(screen_on_discharge, screen_on_realtime);
    let screen_off_rate = rate(screen_off_discharge, screen_off_realtime);
    let pct_rate = |value: Option<f64>| {
        value.and_then(|rate| {
            battery_capacity_mah
                .filter(|capacity| *capacity > 0.0)
                .map(|capacity| rate * 100.0 / capacity)
        })
    };
    let mut warnings = Vec::new();
    if coverage_ratio.is_some_and(|ratio| ratio < 0.3) {
        warnings.push("POWER_MODEL_LOW_COVERAGE".to_string());
    }
    for rec in records
        .iter()
        .filter(|r| r.order_key.metric_name.starts_with("power.use."))
    {
        for warning in &rec.warnings {
            let item = format!("{}: {warning}", rec.order_key.metric_name);
            if !warnings.contains(&item) {
                warnings.push(item);
            }
        }
    }
    PowerFacts {
        model_total_mah,
        battery_capacity_mah,
        discharge_total_mah,
        app_power_sum_mah,
        coverage_ratio,
        discharge_window: crate::discharge_window(records),
        screen_on_realtime_msec: screen_on_realtime,
        screen_off_realtime_msec: screen_off_realtime,
        screen_doze_time_msec: screen_doze_time,
        screen_on_discharge_mah: screen_on_discharge,
        screen_off_discharge_mah: screen_off_discharge,
        screen_on_drain_rate_mah_per_hour: screen_on_rate,
        screen_off_drain_rate_mah_per_hour: screen_off_rate,
        screen_on_drain_rate_pct_per_hour: pct_rate(screen_on_rate),
        screen_off_drain_rate_pct_per_hour: pct_rate(screen_off_rate),
        vendor_current_audit: None,
        warnings,
    }
}

pub fn build_ai_context(case: &Path, max_bytes: usize) -> Result<AiContext, OutputError> {
    build_ai_context_with_job_pairs(case, max_bytes, None)
}

/// P74：可选 read-time job-pairs 入口；`job_pairs=None` 时默认 JSON 字节不变。
/// Some 时先做输出层身份校验，再选择 ≤8 行并按 8→4→0 预算前置裁剪。
pub fn build_ai_context_with_job_pairs(
    case: &Path,
    max_bytes: usize,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
) -> Result<AiContext, OutputError> {
    build_ai_context_with_views(
        case, max_bytes, job_pairs, None, None, None, None, None, None, None,
    )
}

/// P78／P84／P85／P86／P87：可选 read-time job-pairs／history-findings／
/// jbc-diagnostics／ctf／gcf／awl／fgs／wmct 入口（各自独立身份校验）；均 None 时
/// 默认 JSON 字节不变。
#[allow(clippy::too_many_arguments)]
pub fn build_ai_context_with_views(
    case: &Path,
    max_bytes: usize,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
) -> Result<AiContext, OutputError> {
    build_ai_context_with_views_and_job_limit(
        case,
        max_bytes,
        job_pairs,
        history_findings,
        jbc_diagnostics,
        ctf,
        gcf,
        awl,
        fgs,
        wmct,
        crate::job_pairs::JOB_PAIRS_AI_LIMIT,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_ai_context_with_views_and_job_limit(
    case: &Path,
    max_bytes: usize,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
    job_row_limit: usize,
) -> Result<AiContext, OutputError> {
    build_ai_context_with_views_and_job_limit_and_vendor_window(
        case,
        max_bytes,
        job_pairs,
        history_findings,
        jbc_diagnostics,
        ctf,
        gcf,
        awl,
        fgs,
        wmct,
        job_row_limit,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_ai_context_with_views_and_job_limit_and_vendor_window(
    case: &Path,
    max_bytes: usize,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
    job_row_limit: usize,
    vendor_window: Option<(i64, i64)>,
) -> Result<AiContext, OutputError> {
    if max_bytes == 0 || max_bytes > AI_CONTEXT_MAX_BYTES {
        return Err(OutputError::Usage(format!(
            "--max-bytes must be 1..={AI_CONTEXT_MAX_BYTES}"
        )));
    }
    let reader = CaseReader::open(case).map_err(crate::map_store_error)?;
    let records = reader.records();
    let persisted_job_pairs = match (job_pairs, reader.job_pairs_document()) {
        (None, Some(document)) => Some(crate::job_pairs::parse_persisted_view(document)?),
        _ => None,
    };
    let job_pairs = job_pairs.or(persisted_job_pairs.as_ref());
    if let Some(view) = job_pairs {
        crate::job_pairs::validate_identity(records, &view.source_id)?;
    }
    if let Some(view) = history_findings {
        crate::history_findings_view::validate_identity(records, &view.source_id)?;
    }
    if let Some(diag) = jbc_diagnostics {
        crate::job_pairs::validate_identity(records, &diag.source_id)?;
    }
    if let Some(view) = ctf {
        crate::job_pairs::validate_identity(records, &view.source_id)?;
    }
    if let Some(view) = gcf {
        crate::job_pairs::validate_identity(records, &view.source_id)?;
    }
    if let Some(view) = awl {
        crate::job_pairs::validate_identity(records, &view.source_id)?;
    }
    if let Some(view) = fgs {
        crate::job_pairs::validate_identity(records, &view.source_id)?;
    }
    if let Some(view) = wmct {
        crate::job_pairs::validate_identity(records, &view.source_id)?;
    }
    let window = analysis_window(records);
    let series_meta =
        bh_query::SeriesMetadata::derive_with_vendor(records, reader.vendor_extension());

    let mut metric_counts: std::collections::BTreeMap<String, u64> =
        std::collections::BTreeMap::new();
    for rec in records {
        *metric_counts
            .entry(rec.order_key.metric_name.clone())
            .or_default() += 1;
    }
    let mut top_metrics: Vec<(String, u64)> = metric_counts.into_iter().collect();
    top_metrics.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_metrics.truncate(TOP_METRICS_LIMIT);

    let all_ids: Vec<String> = records.iter().map(|r| r.id.to_hex()).collect();
    let detail = reader.capability_detail();
    let detail_v2 = reader.capability_detail_v2();
    // P32：findings 有界摘要（确定性；与 findings 命令同一引擎）；P37：优先物化。
    let findings_report = crate::findings::reader_findings(&reader)?;
    let finding_summaries: Vec<crate::findings::FindingSummary> = findings_report
        .findings
        .iter()
        .take(FINDINGS_LIMIT)
        .map(crate::findings::FindingSummary::from_finding)
        .collect();
    let finding_ids_continue: Vec<String> = findings_report
        .findings
        .iter()
        .take(FINDING_ID_CONTINUE_LIMIT)
        .map(|f| f.finding_id.clone())
        .collect();

    let jp = job_pairs.map(|view| crate::job_pairs::select_ai_with_limit(view, job_row_limit));
    let hf = history_findings.map(crate::history_findings_view::select_ai);
    let jbc = jbc_diagnostics.map(crate::jbc_diagnostics_view::select_ai);
    let ct = ctf.map(crate::cpu_frequency::select_ctf_ai);
    let gc = gcf.map(crate::cpu_frequency::select_gcf_ai);
    let av = awl.map(crate::aggregated_wakelock::select_awl_ai);
    let fg = fgs.map(crate::fgs_wmct::select_fgs_ai);
    let wm = wmct.map(crate::fgs_wmct::select_wmct_ai);
    let mut power_facts = derive_power_facts(records, &window);
    apply_vendor_current_audit(
        &mut power_facts,
        reader.vendor_extension(),
        &window,
        vendor_window,
    );
    let vendor_reported = reader.vendor_extension().map(vendor_summary);
    if let Some(vendor) = &vendor_reported {
        for series in &vendor.series {
            let lower = series.metric_name.to_ascii_lowercase();
            let value = series.last_value as f64;
            if lower.ends_with("battery_soh") {
                let soh = match series.unit.as_str() {
                    "percent" => Some(value),
                    "deci_percent" => Some(value / 10.0),
                    "centi_percent" => Some(value / 100.0),
                    _ => None,
                };
                if soh.is_some_and(|soh| (0.0..80.0).contains(&soh)) {
                    power_facts
                        .warnings
                        .push("VENDOR_SOH_BELOW_80_PERCENT".to_string());
                }
            }
            if (lower.ends_with("bms_chg_full") || lower.ends_with(".fcc"))
                && matches!(series.unit.as_str(), "mAh" | "uAh")
            {
                let fcc = if series.unit == "uAh" {
                    value / 1000.0
                } else {
                    value
                };
                if let Some(capacity) = power_facts.battery_capacity_mah.filter(|v| *v > 0.0) {
                    if fcc > 0.0 && fcc < capacity * 0.8 {
                        power_facts.warnings.push(
                            "VENDOR_FULL_CHARGE_CAPACITY_BELOW_80_PERCENT_OF_MODEL_CAPACITY"
                                .to_string(),
                        );
                    }
                }
            }
        }
    }
    power_facts.warnings.truncate(20);
    let mut core_metric_rows = top_metric_rows(
        records,
        "app.wakelock",
        &["partial_total_duration_msec", "partial_time_msec"],
    );
    core_metric_rows.extend(top_metric_rows(
        records,
        "app.cpu",
        &["user_time_ms", "system_time_ms"],
    ));
    core_metric_rows.extend(top_metric_rows(
        records,
        "app.process_cpu",
        &["user_time_msec", "system_time_msec"],
    ));
    core_metric_rows.extend(top_metric_rows(
        records,
        "system.kernel_wakelock",
        &["time_msec"],
    ));
    core_metric_rows.extend(top_metric_rows(records, "system.wakeup_reason", &["count"]));
    let mut selection_rules = if jbc.is_some() {
        let mut rules = format!("{SELECTION_RULES}; {JBC_DIAGNOSTICS_SELECTION_RULES}");
        if hf.is_some() {
            rules.push_str(&format!("; {HISTORY_FINDINGS_SELECTION_RULES}"));
        }
        if jp.is_some() {
            rules.push_str(&format!("; {JOB_PAIRS_SELECTION_RULES}"));
        }
        rules
    } else {
        match (&jp, &hf) {
            (Some(_), Some(_)) => format!(
                "{SELECTION_RULES}; {HISTORY_FINDINGS_SELECTION_RULES}; {JOB_PAIRS_SELECTION_RULES}"
            ),
            (Some(_), None) => format!("{SELECTION_RULES}; {JOB_PAIRS_SELECTION_RULES}"),
            (None, Some(_)) => format!("{SELECTION_RULES}; {HISTORY_FINDINGS_SELECTION_RULES}"),
            (None, None) => SELECTION_RULES.to_string(),
        }
    };
    if ct.is_some() {
        selection_rules.push_str(&format!("; {CTF_SELECTION_RULES}"));
    }
    if gc.is_some() {
        selection_rules.push_str(&format!("; {GCF_SELECTION_RULES}"));
    }
    if av.is_some() {
        selection_rules.push_str(&format!("; {AWL_SELECTION_RULES}"));
    }
    if fg.is_some() {
        selection_rules.push_str(&format!("; {FGS_SELECTION_RULES}"));
    }
    if wm.is_some() {
        selection_rules.push_str(&format!("; {WMCT_SELECTION_RULES}"));
    }
    let mut ctx = AiContext {
        schema_version: AI_CONTEXT_SCHEMA_VERSION.to_string(),
        case: AiContextCase {
            records_sha256: reader.records_sha256().to_string(),
            record_count: records.len() as u64,
        },
        capabilities: reader.capabilities().clone(),
        capability_detail: match (detail_v2, detail) {
            (Some(d), _) => Some(detail_summary_v2(d, false)),
            (None, Some(d)) => Some(detail_summary(d, false)),
            (None, None) => None,
        },
        summary: AiContextSummary {
            window: window.clone(),
            window_kind: crate::analysis_window_kind(records).to_string(),
            record_count: records.len() as u64,
            top_metrics,
        },
        power_facts,
        core_metric_rows,
        series_natures: series_meta
            .series
            .iter()
            .take(SERIES_LIMIT)
            .map(|s| SeriesNatureSummary {
                series_id: s.series_id.clone(),
                nature: s.nature.as_str().to_string(),
            })
            .collect(),
        findings: finding_summaries,
        truncated: false,
        selection_rules,
        omitted: OmittedInfo {
            evidence_range: format!(
                "records[0..{}] not embedded (bounded context; no raw logcat/checkin/history/vendor rows); use evidence/export commands for full evidence",
                records.len()
            ),
            record_ids_continue: all_ids.iter().take(CONTINUE_ID_LIMIT).cloned().collect(),
            finding_ids_continue,
        },
        job_pairs: jp,
        history_findings: hf,
        jbc_diagnostics: jbc,
        ctf: ct,
        gcf: gc,
        awl: av,
        fgs: fg,
        wmct: wm,
        vendor_reported,
    };

    let size = |c: &AiContext| -> Result<usize, OutputError> {
        serde_json::to_string(c)
            .map(|s| s.len() + 1)
            .map_err(|e| OutputError::Internal(format!("ai-context serialize: {e}")))
    };
    // P87：fgs.rows 预算 8→4→0 最先，其次 wmct.rows 8→4→0（均先于 awl／ctf／gcf／
    // jbc／history／job_pairs／既有裁剪）；裁剪保留元数据/total 与 omitted_count。
    if ctx.fgs.is_some() {
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(fgs) = &mut ctx.fgs {
                fgs.rows.truncate(4);
                fgs.refresh_counts();
            }
        }
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(fgs) = &mut ctx.fgs {
                fgs.rows.clear();
                fgs.refresh_counts();
            }
        }
    }
    if ctx.wmct.is_some() {
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(wmct) = &mut ctx.wmct {
                wmct.rows.truncate(4);
                wmct.refresh_counts();
            }
        }
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(wmct) = &mut ctx.wmct {
                wmct.rows.clear();
                wmct.refresh_counts();
            }
        }
    }
    // P86：awl.rows 预算 8→4→0（先于 ctf／gcf／jbc／history／job_pairs／既有裁剪）；
    // 裁剪保留元数据/total 与 omitted_count。
    if ctx.awl.is_some() {
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(awl) = &mut ctx.awl {
                awl.rows.truncate(4);
                awl.refresh_counts();
            }
        }
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(awl) = &mut ctx.awl {
                awl.rows.clear();
                awl.refresh_counts();
            }
        }
    }
    // P85：ctf.rows 预算 8→4→0，其次 gcf.rows 8→4→0（均先于 jbc_diagnostics／
    // history_findings／job_pairs／既有裁剪）；裁剪保留元数据/total 与 omitted_count。
    if ctx.ctf.is_some() {
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(ctf) = &mut ctx.ctf {
                ctf.rows.truncate(4);
                ctf.refresh_counts();
            }
        }
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(ctf) = &mut ctx.ctf {
                ctf.rows.clear();
                ctf.refresh_counts();
            }
        }
    }
    if ctx.gcf.is_some() {
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(gcf) = &mut ctx.gcf {
                gcf.rows.truncate(4);
                gcf.refresh_counts();
            }
        }
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(gcf) = &mut ctx.gcf {
                gcf.rows.clear();
                gcf.refresh_counts();
            }
        }
    }
    // P84：jbc_diagnostics.rows 预算 8→4→0 最先（先于 history_findings／
    // job_pairs／既有裁剪）；裁剪保留总体摘要与 omitted_count。
    if ctx.jbc_diagnostics.is_some() {
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(jbc) = &mut ctx.jbc_diagnostics {
                jbc.rows.truncate(4);
                jbc.refresh_counts();
            }
        }
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(jbc) = &mut ctx.jbc_diagnostics {
                jbc.rows.clear();
                jbc.refresh_counts();
            }
        }
    }
    // P78：history_findings.rows 预算 8→4→0 最先（先于 job_pairs 与既有
    // findings→series→detail→continue）；裁剪保留总体摘要与 omitted_count。
    if ctx.history_findings.is_some() {
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(hf) = &mut ctx.history_findings {
                hf.rows.truncate(4);
                hf.refresh_counts();
            }
        }
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(hf) = &mut ctx.history_findings {
                hf.rows.clear();
                hf.refresh_counts();
            }
        }
    }
    // P74：job_pairs.rows 预算 8→4→0（先于既有 findings→series→detail→continue）；
    // 裁剪保留总体摘要与 omitted_count，truncated=true。None 时完全跳过（默认字节不变）。
    if ctx.job_pairs.is_some() {
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(jp) = &mut ctx.job_pairs {
                jp.rows.truncate(4);
                jp.refresh_counts();
            }
        }
        if size(&ctx)? > max_bytes {
            ctx.truncated = true;
            if let Some(jp) = &mut ctx.job_pairs {
                jp.rows.clear();
                jp.refresh_counts();
            }
        }
    }
    // 固定截断顺序（P32）：findings → series_natures → 逐字段缺口标记 → continue ids。
    if size(&ctx)? > max_bytes {
        ctx.truncated = true;
        ctx.findings.truncate(3);
    }
    if size(&ctx)? > max_bytes {
        ctx.findings.clear();
    }
    if size(&ctx)? > max_bytes {
        ctx.series_natures.truncate(20);
    }
    if size(&ctx)? > max_bytes {
        ctx.series_natures.clear();
    }
    if size(&ctx)? > max_bytes {
        if let Some(d) = &mut ctx.capability_detail {
            d.field_detail_omitted = true;
            d.category_status.clear();
            d.layout_category_status.clear();
        }
    }
    if size(&ctx)? > max_bytes {
        ctx.omitted.record_ids_continue.truncate(20);
        ctx.omitted.finding_ids_continue.truncate(20);
    }
    if size(&ctx)? > max_bytes {
        ctx.omitted.record_ids_continue.clear();
        ctx.omitted.finding_ids_continue.clear();
    }
    if size(&ctx)? > max_bytes {
        return Err(OutputError::ResourceLimit(format!(
            "ai-context core exceeds --max-bytes {max_bytes} even after deterministic trimming"
        )));
    }
    Ok(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ingest_with_series(series: bh_vendor::VendorSeries) -> bh_vendor::VendorIngest {
        bh_vendor::VendorIngest {
            document: bh_vendor::VendorExtension {
                format: bh_vendor::VENDOR_EXTENSION_SCHEMA_VERSION.into(),
                schema_fingerprint: "test".into(),
                vendor_id: "xiaomi".into(),
                adapter_version: "1".into(),
                provenance: bh_vendor::VendorProvenance {
                    source_form: bh_vendor::SourceForm::SidecarFile,
                    sample_origin: "synthetic".into(),
                    collected_at: "2026-01-01T00:00:00Z".into(),
                    section_name: None,
                },
                nature: bh_vendor::VendorNature::VendorReported,
                calibrated: false,
                series: vec![series],
            },
            source_id: "test".into(),
        }
    }

    #[test]
    fn ai_context_schema_generation_is_stable() {
        let generated = serde_json::to_string_pretty(&schemars::schema_for!(AiContext)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/ai-context-v1.schema.json"
        );
        let checked =
            std::fs::read_to_string(path).expect("contracts/ai-context-v1.schema.json 已签入");
        assert_eq!(
            generated.trim_end(),
            checked.trim_end(),
            "ai-context-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn vendor_summary_preserves_units_and_endpoint_values() {
        let series = bh_vendor::VendorSeries {
            metric_name: "mca.csv.battery_soh".into(),
            entity_ref: "hardware:battery".into(),
            unit: "percent".into(),
            clock: bh_vendor::VendorClock::WallClock,
            epoch: bh_vendor::VendorEpoch::UnixUs,
            valid_from: 10,
            valid_to: 20,
            samples: vec![
                bh_vendor::VendorSample { t: 10, value: 85 },
                bh_vendor::VendorSample { t: 20, value: 79 },
            ],
            gaps: Vec::new(),
            reason_code: "VENDOR_EXTENSION".into(),
        };
        let ingest = ingest_with_series(series);
        let summary = vendor_summary(&ingest);
        assert_eq!(summary.nature, "vendor_reported");
        assert!(!summary.calibrated);
        assert_eq!(summary.series[0].sample_count, 2);
        assert_eq!(summary.series[0].first_value, 85);
        assert_eq!(summary.series[0].last_value, 79);
        assert_eq!(summary.series[0].unit, "percent");
        assert_eq!(summary.series[0].min_value, 79);
        assert_eq!(summary.series[0].max_value, 85);
        assert_eq!(summary.series[0].mean_value, 82.0);
        assert_eq!(summary.series[0].median_value, 82.0);
        assert!(!summary.series[0].sampled);
    }

    fn current_series(metric_name: &str) -> bh_vendor::VendorSeries {
        bh_vendor::VendorSeries {
            metric_name: metric_name.into(),
            entity_ref: "hardware:battery".into(),
            unit: "mA".into(),
            clock: bh_vendor::VendorClock::WallClock,
            epoch: bh_vendor::VendorEpoch::UnixUs,
            valid_from: 0,
            valid_to: 3_600_000_000,
            samples: vec![
                bh_vendor::VendorSample { t: 0, value: 40 },
                bh_vendor::VendorSample {
                    t: 1_800_000_000,
                    value: -100,
                },
                bh_vendor::VendorSample {
                    t: 3_600_000_000,
                    value: 60,
                },
            ],
            gaps: Vec::new(),
            reason_code: "VENDOR_EXTENSION".into(),
        }
    }

    #[test]
    fn vendor_current_audit_uses_only_normalized_discharge_samples() {
        let ingest = ingest_with_series(current_series(
            bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC,
        ));
        let window = SummaryWindow {
            from: Some(0),
            to: Some(3_600_000_000),
            axis: Some("wall_clock".into()),
        };
        let audit =
            vendor_current_audit(Some(&ingest), &window, Some(50.0), Some(3_600_000.0), None)
                .unwrap();
        assert_eq!(audit.status, "compared");
        assert_eq!(audit.sample_count, 3);
        assert_eq!(audit.discharge_sample_count, 2);
        assert_eq!(audit.coverage_ratio, Some(1.0));
        assert_eq!(audit.median_ma, Some(50.0));
        assert_eq!(audit.mean_ma, Some(50.0));
        assert_eq!(audit.model_average_ma, Some(50.0));
        assert_eq!(audit.vendor_to_model_ratio, Some(1.0));

        let private = ingest_with_series(current_series("mca.csv.current_now"));
        assert!(
            vendor_current_audit(Some(&private), &window, Some(50.0), Some(3_600_000.0), None)
                .is_none()
        );
    }

    #[test]
    fn vendor_current_audit_does_not_compare_sparse_coverage() {
        let ingest = ingest_with_series(current_series(
            bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC,
        ));
        let window = SummaryWindow {
            from: Some(0),
            to: Some(10_800_000_000),
            axis: Some("wall_clock".into()),
        };
        let audit = vendor_current_audit(
            Some(&ingest),
            &window,
            Some(150.0),
            Some(10_800_000.0),
            None,
        )
        .unwrap();
        assert_eq!(audit.status, "insufficient_coverage");
        assert_eq!(audit.coverage_ratio, Some(1.0 / 3.0));
        assert_eq!(audit.vendor_to_model_ratio, None);
    }

    #[test]
    fn vendor_current_audit_splits_charging_and_selects_peak_windows() {
        let mut series = current_series(bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC);
        series.samples = vec![
            bh_vendor::VendorSample { t: 0, value: 40 },
            bh_vendor::VendorSample { t: 30, value: -10 },
            bh_vendor::VendorSample { t: 60, value: 20 },
            bh_vendor::VendorSample {
                t: 3_600_000_000,
                value: 1000,
            },
            bh_vendor::VendorSample {
                t: 3_600_000_060,
                value: -100,
            },
            bh_vendor::VendorSample {
                t: 3_600_000_120,
                value: 1200,
            },
        ];
        let ingest = ingest_with_series(series);
        let window = SummaryWindow {
            from: Some(0),
            to: Some(60),
            axis: Some("wall_clock".into()),
        };
        let audit =
            vendor_current_audit(Some(&ingest), &window, None, None, Some((0, 60))).unwrap();
        assert_eq!(audit.discharge_sample_count, 2);
        assert_eq!(audit.charging_sample_count, Some(1));
        assert_eq!(audit.charging_mean_ma, Some(10.0));
        assert_eq!(audit.window_selection.as_deref(), Some("custom"));
        let peak = &audit.peak_windows[0];
        assert_eq!(peak.discharge_mean_ma, Some(1100.0));
        assert_eq!(peak.charging_mean_ma, Some(100.0));
    }

    fn metric_record(
        metric: &str,
        name: Option<&str>,
        fields: &[(&str, f64)],
    ) -> bh_record::StandardRecord {
        use bh_domain::entity::EntityKey;
        use bh_domain::ids::{Id32, RecordKind};
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::quality::Quality;
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{Clock, SegmentId};
        let scope = AggregationScope::since_charged();
        let id = Id32([7; 32]);
        bh_record::StandardRecord {
            id,
            order_key: CanonicalOrderKey {
                clock: Clock::WallClock,
                segment_id: SegmentId(0),
                optional_time: None,
                entity_key: EntityKey("package|app|10001".into()),
                record_kind: RecordKind::Aggregate,
                metric_name: metric.into(),
                scope_key: scope.scope_key(),
                source_id: Id32([8; 32]),
                record_id: id,
            },
            scope,
            time: None,
            values: fields
                .iter()
                .map(|(key, value)| (key.to_string(), bh_record::RecordValue::Float(*value)))
                .chain(name.map(|name| {
                    (
                        "name".to_string(),
                        bh_record::RecordValue::Str(name.to_string()),
                    )
                }))
                .collect(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn top_metric_rows_emit_user_system_and_lock_labels() {
        let cpu = metric_record(
            "app.cpu",
            None,
            &[("user_time_ms", 100.0), ("system_time_ms", 200.0)],
        );
        let rows = top_metric_rows(&[cpu], "app.cpu", &["user_time_ms", "system_time_ms"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].value_field, "system_time_ms");
        assert_eq!(rows[1].value_field, "user_time_ms");

        let wl = metric_record(
            "app.wakelock",
            Some("AudioMix"),
            &[("partial_total_duration_msec", 300.0)],
        );
        let rows = top_metric_rows(&[wl], "app.wakelock", &["partial_total_duration_msec"]);
        assert_eq!(rows[0].label.as_deref(), Some("AudioMix"));
    }

    #[test]
    fn max_bytes_validation() {
        let dir = std::env::temp_dir().join("bh-ai-ctx-nonexistent-case");
        assert!(matches!(
            build_ai_context(&dir, 0),
            Err(OutputError::Usage(_))
        ));
        assert!(matches!(
            build_ai_context(&dir, AI_CONTEXT_MAX_BYTES + 1),
            Err(OutputError::Usage(_))
        ));
    }
}
