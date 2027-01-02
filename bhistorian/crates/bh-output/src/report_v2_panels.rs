//! v2 外壳内非 Timeline 页签的新渲染函数（纯函数字符串构建）。
//!
//! 红线：
//! - 老 `*_panel` 一行不改；原 v1 section inner 只作为各面板底部 `<details>` 原始区的一份内容复用（不重复 id）。
//! - 新主视图 `id` 全用 `pv2-`/`card-dw-`/`snap-win-` 等独立前缀，绝不复用 `data-*-record` 等原行属性（防 count 翻倍）。
//! - `<main>` 内只输出顶层 `<section id="tab-...">`，内部一律用 `<div class="pv2-card">`，不嵌套 `<section>`。
//! - 主视图不出现 raw µs 区间标签、裸 JSON `values` 主列、ppm 六位数直接当比例、`freq_khz_<i>` 主标签；
//!   单位/千分位/百分比/时区格式化全部在 Rust 侧完成。

use std::collections::{BTreeMap, BTreeSet};

use bh_query::SeriesNature;
use bh_record::RecordValue;

use crate::format_value::{
    format_duration_ms, format_duration_us, format_grouped_dec, format_int_grouped, format_mah,
    format_mah_precise, format_percent, format_ppm, unit_zh_name, TimeFormatter,
};
use crate::power_insights::{DrainWindowView, SnapshotWindowView};
use crate::report::html_escape as esc;
use crate::svg_charts::{
    bullet_threshold_svg, color_at, drain_windows_overview_svg, hbar_svg, hbar_svg_scaled,
    line_chart_svg_opts, stacked_hbar_svg, DrainOverviewItem, GapSpan, HBarItem, LineChartOpts,
    LineSeries, StackSeg,
};

pub(crate) struct PanelsCtx<'a> {
    pub records: &'a [bh_record::StandardRecord],
    pub caps: &'a bh_store::CaseCapabilities,
    pub detail: Option<&'a bh_store::CapabilityDetail>,
    pub series_meta: &'a bh_query::SeriesMetadata,
    pub window: &'a crate::SummaryWindow,
    pub power_facts: crate::ai_context::PowerFacts,
    pub findings: &'a crate::findings::FindingsReport,
    pub job_pairs: Option<&'a crate::job_pairs::JobPairsView>,
    pub history_findings: Option<&'a crate::history_findings_view::HistoryFindingsView>,
    pub jbc: Option<&'a crate::jbc_diagnostics::JbcDiagnostics>,
    pub ctf: Option<&'a crate::cpu_frequency::CtfCpuFrequencyView>,
    pub gcf: Option<&'a crate::cpu_frequency::GcfCpuFrequencyView>,
    pub awl: Option<&'a crate::aggregated_wakelock::AggregatedWakelockView>,
    pub fgs: Option<&'a crate::fgs_wmct::FgsWmctView>,
    pub wmct: Option<&'a crate::fgs_wmct::FgsWmctView>,
    pub fgs_lifecycle_events: &'a [crate::history_timeline::TimelineSourceEvent],
    pub overview_raw_text: Option<&'a str>,
    pub power: &'a crate::power_insights::PowerInsightsView,
    pub panel_notes: &'a [(String, String)],
    pub raw_inner: &'a BTreeMap<String, String>,
    pub tz_name: Option<String>,
    pub timeline_view: Option<&'a crate::history_timeline::HistoryTimelineView>,
    pub suspend_chain: Option<&'a bh_timelines::suspend_chain::SuspendChainView>,
    pub connectivity: Option<&'a bh_timelines::connectivity_facts::ConnectivityFactsView>,
}

fn tf_of(c: &PanelsCtx<'_>) -> TimeFormatter {
    TimeFormatter::new(c.tz_name.as_deref())
}

fn status_key(st: &bh_store::CapabilityStatus) -> &'static str {
    match st {
        bh_store::CapabilityStatus::Complete => "complete",
        bh_store::CapabilityStatus::Partial => "partial",
        bh_store::CapabilityStatus::Unsupported => "unsupported",
    }
}

fn status_zh(st: &bh_store::CapabilityStatus) -> &'static str {
    match st {
        bh_store::CapabilityStatus::Complete => "完整",
        bh_store::CapabilityStatus::Partial => "部分",
        bh_store::CapabilityStatus::Unsupported => "不支持",
    }
}

fn agg_f64(v: &bh_query::AggNumber) -> f64 {
    match v {
        bh_query::AggNumber::Int(i) => *i as f64,
        bh_query::AggNumber::Float(f) => *f,
    }
}

fn rv_num(v: &RecordValue) -> Option<f64> {
    match v {
        RecordValue::Int(i) => Some(*i as f64),
        RecordValue::Float(f) if f.is_finite() => Some(*f),
        _ => None,
    }
}

/// 按 key 单位语义格式化数值（不猜未知单位：未知仅千分位+合理小数位）。
fn fmt_metric_value(key: &str, v: f64) -> String {
    let k = key.to_ascii_lowercase();
    if !v.is_finite() {
        return "—".to_string();
    }
    if k.ends_with("_msec") || k.ends_with("_ms") {
        return format_duration_ms(v.round() as i64);
    }
    if k.ends_with("_us") {
        return format_duration_us(v.round() as i64);
    }
    if k.ends_with("_mah") || k.contains("mah") {
        return format_mah(v);
    }
    if k.ends_with("_mv") {
        return format!("{} mV", format_grouped_dec(v, 1, 0));
    }
    if k.contains("ma") && k.contains("curr") {
        return format!("{} mA", format_grouped_dec(v, 1, 0));
    }
    if k.ends_with("_ppm") || k == "ppm" {
        return format_ppm(v.max(0.0) as u64);
    }
    if k.contains("pct") || k.contains("percent") {
        return format_percent(v);
    }
    format_grouped_dec(v, 3, 0)
}

fn short_text(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}

fn summarize_record_values(values: &std::collections::BTreeMap<String, RecordValue>) -> String {
    let mut chips = Vec::new();
    for (k, v) in values.iter() {
        if k == "token" || k == "name" {
            continue;
        }
        if chips.len() >= 5 {
            chips.push("…".to_string());
            break;
        }
        if k.starts_with("freq_khz_") {
            if let Some(num) = rv_num(v) {
                let idx = k.trim_start_matches("freq_khz_");
                chips.push(format!(
                    "档位 {idx} 频率 {} MHz",
                    format_grouped_dec(num / 1000.0, 0, 0)
                ));
            }
            continue;
        }
        if k.starts_with("stop_reason_count_") {
            if let Some(num) = rv_num(v) {
                let idx = k.trim_start_matches("stop_reason_count_");
                chips.push(format!(
                    "停止原因 #{idx}：{} 次",
                    format_int_grouped(num as i64)
                ));
            }
            continue;
        }
        match v {
            RecordValue::Int(_) | RecordValue::Float(_) => {
                if let Some(num) = rv_num(v) {
                    chips.push(format!(
                        "{}={}",
                        short_text(k, 18),
                        fmt_metric_value(k, num)
                    ));
                }
            }
            RecordValue::Str(s) => {
                chips.push(format!("{}={}", short_text(k, 14), short_text(s, 24)));
            }
            _ => {}
        }
    }
    if chips.is_empty() {
        "—".to_string()
    } else {
        chips.join(" · ")
    }
}

fn details_raw(summary: &str, inner: &str) -> String {
    debug_assert!(
        !inner.contains("<section"),
        "raw panel inner must not nest <section>"
    );
    format!(
        "<details class=\"pv2-details\"><summary>{}</summary><p class=\"pv2-note\">以下为工具原始输出字段（保留精确单位、原始键名与原始属性，供审计核对；默认折叠，原始区内保留原文不随语言切换）。</p><div data-i18n-skip=\"1\">{inner}</div></details>",
        esc(summary)
    )
}

fn nature_badge(nature: &str) -> String {
    let (cls, zh) = match nature {
        "measured" => ("pv2-b-measured", "measured 设备观测"),
        "estimated" => ("pv2-b-estimated", "estimated 模型估算"),
        "vendor_reported" => ("pv2-b-vendor", "vendor_reported 厂商上报"),
        _ => ("pv2-b-derived", "derived 工具派生"),
    };
    format!("<span class=\"pv2-badge {cls}\">{zh}</span>")
}

fn window_range_text(c: &PanelsCtx<'_>, tf: &TimeFormatter) -> String {
    match (c.window.from, c.window.to, c.window.axis.as_deref()) {
        (Some(a), Some(b), Some("wall_clock")) => {
            format!(
                "{} → {}（{}）",
                tf.format_short(a),
                tf.format_short(b),
                format_duration_us((b - a).max(0))
            )
        }
        (Some(a), Some(b), ax) => format!(
            "跨度 {}（时间域 {}）",
            format_duration_us((b - a).max(0)),
            ax.unwrap_or("~")
        ),
        _ => "未形成单一时钟观测窗（详情见下方折叠区）".to_string(),
    }
}

fn fmt_mah_smart(v: f64) -> String {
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

fn help_block(summary_text: &str, inner_html: &str) -> String {
    format!(
        "<details class=\"pv2-help-details\"><summary title=\"点击展开或收起说明\">{}</summary><div class=\"pv2-help-body\">{}</div></details>",
        esc(summary_text),
        inner_html
    )
}

fn tl_text(zh: &str, en: &str) -> String {
    format!(
        "<span class=\"pv2-tl-zh\">{}</span><span class=\"pv2-tl-en\" lang=\"en\">{}</span>",
        esc(zh),
        esc(en)
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TimelineInterval {
    start_ms: i64,
    end_ms: i64,
}

fn merge_timeline_intervals(mut intervals: Vec<TimelineInterval>) -> Vec<TimelineInterval> {
    intervals.retain(|it| it.end_ms > it.start_ms);
    intervals.sort_by_key(|it| (it.start_ms, it.end_ms));
    let mut out: Vec<TimelineInterval> = Vec::new();
    for it in intervals {
        if let Some(last) = out.last_mut() {
            if it.start_ms <= last.end_ms {
                last.end_ms = last.end_ms.max(it.end_ms);
                continue;
            }
        }
        out.push(it);
    }
    out
}

fn timeline_overlap_ms(a: TimelineInterval, b: TimelineInterval) -> i64 {
    (a.end_ms.min(b.end_ms) - a.start_ms.max(b.start_ms)).max(0)
}

fn screen_on_intervals(
    events: &[crate::history_timeline::TimelineSourceEvent],
) -> Vec<TimelineInterval> {
    merge_timeline_intervals(
        events
            .iter()
            .filter(|e| {
                e.source == "Battery History"
                    && e.metric == "Screen"
                    && matches!(e.value.to_ascii_lowercase().as_str(), "true" | "1" | "on")
            })
            .map(|e| TimelineInterval {
                start_ms: e.start_ms,
                end_ms: e.end_ms.max(e.start_ms),
            })
            .collect(),
    )
}

#[derive(Debug, Default, PartialEq, Eq)]
struct BrightnessCalibration {
    screen_on_ms: i64,
    by_bucket: BTreeMap<i64, i64>,
    unrecorded_ms: i64,
}

fn calibrate_brightness(
    events: &[crate::history_timeline::TimelineSourceEvent],
) -> BrightnessCalibration {
    let screen = screen_on_intervals(events);
    let brightness: Vec<(i64, TimelineInterval)> = events
        .iter()
        .filter(|e| e.source == "Battery History" && e.metric == "Brightness")
        .filter_map(|e| {
            e.value.parse::<i64>().ok().map(|bucket| {
                (
                    bucket,
                    TimelineInterval {
                        start_ms: e.start_ms,
                        end_ms: e.end_ms.max(e.start_ms),
                    },
                )
            })
        })
        .collect();
    let mut out = BrightnessCalibration {
        screen_on_ms: screen.iter().map(|it| it.end_ms - it.start_ms).sum(),
        ..BrightnessCalibration::default()
    };
    for on in &screen {
        for (bucket, sample) in &brightness {
            let overlap = timeline_overlap_ms(*on, *sample);
            if overlap > 0 {
                *out.by_bucket.entry(*bucket).or_default() += overlap;
            }
        }
    }
    let observed: i64 = out.by_bucket.values().sum();
    out.unrecorded_ms = (out.screen_on_ms - observed).max(0);
    out
}

fn brightness_bucket_name(bucket: i64) -> (&'static str, &'static str) {
    match bucket {
        0 => ("dark（暗档，非 0%）", "dark bucket (not 0%)"),
        1 => ("dim（微暗档）", "dim bucket"),
        2 => ("medium（中档）", "medium bucket"),
        3 => ("light（较亮档）", "light bucket"),
        4 => ("bright（最亮档）", "bright bucket"),
        _ => (
            "未定义档位（保留原始值）",
            "undefined bucket (raw value retained)",
        ),
    }
}

fn doze_mode_name(mode: &str) -> (&'static str, &'static str) {
    match mode {
        "off" => ("未启用 Device Idle", "Device Idle off"),
        "light" => ("浅度休眠（Light Doze）", "Light device-idle mode"),
        "full" => (
            "深度休眠（Deep/Full Doze；DEVICE_IDLE_MODE_DEEP）",
            "Deep (full) device-idle mode (DEVICE_IDLE_MODE_DEEP)",
        ),
        "???" | "unknown" => ("未知/无法判定", "Unknown device-idle mode"),
        _ => (
            "厂商扩展值（保留原文）",
            "Vendor-specific value (raw text retained)",
        ),
    }
}

fn timeline_numeric_range(
    events: &[crate::history_timeline::TimelineSourceEvent],
    metric: &str,
) -> Option<(f64, f64)> {
    let mut range: Option<(f64, f64)> = None;
    for e in events
        .iter()
        .filter(|e| e.source == "Battery History" && e.metric == metric)
    {
        let Ok(v) = e.value.parse::<f64>() else {
            continue;
        };
        if !v.is_finite() {
            continue;
        }
        range = Some(match range {
            None => (v, v),
            Some((lo, hi)) => (lo.min(v), hi.max(v)),
        });
    }
    range
}

fn calibrated_numeric_range(metric: &str, lo: f64, hi: f64) -> Option<String> {
    if !lo.is_finite() || !hi.is_finite() {
        return None;
    }
    let range = |scale: f64, unit: &str, max_dec: usize, min_dec: usize| {
        format!(
            "{} – {}{}",
            format_grouped_dec(lo * scale, max_dec, min_dec),
            format_grouped_dec(hi * scale, max_dec, min_dec),
            unit
        )
    };
    match metric {
        "Temperature" => Some(range(0.1, " °C", 1, 1)),
        "Voltage" => Some(format!(
            "{}（{} – {} V）",
            range(1.0, " mV", 0, 0),
            format_grouped_dec(lo / 1000.0, 3, 3),
            format_grouped_dec(hi / 1000.0, 3, 3)
        )),
        "Battery Level" => Some(range(1.0, "%", 0, 0)),
        "Coulomb charge" => Some(range(1.0, " mAh", 0, 0)),
        _ => None,
    }
}

fn timeline_duration_by_value(
    events: &[crate::history_timeline::TimelineSourceEvent],
    metric: &str,
) -> BTreeMap<String, i64> {
    let mut out = BTreeMap::new();
    for e in events
        .iter()
        .filter(|e| e.source == "Battery History" && e.metric == metric)
    {
        *out.entry(e.value.clone()).or_default() += (e.end_ms - e.start_ms).max(0);
    }
    out
}

fn pct_text(part: i64, total: i64) -> String {
    if total <= 0 {
        return "—".to_string();
    }
    format!(
        "{}%",
        format_grouped_dec(part as f64 * 100.0 / total as f64, 2, 2)
    )
}

pub(crate) fn timeline_calibration_panel(c: &PanelsCtx<'_>, hidden: bool) -> String {
    let hidden_attr = if hidden { " hidden" } else { "" };
    let mut h = format!(
        "<div class=\"pv2-root pv2-tl-calibration\" id=\"pv2-timeline-calibration\"{hidden_attr}><div class=\"pv2-card\"><h2>{}</h2><p class=\"pv2-note\">{}</p>",
        tl_text(
            "Timeline 指标口径与校准",
            "Timeline metric semantics & calibration"
        ),
        tl_text(
            "上方 matrix 是按时间排列的指标泳道。此面板只解释并重新汇总报告已有的原始区间，不修改 Timeline 图形或数据。",
            "The matrix above is a set of time-based metric lanes. This panel explains and re-aggregates the report's existing source intervals without changing Timeline graphics or data."
        )
    );
    if let Some(view) = c.timeline_view {
        if view.meta.source_sampled || view.meta.omitted_source_rows > 0 {
            h.push_str(&format!(
                "<p class=\"pv2-note\">{}</p>",
                tl_text(
                    "注意：本报告对 source events 启用了抽样；下方时长、占比与范围只描述已内嵌区间，不能外推为完整日志总量。",
                    "Note: source events are sampled in this report; durations, shares and ranges below cover only embedded intervals and must not be extrapolated to the full log."
                )
            ));
        }
        let brightness = calibrate_brightness(&view.source_events);
        if brightness.screen_on_ms > 0 {
            let observed = brightness.screen_on_ms - brightness.unrecorded_ms;
            h.push_str(&format!(
                "<h3>{}</h3><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\" id=\"pv2-tl-brightness-calibration\"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
                tl_text("Brightness：仅统计 Screen=on 的重叠区间", "Brightness: overlap with Screen=on only"),
                tl_text("原始 Sb", "Raw Sb"),
                tl_text("校准含义", "Calibrated meaning"),
                tl_text("亮屏时长", "Screen-on duration"),
                tl_text("占有记录亮屏", "Share of recorded screen-on")
            ));
            for (bucket, duration) in &brightness.by_bucket {
                let (zh, en) = brightness_bucket_name(*bucket);
                h.push_str(&format!(
                    "<tr><td><code>{bucket}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    tl_text(zh, en),
                    format_duration_ms(*duration),
                    pct_text(*duration, observed)
                ));
            }
            if brightness.unrecorded_ms > 0 {
                h.push_str(&format!(
                    "<tr><td><code>—</code></td><td>{}</td><td>{}</td><td>—</td></tr>",
                    tl_text(
                        "未记录（首个 Sb 之前；不是 dark 档）",
                        "Not recorded (before the first Sb; not the dark bucket)"
                    ),
                    format_duration_ms(brightness.unrecorded_ms)
                ));
            }
            h.push_str(&format!(
                "</tbody></table></div><p class=\"pv2-sub-note\">{}</p>",
                tl_text(
                    "Sb=0 是 AOSP SCREEN_BRIGHTNESS_DARK 原始档位，不是 0% 亮度，也不是默认缺失值；只有“—”表示尚无亮度记录。",
                    "Sb=0 is AOSP SCREEN_BRIGHTNESS_DARK, not 0% brightness and not a missing-value default; only an em dash means no brightness sample yet."
                )
            ));
        }

        let doze = timeline_duration_by_value(&view.source_events, "Doze");
        if !doze.is_empty() {
            h.push_str(&format!(
                "<h3>{}</h3><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\" id=\"pv2-tl-doze-calibration\"><thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
                tl_text("Doze：按原始 device_idle 状态汇总", "Doze: durations by raw device_idle state"),
                tl_text("原始 di", "Raw di"),
                tl_text("Android 语义", "Android meaning"),
                tl_text("区间时长", "Interval duration")
            ));
            for (mode, duration) in doze {
                let (zh, en) = doze_mode_name(&mode);
                h.push_str(&format!(
                    "<tr><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
                    esc(&mode),
                    tl_text(zh, en),
                    format_duration_ms(duration)
                ));
            }
            h.push_str("</tbody></table></div>");
        }

        let mut numeric = String::new();
        for metric in ["Battery Level", "Temperature", "Voltage", "Coulomb charge"] {
            if let Some((lo, hi)) = timeline_numeric_range(&view.source_events, metric) {
                if let Some(text) = calibrated_numeric_range(metric, lo, hi) {
                    let raw = format!(
                        "{} – {}",
                        format_grouped_dec(lo, 1, 0),
                        format_grouped_dec(hi, 1, 0)
                    );
                    numeric.push_str(&format!(
                        "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                        esc(metric),
                        esc(&raw),
                        esc(&text)
                    ));
                }
            }
        }
        if !numeric.is_empty() {
            h.push_str(&format!(
                "<h3>{}</h3><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\" id=\"pv2-tl-numeric-calibration\"><thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>{numeric}</tbody></table></div>",
                tl_text("数值项：原始范围与单位校准", "Numeric metrics: raw ranges and calibrated units"),
                tl_text("指标", "Metric"),
                tl_text("原始最小 – 最大值", "Raw min – max"),
                tl_text("校准后范围", "Calibrated range")
            ));
        }

        // UI-6：时间轴锁泳道与规则/checkin 同源口径外置面板（共享同一封存 HistoryLockFacts；
        // 不改 Timeline 冻结 matrix 内部字节，仅在此处显式并列解释三种不同口径）。
        let lf = &c.power.lock_facts;
        let w_closed_n = lf
            .global_flag_intervals
            .iter()
            .filter(|iv| !iv.censored)
            .count();
        let w_total_text = format_duration_ms(lf.global_flag_non_censored_total_ms());
        let ewl_closed_n = lf.ewl_closed_intervals.len();
        let apportioned_text = lf
            .checkin_apportioned_total_msec
            .map(|v| format_duration_ms(v.round() as i64))
            .unwrap_or_else(|| "—".to_string());
        let actual_total_text = lf
            .checkin_actual_total_msec
            .map(format_duration_ms)
            .unwrap_or_else(|| "—".to_string());
        let ewl_state_zh = match lf.ewl_consistency_error() {
            None => "一致（通过预检）".to_string(),
            Some(d) => format!("不一致：{d}"),
        };
        let ewl_state_en = match lf.ewl_consistency_error() {
            None => "Consistent (preflight passed)".to_string(),
            Some(d) => format!("Inconsistent: {d}"),
        };
        let rule_status = c
            .history_findings
            .map(|hf| {
                let mut parts: Vec<String> = hf
                    .skipped
                    .iter()
                    .filter(|s| s.rule_id == "B-KWL-SESSION" || s.rule_id == "B-DOZE-INTRUSION")
                    .map(|s| format!("{}={}", s.rule_id, s.reason_code))
                    .collect();
                parts.sort();
                parts.join(", ")
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                "B-KWL-SESSION / B-DOZE-INTRUSION lock findings not emitted".to_string()
            });

        h.push_str(&format!(
            "<div class=\"pv2-card\" id=\"pv2-tl-lock-ssot\"><h3>{}</h3><p class=\"pv2-sub-note\">{}</p><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\" id=\"pv2-tl-lock-ssot-table\"><thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
            tl_text("唤醒锁泳道、规则与 checkin 同源口径（SSOT）", "Wakelock lanes, rules & checkin shared-source semantics (SSOT)"),
            tl_text(
                "下方 Timeline 内嵌 matrix 的锁泳道来自继承的 BH CSV 状态机（冻结图形不改）；本表、B2 规则与 Power 锁卡片统一从同一封存 HistoryLockFacts 与 canonical app.wakelock 读取。不同口径数值不要求相等，差异原因逐行列明。",
                "The embedded Timeline matrix lanes come from the inherited BH CSV state machine (frozen graphics unchanged). This table, B2 rules and Power lock cards read the same sealed HistoryLockFacts and canonical app.wakelock. Different metrics need not be equal; reasons are listed per row."
            ),
            tl_text("口径 / 事实源", "Metric / fact source"),
            tl_text("本报告值", "Value"),
            tl_text("语义与差异原因", "Semantics & why numbers differ")
        ));
        let ssot_rows = [
            (
                tl_text(
                    "history w 全局位闭合区间（系统级）",
                    "history w global-flag closed intervals (system-wide)",
                ),
                tl_text(
                    &format!("{w_closed_n} 段 · 非删失合计 {w_total_text}"),
                    &format!("{w_closed_n} intervals · non-censored total {w_total_text}"),
                ),
                tl_text(
                    "w 是 mWakeLockNesting>0 的系统布尔位；裸 w= 为 tag 观察不重置起点；未闭合不外推窗末。全局位时长合并了并发/嵌套持锁，不等于各锁时长之和。",
                    "w is the mWakeLockNesting>0 global flag. Bare w= is tag observation, not a new acquire; unclosed sessions are never projected to window end. Global held time merges concurrent locks and is not the sum of per-lock times.",
                ),
            ),
            (
                tl_text(
                    "Power Top5 / 应用榜 tag 观察分段",
                    "Power Top5 / app tag-observation segments",
                ),
                tl_text(
                    &format!("{} 段（分段累计非独占）", lf.window_tag_segments.len()),
                    &format!("{} segments (non-exclusive)", lf.window_tag_segments.len()),
                ),
                tl_text(
                    "供 Power 窗内 Top5 与应用榜观察使用的 tag 分段重叠累计（非独占单锁持有），所以与 w 全局位总时长、checkin 累计总时长口径不同。",
                    "Tag-segment window overlap used by Power Top5/app cards for observation only (not exclusive per-lock holds), hence differs from global flag total and checkin cumulative totals.",
                ),
            ),
            (
                tl_text(
                    "Ewl 显式 +/- 闭合锁会话（规则候选源）",
                    "Ewl explicit +/- closed lock sessions (rule candidates)",
                ),
                tl_text(
                    &format!(
                        "{ewl_closed_n} 段 · 起始快照 {snap} · 未闭合排除 {unc} · 边界截断排除 {bc}",
                        snap = lf.ewl_snapshot_count,
                        unc = lf.ewl_unclosed_acquire_count,
                        bc = lf.ewl_boundary_censored_count,
                    ),
                    &format!(
                        "{ewl_closed_n} closed · {snap} start snapshots · {unc} unclosed excluded · {bc} boundary-censored",
                        snap = lf.ewl_snapshot_count,
                        unc = lf.ewl_unclosed_acquire_count,
                        bc = lf.ewl_boundary_censored_count,
                    ),
                ),
                tl_text(
                    &format!(
                        "按事件时刻解析的 uid+锁名配对（非 pool_idx）；裸 Ewl= 是起点未知的活动快照，不当时刻 acquire。流一致性：{ewl_state_zh}"
                    ),
                    &format!(
                        "Paired by uid+lock name resolved at event time (not pool_idx). Bare Ewl= is an active snapshot with unknown start, not an acquire. Stream state: {ewl_state_en}"
                    ),
                ),
            ),
            (
                tl_text(
                    "checkin Σ app.wakelock.partial_time_msec（分摊口径）",
                    "checkin Σ app.wakelock.partial_time_msec (apportioned)",
                ),
                tl_text(&apportioned_text, &apportioned_text),
                tl_text(
                    "pooled/apportioned 分摊总时长（对应 Userspace Wakelock Time 口径），since-reset 累计，不等于实际独占墙钟时长。",
                    "Pooled/apportioned total time (the Userspace Wakelock Time metric), cumulative since reset, not actual exclusive wall-clock hold time.",
                ),
            ),
            (
                tl_text(
                    "checkin Σ 可信 app.wakelock.partial_total_duration_msec（非分摊口径）",
                    "checkin Σ valid app.wakelock.partial_total_duration_msec (actual non-pooled)",
                ),
                tl_text(&actual_total_text, &actual_total_text),
                tl_text(
                    "仅累计 >0 且 ≥ partial_max_duration_msec 的可信非分摊行（0/-1 常为未跟踪占位）；与非分摊单次最长 partial_max_duration_msec 配套解读。",
                    "Sums only plausible actual-total rows (>0 and >= partial_max_duration_msec); 0/-1 are often untracked placeholders. Read together with non-pooled partial_max_duration_msec.",
                ),
            ),
        ];
        for (src, val, note) in ssot_rows {
            h.push_str(&format!(
                "<tr><td>{src}</td><td>{val}</td><td>{note}</td></tr>"
            ));
        }
        h.push_str(&format!(
            "</tbody></table></div><p class=\"pv2-note\" id=\"pv2-tl-lock-rule-status\">{}</p></div>",
            tl_text(
                &format!("B2 锁区间规则当前输出状态（跳过原因码）：{rule_status}。长锁权威依据为 checkin Userspace Wakelocks 表 / app.wakelock.partial_max_duration_msec，而非未对账的 history 区间重建。"),
                &format!("B2 lock rule status (skip reason codes): {rule_status}. Authoritative long-lock evidence is the checkin Userspace Wakelocks table / app.wakelock.partial_max_duration_msec, not unreconciled history interval reconstruction.")
            )
        ));
    }

    let definitions = [
        (
            "Screen",
            "S",
            "亮屏状态 true/false；与亮度档位独立记录。",
            "Screen on/off state; recorded independently from brightness.",
        ),
        (
            "Brightness",
            "Sb",
            "0–4 档位：dark / dim / medium / light / bright；不是百分比。",
            "Buckets 0–4: dark / dim / medium / light / bright; not a percentage.",
        ),
        (
            "Doze",
            "di",
            "off=未启用，light=浅度休眠，full=深度休眠（AOSP DEVICE_IDLE_MODE_DEEP），???=未知。",
            "off=inactive, light=light idle, full=deep idle (AOSP DEVICE_IDLE_MODE_DEEP), ???=unknown.",
        ),
        (
            "Battery Level",
            "Bl",
            "剩余电量百分比（%）。",
            "Remaining battery level in percent (%).",
        ),
        (
            "Temperature",
            "Bt",
            "原始单位为 0.1°C；显示值为原值 ÷10，例如 350=35.0°C。",
            "Raw unit is 0.1°C; display divides by 10, e.g. 350=35.0°C.",
        ),
        (
            "Voltage",
            "Bv",
            "原始与泳道单位均为 mV；1000 mV=1 V。",
            "Raw and lane values are mV; 1000 mV=1 V.",
        ),
        (
            "Coulomb charge",
            "Bcc",
            "库仑计剩余电量读数，单位 mAh，不是本区间耗电量。",
            "Coulomb-counter remaining-charge reading in mAh, not energy consumed during an interval.",
        ),
        (
            "Plug / Plugged",
            "Bp / BP",
            "Bp：n/a/u/w=无/交流/USB/无线；BP：是否外接供电。",
            "Bp: n/a/u/w=none/AC/USB/wireless; BP: external-power connected or not.",
        ),
        (
            "Charging status / Charging on",
            "Bs / ch",
            "Bs：?=未知、n=未充电、d=放电、c=充电、f=已满；ch 为充电开关状态。",
            "Bs: ?=unknown, n=not charging, d=discharging, c=charging, f=full; ch is the charging state flag.",
        ),
        (
            "Mobile / Wifi signal strength",
            "Pss / Wss",
            "0–4 等级：none / poor / moderate / good / great；不是 dBm，0=none 不是数值缺失。",
            "Levels 0–4: none / poor / moderate / good / great; not dBm, and 0=none is not missing data.",
        ),
        (
            "Mobile network type",
            "Pcn",
            "移动网络类型文本（如 nr、oos、lte），不是信号强度。",
            "Mobile network type text (e.g. nr, oos, lte), not signal strength.",
        ),
        (
            "Network connectivity",
            "Ecn",
            "网络接口类型及连接状态（如 TYPE_WIFI / CONNECTED）。",
            "Network interface type and connection state (e.g. TYPE_WIFI / CONNECTED).",
        ),
        (
            "Wifi supplicant",
            "Wsp",
            "Wi-Fi 协商状态机，如 compl=COMPLETED、ascing=ASSOCIATING。",
            "Wi-Fi supplicant state machine, e.g. compl=COMPLETED, ascing=ASSOCIATING.",
        ),
        (
            "CPU running",
            "r",
            "CPU 处于运行状态的覆盖区间；色块不是时长数值。",
            "Coverage intervals while the CPU is running; bars are not numeric durations.",
        ),
        (
            "Wakelock global flag (w)",
            "w",
            "系统全局 partial wakelock 嵌套计数 >0 布尔位；分段上的 tag 是观察标签而非独占持锁区间，裸 w= 不是新 acquire。",
            "Global partial-wakelock nesting>0 boolean flag; lane tag is an observation label, not an exclusive per-lock hold interval, and bare w= is not a new acquire.",
        ),
        (
            "Wakelock_in (Ewl) / Job / Sync / Top app",
            "Ewl / Ejb / Esy / Etp",
            "Ewl 为事件追踪器（裸值为起始快照，+/- 仅 mRecordAllHistory 开启时有）；Job/Sync/Top 为按名称或 UID 活动区间；标签非数值。",
            "Ewl is an event tracker (bare values are start snapshots; +/- only when mRecordAllHistory is enabled); Job/Sync/Top are named/UID activity intervals; labels are not numeric.",
        ),
        (
            "GPS / Sensor / Audio / Camera / Video",
            "g / s / a / ca / v",
            "布尔活动状态；仅 On 区间着色，空白为 Off 或无覆盖。",
            "Boolean activity states; On intervals are colored, blank means Off or no coverage.",
        ),
        (
            "Health",
            "Bh",
            "电池健康枚举：g=good、h=overheat、d=dead、v=over-voltage、c=cold、f=failure、?=unknown。",
            "Battery health enum: g=good, h=overheat, d=dead, v=over-voltage, c=cold, f=failure, ?=unknown.",
        ),
    ];
    h.push_str(&format!(
        "<details class=\"pv2-details\"><summary>{}</summary><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\" id=\"pv2-tl-metric-definitions\"><thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
        tl_text("查看全部常用 matrix 指标定义", "View common matrix metric definitions"),
        tl_text("指标", "Metric"),
        tl_text("原始字段", "Raw field"),
        tl_text("含义与量纲", "Meaning and units")
    ));
    for (metric, raw, zh, en) in definitions {
        h.push_str(&format!(
            "<tr><td>{}</td><td><code>{}</code></td><td>{}</td></tr>",
            esc(metric),
            esc(raw),
            tl_text(zh, en)
        ));
    }
    h.push_str("</tbody></table></div></details></div></div>\n");
    h
}

fn explain_card(what: &str, who: &str, power_use: &str, note: &str) -> String {
    let row = |k: &str, v: &str| {
        format!(
            "<p class=\"pv2-explain-row\"><span class=\"pv2-explain-k\">{}：</span>{}</p>",
            esc(k),
            esc(v)
        )
    };
    let body = format!(
        "<div class=\"pv2-explain\">{}{}{}{}</div>",
        row("这是什么", what),
        row("谁需要看", who),
        row("对耗电分析的作用", power_use),
        row("口径与当前数据说明", note)
    );
    help_block("? 概念与口径说明（点击展开）", &body)
}

/// 内联条形（与数值放在同一单元格/行内，替代分离的大条形图与重复排名表）。
fn inline_bar_html(pct: f64, color: &str) -> String {
    let w = pct.clamp(0.0, 100.0);
    format!(
        "<div class=\"pv2-bar-outer\" style=\"margin-top:3px\"><div class=\"pv2-bar-inner\" style=\"width:{w:.1}%;background:{color}\"></div></div>"
    )
}

fn mod_nav(items: &[(String, String)]) -> String {
    if items.len() < 2 {
        return String::new();
    }
    let mut s = String::from(
        "<div class=\"pv2-mod-nav\" style=\"padding:4px 8px;margin:0 0 6px\"><span class=\"pv2-mod-nav-label\">本页模块跳转：</span>",
    );
    for (id, label) in items {
        s.push_str(&format!(
            "<button type=\"button\" class=\"pv2-btn\" data-v2-scroll=\"{}\">{}</button>",
            esc(id),
            esc(label)
        ));
    }
    s.push_str("</div>");
    s
}

fn job_mod_nav(c: &PanelsCtx<'_>) -> String {
    let mut v: Vec<(String, &str)> = Vec::new();
    if c.job_pairs.is_some() {
        v.push(("pv2-mod-job-pairs".to_string(), "任务配对 Job Pairs"));
    }
    if c.fgs.is_some() {
        v.push(("pv2-mod-fgs".to_string(), "前台服务 FGS"));
    }
    if c.jbc.is_some() {
        v.push(("pv2-mod-jbc".to_string(), "任务完成原因诊断 JBC"));
    }
    let labels: Vec<(String, String)> = v
        .into_iter()
        .enumerate()
        .map(|(i, (id, name))| (id, format!("{} · {}", i + 1, name)))
        .collect();
    mod_nav(&labels)
}

fn lock_mod_nav(c: &PanelsCtx<'_>) -> String {
    let mut v = Vec::new();
    if c.awl.is_some() {
        v.push(("pv2-mod-awl".to_string(), "聚合唤醒锁 AWL".to_string()));
    }
    if c.wmct.is_some() {
        v.push(("pv2-mod-wmct".to_string(), "WiFi 组播锁 WMCT".to_string()));
    }
    let labels: Vec<(String, String)> = v
        .into_iter()
        .enumerate()
        .map(|(i, (id, name))| (id, format!("{} · {}", i + 1, name)))
        .collect();
    mod_nav(&labels)
}

fn find_mod_nav(c: &PanelsCtx<'_>) -> String {
    let mut v = Vec::new();
    if c.history_findings.is_some() {
        v.push((
            "pv2-mod-b2".to_string(),
            "历史时序规则信号（B2 History）".to_string(),
        ));
    }
    v.push((
        "pv2-mod-findings".to_string(),
        "聚合记录规则信号（Findings）".to_string(),
    ));
    let labels: Vec<(String, String)> = v
        .into_iter()
        .enumerate()
        .map(|(i, (id, name))| (id, format!("{} · {}", i + 1, name)))
        .collect();
    mod_nav(&labels)
}

fn cpu_mod_nav(c: &PanelsCtx<'_>) -> String {
    let mut v = Vec::new();
    if c.ctf.is_some() {
        v.push((
            "pv2-mod-ctf".to_string(),
            "应用频率驻留时间 CTF".to_string(),
        ));
    }
    if c.gcf.is_some() {
        v.push(("pv2-mod-gcf".to_string(), "支持的频率档位 GCF".to_string()));
    }
    let labels: Vec<(String, String)> = v
        .into_iter()
        .enumerate()
        .map(|(i, (id, name))| (id, format!("{} · {}", i + 1, name)))
        .collect();
    mod_nav(&labels)
}

fn cap_mod_nav(c: &PanelsCtx<'_>) -> String {
    let mut v = Vec::new();
    v.push((
        "pv2-mod-cap".to_string(),
        "解析能力矩阵 Capabilities".to_string(),
    ));
    if c.series_meta.series.is_empty() {
        return String::new();
    }
    v.push((
        "pv2-mod-series".to_string(),
        "序列来源性质 Series".to_string(),
    ));
    let labels: Vec<(String, String)> = v
        .into_iter()
        .enumerate()
        .map(|(i, (id, name))| (id, format!("{} · {}", i + 1, name)))
        .collect();
    mod_nav(&labels)
}

fn fmt_us_ms(tf: &TimeFormatter, ts_us: i64) -> String {
    let ms_part = ts_us.rem_euclid(1_000_000) / 1000;
    format!("{}.{ms_part:03}", tf.format_short_sec(ts_us))
}

/// 统计窗口起止：聚合投影 time = bt.start_clock_time（众数取值），末端取记录中最大 wall_clock（抓取时刻）。
fn stat_window_us(c: &PanelsCtx<'_>) -> Option<(i64, i64)> {
    use bh_domain::time::Clock;
    let mut counts: BTreeMap<i64, usize> = BTreeMap::new();
    let mut max_wall: Option<i64> = None;
    for r in c.records {
        if let Some(tp) = r.time {
            if tp.clock == Clock::WallClock {
                *counts.entry(tp.value_us).or_insert(0) += 1;
                max_wall = Some(max_wall.map_or(tp.value_us, |m| m.max(tp.value_us)));
            }
        }
    }
    if counts.is_empty() {
        return None;
    }
    let mut start_best: Option<(i64, usize)> = None;
    for (t, n) in &counts {
        match start_best {
            None => start_best = Some((*t, *n)),
            Some((bt, bn)) if *n > bn || (*n == bn && *t < bt) => start_best = Some((*t, *n)),
            _ => {}
        }
    }
    let start = start_best.map(|x| x.0)?;
    let end = max_wall.map_or(start, |m| m.max(start));
    Some((start, end))
}

fn stat_window_text(c: &PanelsCtx<'_>, tf: &TimeFormatter) -> String {
    match stat_window_us(c) {
        Some((s, e)) if e > s => format!(
            "{} → {}（跨度 {}）",
            fmt_us_ms(tf, s),
            fmt_us_ms(tf, e),
            format_duration_us(e - s)
        ),
        Some((s, _)) => format!("{}（起点锚点）", fmt_us_ms(tf, s)),
        None => "未提供单一墙上时钟窗口".to_string(),
    }
}

// ---------------------------------------------------------------------------
// 经典 BH 汇总表（UI-8：一级 Summary 复用 Timeline 经典面板同源 BhReportData）
// ---------------------------------------------------------------------------

/// 渲染单张经典 BhTable：原生 table + pv2 样式，全部单元格 escape，内部不带 id。
fn classic_bh_table_html(t: &crate::bh_report_model::BhTable, annotate: bool) -> String {
    let mut h = String::from("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr>");
    for hd in &t.headers {
        h.push_str(&format!("<th>{}</th>", esc(hd)));
    }
    h.push_str("</tr></thead><tbody>");
    for r in &t.rows {
        h.push_str("<tr>");
        for (i, cell) in r.cells.iter().enumerate() {
            let text = if annotate && i == 0 {
                classic_bh_metric_label(cell)
            } else {
                cell.clone()
            };
            h.push_str(&format!("<td>{}</td>", esc(&text)));
        }
        h.push_str("</tr>");
    }
    h.push_str("</tbody></table></div>");
    h
}

/// UI-5：易误读行 label 在本渲染层补口径（不改上游冻结数据源 bh_system_stats）。
fn classic_bh_metric_label(label: &str) -> String {
    match label {
        "Screen Off Uptime" => {
            "Screen Off Uptime（灭屏期间 CPU 清醒时长，非灭屏总时长）".to_string()
        }
        _ => label.to_string(),
    }
}

fn classic_bh_section_rows(sec: &crate::bh_report_model::BhSection) -> usize {
    sec.tables.iter().map(|t| t.rows.len()).sum()
}

fn classic_bh_tables_html(sec: &crate::bh_report_model::BhSection, annotate: bool) -> String {
    let mut h = String::new();
    for t in &sec.tables {
        if t.rows.is_empty() {
            continue;
        }
        h.push_str(&classic_bh_table_html(t, annotate));
    }
    for b in &sec.blocks {
        if !b.heading.is_empty() {
            h.push_str(&format!("<h4>{}</h4>", esc(&b.heading)));
        }
        if let Some(t) = &b.table {
            if !t.rows.is_empty() {
                h.push_str(&classic_bh_table_html(t, annotate));
            }
        }
        if !b.text.is_empty() {
            h.push_str(&format!("<p class=\"pv2-note\">{}</p>", esc(&b.text)));
        }
    }
    if h.is_empty() {
        h.push_str("<p class=\"pv2-note\">该分节无数据行（不伪造空表）。</p>");
    }
    h
}

fn classic_bh_app_stats_html(app: &crate::bh_report_model::BhAppData) -> String {
    let opts: Vec<&crate::bh_report_model::BhSortOption> = app
        .sort_options
        .iter()
        .filter(|o| o.value != "name")
        .collect();
    let mut h = format!(
        "<details class=\"pv2-details\"><summary>App Stats 按 App 指标总表（{} 个应用 × {} 项指标，点击展开；列多可横向滚动，不截断指标）</summary>",
        app.apps.len(),
        opts.len()
    );
    if app.apps.is_empty() || opts.is_empty() {
        h.push_str("<p class=\"pv2-note\">无 App Stats 数据行。</p></details>");
        return h;
    }
    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>应用</th><th>uid</th>");
    for o in &opts {
        h.push_str(&format!("<th>{}</th>", esc(&o.label)));
    }
    h.push_str("</tr></thead><tbody>");
    for a in &app.apps {
        h.push_str(&format!("<tr><td>{}</td><td>{}</td>", esc(&a.name), a.uid));
        for o in &opts {
            let cell = match a.sort_vals.get(&o.value) {
                Some(v) if v.is_finite() => match o.data_type.as_str() {
                    "duration" => crate::bh_report_model::bh_js_format_duration(*v),
                    "percentage" => format!("{:.2}%", v),
                    _ if v.fract() == 0.0 => format!("{}", *v as i64),
                    _ => format!("{:.2}", v),
                },
                _ => "—".to_string(),
            };
            h.push_str(&format!("<td>{}</td>", esc(&cell)));
        }
        h.push_str("</tr>");
    }
    h.push_str("</tbody></table></div></details>");
    h
}

fn classic_bh_history_html(history: &crate::bh_report_model::BhHistoryData) -> String {
    if history.summaries.is_empty() {
        return String::new();
    }
    let mut h = format!(
        "<details class=\"pv2-details\"><summary>Battery History 分段汇总（{} 段，点击展开）</summary>",
        history.count
    );
    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>段号</th><th>窗口起点 → 终点</th><th>时长</th><th>掉电（%）</th><th>掉电率</th></tr></thead><tbody>");
    for s in &history.summaries {
        let o = &s.overview;
        h.push_str(&format!(
            "<tr><td>{}</td><td>{} → {}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            o.index,
            esc(&o.start_text),
            esc(&o.end_text),
            esc(&o.duration_text),
            o.level_drop,
            esc(&o.rate_text)
        ));
    }
    h.push_str("</tbody></table></div>");
    for s in &history.summaries {
        if s.sections.is_empty() {
            continue;
        }
        h.push_str(&format!(
            "<details class=\"pv2-details\"><summary>第 {} 段分明细（{} 个分节）</summary>",
            s.index,
            s.sections.len()
        ));
        for sec in &s.sections {
            if classic_bh_section_rows(sec) == 0 && sec.blocks.is_empty() {
                continue;
            }
            h.push_str(&format!("<h4>{}</h4>", esc(&sec.title)));
            h.push_str(&classic_bh_tables_html(sec, false));
        }
        h.push_str("</details>");
    }
    h.push_str("</details>");
    h
}

fn classic_bh_summary_block(c: &PanelsCtx<'_>) -> String {
    let mut h = String::from(
        "<div class=\"pv2-card\" id=\"pv2-classic-bh-summary\"><h3 style=\"margin-top:0\">经典 BH 汇总表（System Stats / App Stats · 同源 canonical）</h3>",
    );
    let Some(data) = c.timeline_view.and_then(|t| t.bh_report_data.as_ref()) else {
        h.push_str("<p class=\"pv2-note\">未加载经典 BH 汇总数据源（无 history/Timeline 输入）；不拼装备用裸 JSON 表。</p></div>");
        return h;
    };
    h.push_str("<p class=\"pv2-note\">与 Timeline 底部经典面板同源（BhReportData，零重复解析原始文本）；核心 Aggregated Checkin Stats 默认展开，其余分节、Battery History 与 App Stats 默认折叠。</p>");
    let mut core_shown = false;
    for sec in &data.system.sections {
        let rows = classic_bh_section_rows(sec);
        if sec.kind == crate::bh_report_model::BhSectionKind::Summary {
            core_shown = true;
            h.push_str(&format!("<h4>{}（{} 行）</h4>", esc(&sec.title), rows));
            h.push_str(&classic_bh_tables_html(sec, true));
            // UI-5 补充行：灭屏总时长（canonical battery.time.screen_off_realtime_msec，经 power_facts 同源）。
            if let Some(v) = c.power_facts.screen_off_realtime_msec {
                if v.is_finite() && v >= 0.0 {
                    h.push_str(&format!(
                        "<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>补充口径行（非经典原表）</th><th>时长</th></tr></thead><tbody><tr><td>灭屏总时长（battery.time.screen_off_realtime_msec）</td><td>{}</td></tr></tbody></table></div>",
                        esc(&format_duration_ms(v as i64))
                    ));
                }
            }
            h.push_str(concat!(
                "<p class=\"pv2-note\">口径注记：",
                "① Screen On/Off Discharge Rate 以 checkin 整数百分比 ÷ 对应亮/灭屏时长，短窗口受整数舍入影响大（亮屏极短时 0% 即显示 0.00%/hr）；上方「亮屏 / 灭屏实测放电速率」按库仑计 mAh 折算，口径与统计窗口不同，两者不可直接互推。",
                "② App Wakeup Alarms 汇总自各应用 checkin apk.wakeups 字段；按闹钟名明细（App Wakeup Alarms 分节）另含 *job.deadline* 等 JobScheduler 到期闹钟，两口径合计可能不一致。",
                "③ Device Idle Mode Enabled Time 读 misc.device_idle_mode_enabled_time_msec，部分 ROM 该字段恒 0；Device Idling Time 读 device_idling_time_msec（Idling 汇总）；前者为 0 不代表未进入 Doze，Doze 时长以 Idling 行为准。",
                "</p>"
            ));
        } else if sec.id == "sorted-apps-section" {
            // App Stats 总表在下方由 BhAppData 同源渲染，避免双套表。
            continue;
        } else {
            h.push_str(&format!(
                "<details class=\"pv2-details\"><summary>{}（{} 行，点击展开）</summary>",
                esc(&sec.title),
                rows
            ));
            h.push_str(&classic_bh_tables_html(sec, false));
            h.push_str("</details>");
        }
    }
    if !core_shown {
        h.push_str("<p class=\"pv2-note\">数据源中无核心 Summary 分节（不伪造空表）。</p>");
    }
    h.push_str(&classic_bh_history_html(&data.history));
    h.push_str(&classic_bh_app_stats_html(&data.app));
    if !data.notes.is_empty() {
        h.push_str("<p class=\"pv2-note\">数据源注记：");
        for n in &data.notes {
            h.push_str(&format!("<br>· {}", esc(n)));
        }
        h.push_str("</p>");
    }
    h.push_str("</div>");
    h
}

/// UI-1：Summary 首屏电池状态摘要卡（缺失数据一律 N/A 并注明原因，绝不填 0）。
/// 数据全部来自已解析 view/canonical（原则1 SSOT）：厂商 sidecar 读数经
/// `summary_battery_status`，实测掉电/速率经 `power_facts`，学习容量回退经 canonical。
fn summary_battery_status_card(c: &PanelsCtx<'_>) -> String {
    let bs = &c.power.summary_battery_status;
    let facts = &c.power_facts;
    let mut h = String::from(
        "<div class=\"pv2-card\" id=\"pv2-battery-status\"><h3 style=\"margin-top:0\">电池状态摘要（窗口读数与健康）</h3>",
    );
    h.push_str("<p class=\"pv2-note\">读数来自已解析厂商 sidecar（vendor_reported，未独立校准）与 canonical 库仑计；缺失项显式 N/A 并注明原因，不补假 0。电流符号约定：放电正/充电负。</p>");
    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>项目</th><th>读数</th><th>口径与来源</th></tr></thead><tbody>");
    let mut row = |label: &str, value: String, note: String| {
        h.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(label),
            esc(&value),
            esc(&note)
        ));
    };
    // 窗口首/末 SOC。
    let soc_val = match (bs.soc_first_pct, bs.soc_last_pct) {
        (Some(f), Some(l)) => format!("{} → {}", format_percent(f), format_percent(l)),
        _ => "N/A".to_string(),
    };
    let soc_note = bs
        .soc_source
        .clone()
        .unwrap_or_else(|| "N/A（未获取厂商 SOC 序列或 history Bl）".to_string());
    row("窗口首/末 SOC（%）", soc_val, soc_note);
    // 实测掉电 mAh（库仑计口径）。
    let drain_val = facts
        .discharge_total_mah
        .filter(|v| v.is_finite())
        .map(format_mah)
        .unwrap_or_else(|| "N/A".to_string());
    let drain_note = if facts.discharge_total_mah.is_some() {
        "Measured 库仑计（battery.discharge total_mah，since-charged 窗口）".to_string()
    } else {
        "N/A（未获取 battery.discharge 实测掉电）".to_string()
    };
    row("实测掉电（mAh）", drain_val, drain_note);
    // 灭屏/亮屏掉电速率（mAh/h 优先，并列 %/h）。
    let rate_txt = |mah: Option<f64>, pct: Option<f64>| -> String {
        match (mah, pct) {
            (Some(m), Some(p)) => format!("{:.2} mAh/h（{:.2} %/h）", m, p),
            (Some(m), None) => format!("{:.2} mAh/h", m),
            (None, Some(p)) => format!("{:.2} %/h", p),
            _ => "N/A".to_string(),
        }
    };
    row(
        "灭屏掉电速率",
        rate_txt(
            facts.screen_off_drain_rate_mah_per_hour,
            facts.screen_off_drain_rate_pct_per_hour,
        ),
        "mAh/h 库仑计口径；%/h 按电池容量换算（since-charged 窗口）".to_string(),
    );
    row(
        "亮屏掉电速率",
        rate_txt(
            facts.screen_on_drain_rate_mah_per_hour,
            facts.screen_on_drain_rate_pct_per_hour,
        ),
        "mAh/h 库仑计口径；%/h 按电池容量换算（since-charged 窗口）".to_string(),
    );
    // 温度/电压/电流/插拔（厂商末值）。
    let temp_val = bs
        .temp_c
        .map(|v| format!("{} °C", format_grouped_dec(v, 1, 1)))
        .unwrap_or_else(|| "N/A".to_string());
    row(
        "电池温度（°C）",
        temp_val,
        bs.temp_c
            .map(|_| "厂商温度序列末值（deci-°C 经公共换算）".to_string())
            .unwrap_or_else(|| "N/A（未获取厂商温度序列）".to_string()),
    );
    let volt_val = bs
        .volt_mv
        .map(|v| format!("{} mV", format_grouped_dec(v, 0, 0)))
        .unwrap_or_else(|| "N/A".to_string());
    row(
        "电池电压（mV）",
        volt_val,
        bs.volt_mv
            .map(|_| "厂商电压序列末值".to_string())
            .unwrap_or_else(|| "N/A（未获取厂商电压序列）".to_string()),
    );
    let curr_val = bs
        .curr_ma
        .map(|v| format!("{} mA", format_grouped_dec(v, 1, 0)))
        .unwrap_or_else(|| "N/A".to_string());
    row(
        "电池电流末值（mA）",
        curr_val,
        bs.curr_ma
            .map(|_| "厂商电流序列末值（放电正/充电负）".to_string())
            .unwrap_or_else(|| "N/A（未获取厂商电流序列）".to_string()),
    );
    row(
        "插拔/充电状态",
        bs.plug_text.clone().unwrap_or_else(|| "N/A".to_string()),
        bs.plug_text
            .as_ref()
            .map(|_| "厂商状态序列末值（经公共枚举换算）".to_string())
            .unwrap_or_else(|| "N/A（未获取厂商插拔状态序列）".to_string()),
    );
    // SOH。
    let soh_val = bs
        .soh_pct
        .map(format_percent)
        .unwrap_or_else(|| "N/A".to_string());
    row(
        "电池健康度 SOH（%）",
        soh_val,
        bs.soh_pct
            .map(|_| "厂商 SOH 序列末值（vendor_reported）".to_string())
            .unwrap_or_else(|| "N/A（未获取厂商 SOH 序列）".to_string()),
    );
    // BMS 满充容量（厂商优先，回退 learned）。
    let fcc_val = bs
        .fcc_mah
        .map(format_mah)
        .unwrap_or_else(|| "N/A".to_string());
    let fcc_note = if bs.fcc_mah.is_none() {
        "N/A（厂商 BMS 满充与模型学习容量均缺失）".to_string()
    } else if bs.fcc_vendor {
        "来源：厂商 CSV / nature=vendor_reported（BMS 满充序列中位数）".to_string()
    } else {
        "来源：模型学习容量 learned（非厂商 BMS 直读；canonical battery.time）".to_string()
    };
    row("BMS 满充容量（mAh）", fcc_val, fcc_note);
    h.push_str("</tbody></table></div>");
    if let Some(vid) = &bs.vendor_id {
        h.push_str(&format!(
            "<p class=\"pv2-note\">厂商来源：{}（vendor_reported，未独立校准）。</p>",
            esc(vid)
        ));
    }
    h.push_str("</div>");
    h
}

/// N-4：Summary 首屏模型覆盖率提示（同源函数；仅 underestimated=true 输出告警框）。
fn model_coverage_summary_html(c: &PanelsCtx<'_>) -> String {
    let Some(cov) = c.power.model_coverage.as_ref() else {
        return String::new();
    };
    if let Some(warn) = crate::power_insights::model_coverage_warning_html(cov) {
        // warn 已是 escape 后的 <div class="model-coverage-warning">…</div>；包进 pv2 容器。
        return format!(
            "<div class=\"pv2-card pv2-model-cov-warn\" id=\"pv2-sum-model-cov\">{warn}</div>"
        );
    }
    format!(
        "<p class=\"pv2-note\" id=\"pv2-sum-model-cov\">{}</p>",
        esc(&cov.notice_zh)
    )
}

/// UI-1：厂商长周期电流与 SOC 覆盖图（全周期，独占整行宽）。无厂商序列时诚实 N/A，
/// 不拿 checkin 短窗冒充长周期厂商图。数据来自已解析 `summary_vendor_long_series`。
fn summary_vendor_long_coverage_card(c: &PanelsCtx<'_>) -> String {
    let p = c.power;
    let tf = tf_of(c);
    let series = &p.summary_vendor_long_series;
    let mut h = String::from(
        "<div class=\"pv2-card\" id=\"pv2-vendor-long-coverage\" style=\"grid-column:1 / -1\"><h3 style=\"margin-top:0\">厂商长周期电流与 SOC 覆盖图（全周期）</h3>",
    );
    if series.is_empty() {
        h.push_str("<p class=\"pv2-note\">N/A（未获取厂商长周期序列）——本卡不拿 checkin 短窗冒充长周期厂商图。</p></div>");
        return h;
    }
    let all_first = series
        .iter()
        .filter_map(|s| s.points.first().map(|pt| pt.0))
        .min();
    let all_last = series
        .iter()
        .filter_map(|s| s.points.last().map(|pt| pt.0))
        .max();
    if let (Some(a), Some(b)) = (all_first, all_last) {
        let days = (b - a) as f64 / 86_400_000_000.0;
        let total_pts: usize = series.iter().map(|s| s.points.len()).sum();
        let gap_n: usize = series.iter().map(|s| s.gaps.len()).sum();
        let gap_note = if gap_n > 0 {
            format!("；含 {gap_n} 段声明空窗（图中灰底标注，不插值）")
        } else {
            String::new()
        };
        h.push_str(&format!(
            "<p class=\"pv2-note\">厂商序列实际首末：{} → {} · 覆盖约 {:.1} 天 · 合计 {} 个样本{gap_note}。nature=vendor_reported（未独立校准）。</p>",
            esc(&tf.format_short(a)),
            esc(&tf.format_short(b)),
            days,
            format_int_grouped(total_pts as i64),
        ));
    }
    for (i, s) in series.iter().enumerate() {
        if s.points.len() < 2 {
            h.push_str(&format!(
                "<p class=\"pv2-note\">{}：样本不足 2 点，不绘制曲线（N/A）。</p>",
                esc(&s.label)
            ));
            continue;
        }
        let gaps: Vec<GapSpan> = s
            .gaps
            .iter()
            .map(|(f, t, r)| GapSpan {
                from_us: *f,
                to_us: *t,
                reason: r.clone(),
            })
            .collect();
        let is_soc = s.unit_label == "%";
        let color = if is_soc { "#2f81f7" } else { "#0d9488" };
        let ls = vec![LineSeries {
            label: s.label.clone(),
            points: s.points.clone(),
            color: color.to_string(),
            dashed: false,
        }];
        let opts = LineChartOpts {
            min_y_floor: if is_soc { Some(0.0) } else { None },
            min_pixel_width: Some(960),
            large_font: true,
        };
        let svg = line_chart_svg_opts(
            &format!("pv2-vlong-{i}"),
            &format!("厂商长周期 · {}", s.label),
            &s.unit_label,
            &ls,
            s.points[0].0,
            s.points[s.points.len() - 1].0,
            &gaps,
            &[],
            &tf,
            1100,
            220,
            &opts,
        );
        h.push_str(&format!(
            "<div style=\"overflow-x:auto\">{svg}</div><p class=\"pv2-note\">{} · {} 个样本 · 首末 {} → {}。</p>",
            esc(&s.label),
            format_int_grouped(s.points.len() as i64),
            esc(&tf.format_short(s.points[0].0)),
            esc(&tf.format_short(s.points[s.points.len() - 1].0)),
        ));
    }
    h.push_str("</div>");
    h
}

/// UI-2：电池电流曲线交互控制 JS（纯函数＋DOM 接线）。
/// 纯函数（filterRange/lastDischargeWindow/envelope/dischargeYRange/buildSvg）经
/// `globalThis.BhCurrentCurve` 与 `module.exports` 暴露，供 Node `vm`/require 行为测试；
/// 无 document 时仅暴露纯函数不接线（CSP `script-src 'unsafe-inline'` 允许内联）。
const CURRENT_CURVE_JS: &str = r##"
(function () {
  "use strict";
  var HOUR_US = 3600000000, DAY_US = 86400000000;
  function maxT(points) { var m = -Infinity; for (var i = 0; i < points.length; i++) if (points[i][0] > m) m = points[i][0]; return m; }
  function lastDischargeWindow(points) {
    var last = -1;
    for (var i = points.length - 1; i >= 0; i--) { if (points[i][1] > 0) { last = i; break; } }
    if (last < 0) return null;
    var a = last, b = last;
    while (a > 0 && points[a - 1][1] > 0) a--;
    while (b < points.length - 1 && points[b + 1][1] > 0) b++;
    return { from: points[a][0], to: points[b][0] };
  }
  function filterRange(points, range, nowUs) {
    if (!points.length) return [];
    var now = (typeof nowUs === "number") ? nowUs : maxT(points);
    if (range === "1h") { var c1 = now - HOUR_US; return points.filter(function (p) { return p[0] >= c1; }); }
    if (range === "24h") { var c24 = now - DAY_US; return points.filter(function (p) { return p[0] >= c24; }); }
    if (range === "discharge") {
      var w = lastDischargeWindow(points);
      if (!w) return points.slice();
      return points.filter(function (p) { return p[0] >= w.from && p[0] <= w.to; });
    }
    return points.slice();
  }
  function envelope(points, buckets) {
    var raw = points.length;
    if (raw <= buckets * 2 || buckets < 1) return { points: points.slice(), rawCount: raw, renderedCount: raw };
    var t0 = points[0][0], t1 = points[raw - 1][0];
    if (t1 <= t0) return { points: points.slice(), rawCount: raw, renderedCount: raw };
    var mins = new Array(buckets), maxs = new Array(buckets);
    for (var i = 0; i < raw; i++) {
      var bi = Math.floor((points[i][0] - t0) / (t1 - t0) * buckets);
      if (bi >= buckets) bi = buckets - 1; if (bi < 0) bi = 0;
      var p = points[i];
      if (!mins[bi] || p[1] < mins[bi][1]) mins[bi] = p;
      if (!maxs[bi] || p[1] > maxs[bi][1]) maxs[bi] = p;
    }
    var out = [];
    for (var b = 0; b < buckets; b++) {
      var lo = mins[b], hi = maxs[b];
      if (!lo) continue;
      if (lo === hi || lo[0] === hi[0]) { out.push(lo); }
      else if (lo[0] <= hi[0]) { out.push(lo); out.push(hi); }
      else { out.push(hi); out.push(lo); }
    }
    out.sort(function (a, b) { return a[0] - b[0]; });
    return { points: out, rawCount: raw, renderedCount: out.length };
  }
  function percentile(sorted, q) {
    if (!sorted.length) return 0;
    var idx = (sorted.length - 1) * q;
    var lo = Math.floor(idx), hi = Math.ceil(idx);
    if (lo === hi) return sorted[lo];
    return sorted[lo] + (sorted[hi] - sorted[lo]) * (idx - lo);
  }
  function dischargeYRange(points, zoomOn) {
    if (!points.length) return { min: 0, max: 1, zoom: !!zoomOn, clipped: 0 };
    var allMin = Infinity, allMax = -Infinity;
    var dis = [];
    for (var i = 0; i < points.length; i++) {
      var v = points[i][1];
      if (v < allMin) allMin = v; if (v > allMax) allMax = v;
      if (v > 0) dis.push(v);
    }
    if (!zoomOn || !dis.length) {
      var pad = (allMax - allMin) * 0.05 || 1;
      return { min: allMin - pad, max: allMax + pad, zoom: false, clipped: 0 };
    }
    dis.sort(function (a, b) { return a - b; });
    var p98 = percentile(dis, 0.98);
    var ymax = p98 > 0 ? p98 : allMax;
    var clipped = 0;
    for (var j = 0; j < points.length; j++) if (points[j][1] > ymax) clipped++;
    var ymin = Math.min(0, dis[0]);
    return { min: ymin, max: ymax, zoom: true, clipped: clipped, p98: p98 };
  }
  function fmtNum(v) { return (Math.round(v * 100) / 100).toString(); }
  function buildSvg(pts, yMin, yMax, width, height) {
    var mL = 60, mR = 20, mT = 16, mB = 36;
    var pw = width - mL - mR, ph = height - mT - mB;
    var t0 = pts[0][0], t1 = pts[pts.length - 1][0];
    if (t1 <= t0) t1 = t0 + 1;
    var yr = yMax - yMin; if (yr <= 0) yr = 1;
    function X(t) { return mL + (t - t0) / (t1 - t0) * pw; }
    function Y(v) { var cv = Math.max(yMin, Math.min(yMax, v)); return mT + ph - (cv - yMin) / yr * ph; }
    var poly = pts.map(function (p) { return X(p[0]).toFixed(1) + "," + Y(p[1]).toFixed(1); }).join(" ");
    var s = '<svg viewBox="0 0 ' + width + ' ' + height + '" width="' + width + '" height="' + height + '" style="min-width:900px" role="img">';
    s += '<rect x="' + mL + '" y="' + mT + '" width="' + pw + '" height="' + ph + '" fill="#f8fafc" stroke="#e2e8f0"/>';
    for (var k = 0; k <= 4; k++) {
      var yv = yMin + (yMax - yMin) * k / 4;
      var yy = Y(yv);
      s += '<line x1="' + mL + '" y1="' + yy.toFixed(1) + '" x2="' + (mL + pw) + '" y2="' + yy.toFixed(1) + '" stroke="#eef2f6"/>';
      s += '<text x="' + (mL - 6) + '" y="' + (yy + 4).toFixed(1) + '" text-anchor="end" font-size="12" fill="#57606a">' + fmtNum(yv) + '</text>';
      var tv = t0 + (t1 - t0) * k / 4;
      var xx = X(tv);
      var hrs = (tv - t0) / HOUR_US;
      s += '<text x="' + xx.toFixed(1) + '" y="' + (mT + ph + 20) + '" text-anchor="middle" font-size="12" fill="#57606a">+' + (Math.round(hrs * 10) / 10) + 'h</text>';
    }
    s += '<polyline fill="none" stroke="#0d9488" stroke-width="1.5" points="' + poly + '"/>';
    s += '<text x="' + mL + '" y="' + (mT - 4) + '" font-size="12" fill="#57606a">mA（放电正/充电负）</text>';
    s += '</svg>';
    return s;
  }
  var api = { filterRange: filterRange, lastDischargeWindow: lastDischargeWindow, envelope: envelope, dischargeYRange: dischargeYRange, buildSvg: buildSvg, percentile: percentile };
  if (typeof globalThis !== "undefined") globalThis.BhCurrentCurve = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  if (typeof document === "undefined" || !document.getElementById) return;
  var card = document.getElementById("pv2-current-curve-card");
  if (!card) return;
  var dataEl = document.getElementById("pv2-cur-points-data");
  var points = [];
  try { points = JSON.parse(dataEl.textContent || "[]"); } catch (e) { points = []; }
  var host = document.getElementById("pv2-cur-svg-host");
  var legend = document.getElementById("pv2-cur-legend");
  var yrangeEl = document.getElementById("pv2-cur-yrange");
  var state = { range: "24h", zoom: false };
  function render() {
    if (!points.length) return;
    var filtered = filterRange(points, state.range);
    if (!filtered.length) filtered = points.slice();
    var plotW = Math.max(900, (host.clientWidth || 900));
    var buckets = Math.max(1, Math.floor(plotW / 2));
    var env = envelope(filtered, buckets);
    var yr = dischargeYRange(env.points, state.zoom);
    host.innerHTML = buildSvg(env.points, yr.min, yr.max, plotW, 300);
    var legendTxt = '图例：<span style="color:#0d9488">━</span> 电池电流（mA，放电正/充电负） · 抽稀：包络 min/max（保留瞬时尖峰） · 原始 ' + env.rawCount + ' 点 → 当前绘制 ' + env.renderedCount + ' 点';
    legend.innerHTML = legendTxt;
    var ytxt = 'Y 轴：' + fmtNum(yr.min) + ' ~ ' + fmtNum(yr.max) + ' mA';
    if (yr.zoom) { ytxt += '（放电放大中，已排除充电极值，上限取放电样本 98 分位'; if (yr.clipped > 0) ytxt += '，' + yr.clipped + ' 个尖峰截断画到边界'; ytxt += '）'; }
    yrangeEl.textContent = ytxt;
  }
  var rangeBtns = card.querySelectorAll("button[data-pv2-cur-range]");
  for (var i = 0; i < rangeBtns.length; i++) {
    rangeBtns[i].addEventListener("click", function () {
      state.range = this.getAttribute("data-pv2-cur-range");
      for (var j = 0; j < rangeBtns.length; j++) {
        if (rangeBtns[j] === this) rangeBtns[j].classList.add("pv2-on"); else rangeBtns[j].classList.remove("pv2-on");
      }
      render();
    });
  }
  var zoomBtn = document.getElementById("pv2-cur-zoom");
  if (zoomBtn) zoomBtn.addEventListener("click", function () {
    state.zoom = !state.zoom;
    if (state.zoom) zoomBtn.classList.add("pv2-on"); else zoomBtn.classList.remove("pv2-on");
    render();
  });
  var dialog = document.getElementById("pv2-cur-dialog");
  var body = document.getElementById("pv2-cur-body");
  var slot = document.getElementById("pv2-cur-dialog-slot");
  var placeholder = document.getElementById("pv2-cur-placeholder");
  var expandBtn = document.getElementById("pv2-cur-expand");
  var closeBtn = document.getElementById("pv2-cur-close");
  if (expandBtn && dialog && body && slot) expandBtn.addEventListener("click", function () {
    slot.appendChild(body);
    if (placeholder) placeholder.hidden = false;
    if (typeof dialog.showModal === "function") dialog.showModal(); else dialog.setAttribute("open", "");
    render();
  });
  function closeDialog() {
    if (body && placeholder && placeholder.parentNode) placeholder.parentNode.insertBefore(body, placeholder);
    if (placeholder) placeholder.hidden = true;
    if (typeof dialog.close === "function" && dialog.open) dialog.close(); else dialog.removeAttribute("open");
    render();
  }
  if (closeBtn) closeBtn.addEventListener("click", closeDialog);
  if (dialog) dialog.addEventListener("cancel", function (ev) { ev.preventDefault(); closeDialog(); });
  if (points.length) { render(); }
  else {
    for (var d = 0; d < rangeBtns.length; d++) rangeBtns[d].disabled = true;
    if (zoomBtn) zoomBtn.disabled = true;
    if (legend) legend.textContent = "无点序列可交互（展示预渲染静态图）；范围切换与放电放大不可用。";
  }
})();
"##;

/// UI-2：电池电流曲线独占整行交互卡（展开大图/范围切换/放电放大/包络抽稀标注）。
/// 点序列来自 `overview_current_points`（与预渲染 SVG 同源）；无点时回退静态 SVG 并诚实说明。
fn current_curve_card(c: &PanelsCtx<'_>) -> String {
    let p = c.power;
    let mut h = String::from(
        "<div class=\"pv2-card\" id=\"pv2-current-curve-card\" style=\"grid-column:1 / -1\">",
    );
    h.push_str("<div class=\"pv2-head-row\"><h3 style=\"margin:0\">电池电流曲线（mA）</h3><button type=\"button\" class=\"pv2-btn\" id=\"pv2-cur-expand\">展开大图</button></div>");
    let source = if p.overview_current_source_label.is_empty() {
        "厂商电流序列（vendor_reported）".to_string()
    } else {
        p.overview_current_source_label.clone()
    };
    h.push_str(&format!(
        "<p class=\"pv2-note\">{} · 符号约定：放电正/充电负。{}</p>",
        esc(&source),
        esc(crate::ai_context::CURRENT_SIGN_NOTE_ZH)
    ));
    // N-6：均值/中位数口径注记（有 audit 读其 stats_note_zh，否则静态口径）。
    let stats_note = c
        .power_facts
        .vendor_current_audit
        .as_ref()
        .and_then(|a| a.stats_note_zh.clone())
        .unwrap_or_else(|| crate::ai_context::CURRENT_STATS_NOTE_ZH.to_string());
    h.push_str(&format!(
        "<p class=\"pv2-note\">电流均值/中位数口径：{}</p>",
        esc(&stats_note)
    ));
    h.push_str("<div id=\"pv2-cur-body\">");
    h.push_str("<div class=\"pv2-note\" id=\"pv2-cur-legend\">图例：<span style=\"color:#0d9488\">━</span> 电池电流（mA，放电正/充电负） · 抽稀：包络 min/max（保留瞬时尖峰）</div>");
    h.push_str("<div class=\"pv2-toolbar\" id=\"pv2-cur-controls\"><span class=\"pv2-note\">范围：</span>");
    h.push_str("<button type=\"button\" class=\"pv2-btn\" data-pv2-cur-range=\"1h\">近 1h</button>");
    h.push_str("<button type=\"button\" class=\"pv2-btn pv2-on\" data-pv2-cur-range=\"24h\">近 24h</button>");
    h.push_str("<button type=\"button\" class=\"pv2-btn\" data-pv2-cur-range=\"discharge\">本次放电</button>");
    h.push_str("<button type=\"button\" class=\"pv2-btn\" data-pv2-cur-range=\"all\">观测窗口</button>");
    h.push_str("<button type=\"button\" class=\"pv2-btn\" id=\"pv2-cur-zoom\">放电电流放大</button>");
    h.push_str("<span class=\"pv2-note\" id=\"pv2-cur-yrange\">Y 轴：自动</span></div>");
    h.push_str("<div id=\"pv2-cur-plot\" style=\"overflow-x:auto\"><div id=\"pv2-cur-svg-host\" style=\"min-width:900px\">");
    h.push_str(&p.overview_current_svg);
    h.push_str("</div></div>");
    h.push_str("</div>");
    h.push_str("<div id=\"pv2-cur-placeholder\" class=\"pv2-note\" hidden>大图已展开，关闭后返回此处。</div>");
    h.push_str("<dialog class=\"pv2-current-dialog\" id=\"pv2-cur-dialog\"><div class=\"pv2-head-row\"><strong>电池电流曲线（mA）· 大图</strong><button type=\"button\" class=\"pv2-btn\" id=\"pv2-cur-close\">关闭</button></div><div id=\"pv2-cur-dialog-slot\"></div></dialog>");
    if let Ok(pts_json) = crate::report::json_for_script(&p.overview_current_points) {
        h.push_str(&format!(
            "<script id=\"pv2-cur-points-data\" type=\"application/json\">{pts_json}</script>"
        ));
    }
    h.push_str(&format!("<script>{CURRENT_CURVE_JS}</script>"));
    h.push_str("</div>");
    h
}

// ---------------------------------------------------------------------------
// Summary
// ---------------------------------------------------------------------------

/// canonical metric 的人类可读名称与观测含义（与功耗关系）；未登记项给出通用说明。
fn metric_glossary_zh(metric: &str) -> (&'static str, &'static str) {
    match metric {
        "app.process_cpu" => (
            "进程 CPU 时间（pr）",
            "按 (UID, 进程名) 投影的进程用户/系统 CPU 时间（ms）；CPU 耗电的行为线索。一条记录 = 一个 UID 的一个进程，不是耗电值。",
        ),
        "app.wakelock" => (
            "应用唤醒锁明细（wl）",
            "按 (UID, 锁名) 聚合的持锁时长/次数等（ms）；持锁阻止休眠，是待机耗电关键线索。一条记录 = 一个 UID 的一个锁名。",
        ),
        "system.kernel_wakelock" => (
            "内核唤醒锁（kwl）",
            "按内核 wakelock 名聚合的持锁时长/次数（ms）；反映内核态阻止休眠的来源。",
        ),
        "app.cpu_freq_time" => (
            "应用 CPU 频率时间（ctf）",
            "按 UID 统计各 CPU 频点运行时间（ms，总时长与灭屏时长）；反映 CPU 频率占用行为，非耗电 mAh。",
        ),
        "app.cpu" => (
            "应用 CPU 用量（cpu）",
            "按 UID 聚合 user_time_ms / system_time_ms / power_ma_ms；power_ma_ms 为厂商模型毫安·毫秒原始值，未折算 mAh。CPU 行为线索。",
        ),
        "app.state_time" => (
            "应用状态时长（st）",
            "按 UID 聚合的各应用状态（前台/后台/缓存/服务等）时长（ms）；判断后台活跃与待机耗电的行为线索。",
        ),
        "app.job_completion" => (
            "Job 结束原因分布（jbc）",
            "按 (UID, Job 名) 记录的各 stop_reason 计数；后台 Job 唤醒与调度线索，记录条数不是执行次数。",
        ),
        "app.scheduled_job" => (
            "计划 Job 统计（jb）",
            "按包名（name 键控）投影的 Job 调度/运行统计；后台任务耗电线索。",
        ),
        "app.wakeup_alarm" => (
            "唤醒闹钟（wua）",
            "按包名/UID 聚合的闹钟触发计数；系统唤醒源线索。",
        ),
        "app.aggregated_wakelock" => (
            "聚合唤醒锁（awl）",
            "按 UID 汇总的持锁总时长/后台时长（ms，since reset）；比逐锁名视图更直接看 UID 的锁负担。",
        ),
        "app.network" => (
            "应用网络用量",
            "按 UID 聚合的移动/WiFi 收发字节与活跃时长；网络活动耗电线索。",
        ),
        "app.foreground" => (
            "前台活动（fg）",
            "按 UID 的前台时长/次数（ms/次）；亮屏耗电与前台负载线索。",
        ),
        "system.wakeup_reason" => (
            "系统唤醒原因（wr）",
            "内核唤醒原因逐条计数；待机异常唤醒分析线索。",
        ),
        "battery.discharge" => (
            "放电统计（since charged）",
            "实测库仑计放电 mAh（总计与亮/灭/Doze 分项）；measured 口径，非模型估算。",
        ),
        "battery.time" => (
            "电池时间统计（since charged）",
            "battery_realtime、亮屏/灭屏时长、估算容量等时间字段；决定观测窗口长度。",
        ),
        "power.summary" => (
            "电量模型汇总（pws）",
            "设备端电量模型输出：标称容量、computed power、放电上下界等 Estimated 值，非实测。",
        ),
        m if m.starts_with("power.use.") => (
            "硬件/归因分项耗电（pwi）",
            "checkin pwi 汇总的组件或归因桶估算耗电（mAh，Estimated 模型口径）；用于看硬件大类构成。",
        ),
        m if m.starts_with("app.user_activity.") => (
            "用户活动分项",
            "用户活动触发的状态变化统计（如 touch/button/other）；辅助解释亮屏与交互耗电。",
        ),
        m if m.ends_with("_controller") => (
            "控制器活动（controller）",
            "应用或系统控制器的时长/次数统计（如蓝牙、WiFi、网络）；外设/射频耗电线索。",
        ),
        m if m.starts_with("system.") => (
            "系统级指标",
            "系统侧聚合指标（如放电步进/系统控制器）；按原始 values 字段解读，非耗电 mAh。",
        ),
        m if m.starts_with("app.") => (
            "应用行为指标",
            "按 UID 聚合的应用行为统计；记录数反映覆盖实体数，不等同耗电值。",
        ),
        _ => (
            "其他指标",
            "canonical records/v1 原始指标；含义见 values 字段名与原始区明细。",
        ),
    }
}

pub(crate) fn summary_section(c: &PanelsCtx<'_>) -> String {
    let tf = tf_of(c);
    let p = c.power;
    let mut h =
        String::from("<section id=\"tab-summary\">\n<div class=\"pv2-root\">\n<h2>总览摘要</h2>\n");
    h.push_str(&format!(
        "<p class=\"pv2-note\">时区：{} · 日志观测窗口：{} · 本页先列设备与系统固定/状态信息，再列观测概况与耗电相关事实数值；不作异常等级评价。</p>",
        esc(&p.tz_label),
        esc(&window_range_text(c, &tf)),
    ));

    let info_blocks = crate::report_overview::render_summary_info_blocks(
        c.records,
        c.overview_raw_text,
        c.tz_name.as_deref(),
    );
    if !info_blocks.is_empty() {
        // 标题按区块实际内容自描述：无内存/存储读数时不空口承诺（名实一致）。
        let has_mem = info_blocks.contains("内存 (RAM)");
        let has_storage = info_blocks.contains(">存储</h3>");
        let state_part = match (has_mem, has_storage) {
            (true, true) => "电池/内存/存储等状态读数",
            (true, false) => "电池/内存等状态读数",
            (false, true) => "电池/存储等状态读数",
            (false, false) => "电池状态与健康读数",
        };
        h.push_str(&format!(
            "<div class=\"pv2-card ov-info-zone\"><h3 style=\"margin-top:0\">设备与系统信息（固定信息在前，{state_part}在后）</h3>"
        ));
        h.push_str(&info_blocks);
        h.push_str("</div>");
    }

    // UI-1：电池状态摘要卡（窗口 SOC/实测掉电/速率/温度/电压/电流/插拔/SOH/BMS 满充）。
    h.push_str(&summary_battery_status_card(c));
    // N-4：模型覆盖率告警（仅 underestimated=true 时输出告警框；同源函数）。
    h.push_str(&model_coverage_summary_html(c));

    h.push_str("<h3>观测与解析概况</h3>");
    h.push_str("<div class=\"pv2-kpis\">");
    let span_text = match (c.window.from, c.window.to, c.window.axis.as_deref()) {
        (Some(a), Some(b), _) if b > a => format_duration_us(b - a),
        _ => "—".to_string(),
    };
    let tw_slice: &[String] = c
        .timeline_view
        .map(|t| t.warnings.as_slice())
        .unwrap_or(&[]);
    let tw_total: u64 = c.timeline_view.map(|t| t.warnings_total).unwrap_or(0);
    let parse_sub = if tw_total > 0 {
        format!(
            "原始状态 {:?} · 解析警告 {} 条（见下方）",
            c.caps.parse, tw_total
        )
    } else {
        format!("原始状态 {:?} · 无已记录时间线解析警告", c.caps.parse)
    };
    // 原则5：异常信号 KPI 同时呈现「命中」（matched，规则事实比较命中数）与「展示」
    // （emitted，受 64 上限截断后实际输出数）；默认跳过的锁规则在 skipped，不计入命中。
    let case_matched = c.findings.matched_count;
    let case_emitted = c.findings.emitted_count;
    let b2_counts = c
        .history_findings
        .map(|hf| (hf.matched_count, hf.emitted_count));
    let sig_label = if b2_counts.is_some() {
        "异常信号（case＋B2）"
    } else {
        "异常信号（case）"
    };
    let (sig_val, sig_sub) = match b2_counts {
        Some((bm, be)) => (
            format!("命中 {} · 展示 {}", case_matched + bm, case_emitted + be),
            format!(
                "case：命中 {case_matched} 展示 {case_emitted} · B2：命中 {bm} 展示 {be}（默认跳过锁规则不计入）"
            ),
        ),
        None => (
            format!("命中 {case_matched} · 展示 {case_emitted}"),
            "仅 case 规则事实比较（未加载 B2 history）· 非因果断言".to_string(),
        ),
    };
    // UI-1：独立「电池循环次数（BMS）」KPI 小卡（首末值，剔除单点 0 毛刺；厂商序列来源）。
    let bs = &c.power.summary_battery_status;
    let fmt_cycle = |v: f64| -> String {
        if (v - v.round()).abs() < 1e-9 {
            format_int_grouped(v.round() as i64)
        } else {
            format!("{v:.2}")
        }
    };
    let cycle_val = match (bs.cycle_first, bs.cycle_last) {
        (Some(f), Some(l)) => format!("{} → {} 次", fmt_cycle(f), fmt_cycle(l)),
        _ => "N/A".to_string(),
    };
    let cycle_sub = if bs.cycle_metric.is_some() {
        let glitch = if bs.cycle_glitch_removed > 0 {
            format!("（剔除单点 0 毛刺 {} 处）", bs.cycle_glitch_removed)
        } else {
            String::new()
        };
        format!("厂商 BMS 序列 · 首末值{glitch}")
    } else {
        "N/A（未获取厂商循环序列）".to_string()
    };
    let mut kpis: Vec<(&str, String, String)> = vec![
        (
            "规范记录数",
            format_int_grouped(c.records.len() as i64),
            "records/v1 canonical".to_string(),
        ),
        (
            "整体解析状态",
            status_zh(&c.caps.parse).to_string(),
            parse_sub,
        ),
        (
            "序列定义数",
            format_int_grouped(c.series_meta.series.len() as i64),
            "含 nature 来源标注".to_string(),
        ),
        (
            "since-charged 统计窗口",
            span_text,
            "battery.time 起点 + battery_realtime（bt 累计）；即 v1 原始区显示的“观测时长”，不是完整 history 时间线跨度".to_string(),
        ),
        (sig_label, sig_val, sig_sub),
        ("电池循环次数（BMS）", cycle_val, cycle_sub),
    ];
    if let Some(tv) = c.timeline_view {
        if let (Some(a), Some(b)) = (tv.meta.original_domain_start_ms, tv.meta.original_domain_end_ms) {
            if b > a {
                kpis.push((
                    "history 时间线跨度",
                    format_duration_ms(b - a),
                    "完整 B2/Timeline history 事件域（含充电前历史）；与 since-charged 窗口口径不同".to_string(),
                ));
            }
        }
    }
    for (l, v, s) in kpis {
        h.push_str(&format!(
            "<div class=\"pv2-kpi\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\">{}</div><div class=\"pv2-kpi-sub\">{}</div></div>",
            esc(l), esc(&v), esc(&s)
        ));
    }
    h.push_str("</div>");
    // 口径说明 + Metric 记录数解读（回答“这些 metric 是什么/准不准/与功耗关系”）。
    h.push_str("<div class=\"pv2-card\" id=\"pv2-metric-composition\"><h3 style=\"margin-top:0\">数据构成：Metric 记录数前 10（canonical 记录条数）</h3>");
    h.push_str("<p class=\"pv2-note\">计数 = canonical records/v1 中该 metric 的记录条数（一行通常对应一个实体，如某 UID 的一个进程、一个锁名或一个 Job 名），<strong>不是采样点数，也不是耗电 mAh</strong>。记录数多只说明该行为维度的观测覆盖面广，不能据此比较耗电大小；它的作用是告诉分析者“有哪些行为数据可下钻到哪些对象”。</p>");
    let mut mc: BTreeMap<&str, u64> = BTreeMap::new();
    for r in c.records {
        *mc.entry(r.order_key.metric_name.as_str()).or_default() += 1;
    }
    let mut mvec: Vec<(&str, u64)> = mc.into_iter().collect();
    mvec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>#</th><th>metric_id</th><th>中文含义</th><th>记录数（条）</th><th>含义及与功耗的关系</th></tr></thead><tbody>");
    for (i, (m, n)) in mvec.iter().take(10).enumerate() {
        let (zh, desc) = metric_glossary_zh(m);
        h.push_str(&format!(
            "<tr><td>{}</td><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            i + 1,
            esc(m),
            esc(zh),
            format_int_grouped(*n as i64),
            esc(desc)
        ));
    }
    h.push_str("</tbody></table></div>");
    let window_sem_note = match (c.window.from, c.window.to) {
        (Some(a), Some(b)) if b > a => format!(
            "当前 since-charged 统计窗口为 {}（{} h）：由 battery.time 记录时刻 + battery_realtime_msec 计算，对应 checkin 聚合口径；它和 Timeline 中完整 history 事件域（见上方“history 时间线跨度”KPI，含上次充电前历史）不是同一口径。",
            format_duration_us(b - a),
            format!("{:.2}", (b - a) as f64 / 3_600_000_000.0),
        ),
        _ => "当前输入无法计算 since-charged 统计窗口（缺 battery.time/battery_realtime）。".to_string(),
    };
    h.push_str(&format!(
        "<p class=\"pv2-sub-note\">{} 原始区（下方折叠）保留 v1 原始输出，其中v1 的 Metric 记录数前 10 图表与上表同源同值；中文释义以上表为准。</p>",
        esc(&window_sem_note)
    ));
    h.push_str("</div>");
    h.push_str("<p class=\"pv2-note\">异常信号为启发式规则的事实比较（非因果断言）；部分 legacy 规则在现代 checkin 版本因缺少对应输入指标而跳过；B2 的 B-KWL-SESSION 与 B-DOZE-INTRUSION 两条 history 锁区间规则因 v36 锁状态语义未过一致性/对账门而默认跳过（reason_code=RULE_PENDING_VALIDATION，见 B2 模块跳过原因，不计入上方 B2 条数），长锁请以 checkin Userspace Wakelocks 聚合表为准。合计 0 条不等于「设备无异常」。case 规则与 B2 history 规则明细分别见对应页签。</p>");
    let unavail: &[String] = c
        .timeline_view
        .map(|t| t.unavailable_sources.as_slice())
        .unwrap_or(&[]);
    if tw_total > 0 || !tw_slice.is_empty() || !unavail.is_empty() {
        h.push_str(&format!(
            "<details class=\"pv2-card pv2-details\" id=\"pv2-parse-warnings\"><summary><strong>解析警告与降级来源</strong>（警告 {} 条，不可用辅助来源 {} 个；点击展开查看）</summary>\n",
            tw_total,
            unavail.len()
        ));
        if !tw_slice.is_empty() {
            h.push_str("<ul class=\"pv2-note\" style=\"margin:6px 0;padding-left:20px\">");
            for w in tw_slice {
                h.push_str(&format!("<li><code>{}</code></li>", esc(w)));
            }
            h.push_str("</ul>");
            if tw_total > tw_slice.len() as u64 {
                h.push_str(&format!(
                    "<p class=\"pv2-note\">注：本次解析共记录 {tw_total} 条警告，受展示预算约束仅内嵌前 {} 条摘要（单条最长 160 字符），其余未嵌入报告。</p>",
                    tw_slice.len()
                ));
            }
        }
        if !unavail.is_empty() {
            let joined: Vec<String> = unavail.iter().map(|s| esc(s)).collect();
            h.push_str(&format!(
                "<p class=\"pv2-note\">不可用辅助来源（对应泳道/叠加不可用而不伪造数据）：{}</p>",
                joined.join("、")
            ));
        }
        h.push_str("</details>\n");
    }

    h.push_str(&classic_bh_summary_block(c));

    h.push_str("<h3 style=\"margin-top:14px\">放电与耗电数据速览（仅列数值事实）</h3>");

    let facts = &c.power_facts;
    h.push_str("<div class=\"pv2-card\" id=\"pv2-screen-rates\"><h3 style=\"margin-top:0\">亮屏 / 灭屏实测放电速率</h3>");
    h.push_str("<p class=\"pv2-note\">统计区间为 since-charged 累计窗口（bt.start_clock_time + battery_realtime_msec）；mAh 来自 battery.discharge，时长来自 battery.time；%/h 使用电池容量换算。</p>");
    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>屏幕状态</th><th>时长</th><th>实测放电</th><th>mAh/h</th><th>%/h</th></tr></thead><tbody>");
    for (label, duration, discharge, mah_rate, pct_rate) in [
        (
            "亮屏",
            facts.screen_on_realtime_msec,
            facts.screen_on_discharge_mah,
            facts.screen_on_drain_rate_mah_per_hour,
            facts.screen_on_drain_rate_pct_per_hour,
        ),
        (
            "灭屏",
            facts.screen_off_realtime_msec,
            facts.screen_off_discharge_mah,
            facts.screen_off_drain_rate_mah_per_hour,
            facts.screen_off_drain_rate_pct_per_hour,
        ),
    ] {
        let duration_text = duration
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| format_duration_ms(v as i64))
            .unwrap_or_else(|| "—".to_string());
        let discharge_text = discharge
            .map(format_mah_precise)
            .unwrap_or_else(|| "—".to_string());
        let mah_text = mah_rate
            .map(|v| format!("{:.2}", v))
            .unwrap_or_else(|| "—".to_string());
        let pct_text = pct_rate
            .map(|v| format!("{:.2}", v))
            .unwrap_or_else(|| "—".to_string());
        h.push_str(&format!(
            "<tr><td>{label}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&duration_text),
            esc(&discharge_text),
            mah_text,
            pct_text
        ));
    }
    h.push_str("</tbody></table></div></div>");
    if let Ok(facts_json) = crate::report::json_for_script(facts) {
        h.push_str(&format!(
            "<script id=\"power-facts-data\" type=\"application/json\">{facts_json}</script>"
        ));
    }
    let top_wins: Vec<&DrainWindowView> = p
        .windows
        .iter()
        .filter(|w| !w.charge_dominant && w.tiers.iter().any(|t| t == "standard"))
        .take(8)
        .collect();
    if !top_wins.is_empty() {
        let max_drop = top_wins
            .iter()
            .map(|w| w.cards.first().map(|m| m.raw_value).unwrap_or(0.0).max(0.0))
            .fold(1e-9f64, f64::max);
        h.push_str(&format!(
            "<div class=\"pv2-card\"><div class=\"pv2-head-row\"><h3 style=\"margin:0\">非充电主导放电时段掉电（标准档筛选，当前 {} 条 · 起止均含完整日期与秒）</h3><button type=\"button\" class=\"pv2-btn-primary\" data-v2-goto=\"power\">进入耗电洞察 →</button></div>",
            top_wins.len()
        ));
        h.push_str("<p class=\"pv2-note\">时段边界由库仑计端点样本自动划分（起点 → 终点均为完整可读时刻，时区见页首）；掉电为库仑计首末读数差值，非估算平均电流。</p>");
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>顺序</th><th>窗口起点 → 窗口终点</th><th>持续时长</th><th>时段掉电（库仑计端点差）</th><th>SOC 变化（Bl）</th><th>亮屏占比</th><th>下钻</th></tr></thead><tbody>");
        for (wi, w) in top_wins.iter().enumerate() {
            let drop_m = w.cards.first();
            let drop_txt = drop_m
                .map(|m| m.value_text.clone())
                .unwrap_or_else(|| "—".into());
            let drop_v = drop_m.map(|m| m.raw_value).unwrap_or(0.0).max(0.0);
            let soc_txt = w
                .cards
                .iter()
                .find(|c| c.label.starts_with("SOC"))
                .map(|m| m.value_text.clone())
                .unwrap_or_else(|| "—".into());
            let scr_txt = w
                .cards
                .iter()
                .find(|c| c.label == "亮屏占比")
                .map(|m| m.value_text.clone())
                .unwrap_or_else(|| "—".into());
            h.push_str(&format!(
                "<tr><td><strong>#{seq}</strong></td><td style=\"white-space:nowrap\">{range}</td><td>{dur}</td><td>{drop}<div style=\"max-width:180px\">{bar}</div></td><td>{soc}</td><td>{scr}</td><td><button type=\"button\" class=\"pv2-btn\" data-v2-goto=\"power\" data-v2-anchor=\"{cid}\">查看归因 →</button></td></tr>",
                seq = wi + 1,
                range = esc(&w.range_with_sec_text),
                dur = esc(&w.duration_text),
                drop = esc(&drop_txt),
                bar = inline_bar_html(drop_v / max_drop * 100.0, "#d97706"),
                soc = esc(&soc_txt),
                scr = esc(&scr_txt),
                cid = esc(&w.card_dom_id),
            ));
        }
        h.push_str("</tbody></table></div></div>");
    }

    if !p.coverage_svg.is_empty() {
        h.push_str("<div class=\"pv2-card\"><h3 style=\"margin-top:0\">窗口内 checkin 库仑计有效观测覆盖（短窗补充）</h3>");
        h.push_str(&p.coverage_svg);
        h.push_str("<p class=\"pv2-note\">本图为窗口内 checkin 库仑计短窗覆盖（补充性质）；厂商长周期全周期覆盖见下方独立整行卡。</p>");
        h.push_str("</div>");
    }
    // UI-1：厂商长周期电流与 SOC 覆盖图（全周期，独占整行宽）。
    h.push_str(&summary_vendor_long_coverage_card(c));

    let mut cum_drawn = false;
    if !p.cumulative_apps.is_empty() {
        let items: Vec<HBarItem> = p
            .cumulative_apps
            .iter()
            .take(8)
            .map(|r| HBarItem {
                label: short_text(&r.label, 22),
                sub_label: format!("uid {}", r.uid),
                value: r.mah,
                value_text: r.mah_text.clone(),
                color: "#d97706".to_string(),
            })
            .collect();
        h.push_str("<details class=\"pv2-card pv2-details\"><summary>自本次充电以来 per-app 累计耗电（Estimated mAh，前 8 项，点击展开）</summary>");
        h.push_str(&hbar_svg(
            "sum-cum-app",
            "累计 per-app 耗电量（mAh）",
            &items,
            1080,
        ));
        h.push_str("<p class=\"pv2-note\">累计口径非时段差分；完整分项与硬件构成见「耗电洞察」页。</p></details>");
        cum_drawn = true;
    }

    // nature 序列构成与 metric 计数可读图表（保证 case 无 history 时 Summary 仍有 SVG 图）
    let mut nature_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for s in &c.series_meta.series {
        let k = match s.nature {
            SeriesNature::Measured => "measured 设备观测",
            SeriesNature::Estimated => "estimated 模型估算",
            SeriesNature::VendorReported => "vendor_reported 厂商上报",
            SeriesNature::Derived => "derived 工具派生",
        };
        *nature_counts.entry(k).or_default() += 1;
    }
    if !nature_counts.is_empty() {
        let items: Vec<HBarItem> = nature_counts
            .iter()
            .map(|(k, n)| HBarItem {
                label: k.to_string(),
                sub_label: String::new(),
                value: *n as f64,
                value_text: format!("{n} 条"),
                color: if k.starts_with("measured") {
                    "#2f81f7".to_string()
                } else if k.starts_with("estimated") {
                    "#d97706".to_string()
                } else if k.starts_with("vendor") {
                    "#8b5cf6".to_string()
                } else {
                    "#6b7280".to_string()
                },
            })
            .collect();
        h.push_str(
            "<details class=\"pv2-card pv2-details\"><summary>序列数据性质构成（nature，点击展开）</summary>",
        );
        h.push_str(&hbar_svg(
            "sum-nature",
            "series nature 条数分布",
            &items,
            1080,
        ));
        h.push_str("</details>");
    } else if !cum_drawn {
        // 最终兜底（无任何 series 定义但 records 非空）：metric 前缀 Top10 条形图
        let mut mc: BTreeMap<String, usize> = BTreeMap::new();
        for r in c.records {
            *mc.entry(r.order_key.metric_name.clone()).or_default() += 1;
        }
        let mut mvec: Vec<(String, usize)> = mc.into_iter().collect();
        mvec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let items: Vec<HBarItem> = mvec
            .into_iter()
            .take(10)
            .map(|(m, n)| HBarItem {
                label: m,
                sub_label: String::new(),
                value: n as f64,
                value_text: format!("{n} 条"),
                color: "#2f81f7".into(),
            })
            .collect();
        if !items.is_empty() {
            h.push_str("<details class=\"pv2-card pv2-details\"><summary>Metric 记录分布（条，点击展开）</summary>");
            h.push_str(&hbar_svg(
                "sum-metric-fb",
                "Metric 记录分布（条）",
                &items,
                1080,
            ));
            h.push_str("</details>");
        }
    }

    if !c.panel_notes.is_empty() {
        h.push_str("<div class=\"pv2-card\"><h3 style=\"margin-top:0\">未展示、降级或未核验说明（显式原因，不静默消失）</h3>");
        for (panel, note) in c.panel_notes {
            h.push_str(&format!(
                "<p class=\"pv2-note\">· <strong>{}</strong>：{}</p>",
                esc(panel),
                esc(note)
            ));
        }
        h.push_str("</div>");
    }

    h.push_str(&details_raw(
        "原始统计与计数明细（metric 计数表、原始微秒时间窗口与契约版本号）",
        c.raw_inner.get("summary").map(String::as_str).unwrap_or(""),
    ));
    h.push_str("</div>\n</section>");
    h
}

// ---------------------------------------------------------------------------
// Power（耗电洞察核心页）
// ---------------------------------------------------------------------------

/// Estimated 文本段行首汇总的数据驱动偏离判据（纯数值比较，不内置特定机型结论）。
/// 规则：行首 Capacity 相对标称容量 <0.3 或 >3.0；或行首 Computed drain 与 pws 模型算耗比值 >2 且绝对差 ≥50 mAh。
fn estimated_header_divergence(
    header_cap: Option<f64>,
    header_computed: Option<f64>,
    nominal_cap: Option<f64>,
    pws_computed: Option<f64>,
) -> (bool, Vec<String>) {
    let mut reasons: Vec<String> = Vec::new();
    if let (Some(hc), Some(nc)) = (header_cap, nominal_cap) {
        if hc.is_finite() && nc.is_finite() && hc >= 0.0 && nc > 0.0 {
            let ratio = hc / nc;
            if ratio < 0.3 || ratio > 3.0 {
                let ratio_txt = if ratio < 0.01 {
                    format!("{ratio:.4}")
                } else {
                    format!("{ratio:.2}")
                };
                reasons.push(format!(
                    "行首 Capacity {} 仅为标称容量 {} 的 {} 倍（低于 0.3 或高于 3.0 判据）",
                    format_mah(hc),
                    format_mah(nc),
                    ratio_txt
                ));
            }
        }
    }
    if let (Some(hd), Some(pc)) = (header_computed, pws_computed) {
        if hd.is_finite() && pc.is_finite() && hd >= 0.0 && pc > 0.0 {
            let hi = hd.max(pc);
            let lo = hd.min(pc).max(1e-9);
            let ratio = hi / lo;
            let diff = (hd - pc).abs();
            if ratio > 2.0 && diff >= 50.0 {
                reasons.push(format!(
                    "行首 Computed drain {} 与 checkin pws 模型算耗 {} 相差 {:.2} 倍（超过 2 倍且绝对差 ≥50 mAh）",
                    format_mah(hd),
                    format_mah(pc),
                    ratio
                ));
            }
        }
    }
    (!reasons.is_empty(), reasons)
}

/// C1 power_facts 增量洞察卡（doze 拆分／radio_network_facts／caliber_notes／window_semantics）。
/// 经 serde_json 动态读取字段名（以 C1 实现为准），缺字段→null 语义，C1 未落地时自动降级为空。
fn power_facts_insight_cards(c: &PanelsCtx<'_>) -> String {
    let Ok(v) = serde_json::to_value(&c.power_facts) else {
        return String::new();
    };
    let num = |val: &serde_json::Value, key: &str| val.get(key).and_then(|x| x.as_f64());
    let mah = |val: &serde_json::Value, key: &str| {
        num(val, key)
            .map(format_mah)
            .unwrap_or_else(|| "—（缺记录）".to_string())
    };
    let dur = |val: &serde_json::Value, key: &str| {
        num(val, key)
            .map(|x| format_duration_ms(x.round() as i64))
            .unwrap_or_else(|| "—".to_string())
    };
    let mut h = String::new();

    // F1：doze 放电拆分（deep/light/screen doze ⊂ screen_off ⊂ total）。
    let deep = num(&v, "deep_doze_discharge_mah");
    let light = num(&v, "light_doze_discharge_mah");
    let screen = num(&v, "screen_doze_discharge_mah");
    if deep.is_some() || light.is_some() || screen.is_some() {
        h.push_str("<div class=\"pv2-card\" id=\"pv2-pf-doze\"><h3 style=\"margin-top:0\">Doze 放电拆分（battery.discharge · 窗口内 step 和）</h3>");
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>分量</th><th>放电 mAh</th></tr></thead><tbody>");
        for (label, val) in [
            ("deep doze", deep),
            ("light doze", light),
            ("screen doze", screen),
        ] {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td></tr>",
                esc(label),
                val.map(format_mah).unwrap_or_else(|| "—（缺记录）".into())
            ));
        }
        h.push_str(&format!(
            "<tr><td>screen_off（父集，参考）</td><td>{}</td></tr>",
            mah(&v, "screen_off_discharge_mah")
        ));
        h.push_str(&format!(
            "<tr><td>discharge_total（父集，参考）</td><td>{}</td></tr>",
            mah(&v, "discharge_total_mah")
        ));
        h.push_str("</tbody></table></div>");
        if let Some(note) = v.get("doze_subset_note").and_then(|x| x.as_str()) {
            h.push_str(&format!("<p class=\"pv2-note\">{}</p>", esc(note)));
        }
        h.push_str("</div>");
    }

    // F2：射频/网络控制器口径事实。
    if let Some(rn) = v.get("radio_network_facts").filter(|x| x.is_object()) {
        h.push_str("<div class=\"pv2-card\" id=\"pv2-pf-radio\"><h3 style=\"margin-top:0\">射频/网络控制器事实（设备上报口径）</h3>");
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>控制器</th><th>rail mAh</th><th>rx 时长</th><th>tx 时长</th><th>idle 时长</th></tr></thead><tbody>");
        for (label, key) in [("Modem", "modem_controller"), ("WiFi", "wifi_controller")] {
            if let Some(ctrl) = rn.get(key).filter(|x| x.is_object()) {
                h.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    label,
                    mah(ctrl, "rail_mah"),
                    dur(ctrl, "rx_time_msec"),
                    dur(ctrl, "tx_time_msec"),
                    dur(ctrl, "idle_time_msec")
                ));
            }
        }
        if let Some(arr) = rn.get("bluetooth_controller").and_then(|x| x.as_array()) {
            for (i, bt) in arr.iter().enumerate() {
                h.push_str(&format!(
                    "<tr><td>蓝牙 #{}</td><td>{}</td><td>{}</td><td>{}</td><td>—</td></tr>",
                    i + 1,
                    mah(bt, "rail_mah"),
                    dur(bt, "rx_time_msec"),
                    dur(bt, "tx_time_msec")
                ));
            }
        }
        h.push_str("</tbody></table></div>");
        if let Some(gn) = rn.get("global_network").filter(|x| x.is_object()) {
            let bytes = |key: &str| {
                num(gn, key)
                    .map(|x| format_int_grouped(x.round() as i64))
                    .unwrap_or_else(|| "—".to_string())
            };
            h.push_str(&format!(
                "<p class=\"pv2-note\">全局流量（bytes）：WiFi rx {} / tx {} · 移动 rx {} / tx {} · 蓝牙 rx {} / tx {}。</p>",
                bytes("wifi_bytes_rx"),
                bytes("wifi_bytes_tx"),
                bytes("mobile_bytes_rx"),
                bytes("mobile_bytes_tx"),
                bytes("bt_bytes_rx"),
                bytes("bt_bytes_tx")
            ));
        }
        for (label, key) in [
            ("蜂窝信号时长", "cellular_signal_time"),
            ("WiFi 信号时长", "wifi_signal_time"),
        ] {
            if let Some(sig) = rn.get(key).filter(|x| x.is_object()) {
                h.push_str(&format!(
                    "<p class=\"pv2-note\">{}：none/unknown {} · poor {} · moderate {} · good {} · great {}。</p>",
                    label,
                    dur(sig, "none_or_unknown_msec"),
                    dur(sig, "poor_msec"),
                    dur(sig, "moderate_msec"),
                    dur(sig, "good_msec"),
                    dur(sig, "great_msec")
                ));
            }
        }
        h.push_str("</div>");
    }

    // F2：口径注记。
    if let Some(arr) = v.get("caliber_notes").and_then(|x| x.as_array()) {
        let notes: Vec<&str> = arr.iter().filter_map(|x| x.as_str()).collect();
        if !notes.is_empty() {
            h.push_str("<div class=\"pv2-card\" id=\"pv2-pf-caliber\"><h3 style=\"margin-top:0\">口径注记（估算 vs 上报，不可混加）</h3><ul style=\"margin:4px 0;padding-left:20px\">");
            for n in notes {
                h.push_str(&format!("<li class=\"pv2-note\">{}</li>", esc(n)));
            }
            h.push_str("</ul></div>");
        }
    }

    // F3：窗口端点语义。
    if let Some(ws) = v.get("window_semantics").filter(|x| x.is_object()) {
        let note = ws.get("note_zh").and_then(|x| x.as_str()).unwrap_or("");
        let anchor = ws.get("window_end_anchor_us").and_then(|x| x.as_i64());
        if !note.is_empty() || anchor.is_some() {
            h.push_str("<div class=\"pv2-card\" id=\"pv2-pf-window\"><h3 style=\"margin-top:0\">窗口端点语义</h3>");
            if !note.is_empty() {
                h.push_str(&format!("<p class=\"pv2-note\">{}</p>", esc(note)));
            }
            if let Some(a) = anchor {
                h.push_str(&format!(
                    "<p class=\"pv2-note\">window_end_anchor_us = {}（＝window.to）。</p>",
                    format_int_grouped(a)
                ));
            }
            h.push_str("</div>");
        }
    }

    if h.is_empty() {
        return String::new();
    }
    format!("<h3>功耗口径洞察（power_facts 增量）</h3>\n{h}")
}

pub(crate) fn power_section(c: &PanelsCtx<'_>, bridge_attached: bool) -> String {
    let _tf = tf_of(c);
    let p = c.power;
    let mut h = String::from(
        "<section id=\"tab-power\">\n<div class=\"pv2-root\">\n<h2>耗电洞察（高耗电时段拆解与窗内应用归因）</h2>\n",
    );
    h.push_str(POWER_BILINGUAL_CSS);
    h.push_str(&format!(
        "<p class=\"pv2-note\">时区：{} · 数据来源分面展示，不跨 nature 求和。时段内 per-app mAh 只在多快照差分边界吻合时给精确值；单快照绝不把累计 mAh 摊入时段。</p>",
        esc(&p.tz_label)
    ));
    let pw_tw_total = c.timeline_view.map(|t| t.warnings_total).unwrap_or(0);
    if pw_tw_total > 0 {
        h.push_str(&format!(
            "<p class=\"pv2-note\"><strong>解析提示：</strong>本次输入记录了 {} 条解析警告（含 packages / uid-map / history / Event 等解析诊断，具体条目见「总览摘要」页「解析警告与降级来源」面板）。 <button type=\"button\" class=\"pv2-btn\" data-v2-goto=\"summary\">查看解析警告 →</button></p>",
            pw_tw_total
        ));
    }

    if let Some(reason) = &p.no_data_reason {
        h.push_str(&format!(
            "<div class=\"pv2-card\"><p class=\"pv2-note\">{}</p></div>",
            esc(reason)
        ));
    }

    // 1. 观测与数据源覆盖
    h.push_str("<div class=\"pv2-kpis\">");
    let kpis = [
        (
            "观测跨度",
            p.span_text.clone(),
            format!("时区 {}", p.tz_short_label),
        ),
        (
            "默认标准档高耗电时段",
            format!("{} 个", p.standard_count),
            format!("严格 {} · 宽松 {}", p.strict_count, p.relaxed_count),
        ),
        (
            "满充/设计容量基准",
            p.capacity_used_mah
                .map(format_mah)
                .unwrap_or_else(|| "未获取".to_string()),
            "用于下限比例参考".to_string(),
        ),
        (
            "Dcpu CPU 数据",
            if p.cpu_sort_enabled {
                format!("{} 桶可用", p.dcpu_total_lines)
            } else {
                format!("{} 桶（不足 10）", p.dcpu_total_lines)
            },
            if p.cpu_sort_enabled {
                "CPU 时间排序可用".into()
            } else {
                "已禁用 CPU 排序不显示全 0".into()
            },
        ),
    ];
    for (l, v, s) in kpis {
        h.push_str(&format!(
            "<div class=\"pv2-kpi\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\" style=\"font-size:15px\">{}</div><div class=\"pv2-kpi-sub\">{}</div></div>",
            esc(l), esc(&v), esc(&s)
        ));
    }
    h.push_str("</div>");
    if !p.coverage_svg.is_empty() {
        h.push_str("<div class=\"pv2-card\">");
        h.push_str(&p.coverage_svg);
        h.push_str(&format!(
            "<p class=\"pv2-note\">覆盖图横轴与主库仑计曲线一致，限定为本报告观测窗口 {}；窗口外厂商采样不计入覆盖条（RM 行标注窗口内/总点数）。</p>",
            esc(&p.span_text)
        ));
        h.push_str("</div>");
    }

    // 1b. C1 power_facts 增量洞察卡（doze 拆分／射频网络／口径／窗口语义）。
    h.push_str(&power_facts_insight_cards(c));

    // 2. 多源曲线总览（库仑计与 SOC 同图双轴对照，高度一致、共用时间横轴）
    if !p.overview_dual_svg.is_empty()
        || !p.overview_svg.is_empty()
        || !p.overview_vendor_rm_svg.is_empty()
        || !p.overview_current_svg.is_empty()
        || !p.overview_soc_svg.is_empty()
        || !p.overview_current_points.is_empty()
    {
        h.push_str("<h3>多源时间曲线总览（库仑计与 SOC 对照）</h3>\n");
        if !p.overview_dual_svg.is_empty() {
            let dir_short = if p.bcc_consumed_style {
                "蓝线为库仑计剩余电量参考（mAh，左轴；本机 Bcc 原始读数为累计放出电量口径，已换算为与 SOC 同向的剩余口径），绿线为 history Bl 实测 SOC（%，右轴，稀疏采样间隔过大处断线不插值）。两线共用同一时间横轴，仅作走势对照、不混算单位。浅橙色带为非充电主导强度前 8 时段（悬停看起止与掉电）。"
            } else {
                "蓝线为库仑计剩余电量参考（mAh，左轴，放电下降、充电上升），绿线为 history Bl 实测 SOC（%，右轴），两者同向对照、共用同一时间横轴。浅橙色带为非充电主导强度前 8 时段。"
            };
            h.push_str("<div class=\"pv2-card\"><h3 style=\"margin-top:0\">主库仑计剩余电量与 SOC 对照曲线（同图双轴 · 左轴 mAh / 右轴 %）</h3>");
            h.push_str(&p.overview_dual_svg);
            h.push_str(&format!("<p class=\"pv2-note\">{}</p>", esc(dir_short)));
            if !p.primary_source_note.is_empty() {
                h.push_str(&help_block(
                    "? 库仑计曲线口径与换算依据",
                    &format!("<p class=\"pv2-note\">{}</p>", esc(&p.primary_source_note)),
                ));
            }
            h.push_str("</div>");
        } else {
            h.push_str("<div class=\"pv2-ov-grid\">");
            if !p.overview_svg.is_empty() {
                let dir_short = if p.bcc_consumed_style {
                    "本图已换算为剩余电量参考（mAh，与 SOC 同向），窗口掉电取原始 Bcc 端点差。"
                } else {
                    "库仑计剩余电量曲线（放电下降、充电上升），与 SOC 曲线同向对照。"
                };
                h.push_str(&format!(
                    "<div class=\"pv2-card\"><h3 style=\"margin-top:0\">主库仑计曲线（剩余电量参考 mAh）</h3>{}<p class=\"pv2-note\">{}</p></div>",
                    p.overview_svg,
                    esc(dir_short)
                ));
            }
            if !p.overview_soc_svg.is_empty() {
                h.push_str(&format!(
                    "<div class=\"pv2-card\"><h3>SOC 曲线（%，稀疏断线）</h3>{}</div>",
                    p.overview_soc_svg
                ));
            }
            h.push_str("</div>");
        }
        if !p.overview_vendor_rm_svg.is_empty() {
            h.push_str("<div class=\"pv2-card\" style=\"grid-column:1 / -1\"><h3 style=\"margin-top:0\">厂商 RM 对照曲线（vendor_reported）</h3>");
            h.push_str(&format!(
                "<p class=\"pv2-note\">仅展示本报告观测窗口 {} 内的厂商 RM 采样（与上方主库仑计/SOC 同域）；每条曲线保留各自声明空窗，nature=vendor_reported 未独立校准，不与 Bcc 相加。全周期厂商曲线见 Summary 页「厂商长周期电流与 SOC 覆盖图（全周期）」。</p>",
                esc(&p.span_text)
            ));
            h.push_str(&p.overview_vendor_rm_svg);
            h.push_str("</div>");
        }
        // UI-2：电池电流曲线移出两列网格，独占整行（交互卡片：展开大图/范围切换/放电放大）。
        if !p.overview_current_svg.is_empty() || !p.overview_current_points.is_empty() {
            h.push_str(&current_curve_card(c));
        }
    }

    // 3. 高耗电时段主榜
    h.push_str("<div class=\"pv2-card\" id=\"pv2-win-toolbar-card\"><div class=\"pv2-head-row\"><h3 style=\"margin:0\">放电时段拆解榜（库仑计端点掉电）</h3>");
    h.push_str(&help_block(
        "? 档位门限与筛选排序规则",
        &format!(
            "<p class=\"pv2-note\">{}</p><p class=\"pv2-note\">联动顺序：先用「档位 + 含插电/充电时段」筛出候选集合，再按「排序方式」排列，最后取「显示前 K 个」。「含插电/充电时段」是独立的充电时段包含开关，不勾选时只显示非充电主导时段；勾选后充电主导时段也会参与筛选与排序。右侧计数实时显示「符合筛选总数」与「当前显示数」，当符合数 ≤ K 时调大 K 不会改变卡片数。</p>",
            esc(&p.min_mah_floor_text)
        ),
    ));
    h.push_str("</div>");
    h.push_str("<div class=\"pv2-toolbar\">");
    let tier_sel = format!(
        "<label class=\"pv2-note\">档位 <select id=\"pv2-tier\" class=\"pv2-select\">\
         <option value=\"strict\"{s1}>严格</option>\
         <option value=\"standard\"{s2}>标准（默认）</option>\
         <option value=\"relaxed\"{s3}>宽松</option></select></label>",
        s1 = if p.default_tier == "strict" {
            " selected"
        } else {
            ""
        },
        s2 = if p.default_tier == "standard"
            || p.default_tier != "strict" && p.default_tier != "relaxed"
        {
            " selected"
        } else {
            ""
        },
        s3 = if p.default_tier == "relaxed" {
            " selected"
        } else {
            ""
        },
    );
    h.push_str(&tier_sel);
    let max_sel_opt = |v: u32, label: &str| -> String {
        let sel = if p.default_max_show == v as usize {
            " selected"
        } else {
            ""
        };
        format!("<option value=\"{v}\"{sel}>{label}</option>")
    };
    h.push_str(&format!(
        "<label class=\"pv2-note\">显示前 <select id=\"pv2-max-show\" class=\"pv2-select\">{}{}{}{}</select> 个</label>",
        max_sel_opt(4, "4"),
        max_sel_opt(8, "8"),
        max_sel_opt(16, "16"),
        max_sel_opt(999, "全部匹配"),
    ));
    h.push_str("<label class=\"pv2-note\">排序 <select id=\"pv2-win-sort\" class=\"pv2-select\"><option value=\"time\" selected>按时间先后（默认）</option><option value=\"mah\">按窗口掉电 mAh 降序</option><option value=\"pcth\">按 SOC 掉电速率 %/h 降序</option><option value=\"dur\">按窗口时长降序</option></select></label>");
    h.push_str("<label class=\"pv2-note\"><input type=\"checkbox\" id=\"pv2-include-charge\"> 含插电/充电时段</label>");
    h.push_str("<span id=\"pv2-visible-count\" class=\"pv2-note\"></span><span style=\"flex:1\"></span><button type=\"button\" class=\"pv2-btn\" id=\"pv2-dw-open-all\">全部展开</button><button type=\"button\" class=\"pv2-btn\" id=\"pv2-dw-close-all\">全部收起</button></div>\n");

    let mut default_ov_seq_by_cid: BTreeMap<String, usize> = BTreeMap::new();
    if !p.windows.is_empty() {
        let ov_tf = tf_of(c);
        let ov_tier = p.default_tier.as_str();
        let mut default_visible: BTreeSet<String> = BTreeSet::new();
        let mut default_matched_n = 0usize;
        for w in p
            .windows
            .iter()
            .filter(|w| !w.charge_dominant && w.tiers.iter().any(|t| t == ov_tier))
        {
            default_matched_n += 1;
            if default_visible.len() < p.default_max_show {
                default_visible.insert(w.window_id.clone());
            }
        }
        for w in p
            .windows
            .iter()
            .filter(|w| default_visible.contains(&w.window_id))
        {
            default_ov_seq_by_cid.insert(w.card_dom_id.clone(), default_ov_seq_by_cid.len() + 1);
        }
        let ov_items: Vec<DrainOverviewItem> = p
            .windows
            .iter()
            .map(|w| {
                let mut tip_lines = vec![format!(
                    "时间：{}（时长 {}）",
                    w.range_with_sec_text, w.duration_text
                )];
                if let Some(m) = w.cards.first() {
                    tip_lines.push(format!("{}：{}（{}）", m.label, m.value_text, m.source_tag));
                }
                if let Some(sm) = w.cards.iter().find(|m| m.label.starts_with("SOC")) {
                    tip_lines.push(format!("{}：{}", sm.label, sm.value_text));
                }
                if w.charge_dominant {
                    tip_lines.push(format!(
                        "插电/充电主导时段（默认隐藏） · 观测质量：{} · 样本 {} 点",
                        w.quality_label, w.sample_count
                    ));
                } else {
                    tip_lines.push(format!(
                        "强度名次 #{} · 命中档位 {} · 观测质量：{}",
                        w.rank_by_intensity,
                        w.tiers.join("/"),
                        w.quality_label
                    ));
                }
                tip_lines.push("点击跳转到下方对应时段卡片".to_string());
                DrainOverviewItem {
                    card_dom_id: w.card_dom_id.clone(),
                    from_us: w.from_us,
                    to_us: w.to_us,
                    charge_dominant: w.charge_dominant,
                    default_visible: default_visible.contains(&w.window_id),
                    default_matched: !w.charge_dominant && w.tiers.iter().any(|t| t == ov_tier),
                    default_seq: default_ov_seq_by_cid
                        .get(&w.card_dom_id)
                        .copied()
                        .unwrap_or(0),
                    tooltip: tip_lines.join("\n"),
                }
            })
            .collect();
        let ov_svg = drain_windows_overview_svg(
            "pv2-dw-overview",
            "多段耗电时段概览图",
            &ov_items,
            p.obs_from_us,
            p.obs_to_us,
            &ov_tf,
            1200,
        );
        if !ov_svg.is_empty() {
            let shown_n = default_ov_seq_by_cid.len();
            let extra_n = default_matched_n.saturating_sub(shown_n);
            let init_sum = format!(
                "当前图注标注 {shown_n} 段（编号与下方当前显示卡片一一对应）{}。",
                if extra_n > 0 {
                    format!("；另有 {extra_n} 段符合当前档位但未进前 K（浅色横条，点击也可跳转）")
                } else {
                    String::new()
                }
            );
            h.push_str("<div id=\"pv2-dw-ov-wrap\" style=\"margin:4px 0 10px\">");
            h.push_str("<div class=\"pv2-head-row\" style=\"margin-bottom:4px\"><h4 style=\"margin:0\">多段耗电时段概览图（一幅图标注全部候选时段 · 点击色条或编号跳转对应时段卡）</h4></div>");
            h.push_str(&ov_svg);
            h.push_str(&format!(
                "<p class=\"pv2-sub-note\" style=\"margin:4px 0 2px\"><span id=\"pv2-dw-ov-summary\">{}</span></p>",
                esc(&init_sum)
            ));
            h.push_str("<p class=\"pv2-sub-note\" style=\"margin:2px 0\">横条宽度＝时段时长（真实时间比例，过窄给最小可见宽度）；「放电段」为非充电主导时段，「充电段」为插电/充电主导时段（默认隐藏）。编号「#k」按下方当前显示卡片的排列顺序给出，与卡片右上角「图注 #k」一一对应；悬停色条可看完整起止、时长与掉电。支持 Tab 聚焦后回车跳转。</p>");
            h.push_str("</div>");
        }
    }

    h.push_str("<p class=\"pv2-sub-note\" style=\"margin:4px 0 8px\">时段卡片默认折叠，标题行依次给出顺序编号、时段与耗电概览；点击标题行展开局部曲线、应用归因与上下文证据，点击上方概览图色条会自动定位并展开对应时段。</p>");
    h.push_str("<div id=\"pv2-win-cards\">");
    let non_charge_first8: Vec<&DrainWindowView> = p
        .windows
        .iter()
        .filter(|w| !w.charge_dominant)
        .take(8)
        .collect();
    let default_tier_str = p.default_tier.as_str();
    let mut shown_in_default = 0usize;
    let mut default_visible_ids: BTreeSet<String> = BTreeSet::new();
    for w in p
        .windows
        .iter()
        .filter(|w| !w.charge_dominant && w.tiers.iter().any(|t| t == default_tier_str))
    {
        if shown_in_default < p.default_max_show {
            default_visible_ids.insert(w.window_id.clone());
            shown_in_default += 1;
        }
    }
    for w in &p.windows {
        let default_show = default_visible_ids.contains(&w.window_id);
        let base_ms = (p.obs_to_us - p.obs_from_us) / 1000;
        let mut card = drain_window_card(
            w,
            &non_charge_first8,
            bridge_attached,
            c.raw_inner.contains_key("vendor"),
            base_ms,
            default_ov_seq_by_cid
                .get(&w.card_dom_id)
                .copied()
                .unwrap_or(0),
        );
        if !default_show {
            card = card.replacen(
                "class=\"pv2-card pv2-dw-card\"",
                "class=\"pv2-card pv2-dw-card\" style=\"display:none\"",
                1,
            );
        }
        h.push_str(&card);
    }
    h.push_str("</div></div>"); // close win-cards & toolbar card

    // 跨空窗净变化参考（折叠，不进主榜）
    if !p.cross_gap_refs.is_empty() {
        h.push_str("<details class=\"pv2-details\"><summary>跨采样间隔端点差参考（含充电或缺口时不作纯放电排名）</summary><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>两端时刻</th><th>端点跨度</th><th>端点差</th><th>数据源</th><th>不参与排名的真实原因</th></tr></thead><tbody>");
        for g in &p.cross_gap_refs {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&g.range_text),
                esc(&g.span_text),
                esc(&g.delta_text),
                esc(&g.source_label),
                esc(&g.exclusion_reason)
            ));
        }
        h.push_str("</tbody></table></div></details>");
    }

    // 4. 多快照差分 mAh
    h.push_str("<div class=\"pv2-card\" id=\"pv2-snap-section\"><h3 style=\"margin-top:0\">多快照差分 per-app mAh（精确时窗差分 · Estimated）</h3>");
    if p.has_snapshot_windows {
        if let Some(im) = &p.snapshot_identity_mode {
            h.push_str(&format!("<p class=\"pv2-note\">身份门模式：{}（同 start_clock 锚点、同设备或指纹回退已通过门控）</p>", esc(im)));
        }
        h.push_str("<div class=\"pv2-toolbar\"><label class=\"pv2-note\">快照窗排序 <select id=\"pv2-snap-sort\" class=\"pv2-select\"><option value=\"time\" selected>按快照时间先后</option><option value=\"rate\">按 Σ 均率 mAh/h 降序</option><option value=\"mah\">按 Σ delta mAh 降序</option></select></label></div>");
        h.push_str("<div id=\"pv2-snap-cards\">");
        for sw in &p.snapshot_windows {
            h.push_str(&snapshot_card_html(sw, false));
        }
        h.push_str("</div>");
        if let Some(st) = &p.snapshot_total_card {
            h.push_str("<h4>首末全程对照（全程 Top ≠ 各时段 Top）</h4>");
            h.push_str(&snapshot_card_html(st, true));
        }
    } else {
        h.push_str("<p class=\"pv2-note\">未提供多快照输入。需要时段内精确 per-app mAh 时：传 ≥2 份同次开机（bt.start_clock_time_msec 相同、同设备）的 bugreport/快照路径给重复旗标 <code>--power-snapshot</code>（一键脚本对应参数 <code>-ExtraSnapshots</code>）。门不过会在写盘前拒绝（零部分文件）。</p>");
    }
    h.push_str("</div>");

    // 具名系统项投影值（power.use.*）供交叉核对
    let mut power_use_named: BTreeMap<String, f64> = BTreeMap::new();
    let mut pws_computed_txt: Option<String> = None;
    let mut pws_computed_mah: Option<f64> = None;
    for r in c.records {
        let m = r.order_key.metric_name.as_str();
        if m.starts_with("power.use.") {
            if let Some(v) = r.values.get("computed_power_mah").and_then(rv_num) {
                power_use_named.entry(m.to_string()).or_insert(v);
            }
        } else if m == "power.summary" && pws_computed_mah.is_none() {
            if let Some(v) = r.values.get("computed_power_mah").and_then(rv_num) {
                pws_computed_mah = Some(v);
                pws_computed_txt = Some(fmt_mah_smart(v));
            }
        }
    }

    // 5. 自本次充电以来累计专区（合并内联条形视图与排名表）
    h.push_str("<div class=\"pv2-card\" id=\"pv2-cum-section\"><h3 style=\"margin-top:0\">自本次充电以来累计耗电专区（since-charged · Estimated 模型估算）</h3>");
    h.push_str("<p class=\"pv2-note\">AOSP STATS_SINCE_CHARGED 累计口径（自上次充电会话累计，非选中时段差分），为模型估算值（含比例分摊），不与 measured 库仑计或窗口掉电相加。图表与排名已合并为下表的「数值 + 同行内联条形」。</p>");
    if p.model_audit.quality_evidence.is_some() {
        h.push_str("<div class=\"pv2-card pv2-explain\"><h4>模型质量与覆盖提示</h4>");
        for warning in &p.model_audit.warnings {
            h.push_str(&format!(
                "<p class=\"pv2-note\"><strong>{}</strong>：{}</p>",
                esc(&warning.code),
                esc(&warning.detail)
            ));
        }
        for issue in &p.model_audit.component_issues {
            h.push_str(&format!(
                "<p class=\"pv2-note\">{}：{} 第 {} 行原始值 {}，参照 {}={}；源数据单位/数值异常。</p>",
                esc(&issue.code),
                esc(&issue.raw_name),
                issue.occurrence + 1,
                esc(&format_mah_precise(issue.value_mah)),
                esc(&issue.reference_kind),
                esc(&format_mah_precise(issue.reference_mah)),
            ));
        }
        h.push_str("</div>");
    }
    // N-4：模型 per-app mAh 排名卡内覆盖率提示（同源函数；仅 underestimated=true 输出告警框，
    // 说明未覆盖部分不在排名中；正常覆盖时仅一行口径文字，避免误报）。
    if let Some(cov) = p.model_coverage.as_ref() {
        if let Some(warn) = crate::power_insights::model_coverage_warning_html(cov) {
            h.push_str(&format!(
                "<div class=\"pv2-card pv2-model-cov-warn\" id=\"pv2-cum-model-cov\">{warn}</div>"
            ));
        } else {
            h.push_str(&format!(
                "<p class=\"pv2-note\" id=\"pv2-cum-model-cov\">{}</p>",
                esc(&cov.notice_zh)
            ));
        }
    }
    if p.power_use_has_data {
        h.push_str(&help_block(
            "? 屏幕 mAh、比例分摊 mAh 与 Σuid 分母口径详解",
            "<p class=\"pv2-note\">1. 数据来源：checkin <code>pwi</code> 记录（AOSP v23+ C1 布局：UID 行依次为 computedPower、isSystem、screenPowerMah、proportionalSmearMah；具名系统项第二值为 shouldHide），累计 mAh 与 <code>power-use</code> CLI 同源（build_power_use）。</p>\
            <p class=\"pv2-note\">2. 其中屏幕 mAh（screenPowerMah）：POWER_COMPONENT_SCREEN 分量摊到该 UID 的估算电量。比如某应用亮屏期间贡献了屏幕消耗，这部分既算在它的累计总 mAh 里，也单独在屏幕子列标出，方便看「它的耗电是不是主要来自亮屏」。</p>\
            <p class=\"pv2-note\">3. 比例分摊 mAh（proportionalSmearMah）：整机有一部分耗电（如部分射频/基带/内核/器件公共开销）无法直接点名到某个应用，AOSP 的 ProportionalAttributionCalculator 按各 UID 自身模型功耗占比做比例分摊（smear）摊派进去。这个份额随模型重算会变（所以多快照差分时可能出现负窗，那是重分摊而非「负耗电」）。</p>\
            <p class=\"pv2-note\">4. 占比分母是 Σ 全部 pwi uid 行（应用侧模型总消耗），不是整机实测掉电，也不是整机模型算耗（后者见上方 pws 值）；具名系统项与 unacc 不在该分母内。</p>",
        ));
        h.push_str("<details class=\"pv2-details\"><summary>per-UID 累计耗电明细与筛选（点击展开；展开后可切换前 10 / 20 / 50 / 全部）</summary>");
        h.push_str(&format!(
            "<div class=\"pv2-toolbar\"><span class=\"pv2-note\"><strong>Σ 全部 pwi uid 行（截断前总和）：{}</strong> · UID 实体数 {}</span><label class=\"pv2-note\">显示前 <select id=\"pv2-cum-top\" class=\"pv2-select\"><option value=\"10\">10</option><option value=\"20\" selected>20</option><option value=\"50\">50</option><option value=\"999\">全部（最多 100）</option></select> 名</label></div>",
            esc(&format_mah_precise(p.power_use_app_power_sum_mah)),
            p.power_use_app_count,
        ));
        h.push_str("<p class=\"pv2-note\">列含义：其中屏幕 mAh 指该 UID 总耗电中归属屏幕分量的部分（原始列 screenPowerMah）；其中比例分摊 mAh 指 AOSP 模型把未直接归到具体应用的系统功耗按比例摊派给该 UID 的份额（原始列 proportionalSmearMah）。两列均为累计总 mAh 的子项，已含在总 mAh 内，不可再加到总 mAh 上。</p>");
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>名次</th><th>应用（包名，悬停看全量包名）</th><th>uid</th><th>累计估算 mAh（含内联条形）</th><th title=\"分母＝全部 pwi uid 行 mAh 总和，非整机实测掉电\">占 Σuid 比例</th><th title=\"screenPowerMah：总 mAh 中归属屏幕分量的子项\">其中屏幕 mAh</th><th title=\"proportionalSmearMah：模型比例分摊到该 UID 的子项\">其中比例分摊 mAh</th></tr></thead><tbody id=\"pv2-cum-tbody\">");
        for r in p.cumulative_apps.iter().take(100) {
            let disp_style = if r.rank > 20 {
                " style=\"display:none\""
            } else {
                ""
            };
            let name_cell = if r.label.starts_with("uid ") {
                format!("{}（系统/内核或共享 UID）", esc(&r.label))
            } else {
                format!("<span class=\"pv2-wrap-full\">{}</span>", esc(&r.label))
            };
            h.push_str(&format!(
                "<tr{disp_style} data-cum-rank=\"{rk}\"><td>{rk}</td><td title=\"{pkgs}\">{name_cell}</td><td>{uid}</td><td><div>{mah}</div>{bar}</td><td>{share}</td><td>{scr}</td><td>{smear}</td></tr>",
                rk = r.rank,
                pkgs = esc(&r.packages_text),
                uid = r.uid,
                mah = esc(&r.mah_text),
                bar = inline_bar_html(r.bar_width_pct, "#d97706"),
                share = esc(&r.share_text),
                scr = esc(r.screen_mah_text.as_deref().unwrap_or("—")),
                smear = esc(r.smear_mah_text.as_deref().unwrap_or("—")),
            ));
        }
        h.push_str("</tbody></table></div></details>");
        h.push_str(&format!("<p class=\"pv2-sub-note\">isSystem/shouldHide 标志仅作提示不过滤（全 uid 忠实）；C1 列不足未取到屏幕/分摊子项的 pwi uid 行 {} 条（对应子列显式「—」，不补 0）。</p>", p.pwi_c1_short_rows));
    } else {
        h.push_str("<p class=\"pv2-note\">本 case/输入无可用 pwi uid 行（累计 per-app 显式空，不猜 0）。</p>");
    }

    // pwi 非 uid 具名系统项（= power.use.* 同源值）
    if !p.pwi_components.is_empty() {
        h.push_str("<details class=\"pv2-details\"><summary>pwi 具名系统项 mAh（checkin 非 uid 行直读，与 power.use.* 交叉核对；点击展开）</summary>");
        h.push_str("<p class=\"pv2-note\">这些数据逐字取自日志 checkin 的 pwi 具名行（屏幕 scrn、蜂窝 cell、通话 phone、Wi-Fi wifi、空闲 idle、未归因 unacc 等），与 canonical 投影的 power.use.* 完全同源（右侧给出交叉核对结果）。具名系统项在 pwi 中每类通常只有一行整机值，因此「行数=1」是原始格式本身，不是漏加。</p>");
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>具名系统项（原始 key）</th><th>模型 mAh（含内联条形）</th><th>pwi 行数</th><th>与 power.use.* 投影交叉核对</th></tr></thead><tbody>");
        let max_pwi = p
            .pwi_components
            .iter()
            .map(|g| g.total_mah)
            .fold(1e-9f64, f64::max);
        for g in &p.pwi_components {
            let mut label_cell = format!("{}（<code>{}</code>）", esc(&g.label_zh), esc(&g.key));
            if g.key == "???" {
                label_cell = "未识别标签（<code>???</code>，原始未命名/子项桶）".to_string();
            }
            let cross_txt = {
                let expected_metric = match g.key.as_str() {
                    "scrn" => "power.use.screen".to_string(),
                    "cell" => "power.use.cell".to_string(),
                    "phone" => "power.use.phone".to_string(),
                    "wifi" => "power.use.wifi".to_string(),
                    "idle" => "power.use.idle".to_string(),
                    "unacc" => "power.use.unaccounted".to_string(),
                    other => format!("power.use.{other}"),
                };
                match power_use_named.get(&expected_metric) {
                    Some(v) if (v - g.total_mah).abs() <= 0.05 => {
                        format!(
                            "一致（<code>{expected_metric}</code> 同为 {}）",
                            esc(&fmt_mah_smart(*v))
                        )
                    }
                    Some(v) => format!(
                        "数值不同：<code>{expected_metric}</code> = {}",
                        esc(&fmt_mah_smart(*v))
                    ),
                    None => {
                        "—（canonical 未单列对应 power.use.* 项，值仍来自原始 pwi 行）".to_string()
                    }
                }
            };
            h.push_str(&format!(
                "<tr><td>{label_cell}</td><td><div>{total}</div>{bar}</td><td>{cnt}</td><td>{cross}</td></tr>",
                total = esc(&g.total_text),
                bar = inline_bar_html(g.total_mah / max_pwi * 100.0, "#8b5cf6"),
                cnt = g.row_count,
                cross = cross_txt,
            ));
        }
        h.push_str("</tbody></table></div>");
        let pwi_unacc = p
            .pwi_components
            .iter()
            .find(|g| g.key == "unacc")
            .map(|g| g.total_mah);
        let pwi_wifi = p
            .pwi_components
            .iter()
            .find(|g| g.key == "wifi")
            .map(|g| g.total_mah);
        let g_wifi = c
            .power
            .estimated_power
            .section
            .as_ref()
            .and_then(|sec| sec.global_components.iter().find(|comp| comp.key == "wifi"))
            .map(|comp| comp.mah);
        let channel_example = match (pwi_unacc, pwi_wifi, g_wifi) {
            (Some(un), Some(pw), Some(gw)) => format!(
                "以当前日志读数为例：pwi unacc 为 {}、pwi wifi 为 {}，而文本段 Global wifi 为 {}——同一名义类别在两个通道上数值差异显著时，反映的是模型归集/分摊通道差异而非解析错误。",
                fmt_mah_smart(un),
                fmt_mah_smart(pw),
                fmt_mah_smart(gw)
            ),
            _ => "当前日志中对应分项存在缺失或单边未列出，两通道数值不可逐项强行对齐。".to_string(),
        };
        let channel_help_body = format!(
            "<p class=\"pv2-note\">二者都是日志真实字段，但来自 BatteryStats 两条不同的模型汇总输出通道：pwi 具名行是 checkin 的 System.PowerUseItem 汇总（含 unacc 未归因桶与比例分摊），下方文本段 Estimated power use 的 Global 是文本 dump 的硬件分量树。{channel_example}这属于设备端模型层的归集/分摊差异，不可把两表相加或把任一方当成实测值。若看具体哪些应用耗电，优先看上方 pwi uid 行排名与各窗口行为证据；若看硬件大类构成，参考下方文本段 Global 并注意其 Estimated 属性。</p>"
        );
        h.push_str("</details>");
        h.push_str(&help_block(
            "? pwi 具名系统项为什么和下方文本段 Global 分量数值不同？",
            &channel_help_body,
        ));
    }
    h.push_str("</div>"); // close cum card

    // 6. Estimated power use (mAh) 段：亮灭屏堆叠 + UID 分量堆叠
    h.push_str("<div class=\"pv2-card\" id=\"pv2-est-section\"><h3 style=\"margin-top:0\">Estimated power use (mAh) 文本段（AOSP 设备端模型分量）</h3>");
    h.push_str(&format!(
        "<p class=\"pv2-note\">{}</p>",
        esc(&p.estimated_power.note)
    ));
    if let Some(sec) = &p.estimated_power.section {
        let global_sum_mah: f64 = sec.global_components.iter().map(|c| c.mah).sum();
        h.push_str("<div class=\"pv2-kpis\">");
        for (lab, val_txt, sub_txt) in [
            (
                "标称 / 设计容量（power_profile）".to_string(),
                p.capacity_used_mah
                    .map(fmt_mah_smart)
                    .unwrap_or_else(|| "—".into()),
                "pws battery_capacity_mah · 标称基准".to_string(),
            ),
            (
                "本段 Global 主分量合计".to_string(),
                format_mah(global_sum_mah),
                format!(
                    "{} 个硬件主分量相加（自洽校验）",
                    sec.global_components.len()
                ),
            ),
            (
                "checkin pws 模型算耗（对照）".to_string(),
                pws_computed_txt.clone().unwrap_or_else(|| "—".into()),
                "power.summary computed_power_mah".to_string(),
            ),
        ] {
            h.push_str(&format!(
                "<div class=\"pv2-kpi\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\">{}</div><div class=\"pv2-kpi-sub\">{}</div></div>",
                esc(&lab), esc(&val_txt), esc(&sub_txt)
            ));
        }
        h.push_str("</div>");
        let raw_cap_txt = sec
            .raw_capacity_line
            .as_deref()
            .unwrap_or("（原文未含 Capacity 行）");
        let (diverged, reasons) = estimated_header_divergence(
            sec.capacity_mah,
            sec.computed_drain_mah,
            p.capacity_used_mah,
            pws_computed_mah,
        );
        let hcap_txt = sec
            .capacity_mah
            .map(fmt_mah_smart)
            .unwrap_or_else(|| "—".into());
        let hcd_txt = sec
            .computed_drain_mah
            .map(fmt_mah_smart)
            .unwrap_or_else(|| "—".into());
        if diverged {
            h.push_str(&format!(
                "<p class=\"pv2-note\" data-est-header-status=\"diverged\"><strong>行首汇总与参考口径显著偏离（未提升为上方 KPI）：</strong>原文本行首汇总为 <code>{}</code>（行首 Capacity 解析值 {}、Computed drain 解析值 {}）。偏离依据：{}。因此上方 KPI 改列标称容量、Global 分量合计（{}）与 checkin pws 模型算耗作交叉对照，而不直接采用行首汇总；下方 Global 与 UID 分量仍逐项摘自日志原文（Estimated 模型估算、非实测，未按行首值修改），各 UID 子分量未单列时长显示「—」（不补 0）。</p>",
                esc(raw_cap_txt),
                esc(&hcap_txt),
                esc(&hcd_txt),
                esc(&reasons.join("；")),
                esc(&format_mah(global_sum_mah))
            ));
        } else {
            let ref_state = if sec.capacity_mah.is_some()
                && (p.capacity_used_mah.is_some() || pws_computed_mah.is_some())
            {
                "已检参考项未触发显著偏离判据"
            } else {
                "参考口径不完整，仅完成已有项对照"
            };
            h.push_str(&format!(
                "<p class=\"pv2-note\" data-est-header-status=\"within_threshold\"><strong>行首汇总数值对照：</strong>原文本行首汇总为 <code>{}</code>（行首 Capacity 解析值 {}、Computed drain 解析值 {}）；{}（判据：Capacity 偏离标称容量 &lt;0.3 倍或 &gt;3.0 倍，或 Computed drain 与 pws 模型算耗相差 &gt;2 倍且绝对差 ≥50 mAh）。上方 KPI 仍列标称容量、pws 模型算耗与本段 Global 合计（{}）供独立对照；下方 Global 与 UID 分量逐项摘自日志原文（Estimated 模型估算、非实测），各 UID 子分量未单列时长显示「—」（不补 0）。</p>",
                esc(raw_cap_txt),
                esc(&hcap_txt),
                esc(&hcd_txt),
                ref_state,
                esc(&format_mah(global_sum_mah))
            ));
        }

        // 颜色映射：按 Global 主分量顺序分配 key→颜色（堆叠一致）
        let mut key_order: Vec<String> = sec
            .global_components
            .iter()
            .map(|c| c.key.clone())
            .collect();
        for b in &sec.global_by_mode {
            for comp in &b.components {
                if !key_order.contains(&comp.key) {
                    key_order.push(comp.key.clone());
                }
            }
        }
        let color_of = |key: &str| -> String {
            let idx = key_order.iter().position(|k| k == key).unwrap_or(0);
            color_at(idx).to_string()
        };

        // 亮屏 vs 灭屏 Doze 堆叠条（只取不含冒号主分量）
        let mode_specs: [(&str, &str); 3] = [
            ("on battery, screen on", "在电池上 · 亮屏"),
            ("on battery, screen off/doze", "在电池上 · 灭屏/Doze"),
            ("not on battery, screen on", "未在电池上（充电中）· 亮屏"),
        ];
        let mut mode_rows: Vec<(String, Vec<StackSeg>)> = Vec::new();
        for (mt, label_zh) in mode_specs {
            if let Some(b) = sec.global_by_mode.iter().find(|b| b.title == mt) {
                let segs: Vec<StackSeg> = b
                    .components
                    .iter()
                    .map(|comp| StackSeg {
                        label: unit_zh_name(&comp.key).to_string(),
                        value: comp.mah.max(0.0),
                        value_text: format_mah(comp.mah),
                        color: color_of(&comp.key),
                    })
                    .collect();
                if !segs.is_empty() {
                    mode_rows.push((label_zh.to_string(), segs));
                }
            }
        }
        if !mode_rows.is_empty() {
            h.push_str("<details class=\"pv2-details\"><summary>亮屏 vs 灭屏/Doze vs 充电中 硬件耗电构成（点击展开）</summary>");
            h.push_str(&stacked_hbar_svg(
                "pw-mode-stack",
                "各状态硬件分量 mAh 堆叠",
                "mAh",
                &mode_rows,
                1080,
                false,
            ));
            // 各块合计 mAh 对照小表
            h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>状态块</th><th>主分量合计 mAh</th><th>Top 分量（mAh）</th></tr></thead><tbody>");
            for (lab, segs) in &mode_rows {
                let sum: f64 = segs.iter().map(|s| s.value).sum();
                let top_desc: String = {
                    // 从原块取真实 label 与 value（避免 label 只有中文重复）
                    let src = match lab.as_str() {
                        "在电池上 · 亮屏" => "on battery, screen on",
                        "在电池上 · 灭屏/Doze" => "on battery, screen off/doze",
                        _ => "not on battery, screen on",
                    };
                    sec.global_by_mode
                        .iter()
                        .find(|b| b.title == src)
                        .map(|b| {
                            let mut cs: Vec<_> = b.components.iter().collect();
                            cs.sort_by(|a, b| {
                                b.mah
                                    .partial_cmp(&a.mah)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            });
                            cs.into_iter()
                                .take(3)
                                .map(|x| format!("{} {}", unit_zh_name(&x.key), format_mah(x.mah)))
                                .collect::<Vec<_>>()
                                .join("、")
                        })
                        .unwrap_or_default()
                };
                h.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                    esc(lab),
                    esc(&format_mah(sum)),
                    esc(&top_desc)
                ));
            }
            h.push_str("</tbody></table></div></details>");
        }

        // Global 分量 mAh（内联条形与数值同行，含 apps 与时长列，不做减法假设）
        if !sec.global_components.is_empty() {
            let mut gcs: Vec<_> = sec.global_components.iter().collect();
            gcs.sort_by(|a, b| {
                b.mah
                    .partial_cmp(&a.mah)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let max_gc = gcs.iter().map(|g| g.mah).fold(1e-9f64, f64::max);
            h.push_str("<details class=\"pv2-details\"><summary>Global 各硬件分量 mAh 明细表（整机分量与其中 apps 分量对照，点击展开）</summary>");
            h.push_str("<p class=\"pv2-note\">说明：主列与 apps 列是「整机分量」与「其中应用部分」的关系（差额属于系统/内核/未按应用分摊部分），两者并列展示、不做简单减法归因；时长为该硬件分量在统计窗口内的工作时长原文换算。</p>");
            h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>硬件分量（中文 / 原始 key）</th><th>整机分量 mAh（含内联条形）</th><th>其中 apps mAh</th><th>持续时长</th></tr></thead><tbody>");
            for gc in &gcs {
                let apps_txt = gc
                    .apps_mah
                    .map(fmt_mah_smart)
                    .unwrap_or_else(|| "未单列".to_string());
                let dur_txt = gc
                    .duration_ms
                    .map(format_duration_ms)
                    .unwrap_or_else(|| "—".to_string());
                h.push_str(&format!(
                    "<tr><td>{label}（<code>{key}</code>）</td><td><div>{mah}</div>{bar}</td><td>{apps}</td><td>{dur}</td></tr>",
                    label = esc(unit_zh_name(&gc.key)),
                    key = esc(&gc.key),
                    mah = esc(&fmt_mah_smart(gc.mah)),
                    bar = inline_bar_html(gc.mah / max_gc * 100.0, "#8b5cf6"),
                    apps = esc(&apps_txt),
                    dur = esc(&dur_txt),
                ));
            }
            h.push_str("</tbody></table></div></details>");
        }

        // UID 分量堆叠排行（解析器已读取 UID 行内括号分量，图表与 15 行详情一一对应）
        if !sec.uid_rows.is_empty() {
            let mut sorted_uids: Vec<_> = sec.uid_rows.iter().collect();
            // P2-2：total_mah=None 显式排最后（不补假 0），Some 按降序。
            sorted_uids.sort_by(|a, b| {
                let av = a.total_mah.unwrap_or(f64::NEG_INFINITY);
                let bv = b.total_mah.unwrap_or(f64::NEG_INFINITY);
                bv.partial_cmp(&av)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.uid.cmp(&b.uid))
            });
            // P2-2：无行首总量（None）的行不参与堆叠排行（不对 None 画假 0 条），单独注记 N/A。
            let none_total_n = sorted_uids.iter().filter(|u| u.total_mah.is_none()).count();
            let ranked_uids: Vec<_> = sorted_uids
                .iter()
                .filter(|u| u.total_mah.is_some())
                .collect();
            let mut uid_rows_svg: Vec<(String, Vec<StackSeg>)> = Vec::new();
            for u in ranked_uids.iter().take(15) {
                let mut comps: Vec<_> = u.components.iter().collect();
                comps.sort_by(|a, b| {
                    b.mah
                        .partial_cmp(&a.mah)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let segs: Vec<StackSeg> = comps
                    .iter()
                    .filter(|comp| comp.mah > 0.0)
                    .map(|comp| StackSeg {
                        label: unit_zh_name(&comp.key).to_string(),
                        value: comp.mah.max(0.0),
                        value_text: fmt_mah_smart(comp.mah),
                        color: color_of(&comp.key),
                    })
                    .collect();
                let short_name = p
                    .est_uid_labels
                    .get(&u.uid)
                    .map(|s| short_text(s, 24))
                    .unwrap_or_else(|| u.uid_raw.clone());
                uid_rows_svg.push((format!("uid {} · {}", u.uid, short_name), segs));
            }
            h.push_str("<details class=\"pv2-details\"><summary>Top 15 UID 硬件分量堆叠图（按 UID 行首总 mAh 排序，点击展开）</summary>");
            h.push_str("<p class=\"pv2-note\">每行左侧为 UID 与包名简称（左对齐），横条自左向右堆叠各非零主分量（颜色见图例），条尾数值即该 UID 非零主分量合计 mAh（与条紧邻、不隔空留白）。堆叠只取不含 `:` 的主分量（`cpu:fg` 等子键不重复相加）；UID 括号明细常与行首总 mAh 存在原文三位有效数字舍入差。`pwi` checkin 与本段是两次 dumpsys，累计值有秒级微差，分别展示不跨源相加。</p>");
            h.push_str(&stacked_hbar_svg(
                "pw-uid-stack",
                "Top 15 UID 分量 mAh 堆叠",
                "mAh",
                &uid_rows_svg,
                1080,
                false,
            ));
            if none_total_n > 0 {
                h.push_str(&format!(
                    "<p class=\"pv2-note\">其中 {none_total_n} 行无行首总量（N/A），未参与堆叠排行（不补假 0）。</p>"
                ));
            }
            h.push_str("</details>");
        }
        if p.estimated_power.skipped_uid_rows > 0 {
            h.push_str(&format!(
                "<p class=\"pv2-note\">畸形/无法解析 UID 行 {} 条已跳过登记（未强行解析）。</p>",
                p.estimated_power.skipped_uid_rows
            ));
        }
    }
    h.push_str("</div>"); // close est card

    h.push_str("</div>\n</section>");
    h
}

fn snapshot_card_html(sw: &SnapshotWindowView, is_total: bool) -> String {
    let dom_id = if is_total {
        "snap-win-total".to_string()
    } else {
        sw.card_dom_id.clone()
    };
    let mut h = format!(
        "<div class=\"pv2-card\" id=\"{dom_id}\" data-snap-card=\"1\" data-sort-mah=\"{sm}\" data-sort-rate=\"{sr}\" data-from-us=\"{from}\">",
        sm = sw.sort_mah_milli,
        sr = sw.sort_rate_milli,
        from = sw.from_us.unwrap_or(0)
    );
    let title = if is_total {
        "全程（total_delta，首→末）".to_string()
    } else {
        format!("快照窗 {}（{}）", sw.index, sw.kind)
    };
    h.push_str(&format!(
        "<details class=\"pv2-snap-fold\"><summary class=\"pv2-dw-sum\"><div class=\"pv2-dw-sum-main\"><span class=\"pv2-dw-snap-tag\">{title}</span><span class=\"pv2-dw-range\">{range}</span></div><div class=\"pv2-dw-sum-ov\"><span class=\"pv2-dw-chip\">窗长 {dur}</span><span class=\"pv2-dw-chip\">{sum_m}</span><span class=\"pv2-dw-chip\">{rate}</span><span class=\"pv2-badge {st_cls}\">{status}</span></div></summary><div class=\"pv2-dw-body\">",
        range = esc(&sw.range_text),
        st_cls = if sw.is_ok { "pv2-b-ok" } else { "pv2-b-warn" },
        status = esc(&sw.status),
        dur = esc(&sw.duration_text),
        sum_m = esc(&sw.sum_mah_text),
        rate = esc(&sw.avg_rate_text),
    ));
    if sw.is_ok && !sw.rows.is_empty() {
        let items: Vec<HBarItem> = sw
            .rows
            .iter()
            .take(10)
            .map(|r| HBarItem {
                label: short_text(&r.label, 22),
                sub_label: format!("uid {}", r.uid),
                value: r.mah,
                value_text: r.mah_text.clone(),
                color: if r.is_negative {
                    "#d97706".to_string()
                } else {
                    "#2f81f7".to_string()
                },
            })
            .collect();
        h.push_str(&hbar_svg(
            &format!("chart-{dom_id}"),
            "快照窗 Top per-app mAh delta",
            &items,
            980,
        ));
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>名次</th><th>应用</th><th>窗内 delta mAh</th><th>小时率</th><th>注记</th></tr></thead><tbody>");
        for r in sw.rows.iter().take(30) {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                r.rank,
                esc(&r.label),
                esc(&r.mah_text),
                esc(&r.rate_text),
                if r.is_negative {
                    "<span class=\"pv2-badge pv2-b-warn\">重分摊</span>"
                } else {
                    ""
                }
            ));
        }
        h.push_str("</tbody></table></div>");
    }
    h.push_str(&format!(
        "<p class=\"pv2-note\">{}</p></div></details>",
        esc(&sw.note)
    ));
    h
}

const POWER_BILINGUAL_CSS: &str = "<style>.pv2-root .pv2-power-en { display:none; } html[lang=\"en\"] .pv2-root .pv2-power-zh { display:none; } html[lang=\"en\"] .pv2-root .pv2-power-en { display:inline; }</style>";

fn power_bi(zh: &str, en: &str) -> String {
    format!(
        "<span data-i18n-skip=\"1\"><span class=\"pv2-power-zh\">{}</span><span class=\"pv2-power-en\">{}</span></span>",
        esc(zh),
        esc(en)
    )
}

fn drain_window_card(
    w: &DrainWindowView,
    non_charge_first8: &[&DrainWindowView],
    bridge_attached: bool,
    has_vendor: bool,
    base_span_ms: i64,
    initial_ov_seq: usize,
) -> String {
    let mut h = format!(
        "<div class=\"pv2-card pv2-dw-card\" id=\"{cid}\" data-dw-card=\"1\" data-tiers=\"{tiers}\" data-charge-dom=\"{cd}\" data-rank-int=\"{rk}\" data-from-us=\"{fu}\" data-sort-ma=\"{sma}\" data-sort-mah=\"{smah}\" data-sort-pcth=\"{spct}\" data-sort-dur=\"{sdur}\">",
        cid = esc(&w.card_dom_id),
        tiers = esc(&w.tiers.join(" ")),
        cd = if w.charge_dominant { "1" } else { "0" },
        rk = w.rank_by_intensity,
        fu = w.from_us,
        sma = w.intensity_sort_milli,
        smah = w.mah_sort_milli,
        spct = w.pcth_sort_milli,
        sdur = w.to_us.saturating_sub(w.from_us),
    );
    let mut badges = String::new();
    if !w.charge_dominant {
        badges.push_str(&format!(
            "<span class=\"pv2-badge pv2-b-estimated\">强度 #{}</span>",
            w.rank_by_intensity
        ));
    } else {
        badges.push_str("<span class=\"pv2-badge pv2-b-warn\">插电/充电主导（默认隐藏）</span>");
    }
    if initial_ov_seq > 0 {
        badges.push_str(&format!(
            "<span class=\"pv2-badge pv2-b-derived\" data-dw-seq-badge=\"1\">图注 #{initial_ov_seq}</span>"
        ));
    } else {
        badges.push_str("<span class=\"pv2-badge pv2-b-derived\" data-dw-seq-badge=\"1\" style=\"display:none\"></span>");
    }
    let qcls = if w.quality_label == "高" {
        "pv2-b-ok"
    } else {
        "pv2-b-warn"
    };
    badges.push_str(&format!(
        "<span class=\"pv2-badge {qcls}\">观测质量：{}</span>",
        esc(&w.quality_label)
    ));
    if let Some(primary) = w.cards.first() {
        badges.push_str(&nature_badge(&primary.nature));
    }

    let from_part = w
        .range_with_sec_text
        .split(" → ")
        .next()
        .unwrap_or(&w.range_with_sec_text);
    let to_part = w.range_with_sec_text.split(" → ").nth(1).unwrap_or("");
    let (drop_key, drop_val, drop_tip) = match w.cards.first() {
        Some(m) => {
            let k = if m.label.contains("充入") {
                "充入"
            } else {
                "掉电"
            };
            (
                k,
                m.value_text.clone(),
                format!("{} · {}", m.label, m.source_tag),
            )
        }
        None => ("掉电", "—".to_string(), "时段掉电".to_string()),
    };
    let mut ov_chips = format!(
        "<span class=\"pv2-dw-chip pv2-dw-chip-main\" title=\"{tip}\"><span class=\"pv2-dw-chip-k\">{k}</span><strong class=\"pv2-dw-chip-v\">{v}</strong></span>",
        tip = esc(&drop_tip),
        k = drop_key,
        v = esc(&drop_val)
    );
    if let Some(sc) = w.cards.iter().find(|c| c.label.starts_with("SOC")) {
        ov_chips.push_str(&format!(
            "<span class=\"pv2-dw-chip\" title=\"{tip}\"><span class=\"pv2-dw-chip-k\">SOC</span><span class=\"pv2-dw-chip-v\">{v}</span></span>",
            tip = esc(&format!("{} · {}", sc.label, sc.source_tag)), v = esc(&sc.value_text)
        ));
    }
    if let Some(sc) = w.cards.iter().find(|c| c.label == "亮屏占比") {
        ov_chips.push_str(&format!(
            "<span class=\"pv2-dw-chip\" title=\"{tip}\"><span class=\"pv2-dw-chip-k\">亮屏</span><span class=\"pv2-dw-chip-v\">{v}</span></span>",
            tip = esc(&format!("{} · {}", sc.label, sc.source_tag)), v = esc(&sc.value_text)
        ));
    }
    let charge_tag = if w.charge_dominant {
        "<span class=\"pv2-badge pv2-b-warn\">充电主导</span>"
    } else {
        ""
    };
    let seq_txt = if initial_ov_seq > 0 {
        format!("#{initial_ov_seq}")
    } else {
        String::new()
    };
    let seq_style = if initial_ov_seq > 0 {
        ""
    } else {
        " style=\"display:none\""
    };
    h.push_str(&format!(
        "<details class=\"pv2-dw-fold\"><summary class=\"pv2-dw-sum\"><div class=\"pv2-dw-sum-main\"><span class=\"pv2-dw-seqnum\" data-dw-seqnum=\"1\"{seq_style} title=\"当前显示顺序编号（与概览图编号一一对应）\">{seq_txt}</span><span class=\"pv2-dw-range\">{from_t} → {to_t}</span><span class=\"pv2-dw-dur\">时长 {dur}</span>{charge_tag}</div><div class=\"pv2-dw-sum-ov\"><span class=\"pv2-dw-ov-caption\">耗电概览</span>{ov_chips}<span class=\"pv2-dw-badges\">{badges}</span></div></summary><div class=\"pv2-dw-body\">",
        seq_style = seq_style,
        seq_txt = esc(&seq_txt),
        from_t = esc(from_part),
        to_t = esc(to_part),
        dur = esc(&w.duration_text),
        charge_tag = charge_tag,
        ov_chips = ov_chips,
        badges = badges,
    ));
    h.push_str(&format!(
        "<p class=\"pv2-sub-note\">报告时区完整时分秒 · 库仑计样本 {n} 点（中位间隔 {md}） · 观测覆盖 {cov} · 强度名次 #{rk}（同池内排序序号）</p>",
        n = w.sample_count,
        md = esc(&w.median_dt_text),
        cov = esc(&w.coverage_pct_text),
        rk = w.rank_by_intensity,
    ));

    // 指标卡数值带（不含估算平均电流）
    h.push_str("<div class=\"pv2-mstrip\">");
    for m in &w.cards {
        let nb = match m.nature.as_str() {
            "measured" => "pv2-b-measured",
            "estimated" => "pv2-b-estimated",
            "vendor_reported" => "pv2-b-vendor",
            _ => "pv2-b-derived",
        };
        h.push_str(&format!(
            "<div class=\"pv2-metric\"><div class=\"pv2-metric-label\">{}<span class=\"pv2-badge {nb}\">{}</span></div><div class=\"pv2-metric-val\">{}</div><div class=\"pv2-metric-sub\">{}</div></div>",
            esc(&m.label), esc(&m.nature), esc(&m.value_text), esc(&m.source_tag)
        ));
    }
    h.push_str("</div>");

    // 局部曲线 SVG + 图顶亮灭屏状态线图例
    h.push_str(&w.context_svg);
    let curve_kind_txt = if w.cards.first().map(|m| m.label.as_str()) == Some("时段净充入") {
        "自窗口起点净充入 mAh（端点归零）"
    } else {
        "自窗口起点累计掉电 mAh（端点归零）"
    };
    if !w.screen_on_note_text.is_empty() {
        h.push_str(&format!(
            "<p class=\"pv2-note\"><span class=\"pv2-scr-swatch\"></span><strong>图顶红色横条 = 亮屏 · 无色 = 灭屏</strong>（按时间分布绘制于图顶部，悬停红条看该段起止） · {} · 曲线 = {}</p>",
            esc(&w.screen_on_note_text),
            esc(curve_kind_txt)
        ));
    } else {
        h.push_str(&format!(
            "<p class=\"pv2-sub-note\">曲线 = {}；本窗口未获取 S 亮屏状态区间。</p>",
            esc(curve_kind_txt)
        ));
    }

    // 两栏：左应用行为榜 + 右上下文
    h.push_str("<div class=\"pv2-grid-2\">");
    h.push_str("<div><h4>窗内应用活动排名（实测行为指标 · 非 mAh）</h4>");
    h.push_str("<div class=\"pv2-toolbar\" style=\"padding:5px 8px\">");
    h.push_str("<select class=\"pv2-select pv2-app-sort\" title=\"排序字段（全部为窗内实测行为指标；非 mAh）\"><option value=\"hold\" selected>按唤醒锁持有时长</option><option value=\"cov\">按持锁覆盖占比</option><option value=\"job\">按 Job 运行时长</option><option value=\"jobc\">按 Job 运行次数</option><option value=\"wake\">按唤醒 Ewa 次数</option><option value=\"etw\">按临时白名单次数</option>");
    if w.cpu_col_show {
        h.push_str("<option value=\"cpu\">按 CPU 时间</option>");
    }
    h.push_str("</select>");
    h.push_str("<select class=\"pv2-select pv2-app-filter\"><option value=\"all\" selected>全部 UID</option><option value=\"app\">隐藏系统提示 UID</option></select></div>");
    h.push_str("<details class=\"pv2-help-details\"><summary title=\"应用活动排名指标说明\">? 应用活动排名各列与“—”含义</summary><div class=\"pv2-help-body\"><p class=\"pv2-note\">本区是<b>窗内实测行为指标</b>（来自 history 事件/状态与 CPU 桶），用于找值得下钻的耗电线索，<b>不是 per-UID mAh 归因</b>；窗内 per-UID 估算耗电请看页内“Estimated power use”文本段/pwi 表。<br><b>持锁时长</b>：窗内 tag 分段持锁时长累计（非独占单锁、非 checkin 累计；&lt;0.5s 记“—”）。<b>覆盖占比</b>：该 UID 各持锁分段在窗内合并后的覆盖时长 ÷ 窗口时长（重叠只算一次；&lt;50ms 记“—”）。<b>Job</b>：窗内 Job 运行时长与次数（按窗内重叠折算）。<b>唤醒 Ewa</b>：窗内 App Processor wakeup（进入）次数，不是物理唤醒源。<b>临时白名单</b>：窗内 Etw 进入次数（系统临时放宽后台限制的事件；不含退出 Etw -），与后台被放行/耗电风险相关，不是耗电量。<b>CPU 时间</b>：Dcpu 桶按窗口重叠比例折算的 UID CPU 时间（ms）。<b>“—”= 窗内无该指标观测或低于阈值，不补 0</b>；某行可能因 Job/唤醒/白名单/CPU 活动入榜而并无持锁记录。Ewa/Etw/CPU 等指标覆盖范围取决于日志是否包含对应 history 事件。</p></div></details>");
    if !w.cpu_col_show && !w.cpu_disabled_note.is_empty() {
        h.push_str(&format!(
            "<p class=\"pv2-sub-note\">{}</p>",
            esc(&w.cpu_disabled_note)
        ));
    }
    let cpu_th = if w.cpu_col_show {
        "<th>CPU 时间</th>"
    } else {
        ""
    };
    h.push_str(&format!("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>#</th><th>应用 / UID</th><th title=\"窗内 tag 分段持锁时长（history w 位 tag 观察分段累计，非独占单锁、非 checkin 累计）\">持锁时长</th><th title=\"该 UID 窗内 tag 分段合并覆盖时长 ÷ 窗口时长\">覆盖占比</th><th title=\"窗内 Job 运行时长/次数、唤醒 Ewa 进入次数、临时白名单 Etw 进入次数（仅列非零项；均为实测行为指标，非 mAh；— 表示无观测）\">Job / 唤醒 / 白名单（仅列非零项）</th>{cpu_th}</tr></thead><tbody class=\"pv2-app-tbody\">"));
    for (ri, r) in w.app_rows.iter().enumerate() {
        let extra = ri >= 10;
        let row_style = if extra { " style=\"display:none\"" } else { "" };
        let extra_attr = if extra { "1" } else { "0" };
        let sys_badge = if r.is_system_hint {
            "<span class=\"pv2-badge\">系统提示</span>"
        } else {
            ""
        };
        h.push_str(&format!(
            "<tr{row_style} data-extra=\"{ex}\" data-k-hold=\"{kh}\" data-k-cov=\"{kcov}\" data-k-job=\"{kj}\" data-k-jobc=\"{kjc}\" data-k-cpu=\"{kc}\" data-k-wake=\"{kw}\" data-k-etw=\"{ke}\" data-sys=\"{ds}\" data-uid-num=\"{un}\">",
            row_style = row_style, ex = extra_attr, kh = r.sort_hold_milli, kj = r.sort_job_milli, kc = r.sort_cpu_ms,
            kw = r.sort_wake, ke = r.sort_etw, ds = if r.is_system_hint { "1" } else { "0" }, un = r.uid,
            kcov = (r.coverage_pct * 1000.0).round() as i64, kjc = r.job_count,
        ));
        let tlock_html = if r.top_lock != "—" {
            format!(
                "<br><span class=\"pv2-muted\" title=\"{full_lock}\" style=\"word-break:break-all\">{short_lock}</span>",
                full_lock = esc(&r.top_lock),
                short_lock = esc(&short_text(&r.top_lock, 32))
            )
        } else {
            String::new()
        };
        h.push_str(&format!(
            "<td>{}</td><td title=\"{fnames}\"><strong>{name}</strong><br><span class=\"pv2-muted\">{uid_txt}</span>{sys_badge}{tlock_html}</td>",
            ri + 1,
            fnames = esc(&r.full_names_text),
            name = esc(&r.display_name),
            uid_txt = esc(&r.uid_text),
            sys_badge = sys_badge,
            tlock_html = tlock_html,
        ));
        let mut act_parts: Vec<String> = Vec::new();
        if r.job_count > 0 || r.job_min > 0.0 {
            act_parts.push(r.job_text.clone());
        }
        if r.wakeup_count > 0 {
            act_parts.push(format!("唤醒 {} 次", r.wakeup_count));
        }
        if r.etw_count > 0 {
            act_parts.push(format!("白名单 {} 次", r.etw_count));
        }
        let act_cell = if act_parts.is_empty() {
            "—".to_string()
        } else {
            act_parts.join("<br>")
        };
        let bar_html = if r.hold_ms > 0 {
            format!(
                "<div class=\"pv2-bar-outer\"><div class=\"pv2-bar-inner\" style=\"width:{bw:.1}%;background:#2f81f7\"></div></div>",
                bw = r.bar_width_pct
            )
        } else {
            String::new()
        };
        h.push_str(&format!(
            "<td style=\"white-space:nowrap\">{ht}{bar_html}</td><td style=\"white-space:nowrap\">{cov}</td><td>{act}</td>",
            ht = esc(&r.hold_text), bar_html = bar_html, cov = esc(&r.coverage_text),
            act = act_cell,
        ));
        if w.cpu_col_show {
            h.push_str(&format!("<td>{}</td>", esc(&r.cpu_text)));
        }
        h.push_str("</tr>");
    }
    h.push_str("</tbody></table></div>");
    if w.app_rows.len() > 10 {
        h.push_str(&format!(
            "<button type=\"button\" class=\"pv2-btn\" data-toggle-rest=\"1\" data-rest-count=\"{}\">展开其余 {} 个 UID</button>",
            w.app_rows.len() - 10, w.app_rows.len() - 10
        ));
    }
    if !w.app_rows_omitted_note.is_empty() {
        h.push_str(&format!(
            "<p class=\"pv2-sub-note\">{}</p>",
            esc(&w.app_rows_omitted_note)
        ));
    }
    h.push_str("</div>"); // left

    // 右：先综合多源证据，再保留锁名与唤醒原因下钻。
    h.push_str("<div><h4>为什么耗电（窗内上下文证据）</h4>");
    h.push_str(
        "<div class=\"pv2-card\" style=\"padding:8px;margin:0 0 8px\" data-power-causes=\"1\">",
    );
    h.push_str(&format!(
        "<p class=\"pv2-note\" style=\"margin-top:0\"><strong>{}</strong><br>{}</p>",
        power_bi("本窗候选原因", "Candidate factors in this window"),
        power_bi(
            "按观测覆盖与记录强度排序；表示时段相关证据，不是 mAh 拆分或确定因果。",
            "Ranked by observed coverage and signal strength; these are correlations, not mAh attribution or proof of causality."
        )
    ));
    if w.causes.is_empty() {
        h.push_str(&format!(
            "<p class=\"pv2-muted\">{}</p>",
            power_bi(
                "本窗暂无可展示的已观测活动信号；未记录不等于未发生。",
                "No observed activity signals are available for this window; absence of records is not proof of inactivity."
            )
        ));
    }
    for cause in &w.causes {
        h.push_str(&format!(
            "<div data-cause-key=\"{}\" style=\"margin:7px 0\"><div class=\"pv2-head-row\" style=\"margin-bottom:2px\"><strong>{}</strong>{}</div><p class=\"pv2-sub-note\" style=\"margin:0\">{}</p></div>",
            esc(&cause.key),
            power_bi(&cause.label_zh, &cause.label_en),
            nature_badge(&cause.nature),
            power_bi(&cause.detail_zh, &cause.detail_en),
        ));
    }
    h.push_str("</div>");
    if !w.evidence.is_empty() {
        h.push_str("<details class=\"pv2-details\" data-power-evidence=\"1\"><summary>");
        h.push_str(&power_bi(
            &format!("本窗证据明细（{} 项）", w.evidence.len()),
            &format!(
                "Observed evidence in this window ({} items)",
                w.evidence.len()
            ),
        ));
        h.push_str("</summary>");
        for row in &w.evidence {
            h.push_str(&format!(
                "<div data-evidence-key=\"{}\" style=\"margin:6px 0\"><div class=\"pv2-head-row\" style=\"margin-bottom:1px\"><strong>{}</strong><span class=\"pv2-muted\">{} · {}</span></div><div class=\"pv2-sub-note\">{}</div></div>",
                esc(&row.key),
                power_bi(&row.label_zh, &row.label_en),
                esc(&row.source_tag),
                esc(&row.nature),
                power_bi(&row.value_zh, &row.value_en),
            ));
        }
        h.push_str("</details>");
    }
    h.push_str("<p class=\"pv2-note\"><strong>唤醒锁名 Top5（history w 位 tag 观察分段窗内累计 · 非独占单锁持有）</strong></p>");
    h.push_str("<p class=\"pv2-sub-note\">口径说明：此处按 history w 全局位的闭合 tag 观察分段累计窗内重叠（未闭合不外推），不等于 checkin partial_time_msec（分摊时间）或 partial_total_duration_msec（非分摊实际总时长，since-reset 累计），也不等于 w 全局位总时长（并发合并）。单锁权威累计见 Timeline 内 Userspace Wakelocks checkin 表。</p>");
    if w.lock_rows.is_empty() {
        h.push_str("<p class=\"pv2-muted\">窗内无 ≥1 秒的已闭合 w 位 tag 观察分段</p>");
    }
    for (name, val, wp) in &w.lock_rows {
        let wpv: f64 = wp.parse().unwrap_or(0.0);
        h.push_str(&format!(
            "<div style=\"margin:6px 0;cursor:help\" title=\"{t} — 窗内累计持有 {v}\"><div class=\"pv2-head-row\" style=\"margin-bottom:0;gap:6px\"><span class=\"pv2-wrap-full\">{n}</span><strong style=\"white-space:nowrap\">{v}</strong></div><div class=\"pv2-bar-outer\"><div class=\"pv2-bar-inner\" style=\"width:{w:.1}%;background:#d97706\"></div></div></div>",
            t = esc(name), n = esc(name), v = esc(val), w = wpv,
        ));
    }
    if !w.lock_rows_omitted_note.is_empty() {
        h.push_str(&format!(
            "<p class=\"pv2-sub-note\">{}</p>",
            esc(&w.lock_rows_omitted_note)
        ));
    }
    h.push_str("<p class=\"pv2-note\" style=\"margin-top:8px\"><strong>唤醒原因 wr Top5（全机上下文 · 完整字符串换行显示，悬停整行提示）</strong></p>");
    if w.wakeup_rows.is_empty() {
        h.push_str("<p class=\"pv2-muted\">本窗口内未记录 wr 唤醒原因事件</p>");
    }
    for (name, val, wp) in &w.wakeup_rows {
        let wpv: f64 = wp.parse().unwrap_or(0.0);
        h.push_str(&format!(
            "<div style=\"margin:5px 0;cursor:help\" title=\"{t} — 窗内记录 {v}\"><div class=\"pv2-head-row\" style=\"margin-bottom:0;gap:6px\"><span class=\"pv2-wrap-full\">{n}</span><strong style=\"white-space:nowrap\">{v}</strong></div><div class=\"pv2-bar-outer\"><div class=\"pv2-bar-inner\" style=\"width:{w:.1}%;background:#0d9488\"></div></div></div>",
            t = esc(name), n = esc(name), v = esc(val), w = wpv,
        ));
    }
    h.push_str("<div class=\"pv2-kpis\" style=\"margin-top:8px\">");
    for (k, v) in &w.state_context {
        h.push_str(&format!(
            "<div class=\"pv2-kpi\" style=\"padding:5px 8px\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\" style=\"font-size:13px\">{}</div></div>",
            esc(k), esc(v)
        ));
    }
    h.push_str("</div></div></div>"); // right + grid

    // per-app mAh 诚信口径区
    h.push_str(&format!(
        "<p class=\"pv2-note\"><strong>时段 per-app mAh 口径：</strong>{}</p>",
        esc(&w.per_app_mah_note)
    ));
    if let Some(rows) = &w.per_app_mah_rows {
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>#</th><th>应用</th><th>窗内 mAh delta（Estimated）</th><th>mAh/h</th></tr></thead><tbody>");
        for r in rows.iter().take(20) {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                r.rank,
                esc(&r.label),
                esc(&r.mah_text),
                esc(&r.rate_text)
            ));
        }
        h.push_str("</tbody></table></div>");
    }
    if !w.overlap_snapshot_indices.is_empty() && w.per_app_mah_rows.is_none() {
        h.push_str("<div style=\"margin:6px 0\">");
        for idx in w.overlap_snapshot_indices.iter().take(6) {
            h.push_str(&format!(
                "<button type=\"button\" class=\"pv2-btn\" data-v2-goto=\"power\" data-v2-anchor=\"snap-win-{idx}\">查看相交快照窗 #{idx} mAh</button> "
            ));
        }
        h.push_str("</div>");
    }

    // 联动操作行（在耗电页，不在 Timeline 内）
    h.push_str("<div class=\"pv2-toolbar\" style=\"margin-bottom:0\">");
    h.push_str("<button type=\"button\" class=\"pv2-btn\" data-tl-open=\"1\">打开 Timeline（不改缩放）</button>");
    if bridge_attached {
        h.push_str(&format!(
            "<button type=\"button\" class=\"pv2-btn\" data-tl-focus=\"1\" data-tl-focus-from-ms=\"{fm}\" data-tl-focus-to-ms=\"{tm}\" data-ctx-label=\"{lbl}\"{nw}>在 Timeline 聚焦此窗</button><span class=\"pv2-tl-msg pv2-muted\"></span>",
            fm = w.from_ms_for_timeline,
            tm = w.to_ms_for_timeline,
            lbl = esc(&format!("放电时段 #{}：{}（报告时区）", w.rank_by_intensity, w.range_with_sec_text)),
            nw = if w.to_ms_for_timeline > w.from_ms_for_timeline && (w.to_ms_for_timeline - w.from_ms_for_timeline).saturating_mul(512) < base_span_ms { " data-narrow-warn=\"1\"" } else { "" },
        ));
    }
    if has_vendor {
        let vpos = non_charge_first8
            .iter()
            .position(|nw| nw.window_id == w.window_id);
        if let Some(vi) = vpos {
            h.push_str(&format!(
                "<button type=\"button\" class=\"pv2-btn\" data-v2-goto=\"vendor\" data-vendor-preset=\"dw:{vi}\">在 Vendor 查看该时段曲线</button>"
            ));
        } else {
            h.push_str("<button type=\"button\" class=\"pv2-btn\" data-v2-goto=\"vendor\">查看 Vendor 曲线</button>");
        }
    }
    h.push_str("</div>");

    // 原始区间精确值（位于已默认折叠的卡片详情体内，直接列出便于审计）
    h.push_str(&format!(
        "<p class=\"pv2-sub-note\" style=\"margin:8px 0 0\">原始区间时间戳与排序整数（µs / milli）：from_us={} · to_us={} · intensity_sort_milli={} · mah_sort_milli={} · pcth_sort_milli={}</p></div></details>",
        w.from_us, w.to_us, w.intensity_sort_milli, w.mah_sort_milli, w.pcth_sort_milli
    ));
    h.push_str("</div>");
    h
}

// ---------------------------------------------------------------------------
// Capabilities
// ---------------------------------------------------------------------------

fn reason_zh(code: Option<&str>) -> String {
    match code {
        None => "能力完整或无需附加说明".to_string(),
        Some("VERSION_UNREGISTERED") => {
            "该字段布局版本未登记，按登记规则处理（未强行猜列）".to_string()
        }
        Some("UNSUPPORTED_VERSION") => "报告版本不在该能力的支持范围内".to_string(),
        Some("PARTIAL_DATA") => "部分数据缺失或解析不完整".to_string(),
        Some("INSUFFICIENT_SAMPLES") => "有效样本不足，未产出结果".to_string(),
        Some("DERIVED_COMPUTATION") => "由工具规则派生计算".to_string(),
        Some("VENDOR_EXTENSION") => "厂商扩展旁路数据（独立声明）".to_string(),
        Some(other) => format!("登记原因码：{other}"),
    }
}

pub(crate) fn capabilities_section(c: &PanelsCtx<'_>) -> String {
    let mut h = String::from(
        "<section id=\"tab-capabilities\">\n<div class=\"pv2-root\" id=\"pv2-mod-cap\">\n<h2>模块 · 解析能力矩阵（Capabilities）</h2>\n",
    );
    h.push_str(&cap_mod_nav(c));
    h.push_str(&explain_card(
        "解析器对这份 bugreport 各数据字段的“支持程度清单”（capabilities/v1 类别级 + capability-detail/v1 字段级）：哪些字段完整解析、哪些部分解析、哪些不支持。",
        "排查“为什么某项指标没有数值/显示不全”的分析者和工具开发者。它不是耗电数据本身，而是数据完整度与可信边界的说明。",
        "间接帮助：当你发现某类耗电指标缺失（如某个传感器/蓝牙分量没有值）时，先来这里确认是解析器按登记规则主动跳过（未猜列、未补 0），而不是把缺失误当成 0 耗电。",
        "状态含义：完整（Complete）= 按已登记布局完整解析；部分（Partial）= 部分字段或部分条目未满足解析门；不支持（Unsupported）= 布局版本未登记或不在支持范围（附原登记原因码，如 VERSION_UNREGISTERED）。",
    ));
    h.push_str("<p class=\"pv2-note\">状态已映射为中文：完整 Complete / 部分 Partial / 不支持 Unsupported。部分与不支持项不伪造数值，原因用中文解释并保留原登记码。</p>");

    // 领域分组堆叠条
    let mut domain_counts: BTreeMap<String, BTreeMap<&str, usize>> = BTreeMap::new();
    if let Some(d) = c.detail {
        for e in &d.entries {
            *domain_counts
                .entry(e.name.clone())
                .or_default()
                .entry(status_key(&e.status))
                .or_default() += 1;
        }
    } else {
        for e in &c.caps.capabilities {
            *domain_counts
                .entry(e.name.clone())
                .or_default()
                .entry(status_key(&e.status))
                .or_default() += 1;
        }
    }
    if !domain_counts.is_empty() {
        let labels = [
            ("complete", "完整"),
            ("partial", "部分"),
            ("unsupported", "不支持"),
        ];
        let rows: Vec<(String, Vec<StackSeg>)> = domain_counts
            .iter()
            .map(|(name, m)| {
                let segs: Vec<StackSeg> = labels
                    .iter()
                    .map(|(k, zh)| {
                        let cnt = m.get(k).copied().unwrap_or(0);
                        let col = if *k == "complete" {
                            "#16a34a"
                        } else if *k == "partial" {
                            "#d97706"
                        } else {
                            "#94a3b8"
                        };
                        StackSeg {
                            label: zh.to_string(),
                            value: cnt as f64,
                            value_text: format!("{cnt} 项"),
                            color: col.to_string(),
                        }
                    })
                    .collect();
                (
                    format!("{name}（共 {} 项）", m.values().sum::<usize>()),
                    segs,
                )
            })
            .collect();
        h.push_str(
            "<div class=\"pv2-card\"><h3 style=\"margin-top:0\">各领域能力状态 100% 构成</h3>",
        );
        h.push_str(&stacked_hbar_svg(
            "cap-health",
            "能力状态堆叠构成",
            "项数占比 %",
            &rows,
            1080,
            true,
        ));
        h.push_str("</div>");
    }

    let cap_total_rows = c
        .detail
        .map(|d| d.entries.len())
        .unwrap_or(c.caps.capabilities.len());
    h.push_str(&format!(
        "<details class=\"pv2-details\"><summary>能力与字段状态明细表（共 {cap_total_rows} 项，点击展开后可按状态筛选）</summary>"
    ));
    h.push_str("<div class=\"pv2-toolbar\">状态筛选：<button type=\"button\" class=\"pv2-chip pv2-on\" data-cap-chip=\"all\">全部</button><button type=\"button\" class=\"pv2-chip\" data-cap-chip=\"complete\">完整</button><button type=\"button\" class=\"pv2-chip\" data-cap-chip=\"partial\">部分</button><button type=\"button\" class=\"pv2-chip\" data-cap-chip=\"unsupported\">不支持</button></div>");

    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>能力 / 字段</th><th>状态</th><th>人话原因</th></tr></thead><tbody>");
    if let Some(d) = c.detail {
        for e in d.entries.iter() {
            let label = e
                .field
                .clone()
                .unwrap_or_else(|| format!("{}（类别级）", e.name));
            h.push_str(&format!(
                "<tr data-cap-row=\"1\" data-cap-status=\"{sk}\"><td title=\"{full}\">{lab}<br><span class=\"pv2-muted\">{nm}</span></td><td><span class=\"pv2-badge\">{zh}</span></td><td>{rzh}{raw}</td></tr>",
                sk = status_key(&e.status),
                full = esc(&label),
                lab = esc(&label),
                nm = esc(&e.name),
                zh = status_zh(&e.status),
                rzh = esc(&reason_zh(e.reason_code.as_deref())),
                raw = e.reason_code.as_ref().map(|rc| format!("<br><span class=\"pv2-muted\">原码：{}</span>", esc(rc))).unwrap_or_default(),
            ));
        }
    } else {
        for e in c.caps.capabilities.iter() {
            h.push_str(&format!(
                "<tr data-cap-row=\"1\" data-cap-status=\"{}\"><td>{}</td><td>{}</td><td>{}</td></tr>",
                status_key(&e.status), esc(&e.name), status_zh(&e.status), status_zh(&e.status)
            ));
        }
    }
    h.push_str("</tbody></table></div></details>");
    h.push_str(&format!(
        "<p class=\"pv2-note\">整体解析状态：{}（{}） · 类别级能力项 {} 项。</p>",
        status_zh(&c.caps.parse),
        format_args!("{:?}", c.caps.parse),
        c.caps.capabilities.len()
    ));
    h.push_str(&details_raw(
        "原始 capabilities / capability-detail 表（含 verified commit/anchor 与原始枚举串）",
        c.raw_inner
            .get("capabilities")
            .map(String::as_str)
            .unwrap_or(""),
    ));
    h.push_str("</div>\n</section>");
    h
}

// ---------------------------------------------------------------------------
// Series
// ---------------------------------------------------------------------------

pub(crate) fn series_section(c: &PanelsCtx<'_>) -> String {
    let mut h = String::from(
        "<section id=\"tab-series\">\n<div class=\"pv2-root\" id=\"pv2-mod-series\">\n<h2>模块 · 序列来源性质目录（Series）</h2>\n",
    );
    h.push_str(&cap_mod_nav(c));
    h.push_str(&explain_card(
        "时间序列的“来源身份证”目录（series-metadata/v1）：列出每条曲线/序列的 nature（来源性质）、解析器来源 adapter_ref 和 schema 指纹。",
        "需要确认“图上这条线是实测的还是估算的/厂商自报的”的分析者；普通看结论的用户一般不需要逐行阅读。",
        "避免误判耗电口径：Measured（设备观测）是系统记录的实测值；Estimated（模型估算）是按功率模型算出的估算耗电；VendorReported（厂商上报）来自厂商私有日志、未经工具独立校准；Derived（工具派生）是工具二次计算的序列。不同 nature 不能直接相加或当同一精度比较。",
        "本表只描述数据来源性质，不包含具体曲线数值；数值曲线请去「Timeline」或「耗电洞察」查看。",
    ));
    let mut n_cnt: BTreeMap<&str, usize> = BTreeMap::new();
    let mut fam_cnt: BTreeMap<String, usize> = BTreeMap::new();
    for s in &c.series_meta.series {
        let nk = match s.nature {
            SeriesNature::Measured => "Measured",
            SeriesNature::Estimated => "Estimated",
            SeriesNature::VendorReported => "VendorReported",
            SeriesNature::Derived => "Derived",
        };
        *n_cnt.entry(nk).or_default() += 1;
        let metric_part = s.series_id.split('|').next().unwrap_or(&s.series_id);
        let fam = metric_part
            .split('.')
            .next()
            .unwrap_or(metric_part)
            .to_string();
        *fam_cnt.entry(fam).or_default() += 1;
    }
    h.push_str("<div class=\"pv2-grid\">");
    if !n_cnt.is_empty() {
        let items: Vec<HBarItem> = n_cnt
            .iter()
            .map(|(k, v)| HBarItem {
                label: k.to_string(),
                sub_label: String::new(),
                value: *v as f64,
                value_text: format!("{v} 条"),
                color: crate::svg_charts::nature_color(match *k {
                    "Measured" => "measured",
                    "Estimated" => "estimated",
                    "VendorReported" => "vendor_reported",
                    _ => "derived",
                })
                .to_string(),
            })
            .collect();
        h.push_str(&format!(
            "<div class=\"pv2-card\"><h3 style=\"margin-top:0\">nature 构成</h3>{}</div>",
            hbar_svg("ser-nature", "nature 条数", &items, 760)
        ));
    }
    if !fam_cnt.is_empty() {
        let mut fv: Vec<_> = fam_cnt.into_iter().collect();
        fv.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let items: Vec<HBarItem> = fv
            .into_iter()
            .take(12)
            .map(|(k, v)| HBarItem {
                label: k,
                sub_label: String::new(),
                value: v as f64,
                value_text: format!("{v} 条"),
                color: "#2f81f7".into(),
            })
            .collect();
        h.push_str(&format!(
            "<div class=\"pv2-card\"><h3 style=\"margin-top:0\">指标族分布（Top 12）</h3>{}</div>",
            hbar_svg("ser-fam", "指标族分布", &items, 760)
        ));
    }
    h.push_str("</div>");

    h.push_str(&format!(
        "<details class=\"pv2-details\"><summary>序列来源性质明细表（共 {} 条，点击展开后可按 nature / 关键词过滤）</summary>",
        c.series_meta.series.len()
    ));
    h.push_str("<div class=\"pv2-toolbar\"><input type=\"search\" id=\"pv2-series-q\" class=\"pv2-input\" placeholder=\"过滤 series_id / metric / 来源…\">");
    h.push_str("<select id=\"pv2-series-n\" class=\"pv2-select\"><option value=\"all\">全部 nature</option><option value=\"measured\">measured 设备观测</option><option value=\"estimated\">estimated 模型估算</option><option value=\"vendor_reported\">vendor_reported 厂商上报</option><option value=\"derived\">derived 工具派生</option></select></div>");

    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>metric（主） / source（副）</th><th>nature（含义）</th><th>标注</th><th>adapter_ref</th><th>指纹（短）</th></tr></thead><tbody id=\"pv2-series-tbody\">");
    for s in &c.series_meta.series {
        let (low, zh, desc, mark) = match s.nature {
            SeriesNature::Measured => (
                "measured",
                "设备观测 Measured",
                "设备直接观测/记录",
                "measured 实测",
            ),
            SeriesNature::Estimated => (
                "estimated",
                "模型估算 Estimated",
                "模型计算估算·非实测",
                "模型估算",
            ),
            SeriesNature::VendorReported => (
                "vendor_reported",
                "厂商上报 VendorReported",
                "厂商上报·未独立校准",
                "厂商上报·未独立校准",
            ),
            SeriesNature::Derived => (
                "derived",
                "工具派生 Derived",
                "由其它观测工具派生",
                "工具派生",
            ),
        };
        let (metric_part, src_part) = s.series_id.split_once('|').unwrap_or((&s.series_id, ""));
        let fp_short: String = s.schema_fingerprint.chars().take(10).collect();
        h.push_str(&format!(
            "<tr data-nature=\"{low}\"><td><strong>{mp}</strong>{src}<br><span class=\"pv2-muted\">{sid}</span></td><td>{zh}<br><span class=\"pv2-muted\">{desc}</span></td><td>{mark}</td><td>{ad}</td><td title=\"{fp}\"><code>{fps}</code></td></tr>",
            low = low, mp = esc(metric_part),
            src = if src_part.is_empty() { String::new() } else { format!("<br><span class=\"pv2-muted\">{s}</span>", s = esc(src_part)) },
            sid = esc(&s.series_id), zh = zh, desc = desc, mark = mark, ad = esc(&s.adapter_ref), fp = esc(&s.schema_fingerprint), fps = esc(&fp_short),
        ));
    }
    h.push_str("</tbody></table></div></details>");
    h.push_str(&details_raw(
        "原始 series-metadata 全表（完整 schema_fingerprint）",
        c.raw_inner.get("series").map(String::as_str).unwrap_or(""),
    ));
    h.push_str("</div>\n</section>");
    h
}

// ---------------------------------------------------------------------------
// Evidence
// ---------------------------------------------------------------------------

pub(crate) fn evidence_section(c: &PanelsCtx<'_>) -> String {
    let tf = tf_of(c);
    let mut h = String::from(
        "<section id=\"tab-evidence\">\n<div class=\"pv2-root\">\n<h2>有限证据浏览（可读时间、单位值摘要）</h2>\n",
    );
    let limit = 200usize.min(c.records.len());
    let shown = &c.records[..limit];
    let mut metrics: BTreeSet<String> = BTreeSet::new();
    for r in c.records.iter().take(2000) {
        metrics.insert(r.order_key.metric_name.clone());
    }
    h.push_str("<div class=\"pv2-toolbar\"><input type=\"search\" id=\"pv2-ev-q\" class=\"pv2-input\" placeholder=\"过滤 metric / entity / 值摘要 / id…\">");
    h.push_str("<select id=\"pv2-ev-metric\" class=\"pv2-select\"><option value=\"all\">全部 metric</option>");
    for m in &metrics {
        h.push_str(&format!("<option value=\"{}\">{}</option>", esc(m), esc(m)));
    }
    h.push_str("</select></div>");
    h.push_str(&format!("<p class=\"pv2-note\">主表显示 canonical 序前 {limit} 条（总记录 {} 条）；wall_clock 按报告时区（{}）格式化，非墙上时钟显示相对时长与时钟域徽标（不把 elapsed 当 1970 日期）。完整原始 values 与过滤表见底部折叠区或 export --format ndjson。</p>", c.records.len(), esc(&c.power.tz_label)));

    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>record_id（短）</th><th>metric</th><th>entity</th><th>可读时间</th><th>值摘要（已格式化）</th></tr></thead><tbody id=\"pv2-ev-tbody\">");
    for r in shown {
        let rid = r.id.to_hex();
        let rid_short: String = rid.chars().take(10).collect();
        let t_text = match r.time {
            Some(tp) => {
                if tp.clock == bh_domain::time::Clock::WallClock {
                    format!("{} · wall_clock", tf.format_full(tp.value_us))
                } else {
                    format!(
                        "+{}（{}）",
                        format_duration_us(tp.value_us.max(0)),
                        crate::clock_tag(tp.clock)
                    )
                }
            }
            None => "—（无时间戳）".to_string(),
        };
        let ent = &r.order_key.entity_key.0;
        h.push_str(&format!(
            "<tr data-metric=\"{m}\"><td title=\"{rid}\"><code>{rids}</code></td><td>{m}</td><td title=\"{ent}\">{ents}</td><td>{t}</td><td>{summ}</td></tr>",
            m = esc(&r.order_key.metric_name), rid = rid, rids = esc(&rid_short), ent = esc(ent),
            ents = esc(&short_text(ent, 24)), t = esc(&t_text), summ = esc(&summarize_record_values(&r.values)),
        ));
    }
    h.push_str("</tbody></table></div>");
    h.push_str(&details_raw(
        "原始证据表（完整 record_id、原始 time 串、values JSON 与原过滤框）",
        c.raw_inner
            .get("evidence")
            .map(String::as_str)
            .unwrap_or(""),
    ));
    h.push_str("</div>\n</section>");
    h
}

// ---------------------------------------------------------------------------
// Findings（case findings/v1）
// ---------------------------------------------------------------------------

fn rule_title_zh(rule_id: &str) -> String {
    match rule_id {
        "A-FG-OFFSCREEN" => "灭屏下前台服务活跃",
        "B-DSG-RAPID" => "放电步快速掉电",
        "B-KWL-MAX" => "单次唤醒锁持有超长",
        "B-CHG-ANOMALY" => "充电电量回落异常",
        "A-KWL-LONG" => "唤醒锁长持有",
        "A-DOZE-SHARE" => "Doze 期间唤醒占比偏高",
        "B-APP-DRAIN" => "应用大值耗电速率异常",
        "B-KWL-SESSION" => "唤醒锁连续长持有会话",
        "B-DOZE-INTRUSION" => "Doze 休眠期内唤醒锁持有",
        "B-SCREEN-OFF-DRAIN" => "灭屏时段掉电速率偏高",
        "B-WAKEUP-STORM" => "唤醒事件密集聚簇（唤醒风暴）",
        other => other,
    }
    .to_string()
}

pub(crate) fn findings_section(c: &PanelsCtx<'_>) -> String {
    let f = c.findings;
    let mut h = String::from(
        "<section id=\"tab-findings\">\n<div class=\"pv2-root\" id=\"pv2-mod-findings\">\n<h2>模块 · 聚合记录规则信号（Findings）</h2>\n",
    );
    h.push_str(&find_mod_nav(c));
    let rule_total = f.rules.len();
    let skip_n = f.skipped.len();
    h.push_str(&explain_card(
        "基于 case 中的 checkin 聚合记录（records/v1）运行的固定阈值规则扫描（findings/v1，A/B 类规则）：例如“唤醒锁长持有”“Doze 期间唤醒占比偏高”“单次唤醒锁持有超长”等。",
        "想快速筛出值得进一步下钻线索的耗电分析者。注意：它与上方 B2 History 不同——Findings 看聚合累计表，B2 看逐条历史事件时间流。",
        "命中项给出观测值 vs 阈值的事实对比和关联记录，便于顺着 entity 去 Timeline 或耗电洞察核对；但阈值是启发式经验值，命中不等于因果定性。",
        &format!(
            "本次声明规则 {rule_total} 条，命中信号 {} 条，跳过（未评估）{skip_n} 条。“无异常信号”不等于“设备无异常”——跳过（INSUFFICIENT_SAMPLES）表示当前输入缺少该规则要求的 metric，规则根本没有执行比较（例如缺少 app.foreground、system.kernel_wakelock、app.wakelock 等逐条指标时相关规则只能跳过）。",
            f.findings.len()
        ),
    ));
    h.push_str("<p class=\"pv2-note\">启发式阈值 · 事实比较 · 非因果断言；观测值与阈值已按单位格式化，原始 JSON 在折叠区。</p>");

    let mut rc: BTreeMap<String, usize> = BTreeMap::new();
    for x in &f.findings {
        *rc.entry(x.rule_id.clone()).or_default() += 1;
    }
    if !rc.is_empty() {
        let items: Vec<HBarItem> = rc
            .iter()
            .map(|(k, v)| HBarItem {
                label: format!("{}（{k}）", rule_title_zh(k)),
                sub_label: String::new(),
                value: *v as f64,
                value_text: format!("{v} 条"),
                color: "#d97706".into(),
            })
            .collect();
        h.push_str(&hbar_svg(
            "f-rule-count",
            "异常信号按规则分布",
            &items,
            1080,
        ));
    } else {
        let items: Vec<HBarItem> = f
            .rules
            .iter()
            .take(12)
            .map(|r| HBarItem {
                label: rule_title_zh(&r.rule_id),
                sub_label: r.rule_id.clone(),
                value: 0.0,
                value_text: "0 命中（规则已评估）".into(),
                color: "#94a3b8".into(),
            })
            .collect();
        if !items.is_empty() {
            h.push_str(&hbar_svg(
                "f-rules-eval",
                "规则评估清单（本次 0 命中）",
                &items,
                1080,
            ));
        }
    }

    h.push_str(&format!(
        "<p class=\"pv2-note\">共 {} 条异常信号{} · 跳过规则 {} 条。</p>",
        f.findings.len(),
        if f.truncated {
            "（已达上限截断）"
        } else {
            ""
        },
        f.skipped.len()
    ));
    if f.findings.is_empty() {
        h.push_str("<div class=\"pv2-card\"><p class=\"pv2-note\">无异常信号（规则评估完成或未满足前置条件；见下方跳过规则说明）。</p></div>");
    }
    for x in &f.findings {
        let mut obs_pairs: Vec<(String, f64, String)> = Vec::new();
        for (k, v) in &x.observed {
            let fv = agg_f64(v);
            if fv.is_finite() {
                obs_pairs.push((k.clone(), fv, fmt_metric_value(k, fv)));
            }
        }
        let mut thr_map: Vec<(String, f64, String)> = Vec::new();
        for (k, v) in &x.threshold {
            let fv = agg_f64(v);
            if fv.is_finite() {
                thr_map.push((k.clone(), fv, fmt_metric_value(k, fv)));
            }
        }
        let mut bullet_rows: Vec<(String, f64, f64, String, String)> = Vec::new();
        for (ok, ov, ot) in &obs_pairs {
            if let Some((_, tv, tt)) = thr_map.iter().find(|(tk, _, _)| tk == ok) {
                if bullet_rows.len() < 3 {
                    bullet_rows.push((ok.clone(), *ov, *tv, ot.clone(), tt.clone()));
                }
            }
        }
        let ent_disp = if x.entity_key.is_empty() {
            "系统/全局"
        } else {
            &x.entity_key
        };
        h.push_str(&format!(
            "<div class=\"pv2-card\"><details class=\"pv2-find-fold\"><summary class=\"pv2-find-sum\"><div class=\"pv2-dw-sum-main\"><span class=\"pv2-win-title\">{zh}</span><span class=\"pv2-badge\">{rid}</span></div><div class=\"pv2-sub-note\">实体：{ent}</div></summary><div class=\"pv2-dw-body\">",
            zh = esc(&rule_title_zh(&x.rule_id)), rid = esc(&x.rule_id),
            ent = esc(ent_disp),
        ));
        h.push_str(&format!(
            "<p class=\"pv2-note\">finding_id：{fid} · 实体：{ent} · 指标：{metric}</p>",
            fid = esc(&x.finding_id),
            ent = esc(ent_disp),
            metric = esc(&x.metric_name)
        ));
        if !bullet_rows.is_empty() {
            h.push_str(&bullet_threshold_svg(
                &format!("b-{}", x.finding_id.replace('-', "")),
                "观测值 vs 阈值对比（竖线＝阈值）",
                &bullet_rows,
                980,
            ));
        }
        h.push_str("<div class=\"pv2-kpis\">");
        for (k, _, txt) in obs_pairs.iter().take(6) {
            let thr = thr_map
                .iter()
                .find(|(tk, _, _)| tk == k)
                .map(|(_, _, tt)| format!("阈值 {tt}"))
                .unwrap_or_else(|| "阈值 —".to_string());
            h.push_str(&format!(
                "<div class=\"pv2-kpi\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\" style=\"font-size:14px\">{}</div><div class=\"pv2-kpi-sub\">{}</div></div>",
                esc(k), esc(txt), esc(&thr)
            ));
        }
        h.push_str("</div>");
        if !c.power.windows.is_empty() {
            h.push_str("<button type=\"button\" class=\"pv2-btn\" data-v2-goto=\"power\">前往耗电洞察时段榜 →</button>");
        }
        h.push_str("</div></details></div>");
    }

    if !f.skipped.is_empty() {
        h.push_str("<details class=\"pv2-details\"><summary>未评估的跳过规则（前置条件不满足，显式登记）</summary><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>规则</th><th>原因码</th><th>说明</th></tr></thead><tbody>");
        for s in &f.skipped {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&s.rule_id),
                esc(&s.reason_code),
                esc(&s.detail)
            ));
        }
        h.push_str("</tbody></table></div></details>");
    }

    // 原始 finding_id / evidence_record_ids / JSON 合并说明放在主区一个折叠块（附原表 inner 一份）
    h.push_str(&details_raw(
        "原始 findings 表（finding_id、evidence_record_ids、原始 observed/threshold JSON）",
        f_raw_inner(c, "findings"),
    ));
    h.push_str("</div>\n</section>");
    h
}

fn f_raw_inner<'a>(c: &'a PanelsCtx<'a>, key: &str) -> &'a str {
    c.raw_inner.get(key).map(String::as_str).unwrap_or("")
}

// ---------------------------------------------------------------------------
// Read-time 页签（Job Pairs / B2 / JBC / CTF / GCF / AWL / FGS / WMCT）
// ---------------------------------------------------------------------------

fn entity_label(key: &str) -> String {
    if key.is_empty() {
        return "系统/空实体键".to_string();
    }
    let parts: Vec<&str> = key.split('|').collect();
    for p in &parts {
        if p.contains('.') && !p.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return p.to_string();
        }
    }
    parts
        .last()
        .filter(|p| !p.is_empty())
        .copied()
        .unwrap_or(key)
        .to_string()
}

fn entity_sub(key: &str) -> String {
    let parts: Vec<&str> = key.split('|').collect();
    if parts.first() == Some(&"uid") && parts.len() >= 3 {
        format!("app_id {} · user {}", parts[1], parts[2])
    } else if parts.len() >= 3 {
        format!("part1={} · user/后缀 {}", parts[1], parts[parts.len() - 1])
    } else {
        key.to_string()
    }
}

pub(crate) fn job_pairs_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.job_pairs?;
    let tf = tf_of(c);
    let mut h = String::from(
        "<section id=\"tab-job-pairs\">\n<div class=\"pv2-root\" id=\"pv2-mod-job-pairs\">\n<h2>模块 · 后台任务运行配对（Job Pairs）</h2>\n",
    );
    h.push_str(&job_mod_nav(c));
    h.push_str(&explain_card(
        "把 Android JobScheduler 的两类记录按（UID + Job 服务名）配对的结果：调度/运行侧统计（jb：跑了多久、跑了几次、后台跑了多久）与任务完成记录（jbc：任务结束及停止原因计数）。",
        "排查“后台任务频繁执行拖耗电”的分析者，以及需要核对调度与完成是否一致的开发者。",
        "后台 Job（WorkManager / JobScheduler 任务）是待机与夜间耗电的常见来源。这里直接给出“单任务累计运行时长”和“按实体（应用）聚合运行/后台时长”：某应用后台任务运行时间很长、次数很多，就值得去 Timeline 的 JobScheduler 泳道看它的执行时段与对应亮屏/唤醒情况。",
        &format!(
            "状态含义：paired=调度侧与完成侧都观测到；scheduled_only=只见调度/运行统计、未见完成记录；completion_only=只见完成记录、未见调度统计（常见于跨统计重置或进程被杀）；invalid=记录结构无效。read-time 临时计算，不写入 case；缺失侧显示原值/汇总而不补 0。统计窗口参考：{}（{}）。",
            stat_window_text(c, &tf),
            c.power.tz_label
        ),
    ));
    let s = &v.summary;
    h.push_str("<div class=\"pv2-kpis pv2-kpi-sm\">");
    for (l, val, sub) in [
        (
            "配对完整 (paired)",
            format_int_grouped(s.paired as i64),
            "调度与完成均观测到".to_string(),
        ),
        (
            "仅调度侧",
            format_int_grouped(s.scheduled_only as i64),
            "scheduled_only".to_string(),
        ),
        (
            "仅完成侧",
            format_int_grouped(s.completion_only as i64),
            "completion_only".to_string(),
        ),
        (
            "无效记录 (invalid)",
            format_int_grouped(s.invalid_only as i64),
            "invalid_only".to_string(),
        ),
        (
            "记录总数",
            format_int_grouped(v.rows.len() as i64),
            format!(
                "record_total {} · 合并组 {}",
                v.record_count, s.merged_groups
            ),
        ),
    ] {
        h.push_str(&format!(
            "<div class=\"pv2-kpi\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\" style=\"font-size:15px\">{}</div><div class=\"pv2-kpi-sub\">{}</div></div>",
            esc(l), esc(&val), esc(&sub)
        ));
    }
    h.push_str("</div>");

    let status_segs = vec![
        StackSeg {
            label: "paired".into(),
            value: s.paired as f64,
            value_text: format!("{} 组", s.paired),
            color: "#16a34a".into(),
        },
        StackSeg {
            label: "scheduled_only".into(),
            value: s.scheduled_only as f64,
            value_text: format!("{} 组", s.scheduled_only),
            color: "#d97706".into(),
        },
        StackSeg {
            label: "completion_only".into(),
            value: s.completion_only as f64,
            value_text: format!("{} 组", s.completion_only),
            color: "#2f81f7".into(),
        },
        StackSeg {
            label: "invalid_only".into(),
            value: s.invalid_only as f64,
            value_text: format!("{} 组", s.invalid_only),
            color: "#dc2626".into(),
        },
    ];
    h.push_str(&stacked_hbar_svg(
        "jp-status-stack",
        "配对状态构成（单条汇总）",
        "占比 %",
        &[("全部配对组".to_string(), status_segs)],
        1080,
        true,
    ));

    let mut timed: Vec<&crate::job_pairs::JobPairRow> =
        v.rows.iter().filter(|r| r.scheduled.is_some()).collect();
    timed.sort_by(|a, b| {
        let ta = a
            .scheduled
            .as_ref()
            .map(|x| x.total_time_msec)
            .unwrap_or(0.0);
        let tb = b
            .scheduled
            .as_ref()
            .map(|x| x.total_time_msec)
            .unwrap_or(0.0);
        tb.partial_cmp(&ta)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.record_id.cmp(&b.record_id))
    });

    let mut by_ent: BTreeMap<String, (f64, i64, u64)> = BTreeMap::new();
    for r in &v.rows {
        if let Some(sc) = &r.scheduled {
            let e = by_ent.entry(r.entity_key.clone()).or_insert((0.0, 0, 0));
            e.0 += sc.total_time_msec.max(0.0);
            e.1 += sc.background_time_msec.max(0);
            e.2 += 1;
        }
    }
    let mut ents: Vec<_> = by_ent.into_iter().collect();
    ents.sort_by(|a, b| {
        b.1 .0
            .partial_cmp(&a.1 .0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });

    h.push_str("<div class=\"pv2-toolbar\" style=\"margin-top:6px\">视图切换：<button type=\"button\" class=\"pv2-btn pv2-on\" data-v2-sview=\"ent\" data-v2-sgroup=\"jp\">按应用聚合运行时长</button><button type=\"button\" class=\"pv2-btn\" data-v2-sview=\"job\" data-v2-sgroup=\"jp\">单任务累计运行时长 Top</button></div>");

    // Sub-view 1: 按应用聚合（默认显示）
    h.push_str("<div data-v2-sbox=\"jp\" data-v2-sid=\"ent\">");
    if !ents.is_empty() {
        let items: Vec<HBarItem> = ents
            .iter()
            .take(10)
            .map(|(ent, (tot, bg, cnt))| HBarItem {
                label: entity_label(ent),
                sub_label: format!("后台 {} · {} 个 Job", format_duration_ms(*bg), cnt),
                value: *tot,
                value_text: format_duration_ms(tot.round() as i64),
                color: "#2f81f7".into(),
            })
            .collect();
        h.push_str("<div class=\"pv2-grid-2\">");
        h.push_str(&format!(
            "<div class=\"pv2-card\" style=\"margin-bottom:0\">{}</div>",
            hbar_svg_scaled(
                "jp-ent-top10",
                "按应用聚合累计运行 Top 10",
                &items,
                640,
                38,
                12.0
            )
        ));
        h.push_str("<div class=\"pv2-card\" style=\"margin-bottom:0\"><h4 style=\"margin-top:0\">按应用聚合运行时长（前 20）</h4><div class=\"pv2-table-wrap pv2-scroll-tbl\" style=\"margin:0;max-height:392px\"><table class=\"pv2-tbl\"><thead><tr><th>应用 / 实体</th><th>累计运行</th><th>其中后台</th><th>Job 数</th></tr></thead><tbody>");
        for (ent, (tot, bg, cnt)) in ents.iter().take(20) {
            h.push_str(&format!(
                "<tr><td title=\"{k}\">{lab}<br><span class=\"pv2-muted\">{sub}</span></td><td>{t}</td><td>{bg}</td><td>{cnt}</td></tr>",
                k = esc(ent),
                lab = esc(&entity_label(ent)),
                sub = esc(&entity_sub(ent)),
                t = format_duration_ms(tot.round() as i64),
                bg = format_duration_ms(*bg),
                cnt = cnt,
            ));
        }
        h.push_str("</tbody></table></div></div></div>");
    } else {
        h.push_str("<p class=\"pv2-note\">无带调度时长统计的 Job Pairs 行。</p>");
    }
    h.push_str("</div>");

    // Sub-view 2: 单任务 Top（默认隐藏，点击上方按钮切换）
    h.push_str("<div data-v2-sbox=\"jp\" data-v2-sid=\"job\" style=\"display:none\">");
    if !timed.is_empty() {
        let items: Vec<HBarItem> = timed
            .iter()
            .take(10)
            .map(|r| {
                let t = r
                    .scheduled
                    .as_ref()
                    .map(|x| x.total_time_msec)
                    .unwrap_or(0.0);
                let short_job = r
                    .job_path
                    .split('/')
                    .next_back()
                    .unwrap_or(&r.job_path)
                    .to_string();
                HBarItem {
                    label: entity_label(&r.entity_key),
                    sub_label: short_text(&short_job, 34),
                    value: t,
                    value_text: format_duration_ms(t.round() as i64),
                    color: "#0d9488".into(),
                }
            })
            .collect();
        h.push_str("<div class=\"pv2-grid-2\">");
        h.push_str(&format!(
            "<div class=\"pv2-card\" style=\"margin-bottom:0\">{}</div>",
            hbar_svg_scaled(
                "jp-top10",
                "单任务累计运行时长 Top 10",
                &items,
                640,
                38,
                12.0
            )
        ));
        h.push_str("<div class=\"pv2-card\" style=\"margin-bottom:0\"><h4 style=\"margin-top:0\">单任务累计运行时长明细（前 20）</h4><div class=\"pv2-table-wrap pv2-scroll-tbl\" style=\"margin:0;max-height:392px\"><table class=\"pv2-tbl\"><thead><tr><th>应用 / Job</th><th>累计运行</th><th>后台运行</th><th>次数</th></tr></thead><tbody>");
        for r in timed.iter().take(20) {
            let t = r
                .scheduled
                .as_ref()
                .map(|x| x.total_time_msec)
                .unwrap_or(0.0);
            let bg = r
                .scheduled
                .as_ref()
                .map(|x| x.background_time_msec)
                .unwrap_or(0)
                .max(0);
            let cnt_f = r.scheduled.as_ref().map(|x| x.count).unwrap_or(0.0);
            let short_job = r.job_path.split('/').next_back().unwrap_or(&r.job_path);
            h.push_str(&format!(
                "<tr><td title=\"{full}\"><strong>{ent}</strong><br><span class=\"pv2-muted pv2-wrap-full\">{job}</span></td><td>{t}</td><td>{bg}</td><td>{cnt}</td></tr>",
                full = esc(&r.job_path),
                ent = esc(&entity_label(&r.entity_key)),
                job = esc(&short_text(short_job, 34)),
                t = format_duration_ms(t.round() as i64),
                bg = format_duration_ms(bg),
                cnt = format_grouped_dec(cnt_f, 0, 0),
            ));
        }
        h.push_str("</tbody></table></div></div></div>");
    } else {
        h.push_str("<p class=\"pv2-note\">无单任务调度运行时长数据。</p>");
    }
    h.push_str("</div>");

    // canonical 明细：默认折叠的顶层 <details>（不嵌套在其他 details 内，不重复塞入 v1 原始大图表）
    let mut jp_rows_html = String::new();
    for (ri, r) in v.rows.iter().enumerate() {
        let (tt_raw, tt_txt, bg_raw, bg_txt, cnt_txt, bc_txt) = match &r.scheduled {
            Some(sc) => (
                format!("{:.0}", sc.total_time_msec),
                format_duration_ms(sc.total_time_msec.round() as i64),
                sc.background_time_msec.to_string(),
                format_duration_ms(sc.background_time_msec),
                format_grouped_dec(sc.count, 0, 0),
                sc.background_count.to_string(),
            ),
            None => (
                "~".to_string(),
                "—".to_string(),
                "~".to_string(),
                "—".to_string(),
                "—".to_string(),
                "—".to_string(),
            ),
        };
        let stop = if r.stop_reason_counts.is_empty() {
            "—".to_string()
        } else {
            r.stop_reason_counts
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        let short_job = r.job_path.split('/').next_back().unwrap_or(&r.job_path);
        jp_rows_html.push_str(&format!(
            "<tr><td>{idx}</td><td><code title=\"{rid}\">{rid_s}</code></td><td title=\"{ent_full}\"><strong>{ent}</strong><br><span class=\"pv2-muted\">{job}</span></td><td>{st}</td><td title=\"{t_raw} ms\">{tt}</td><td title=\"{b_raw} ms\">{bg}</td><td>{cnt} / {bc}（后台）</td><td>{stop}</td></tr>",
            idx = ri + 1,
            rid = esc(&r.record_id),
            rid_s = esc(&short_text(&r.record_id, 12)),
            ent_full = esc(&format!("{} · {}", r.entity_key, r.job_path)),
            ent = esc(&entity_label(&r.entity_key)),
            job = esc(&short_text(short_job, 30)),
            st = esc(&r.state),
            t_raw = tt_raw,
            tt = esc(&tt_txt),
            b_raw = bg_raw,
            bg = esc(&bg_txt),
            cnt = cnt_txt,
            bc = bc_txt,
            stop = esc(&stop),
        ));
    }
    h.push_str(&format!(
        "<details class=\"pv2-details\"><summary>canonical 明细（未截断：共 {n} 条）</summary><p class=\"pv2-sub-note\">默认折叠。点击上方标题展开全部 {n} 条配对行；原始毫秒整数见对应单元格 title（悬停），停止原因列为原始索引编号=次数（未映射码表时不猜测中文原因名）。source_mode={sm} · report_version={rv}。</p><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>#</th><th>record_id</th><th>应用 / Job</th><th>state</th><th>累计运行</th><th>后台运行</th><th>次数（含后台）</th><th>stop_reason_counts</th></tr></thead><tbody>{rows}</tbody></table></div></details>",
        n = v.rows.len(),
        sm = esc(&v.source_mode),
        rv = v.report_version.map(|x| x.to_string()).unwrap_or_else(|| "~".into()),
        rows = jp_rows_html,
    ));
    h.push_str("</div>\n</section>");
    Some(h)
}

pub(crate) fn b2_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.history_findings?;
    let mut h = String::from(
        "<section id=\"tab-history-findings\">\n<div class=\"pv2-root\" id=\"pv2-mod-b2\">\n<h2>模块 · 历史时序规则信号（B2 History）</h2>\n",
    );
    h.push_str(&find_mod_nav(c));
    h.push_str(&explain_card(
        "基于 batterystats 历史投影声明 6 条时序规则：默认评估 B-CHG-ANOMALY、B-DSG-RAPID、B-SCREEN-OFF-DRAIN（灭屏掉电速率）、B-WAKEUP-STORM（唤醒聚簇）；B-KWL-SESSION 与 B-DOZE-INTRUSION 两条锁区间规则默认跳过（RULE_PENDING_VALIDATION），显式开启 enabled=1 后也须通过 Ewl 流一致性门与 checkin app.wakelock 对账门。",
        "做待机掉电、夜间耗电、异常唤醒分析的人——这是本组里与“什么时候耗电/被谁唤醒”最直接相关的规则模块。",
        "长锁与 Doze 侵入结论不再直接采信 history w/Ewl 事件流配对：w 是系统全局嵌套位（裸 w= 只是 tag 观察），Ewl 裸值为起始快照且 +/- 受 mRecordAllHistory 门控。排查单锁长持有时请优先看 checkin Userspace Wakelocks 聚合表（partial_max_duration_msec / partial_total_duration_msec）与 Timeline 锁泳道对照。",
        "规则结果属于“启发式阈值下的事实比较”，不是因果判决；默认跳过的锁规则在下方「跳过规则与原因」及上方提示中给出明确 reason_code。开启的锁规则若出现跳行、重复 acquire、孤儿释放、池身份未解析或与 checkin 单次最长/累计矛盾，会整规则 skip 而不输出部分区间（未闭合会话绝不外推到窗末）。",
    ));
    h.push_str(&format!(
        "<p class=\"pv2-note\">观测 report_version={} · {} · 规则阈值与跳过原因透明展示。</p>",
        v.report_version,
        esc(&v.window.axis.clone().unwrap_or_else(|| "wall_clock".into()))
    ));
    let lock_skips: Vec<String> = v
        .skipped
        .iter()
        .filter(|s| s.rule_id == "B-KWL-SESSION" || s.rule_id == "B-DOZE-INTRUSION")
        .map(|s| format!("{}（{}）", s.rule_id, s.reason_code))
        .collect();
    if !lock_skips.is_empty() {
        h.push_str(&format!(
            "<p class=\"pv2-note\" id=\"pv2-b2-lock-skip-note\">锁区间规则未进入异常信号：{}。需完整跳过详情可展开下方「跳过规则与原因」。</p>",
            esc(&lock_skips.join(" · "))
        ));
    }
    let mut rc: BTreeMap<String, usize> = BTreeMap::new();
    for f in &v.findings {
        *rc.entry(f.rule_id.clone()).or_default() += 1;
    }
    let chart_rows: Vec<HBarItem> = if !rc.is_empty() {
        rc.iter()
            .map(|(k, n)| HBarItem {
                label: k.clone(),
                sub_label: String::new(),
                value: *n as f64,
                value_text: format!("{n} 条"),
                color: "#d97706".into(),
            })
            .collect()
    } else {
        let mut sc: BTreeMap<String, usize> = BTreeMap::new();
        for s in &v.skipped {
            *sc.entry(s.reason_code.clone()).or_default() += 1;
        }
        sc.into_iter()
            .map(|(k, n)| HBarItem {
                label: k,
                sub_label: "跳过原因".into(),
                value: n as f64,
                value_text: format!("{n} 条"),
                color: "#94a3b8".into(),
            })
            .collect()
    };
    if !chart_rows.is_empty() {
        h.push_str(&hbar_svg(
            "b2-rule-bars",
            "B2 规则命中/跳过计数",
            &chart_rows,
            1040,
        ));
    } else {
        let items: Vec<HBarItem> = v
            .rules
            .iter()
            .take(4)
            .map(|r| HBarItem {
                label: r.rule_id.clone(),
                sub_label: "规则声明".into(),
                value: 1.0,
                value_text: "已声明".into(),
                color: "#2f81f7".into(),
            })
            .collect();
        if !items.is_empty() {
            h.push_str(&hbar_svg("b2-rules-decl", "B2 声明规则", &items, 1040));
        }
    }

    for f in &v.findings {
        let mut kv_text: Vec<String> = Vec::new();
        let mut bullet: Vec<(String, f64, f64, String, String)> = Vec::new();
        for (k, v) in &f.observed {
            let fv = agg_f64(v);
            if !fv.is_finite() {
                continue;
            }
            let ot = fmt_metric_value(k, fv);
            kv_text.push(format!("{k}={ot}"));
            if let Some(tv) = f.threshold.get(k).map(agg_f64).filter(|x| x.is_finite()) {
                if bullet.len() < 2 {
                    bullet.push((k.clone(), fv, tv, ot.clone(), fmt_metric_value(k, tv)));
                }
            }
        }
        h.push_str(&format!(
            "<div class=\"pv2-card\"><details class=\"pv2-find-fold\"><summary class=\"pv2-find-sum\"><div class=\"pv2-dw-sum-main\"><span class=\"pv2-win-title\">{}</span><span class=\"pv2-badge\">{}</span></div><div class=\"pv2-sub-note\">实体：{} · 指标：{}</div></summary><div class=\"pv2-dw-body\">",
            esc(&rule_title_zh(&f.rule_id)), esc(&f.rule_id),
            esc(if f.entity_key.is_empty() { "系统" } else { &f.entity_key }), esc(&f.metric_name),
        ));
        h.push_str(&format!(
            "<p class=\"pv2-sub-note\">finding_id：{}</p>",
            esc(&f.finding_id)
        ));
        h.push_str(&format!(
            "<p class=\"pv2-note\">实体：{} · 指标：{} · nature={}</p>",
            esc(if f.entity_key.is_empty() {
                "系统"
            } else {
                &f.entity_key
            }),
            esc(&f.metric_name),
            esc(&f.nature)
        ));
        if !bullet.is_empty() {
            h.push_str(&bullet_threshold_svg(
                &format!("b2-{}", f.finding_id.replace('-', "")),
                "观测值 vs 阈值",
                &bullet,
                900,
            ));
        }
        if !kv_text.is_empty() {
            h.push_str(&format!("<p>{}</p>", esc(&kv_text.join(" · "))));
        }
        h.push_str("<div class=\"pv2-toolbar\" style=\"padding:5px 8px;margin-top:6px\"><button type=\"button\" class=\"pv2-btn\" data-v2-goto=\"power\">看耗电洞察时段 →</button><button type=\"button\" class=\"pv2-btn\" data-tl-open=\"1\">打开 Timeline（不改缩放）</button></div>");
        h.push_str("</div></details></div>");
    }
    if v.findings.is_empty() {
        h.push_str(
            "<p class=\"pv2-note\">B2 本次无异常命中（或全部规则跳过；见下方跳过原因）。</p>",
        );
    }
    if !v.skipped.is_empty() {
        h.push_str("<details class=\"pv2-details\"><summary>跳过规则与原因</summary><ul>");
        for s in &v.skipped {
            h.push_str(&format!(
                "<li>{} — {}：{}</li>",
                esc(&s.rule_id),
                esc(&s.reason_code),
                esc(&s.detail)
            ));
        }
        h.push_str("</ul></details>");
    }
    h.push_str(&details_raw(
        "原始 B2 History Findings 表与 evidence_record_ids",
        f_raw_inner(c, "history-findings"),
    ));
    h.push_str("</div>\n</section>");
    Some(h)
}

fn jbc_metric_zh(k: &str) -> &str {
    match k {
        "pair_coverage" => "配对覆盖率",
        "completion_validity" => "完成记录有效率",
        "completion_drop_ratio" => "完成记录丢弃比",
        "stop_reason_share" => "停止原因份额",
        "success_finish_share" => "成功完成份额",
        _ => k,
    }
}

pub(crate) fn jbc_section(c: &PanelsCtx<'_>) -> Option<String> {
    let d = c.jbc?;
    let mut h = String::from(
        "<section id=\"tab-jbc-diagnostics\">\n<div class=\"pv2-root\" id=\"pv2-mod-jbc\">\n<h2>模块 · 任务完成与停止原因诊断（JBC Diagnostics）</h2>\n",
    );
    h.push_str(&job_mod_nav(c));
    h.push_str(&explain_card(
        "Job Pairs 完成侧的统计诊断（jbc-diagnostics/v1，JBC = Job Battery Completion 完成记录）：汇总配对覆盖率、完成记录有效率/丢弃比，以及各“停止原因索引”出现的次数与占比。",
        "已经在看 Job Pairs、想进一步知道“这些后台任务是怎么结束的（正常完成、超时、配额限制、被系统取消等）”的分析者。",
        "间接帮助判断后台任务是否被频繁打断重启：如果某类任务大量因超时/异常原因结束，可能导致 JobScheduler 稍后重试、反复拉起进程，间接增加耗电。",
        "读数注意两点：① 下方“索引计数”统计的是各停止原因上的累计次数（同一任务组可有多次停止计数，因此计数合计可大于上方配对组数），占比分母为这些计数之和；② 若码表状态为 unresolved（当前固件的停止原因码数量/映射未在工具码表中登记），只能如实展示索引编号与占比，不能猜测它对应的中文原因名。",
    ));
    let ps = &d.pair_summary;
    h.push_str("<div class=\"pv2-kpis\">");
    for (l, v) in [
        (
            "配对记录总数",
            ps.paired + ps.scheduled_only + ps.completion_only + ps.invalid_only,
        ),
        ("paired", ps.paired),
        ("scheduled_only", ps.scheduled_only),
        ("completion_only", ps.completion_only),
        ("invalid_only", ps.invalid_only),
        ("merged_groups", ps.merged_groups),
    ] {
        h.push_str(&format!(
            "<div class=\"pv2-kpi\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\">{}</div></div>",
            esc(l), format_int_grouped(v as i64)
        ));
    }
    h.push_str("</div>");
    let ps_bar_items: Vec<HBarItem> = vec![
        HBarItem {
            label: "paired".into(),
            sub_label: "配对完整".into(),
            value: ps.paired as f64,
            value_text: format_int_grouped(ps.paired as i64),
            color: "#16a34a".into(),
        },
        HBarItem {
            label: "scheduled_only".into(),
            sub_label: "仅调度侧".into(),
            value: ps.scheduled_only as f64,
            value_text: format_int_grouped(ps.scheduled_only as i64),
            color: "#d97706".into(),
        },
        HBarItem {
            label: "completion_only".into(),
            sub_label: "仅完成侧".into(),
            value: ps.completion_only as f64,
            value_text: format_int_grouped(ps.completion_only as i64),
            color: "#2f81f7".into(),
        },
        HBarItem {
            label: "invalid_only".into(),
            sub_label: "无效".into(),
            value: ps.invalid_only as f64,
            value_text: format_int_grouped(ps.invalid_only as i64),
            color: "#dc2626".into(),
        },
        HBarItem {
            label: "merged_groups".into(),
            sub_label: "合并组".into(),
            value: ps.merged_groups as f64,
            value_text: format_int_grouped(ps.merged_groups as i64),
            color: "#8b5cf6".into(),
        },
        HBarItem {
            label: "dropped_completion_groups".into(),
            sub_label: "丢弃完成组".into(),
            value: ps.dropped_completion_groups as f64,
            value_text: format_int_grouped(ps.dropped_completion_groups as i64),
            color: "#6b7280".into(),
        },
    ];
    h.push_str("<h3>配对审计计数分布</h3>");
    h.push_str(&hbar_svg(
        "jbc-ps-bars",
        "JBC pair_summary 六项审计计数",
        &ps_bar_items,
        1080,
    ));
    h.push_str(&format!(
        "<p class=\"pv2-note\">码表状态：{}（K_obs={}） · 证据等级 code_table={} index_mapping={} metrics={} · 校准：{}（uncalibrated）</p>",
        esc(&d.table.state),
        d.table.k.map(|x| x.to_string()).unwrap_or_else(|| "—".into()),
        esc(&d.evidence_grade.code_table),
        esc(&d.evidence_grade.index_mapping),
        esc(&d.evidence_grade.metrics),
        esc(&d.calibration.state),
    ));
    if d.table.state != "resolved" {
        let reason = d.table.reason.as_deref().unwrap_or("未解析");
        h.push_str(&format!(
            "<div class=\"pv2-card\"><p class=\"pv2-note\"><strong>停止原因码表未解析，仅按索引计数显示，不猜中文名</strong>（state={}，原因：{reason}）。</p></div>",
            esc(&d.table.state), reason = esc(reason),
        ));
    }

    let items: Vec<HBarItem> = d
        .metrics
        .iter()
        .filter_map(|(k, m)| {
            m.ppm.map(|ppm| HBarItem {
                label: format!("{}（{k}）", jbc_metric_zh(k)),
                sub_label: format!(
                    "num={} / den={}",
                    m.num.map(|x| x.to_string()).unwrap_or_else(|| "—".into()),
                    m.den.map(|x| x.to_string()).unwrap_or_else(|| "—".into())
                ),
                value: (ppm as f64) / 10_000.0,
                value_text: format_ppm(ppm),
                color: "#2f81f7".into(),
            })
        })
        .collect();
    if !items.is_empty() {
        h.push_str("<h3>核心比例指标（ppm 已换算为可读百分比 %）</h3>");
        h.push_str(&hbar_svg("jbc-metrics", "JBC 比例指标 %", &items, 1080));
    }

    if !d.stop_reason_share.is_empty() {
        let resolved = d.table.state == "resolved";
        let bar_items: Vec<HBarItem> = d
            .stop_reason_share
            .iter()
            .map(|s| {
                let label = if resolved {
                    s.code
                        .as_deref()
                        .map(|code| format!("{code}（索引 {}）", s.index))
                        .unwrap_or_else(|| format!("索引 #{}", s.index))
                } else {
                    format!("索引 #{}", s.index)
                };
                HBarItem {
                    label: short_text(&label, 28),
                    sub_label: s
                        .ppm
                        .map(format_ppm)
                        .unwrap_or_else(|| "占比 —".to_string()),
                    value: s.count as f64,
                    value_text: format!("{} 次", format_int_grouped(s.count as i64)),
                    color: color_at(s.index as usize).to_string(),
                }
            })
            .collect();
        h.push_str("<h3>逐索引停止原因分布</h3>");
        h.push_str(&hbar_svg(
            "jbc-stop-idx",
            "停止原因索引计数",
            &bar_items,
            1080,
        ));
        h.push_str(&format!("<details class=\"pv2-details\"><summary>停止原因索引计数明细表（共 {} 项，点击展开）</summary><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>索引 / 码常量</th><th>计数</th><th>占比（%）</th><th>名称状态</th></tr></thead><tbody>", d.stop_reason_share.len()));
        for s in &d.stop_reason_share {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                if resolved {
                    esc(s.code.as_deref().unwrap_or("~"))
                } else {
                    format!("索引 #{}", s.index)
                },
                format_int_grouped(s.count as i64),
                esc(&s.ppm.map(format_ppm).unwrap_or_else(|| "—".into())),
                esc(&s.name_state),
            ));
        }
        h.push_str("</tbody></table></div></details>");
    }
    h.push_str(&details_raw(
        "原始 JBC 诊断输出（原始 ppm 整数与全部字段）",
        f_raw_inner(c, "jbc-diagnostics"),
    ));
    h.push_str("</div>\n</section>");
    Some(h)
}

fn freq_label(idx: u64, freq_map: &BTreeMap<u64, i64>) -> String {
    match freq_map.get(&idx) {
        Some(khz) => format!("{} MHz", format_grouped_dec(*khz as f64 / 1000.0, 1, 0)),
        None => format!("档位 #{idx}"),
    }
}

pub(crate) fn ctf_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.ctf?;
    let tf = tf_of(c);
    let mut freq_map: BTreeMap<u64, i64> = BTreeMap::new();
    if let Some(g) = c.gcf {
        for r in &g.rows {
            freq_map.entry(r.frequency_index).or_insert(r.freq_khz);
        }
    }
    let mut ent_freq: BTreeMap<String, BTreeMap<u64, (i64, i64)>> = BTreeMap::new(); // (total_ms, off_ms) — 只累加 Some 原值
    let mut ent_tot_has: BTreeMap<String, bool> = BTreeMap::new();
    let mut freq_idx_order: BTreeSet<u64> = BTreeSet::new();
    for r in &v.rows {
        freq_idx_order.insert(r.frequency_index);
        let e = ent_freq.entry(r.entity_key.clone()).or_default();
        let t = r.total_time_msec.unwrap_or(0).max(0);
        let o = r.screen_off_time_msec.unwrap_or(0).max(0);
        let slot = e.entry(r.frequency_index).or_insert((0, 0));
        slot.0 += t;
        slot.1 += o;
        if r.total_time_msec.is_some() {
            ent_tot_has.insert(r.entity_key.clone(), true);
        }
    }
    let mut ents: Vec<(String, i64, i64)> = ent_freq
        .iter()
        .map(|(k, m)| {
            let tt: i64 = m.values().map(|x| x.0).sum();
            let oo: i64 = m.values().map(|x| x.1).sum();
            (k.clone(), tt, oo)
        })
        .collect();
    ents.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let fi_vec: Vec<u64> = freq_idx_order.into_iter().collect();
    let color_for_fi = |fi: u64| -> String {
        let pos = fi_vec.iter().position(|x| *x == fi).unwrap_or(0);
        color_at(pos).to_string()
    };

    let mut h = String::from(
        "<section id=\"tab-ctf\">\n<div class=\"pv2-root\" id=\"pv2-mod-ctf\">\n<h2>模块 · 应用 CPU 频率驻留时间（CTF）</h2>\n",
    );
    h.push_str(&cpu_mod_nav(c));
    h.push_str(&explain_card(
        "按应用 / UID 统计的 CPU 频率驻留时长（app.cpu_freq_time）：在统计时间段内，每个应用分别在各档 CPU 频率上累计运行了多少毫秒（总驻留），其中在灭屏状态下累计运行了多少毫秒（灭屏驻留）。",
        "分析「哪个应用把 CPU 拉在高频档位上跑」的耗电分析者与系统调优工程师。注意它按应用拆分，不是按 CPU 核心（cpu0/cpu1…）拆分。",
        "同样运行 10 秒，跑在 500 MHz 和跑在 3,000 MHz 的功耗相差数倍。看某个应用的驻留时长是否集中在高 MHz 档位、以及灭屏驻留是否依然落在高档位，比只看总 CPU 时间更能发现高频耗电行为。",
        "时间口径：这是整段统计时间内的累计时长（没有逐秒变化曲线），统计时间段＝本次统计开始时刻（日志 bt.start_clock_time）至抓取报告时刻，具体起止见下方「统计时间段」一行。频率换算：CTF 的频率编号（frequency_index）与下方「CPU 支持的频率档位表（GCF）」里的编号一一对应。",
    ));
    h.push_str(&format!(
        "<p class=\"pv2-note\"><strong>统计时间段（累计归属区间）：</strong>{}（时区 {}）· {}。下方可切换「全部驻留」与「灭屏驻留」两种口径。</p>",
        esc(&stat_window_text(c, &tf)),
        esc(&c.power.tz_label),
        if freq_map.is_empty() {
            "缺少频率档位对照表（GCF），暂不能换算为 MHz（未匹配档位标「档位 #编号」）".to_string()
        } else {
            "频率值已按下方「CPU 支持的频率档位表」换算为 MHz 显示".to_string()
        }
    ));
    if v.rows.is_empty() {
        h.push_str("<p class=\"pv2-note\">无 CTF 行记录（空集显式展示）。</p>");
    } else {
        h.push_str("<div class=\"pv2-toolbar\">显示口径：<button type=\"button\" class=\"pv2-btn pv2-on\" data-v2-sview=\"all\" data-v2-sgroup=\"ctf\">全部驻留时长</button><button type=\"button\" class=\"pv2-btn\" data-v2-sview=\"off\" data-v2-sgroup=\"ctf\">灭屏驻留时长</button></div>");
        for scope in ["all", "off"] {
            let disp = if scope == "all" { "" } else { "display:none" };
            h.push_str(&format!(
                "<div data-v2-sbox=\"ctf\" data-v2-sid=\"{scope}\" style=\"{disp}\">"
            ));
            let mut stack_rows: Vec<(String, Vec<StackSeg>)> = Vec::new();
            for (ent, _, _) in ents.iter().take(10) {
                let m = &ent_freq[ent];
                let segs: Vec<StackSeg> = m
                    .iter()
                    .map(|(fi, (t, o))| {
                        let val = if scope == "all" { *t } else { *o };
                        StackSeg {
                            label: freq_label(*fi, &freq_map),
                            value: val as f64,
                            value_text: format_duration_ms(val),
                            color: color_for_fi(*fi),
                        }
                    })
                    .collect();
                stack_rows.push((short_text(&entity_label(ent), 22), segs));
            }
            if !stack_rows.is_empty() {
                let title = if scope == "all" {
                    "Top 10 实体 CPU 驻留时长按频率档位堆叠（全部）"
                } else {
                    "Top 10 实体灭屏驻留时长按频率档位堆叠"
                };
                h.push_str(&stacked_hbar_svg(
                    &format!("ctf-stack-{scope}"),
                    title,
                    "时长 ms 堆叠",
                    &stack_rows,
                    1080,
                    false,
                ));
            }
            h.push_str("</div>");
        }

        h.push_str("<details class=\"pv2-details\"><summary>应用 CPU 频率驻留明细表（前 20 个实体，点击展开）</summary><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>应用/实体</th><th>总驻留时长</th><th>灭屏驻留时长</th><th>驻留 Top3 档位（时长与占比）</th></tr></thead><tbody>");
        for (ent, tt, oo) in ents.iter().take(20) {
            let m = &ent_freq[ent];
            let mut fs: Vec<(u64, i64)> = m.iter().map(|(fi, (t, _))| (*fi, *t)).collect();
            fs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let tot_f: f64 = fs.iter().map(|x| x.1 as f64).sum();
            let top3: Vec<String> = fs
                .into_iter()
                .take(3)
                .map(|(fi, val)| {
                    let pct = if tot_f > 0.0 {
                        format_percent(val as f64 / tot_f * 100.0)
                    } else {
                        "—".into()
                    };
                    format!(
                        "{}：{}（{}）",
                        freq_label(fi, &freq_map),
                        format_duration_ms(val),
                        pct
                    )
                })
                .collect();
            h.push_str(&format!(
                "<tr><td title=\"{ek}\">{lab}<br><span class=\"pv2-muted\">{sub}</span></td><td>{tt}</td><td>{oo}</td><td>{top}</td></tr>",
                ek = esc(ent), lab = esc(&entity_label(ent)), sub = esc(&entity_sub(ent)),
                tt = format_duration_ms(*tt), oo = format_duration_ms(*oo), top = esc(&top3.join("；")),
            ));
        }
        h.push_str("</tbody></table></div></details>");
    }
    h.push_str(&details_raw(
        "原始 CTF 字段表（原始频率索引、msec 列与 record 属性）",
        f_raw_inner(c, "ctf"),
    ));
    h.push_str("</div>\n</section>");
    Some(h)
}

pub(crate) fn gcf_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.gcf?;
    let mut by_idx: BTreeMap<u64, i64> = BTreeMap::new();
    for r in &v.rows {
        by_idx.entry(r.frequency_index).or_insert(r.freq_khz);
    }
    let mut h = String::from(
        "<section id=\"tab-gcf\">\n<div class=\"pv2-root\" id=\"pv2-mod-gcf\">\n<h2>模块 · CPU 支持的频率档位表（GCF）</h2>\n",
    );
    h.push_str(&cpu_mod_nav(c));
    h.push_str(&explain_card(
        "CPU 支持的频率档位清单（GCF = Global CPU Frequency data，system.cpu_freq_table）：列出日志里每个频率编号（frequency_index）对应的频率值（kHz，页面已换算为 MHz）。它是一份静态查找表，供上方 CTF 把频率编号翻译成 MHz。",
        "需要核对「这台设备的 CPU 支持哪些频率档位」或把上方驻留统计里的频率编号换算成 MHz 的人。",
        "它只说明「有哪些频率档位可选」（频率越高通常功耗越大），本身不说明任何应用在什么时间跑了多少电；分析谁在耗电请看上方 CTF、Timeline 或耗电洞察。",
        "为什么没有时间段：原始 gcf 行（wire 格式 9,0,l,gcf,<频率×N>）只上报一串频率数值，不带生效起止时间或核心编号，因此它是静态档位表而非时间序列。同一 MHz 数值若重复出现，多为不同 CPU 簇各自频率表顺序拼接所致。",
    ));
    h.push_str(
        "<p class=\"pv2-note\">这是 CPU 支持的频率档位清单（静态对照表），不是实际运行频率的变化曲线，只回答「这台设备的 CPU 支持哪些频率档位」，并给上方「应用 CPU 频率驻留」里的频率编号提供 MHz 对照。</p>",
    );
    h.push_str(
        "<p class=\"pv2-sub-note\">为什么没有时间段：该列表本身不携带生效起止时间，所以这里不标注时间段；下方的「#数字」只是日志给每个频率值编的序号（frequency_index），用来和上方驻留表对号，不代表先后顺序或耗时。</p>",
    );

    let pairs: Vec<(u64, i64)> = by_idx.iter().map(|(k, v)| (*k, *v)).collect();
    if pairs.is_empty() {
        h.push_str("<p class=\"pv2-note\">无频率档位记录。</p>");
    } else {
        let min_khz = pairs.iter().map(|x| x.1).min().unwrap_or(0);
        let max_khz = pairs.iter().map(|x| x.1).max().unwrap_or(0);
        let min_idx = pairs.first().map(|x| x.0).unwrap_or(0);
        let max_idx = pairs.last().map(|x| x.0).unwrap_or(0);
        h.push_str(&format!(
            "<p class=\"pv2-note\" style=\"font-size:13px\">共 {} 个频率条目（编号 #{}–#{}），频率范围 {}–{} MHz（原始单位 kHz ÷ 1000）。</p>",
            pairs.len(),
            min_idx,
            max_idx,
            format_grouped_dec(min_khz as f64 / 1000.0, 1, 0),
            format_grouped_dec(max_khz as f64 / 1000.0, 1, 0),
        ));
        h.push_str("<div class=\"pv2-gcf-chips\">");
        for (idx, khz) in &pairs {
            let mhz_txt = format!("{} MHz", format_grouped_dec(*khz as f64 / 1000.0, 1, 0));
            h.push_str(&format!(
                "<span class=\"pv2-gcf-chip\" title=\"频率编号 #{idx} · 原始 {khz} kHz\"><span class=\"pv2-gcf-chip-idx\">#{idx}</span><span class=\"pv2-gcf-chip-mhz\">{mhz_txt}</span></span>",
                idx = idx,
                khz = khz,
                mhz_txt = esc(&mhz_txt),
            ));
        }
        h.push_str("</div>");
        h.push_str(&format!(
            "<details class=\"pv2-details\"><summary>频率编号 ↔ MHz 完整对照表（共 {} 项，点击展开；供精确检索编号）</summary><div style=\"max-height:420px;overflow:auto;border:1px solid #e2e8f0;border-radius:6px;margin-top:6px\"><table class=\"pv2-tbl\"><thead><tr><th>频率编号（frequency_index）</th><th>频率（MHz）</th><th>原始值（kHz）</th></tr></thead><tbody>",
            pairs.len()
        ));
        for (idx, khz) in &pairs {
            h.push_str(&format!(
                "<tr><td>#{idx}</td><td>{}</td><td>{}</td></tr>",
                format_grouped_dec(*khz as f64 / 1000.0, 1, 0),
                format_int_grouped(*khz),
                idx = idx,
            ));
        }
        h.push_str("</tbody></table></div></details>");
    }
    h.push_str(&details_raw(
        "原始 GCF 频率表（kHz 原值）",
        f_raw_inner(c, "gcf"),
    ));
    h.push_str("</div>\n</section>");
    Some(h)
}

pub(crate) fn awl_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.awl?;
    let tf = tf_of(c);
    let mut rows: Vec<_> = v.rows.iter().collect();
    rows.sort_by(|a, b| {
        b.total_time_msec
            .unwrap_or(0)
            .cmp(&a.total_time_msec.unwrap_or(0))
            .then_with(|| a.entity_key.cmp(&b.entity_key))
    });
    let mut h = String::from(
        "<section id=\"tab-awl\">\n<div class=\"pv2-root\" id=\"pv2-mod-awl\">\n<h2>模块 · 聚合唤醒锁（AWL）</h2>\n",
    );
    h.push_str(&lock_mod_nav(c));
    h.push_str(&explain_card(
        "聚合唤醒锁（AWL = Aggregated Wakelock，app.aggregated_wakelock）：系统按 UID/组件标签汇总记录的应用唤醒锁持有统计，给出总持锁时长（total_time_msec）和后台持锁时长（bg_time_msec）。它不同于 Timeline 里逐次的 wakelock 名称记录，而是按实体汇总的时长表。",
        "排查“息屏后 CPU 不睡觉、待机掉电快”的耗电分析者。与下方 WMCT（单一 WiFi 组播锁）不同，AWL 覆盖 CPU 唤醒锁这一大类。",
        "唤醒锁（WakeLock）会阻止 CPU 进入深度休眠（suspend）。其中后台持锁时长（bg_time_msec）最值得关注：亮屏持锁有时属于正常使用，灭屏/后台仍长时间持锁则会直接拉长 CPU 唤醒时间、增加耗电。可拿这里的 uid/包名去 Timeline 的 Userspace wakelock 泳道找具体发生时刻。",
        "关于“时长为 0 为什么还有记录”：原始 checkin awl 行里存在 total=0、bg=0 的记录项（表示该实体在统计结构里被登记过，但本统计窗口内累计持锁为 0 ms，对唤醒持锁耗电没有时长贡献）。为免干扰阅读，主图和主表默认只列非零项，0 ms 条目收在下方折叠区中完整保留可查。",
    ));
    h.push_str(&format!(
        "<p class=\"pv2-note\">record_total={} · 单位已从 ms 换算为可读时长 · 当前统计窗口：{}（时区 {}）。</p>",
        v.record_total,
        esc(&stat_window_text(c, &tf)),
        esc(&c.power.tz_label)
    ));
    let nonzero: Vec<_> = rows
        .iter()
        .copied()
        .filter(|r| r.total_time_msec.unwrap_or(0) > 0)
        .collect();
    let zero_rows: Vec<_> = rows
        .iter()
        .copied()
        .filter(|r| r.total_time_msec.map(|t| t == 0).unwrap_or(true))
        .collect();
    h.push_str(&format!(
        "<p class=\"pv2-note\">非零项共 {nz} 条；0 ms 条目 {zr} 条已收在底部折叠区（不占用主视图，点击展开可查）。</p>",
        nz = nonzero.len(),
        zr = zero_rows.len()
    ));
    if !nonzero.is_empty() {
        let max_ms = nonzero
            .iter()
            .map(|r| r.total_time_msec.unwrap_or(0).max(0))
            .max()
            .unwrap_or(1)
            .max(1);
        let top10_n = nonzero.len().min(10);
        h.push_str("<div class=\"pv2-grid-2 pv2-pair-grid\">");
        // Left view: aligned Top 10 bar table
        h.push_str("<div class=\"pv2-card pv2-pair-card\" style=\"margin-bottom:0\"><h4 class=\"pv2-pair-h\"><span>AWL 非零持锁时长 Top 10</span><span class=\"pv2-pair-h-sub\">条形＝总时长相对比例</span></h4><div class=\"pv2-table-wrap pv2-pair-wrap\"><table class=\"pv2-tbl pv2-pair-tbl\"><colgroup><col style=\"width:58%\"><col style=\"width:42%\"></colgroup><thead><tr><th>实体 / 锁</th><th>总时长（含条形）</th></tr></thead><tbody>");
        for r in nonzero.iter().take(top10_n) {
            let t_ms = r.total_time_msec.unwrap_or(0).max(0);
            let bw = (t_ms as f64 / max_ms as f64 * 100.0).clamp(0.0, 100.0);
            h.push_str(&format!(
                "<tr><td title=\"{k}\"><span class=\"pv2-pair-l1\">{lab}</span><span class=\"pv2-pair-l2 pv2-muted\">{sub}</span></td><td><div class=\"pv2-pair-l1 pv2-pair-num\">{t}</div><div class=\"pv2-bar-outer\" style=\"margin-top:5px;height:8px\"><div class=\"pv2-bar-inner\" style=\"width:{bw:.1}%;background:#2f81f7;height:8px;margin-top:0\"></div></div></td></tr>",
                k = esc(&r.entity_key), lab = esc(&entity_label(&r.entity_key)), sub = esc(&entity_sub(&r.entity_key)),
                t = r.total_time_msec.map(format_duration_ms).unwrap_or_else(|| "—".into()), bw = bw,
            ));
        }
        h.push_str("</tbody></table></div></div>");
        // Right view: identical header/row heights and font sizes
        h.push_str(&format!(
            "<div class=\"pv2-card pv2-pair-card\" style=\"margin-bottom:0\"><h4 class=\"pv2-pair-h\"><span>非零持锁明细（同序 Top 10）</span><span class=\"pv2-pair-h-sub\">非零共 {nz} 项</span></h4><div class=\"pv2-table-wrap pv2-pair-wrap\"><table class=\"pv2-tbl pv2-pair-tbl\"><colgroup><col style=\"width:46%\"><col style=\"width:27%\"><col style=\"width:27%\"></colgroup><thead><tr><th>实体 / 锁</th><th>总时长</th><th>后台时长</th></tr></thead><tbody>",
            nz = nonzero.len()
        ));
        for r in nonzero.iter().take(top10_n) {
            h.push_str(&format!(
                "<tr><td title=\"{k}\"><span class=\"pv2-pair-l1\">{lab}</span><span class=\"pv2-pair-l2 pv2-muted\">{sub}</span></td><td class=\"pv2-pair-strong\">{t}</td><td class=\"pv2-pair-strong\">{bg}</td></tr>",
                k = esc(&r.entity_key), lab = esc(&entity_label(&r.entity_key)), sub = esc(&entity_sub(&r.entity_key)),
                t = r.total_time_msec.map(format_duration_ms).unwrap_or_else(|| "—".into()),
                bg = r.bg_time_msec.map(format_duration_ms).unwrap_or_else(|| "—".into()),
            ));
        }
        h.push_str("</tbody></table></div></div></div>");
        let end_n = nonzero.len().min(50);
        if end_n > top10_n {
            let rest_n = end_n - top10_n;
            h.push_str(&format!(
                "<details class=\"pv2-details\"><summary>其余非零持锁明细（第 {}–{} 名，共 {rest_n} 项，点击展开）</summary><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>名次</th><th>实体 / 锁</th><th>总时长</th><th>后台时长</th></tr></thead><tbody>",
                top10_n + 1, end_n
            ));
            for (off, r) in nonzero[top10_n..end_n].iter().enumerate() {
                h.push_str(&format!(
                    "<tr><td>{}</td><td title=\"{k}\">{lab}<br><span class=\"pv2-muted\">{sub}</span></td><td>{t}</td><td>{bg}</td></tr>",
                    top10_n + off + 1,
                    k = esc(&r.entity_key), lab = esc(&entity_label(&r.entity_key)), sub = esc(&entity_sub(&r.entity_key)),
                    t = r.total_time_msec.map(format_duration_ms).unwrap_or_else(|| "—".into()),
                    bg = r.bg_time_msec.map(format_duration_ms).unwrap_or_else(|| "—".into()),
                ));
            }
            h.push_str("</tbody></table></div></details>");
        }
    } else {
        h.push_str("<p class=\"pv2-note\">无非零 AWL 持锁时长记录。</p>");
    }
    if !zero_rows.is_empty() {
        h.push_str(&format!(
            "<details class=\"pv2-details\"><summary>0 ms 时长条目（共 {} 条，累计持锁为 0，默认折叠不占用主表）</summary><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>实体 / 锁</th><th>总时长</th><th>后台时长</th></tr></thead><tbody>",
            zero_rows.len()
        ));
        for r in &zero_rows {
            h.push_str(&format!(
                "<tr><td title=\"{k}\">{lab}<br><span class=\"pv2-muted\">{sub}</span></td><td>{t}</td><td>{bg}</td></tr>",
                k = esc(&r.entity_key), lab = esc(&entity_label(&r.entity_key)), sub = esc(&entity_sub(&r.entity_key)),
                t = r.total_time_msec.map(format_duration_ms).unwrap_or_else(|| "—".into()),
                bg = r.bg_time_msec.map(format_duration_ms).unwrap_or_else(|| "—".into()),
            ));
        }
        h.push_str("</tbody></table></div></details>");
    }
    h.push_str(&details_raw(
        "原始 AWL 字段表（ms 原值与 evidence 字段）",
        f_raw_inner(c, "awl"),
    ));
    h.push_str("</div>\n</section>");
    Some(h)
}

/// FGS 行实体键提取包名（package|<part1>|<uid>）：part1 含 '.' 时为应用包名。
fn fgs_entity_pkg(entity_key: &str) -> Option<String> {
    let part1 = entity_key.split('|').nth(1)?;
    if part1.contains('.') {
        Some(part1.to_string())
    } else {
        None
    }
}

fn fgs_event_log_cell(c: &PanelsCtx<'_>, entity_key: &str, tf: &TimeFormatter) -> String {
    let Some(pkg) = fgs_entity_pkg(entity_key) else {
        let part1 = entity_key.split('|').nth(1).unwrap_or(entity_key);
        return format!(
            "实体标签为系统/UID 名（{}），非包名前缀，未按包名匹配 Event Log 组件事件。",
            esc(part1)
        );
    };
    let win = stat_window_us(c);
    let mut matched: Vec<(i64, bool, String)> = Vec::new();
    for e in c.fgs_lifecycle_events {
        if e.source != "Event"
            || (e.metric != "am_foreground_service_start"
                && e.metric != "am_foreground_service_stop")
        {
            continue;
        }
        if let Some((ws, we)) = win {
            // 排除未同步 RTC 导致的异常远古/未来点：允许事件早于统计起点（Event Log 缓冲更长），但不超合理窗口
            if e.start_ms < ws / 1000 - 86_400_000 || e.start_ms > we / 1000 + 300_000 {
                continue;
            }
        }
        let parts: Vec<&str> = e.value.split(',').collect();
        let comp = parts.get(1).copied().unwrap_or("");
        let ev_pkg = comp.split('/').next().unwrap_or("");
        if ev_pkg != pkg {
            continue;
        }
        let svc = comp.split('/').nth(1).unwrap_or(comp);
        matched.push((
            e.start_ms,
            e.metric == "am_foreground_service_start",
            svc.to_string(),
        ));
    }
    if matched.is_empty() {
        return format!(
            "Event Log 缓冲内未检索到包名 {} 的 am_foreground_service_start/stop 记录（可能早于日志缓冲起点，不代表未运行）。",
            esc(&pkg)
        );
    }
    matched.sort_by_key(|a| a.0);
    let first_ms = matched.first().map(|x| x.0).unwrap_or(0);
    let last_ms = matched.last().map(|x| x.0).unwrap_or(0);
    let mut inner = String::new();
    for (t, is_start, svc) in matched.iter().take(100) {
        inner.push_str(&format!(
            "<div>{} · {} · <span class=\"pv2-mono-sm\">{}</span></div>",
            fmt_us_ms(tf, *t * 1000),
            if *is_start {
                "启动（start）"
            } else {
                "停止（stop）"
            },
            esc(svc)
        ));
    }
    if matched.len() > 100 {
        inner.push_str(&format!(
            "<div class=\"pv2-muted\">…仅展开前 100 条，共 {} 条</div>",
            matched.len()
        ));
    }
    format!(
        "<div>共 <strong>{n}</strong> 条事件<br><span class=\"pv2-muted\">首次 {first} · 最近 {last}</span></div><details><summary class=\"pv2-muted\" style=\"cursor:pointer\">展开逐次时刻明细</summary><div style=\"max-height:220px;overflow:auto;margin-top:4px\">{inner}</div></details>",
        n = matched.len(),
        first = fmt_us_ms(tf, first_ms * 1000),
        last = fmt_us_ms(tf, last_ms * 1000),
        inner = inner
    )
}

pub(crate) fn fgs_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.fgs.as_ref()?;
    let tf = tf_of(c);
    let win = stat_window_us(c);
    let win_span_ms = win.map(|(s, e)| ((e - s).max(0)) / 1000).unwrap_or(0);

    let mut rows: Vec<_> = v.rows.iter().collect();
    rows.sort_by(|a, b| {
        b.total_time_msec
            .unwrap_or(0)
            .cmp(&a.total_time_msec.unwrap_or(0))
            .then_with(|| a.entity_key.cmp(&b.entity_key))
    });
    let mut h = String::from(
        "<section id=\"tab-fgs\">\n<div class=\"pv2-root\" id=\"pv2-mod-fgs\">\n<h2>模块 · 前台服务（FGS）</h2>\n",
    );
    h.push_str(&job_mod_nav(c));
    h.push_str(&explain_card(
        "前台服务（FGS = Foreground Service，app.foreground_service）：应用通过通知栏常驻通知声明正在执行用户可感知的任务（如音乐播放、导航、同步、语音助手）。系统给予较高优先级，不轻易冻结或回收。",
        "想知道“哪些应用长时间挂在后台前台服务上”的耗电分析者与用户。",
        "前台服务的存在本身不直接等于异常耗电（例如正常听歌也是前台服务），但累计时长占整个统计窗口的比例越高，说明该服务在窗口内持续未被系统冻结/回收的时间越长；若同时伴随长唤醒锁、频繁网络或 CPU 活动，就会增加持续耗电。",
        "数据里有什么时间、没有什么时间：checkin 的 fgs 聚合行只有「累计时长（ms）+ 次数」两列，没有单次运行的起止时间戳。因此下方同时标出两类真实存在的时间：① 每个累计值所属的统计窗口起止时间（来自记录时间字段 bt.start_clock_time 与抓取时刻）；② Event Log 中实际记录到的 am_foreground_service_start / stop 事件发生时刻（按包名匹配列出，供逐次核对）。",
    ));
    h.push_str(&format!(
        "<p class=\"pv2-note\"><strong>统计窗口（累计时长归属区间）：</strong>{}（时区 {}）· record_total={}。累计时长为该窗口内多次运行加总；下方 Event Log 起止事件来自 logcat 事件缓冲，缓冲起点可能早于统计窗口，两者并列不互推。</p>",
        esc(&stat_window_text(c, &tf)),
        esc(&c.power.tz_label),
        v.record_total
    ));

    if !rows.is_empty() {
        let items: Vec<HBarItem> = rows
            .iter()
            .filter(|r| r.total_time_msec.unwrap_or(0) > 0)
            .take(10)
            .map(|r| HBarItem {
                label: short_text(&entity_label(&r.entity_key), 24),
                sub_label: r
                    .count
                    .map(|n| format!("共 {n} 次"))
                    .unwrap_or_else(|| "次数 —".into()),
                value: r.total_time_msec.unwrap_or(0) as f64,
                value_text: r
                    .total_time_msec
                    .map(format_duration_ms)
                    .unwrap_or_else(|| "—".into()),
                color: "#16a34a".into(),
            })
            .collect();
        if !items.is_empty() {
            h.push_str(&hbar_svg(
                "fgs-top20",
                "前台服务累计时长 Top 10（具体起止时刻见下表）",
                &items,
                1080,
            ));
        }
        h.push_str("<details class=\"pv2-details\"><summary>前台服务累计时长明细与起止事件表（前 50 项，点击展开）</summary><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>实体</th><th>累计时长</th><th>次数</th><th>占统计窗口比例</th><th>Event Log 观测到的起止时刻（按包名匹配）</th></tr></thead><tbody>");
        for r in rows.iter().take(50) {
            let t_ms = r.total_time_msec.unwrap_or(0).max(0);
            let share = if win_span_ms > 0 {
                format_percent(t_ms as f64 / win_span_ms as f64 * 100.0)
            } else {
                "—".to_string()
            };
            let ev_cell = fgs_event_log_cell(c, &r.entity_key, &tf);
            h.push_str(&format!(
                "<tr><td title=\"{k}\">{lab}<br><span class=\"pv2-muted\">{sub}</span></td><td>{t}</td><td>{cnt}</td><td>{share}</td><td>{ev}</td></tr>",
                k = esc(&r.entity_key), lab = esc(&entity_label(&r.entity_key)), sub = esc(&entity_sub(&r.entity_key)),
                t = r.total_time_msec.map(format_duration_ms).unwrap_or_else(|| "—".into()),
                cnt = r.count.map(|x| format!("{x} 次")).unwrap_or_else(|| "—".into()),
                share = esc(&share),
                ev = ev_cell,
            ));
        }
        h.push_str("</tbody></table></div></details>");
        h.push_str(&format!(
            "<p class=\"pv2-note\">统计窗口起止：{}（以上各行共用此统计窗口；各记录 time 字段为该窗口起点锚点）。</p>",
            esc(&stat_window_text(c, &tf))
        ));
    } else {
        h.push_str("<p class=\"pv2-note\">无 FGS 记录（空集显式展示）。</p>");
    }
    h.push_str(&details_raw(
        "原始字段表（ms 原值与 record 属性）",
        f_raw_inner(c, "fgs"),
    ));
    h.push_str("</div>\n</section>");
    Some(h)
}

pub(crate) fn wmct_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.wmct.as_ref()?;
    let tf = tf_of(c);
    let mut rows: Vec<_> = v.rows.iter().collect();
    rows.sort_by(|a, b| {
        b.total_time_msec
            .unwrap_or(0)
            .cmp(&a.total_time_msec.unwrap_or(0))
            .then_with(|| a.entity_key.cmp(&b.entity_key))
    });
    let mut h = String::from(
        "<section id=\"tab-wmct\">\n<div class=\"pv2-root\" id=\"pv2-mod-wmct\">\n<h2>模块 · WiFi 组播锁（WMCT）</h2>\n",
    );
    h.push_str(&lock_mod_nav(c));
    h.push_str(&explain_card(
        "WiFi 组播锁时间（WMCT = WiFi Multicast，system.wifi_multicast）：统计系统范围内持有 WiFi 组播锁（WifiManager.MulticastLock）的累计时长与次数。组播锁允许应用接收局域网组播/广播包（如 mDNS 设备发现、SSDP 投屏发现、DLNA）。",
        "排查“待机时 WiFi 电流偏高 / 网络唤醒耗电”的分析者，或怀疑有应用频繁做局域网发现的开发者。",
        "未加锁时 WiFi 芯片/固件会过滤组播与广播包以降低功耗；持有组播锁后，设备必须接收并上报更多局域网广播/组播流量，WiFi 子系统更难进入深度省电状态。持锁时间越长，潜在的 WiFi 待机耗电越高。",
        "归属说明：checkin 的 wmct 行 uid 恒为 0（系统全局汇总值，不带应用名），所以实体列显示为系统汇总。本模块的时间信息同时给出统计窗口区间，以及 Battery History 中 Wifi multicast 状态泳道的记录区间（两者口径不同，并列参考、不求和）。",
    ));
    h.push_str(&format!(
        "<p class=\"pv2-note\"><strong>统计时间段（checkin 累计归属区间）：</strong>{}（时区 {}）· wmct uid 恒为 0（系统全局汇总，不分包名）</p>",
        esc(&stat_window_text(c, &tf)),
        esc(&c.power.tz_label)
    ));
    let mut hist_spans: Vec<(i64, i64, String)> = c
        .fgs_lifecycle_events
        .iter()
        .filter(|e| e.metric == "Wifi multicast" && e.start_ms > 0)
        .map(|e| (e.start_ms, e.end_ms.max(e.start_ms), e.value.clone()))
        .collect();
    hist_spans.sort_by_key(|a| a.0);

    let win_span_ms = stat_window_us(c)
        .map(|(s, e)| ((e - s).max(0)) / 1000)
        .unwrap_or(0);
    h.push_str("<div class=\"pv2-grid-2 pv2-pair-grid\">");
    h.push_str("<div class=\"pv2-card pv2-pair-card\" style=\"margin-bottom:0\">");
    if !rows.is_empty() {
        let items: Vec<HBarItem> = rows
            .iter()
            .map(|r| HBarItem {
                label: "WiFi 组播锁（系统汇总）".to_string(),
                sub_label: r.count.map(|n| format!("累计 {n} 次")).unwrap_or_default(),
                value: r.total_time_msec.unwrap_or(0) as f64,
                value_text: r
                    .total_time_msec
                    .map(format_duration_ms)
                    .unwrap_or_else(|| "—".into()),
                color: "#16a34a".into(),
            })
            .collect();
        let svg_part = hbar_svg_scaled(
            "wmct-top20",
            "WiFi 组播锁累计持锁时长",
            &items,
            640,
            46,
            12.0,
        );
        h.push_str("<h4 class=\"pv2-pair-h\" style=\"margin-top:0\"><span>累计持锁汇总（checkin 系统汇总）</span><span class=\"pv2-pair-h-sub\">系统级累计值</span></h4>");
        h.push_str(&svg_part);
        h.push_str("<div class=\"pv2-table-wrap\" style=\"margin:6px 0 0\"><table class=\"pv2-tbl\"><thead><tr><th>累计时长</th><th>次数</th><th>占统计窗口比例</th></tr></thead><tbody>");
        for r in rows.iter().take(5) {
            let t_ms = r.total_time_msec.unwrap_or(0).max(0);
            let share = if win_span_ms > 0 {
                format_percent(t_ms as f64 / win_span_ms as f64 * 100.0)
            } else {
                "—".to_string()
            };
            h.push_str(&format!(
                "<tr><td>{t}</td><td>{cnt}</td><td>{share}</td></tr>",
                t = r
                    .total_time_msec
                    .map(format_duration_ms)
                    .unwrap_or_else(|| "—".into()),
                cnt = r
                    .count
                    .map(|x| format!("{x} 次"))
                    .unwrap_or_else(|| "—".into()),
                share = esc(&share),
            ));
        }
        h.push_str("</tbody></table></div>");
    } else {
        h.push_str("<h4 class=\"pv2-pair-h\" style=\"margin-top:0\"><span>累计持锁汇总</span></h4><p class=\"pv2-note\">无 WMCT 记录（空集显式展示）。</p><svg viewBox=\"0 0 640 60\" width=\"100%\" height=\"60\" role=\"img\" aria-label=\"无 WMCT 记录\"><text x=\"10\" y=\"34\" font-size=\"12\" fill=\"#64748b\">无 WMCT 数据可绘制</text></svg>");
    }
    h.push_str("</div>");

    h.push_str(&format!(
        "<div class=\"pv2-card pv2-pair-card\" style=\"margin-bottom:0\"><h4 class=\"pv2-pair-h\" style=\"margin-top:0\"><span>Battery History「Wifi multicast」状态区间参考</span><span class=\"pv2-pair-h-sub\">共 {} 段</span></h4>",
        hist_spans.len()
    ));
    if hist_spans.is_empty() {
        h.push_str("<p class=\"pv2-muted\">History 中未检出 Wifi multicast 状态区间。</p>");
    } else {
        let mut list_html = String::from(
            "<ul class=\"pv2-note\" style=\"padding-left:18px;margin:4px 0;line-height:1.6;font-size:12px\">",
        );
        for (s, e, val) in hist_spans.iter().take(6) {
            list_html.push_str(&format!(
                "<li>{} → {}（跨度 {}，状态={}）</li>",
                fmt_us_ms(&tf, *s * 1000),
                fmt_us_ms(&tf, *e * 1000),
                format_duration_ms((e - s).max(0)),
                esc(val)
            ));
        }
        list_html.push_str("</ul>");
        h.push_str(&list_html);
        if hist_spans.len() > 6 {
            let mut full_list =
                String::from("<ul class=\"pv2-sub-note\" style=\"padding-left:18px\">");
            for (s, e, val) in hist_spans.iter() {
                full_list.push_str(&format!(
                    "<li>{} → {}（跨度 {}，值={}）</li>",
                    fmt_us_ms(&tf, *s * 1000),
                    fmt_us_ms(&tf, *e * 1000),
                    format_duration_ms((e - s).max(0)),
                    esc(val)
                ));
            }
            full_list.push_str("</ul>");
            h.push_str(&format!(
                "<details class=\"pv2-details\" style=\"margin:4px 0;padding:4px 8px\"><summary style=\"font-weight:400;font-size:12px\">展开全部 {} 段起止时刻</summary>{full_list}</details>",
                hist_spans.len()
            ));
        }
        h.push_str("<p class=\"pv2-sub-note\" style=\"margin-bottom:0\">注：状态区间为布尔 On/Off 首尾跨度，与 checkin 累计持锁计时口径不同，不必相等，仅作发生时段参考。</p>");
    }
    h.push_str("</div></div>");
    h.push_str(&details_raw(
        "原始字段表（ms 原值与 record 属性）",
        f_raw_inner(c, "wmct"),
    ));
    h.push_str("</div>\n</section>");
    Some(h)
}

/// read-time 休眠-唤醒链面板（v2-only；视图 Some 且含事实时渲染）。
pub(crate) fn suspend_chain_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.suspend_chain?;
    if !bh_timelines::suspend_chain::has_facts(v) {
        return None;
    }
    let mut h = String::from(
        "<section id=\"tab-suspend-chain\">\n<div class=\"pv2-root\" id=\"pv2-mod-suspend-chain\">\n<h2>模块 · 休眠-唤醒链（Suspend Chain）</h2>\n",
    );
    h.push_str(&explain_card(
        "休眠-唤醒链：suspend_control_internal 的 kernel/native wakelock 累计表（TOTAL/MAX TIME、WAKEUP/EXPIRE COUNT、PREVENT SUSPEND TIME）＋ KERNEL LOG（logcat threadtime）的 PM suspend entry(s2idle)/exit 配对序列。",
        "排查“息屏后 CPU 无法进入深度休眠、待机掉电快”的耗电分析者。与 AWL（应用聚合唤醒锁）互补：本面覆盖 kernel/native 层与真实 suspend 进出时刻。",
        "wakelock 的 total/prevent_suspend 时长越长，越可能阻止 CPU 休眠；suspend entry 后未配对 exit（abort）越多，说明休眠被频繁打断。可拿 wakelock 名去 Timeline 的 Userspace wakelock 泳道找具体时刻。",
        "wakelock 表与 Suspend Stats 为自开机累计（since_boot），含充电时段；threadtime 序列仅覆盖内核日志缓冲窗口。二者口径不同，并列不相加。",
    ));
    let s = &v.sequence;
    h.push_str("<div class=\"pv2-kpis\" id=\"pv2-sc-stats\">");
    let kpis: [(String, String, String); 6] = [
        (
            "suspend entry".into(),
            format_int_grouped(s.entry_count as i64),
            "日志缓冲内".into(),
        ),
        (
            "成功配对".into(),
            format_int_grouped(s.paired_count as i64),
            format!("exit {} 次", s.exit_count),
        ),
        (
            "abort/未配对".into(),
            format_int_grouped(s.abort_count as i64),
            "entry 后未等到 exit".into(),
        ),
        (
            "平均间隔".into(),
            s.avg_interval_ms
                .map(format_duration_ms)
                .unwrap_or_else(|| "—".into()),
            "相邻 entry".into(),
        ),
        (
            "平均休眠时长".into(),
            s.avg_duration_ms
                .map(format_duration_ms)
                .unwrap_or_else(|| "—".into()),
            "entry→exit".into(),
        ),
        (
            "Suspend Stats（since_boot）".into(),
            format!(
                "success {} / fail {}",
                v.stats.success.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                v.stats.fail.map(|n| n.to_string()).unwrap_or_else(|| "—".into())
            ),
            format!(
                "attempts {}",
                v.stats.attempts.map(|n| n.to_string()).unwrap_or_else(|| "—".into())
            ),
        ),
    ];
    for (l, val, sub) in kpis {
        h.push_str(&format!(
            "<div class=\"pv2-kpi\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\" style=\"font-size:15px\">{}</div><div class=\"pv2-kpi-sub\">{}</div></div>",
            esc(&l), esc(&val), esc(&sub)
        ));
    }
    h.push_str("</div>");

    // wakelock top N（视图已按 total_time 降序）。
    h.push_str("<div class=\"pv2-card\" id=\"pv2-sc-wakelocks\"><h3 style=\"margin-top:0\">Wakelock 累计 Top（suspend_control_internal · since_boot）</h3>");
    h.push_str(&format!(
        "<p class=\"pv2-note\">共 {} 条；下表按 TOTAL TIME 降序取前 {}。PREVENT SUSPEND TIME 为阻止休眠时长（kernel 行有值，native 行为 ---）。</p>",
        v.wakelock_total,
        v.wakelocks.len().min(20)
    ));
    let max_ms = v
        .wakelocks
        .iter()
        .map(|r| r.total_time_ms.unwrap_or(0).max(0))
        .max()
        .unwrap_or(1)
        .max(1);
    h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\" id=\"pv2-sc-wakelock-table\"><thead><tr><th>名称</th><th>类型/状态</th><th>TOTAL TIME</th><th>MAX TIME</th><th>ACTIVE</th><th>WAKEUP/EXPIRE</th><th>PREVENT SUSPEND</th></tr></thead><tbody>");
    for r in v.wakelocks.iter().take(20) {
        let t = r.total_time_ms.unwrap_or(0).max(0);
        let bw = (t as f64 / max_ms as f64 * 100.0).clamp(0.0, 100.0);
        let opt = |x: Option<i64>| x.map(|n| n.to_string()).unwrap_or_else(|| "—".into());
        h.push_str(&format!(
            "<tr><td title=\"{name}\">{name}</td><td>{kind} / {status}</td><td>{total}<div class=\"pv2-bar-outer\" style=\"margin-top:3px\"><div class=\"pv2-bar-inner\" style=\"width:{bw:.1}%;background:#2f81f7\"></div></div></td><td>{max}</td><td>{active}</td><td>{wakeup} / {expire}</td><td>{prevent}</td></tr>",
            name = esc(&r.name),
            kind = esc(&r.kind),
            status = esc(&r.status),
            total = r.total_time_ms.map(format_duration_ms).unwrap_or_else(|| "—".into()),
            max = r.max_time_ms.map(format_duration_ms).unwrap_or_else(|| "—".into()),
            active = opt(r.active_count),
            wakeup = opt(r.wakeup_count),
            expire = opt(r.expire_count),
            prevent = r.prevent_suspend_ms.map(format_duration_ms).unwrap_or_else(|| "—".into()),
            bw = bw,
        ));
    }
    h.push_str("</tbody></table></div></div>");

    // suspend 序列（有界）。
    if !s.events.is_empty() {
        h.push_str("<div class=\"pv2-card\" id=\"pv2-sc-sequence\"><h3 style=\"margin-top:0\">PM suspend entry/exit 序列（KERNEL LOG threadtime）</h3>");
        h.push_str(&format!(
            "<details class=\"pv2-details\"><summary>展开逐次时刻（前 {} 条{}）</summary><div class=\"pv2-table-wrap\" style=\"max-height:320px;overflow:auto\"><table class=\"pv2-tbl\"><thead><tr><th>#</th><th>相对时刻</th><th>事件</th><th>模式</th></tr></thead><tbody>",
            s.events.len().min(200),
            if s.events_truncated { "，已截断" } else { "" }
        ));
        for (i, ev) in s.events.iter().take(200).enumerate() {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                i + 1,
                format_duration_ms(ev.time_ms),
                esc(&ev.kind),
                esc(&ev.mode)
            ));
        }
        h.push_str("</tbody></table></div></details></div>");
    }

    for n in &v.notes {
        h.push_str(&format!("<p class=\"pv2-note\">{}</p>", esc(n)));
    }
    h.push_str("</div>\n</section>");
    Some(h)
}

/// read-time 射频/网络/后台事实面板（v2-only；视图 Some 且含事实时渲染）。
pub(crate) fn connectivity_section(c: &PanelsCtx<'_>) -> Option<String> {
    let v = c.connectivity?;
    if !bh_timelines::connectivity_facts::has_facts(v) {
        return None;
    }
    let tf = tf_of(c);
    let mut h = String::from(
        "<section id=\"tab-connectivity\">\n<div class=\"pv2-root\" id=\"pv2-mod-connectivity\">\n<h2>模块 · 连接事实（Connectivity Facts）</h2>\n",
    );
    h.push_str(&explain_card(
        "连接事实：SIM/注册/搜网状态（isub、telephony.registry、gsm.sim.state）＋ battery history 的 phone_scanning 区间＋蓝牙控制器 drain 与 checkin 估算并列＋ CHECKIN NETSTATS/USAGESTATS/PROCSTATS 的 UID 流量/前后台时长/进程运行时长 top N。",
        "排查“无 SIM 仍搜网耗电、射频/蓝牙待机掉电、后台应用流量与运行时长”的耗电分析者。",
        "无 SIM（ABSENT）时 NOT_REG_SEARCHING 搜网会持续耗电；蓝牙控制器 drain（设备上报）与 checkin 估算口径不同，不可混加；UID 流量与进程运行时长可定位后台耗电应用。",
        "NETSTATS/USAGESTATS/PROCSTATS 为 read-time 投影（不进 canonical，v1 冻结不受影响）；各段口径以 dumpsys 为准，与电池统计窗口可能不同。",
    ));

    // SIM/注册/搜网。
    h.push_str("<div class=\"pv2-card\" id=\"pv2-conn-sim\"><h3 style=\"margin-top:0\">SIM 与注册状态</h3>");
    if !v.sim.slot_states.is_empty() {
        h.push_str(&format!(
            "<p class=\"pv2-note\">SIM 状态（{}）：{}{}。</p>",
            esc(&v.sim.source),
            v.sim
                .slot_states
                .iter()
                .enumerate()
                .map(|(i, s)| format!("槽{}={}", i, esc(s)))
                .collect::<Vec<_>>()
                .join("，"),
            v.sim
                .multisim_config
                .as_deref()
                .map(|m| format!(" · 多卡配置 {}", esc(m)))
                .unwrap_or_default()
        ));
    }
    if !v.registration.is_empty() {
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\" id=\"pv2-conn-reg\"><thead><tr><th>Phone Id</th><th>语音注册</th><th>数据注册</th><th>仅紧急</th><th>搜网中</th></tr></thead><tbody>");
        for r in &v.registration {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&r.phone_id),
                esc(r.voice_reg_state.as_deref().unwrap_or("—")),
                esc(r.data_reg_state.as_deref().unwrap_or("—")),
                r.emergency_only.map(|b| if b { "是" } else { "否" }).unwrap_or("—"),
                if r.searching { "是（NOT_REG_SEARCHING）" } else { "否" }
            ));
        }
        h.push_str("</tbody></table></div>");
    }
    h.push_str("</div>");

    // phone_scanning 区间。
    let sc = &v.scanning;
    if sc.interval_count > 0 {
        h.push_str("<div class=\"pv2-card\" id=\"pv2-conn-scanning\"><h3 style=\"margin-top:0\">phone_scanning 搜网区间（battery history）</h3>");
        h.push_str(&format!(
            "<p class=\"pv2-note\">共 {} 段 · 累计 {}{}。</p>",
            sc.interval_count,
            format_duration_ms(sc.total_ms),
            sc.ratio
                .map(|r| format!(" · 占观测窗口 {:.2}%", r * 100.0))
                .unwrap_or_default()
        ));
        h.push_str(&format!(
            "<details class=\"pv2-details\"><summary>展开区间（前 {} 段{}）</summary><div class=\"pv2-table-wrap\" style=\"max-height:280px;overflow:auto\"><table class=\"pv2-tbl\"><thead><tr><th>#</th><th>起</th><th>止</th><th>时长</th></tr></thead><tbody>",
            sc.intervals.len().min(100),
            if sc.intervals_truncated { "，已截断" } else { "" }
        ));
        for (i, it) in sc.intervals.iter().take(100).enumerate() {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                i + 1,
                fmt_us_ms(&tf, it.start_ms * 1000),
                fmt_us_ms(&tf, it.end_ms * 1000),
                format_duration_ms((it.end_ms - it.start_ms).max(0))
            ));
        }
        h.push_str("</tbody></table></div></details>");
        h.push_str("</div>");
    }

    // 蓝牙控制器 drain 与 checkin 估算并列。
    let bt = &v.bluetooth;
    if bt.controller_drain_mah.is_some() || bt.checkin_estimate_mah.is_some() {
        h.push_str("<div class=\"pv2-card\" id=\"pv2-conn-bt\"><h3 style=\"margin-top:0\">蓝牙耗电（控制器口径 vs 模型估算）</h3>");
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>口径</th><th>mAh</th><th>说明</th></tr></thead><tbody>");
        h.push_str(&format!(
            "<tr><td>控制器 drain（设备上报）</td><td>{}</td><td>Bluetooth Battery drain{}</td></tr>",
            bt.controller_drain_mah.map(format_mah).unwrap_or_else(|| "—".into()),
            bt.idle_time_text
                .as_deref()
                .map(|t| format!(" · Idle {}", esc(t)))
                .unwrap_or_default()
        ));
        h.push_str(&format!(
            "<tr><td>checkin 估算（模型 pwi）</td><td>{}</td><td>Estimated power use · bluetooth</td></tr>",
            bt.checkin_estimate_mah.map(format_mah).unwrap_or_else(|| "—".into())
        ));
        h.push_str("</tbody></table></div>");
        if let (Some(rx), Some(tx)) = (bt.rx_time_text.as_deref(), bt.tx_time_text.as_deref()) {
            h.push_str(&format!(
                "<p class=\"pv2-note\">控制器 Rx {} · Tx {}。</p>",
                esc(rx),
                esc(tx)
            ));
        }
        h.push_str("</div>");
    }

    // NETSTATS UID 流量 top N。
    if !v.netstats.is_empty() {
        h.push_str("<div class=\"pv2-card\" id=\"pv2-conn-netstats\"><h3 style=\"margin-top:0\">UID 流量 Top（CHECKIN NETSTATS · read-time）</h3>");
        h.push_str(&format!(
            "<p class=\"pv2-note\">共 {} 个上下文；按 rx+tx 降序取前 {}。uid=-1 为 all 聚合。</p>",
            v.netstats_total,
            v.netstats.len().min(15)
        ));
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>iface</th><th>uid</th><th>tag</th><th>rx bytes</th><th>tx bytes</th><th>rx/tx packets</th></tr></thead><tbody>");
        for r in v.netstats.iter().take(15) {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{} / {}</td></tr>",
                esc(&r.iface),
                r.uid,
                esc(&r.tag),
                format_int_grouped(r.rx_bytes),
                format_int_grouped(r.tx_bytes),
                format_int_grouped(r.rx_packets),
                format_int_grouped(r.tx_packets)
            ));
        }
        h.push_str("</tbody></table></div></div>");
    }

    // canonical app.network（checkin nt 行）per-UID 流量：CHECKIN NETSTATS 可能仅含
    // all 聚合（本 madrid 日志即如此），per-UID 归因以 canonical 为准。
    {
        let mut nets: Vec<(String, f64, f64, f64, f64)> = c
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "app.network")
            .map(|r| {
                (
                    r.order_key.entity_key.0.clone(),
                    r.values.get("wifi_bytes_rx").and_then(rv_num).unwrap_or(0.0),
                    r.values.get("wifi_bytes_tx").and_then(rv_num).unwrap_or(0.0),
                    r.values.get("mobile_bytes_rx").and_then(rv_num).unwrap_or(0.0),
                    r.values.get("mobile_bytes_tx").and_then(rv_num).unwrap_or(0.0),
                )
            })
            .collect();
        nets.sort_by(|a, b| {
            (b.1 + b.2)
                .total_cmp(&(a.1 + a.2))
                .then_with(|| a.0.cmp(&b.0))
        });
        if !nets.is_empty() {
            h.push_str("<div class=\"pv2-card\" id=\"pv2-conn-uidnet\"><h3 style=\"margin-top:0\">UID 流量 Top（canonical app.network · checkin nt）</h3>");
            h.push_str(&format!(
                "<p class=\"pv2-note\">共 {} 个 UID；按 WiFi rx+tx 降序取前 {}。since-charged 口径，与电池统计窗口一致。</p>",
                nets.len(),
                nets.len().min(10)
            ));
            h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>包名|uid</th><th>WiFi rx</th><th>WiFi tx</th><th>移动 rx</th><th>移动 tx</th></tr></thead><tbody>");
            for (k, wr, wt, mr, mt) in nets.iter().take(10) {
                h.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    esc(k),
                    format_int_grouped(wr.round() as i64),
                    format_int_grouped(wt.round() as i64),
                    format_int_grouped(mr.round() as i64),
                    format_int_grouped(mt.round() as i64)
                ));
            }
            h.push_str("</tbody></table></div></div>");
        }
    }

    // USAGESTATS 前后台时长 top N。
    if !v.usage.is_empty() {
        h.push_str("<div class=\"pv2-card\" id=\"pv2-conn-usage\"><h3 style=\"margin-top:0\">应用前后台时长 Top（CHECKIN USAGESTATS · read-time）</h3>");
        h.push_str(&format!(
            "<p class=\"pv2-note\">共 {} 个包；按前台时长降序取前 {}。前台=totalTimeUsed，前台服务=totalTimeFS（后台口径）。</p>",
            v.usage_total,
            v.usage.len().min(15)
        ));
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>包名</th><th>前台时长</th><th>可见时长</th><th>前台服务时长</th><th>启动次数</th></tr></thead><tbody>");
        for r in v.usage.iter().take(15) {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&r.package),
                format_duration_ms(r.foreground_ms),
                format_duration_ms(r.visible_ms),
                format_duration_ms(r.foreground_service_ms),
                r.app_launch_count
            ));
        }
        h.push_str("</tbody></table></div></div>");
    }

    // PROCSTATS 进程运行时长 top N。
    if !v.procstats.is_empty() {
        h.push_str("<div class=\"pv2-card\" id=\"pv2-conn-proc\"><h3 style=\"margin-top:0\">进程运行时长 Top（CHECKIN PROCSTATS · read-time）</h3>");
        h.push_str(&format!(
            "<p class=\"pv2-note\">共 {} 个进程；按运行时长降序取前 {}。</p>",
            v.procstats_total,
            v.procstats.len().min(15)
        ));
        h.push_str("<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>包名</th><th>进程</th><th>uid</th><th>运行时长</th></tr></thead><tbody>");
        for r in v.procstats.iter().take(15) {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&r.package),
                esc(&r.process),
                r.uid,
                format_duration_ms(r.runtime_ms)
            ));
        }
        h.push_str("</tbody></table></div></div>");
    }

    for n in &v.notes {
        h.push_str(&format!("<p class=\"pv2-note\">{}</p>", esc(n)));
    }
    h.push_str("</div>\n</section>");
    Some(h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::entity::EntityKey;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::scope::AggregationScope;
    use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};

    fn rec_at(metric: &str, entity: &str, ts_us: i64) -> bh_record::StandardRecord {
        let scope = AggregationScope::since_charged();
        bh_record::StandardRecord {
            order_key: CanonicalOrderKey {
                clock: Clock::WallClock,
                segment_id: SegmentId(0),
                optional_time: Some(ts_us),
                entity_key: EntityKey(entity.to_string()),
                record_kind: RecordKind::Aggregate,
                metric_name: metric.to_string(),
                scope_key: scope.scope_key(),
                source_id: Id32([1; 32]),
                record_id: Id32([2; 32]),
            },
            id: Id32([2; 32]),
            scope,
            time: Some(TimePoint::new(
                Clock::WallClock,
                ts_us,
                SegmentId(0),
                TimeQuality::Exact,
            )),
            values: std::collections::BTreeMap::new(),
            quality: bh_domain::quality::Quality::measured(),
            warnings: Vec::new(),
        }
    }

    struct CtxBundle {
        caps: bh_store::CaseCapabilities,
        series_meta: bh_query::SeriesMetadata,
        window: crate::SummaryWindow,
        power_facts: crate::ai_context::PowerFacts,
        findings: crate::findings::FindingsReport,
        power: crate::power_insights::PowerInsightsView,
        raw_inner: BTreeMap<String, String>,
        panel_notes: Vec<(String, String)>,
    }

    impl CtxBundle {
        fn new(records: &[bh_record::StandardRecord]) -> Self {
            let window = crate::analysis_window(records);
            Self {
                caps: bh_store::CaseCapabilities {
                    schema_version: "capabilities/v1".to_string(),
                    parse: bh_store::CapabilityStatus::Complete,
                    capabilities: Vec::new(),
                },
                series_meta: bh_query::SeriesMetadata::derive_with_vendor(&[], None),
                window: window.clone(),
                power_facts: crate::ai_context::PowerFacts::default(),
                findings: crate::findings::FindingsReport {
                    schema_version: "findings/v1".to_string(),
                    case: crate::findings::FindingsCase {
                        records_sha256: "0".repeat(64),
                        record_count: 0,
                    },
                    window: window.clone(),
                    window_kind: None,
                    discharge_window: None,
                    rules: Vec::new(),
                    findings: Vec::new(),
                    skipped: Vec::new(),
                    matched_count: 0,
                    emitted_count: 0,
                    truncated: false,
                },
                power: crate::power_insights::build_power_insights(
                    &crate::power_insights::PowerInsightsInput {
                        raw_records: &[],
                        history_records: &[],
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
                        source_id: "src",
                    },
                    &crate::power_insights::PowerInsightsConfig::default(),
                ),
                raw_inner: BTreeMap::new(),
                panel_notes: Vec::new(),
            }
        }

        fn ctx<'a>(
            &'a self,
            records: &'a [bh_record::StandardRecord],
            fgs: Option<&'a crate::fgs_wmct::FgsWmctView>,
            awl: Option<&'a crate::aggregated_wakelock::AggregatedWakelockView>,
            gcf: Option<&'a crate::cpu_frequency::GcfCpuFrequencyView>,
            events: &'a [crate::history_timeline::TimelineSourceEvent],
            raw_text: Option<&'a str>,
        ) -> PanelsCtx<'a> {
            PanelsCtx {
                records,
                caps: &self.caps,
                detail: None,
                series_meta: &self.series_meta,
                window: &self.window,
                power_facts: self.power_facts.clone(),
                findings: &self.findings,
                job_pairs: None,
                history_findings: None,
                jbc: None,
                ctf: None,
                gcf,
                awl,
                fgs,
                wmct: None,
                fgs_lifecycle_events: events,
                overview_raw_text: raw_text,
                power: &self.power,
                panel_notes: &self.panel_notes,
                raw_inner: &self.raw_inner,
                tz_name: Some("Asia/Shanghai".to_string()),
                timeline_view: None,
                suspend_chain: None,
                connectivity: None,
            }
        }
    }

    fn tl_ev(
        source: &str,
        metric: &str,
        start_ms: i64,
        end_ms: i64,
        val: &str,
    ) -> crate::history_timeline::TimelineSourceEvent {
        crate::history_timeline::TimelineSourceEvent {
            source: source.to_string(),
            metric: metric.to_string(),
            event_type: "e".to_string(),
            start_ms,
            end_ms,
            value: val.to_string(),
            opt: String::new(),
            wire_index: 0,
        }
    }

    #[test]
    fn summary_fixed_info_first_and_no_subjective_drain_labels() {
        let raw = r#"[ro.product.model]: [M154FF]
[ro.build.display.id]: [CP2A.260605.016]
[ro.product.cpu.abi]: [arm64-v8a]
MemTotal: 16777216 kB
DUMP OF SERVICE battery:
  health: 2
  level: 80
"#;
        let recs = vec![rec_at("battery.time", "", 1_798_197_632_880_000)];
        let b = CtxBundle::new(&recs);
        let c = b.ctx(&recs, None, None, None, &[], Some(raw));
        let s = summary_section(&c);
        let strip = strip_details_for_test(&s);
        for word in ["高耗电", "最耗电", "Top"] {
            assert!(!strip.contains(word), "summary main contains {word}");
        }
        let p_dev = strip.find("设备信息").unwrap();
        let p_rom = strip.find("ROM 信息").unwrap();
        let p_cfg = strip.find("配置信息").unwrap();
        let p_bat = strip.find("电池（实时与容量状态）").unwrap();
        let p_mem = strip.find("内存 (RAM)").unwrap();
        let p_drain = strip.find("放电与耗电数据速览").unwrap();
        assert!(
            p_dev < p_rom && p_rom < p_cfg && p_cfg < p_bat && p_bat < p_mem && p_mem < p_drain
        );
    }

    fn strip_details_for_test(html: &str) -> String {
        let mut out = String::new();
        let mut rest = html;
        while let Some(s) = rest.find("<details") {
            out.push_str(&rest[..s]);
            if let Some(e) = rest[s..].find("</details>") {
                rest = &rest[s + e + "</details>".len()..];
            } else {
                break;
            }
        }
        out.push_str(rest);
        out
    }

    const SUSPEND_SYNTH: &str = "\
DUMP OF SERVICE suspend_control_internal:
 | NAME | PID | TYPE | STATUS | ACTIVE COUNT | TOTAL TIME | MAX TIME | EVENT COUNT | WAKEUP COUNT | EXPIRE COUNT | PREVENT SUSPEND TIME | LAST CHANGE |
 | a600000.ssusb | --- | Kernel | Inactive | 10 | 17554628ms | 14231730ms | 10 | 0 | 0 | 0ms | 18751072ms |
----- Suspend Stats -----
success: 2028
fail: 421
DUMP OF SERVICE system_config:
01-01 13:32:23.696  1000 1 1 I PM      : suspend entry (s2idle)
01-01 13:32:23.794  1000 1 1 I PM      : suspend exit
";

    const CONN_SYNTH: &str = "\
DUMP OF SERVICE isub:
mSimState[0]=ABSENT
DUMP OF SERVICE telephony.registry:
  Phone Id=0
    mServiceState={mVoiceRegState=1(OUT_OF_SERVICE), mDataRegState=1(OUT_OF_SERVICE), mIsEmergencyOnly=true, registrationState=NOT_REG_SEARCHING}
  Bluetooth Battery drain: 163mAh
    bluetooth: 25.7 apps: 0.169
------ CHECKIN NETSTATS (x) ------
c,wifi,-1,all,0
b,1798808400,19376673,17618,1948764,11210,0
------ 0.021s was the duration of 'CHECKIN NETSTATS' ------
------ CHECKIN USAGESTATS (x) ------
      package=com.milink.service totalTimeUsed=3119 totalTimeVisible=3532 totalTimeFS=37502 appLaunchCount=1
------ 0.026s was the duration of 'CHECKIN USAGESTATS' ------
------ CHECKIN PROCSTATS (x) ------
pkgrun,com.android.providers.telephony,1001,37,com.android.phone,26155462,14:0
------ 0.053s was the duration of 'CHECKIN PROCSTATS' ------
";

    #[test]
    fn suspend_chain_panel_anchors_and_view_gate() {
        let recs = vec![rec_at("battery.time", "", 1_798_197_632_880_000)];
        let b = CtxBundle::new(&recs);
        let mut c = b.ctx(&recs, None, None, None, &[], None);
        assert!(suspend_chain_section(&c).is_none(), "None view → no panel");
        let v = bh_timelines::suspend_chain::build_view(SUSPEND_SYNTH, "src");
        c.suspend_chain = Some(&v);
        let s = suspend_chain_section(&c).expect("Some view with facts → panel");
        for anchor in [
            "id=\"tab-suspend-chain\"",
            "id=\"pv2-mod-suspend-chain\"",
            "id=\"pv2-sc-stats\"",
            "id=\"pv2-sc-wakelock-table\"",
            "id=\"pv2-sc-sequence\"",
        ] {
            assert!(s.contains(anchor), "missing {anchor}");
        }
        assert!(s.contains("a600000.ssusb"));
        assert!(s.contains("since_boot"));
        assert_eq!(s.matches("<section").count(), 1, "no nested section");
        // 空视图 → 不渲染。
        let empty = bh_timelines::suspend_chain::build_view("", "src");
        c.suspend_chain = Some(&empty);
        assert!(suspend_chain_section(&c).is_none());
    }

    #[test]
    fn connectivity_panel_anchors_and_view_gate() {
        let recs = vec![rec_at("battery.time", "", 1_798_197_632_880_000)];
        let b = CtxBundle::new(&recs);
        let mut c = b.ctx(&recs, None, None, None, &[], None);
        assert!(connectivity_section(&c).is_none());
        let v = bh_timelines::connectivity_facts::build_view(CONN_SYNTH, "src", vec![], None);
        c.connectivity = Some(&v);
        let s = connectivity_section(&c).expect("panel");
        for anchor in [
            "id=\"tab-connectivity\"",
            "id=\"pv2-mod-connectivity\"",
            "id=\"pv2-conn-sim\"",
            "id=\"pv2-conn-reg\"",
            "id=\"pv2-conn-bt\"",
            "id=\"pv2-conn-netstats\"",
            "id=\"pv2-conn-usage\"",
            "id=\"pv2-conn-proc\"",
        ] {
            assert!(s.contains(anchor), "missing {anchor}");
        }
        assert!(s.contains("ABSENT"));
        assert!(s.contains("163"));
        assert!(s.contains("25.7"));
        assert_eq!(s.matches("<section").count(), 1, "no nested section");
    }

    #[test]
    fn power_facts_insight_cards_render_c1_increment_fields() {
        let recs = vec![rec_at("battery.time", "", 1_798_197_632_880_000)];
        let b = CtxBundle::new(&recs);
        let mut c = b.ctx(&recs, None, None, None, &[], None);
        // 默认 power_facts 无增量字段 → 洞察卡为空（C1 未落地时降级）。
        assert!(power_facts_insight_cards(&c).is_empty());
        let mut pf = crate::ai_context::PowerFacts::default();
        pf.deep_doze_discharge_mah = Some(12.0);
        pf.light_doze_discharge_mah = Some(34.0);
        pf.screen_doze_discharge_mah = Some(5.0);
        pf.doze_subset_note = Some("deep/light/screen doze ⊂ screen_off ⊂ total".to_string());
        pf.caliber_notes = vec!["模型估算与设备上报不可混加".to_string()];
        pf.radio_network_facts = Some(crate::ai_context::AiRadioNetworkFacts {
            modem_controller: Some(crate::ai_context::AiControllerFacts {
                rail_mah: Some(10.0),
                rx_time_msec: Some(1000.0),
                tx_time_msec: Some(2000.0),
                idle_time_msec: Some(3000.0),
            }),
            ..Default::default()
        });
        pf.window_semantics = Some(crate::ai_context::AiWindowSemantics {
            note_zh: "窗口端点＝最后电池历史锚点".to_string(),
            window_end_anchor_us: Some(1_798_860_030_000_000),
        });
        c.power_facts = pf;
        let h = power_facts_insight_cards(&c);
        for anchor in [
            "id=\"pv2-pf-doze\"",
            "id=\"pv2-pf-radio\"",
            "id=\"pv2-pf-caliber\"",
            "id=\"pv2-pf-window\"",
        ] {
            assert!(h.contains(anchor), "missing {anchor}");
        }
        assert!(h.contains("模型估算与设备上报不可混加"));
        assert!(h.contains("Modem"));
        assert!(h.contains("⊂ screen_off"));
    }

    #[test]
    fn fgs_shows_stat_window_and_matched_event_log_timestamps() {
        // 19:20:32.880 +08:00 与 22:21:46 +08:00
        let recs = vec![
            rec_at(
                "app.foreground_service",
                "package|com.xiaomi.aicr|10134",
                1_798_197_632_880_000,
            ),
            rec_at("checkin.meta", "", 1_798_208_506_000_000),
        ];
        let fv = crate::fgs_wmct::FgsWmctView {
            face: "records/v1".into(),
            source_mode: "read-time".into(),
            source_id: "s".into(),
            report_version: Some(36),
            metric: "app.foreground_service".into(),
            record_total: 1,
            rows: vec![crate::fgs_wmct::FgsWmctRow {
                record_id: "r1".into(),
                entity_key: "package|com.xiaomi.aicr|10134".into(),
                total_time_msec: Some(10_256_268),
                count: Some(3),
                evidence: bh_record::json::EvidenceStrengthDto::High,
            }],
        };
        let t_evt = 1_798_182_904_667i64; // 12-25 15:15:04.667 +08:00
        let future_ms = 1_798_774_452_503i64; // 2027-01-01
        let events = vec![
            tl_ev(
                "Event",
                "am_foreground_service_start",
                t_evt,
                t_evt,
                "0,com.xiaomi.aicr/.access.AiCrCognitionService,0",
            ),
            tl_ev(
                "Event",
                "am_foreground_service_start",
                future_ms,
                future_ms,
                "0,com.xiaomi.aicr/.FutureSvc,0",
            ),
        ];
        let b = CtxBundle::new(&recs);
        let c = b.ctx(&recs, Some(&fv), None, None, &events, None);
        let h = fgs_section(&c).unwrap();
        assert!(
            h.contains("12-25 19:20:32.880"),
            "missing stat window start"
        );
        assert!(h.contains("12-25 22:21:46.000"), "missing stat window end");
        assert!(
            h.contains("12-25 15:15:04.667"),
            "missing matched event timestamp"
        );
        assert!(h.contains("AiCrCognitionService"));
        assert!(
            !h.contains("FutureSvc"),
            "out-of-window future event leaked"
        );
    }

    #[test]
    fn awl_zero_duration_folded_out_of_main_table() {
        let av = crate::aggregated_wakelock::AggregatedWakelockView {
            face: "records/v1".into(),
            source_mode: "read-time".into(),
            source_id: "s".into(),
            report_version: Some(36),
            metric: "app.aggregated_wakelock".into(),
            record_total: 2,
            rows: vec![
                crate::aggregated_wakelock::AwlRow {
                    record_id: "a".into(),
                    entity_key: "package|com.nonzero|1001".into(),
                    total_time_msec: Some(500),
                    bg_time_msec: Some(200),
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                },
                crate::aggregated_wakelock::AwlRow {
                    record_id: "b".into(),
                    entity_key: "package|com.zeroapp|1002".into(),
                    total_time_msec: Some(0),
                    bg_time_msec: Some(0),
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                },
            ],
        };
        let b = CtxBundle::new(&[]);
        let c = b.ctx(&[], None, Some(&av), None, &[], None);
        let h = awl_section(&c).unwrap();
        let main_part = strip_details_for_test(&h);
        assert!(main_part.contains("com.nonzero"));
        assert!(!main_part.contains("com.zeroapp"));
        assert!(h.contains("0 ms 时长条目（共 1 条"));
        assert!(h.contains("com.zeroapp"));
    }

    #[test]
    fn gcf_simple_chip_list_no_slot_segment_jargon() {
        let freqs: Vec<i64> = (0..32).map(|i| 288_000 + i * 100_000).collect();
        let mut all = freqs.clone();
        all.extend(freqs.iter().map(|f| f + 10_000));
        let rows: Vec<crate::cpu_frequency::GcfFrequencyRow> = all
            .iter()
            .enumerate()
            .map(|(i, f)| crate::cpu_frequency::GcfFrequencyRow {
                record_id: "g".into(),
                frequency_index: i as u64,
                freq_khz: *f,
            })
            .collect();
        let gv = crate::cpu_frequency::GcfCpuFrequencyView {
            face: "records/v1".into(),
            source_mode: "read-time".into(),
            source_id: "s".into(),
            report_version: Some(36),
            metric: "system.cpu_freq_table".into(),
            record_total: 1,
            frequency_row_total: rows.len() as u64,
            rows,
        };
        let b = CtxBundle::new(&[]);
        let c = b.ctx(&[], None, None, Some(&gv), &[], None);
        let h = gcf_section(&c).unwrap();
        let main_part = strip_details_for_test(&h);
        assert!(main_part.contains("支持的频率档位清单"));
        assert!(main_part.contains("class=\"pv2-gcf-chips\""));
        assert!(
            !main_part.contains("<svg"),
            "simplified GCF main uses compact chips instead of large SVG"
        );
        assert!(
            !main_part.contains("分段") && !main_part.contains("槽位"),
            "no confusing 分段/槽位 jargon in GCF main view"
        );
        assert!(!main_part.contains("freq_khz_"));
        assert!(h.contains("频率编号（frequency_index）"));
    }

    #[test]
    fn ctf_plain_period_label_and_no_slot_jargon() {
        let rows = vec![crate::cpu_frequency::CtfFrequencyRow {
            record_id: "c1".into(),
            entity_key: "package|com.example.app|10123".into(),
            freq_count: 3,
            frequency_index: 2,
            total_time_msec: Some(12_000),
            screen_off_time_msec: Some(4_000),
        }];
        let cv = crate::cpu_frequency::CtfCpuFrequencyView {
            face: "records/v1".into(),
            source_mode: "read-time".into(),
            source_id: "s".into(),
            report_version: Some(36),
            metric: "app.cpu_freq_time".into(),
            record_total: 1,
            frequency_row_total: 1,
            rows,
        };
        let b = CtxBundle::new(&[]);
        let mut ctx = b.ctx(&[], None, None, None, &[], None);
        ctx.ctf = Some(&cv);
        let h = ctf_section(&ctx).unwrap();
        assert!(h.contains("统计时间段（累计归属区间）："));
        assert!(!h.contains("槽位"));
        assert!(h.contains("应用 CPU 频率驻留明细表（前 20 个实体，点击展开）"));
    }

    #[test]
    fn estimated_header_divergence_truth_table() {
        let (div, reasons) =
            estimated_header_divergence(Some(3.0), Some(2.0), Some(4400.0), Some(1699.0));
        assert!(div && reasons.len() == 2, "{reasons:?}");

        let (normal, _) =
            estimated_header_divergence(Some(4300.0), Some(1700.0), Some(4400.0), Some(1699.0));
        assert!(!normal);

        assert!(
            !estimated_header_divergence(
                Some(4400.0 * 0.3),
                Some(100.0),
                Some(4400.0),
                Some(200.0)
            )
            .0
        );
        assert!(estimated_header_divergence(Some(4400.0 * 0.29), None, Some(4400.0), None).0);
        assert!(estimated_header_divergence(Some(4400.0 * 3.1), None, Some(4400.0), None).0);
        assert!(!estimated_header_divergence(None, Some(300.0), Some(4400.0), Some(150.0)).0);
        assert!(estimated_header_divergence(None, Some(301.0), Some(4400.0), Some(150.0)).0);
        assert!(!estimated_header_divergence(Some(1000.0), Some(20.0), None, None).0);
    }

    #[test]
    fn summary_renders_parse_warnings_safely_and_labels_scope() {
        use crate::history_timeline::{HistoryTimelineView, TimelineMeta, TruncateReason};
        let view = HistoryTimelineView {
            face: "history-timeline/v1".into(),
            source_mode: "read-time".into(),
            source_id: "s".into(),
            report_version: 35,
            meta: TimelineMeta {
                total_events: 0,
                embedded_events: 0,
                omitted_events: 0,
                truncated: false,
                reason: TruncateReason::None,
                anchored: false,
                unanchored_events: 0,
                original_time_end_ms: None,
                embedded_time_end_ms: None,
                original_domain_start_ms: None,
                original_domain_end_ms: None,
                embedded_domain_start_ms: None,
                embedded_domain_end_ms: None,
                total_source_rows: 0,
                embedded_source_rows: 0,
                omitted_source_rows: 0,
                source_truncated: false,
                source_reason: TruncateReason::None,
                source_original_domain_start_ms: None,
                source_original_domain_end_ms: None,
                source_embedded_domain_start_ms: None,
                source_embedded_domain_end_ms: None,
                source_sampled: false,
                lane_items_total: 0,
                lane_items_embedded: 0,
                curve_points_total: 0,
                curve_points_embedded: 0,
            },
            report_timezone: None,
            event_log_start_ms: None,
            warnings: vec!["uid-map mismatch 10039<script>alert(1)</script>".into()],
            warnings_total: 8,
            unavailable_sources: vec!["Event".into()],
            pm_present: false,
            curves: Vec::new(),
            lanes: Vec::new(),
            source_events: Vec::new(),
            apps: Vec::new(),
            broadcast_summary_skipped: 0,
            supplemental: Default::default(),
            raw_records: Vec::new(),
            bh_report_data: None,
            time_annotation_events: Vec::new(),
        };
        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.timeline_view = Some(&view);
        let h = summary_section(&c);
        assert!(h.contains("id=\"pv2-parse-warnings\""));
        assert!(h.contains("警告 8 条，不可用辅助来源 1 个"));
        assert!(h.contains("仅内嵌前 1 条摘要"));
        assert!(h.contains("uid-map mismatch 10039&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!h.contains("<script>alert(1)</script>"));
        assert!(
            h.contains("原始状态 Complete · 解析警告 8 条（见下方）")
                || h.contains("解析警告 8 条（见下方）")
        );
        assert!(h.contains("异常信号（case）"));
        assert!(!h.contains("异常信号（case＋B2）"));
        assert!(h.contains("合计 0 条不等于「设备无异常」") || h.contains("合计 0 不等于"));
    }

    fn classic_bh_minimal_data() -> crate::bh_report_model::BhReportData {
        use crate::bh_report_model::*;
        let core = BhSection {
            id: "aggregated-checkin".into(),
            title: "Aggregated Checkin Stats:".into(),
            kind: BhSectionKind::Summary,
            tables: vec![BhTable {
                headers: vec!["Metric".into(), "Value".into()],
                rows: vec![
                    BhRow::new(vec!["Screen Off Uptime".into(), "47m29.29s".into()]),
                    BhRow::new(vec!["App Wakeup Alarms".into(), "72 times".into()]),
                    BhRow::new(vec!["<script>x</script>".into(), "1&2".into()]),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let inline = BhSection {
            id: "userspace-wakelocks".into(),
            title: "Userspace Wakelocks:".into(),
            kind: BhSectionKind::Inline,
            tables: vec![BhTable {
                headers: vec!["Name".into()],
                rows: vec![BhRow::new(vec!["wl-a".into()])],
                ..Default::default()
            }],
            ..Default::default()
        };
        BhReportData {
            system: BhSystemData {
                realtime_text: "21h".into(),
                sections: vec![core, inline],
                sidebar: vec![],
            },
            history: BhHistoryData::default(),
            app: BhAppData {
                apps: vec![BhAppEntry {
                    uid: 1000,
                    name: "android".into(),
                    option_label: "android".into(),
                    sort_vals: [("audio.total_time_msec".to_string(), 1500.0)]
                        .into_iter()
                        .collect(),
                }],
                sort_options: vec![
                    BhSortOption {
                        value: "name".into(),
                        label: "Name".into(),
                        data_type: "".into(),
                    },
                    BhSortOption {
                        value: "audio.total_time_msec".into(),
                        label: "Audio time".into(),
                        data_type: "duration".into(),
                    },
                ],
                profiles: vec![],
                device_capacity_mah: 4000.0,
            },
            notes: vec![],
        }
    }

    fn classic_bh_view(data: Option<crate::bh_report_model::BhReportData>) -> crate::history_timeline::HistoryTimelineView {
        use crate::history_timeline::{HistoryTimelineView, TimelineMeta, TruncateReason};
        HistoryTimelineView {
            face: "history-timeline/v1".into(),
            source_mode: "read-time".into(),
            source_id: "s".into(),
            report_version: 35,
            meta: TimelineMeta {
                total_events: 0,
                embedded_events: 0,
                omitted_events: 0,
                truncated: false,
                reason: TruncateReason::None,
                anchored: false,
                unanchored_events: 0,
                original_time_end_ms: None,
                embedded_time_end_ms: None,
                original_domain_start_ms: None,
                original_domain_end_ms: None,
                embedded_domain_start_ms: None,
                embedded_domain_end_ms: None,
                total_source_rows: 0,
                embedded_source_rows: 0,
                omitted_source_rows: 0,
                source_truncated: false,
                source_reason: TruncateReason::None,
                source_original_domain_start_ms: None,
                source_original_domain_end_ms: None,
                source_embedded_domain_start_ms: None,
                source_embedded_domain_end_ms: None,
                source_sampled: false,
                lane_items_total: 0,
                lane_items_embedded: 0,
                curve_points_total: 0,
                curve_points_embedded: 0,
            },
            report_timezone: None,
            event_log_start_ms: None,
            warnings: Vec::new(),
            warnings_total: 0,
            unavailable_sources: Vec::new(),
            pm_present: false,
            curves: Vec::new(),
            lanes: Vec::new(),
            source_events: Vec::new(),
            apps: Vec::new(),
            broadcast_summary_skipped: 0,
            supplemental: Default::default(),
            raw_records: Vec::new(),
            bh_report_data: data,
            time_annotation_events: Vec::new(),
        }
    }

    #[test]
    fn summary_classic_bh_block_renders_core_expanded_and_escapes() {
        let view = classic_bh_view(Some(classic_bh_minimal_data()));
        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.timeline_view = Some(&view);
        let h = summary_section(&c);
        assert!(h.contains("id=\"pv2-classic-bh-summary\""));
        // 核心表行数与数据源一致（3 行）。
        assert!(h.contains("Aggregated Checkin Stats:（3 行）"));
        assert!(h.contains("72 times"));
        // UI-5 label 口径注记。
        assert!(h.contains("灭屏期间 CPU 清醒时长，非灭屏总时长"));
        assert!(h.contains("口径注记"));
        assert!(h.contains("*job.deadline*"));
        // HTML 特殊字符被 escape。
        assert!(h.contains("&lt;script&gt;x&lt;/script&gt;"));
        assert!(h.contains("1&amp;2"));
        assert!(!h.contains("<script>x</script>"));
        // 核心展开（无 details 包裹核心表），其余分节折叠且不带 open。
        assert!(h.contains("<details class=\"pv2-details\"><summary>Userspace Wakelocks:（1 行，点击展开）</summary>"));
        assert!(!h.contains("<details open"));
        // App Stats 折叠入口存在，指标列不截断。
        assert!(h.contains("App Stats 按 App 指标总表（1 个应用 × 1 项指标"));
        assert!(h.contains("Audio time"));
        // 无重复 id：容器 id 只出现一次。
        assert_eq!(h.matches("id=\"pv2-classic-bh-summary\"").count(), 1);
        // 不引入 Timeline 冻结类名/锚点。
        let block_start = h.find("id=\"pv2-classic-bh-summary\"").unwrap();
        let block_end = h[block_start..].find("放电与耗电数据速览").map(|i| block_start + i).unwrap_or(h.len());
        let block = &h[block_start..block_end];
        assert!(!block.contains("class=\"tl-") && !block.contains("id=\"tl-"));
        assert!(!block.contains(" active"));
    }

    #[test]
    fn summary_classic_bh_block_none_source_no_fake_table() {
        let view = classic_bh_view(None);
        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.timeline_view = Some(&view);
        let h = summary_section(&c);
        assert!(h.contains("id=\"pv2-classic-bh-summary\""));
        assert!(h.contains("未加载经典 BH 汇总数据源"));
        assert!(!h.contains("Aggregated Checkin Stats:（"));
        // 无 timeline_view 时同样诚实降级，不 panic。
        let mut c2 = b.ctx(&[], None, None, None, &[], None);
        c2.timeline_view = None;
        let h2 = summary_section(&c2);
        assert!(h2.contains("未加载经典 BH 汇总数据源"));
    }

    fn brightness_test_events() -> Vec<crate::history_timeline::TimelineSourceEvent> {
        vec![
            tl_ev("Battery History", "Screen", 0, 1_000, "true"),
            tl_ev("Battery History", "Screen", 1_000, 2_000, "false"),
            tl_ev("Battery History", "Brightness", 100, 400, "0"),
            tl_ev("Battery History", "Brightness", 400, 700, "1"),
            tl_ev("Battery History", "Brightness", 700, 1_000, "0"),
        ]
    }

    #[test]
    fn timeline_brightness_separates_real_dark_from_unrecorded() {
        let got = calibrate_brightness(&brightness_test_events());
        assert_eq!(got.screen_on_ms, 1_000);
        assert_eq!(got.by_bucket.get(&0), Some(&600));
        assert_eq!(got.by_bucket.get(&1), Some(&300));
        assert_eq!(got.unrecorded_ms, 100);
        assert_eq!(pct_text(600, 900), "66.67%");
        assert!(brightness_bucket_name(0).0.contains("非 0%"));
        assert!(brightness_bucket_name(0).0.contains("dark"));
    }

    #[test]
    fn timeline_doze_and_numeric_units_use_aosp_semantics() {
        assert!(doze_mode_name("light").0.contains("浅度休眠"));
        assert!(doze_mode_name("full").0.contains("深度休眠"));
        assert!(doze_mode_name("full").0.contains("DEVICE_IDLE_MODE_DEEP"));
        assert_eq!(doze_mode_name("off").1, "Device Idle off");
        assert_eq!(
            calibrated_numeric_range("Temperature", 250.0, 350.0).as_deref(),
            Some("25.0 – 35.0 °C")
        );
        assert_eq!(
            calibrated_numeric_range("Voltage", 3_660.0, 4_244.0).as_deref(),
            Some("3,660 – 4,244 mV（3.660 – 4.244 V）")
        );
        assert_eq!(
            calibrated_numeric_range("Battery Level", 30.0, 88.0).as_deref(),
            Some("30 – 88%")
        );
        assert_eq!(
            calibrated_numeric_range("Coulomb charge", 701.0, 1_803.0).as_deref(),
            Some("701 – 1,803 mAh")
        );
    }

    #[test]
    fn timeline_calibration_panel_is_external_bilingual_and_data_driven() {
        let mut events = brightness_test_events();
        events.extend([
            tl_ev("Battery History", "Doze", 0, 1_000, "full"),
            tl_ev("Battery History", "Temperature", 0, 500, "250"),
            tl_ev("Battery History", "Temperature", 500, 1_000, "350"),
            tl_ev("Battery History", "Voltage", 0, 1_000, "3660"),
        ]);
        let tl_ctx = crate::history_timeline::TimelineContext {
            source_events: events,
            ..Default::default()
        };
        let view = crate::history_timeline::build_history_timeline_view_with_context(
            &[],
            "test",
            35,
            &tl_ctx,
        );
        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.timeline_view = Some(&view);
        let h = timeline_calibration_panel(&c, false);
        assert!(h.contains("id=\"pv2-timeline-calibration\""));
        assert!(!h.contains("id=\"pv2-timeline-calibration\" hidden"));
        assert!(h.contains("id=\"pv2-tl-brightness-calibration\""));
        assert!(h.contains("id=\"pv2-tl-doze-calibration\""));
        assert!(h.contains("id=\"pv2-tl-numeric-calibration\""));
        assert!(h.contains("id=\"pv2-tl-metric-definitions\""));
        assert!(h.contains("100 ms"));
        assert!(h.contains("600 ms"));
        assert!(h.contains("66.67%"));
        assert!(h.contains("首个 Sb 之前"));
        assert!(h.contains("before the first Sb"));
        assert!(h.contains("SCREEN_BRIGHTNESS_DARK"));
        assert!(h.contains("DEVICE_IDLE_MODE_DEEP"));
        assert!(h.contains("25.0 – 35.0 °C"));
        assert!(h.contains("3,660 mV"));
        assert!(h.contains("not dBm"));
        assert!(h.contains("pv2-tl-zh"));
        assert!(h.contains("pv2-tl-en"));
        assert!(h.contains("id=\"pv2-tl-lock-ssot\""));
        assert!(h.contains("partial_max_duration_msec"));
        assert!(!h.contains("<section"));
        assert!(!h.contains("#tab-timeline"));
        let hidden = timeline_calibration_panel(&c, true);
        assert!(hidden.contains("id=\"pv2-timeline-calibration\" hidden"));
    }

    #[test]
    fn power_bilingual_text_has_local_language_pair_and_escapes() {
        let html = power_bi("屏幕 <高亮>", "Screen <bright>");
        assert!(html.contains("data-i18n-skip=\"1\""));
        assert!(html.contains("pv2-power-zh"));
        assert!(html.contains("pv2-power-en"));
        assert!(html.contains("屏幕 &lt;高亮&gt;"));
        assert!(html.contains("Screen &lt;bright&gt;"));
        assert!(POWER_BILINGUAL_CSS.contains("html[lang=\"en\"]"));
    }

    fn ssot_hist_rec(
        id: u8,
        entity: &str,
        token: &str,
        tr: &str,
        t_ms: i64,
        pool_uid: i64,
    ) -> bh_record::StandardRecord {
        use bh_domain::entity::EntityKey;
        use bh_domain::ids::{Id32, RecordKind};
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::quality::Quality;
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};
        let metric = if entity.is_empty() {
            "system.history.event"
        } else {
            "app.history.event"
        };
        let scope = AggregationScope::since_charged();
        let t_us = t_ms * 1000;
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: Some(t_us),
            entity_key: EntityKey(entity.to_string()),
            record_kind: RecordKind::Sample,
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([9; 32]),
            record_id: Id32([id; 32]),
        };
        let mut values = BTreeMap::new();
        values.insert(
            "token".into(),
            bh_record::RecordValue::Str(token.to_string()),
        );
        if !tr.is_empty() {
            values.insert(
                "transition".into(),
                bh_record::RecordValue::Str(tr.to_string()),
            );
        }
        values.insert(
            "source_event_seq".into(),
            bh_record::RecordValue::Int(id as i64),
        );
        values.insert("token_index".into(), bh_record::RecordValue::Int(0));
        if token == "Ewl" {
            values.insert("pool_index".into(), bh_record::RecordValue::Int(7));
            values.insert("pool_uid".into(), bh_record::RecordValue::Int(pool_uid));
            values.insert(
                "pool_string".into(),
                bh_record::RecordValue::Str("FakeLongLock".to_string()),
            );
        }
        bh_record::StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: Some(TimePoint::new(
                Clock::WallClock,
                t_us,
                SegmentId(0),
                TimeQuality::Exact,
            )),
            values,
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn b2_default_lock_skip_and_timeline_ssot_panel_share_facts() {
        // 1h Doze + 未闭合 Ewl（旧规则会生成满段 1h intrusion）+ 闭合 2h Ewl（若无对账会报长锁）
        let hist = vec![
            ssot_hist_rec(1, "", "Sd", "+", 0, 0),
            ssot_hist_rec(2, "uid|10123|0", "Ewl", "", 0, 10123),
            ssot_hist_rec(3, "uid|10123|0", "Ewl", "+", 10_000, 10123),
            ssot_hist_rec(4, "uid|10123|0", "Ewl", "-", 7_210_000, 10123),
        ];
        let report =
            crate::history_findings::derive_history_findings(&hist, &"0".repeat(64), 0, &[], None);
        assert!(report
            .findings
            .iter()
            .all(|f| f.rule_id != "B-KWL-SESSION" && f.rule_id != "B-DOZE-INTRUSION"));
        let view = crate::build_history_findings_view(&report, "src-ssot", 36);
        let facts = crate::history_lock_facts::build_history_lock_facts(&hist, &[], 0, &[], None);
        let power_view = crate::power_insights::build_power_insights(
            &crate::power_insights::PowerInsightsInput {
                raw_records: &[],
                history_records: &hist,
                lock_facts: Some(&facts),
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
                source_id: "src-ssot",
            },
            &crate::PowerInsightsConfig::default(),
        );

        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.history_findings = Some(&view);
        c.power = &power_view;

        let b2_html = b2_section(&c).unwrap();
        assert!(b2_html.contains("id=\"pv2-b2-lock-skip-note\""));
        assert!(b2_html.contains("RULE_PENDING_VALIDATION"));
        assert!(b2_html.contains("B2 本次无异常命中"));

        let tl_view = crate::history_timeline::build_history_timeline_view_with_context(
            &[],
            "src-ssot",
            36,
            &crate::history_timeline::TimelineContext::default(),
        );
        c.timeline_view = Some(&tl_view);
        let tl_html = timeline_calibration_panel(&c, false);
        assert!(tl_html.contains("id=\"pv2-tl-lock-ssot\""));
        assert!(tl_html.contains("B-KWL-SESSION=RULE_PENDING_VALIDATION"));
        assert!(tl_html.contains("B-DOZE-INTRUSION=RULE_PENDING_VALIDATION"));
        assert!(!tl_html.contains("#tab-timeline"));
    }

    // ---- K6b：UI-1 / UI-2 / N-4 / N-6 / 原则5 / P2-2 新增测试 ----

    fn k6b_vendor_series(
        metric: &str,
        unit: &str,
        samples: &[(i64, i64)],
    ) -> bh_vendor::VendorSeries {
        bh_vendor::VendorSeries {
            metric_name: metric.to_string(),
            entity_ref: "hardware:battery".to_string(),
            unit: unit.to_string(),
            clock: bh_vendor::VendorClock::WallClock,
            epoch: bh_vendor::VendorEpoch::UnixUs,
            valid_from: samples.first().map(|s| s.0).unwrap_or(0),
            valid_to: samples.last().map(|s| s.0).unwrap_or(1),
            samples: samples
                .iter()
                .map(|(t, v)| bh_vendor::VendorSample { t: *t, value: *v })
                .collect(),
            gaps: vec![],
            reason_code: "VENDOR_EXTENSION".to_string(),
        }
    }

    fn k6b_vendor_ingest(series: Vec<bh_vendor::VendorSeries>) -> bh_vendor::VendorIngest {
        bh_vendor::VendorIngest {
            document: bh_vendor::VendorExtension {
                format: "vendor-extension/v1".to_string(),
                schema_fingerprint: "0".repeat(64),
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
            source_id: "k6b-test".to_string(),
        }
    }

    fn k6b_empty_view() -> crate::power_insights::PowerInsightsView {
        CtxBundle::new(&[]).power
    }

    #[test]
    fn ui1_summary_battery_status_cycle_and_vendor_long_coverage() {
        let t0: i64 = 1_798_208_506_000_000;
        let h: i64 = 3_600_000_000;
        let vendor = k6b_vendor_ingest(vec![
            // 单点 0 毛刺（3 → 0 → 28）应剔除，首末 3 → 28。
            k6b_vendor_series("mca.csv.bms_cycle_count", "count", &[(t0, 3), (t0 + h, 0), (t0 + 2 * h, 28)]),
            k6b_vendor_series("mca.csv.soh", "percent", &[(t0, 92), (t0 + 2 * h, 91)]),
            k6b_vendor_series("mca.csv.fcc", "mAh", &[(t0, 4300), (t0 + 2 * h, 4350)]),
            k6b_vendor_series("mca.csv.uisoc", "percent", &[(t0, 80), (t0 + 2 * h, 60)]),
            k6b_vendor_series("mca.csv.temp", "deci_celsius", &[(t0, 310), (t0 + 2 * h, 340)]),
            k6b_vendor_series("mca.csv.volt", "mV", &[(t0, 3900), (t0 + 2 * h, 3800)]),
            k6b_vendor_series("mca.csv.curr", "mA", &[(t0, 100), (t0 + h, -500), (t0 + 2 * h, 150)]),
        ]);
        let view = crate::power_insights::build_power_insights(
            &crate::power_insights::PowerInsightsInput {
                raw_records: &[],
                history_records: &[],
                lock_facts: None,
                clear_times_us: &[],
                overflow_time_us: None,
                report_version: Some(36),
                raw_text: None,
                vendor: Some(&vendor),
                power_window: None,
                report_timezone: Some("Asia/Shanghai"),
                extra_packages: &[],
                finding_windows: &[],
                evidence_gate: true,
                source_id: "k6b-test",
            },
            &crate::PowerInsightsConfig::default(),
        );
        let bs = &view.summary_battery_status;
        assert_eq!(bs.cycle_first, Some(3.0));
        assert_eq!(bs.cycle_last, Some(28.0));
        assert_eq!(bs.cycle_glitch_removed, 1);
        assert_eq!(bs.soh_pct, Some(91.0));
        assert!(bs.fcc_vendor);
        assert_eq!(bs.temp_c, Some(34.0));
        assert_eq!(bs.soc_first_pct, Some(80.0));
        assert_eq!(bs.soc_last_pct, Some(60.0));
        assert!(!view.summary_vendor_long_series.is_empty());
        assert!(!view.overview_current_points.is_empty());
        // skip_serializing：序列化 JSON 不含新字段（schema/字节不变）。
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("overview_current_points"));
        assert!(!json.contains("summary_battery_status"));
        assert!(!json.contains("summary_vendor_long_series"));
        assert!(!json.contains("overview_current_source_label"));

        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.power = &view;
        let html = summary_section(&c);
        assert!(html.contains("电池循环次数（BMS）"));
        assert!(html.contains("3 → 28 次"));
        assert!(html.contains("剔除单点 0 毛刺 1 处"));
        assert!(html.contains("电池状态摘要（窗口读数与健康）"));
        assert!(html.contains("BMS 满充容量（mAh）"));
        assert!(html.contains("来源：厂商 CSV / nature=vendor_reported"));
        assert!(html.contains("厂商长周期电流与 SOC 覆盖图（全周期）"));
        assert!(html.contains("id=\"pv2-vendor-long-coverage\""));
        assert!(html.contains("grid-column:1 / -1"));
        // 放电动态条数标题（不再写死前 8 个）。
        assert!(!html.contains("标准档前 8 个"));
    }

    #[test]
    fn ui1_summary_no_vendor_na_not_fake_zero() {
        let b = CtxBundle::new(&[]);
        let c = b.ctx(&[], None, None, None, &[], None);
        let html = summary_section(&c);
        assert!(html.contains("电池循环次数（BMS）"));
        assert!(html.contains("N/A（未获取厂商循环序列）"));
        assert!(html.contains("N/A（未获取厂商长周期序列）"));
        assert!(html.contains("电池状态摘要（窗口读数与健康）"));
        assert!(!html.contains("0 → 0 次"));
    }

    #[test]
    fn principle5_kpi_shows_matched_and_emitted() {
        let mut b = CtxBundle::new(&[]);
        b.findings.matched_count = 70;
        b.findings.emitted_count = 64;
        b.findings.truncated = true;
        let report =
            crate::history_findings::derive_history_findings(&[], &"0".repeat(64), 0, &[], None);
        let mut view = crate::build_history_findings_view(&report, "src", 36);
        view.matched_count = 5;
        view.emitted_count = 3;
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.history_findings = Some(&view);
        let html = summary_section(&c);
        assert!(html.contains("命中 75 · 展示 67"));
        assert!(html.contains("case：命中 70 展示 64"));
        assert!(html.contains("B2：命中 5 展示 3"));
        assert!(html.contains("默认跳过锁规则不计入"));
    }

    #[test]
    fn n4_model_coverage_warning_in_summary_and_ranking() {
        let mut view = k6b_empty_view();
        view.model_coverage = crate::power_insights::model_coverage_view(Some(1000.0), Some(500.0));
        assert!(view.model_coverage.as_ref().unwrap().underestimated);
        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.power = &view;
        let sum = summary_section(&c);
        assert!(sum.contains("id=\"pv2-sum-model-cov\""));
        assert!(sum.contains("50.0%"));
        assert!(sum.contains("不在 per-app 排名中"));
        let pw = power_section(&c, false);
        assert!(pw.contains("id=\"pv2-cum-model-cov\""));
        assert!(pw.contains("不在 per-app 排名中"));
        // 正常覆盖：不输出告警框，仅口径文字。
        let mut view2 = k6b_empty_view();
        view2.model_coverage = crate::power_insights::model_coverage_view(Some(1000.0), Some(1000.0));
        assert!(!view2.model_coverage.as_ref().unwrap().underestimated);
        c.power = &view2;
        let sum2 = summary_section(&c);
        assert!(!sum2.contains("pv2-model-cov-warn"));
        assert!(sum2.contains("id=\"pv2-sum-model-cov\""));
    }

    #[test]
    fn n6_current_sign_and_stats_note_in_current_card() {
        let mut view = k6b_empty_view();
        view.overview_current_points = vec![(0, 100.0), (3_600_000_000, 150.0)];
        view.overview_current_source_label = "mca.csv.curr（放电正/充电负，vendor_reported）".to_string();
        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.power = &view;
        let pw = power_section(&c, false);
        assert!(pw.contains("id=\"pv2-current-curve-card\""));
        assert!(pw.contains("充电电流取绝对值（原始充电电流为负）"));
        assert!(pw.contains("mean 含短时亮屏/负载尖峰"));
        assert!(pw.contains("展开大图"));
        assert!(pw.contains("放电电流放大"));
        assert!(pw.contains("data-pv2-cur-range=\"24h\""));
        assert!(pw.contains("id=\"pv2-cur-points-data\""));
    }

    #[test]
    fn p2_2_uid_none_total_na_and_sorted_last() {
        use crate::estimated_power_text::{
            EstimatedPowerParseResult, EstimatedPowerSection, PowerComponentMah, PowerUidPowerRow,
        };
        let comp = |key: &str, mah: f64| PowerComponentMah {
            key: key.to_string(),
            label_zh: key.to_string(),
            mah,
            apps_mah: None,
            duration_ms: None,
        };
        let row = |uid: i64, total: Option<f64>, mah: f64| PowerUidPowerRow {
            uid,
            uid_raw: format!("u0a{uid}"),
            total_mah: total,
            buckets: vec![],
            components: vec![comp("cpu", mah)],
            by_mode: vec![],
        };
        let section = EstimatedPowerSection {
            capacity_mah: Some(8000.0),
            computed_drain_mah: Some(100.0),
            actual_drain_mah: None,
            raw_capacity_line: None,
            global_components: vec![],
            global_by_mode: vec![],
            uid_rows: vec![row(1, None, 5.0), row(2, Some(50.0), 50.0), row(3, Some(20.0), 20.0)],
        };
        let mut view = k6b_empty_view();
        view.estimated_power = EstimatedPowerParseResult {
            found: true,
            section_count: 1,
            section: Some(section),
            skipped_uid_rows: 0,
            reason_code: None,
            note: String::new(),
        };
        let b = CtxBundle::new(&[]);
        let mut c = b.ctx(&[], None, None, None, &[], None);
        c.power = &view;
        let pw = power_section(&c, false);
        assert!(pw.contains("1 行无行首总量（N/A）"));
        // None 行（uid 1）不参与堆叠排行。
        assert!(!pw.contains("uid 1 ·"));
        // Some 行按降序：uid 2（50）在 uid 3（20）之前。
        let pos2 = pw.find("uid 2 ·").expect("uid 2 堆叠行");
        let pos3 = pw.find("uid 3 ·").expect("uid 3 堆叠行");
        assert!(pos2 < pos3);
    }

    #[test]
    fn ui2_current_curve_js_node_runtime_check() {
        match std::process::Command::new("node").arg("--version").output() {
            Ok(o) if o.status.success() => {}
            _ => {
                eprintln!("node unavailable; skipping current curve runtime check");
                return;
            }
        }
        let dir = std::env::temp_dir().join(format!("bh_k6b_cur_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let js_path = dir.join("cur.js");
        std::fs::write(&js_path, CURRENT_CURVE_JS).unwrap();
        let harness = r#"
const api = require(process.argv[2]);
const H = 3600000000;
let pts = [];
for (let i = 0; i <= 48; i++) pts.push([i*H, 50 + (i%3)]);
pts[10][1] = -3000;
pts[20][1] = 1500;
const now = 48*H;
const r1 = api.filterRange(pts, "1h", now);
if (r1.length !== 2) { console.error("FAIL 1h count " + r1.length); process.exit(1); }
const r24 = api.filterRange(pts, "24h", now);
if (r24.length !== 25) { console.error("FAIL 24h count " + r24.length); process.exit(1); }
const rAll = api.filterRange(pts, "all", now);
if (rAll.length !== pts.length) { console.error("FAIL all count"); process.exit(1); }
const full = api.dischargeYRange(pts, false);
const zoom = api.dischargeYRange(pts, true);
if (!(zoom.max < full.max)) { console.error("FAIL zoom.max " + zoom.max + " !< full.max " + full.max); process.exit(1); }
if (!(zoom.max < 1500)) { console.error("FAIL zoom p98 should exclude 1500 spike, got " + zoom.max); process.exit(1); }
const env = api.envelope(pts, 20);
const envMax = Math.max.apply(null, env.points.map(function(p){return p[1];}));
const envMin = Math.min.apply(null, env.points.map(function(p){return p[1];}));
if (envMax !== 1500) { console.error("FAIL envelope lost max peak " + envMax); process.exit(1); }
if (envMin !== -3000) { console.error("FAIL envelope lost min peak " + envMin); process.exit(1); }
const svg = api.buildSvg(env.points, zoom.min, zoom.max, 960, 300);
if (svg.indexOf('font-size="12"') < 0 || svg.indexOf('<polyline') < 0) { console.error("FAIL svg ticks/polyline"); process.exit(1); }
const dw = api.lastDischargeWindow(pts);
if (!dw || dw.to !== 48*H) { console.error("FAIL discharge window"); process.exit(1); }
console.log("CUR_OK zoomMax=" + zoom.max + " fullMax=" + full.max + " envN=" + env.renderedCount);
"#;
        let harness_path = dir.join("check.js");
        std::fs::write(&harness_path, harness).unwrap();
        let out = std::process::Command::new("node")
            .arg(&harness_path)
            .arg(&js_path)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            out.status.success(),
            "node current curve check failed:\n{stdout}\n{stderr}"
        );
        assert!(stdout.contains("CUR_OK"), "unexpected stdout: {stdout}");
    }
}
