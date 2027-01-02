//! 自包含静态 HTML 报告（P27／M2，Design §3.4；`export --format html`）。
//!
//! 红线：
//! - 脱敏、离线、自包含：无 CDN/网络请求/服务端依赖；内联 CSS/JS；CSP 禁外部源。
//! - 所有来自日志/记录的文本按**不可信内容**处理：HTML 转义＋嵌入 JSON 的 `<` 转义。
//! - 明确显示数据窗口/桶宽/截断/工具版本/case 版本；有限交互（tab/过滤/嵌入帧渲染），
//!   不承诺未嵌入数据范围的任意缩放。
//! - series 着色依据 series-metadata/v1 的 nature（不在前端硬编码来源判断）；
//!   VendorReported 标注「厂商上报·未独立校准」，不与 Estimated 同轴归一。
//! - findings（P32）：Findings tab 实装 findings/v1 有界渲染（异常信号＋证据引用＋
//!   跳过规则；派生信号·启发式阈值·非因果断言）；确定性＋转义红线不变。
//! - 确定性：无当前时间/随机 ID/机器绝对路径；两次导出逐字节一致。
//!
//! P31／M4（ADR-D6 展示后置→展示集成）：
//! - 预计算帧 series_id 改 canonical "<metric>|<source_id>"（series-metadata join 键）；
//!   主渲染器按 series-data 的 nature 着色（colors map 经元数据 join，非硬编码来源）。
//! - vendor 旁路存在时新增独立 Vendor 面板（ADR-D6 允许「追加线条/独立 panel」二选一；
//!   选独立 panel：vendor 有效窗口与 records 观测窗口天然不同，避免混窗）：每 clock 组
//!   一帧（同一 query 契约 run_query vendor 路由），紫色系＋「厂商上报·未独立校准」标注＋
//!   缺口声明灰色区域（附登记原因码）；不与 Estimated 求和/同轴归一化。
//! - 无 vendor case：无 Vendor tab/无 vendor-* 数据块（除 canonical series_id 与 nature
//!   着色外逐字节不变）。vendor 面板 DTO 为报告内部展示结构，非新版本化契约。

use std::collections::BTreeMap;
use std::path::Path;

use bh_record::json::StandardRecordDto;
use bh_store::CaseReader;

use crate::{
    analysis_window, ExportManifest, OutputError, SummaryWindow, EXPORT_MANIFEST_FILE,
    EXPORT_SCHEMA_VERSION,
};

/// 报告文件名（固定）。
pub const HTML_REPORT_FILE: &str = "report.html";
/// 证据表嵌入记录上限（canonical 序前 N；超出标 truncated）。
pub const HTML_EVIDENCE_LIMIT: usize = 200;
/// 预计算帧 series 上限。
const FRAME_SERIES_LIMIT: usize = 8;
/// 预计算帧宽度（像素）。
const FRAME_WIDTH_PX: u32 = 800;

/// HTML 不可信内容转义（& < > " '）。
pub(crate) fn html_escape(s: &str) -> String {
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

/// 嵌入 <script> 的 JSON：serde_json 序列化＋`<` 转义为 \\u003c（防 </script> 注入）。
pub(crate) fn json_for_script<T: serde::Serialize>(value: &T) -> Result<String, OutputError> {
    let json = serde_json::to_string(value)
        .map_err(|e| OutputError::Internal(format!("report json serialize: {e}")))?;
    Ok(json.replace('<', "\\u003c"))
}

/// metric 计数（降序＋字典序 tie-break，确定性）。
fn top_metrics(records: &[bh_record::StandardRecord], limit: usize) -> Vec<(String, u64)> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for rec in records {
        *counts.entry(rec.order_key.metric_name.clone()).or_default() += 1;
    }
    let mut v: Vec<(String, u64)> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(limit);
    v
}

fn kpi_cards(items: &[(&str, String)]) -> String {
    let cards = items
        .iter()
        .map(|(label, value)| {
            format!(
                "<div class=\"kpi-card\"><span>{}</span><strong>{}</strong></div>",
                html_escape(label),
                html_escape(value)
            )
        })
        .collect::<Vec<_>>()
        .join("");
    format!("<div class=\"kpi-grid\">{cards}</div>")
}

fn bar_chart(id: &str, title: &str, rows: &[(String, f64)], unit: &str) -> String {
    if rows.is_empty() {
        return format!(
            "<div class=\"visual-card\" data-visual=\"{}\"><h3>{}</h3><p class=\"note\">无可绘制数据</p></div>",
            html_escape(id),
            html_escape(title)
        );
    }
    let max = rows.iter().map(|(_, value)| *value).fold(0.0_f64, f64::max);
    let height = rows.len() * 30 + 12;
    let mut svg = format!(
        "<svg viewBox=\"0 0 760 {height}\" role=\"img\" aria-label=\"{}\">",
        html_escape(title)
    );
    for (index, (label, value)) in rows.iter().enumerate() {
        let y = index * 30 + 8;
        let width = if max > 0.0 { value / max * 420.0 } else { 0.0 };
        let number = if value.fract() == 0.0 {
            format!("{value:.0}")
        } else {
            format!("{value:.2}")
        };
        let display_label = if label.chars().count() > 42 {
            format!("{}…", label.chars().take(41).collect::<String>())
        } else {
            label.clone()
        };
        svg.push_str(&format!(
            "<text x=\"0\" y=\"{}\" font-size=\"11\" fill=\"#334155\">{}<title>{}</title></text><rect x=\"230\" y=\"{}\" width=\"{:.2}\" height=\"16\" rx=\"3\" fill=\"#2f81f7\"><title>{}: {}{}</title></rect><text x=\"{}\" y=\"{}\" font-size=\"11\" fill=\"#334155\">{}{}</text>",
            y + 12,
            html_escape(&display_label),
            html_escape(label),
            y,
            width,
            html_escape(label),
            number,
            html_escape(unit),
            660,
            y + 12,
            number,
            html_escape(unit)
        ));
    }
    svg.push_str("</svg>");
    format!(
        "<div class=\"visual-card\" data-visual=\"{}\"><h3>{}</h3>{svg}</div>",
        html_escape(id),
        html_escape(title)
    )
}

fn count_bars<T>(
    values: impl IntoIterator<Item = T>,
    key: impl Fn(T) -> String,
) -> Vec<(String, f64)> {
    let mut counts = BTreeMap::new();
    for value in values {
        *counts.entry(key(value)).or_insert(0_u64) += 1;
    }
    counts
        .into_iter()
        .map(|(label, count)| (label, count as f64))
        .collect()
}

/// 预计算时间轴帧（Sample/Event 族；Interval 族需 end_value_key 语义，走 query 命令）。
/// 无单一时钟域或无可查询记录 → None（报告显式注明，不混域）。
fn precomputed_frame(
    case: &Path,
    records: &[bh_record::StandardRecord],
    window: &SummaryWindow,
) -> Option<String> {
    use bh_query::{
        AggregationKind, QueryStrategy, SeriesRequest, TimelineQuery, QUERY_SCHEMA_VERSION,
    };
    let axis = match window.axis.as_deref() {
        Some("wall_clock") => bh_query::TimeAxis::WallClock,
        Some("elapsed_realtime") => bh_query::TimeAxis::ElapsedRealtime,
        Some("uptime") => bh_query::TimeAxis::Uptime,
        Some("kernel_monotonic") => bh_query::TimeAxis::KernelMonotonic,
        _ => return None, // mixed / 无时间记录：不混域
    };
    let from = window.from?;
    let to = window.to?;
    // 候选 series：(metric, entity, scope, source, segment, kind) 分组，取首个数值键。
    let mut groups: BTreeMap<
        (
            String,
            String,
            String,
            String,
            u32,
            bh_domain::ids::RecordKind,
        ),
        String,
    > = BTreeMap::new();
    for rec in records {
        let kind = rec.order_key.record_kind;
        match kind {
            bh_domain::ids::RecordKind::Sample | bh_domain::ids::RecordKind::Annotation => {}
            _ => continue, // Aggregate/Interval 不入预计算帧
        }
        let Some(tp) = rec.time else { continue };
        if tp.clock != axis.clock() {
            continue;
        }
        let value_key = rec.values.iter().find_map(|(k, v)| match v {
            bh_record::RecordValue::Int(_) | bh_record::RecordValue::Float(_) => Some(k.clone()),
            _ => None,
        });
        let Some(value_key) = value_key else { continue };
        let key = (
            rec.order_key.metric_name.clone(),
            rec.order_key.entity_key.0.clone(),
            rec.order_key.scope_key.clone(),
            rec.order_key.source_id.to_hex(),
            tp.segment_id.0,
            kind,
        );
        groups.entry(key).or_insert(value_key);
    }
    let series: Vec<SeriesRequest> = groups
        .into_iter()
        .take(FRAME_SERIES_LIMIT)
        .map(
            |((metric, entity, scope, source, segment, kind), value_key)| SeriesRequest {
                // P31：canonical series_id（"<metric>|<source_id>"，series-metadata
                // 约定）→ 渲染器按 series_id join nature 着色；确定序不变。
                series_id: format!("{metric}|{source}"),
                metric_name: metric,
                value_key,
                end_value_key: None,
                entity_key: entity,
                scope_key: scope,
                source_id: source,
                segment_id: segment,
                aggregation: match kind {
                    bh_domain::ids::RecordKind::Sample => AggregationKind::Sample,
                    _ => AggregationKind::Event,
                },
            },
        )
        .collect();
    let query = TimelineQuery {
        schema_version: QUERY_SCHEMA_VERSION.to_string(),
        axis,
        from_us: from,
        to_us: to.saturating_add(1).max(from.saturating_add(1)),
        target_width_px: FRAME_WIDTH_PX,
        series,
    };
    let request_json = serde_json::to_string(&query).ok()?;
    bh_query::run_query(case, &request_json, QueryStrategy::Direct, false).ok()
}

/// P31 vendor 面板展示 DTO（报告内部结构，**非版本化契约**；随 report.html 内嵌）。
#[derive(serde::Serialize)]
struct VendorPanelMeta {
    vendor_id: String,
    adapter_version: String,
    provenance: bh_vendor::VendorProvenance,
    series: Vec<VendorSeriesMeta>,
}

/// 单条 vendor series 展示元数据（gap 声明原样携带，供灰色区域＋原因码渲染）。
#[derive(serde::Serialize)]
struct VendorSeriesMeta {
    series_id: String,
    metric_name: String,
    entity_ref: String,
    unit: String,
    clock: &'static str,
    valid_from: i64,
    valid_to: i64,
    reason_code: String,
    gaps: Vec<bh_vendor::VendorGap>,
}

fn vendor_clock_tag(clock: bh_vendor::VendorClock) -> &'static str {
    match clock {
        bh_vendor::VendorClock::WallClock => "wall_clock",
        bh_vendor::VendorClock::ElapsedRealtime => "elapsed_realtime",
        bh_vendor::VendorClock::Uptime => "uptime",
        bh_vendor::VendorClock::KernelMonotonic => "kernel_monotonic",
    }
}

/// P31：vendor 面板元数据（series 按 series_id 字典序；确定性）。
fn vendor_panel_meta(vendor: &bh_vendor::VendorIngest) -> VendorPanelMeta {
    let mut series: Vec<VendorSeriesMeta> = vendor
        .document
        .series
        .iter()
        .map(|s| VendorSeriesMeta {
            series_id: bh_vendor::VendorExtension::series_id(&s.metric_name, &vendor.source_id),
            metric_name: s.metric_name.clone(),
            entity_ref: s.entity_ref.clone(),
            unit: s.unit.clone(),
            clock: vendor_clock_tag(s.clock),
            valid_from: s.valid_from,
            valid_to: s.valid_to,
            reason_code: s.reason_code.clone(),
            gaps: s.gaps.clone(),
        })
        .collect();
    series.sort_by(|a, b| a.series_id.cmp(&b.series_id));
    VendorPanelMeta {
        vendor_id: vendor.document.vendor_id.clone(),
        adapter_version: vendor.document.adapter_version.clone(),
        provenance: vendor.document.provenance.clone(),
        series,
    }
}

/// P31：vendor 面板预计算帧（每 clock 组一帧，组序＝clock 枚举序；独立 panel 口径）。
/// 窗口＝组内 [min valid_from, max valid_to+1)；请求走与 CLI query 相同的 run_query
/// 契约（vendor source_id 路由，sample 族）。best-effort：单组失败不嵌入该组帧
/// （同 precomputed_frame 先例；gate 探针断言帧存在，回归可检出）。
fn vendor_frames(
    case: &Path,
    vendor: &bh_vendor::VendorIngest,
    width_px: u32,
) -> Vec<serde_json::Value> {
    use bh_query::{
        AggregationKind, QueryStrategy, SeriesRequest, TimelineQuery, QUERY_SCHEMA_VERSION,
    };
    let mut frames = Vec::new();
    for clock in [
        bh_vendor::VendorClock::WallClock,
        bh_vendor::VendorClock::ElapsedRealtime,
        bh_vendor::VendorClock::Uptime,
        bh_vendor::VendorClock::KernelMonotonic,
    ] {
        let group: Vec<&bh_vendor::VendorSeries> = vendor
            .document
            .series
            .iter()
            .filter(|s| s.clock == clock)
            .collect();
        if group.is_empty() {
            continue;
        }
        let from = group.iter().map(|s| s.valid_from).min().unwrap();
        let to = group
            .iter()
            .map(|s| s.valid_to)
            .max()
            .unwrap()
            .saturating_add(1)
            .max(from.saturating_add(1));
        let mut series: Vec<SeriesRequest> = group
            .iter()
            .map(|s| SeriesRequest {
                series_id: bh_vendor::VendorExtension::series_id(&s.metric_name, &vendor.source_id),
                metric_name: s.metric_name.clone(),
                value_key: "value".to_string(),
                end_value_key: None,
                entity_key: s.entity_ref.clone(),
                scope_key: String::new(),
                source_id: vendor.source_id.clone(),
                segment_id: 0,
                aggregation: AggregationKind::Sample,
            })
            .collect();
        series.sort_by(|a, b| a.series_id.cmp(&b.series_id));
        let axis = match clock {
            bh_vendor::VendorClock::WallClock => bh_query::TimeAxis::WallClock,
            bh_vendor::VendorClock::ElapsedRealtime => bh_query::TimeAxis::ElapsedRealtime,
            bh_vendor::VendorClock::Uptime => bh_query::TimeAxis::Uptime,
            bh_vendor::VendorClock::KernelMonotonic => bh_query::TimeAxis::KernelMonotonic,
        };
        let query = TimelineQuery {
            schema_version: QUERY_SCHEMA_VERSION.to_string(),
            axis,
            from_us: from,
            to_us: to,
            target_width_px: width_px,
            series,
        };
        let Ok(request_json) = serde_json::to_string(&query) else {
            continue;
        };
        let Ok(frame_json) = bh_query::run_query(case, &request_json, QueryStrategy::Direct, false)
        else {
            continue;
        };
        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&frame_json) {
            // 预算模式（width 收窄）：Sample/Direct 查询返回逐样本 buckets，宽度不约束
            // 其体量；按宽度均匀抽稀 buckets（保留首末）并显式 truncated，避免 frames
            // JSON 成为 16MiB 闭环外的体量黑洞。未收窄时逐字节不变。
            if width_px < FRAME_WIDTH_PX {
                thin_frame_buckets(&mut v, width_px as usize);
            }
            frames.push(v);
        }
    }
    frames
}

/// 将 timeline-frame 各 series 的 buckets 均匀抽稀到 ≤ target（保留首末桶）。
/// 确定性：索引整除 stride；非数组/空数组不动。抽稀发生时 frame.truncated=true。
fn thin_frame_buckets(frame: &mut serde_json::Value, target: usize) {
    let target = target.max(2);
    let Some(series) = frame.get_mut("series").and_then(|s| s.as_array_mut()) else {
        return;
    };
    let mut thinned = false;
    for sf in series.iter_mut() {
        let Some(buckets) = sf.get_mut("buckets").and_then(|b| b.as_array_mut()) else {
            continue;
        };
        let n = buckets.len();
        if n <= target {
            continue;
        }
        let mut kept: Vec<serde_json::Value> = Vec::with_capacity(target);
        for i in 0..target {
            let idx = (i * (n - 1)) / (target - 1);
            kept.push(buckets[idx].clone());
        }
        *buckets = kept;
        thinned = true;
    }
    if thinned {
        if let Some(obj) = frame.as_object_mut() {
            obj.insert("truncated".to_string(), serde_json::Value::Bool(true));
        }
    }
}

/// P31 vendor 面板渲染 JS（独立 <script> 块，仅 vendor case 嵌入；元素存在性守卫）。
/// 着色经 series-data nature join（vendor_reported→紫）；每 series 独立行，
/// 无跨 series 归一化；gap 灰色区域＋登记原因码 title。W 与 FRAME_WIDTH_PX 一致。
/// P74：job-pairs read-time 面板（配对状态／运行时长图＋canonical 前 200 行，转义·确定性）。
fn job_pairs_panel(view: &crate::job_pairs::JobPairsView) -> (String, String) {
    let nav = "<button data-tab=\"job-pairs\">Job Pairs</button>".to_string();
    let limit = crate::job_pairs::JOB_PAIRS_HTML_LIMIT;
    let truncated = view.rows.len() > limit;
    let mut rows = String::new();
    for r in view.rows.iter().take(limit) {
        let (tt, cnt, bt, bc) = match &r.scheduled {
            Some(s) => (
                s.total_time_msec.to_string(),
                s.count.to_string(),
                s.background_time_msec.to_string(),
                s.background_count.to_string(),
            ),
            None => (
                "~".to_string(),
                "~".to_string(),
                "~".to_string(),
                "~".to_string(),
            ),
        };
        let stop = if r.stop_reason_counts.is_empty() {
            "~".to_string()
        } else {
            r.stop_reason_counts
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        rows.push_str(&format!(
            "<tr data-job-pair=\"{}\"><td>{}</td><td>{}<br>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"vals\">{}</td></tr>\n",
            html_escape(&r.record_id),
            html_escape(&r.record_id),
            html_escape(&r.entity_key),
            html_escape(&r.job_path),
            html_escape(&r.state),
            html_escape(&tt),
            html_escape(&cnt),
            html_escape(&bt),
            html_escape(&bc),
            r.completion_observed_count,
            r.completion_source_count,
            r.completion_dropped_count,
            r.completion_merged,
            html_escape(&stop),
        ));
    }
    let trunc_note = if truncated {
        format!(
            "（已截断：总 {} 条，仅展示 canonical 前 {} 条；truncated=true）",
            view.rows.len(),
            limit
        )
    } else {
        format!("（未截断：共 {} 条）", view.rows.len())
    };
    let s = &view.summary;
    let status_chart = bar_chart(
        "job-pair-states",
        "配对状态分布（组数）",
        &[
            ("paired".to_string(), s.paired as f64),
            ("scheduled_only".to_string(), s.scheduled_only as f64),
            ("completion_only".to_string(), s.completion_only as f64),
            ("invalid_only".to_string(), s.invalid_only as f64),
            ("merged_groups".to_string(), s.merged_groups as f64),
            (
                "dropped_completion_groups".to_string(),
                s.dropped_completion_groups as f64,
            ),
        ],
        "",
    );
    let mut job_duration = view
        .rows
        .iter()
        .filter_map(|row| {
            row.scheduled
                .as_ref()
                .map(|scheduled| (row.job_path.clone(), scheduled.total_time_msec / 60_000.0))
        })
        .collect::<Vec<_>>();
    job_duration.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    job_duration.truncate(10);
    let duration_chart = bar_chart(
        "job-pair-duration",
        "Job 累计运行时长 Top 10（分钟）",
        &job_duration,
        " min",
    );
    let section = format!(
        "<section id=\"tab-job-pairs\">\n<h2>Job Pairs（job-pairs/v1 · read-time）</h2>\n\
         <p class=\"note\">read-time 计算 jb/jbc ScrubPII 等价键全外联接；仅当 case checkin.meta 唯一 source_id 与输入一致才呈现（fail-closed）。不持久化 case、不改变原 records hash/身份；非异常诊断、不解释停止码、缺失侧不补 0。</p>\n\
         <div class=\"kv\">source_mode：{source_mode} · source_id：{source_id} · report_version：{report_version} · record_count：{record_count}</div>\n\
         <div class=\"kv\">paired：{paired} · scheduled_only：{scheduled_only} · completion_only：{completion_only} · invalid_only：{invalid_only} · merged_groups：{merged_groups} · dropped_completion_groups：{dropped}</div>\n\
         <div class=\"visual-grid\">{status_chart}{duration_chart}</div>\n\
         <h3>canonical 明细{trunc_note}</h3>\n\
         <table><thead><tr><th>record_id</th><th>entity/job</th><th>state</th><th>total_time_msec</th><th>count</th><th>background_time_msec</th><th>background_count</th><th>observed</th><th>source</th><th>dropped</th><th>merged</th><th>stop_reason_counts</th></tr></thead><tbody>{rows}</tbody></table>\n\
         </section>",
        source_mode = html_escape(&view.source_mode),
        source_id = html_escape(&view.source_id),
        report_version = view
            .report_version
            .map(|v| v.to_string())
            .unwrap_or_else(|| "~".to_string()),
        record_count = view.record_count,
        paired = s.paired,
        scheduled_only = s.scheduled_only,
        completion_only = s.completion_only,
        invalid_only = s.invalid_only,
        merged_groups = s.merged_groups,
        dropped = s.dropped_completion_groups,
        status_chart = status_chart,
        duration_chart = duration_chart,
        trunc_note = trunc_note,
        rows = rows,
    );
    (nav, section)
}

/// P78／B2：history-findings read-time 面板（规则分布／评估状态图＋canonical 全量行，
/// 转义·确定性·不重排不二次舍入）。
fn agg_map(m: &std::collections::BTreeMap<String, bh_query::AggNumber>) -> String {
    if m.is_empty() {
        return "~".to_string();
    }
    m.iter()
        .map(|(k, v)| format!("{k}={}", serde_json::to_string(v).unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("; ")
}

fn history_findings_panel(
    view: &crate::history_findings_view::HistoryFindingsView,
) -> (String, String) {
    let nav = "<button data-tab=\"history-findings\">B2 History</button>".to_string();
    let state = if view.findings.is_empty() {
        crate::history_findings_view::B2_STATE_NO_SIGNAL.to_string()
    } else {
        crate::history_findings_view::state_findings(view.findings.len())
    };
    let window_str = match (view.window.from, view.window.to, &view.window.axis) {
        (Some(f), Some(t), Some(a)) => format!("{f}..{t}（{a}）"),
        _ => "~".to_string(),
    };
    let mut rule_rows = String::new();
    for r in &view.rules {
        rule_rows.push_str(&format!(
            "<tr data-rule=\"{}\"><td>{}</td><td>{}</td><td class=\"vals\">{}</td></tr>\n",
            html_escape(&r.rule_id),
            html_escape(&r.rule_id),
            html_escape(&r.description),
            html_escape(&agg_map(&r.thresholds)),
        ));
    }
    let mut rows = String::new();
    for f in &view.findings {
        let ev = if f.evidence_record_ids.is_empty() {
            "~".to_string()
        } else {
            f.evidence_record_ids
                .iter()
                .map(|id| html_escape(id))
                .collect::<Vec<_>>()
                .join("<br>")
        };
        rows.push_str(&format!(
            "<tr data-finding=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"vals\">{}</td><td class=\"vals\">{}</td><td class=\"vals\">{}</td><td>{}</td></tr>\n",
            html_escape(&f.finding_id),
            html_escape(&f.finding_id),
            html_escape(&f.rule_id),
            html_escape(&f.entity_key),
            html_escape(&f.metric_name),
            html_escape(&f.nature),
            html_escape(&agg_map(&f.observed)),
            html_escape(&agg_map(&f.threshold)),
            ev,
            html_escape(&f.reason_code),
        ));
    }
    let mut skipped_rows = String::new();
    for s in &view.skipped {
        skipped_rows.push_str(&format!(
            "<tr data-skipped=\"{}\"><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&s.rule_id),
            html_escape(&s.rule_id),
            html_escape(&s.reason_code),
            html_escape(&s.detail),
        ));
    }
    let skipped_block = if view.skipped.is_empty() {
        String::new()
    } else {
        format!(
            "<h3>{partial}</h3>\n\
             <table><thead><tr><th>rule_id</th><th>reason_code</th><th>detail</th></tr></thead><tbody>{skipped_rows}</tbody></table>\n",
            partial = html_escape(crate::history_findings_view::B2_STATE_PARTIAL),
            skipped_rows = skipped_rows,
        )
    };
    let trunc_note = if view.truncated {
        "（已截断：B2 派生上限 64，仅展示 canonical 前 64 条；truncated=true）"
    } else {
        "（未截断）"
    };
    let mut findings_by_rule = view
        .rules
        .iter()
        .map(|rule| (rule.rule_id.clone(), 0.0))
        .collect::<BTreeMap<_, _>>();
    for finding in &view.findings {
        *findings_by_rule
            .entry(finding.rule_id.clone())
            .or_insert(0.0) += 1.0;
    }
    let rule_chart = bar_chart(
        "b2-findings-by-rule",
        "异常信号按规则分布（条）",
        &findings_by_rule.into_iter().collect::<Vec<_>>(),
        "",
    );
    let mut complete = 0_usize;
    let mut partial = 0_usize;
    let mut skipped = 0_usize;
    for rule in &view.rules {
        let has_skip = view.skipped.iter().any(|skip| skip.rule_id == rule.rule_id);
        let has_finding = view
            .findings
            .iter()
            .any(|finding| finding.rule_id == rule.rule_id);
        match (has_skip, has_finding) {
            (false, _) => complete += 1,
            (true, true) => partial += 1,
            (true, false) => skipped += 1,
        }
    }
    let coverage_chart = bar_chart(
        "b2-rule-coverage",
        "规则评估状态（条）",
        &[
            ("完整评估".to_string(), complete as f64),
            ("部分评估".to_string(), partial as f64),
            ("跳过".to_string(), skipped as f64),
        ],
        "",
    );
    let section = format!(
        "<section id=\"tab-history-findings\">\n<h2>B2 History Findings（findings/v1 · read-time）</h2>\n\
         <p class=\"note\">{note}</p>\n\
         <div class=\"kv\">face：{face} · source_mode：{source_mode} · source_id：{source_id} · report_version：{report_version} · record_count：{record_count} · records_sha256：{records_sha256}</div>\n\
         <div class=\"kv\">窗口：{window_str} · findings：{n} · skipped：{skipped_n} · truncated：{truncated}</div>\n\
         <div class=\"kv\"><strong>{state}</strong></div>\n\
         <div class=\"visual-grid\">{rule_chart}{coverage_chart}</div>\n\
         <h3>规则声明与登记阈值（启发式·事实比较·非因果断言）</h3>\n\
         <table><thead><tr><th>rule_id</th><th>description</th><th>thresholds</th></tr></thead><tbody>{rule_rows}</tbody></table>\n\
         <h3>异常信号（canonical 原序{trunc_note}）</h3>\n\
         <table><thead><tr><th>finding_id</th><th>rule_id</th><th>entity_key</th><th>metric</th><th>nature</th><th>observed</th><th>threshold</th><th>evidence_record_ids</th><th>reason_code</th></tr></thead><tbody>{rows}</tbody></table>\n\
         {skipped_block}</section>",
        note = html_escape(crate::history_findings_view::B2_NOTE_READ_TIME),
        face = html_escape(&view.face),
        source_mode = html_escape(&view.source_mode),
        source_id = html_escape(&view.source_id),
        report_version = view.report_version,
        record_count = view.case.record_count,
        records_sha256 = html_escape(&view.case.records_sha256),
        window_str = html_escape(&window_str),
        n = view.findings.len(),
        skipped_n = view.skipped.len(),
        truncated = view.truncated,
        state = html_escape(&state),
        rule_chart = rule_chart,
        coverage_chart = coverage_chart,
        rule_rows = rule_rows,
        trunc_note = trunc_note,
        rows = rows,
        skipped_block = skipped_block,
    );
    (nav, section)
}

fn jbc_opt_text<T: std::fmt::Display>(v: &Option<T>) -> String {
    match v {
        Some(x) => x.to_string(),
        None => "null".to_string(),
    }
}

/// P84：jbc-diagnostics read-time 面板（nav 按钮＋section；canonical 前 16 行，
/// 转义·确定性·不补码名/阈值）。
fn jbc_diagnostics_panel(diag: &crate::jbc_diagnostics::JbcDiagnostics) -> (String, String) {
    let nav = "<button data-tab=\"jbc-diagnostics\">JBC Diagnostics</button>".to_string();
    let limit = crate::jbc_diagnostics_view::JBC_DIAGNOSTICS_HTML_LIMIT;
    let total = diag.stop_reason_share.len();
    let mut rows = String::new();
    for s in diag.stop_reason_share.iter().take(limit) {
        rows.push_str(&format!(
            "<tr data-jbc-stop-index=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&s.index.to_string()),
            s.index,
            s.count,
            html_escape(&jbc_opt_text(&s.ppm)),
            html_escape(&jbc_opt_text(&s.code)),
            html_escape(&s.name_state),
        ));
    }
    let trunc_note = if total > limit {
        format!("total={total}/shown={limit}/omitted={}", total - limit)
    } else {
        format!("total={total}/shown={total}/omitted=0")
    };
    let mut metric_rows = String::new();
    for (name, m) in &diag.metrics {
        metric_rows.push_str(&format!(
            "<tr data-jbc-metric=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(name),
            html_escape(name),
            html_escape(&jbc_opt_text(&m.num)),
            html_escape(&jbc_opt_text(&m.den)),
            html_escape(&jbc_opt_text(&m.ppm)),
            html_escape(&jbc_opt_text(&m.zero_denominator_reason)),
        ));
    }
    let u = &diag.universe;
    let universe_text = format!(
        "pair_records：{} · completion_valid_records：{} · observed：{} · source：{} · dropped：{} · merged：{}",
        u.pair_records, u.completion_valid_records, u.observed, u.source, u.dropped, u.merged
    );
    let ps = &diag.pair_summary;
    let pair_summary_text = format!(
        "paired={} · scheduled_only={} · completion_only={} · invalid_only={} · merged_groups={} · dropped_completion_groups={}",
        ps.paired,
        ps.scheduled_only,
        ps.completion_only,
        ps.invalid_only,
        ps.merged_groups,
        ps.dropped_completion_groups
    );
    let table = &diag.table;
    let index_set_text = match &table.index_set {
        Some(v) => format!(
            "[{}]",
            v.iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        None => "null".to_string(),
    };
    let section = format!(
        "<section id=\"tab-jbc-diagnostics\">\n<h2>JBC Diagnostics（jbc-diagnostics/v1 · read-time）</h2>\n\
         <p class=\"note\">{note}</p>\n\
         <div class=\"kv\">face：{face} · source_mode：{source_mode} · source_id：{source_id} · report_version：{report_version}</div>\n\
         <div class=\"kv\">universe：{universe}</div>\n\
         <div class=\"kv\">pair_summary：{pair_summary}</div>\n\
         <div class=\"kv\">table：state={state} · table_id={table_id} · k={k} · reason={reason} · index_set={index_set}</div>\n\
         <h3>metrics（BTreeMap 键序，恰 5 项）</h3>\n\
         <table><thead><tr><th>metric</th><th>num</th><th>den</th><th>ppm</th><th>zero_denominator_reason</th></tr></thead><tbody>{metric_rows}</tbody></table>\n\
         <h3>stop_reason_share（canonical 升序；{trunc_note}）</h3>\n\
         <table><thead><tr><th>index</th><th>count</th><th>ppm</th><th>code</th><th>name_state</th></tr></thead><tbody>{rows}</tbody></table>\n\
         <div class=\"kv\">evidence_grade：code_table={gt_code} · index_mapping={gt_idx} · metrics={gt_metrics} · calibration.state={calibration}</div>\n\
         </section>",
        note = html_escape(crate::jbc_diagnostics_view::JBC_DIAGNOSTICS_NOTE),
        face = html_escape(&diag.face),
        source_mode = html_escape(crate::jbc_diagnostics_view::JBC_DIAGNOSTICS_SOURCE_MODE),
        source_id = html_escape(&diag.source_id),
        report_version = html_escape(&jbc_opt_text(&diag.report_version)),
        universe = html_escape(&universe_text),
        pair_summary = html_escape(&pair_summary_text),
        state = html_escape(&table.state),
        table_id = html_escape(&jbc_opt_text(&table.table_id)),
        k = html_escape(&jbc_opt_text(&table.k)),
        reason = html_escape(&jbc_opt_text(&table.reason)),
        index_set = html_escape(&index_set_text),
        metric_rows = metric_rows,
        trunc_note = html_escape(&trunc_note),
        rows = rows,
        gt_code = html_escape(&diag.evidence_grade.code_table),
        gt_idx = html_escape(&diag.evidence_grade.index_mapping),
        gt_metrics = html_escape(&diag.evidence_grade.metrics),
        calibration = html_escape(&diag.calibration.state),
    );
    (nav, section)
}

/// P85：ctf CPU Times read-time 面板（nav 按钮＋section；canonical 前 200 行，
/// 转义·确定性·不补 0/联接/诊断）。
fn ctf_cpu_panel(view: &crate::cpu_frequency::CtfCpuFrequencyView) -> (String, String) {
    let nav = "<button data-tab=\"ctf\">CTF CPU Times</button>".to_string();
    let limit = crate::cpu_frequency::CTF_HTML_LIMIT;
    let total = view.rows.len();
    let shown = total.min(limit);
    let omitted = total - shown;
    let mut rows = String::new();
    for r in view.rows.iter().take(limit) {
        rows.push_str(&format!(
            "<tr data-ctf-record=\"{}\" data-frequency-index=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&r.record_id),
            r.frequency_index,
            html_escape(&r.record_id),
            html_escape(&r.entity_key),
            r.freq_count,
            r.frequency_index,
            html_escape(&jbc_opt_text(&r.total_time_msec)),
            html_escape(&jbc_opt_text(&r.screen_off_time_msec)),
        ));
    }
    let section = format!(
        "<section id=\"tab-ctf\">\n<h2>CTF CPU Times（records/v1 app.cpu_freq_time · read-time）</h2>\n\
         <p class=\"note\">{note}</p>\n\
         <div class=\"kv\">face：{face} · source_mode：{source_mode} · source_id：{source_id} · report_version：{report_version} · metric：{metric} · record_total：{record_total} · frequency_row_total：{frequency_row_total}</div>\n\
         <h3>canonical 频率行（total={total}/shown={shown}/omitted={omitted}）</h3>\n\
         <table><thead><tr><th>record_id</th><th>entity_key</th><th>freq_count</th><th>frequency_index</th><th>total_time_msec</th><th>screen_off_time_msec</th></tr></thead><tbody>{rows}</tbody></table>\n\
         </section>",
        note = html_escape(crate::cpu_frequency::CTF_NOTE),
        face = html_escape(&view.face),
        source_mode = html_escape(&view.source_mode),
        source_id = html_escape(&view.source_id),
        report_version = html_escape(&jbc_opt_text(&view.report_version)),
        metric = html_escape(&view.metric),
        record_total = view.record_total,
        frequency_row_total = view.frequency_row_total,
        total = total,
        shown = shown,
        omitted = omitted,
        rows = rows,
    );
    (nav, section)
}

/// P85：gcf CPU Frequency Table read-time 面板（nav 按钮＋section；canonical 前 200 行，
/// 转义·确定性·不补 0/联接/诊断）。
fn gcf_cpu_panel(view: &crate::cpu_frequency::GcfCpuFrequencyView) -> (String, String) {
    let nav = "<button data-tab=\"gcf\">GCF CPU Frequency</button>".to_string();
    let limit = crate::cpu_frequency::GCF_HTML_LIMIT;
    let total = view.rows.len();
    let shown = total.min(limit);
    let omitted = total - shown;
    let mut rows = String::new();
    for r in view.rows.iter().take(limit) {
        rows.push_str(&format!(
            "<tr data-gcf-record=\"{}\" data-frequency-index=\"{}\"><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&r.record_id),
            r.frequency_index,
            html_escape(&r.record_id),
            r.frequency_index,
            r.freq_khz,
        ));
    }
    let section = format!(
        "<section id=\"tab-gcf\">\n<h2>GCF CPU Frequency Table（records/v1 system.cpu_freq_table · read-time）</h2>\n\
         <p class=\"note\">{note}</p>\n\
         <div class=\"kv\">face：{face} · source_mode：{source_mode} · source_id：{source_id} · report_version：{report_version} · metric：{metric} · record_total：{record_total} · frequency_row_total：{frequency_row_total}</div>\n\
         <h3>canonical 频率行（total={total}/shown={shown}/omitted={omitted}）</h3>\n\
         <table><thead><tr><th>record_id</th><th>frequency_index</th><th>freq_khz</th></tr></thead><tbody>{rows}</tbody></table>\n\
         </section>",
        note = html_escape(crate::cpu_frequency::GCF_NOTE),
        face = html_escape(&view.face),
        source_mode = html_escape(&view.source_mode),
        source_id = html_escape(&view.source_id),
        report_version = html_escape(&jbc_opt_text(&view.report_version)),
        metric = html_escape(&view.metric),
        record_total = view.record_total,
        frequency_row_total = view.frequency_row_total,
        total = total,
        shown = shown,
        omitted = omitted,
        rows = rows,
    );
    (nav, section)
}

fn awl_evidence_text(e: bh_record::json::EvidenceStrengthDto) -> &'static str {
    match e {
        bh_record::json::EvidenceStrengthDto::High => "high",
        bh_record::json::EvidenceStrengthDto::Medium => "medium",
        bh_record::json::EvidenceStrengthDto::Low => "low",
        bh_record::json::EvidenceStrengthDto::Unknown => "unknown",
    }
}

/// P86：awl read-time 面板（nav 按钮＋section；canonical 前 200 行，
/// 转义·确定性·不补 0/聚合/诊断）。
fn awl_panel(view: &crate::aggregated_wakelock::AggregatedWakelockView) -> (String, String) {
    let nav = "<button data-tab=\"awl\">AWL Aggregated Wakelock</button>".to_string();
    let limit = crate::aggregated_wakelock::AWL_HTML_LIMIT;
    let total = view.rows.len();
    let shown = total.min(limit);
    let omitted = total - shown;
    let mut rows = String::new();
    for r in view.rows.iter().take(limit) {
        rows.push_str(&format!(
            "<tr data-awl-record=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&r.record_id),
            html_escape(&r.record_id),
            html_escape(&r.entity_key),
            html_escape(&jbc_opt_text(&r.total_time_msec)),
            html_escape(&jbc_opt_text(&r.bg_time_msec)),
            html_escape(awl_evidence_text(r.evidence)),
        ));
    }
    let section = format!(
        "<section id=\"tab-awl\">\n<h2>AWL Aggregated Wakelock（records/v1 app.aggregated_wakelock · read-time）</h2>\n\
         <p class=\"note\">{note}</p>\n\
         <div class=\"kv\">face：{face} · source_mode：{source_mode} · source_id：{source_id} · report_version：{report_version} · metric：{metric} · record_total：{record_total}</div>\n\
         <h3>canonical 聚合行（total={total}/shown={shown}/omitted={omitted}）</h3>\n\
         <table><thead><tr><th>record_id</th><th>entity_key</th><th>total_time_msec</th><th>bg_time_msec</th><th>evidence</th></tr></thead><tbody>{rows}</tbody></table>\n\
         </section>",
        note = html_escape(crate::aggregated_wakelock::AWL_NOTE),
        face = html_escape(&view.face),
        source_mode = html_escape(&view.source_mode),
        source_id = html_escape(&view.source_id),
        report_version = html_escape(&jbc_opt_text(&view.report_version)),
        metric = html_escape(&view.metric),
        record_total = view.record_total,
        total = total,
        shown = shown,
        omitted = omitted,
        rows = rows,
    );
    (nav, section)
}

/// P87：fgs／wmct 共享 read-time 面板（nav 按钮＋section；canonical 前 200 行，
/// 转义·确定性·不补 0/聚合/诊断）。
#[allow(clippy::too_many_arguments)]
fn time_count_panel(
    view: &crate::fgs_wmct::FgsWmctView,
    tab: &str,
    label: &str,
    note: &str,
    record_attr: &str,
    limit: usize,
) -> (String, String) {
    let nav = format!("<button data-tab=\"{tab}\">{label}</button>");
    let total = view.rows.len();
    let shown = total.min(limit);
    let omitted = total - shown;
    let mut rows = String::new();
    for r in view.rows.iter().take(limit) {
        rows.push_str(&format!(
            "<tr data-{record_attr}=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&r.record_id),
            html_escape(&r.record_id),
            html_escape(&r.entity_key),
            html_escape(&jbc_opt_text(&r.total_time_msec)),
            html_escape(&jbc_opt_text(&r.count)),
            html_escape(awl_evidence_text(r.evidence)),
        ));
    }
    let section = format!(
        "<section id=\"tab-{tab}\">\n<h2>{label}（records/v1 {metric} · read-time）</h2>\n\
         <p class=\"note\">{note}</p>\n\
         <div class=\"kv\">face：{face} · source_mode：{source_mode} · source_id：{source_id} · report_version：{report_version} · metric：{metric} · record_total：{record_total}</div>\n\
         <h3>canonical 行（total={total}/shown={shown}/omitted={omitted}）</h3>\n\
         <table><thead><tr><th>record_id</th><th>entity_key</th><th>total_time_msec</th><th>count</th><th>evidence</th></tr></thead><tbody>{rows}</tbody></table>\n\
         </section>",
        tab = tab,
        label = label,
        note = html_escape(note),
        face = html_escape(&view.face),
        source_mode = html_escape(&view.source_mode),
        source_id = html_escape(&view.source_id),
        report_version = html_escape(&jbc_opt_text(&view.report_version)),
        metric = html_escape(&view.metric),
        record_total = view.record_total,
        total = total,
        shown = shown,
        omitted = omitted,
        rows = rows,
    );
    (nav, section)
}

fn fgs_panel(view: &crate::fgs_wmct::FgsWmctView) -> (String, String) {
    time_count_panel(
        view,
        "fgs",
        "FGS Foreground Service",
        crate::fgs_wmct::FGS_NOTE,
        "fgs-record",
        crate::fgs_wmct::FGS_HTML_LIMIT,
    )
}

fn wmct_panel(view: &crate::fgs_wmct::FgsWmctView) -> (String, String) {
    time_count_panel(
        view,
        "wmct",
        "WMCT WiFi Multicast",
        crate::fgs_wmct::WMCT_NOTE,
        "wmct-record",
        crate::fgs_wmct::WMCT_HTML_LIMIT,
    )
}

/// 导出自包含静态 HTML 报告＋export.json（format="html"）。
///
/// export-manifest/v1：输出文件内容 SHA 由自描述字段 output_file_sha256 承载；
/// 遗留 ndjson_sha256 在 html 导出为 null（P2-4④ 修正，不再误塞 HTML 哈希）。
/// HTML 模板字节不受 manifest 字段调整影响（v1 默认 HTML 冻结保护）。
pub fn export_html(case: &Path, out_dir: &Path) -> Result<ExportManifest, OutputError> {
    export_html_with_job_pairs(case, out_dir, None)
}

/// P74：可选 read-time job-pairs 面板入口；`job_pairs=None` 时原 HTML 逐字节一致。
/// Some 时先做输出层身份校验（创建输出目录／写文件前），再渲染自包含面板。
pub fn export_html_with_job_pairs(
    case: &Path,
    out_dir: &Path,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
) -> Result<ExportManifest, OutputError> {
    export_html_with_views(
        case, out_dir, job_pairs, None, None, None, None, None, None, None,
    )
}

/// P78／P84／P85／P86／P87：可选 read-time job-pairs／history-findings／
/// jbc-diagnostics／ctf／gcf／awl／fgs／wmct 面板入口（各旗标独立校验；均 None 时
/// 原 HTML 逐字节一致）。身份校验全部在创建输出目录／写文件前完成。
#[allow(clippy::too_many_arguments)]
pub fn export_html_with_views(
    case: &Path,
    out_dir: &Path,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
) -> Result<ExportManifest, OutputError> {
    export_html_with_views_and_timeline(
        case,
        out_dir,
        job_pairs,
        history_findings,
        jbc_diagnostics,
        ctf,
        gcf,
        awl,
        fgs,
        wmct,
        None,
        None,
    )
}

/// P102：第九个可选 view——history-timeline/v1 互动时间轴主视图。
/// `timeline=None` 时与原 `export_html_with_views` 逐字节一致（全部新占位展开为空
/// 串、Summary 保持 active）；Some 时既有 Timeline tab 成为首屏（互动块在前、原
/// 预计算帧保留在后），不新增 tab。身份校验复用 B2 的 `source_id` 谓词，且在创建
/// 输出目录／写文件前完成；Some 完整 HTML 将超 16MiB 时先按字节自适应截断
/// timeline JSON（≤4 轮 feedback，见 `history_timeline` 常量注释），收缩到下限
/// 仍超限时在写 report/export 前 ResourceLimit（无部分文件）。未超限输入走原
/// 路径、原预算、原字节。
#[allow(clippy::too_many_arguments)]
pub fn export_html_with_views_and_timeline(
    case: &Path,
    out_dir: &Path,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
    timeline: Option<&crate::history_timeline::HistoryTimelineView>,
    overview_raw_text: Option<&str>,
) -> Result<ExportManifest, OutputError> {
    export_html_with_views_and_timeline_with_notes(
        case,
        out_dir,
        job_pairs,
        history_findings,
        jbc_diagnostics,
        ctf,
        gcf,
        awl,
        fgs,
        wmct,
        timeline,
        overview_raw_text,
    )
    .map(|(manifest, _notes)| manifest)
}

/// 同 `export_html_with_views_and_timeline`，另返回导出注记：仅当发生过
/// timeline 字节自适应截断时含一条中文截断注记（供 report 流水线 stdout notes /
/// serve job notes 同源追加）；未收缩时为空 Vec。
#[allow(clippy::too_many_arguments)]
pub fn export_html_with_views_and_timeline_with_notes(
    case: &Path,
    out_dir: &Path,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
    timeline: Option<&crate::history_timeline::HistoryTimelineView>,
    overview_raw_text: Option<&str>,
) -> Result<(ExportManifest, Vec<String>), OutputError> {
    export_html_inner(
        case,
        out_dir,
        job_pairs,
        history_findings,
        jbc_diagnostics,
        ctf,
        gcf,
        awl,
        fgs,
        wmct,
        timeline,
        overview_raw_text,
        None,
    )
}

/// v2 增强外壳导出（`--ui-v2`；决策 1A opt-in）：非 v2 公开入口与 HTML 逐字节不变。
#[allow(clippy::too_many_arguments)]
pub fn export_html_v2(
    case: &Path,
    out_dir: &Path,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
    timeline: Option<&crate::history_timeline::HistoryTimelineView>,
    overview_raw_text: Option<&str>,
    v2_extra: crate::report_v2::HtmlV2Extra<'_>,
) -> Result<ExportManifest, OutputError> {
    export_html_v2_with_notes(
        case,
        out_dir,
        job_pairs,
        history_findings,
        jbc_diagnostics,
        ctf,
        gcf,
        awl,
        fgs,
        wmct,
        timeline,
        overview_raw_text,
        v2_extra,
    )
    .map(|(manifest, _notes)| manifest)
}

/// 同 `export_html_v2`，另返回导出注记（语义见
/// `export_html_with_views_and_timeline_with_notes`）。
#[allow(clippy::too_many_arguments)]
pub fn export_html_v2_with_notes(
    case: &Path,
    out_dir: &Path,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
    timeline: Option<&crate::history_timeline::HistoryTimelineView>,
    overview_raw_text: Option<&str>,
    v2_extra: crate::report_v2::HtmlV2Extra<'_>,
) -> Result<(ExportManifest, Vec<String>), OutputError> {
    export_html_inner(
        case,
        out_dir,
        job_pairs,
        history_findings,
        jbc_diagnostics,
        ctf,
        gcf,
        awl,
        fgs,
        wmct,
        timeline,
        overview_raw_text,
        Some(v2_extra),
    )
}

/// 自适应 feedback 轮数上限（首轮默认预算之外的重建次数）。
const TL_ADAPTIVE_MAX_ROUNDS: usize = 4;
/// 收缩目标的安全余量：吸收重拼模板/v2 外壳的少量字节抖动。
const TL_ADAPTIVE_MARGIN_BYTES: usize = 256 * 1024;
/// 自适应预算下限；收缩到此仍超限 → ResourceLimit fail-closed。
const TL_ADAPTIVE_MIN_BUDGET_BYTES: usize = 512 * 1024;

/// `timeline-data` script 内 JSON 的实际字节长度（`bh-report-data` 是独立
/// script，不计入）。
fn timeline_data_json_len(data_script: &str) -> Option<usize> {
    const OPEN: &str = "<script id=\"timeline-data\" type=\"application/json\">";
    let start = data_script.find(OPEN)? + OPEN.len();
    let end = data_script[start..].find("</script>")? + start;
    Some(end - start)
}

/// 最终 HTML 超限时的下一轮 timeline JSON 预算：
/// target = 当前 JSON 实际长度 − 超出量 − 安全余量，clamp 到 [下限, 默认预算]；
/// 无法再收缩（轮数用尽／无 timeline-data／target ≥ 当前预算）返回 None。
fn adaptive_tl_budget(
    data_script: &str,
    final_len: usize,
    current_budget: usize,
    default_budget: usize,
    rounds_done: usize,
) -> Option<usize> {
    if rounds_done >= TL_ADAPTIVE_MAX_ROUNDS {
        return None;
    }
    let json_len = timeline_data_json_len(data_script)?;
    let overflow = final_len.saturating_sub(crate::history_timeline::MAX_HTML_WITH_HISTORY_BYTES);
    let target = json_len
        .saturating_sub(overflow)
        .saturating_sub(TL_ADAPTIVE_MARGIN_BYTES)
        .clamp(TL_ADAPTIVE_MIN_BUDGET_BYTES, default_budget);
    (target < current_budget).then_some(target)
}

/// vendor 渲染每序列窗内点数预算的下一轮取值：按 vendor 载荷占比线性收缩，
/// 下限 4 点、独立 ≤6 轮；首轮（current=None）以 64 点为基准进入收缩（事件触发式
/// 侧车每序列窗内原始点数均值常 <100，基准须低于均值才能首轮生效）。
/// 无法再收缩（轮数用尽／已到下限／无 vendor 载荷）返回 None。
fn adaptive_vendor_cap(
    vendor_len: usize,
    final_len: usize,
    current: Option<usize>,
    rounds: usize,
) -> Option<usize> {
    const VENDOR_ADAPTIVE_MAX_ROUNDS: usize = 6;
    const VENDOR_ADAPTIVE_MIN_CAP: usize = 4;
    const VENDOR_ADAPTIVE_BASE_CAP: usize = 64;
    if rounds >= VENDOR_ADAPTIVE_MAX_ROUNDS || vendor_len == 0 {
        return None;
    }
    let overflow = final_len.saturating_sub(crate::history_timeline::MAX_HTML_WITH_HISTORY_BYTES);
    if overflow == 0 {
        return None;
    }
    let base = current.unwrap_or(VENDOR_ADAPTIVE_BASE_CAP);
    if base <= VENDOR_ADAPTIVE_MIN_CAP {
        return None;
    }
    let target_len = vendor_len
        .saturating_sub(overflow)
        .saturating_sub(TL_ADAPTIVE_MARGIN_BYTES);
    let next = ((base as u128 * target_len as u128) / vendor_len as u128) as usize;
    Some(next.clamp(VENDOR_ADAPTIVE_MIN_CAP, base - 1))
}

#[allow(clippy::too_many_arguments)]
fn export_html_inner(
    case: &Path,
    out_dir: &Path,
    job_pairs: Option<&crate::job_pairs::JobPairsView>,
    history_findings: Option<&crate::history_findings_view::HistoryFindingsView>,
    jbc_diagnostics: Option<&crate::jbc_diagnostics::JbcDiagnostics>,
    ctf: Option<&crate::cpu_frequency::CtfCpuFrequencyView>,
    gcf: Option<&crate::cpu_frequency::GcfCpuFrequencyView>,
    awl: Option<&crate::aggregated_wakelock::AggregatedWakelockView>,
    fgs: Option<&crate::fgs_wmct::FgsWmctView>,
    wmct: Option<&crate::fgs_wmct::FgsWmctView>,
    timeline: Option<&crate::history_timeline::HistoryTimelineView>,
    overview_raw_text: Option<&str>,
    v2_extra: Option<crate::report_v2::HtmlV2Extra<'_>>,
) -> Result<(ExportManifest, Vec<String>), OutputError> {
    let reader = CaseReader::open(case).map_err(crate::map_store_error)?;
    let records = reader.records();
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
    if let Some(view) = timeline {
        // P102：timeline 与 B2 同源（同一 --history-input 单次派生），复用 B2 谓词。
        crate::history_findings_view::validate_identity(records, &view.source_id)?;
    }
    // read-time 新数据面（v2-only）：身份门复用 B2 谓词，写盘前 fail-closed。
    if let Some(view) = v2_extra.as_ref().and_then(|e| e.suspend_chain) {
        crate::history_findings_view::validate_identity(records, &view.source_id)?;
    }
    if let Some(view) = v2_extra.as_ref().and_then(|e| e.connectivity) {
        crate::history_findings_view::validate_identity(records, &view.source_id)?;
    }
    let report_tz_owned = timeline.and_then(|v| v.report_timezone.clone());
    let top_header_html = crate::report_overview::render_top_bugreport_header(
        records,
        overview_raw_text,
        report_tz_owned.as_deref(),
    );
    let summary_overview_html =
        crate::report_overview::render_summary_overview_cards(records, overview_raw_text);
    let window = analysis_window(records);
    let caps = reader.capabilities();
    let detail = reader.capability_detail();
    let series_meta =
        bh_query::SeriesMetadata::derive_with_vendor(records, reader.vendor_extension());
    let metrics = top_metrics(records, 10);
    let frame_json = precomputed_frame(case, records, &window);

    // ── P74 job-pairs read-time 面板（仅显式提供输入时；独立 tab，复用通用切换） ──
    let (job_pairs_nav, job_pairs_section) = match job_pairs {
        Some(view) => job_pairs_panel(view),
        None => (String::new(), String::new()),
    };

    // ── P78 B2 history-findings read-time 面板（仅显式提供输入时；独立 tab） ──
    let (history_findings_nav, history_findings_section) = match history_findings {
        Some(view) => history_findings_panel(view),
        None => (String::new(), String::new()),
    };

    // ── P84 jbc-diagnostics read-time 面板（仅显式提供输入时；独立 tab） ──
    let (jbc_diagnostics_nav, jbc_diagnostics_section) = match jbc_diagnostics {
        Some(diag) => jbc_diagnostics_panel(diag),
        None => (String::new(), String::new()),
    };

    // ── P85 ctf／gcf read-time 面板（仅显式提供输入时；独立 tab，位于 JBC 之后） ──
    let (ctf_nav, ctf_section) = match ctf {
        Some(view) => ctf_cpu_panel(view),
        None => (String::new(), String::new()),
    };
    let (gcf_nav, gcf_section) = match gcf {
        Some(view) => gcf_cpu_panel(view),
        None => (String::new(), String::new()),
    };

    // ── P86 awl read-time 面板（仅显式提供输入时；独立 tab，位于 GCF 之后） ──
    let (awl_nav, awl_section) = match awl {
        Some(view) => awl_panel(view),
        None => (String::new(), String::new()),
    };

    // ── P87 fgs／wmct read-time 面板（仅显式提供输入时；独立 tab，位于 AWL 之后） ──
    let (fgs_nav, fgs_section) = match fgs {
        Some(view) => fgs_panel(view),
        None => (String::new(), String::new()),
    };
    let (wmct_nav, wmct_section) = match wmct {
        Some(view) => wmct_panel(view),
        None => (String::new(), String::new()),
    };

    // ── 自适应预算 feedback 闭环：首轮默认预算；仅当最终 HTML（v1+timeline 或
    //    v2 assemble 后）将超 MAX_HTML_WITH_HISTORY_BYTES 时，按 timeline-data
    //    JSON 实际长度收缩面板预算并整体重建（≤4 轮）。未超限输入走原路径、
    //    原预算、原字节（v1 整页 SHA 冻结；Timeline 内部块 v1/v2 同源继承）。 ──
    let default_tl_budget = crate::history_timeline::MAX_TIMELINE_JSON_BYTES
        .saturating_sub(crate::history_timeline::TIMELINE_JSON_RESERVE_BYTES);
    let mut tl_budget = default_tl_budget;
    let mut tl_feedback_rounds: usize = 0;
    let mut tl_shrunk = false;
    // 紧凑 Timeline 载荷（超 16MiB 首轮尝试）：先去掉 groups 未用行与重复 rust_tables，
    // 保住默认采样密度；默认输出或未超限输入不走该分支。
    let mut tl_compact = false;
    let mut tl_compact_retry_done = false;
    let mut tl_compact_used = false;
    // vendor 渲染字节预算（None＝不限，逐字节不变）；仅超限时由闭环收缩，独立 ≤4 轮。
    let mut vendor_point_cap: Option<usize> = None;
    let mut vendor_feedback_rounds: usize = 0;
    let mut vendor_shrunk = false;
    // 超限时优先只收敛 vendor 窗口 scopes（保留 Timeline/曲线采样密度），
    // 仍超限再抽稀 vendor 点数、最后才收缩 Timeline 采样预算。
    let mut vendor_scopes_only = false;
    let mut vendor_scopes_retry_done = false;
    let html = loop {
        // ── P31 vendor 面板（仅旁路存在时；独立 panel，ADR-D6）──
        // 置于闭环内：vendor 预算收缩后需同源重建（v1/v2 共用同一渲染结果）。
        let (vendor_nav, vendor_section, vendor_scripts, vendor_script_block) = match reader
            .vendor_extension()
        {
            Some(v) => {
                // frames 查询宽度随 vendor 预算联动（None＝原 800px，逐字节不变）。
                let vendor_width = match vendor_point_cap {
                    Some(c) => {
                        ((FRAME_WIDTH_PX as usize * c) / 256).clamp(24, FRAME_WIDTH_PX as usize)
                            as u32
                    }
                    None => FRAME_WIDTH_PX,
                };
                let frames = vendor_frames(case, v, vendor_width);
                let meta = vendor_panel_meta(v);
                let frames_json = json_for_script(&frames)?;
                let meta_json = json_for_script(&meta)?;
                let scripts = format!(
                    "<script id=\"vendor-frame-data\" type=\"application/json\">{frames_json}</script>\n\
                     <script id=\"vendor-meta-data\" type=\"application/json\">{meta_json}</script>",
                );
                // Vendor R4（决策 2A）：所有带 sidecar 导出升级为可读静态曲线面板；
                // `vendor-frame-data` / `vendor-meta-data` 与 tab id/文案锚点原样保留。
                let vendor_dw_args: Vec<(String, String, i64, i64)> = v2_extra
                    .as_ref()
                    .map(|e| {
                        e.power
                            .windows
                            .iter()
                            .filter(|w| !w.charge_dominant)
                            .take(8)
                            .map(|w| {
                                (
                                    w.range_text.clone(),
                                    w.duration_text.clone(),
                                    w.from_us,
                                    w.to_us,
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let (nav, section, script_block) = if vendor_scopes_only && vendor_point_cap.is_none() {
                    crate::vendor_r4::render_vendor_r4_compact(
                        v,
                        report_tz_owned.as_deref(),
                        &vendor_dw_args,
                        None,
                    )
                } else {
                    crate::vendor_r4::render_vendor_r4_with_budget(
                        v,
                        report_tz_owned.as_deref(),
                        &vendor_dw_args,
                        vendor_point_cap,
                    )
                };
                (nav, section, scripts, script_block)
            }
            None => (String::new(), String::new(), String::new(), String::new()),
        };
        let vendor_payload_len =
            vendor_section.len() + vendor_script_block.len() + vendor_scripts.len();
        // ── P102 history-timeline 互动主视图（Some：Timeline 首屏；None：占位全空，
        //    Summary 保持 active，HTML 逐字节不变） ──
        let (
            tl_css,
            tl_data_script,
            tl_script,
            tl_block,
            tl_summary_active,
            tl_timeline_active,
            tl_h2,
        ) = match timeline {
            Some(view) => {
                let groups = crate::history_timeline::build_stat_groups(records);
                let jp_for_tl = match v2_extra.as_ref() {
                    Some(ve) => ve.timeline_job_pairs,
                    None => job_pairs,
                };
                let panel = if tl_compact {
                    tl_compact_used = true;
                    crate::history_timeline::timeline_panel_with_job_pairs_budget_compact(
                        view, &groups, jp_for_tl, tl_budget,
                    )?
                } else {
                    crate::history_timeline::timeline_panel_with_job_pairs_and_budget(
                        view, &groups, jp_for_tl, tl_budget,
                    )?
                };
                (
                    panel.css,
                    panel.data_script,
                    panel.script,
                    panel.block,
                    String::new(),
                    " class=\"active\"".to_string(),
                    "互动时间轴（history-timeline/v1 · read-time）".to_string(),
                )
            }
            None => (
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                " class=\"active\"".to_string(),
                String::new(),
                "预计算时间轴帧".to_string(),
            ),
        };

        if v2_extra.is_none() {
            std::fs::create_dir_all(out_dir)
                .map_err(|e| OutputError::InputIo(format!("cannot create export dir: {e}")))?;
        }

        // ── 证据表（canonical 序前 N，值 JSON 截断） ──
        let evidence_truncated = records.len() > HTML_EVIDENCE_LIMIT;
        let mut evidence_rows = String::new();
        for rec in records.iter().take(HTML_EVIDENCE_LIMIT) {
            let dto = StandardRecordDto::from(rec);
            let values_json = serde_json::to_string(&dto.values).unwrap_or_default();
            let values_short = if values_json.len() > 500 {
                format!("{}…(truncated)", &values_json[..500])
            } else {
                values_json
            };
            let time_str = rec
                .time
                .map(|t| format!("{}:{}", crate::clock_tag(t.clock), t.value_us))
                .unwrap_or_else(|| "~".to_string());
            evidence_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"vals\">{}</td></tr>\n",
                html_escape(&rec.id.to_hex()),
                html_escape(&rec.order_key.metric_name),
                html_escape(&rec.order_key.entity_key.0),
                html_escape(&time_str),
                html_escape(&values_short),
            ));
        }

        // ── capabilities 表 ──
        let mut caps_rows = String::new();
        for c in &caps.capabilities {
            caps_rows.push_str(&format!(
                "<tr><td>{}</td><td>{:?}</td></tr>\n",
                html_escape(&c.name),
                c.status
            ));
        }
        let detail_block = match detail {
            Some(d) => {
                let mut rows = String::new();
                for e in &d.entries {
                    let evidence = match &e.evidence {
                        bh_store::CapabilityEvidence::Verified {
                            tag,
                            commit,
                            anchor,
                        } => {
                            format!("verified: {} @ {} ({})", tag, commit, anchor)
                        }
                        bh_store::CapabilityEvidence::Unverified => "unverified".to_string(),
                    };
                    rows.push_str(&format!(
                        "<tr><td>{}</td><td>{}</td><td>{:?}</td><td>{}</td><td>{}</td></tr>\n",
                        html_escape(e.field.as_deref().unwrap_or("(category-level)")),
                        html_escape(&e.name),
                        e.status,
                        html_escape(e.reason_code.as_deref().unwrap_or("~")),
                        html_escape(&evidence),
                    ));
                }
                format!(
                "<h3>capability-detail/v1（字段级能力声明）</h3>\
                 <p>compat_profile: {} · report_version: {}</p>\
                 <table><thead><tr><th>field</th><th>name</th><th>status</th><th>reason_code</th><th>evidence</th></tr></thead><tbody>{}</tbody></table>",
                html_escape(&format!("{:?}", d.entries.first().map(|e| e.compat_profile).unwrap_or(bh_store::CompatProfile::Restricted))),
                d.entries.first().and_then(|e| e.report_version).map(|v| v.to_string()).unwrap_or_else(|| "null".to_string()),
                rows
            )
            }
            None => "<p>capability-detail.json 不存在（旧版本封存的 case）。</p>".to_string(),
        };

        // ── series 元数据表（nature 着色依据；厂商标注） ──
        let mut series_rows = String::new();
        for s in &series_meta.series {
            let label = match s.nature {
                bh_query::SeriesNature::VendorReported => "厂商上报·未独立校准",
                bh_query::SeriesNature::Estimated => "模型估算",
                bh_query::SeriesNature::Measured => "设备观测",
                bh_query::SeriesNature::Derived => "工具派生",
            };
            series_rows.push_str(&format!(
            "<tr><td>{}</td><td class=\"nature-{:?}\">{:?}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&s.series_id),
            s.nature,
            s.nature,
            html_escape(label),
            html_escape(&s.adapter_ref),
            html_escape(&s.schema_fingerprint),
        ));
        }

        // ── top metrics 表 ──
        let mut metric_rows = String::new();
        for (m, n) in &metrics {
            metric_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td></tr>\n",
                html_escape(m),
                n
            ));
        }

        let window_str = format!(
            "from={} to={} axis={}",
            window
                .from
                .map(|v| v.to_string())
                .unwrap_or_else(|| "null".into()),
            window
                .to
                .map(|v| v.to_string())
                .unwrap_or_else(|| "null".into()),
            window.axis.as_deref().unwrap_or("null"),
        );
        let frame_block = match &frame_json {
        Some(fj) => format!(
            "<p>预计算时间轴帧（direct，width={}px，桶宽见帧；仅 Sample/Event 族，Interval 族请用 query 命令；不承诺未嵌入数据范围缩放）。</p>\
             <div id=\"timeline\"></div>\
             <script id=\"frame-data\" type=\"application/json\">{}</script>",
            FRAME_WIDTH_PX,
            fj.replace('<', "\\u003c"),
        ),
        None => "<p>无单一时钟域观测窗口或无可查询时间轴记录（checkin 聚合记录非时间轴 series）；未嵌入帧。</p>".to_string(),
    };

        let caps_json = json_for_script(caps)?;
        let series_json = json_for_script(&series_meta)?;
        let window_json = json_for_script(&window)?;

        // ── P32 findings 块（findings/v1；确定性＋转义）；P37：优先物化 ──
        let findings_report = crate::findings::reader_findings(&reader)?;
        let mut findings_rows = String::new();
        for f in &findings_report.findings {
            let observed = serde_json::to_string(&f.observed).unwrap_or_default();
            let threshold = serde_json::to_string(&f.threshold).unwrap_or_default();
            findings_rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"vals\">{}</td><td class=\"vals\">{}</td><td class=\"vals\">{}</td></tr>\n",
            html_escape(&f.finding_id),
            html_escape(&f.rule_id),
            html_escape(&f.entity_key),
            html_escape(&f.metric_name),
            html_escape(&observed),
            html_escape(&threshold),
            html_escape(&f.evidence_record_ids.join(", ")),
        ));
        }
        let mut skipped_rows = String::new();
        for s in &findings_report.skipped {
            skipped_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                html_escape(&s.rule_id),
                html_escape(&s.reason_code),
                html_escape(&s.detail),
            ));
        }
        let findings_block = format!(
        "<p class=\"note\">派生异常信号（findings/v1，A/B 类规则：聚合值比较＋逐次记录）：启发式阈值·事实比较·非因果断言；缺失数据显式跳过（不填 0）。证据下钻：evidence --finding &lt;finding_id&gt;。</p>\
         <h3>异常信号（{n} 条{trunc}）</h3>\
         {signals}\
         <h3>跳过规则（前置不满足，显式登记）</h3>\
         <table><thead><tr><th>rule_id</th><th>reason_code</th><th>detail</th></tr></thead><tbody>{skipped_rows}</tbody></table>",
        n = findings_report.findings.len(),
        trunc = if findings_report.truncated { "，已截断" } else { "" },
        signals = if findings_report.findings.is_empty() {
            "<p>无异常信号（规则评估完成；见跳过规则）。</p>".to_string()
        } else {
            format!(
                "<table><thead><tr><th>finding_id</th><th>rule</th><th>entity</th><th>metric</th><th>observed</th><th>threshold</th><th>evidence</th></tr></thead><tbody>{findings_rows}</tbody></table>"
            )
        },
        skipped_rows = skipped_rows,
    );

        // P40：footer 动态规则列（rule_decls 派生；确定性；不再硬编码规则名）。
        let rules_list = findings_report
            .rules
            .iter()
            .map(|r| r.rule_id.as_str())
            .collect::<Vec<_>>()
            .join("/");

        let window_hours = match (window.from, window.to) {
            (Some(from), Some(to)) => format!("{:.2} h", (to - from) as f64 / 3_600_000_000.0),
            _ => "~".to_string(),
        };
        let summary_kpis = kpi_cards(&[
            ("规范记录", records.len().to_string()),
            ("整体解析", format!("{:?}", caps.parse)),
            ("观测时长", window_hours),
            ("序列定义", series_meta.series.len().to_string()),
            ("异常信号", findings_report.findings.len().to_string()),
        ]);
        let summary_chart = bar_chart(
            "summary-top-metrics",
            "Metric 记录数 Top 10（条）",
            &metrics
                .iter()
                .map(|(metric, count)| (metric.clone(), *count as f64))
                .collect::<Vec<_>>(),
            "",
        );
        let caps_chart = bar_chart(
            "capability-status",
            "能力状态分布（项）",
            &count_bars(caps.capabilities.iter(), |cap| format!("{:?}", cap.status)),
            "",
        );
        let capability_detail_chart = match detail {
            Some(detail) => bar_chart(
                "capability-detail-status",
                "字段级能力状态（项）",
                &count_bars(detail.entries.iter(), |entry| format!("{:?}", entry.status)),
                "",
            ),
            None => String::new(),
        };
        let series_chart = bar_chart(
            "series-natures",
            "序列来源性质分布（条）",
            &count_bars(series_meta.series.iter(), |series| {
                format!("{:?}", series.nature)
            }),
            "",
        );
        let findings_chart = bar_chart(
            "findings-by-rule",
            "异常信号按规则分布（条）",
            &count_bars(findings_report.findings.iter(), |finding| {
                finding.rule_id.clone()
            }),
            "",
        );
        let finding_classes = count_bars(findings_report.findings.iter(), |finding| {
            finding
                .rule_id
                .split('-')
                .next()
                .unwrap_or("unknown")
                .to_string()
        });
        let finding_class_chart = if finding_classes.is_empty() {
            bar_chart(
                "finding-skip-reasons",
                "跳过规则原因分布（条）",
                &count_bars(findings_report.skipped.iter(), |skipped| {
                    skipped.reason_code.clone()
                }),
                "",
            )
        } else {
            bar_chart(
                "finding-classes",
                "聚合 / 逐次规则分布（条）",
                &finding_classes,
                "",
            )
        };

        let html = format!(
            r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>bhistorian static report</title>
<style>
body {{ font-family: system-ui, sans-serif; margin: 0; background: #f7f8fa; color: #1c2733; }}
header.ov-top {{ background: #101820; color: #fff; padding: 10px 20px; }}
.ov-top-row {{ display: flex; flex-wrap: wrap; gap: 4px 18px; font-size: 12px; line-height: 1.65; }}
.ov-top-row .k {{ color: #9fb3c8; }}
.ov-top-id {{ font-size: 13px; }}
.ov-top-strong {{ font-weight: 600; color: #ffffff; }}
.ov-top-strong .k {{ font-weight: 400; }}
.ov-summary-wrap {{ margin-bottom: 14px; }}
.ov-grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(330px, 1fr)); gap: 10px; }}
.ov-card {{ border: 1px solid #e3e8ee; border-radius: 6px; padding: 8px 12px; background: #fbfcfe; min-width: 0; }}
.ov-card h3 {{ margin: 0 0 6px; font-size: 13px; color: #0f3d6e; }}
.ov-card table {{ border-collapse: collapse; width: 100%; font-size: 12px; }}
.ov-card th {{ width: 148px; font-weight: 500; color: #52606d; background: transparent; border: 0; padding: 3px 8px 3px 0; white-space: nowrap; vertical-align: top; }}
.ov-card td {{ border: 0; padding: 3px 0; word-break: break-word; color: #1c2733; }}
.ov-note {{ margin-top: 6px; font-size: 11px; color: #64748b; line-height: 1.5; }}
nav {{ display: flex; gap: 4px; padding: 8px 20px; background: #16212c; flex-wrap: wrap; }}
nav button {{ background: #22303e; color: #dbe7f3; border: 0; padding: 6px 12px; border-radius: 4px; cursor: pointer; font-size: 13px; }}
nav button.active {{ background: #2f81f7; color: #fff; }}
main {{ padding: 16px 20px; }}
section {{ display: none; background: #fff; border: 1px solid #e3e8ee; border-radius: 6px; padding: 14px 16px; margin-bottom: 14px; }}
section.active {{ display: block; }}
h2 {{ font-size: 15px; margin: 0 0 10px; }}
h3 {{ font-size: 13px; margin: 14px 0 6px; }}
table {{ border-collapse: collapse; width: 100%; font-size: 12px; }}
th, td {{ border: 1px solid #e3e8ee; padding: 4px 8px; text-align: left; vertical-align: top; }}
th {{ background: #f0f3f7; }}
td.vals {{ word-break: break-all; max-width: 480px; }}
.kv {{ font-size: 13px; line-height: 1.7; }}
.badge {{ display: inline-block; padding: 1px 8px; border-radius: 10px; font-size: 11px; background: #eef2f6; }}
.nature-measured {{ color: #2f81f7; }}
.nature-estimated {{ color: #d97706; }}
.nature-vendor_reported {{ color: #8b5cf6; }}
.nature-derived {{ color: #6b7280; }}
.note {{ font-size: 12px; color: #57606a; }}
.kpi-grid {{ display:grid; grid-template-columns:repeat(auto-fit,minmax(140px,1fr)); gap:10px; margin:12px 0; }}
.kpi-card {{ background:linear-gradient(135deg,#f0f6ff,#f8fafc); border:1px solid #dbe7f5; border-radius:8px; padding:12px; }}
.kpi-card span {{ display:block; color:#64748b; font-size:11px; }}
.kpi-card strong {{ display:block; color:#0f3d6e; font-size:20px; margin-top:4px; }}
.visual-grid {{ display:grid; grid-template-columns:repeat(auto-fit,minmax(360px,1fr)); gap:12px; margin:12px 0; }}
.visual-card {{ border:1px solid #e3e8ee; border-radius:8px; padding:10px 12px; background:#fff; min-width:0; }}
.visual-card h3 {{ margin:0 0 6px; }}
.visual-card svg {{ display:block; width:100%; height:auto; max-height:420px; }}
input[type="search"] {{ padding: 5px 8px; border: 1px solid #cdd5dd; border-radius: 4px; width: 260px; margin-bottom: 8px; }}
#timeline svg {{ max-width: 100%; }}
#vendor-timeline svg {{ max-width: 100%; }}
{tl_css}footer {{ padding: 10px 20px; font-size: 11px; color: #57606a; }}
</style>
</head>
<body>
{top_header_html}
<nav>
<button data-tab="summary"{tl_summary_active}>Summary</button>
<button data-tab="capabilities">Capabilities</button>
<button data-tab="series">Series</button>
<button data-tab="timeline"{tl_timeline_active}>Timeline</button>
{vendor_nav}{job_pairs_nav}{history_findings_nav}{jbc_diagnostics_nav}{ctf_nav}{gcf_nav}{awl_nav}{fgs_nav}{wmct_nav}
<button data-tab="evidence">Evidence</button>
<button data-tab="findings">Findings</button>
</nav>
<main>
<section id="tab-summary"{tl_summary_active}>
{summary_overview_html}
<h2>摘要与观测窗口</h2>
{summary_kpis}
<div class="visual-grid">{summary_chart}</div>
<div class="kv">
<div>观测窗口：<span class="badge">{window_str}</span>（微秒；axis 为时间域，mixed=多域不混算）</div>
<div>记录数：{record_count} · 整体 parse：{parse:?} · 证据表上限：{evidence_limit} 条{evidence_trunc_note}</div>
<div>预计算帧宽度：{frame_width}px（桶宽=ceil(窗口/宽度)，见帧 JSON）</div>
</div>
<h3>Top metrics（计数降序）</h3>
<table><thead><tr><th>metric</th><th>count</th></tr></thead><tbody>{metric_rows}</tbody></table>
<p class="note">数据窗口/桶宽/截断/工具与 case 版本均显式标注；本报告不含当前时间、随机 ID 或机器绝对路径。</p>
</section>
<section id="tab-capabilities">
<h2>capabilities/v1（冻结契约）</h2>
<div class="visual-grid">{caps_chart}{capability_detail_chart}</div>
<table><thead><tr><th>name</th><th>status</th></tr></thead><tbody>{caps_rows}</tbody></table>
{detail_block}
</section>
<section id="tab-series">
<h2>series-metadata/v1（着色/标注依据）</h2>
<p class="note">nature 来自 series-metadata/v1（不在前端硬编码来源判断）；VendorReported=厂商上报·未独立校准，不得与 Estimated 求和/同轴归一化。</p>
<div class="visual-grid">{series_chart}</div>
<table><thead><tr><th>series_id</th><th>nature</th><th>标注</th><th>adapter_ref</th><th>schema_fingerprint</th></tr></thead><tbody>{series_rows}</tbody></table>
</section>
<section id="tab-timeline"{tl_timeline_active}>
<h2>{tl_h2}</h2>
{tl_block}{frame_block}
</section>
{vendor_section}{job_pairs_section}{history_findings_section}{jbc_diagnostics_section}{ctf_section}{gcf_section}{awl_section}{fgs_section}{wmct_section}
<section id="tab-evidence">
<h2>有限证据（canonical 序前 {evidence_limit} 条）</h2>
<input type="search" id="evidence-filter" placeholder="过滤 metric / entity / record_id…">
<p class="note">所有日志/记录文本按不可信内容转义渲染；值 JSON 超 500 字符截断。完整证据请用 evidence / export --format ndjson 命令。</p>
<table id="evidence-table"><thead><tr><th>record_id</th><th>metric</th><th>entity</th><th>time</th><th>values</th></tr></thead><tbody>{evidence_rows}</tbody></table>
</section>
<section id="tab-findings">
<h2>Findings（findings/v1 · A/B 类异常信号）</h2>
<div class="visual-grid">{findings_chart}{finding_class_chart}</div>
{findings_block}
</section>
</main>
<footer><div>generated by bhistorian export --format html · contracts: records/v1 · manifest/v1 · capabilities/v1 · capability-detail/v1 · series-metadata/v1 · timeline-frame/v1 · findings/v1 · rules: {rules_list}（启发式阈值·非因果）</div><div>tool=bhistorian {tool_version} · case_schema=case/v1 · projection=records/v1 · records_sha256={records_sha256} · record_count={record_count}</div></footer>
<script id="caps-data" type="application/json">{caps_json}</script>
<script id="series-data" type="application/json">{series_json}</script>
<script id="window-data" type="application/json">{window_json}</script>
{tl_data_script}{vendor_scripts}
<script>
"use strict";
// 有限交互：tab 切换＋证据过滤＋嵌入帧渲染（不承诺未嵌入数据范围缩放）。
document.querySelectorAll("nav button").forEach(function (btn) {{
  btn.addEventListener("click", function () {{
    document.querySelectorAll("nav button").forEach(function (b) {{ b.classList.remove("active"); }});
    document.querySelectorAll("main section").forEach(function (s) {{ s.classList.remove("active"); }});
    btn.classList.add("active");
    document.getElementById("tab-" + btn.dataset.tab).classList.add("active");
  }});
}});
var filter = document.getElementById("evidence-filter");
if (filter) {{
  filter.addEventListener("input", function () {{
    var q = filter.value.toLowerCase();
    document.querySelectorAll("#evidence-table tbody tr").forEach(function (tr) {{
      tr.style.display = tr.textContent.toLowerCase().indexOf(q) >= 0 ? "" : "none";
    }});
  }});
}}
(function () {{
  var el = document.getElementById("frame-data");
  var host = document.getElementById("timeline");
  if (!el || !host) return;
  var frame = JSON.parse(el.textContent);
  var NS = "http://www.w3.org/2000/svg";
  var series = frame.series || [];
  var W = {frame_width}, H = 120, rowH = 26;
  var svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 " + W + " " + Math.max(H, series.length * rowH + 20));
  var from = frame.from_us, to = frame.to_us;
  var span = Math.max(1, to - from);
  var colors = {{measured: "#2f81f7", estimated: "#d97706", vendor_reported: "#8b5cf6", derived: "#6b7280"}};
  // P31：着色依据＝series-metadata/v1 的 nature（按 canonical series_id join；
  // 不在前端硬编码来源判断，ADR-D6）；未匹配回退 derived 灰（确定值）。
  var natureBySeries = {{}};
  var metaEl = document.getElementById("series-data");
  if (metaEl) {{
    try {{
      JSON.parse(metaEl.textContent).series.forEach(function (m) {{ natureBySeries[m.series_id] = m.nature; }});
    }} catch (e) {{ /* 内嵌 JSON 由工具生成；解析失败回退 derived 色 */ }}
  }}
  series.forEach(function (s, i) {{
    var y = 10 + i * rowH;
    var nature = natureBySeries[s.series_id] || "derived";
    var fill = colors[nature] || colors.derived;
    var label = document.createElementNS(NS, "text");
    label.setAttribute("x", 0); label.setAttribute("y", y + 12);
    label.setAttribute("font-size", "10"); label.setAttribute("fill", "#1c2733");
    label.textContent = s.series_id.split("|")[0];
    var tt = document.createElementNS(NS, "title");
    tt.textContent = s.series_id + " · " + nature;
    label.appendChild(tt);
    svg.appendChild(label);
    (s.buckets || []).forEach(function (b) {{
      if (b.value === null || b.value === undefined) return;
      var x = Math.max(0, (b.start_us - from) / span * W);
      var w = Math.max(1, (b.end_us - b.start_us) / span * W);
      var r = document.createElementNS(NS, "rect");
      r.setAttribute("x", x); r.setAttribute("y", y);
      r.setAttribute("width", Math.min(w, W - x)); r.setAttribute("height", 16);
      r.setAttribute("fill", fill); r.setAttribute("opacity", "0.65");
      var bt = document.createElementNS(NS, "title");
      bt.textContent = "count=" + (b.value.count !== undefined ? b.value.count : "");
      r.appendChild(bt);
      svg.appendChild(r);
    }});
  }});
  host.appendChild(svg);
}})();
</script>
{tl_script}{vendor_script_block}
</body>
</html>
"##,
            tool_version = env!("CARGO_PKG_VERSION"),
            records_sha256 = html_escape(reader.records_sha256()),
            record_count = records.len(),
            window_str = html_escape(&window_str),
            parse = caps.parse,
            evidence_limit = HTML_EVIDENCE_LIMIT,
            evidence_trunc_note = if evidence_truncated {
                format!(
                    "（已截断：仅嵌入前 {} 条，truncated=true）",
                    HTML_EVIDENCE_LIMIT
                )
            } else {
                "（未截断）".to_string()
            },
            frame_width = FRAME_WIDTH_PX,
            metric_rows = metric_rows,
            summary_kpis = summary_kpis,
            summary_chart = summary_chart,
            caps_rows = caps_rows,
            caps_chart = caps_chart,
            capability_detail_chart = capability_detail_chart,
            detail_block = detail_block,
            series_rows = series_rows,
            series_chart = series_chart,
            findings_chart = findings_chart,
            finding_class_chart = finding_class_chart,
            frame_block = frame_block,
            evidence_rows = evidence_rows,
            caps_json = caps_json,
            series_json = series_json,
            window_json = window_json,
            vendor_nav = vendor_nav,
            vendor_section = vendor_section,
            vendor_scripts = vendor_scripts,
            vendor_script_block = vendor_script_block,
            job_pairs_nav = job_pairs_nav,
            job_pairs_section = job_pairs_section,
            history_findings_nav = history_findings_nav,
            history_findings_section = history_findings_section,
            jbc_diagnostics_nav = jbc_diagnostics_nav,
            jbc_diagnostics_section = jbc_diagnostics_section,
            findings_block = findings_block,
            rules_list = rules_list,
        );

        // P102：完整 HTML 将超 16MiB → 先自适应截断 timeline JSON 重建；timeline 到下限后
        // 继续收缩 vendor 渲染点预算；两者皆穷尽仍超限才在写 report/export 前 ResourceLimit（无部分文件）。
        if html.len() > crate::history_timeline::MAX_HTML_WITH_HISTORY_BYTES
            && (timeline.is_some() || vendor_payload_len > 0)
        {
            if timeline.is_some() && !tl_compact_retry_done {
                tl_compact = true;
                tl_compact_retry_done = true;
                continue;
            }
            if vendor_payload_len > 0 && !vendor_scopes_retry_done {
                vendor_scopes_only = true;
                vendor_scopes_retry_done = true;
                continue;
            }
            if let Some(next) = adaptive_vendor_cap(
                vendor_payload_len,
                html.len(),
                vendor_point_cap,
                vendor_feedback_rounds,
            ) {
                vendor_point_cap = Some(next);
                vendor_shrunk = true;
                vendor_feedback_rounds += 1;
                continue;
            }
            if timeline.is_some() {
                if let Some(next) = adaptive_tl_budget(
                    &tl_data_script,
                    html.len(),
                    tl_budget,
                    default_tl_budget,
                    tl_feedback_rounds,
                ) {
                    tl_budget = next;
                    tl_shrunk = true;
                    tl_feedback_rounds += 1;
                    continue;
                }
            }
            return Err(OutputError::ResourceLimit(format!(
                "html with history timeline exceeds {} bytes (got {}; adaptive timeline/vendor truncation exhausted)",
                crate::history_timeline::MAX_HTML_WITH_HISTORY_BYTES,
                html.len()
            )));
        }

        let html = match v2_extra.as_ref() {
            None => {
                if reader.vendor_extension().is_some() {
                    crate::report_v2::inject_scoped_css_into_v1(&html)
                } else {
                    html
                }
            }
            Some(ve) => {
                let v2ctx = crate::report_v2::V2BuildContext {
                    records,
                    caps,
                    detail,
                    series_meta: &series_meta,
                    window: &window,
                    power_facts: {
                        let mut facts = crate::ai_context::derive_power_facts(records, &window);
                        crate::ai_context::apply_vendor_current_audit(
                            &mut facts,
                            reader.vendor_extension(),
                            &window,
                            None,
                        );
                        facts
                    },
                    findings: &findings_report,
                    job_pairs,
                    history_findings,
                    jbc: jbc_diagnostics,
                    ctf,
                    gcf,
                    awl,
                    fgs,
                    wmct,
                    tz_name: report_tz_owned.clone(),
                    fgs_lifecycle_events: timeline
                        .map(|t| t.time_annotation_events.as_slice())
                        .unwrap_or(&[]),
                    overview_raw_text,
                    timeline_view: timeline,
                    suspend_chain: ve.suspend_chain,
                    connectivity: ve.connectivity,
                };
                let v2h = crate::report_v2::assemble_v2_html(&html, &tl_script, ve, &v2ctx)?;
                if v2h.len() > crate::history_timeline::MAX_HTML_WITH_HISTORY_BYTES {
                    if timeline.is_some() && !tl_compact_retry_done {
                        tl_compact = true;
                        tl_compact_retry_done = true;
                        continue;
                    }
                    if vendor_payload_len > 0 && !vendor_scopes_retry_done {
                        vendor_scopes_only = true;
                        vendor_scopes_retry_done = true;
                        continue;
                    }
                    if let Some(next) = adaptive_vendor_cap(
                        vendor_payload_len,
                        v2h.len(),
                        vendor_point_cap,
                        vendor_feedback_rounds,
                    ) {
                        vendor_point_cap = Some(next);
                        vendor_shrunk = true;
                        vendor_feedback_rounds += 1;
                        continue;
                    }
                    if timeline.is_some() {
                        if let Some(next) = adaptive_tl_budget(
                            &tl_data_script,
                            v2h.len(),
                            tl_budget,
                            default_tl_budget,
                            tl_feedback_rounds,
                        ) {
                            tl_budget = next;
                            tl_shrunk = true;
                            tl_feedback_rounds += 1;
                            continue;
                        }
                    }
                    return Err(OutputError::ResourceLimit(format!(
                        "html v2 exceeds {} bytes (got {}; adaptive timeline/vendor truncation exhausted)",
                        crate::history_timeline::MAX_HTML_WITH_HISTORY_BYTES,
                        v2h.len()
                    )));
                }
                v2h
            }
        };
        break html;
    };
    if v2_extra.is_some() {
        std::fs::create_dir_all(out_dir)
            .map_err(|e| OutputError::InputIo(format!("cannot create export dir: {e}")))?;
    }
    let report_path = out_dir.join(HTML_REPORT_FILE);
    std::fs::write(&report_path, &html)
        .map_err(|e| OutputError::InputIo(format!("write {HTML_REPORT_FILE}: {e}")))?;
    let report_sha = crate::sha256_file(&report_path)?;
    let (tables_file, tables_sha256) =
        if let Some(data) = timeline.and_then(|t| t.bh_report_data.as_ref()) {
            let json = serde_json::to_string(data)
                .map_err(|e| OutputError::Internal(format!("bh-tables serialize: {e}")))?;
            let path = out_dir.join("bh-tables.json");
            std::fs::write(&path, format!("{json}\n"))
                .map_err(|e| OutputError::InputIo(format!("write bh-tables.json: {e}")))?;
            (
                Some("bh-tables.json".to_string()),
                Some(crate::sha256_file(&path)?),
            )
        } else {
            (None, None)
        };
    let manifest = ExportManifest {
        schema_version: EXPORT_SCHEMA_VERSION.to_string(),
        format: "html".to_string(),
        record_count: records.len() as u64,
        records_sha256: reader.records_sha256().to_string(),
        output_file: HTML_REPORT_FILE.to_string(),
        output_file_sha256: Some(report_sha),
        // html 导出不再把 HTML 哈希塞入遗留 ndjson_sha256（置 null）。
        ndjson_sha256: None,
        tables_file,
        tables_sha256,
    };
    let manifest_json = serde_json::to_string(&manifest)
        .map_err(|e| OutputError::Internal(format!("export manifest serialize: {e}")))?;
    std::fs::write(
        out_dir.join(EXPORT_MANIFEST_FILE),
        format!("{manifest_json}\n"),
    )
    .map_err(|e| OutputError::InputIo(format!("write {EXPORT_MANIFEST_FILE}: {e}")))?;
    let mut export_notes = Vec::new();
    if tl_compact_used || tl_shrunk {
        let mut msg = String::new();
        if tl_shrunk {
            msg.push_str(&format!(
                "Timeline 数据已按字节预算自适应截断（最终 JSON 预算 {} 字节，反馈 {} 轮），以避免整页 HTML 超过 16MiB 上限；嵌入/省略行数与采样原因见报告内 Timeline 采样注记。",
                tl_budget, tl_feedback_rounds
            ));
        } else {
            msg.push_str(
                "Timeline 载荷自适应截断/紧凑处理：为控制在 16MiB 内启用紧凑载荷（省略 JS 未使用的 groups 原始行，并对与 History Stats 同内容的重复 rust_tables 去重；History Stats 原表完整保留），未额外抽稀 lanes/curves/source。",
            );
        }
        if tl_compact_used && tl_shrunk {
            msg.push_str(" 同时启用紧凑载荷：省略 JS 未使用的 groups 原始行，并对与 History Stats 同内容的重复 rust_tables 去重；History Stats 原表完整保留。");
        }
        export_notes.push(msg);
    }
    if vendor_shrunk {
        export_notes.push(format!(
            "Vendor 曲线已按字节预算自适应抽稀（每序列窗内点数上限 {}，反馈 {} 轮；保留首末与桶内极值），以避免整页 HTML 超过 16MiB 上限；抽稀声明见报告 Vendor 卡片注记。",
            vendor_point_cap.unwrap_or(0),
            vendor_feedback_rounds
        ));
    } else if vendor_scopes_only {
        export_notes.push(
            "Vendor 窗口 scopes 已精简为全程（24h/1h/高耗电时段视图省略），以避免整页 HTML 超过 16MiB 上限；曲线采样点未抽稀。".to_string(),
        );
    }
    Ok((manifest, export_notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_escape_untrusted_content() {
        assert_eq!(
            html_escape("<script>alert('x')</script>&\""),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;&amp;&quot;"
        );
    }

    #[test]
    fn bar_chart_uses_derived_values_and_escapes_labels() {
        let chart = bar_chart(
            "test-chart",
            "加工维度",
            &[("<unsafe>".to_string(), 2.0), ("safe".to_string(), 1.0)],
            " 次",
        );
        assert!(chart.contains("role=\"img\""));
        assert!(chart.contains("width=\"420.00\""));
        assert!(chart.contains("width=\"210.00\""));
        assert!(chart.contains("2 次"));
        assert!(!chart.contains("<unsafe>"));
        assert!(chart.contains("&lt;unsafe&gt;"));
        let empty = bar_chart("empty", "空图", &[], "");
        assert!(empty.contains("无可绘制数据"));
    }

    #[test]
    fn json_for_script_escapes_angle_brackets() {
        let v = serde_json::json!({"s": "</script><script>"});
        let out = json_for_script(&v).unwrap();
        assert!(!out.contains('<'));
        assert!(out.contains("\\u003c"));
        // 转义后仍是合法 JSON（\u003c 是 JSON 合法转义）
        let back: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(back["s"], "</script><script>");
    }

    #[test]
    fn top_metrics_deterministic_order() {
        use bh_domain::ids::Id32;
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::quality::Quality;
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{Clock, SegmentId};
        let scope = AggregationScope::since_charged();
        let mk = |m: &str, n: u8| {
            let scope = scope.clone();
            let key = CanonicalOrderKey {
                clock: Clock::WallClock,
                segment_id: SegmentId(1),
                optional_time: None,
                entity_key: bh_domain::entity::EntityKey(String::new()),
                record_kind: bh_domain::ids::RecordKind::Aggregate,
                metric_name: m.to_string(),
                scope_key: scope.scope_key(),
                source_id: Id32([0; 32]),
                record_id: Id32([n; 32]),
            };
            bh_record::StandardRecord {
                id: key.record_id,
                order_key: key,
                scope,
                time: None,
                values: std::collections::BTreeMap::new(),
                quality: Quality::measured(),
                warnings: Vec::new(),
            }
        };
        let recs = vec![mk("a", 1), mk("b", 2), mk("a", 3), mk("c", 4), mk("b", 5)];
        let t = top_metrics(&recs, 10);
        assert_eq!(t[0], ("a".to_string(), 2));
        assert_eq!(t[1], ("b".to_string(), 2)); // tie → 字典序
        assert_eq!(t[2], ("c".to_string(), 1));
    }

    /// P31：vendor 面板 DTO 确定性＋series_id 字典序＋字段口径。
    fn vendor_ingest_for_test(metrics: &[&str]) -> bh_vendor::VendorIngest {
        let series: Vec<String> = metrics
            .iter()
            .map(|m| {
                format!(
                    r#"{{"metric_name":"{m}","entity_ref":"hardware:battery","unit":"uA","clock":"wall_clock","epoch":"unix_us","valid_from":1763000000000000,"valid_to":1763003600000000,"samples":[{{"t":1763000000000000,"value":-120000}}],"gaps":[{{"from":1763000000000001,"to":1763001799999999,"reason_code":"PARTIAL_DATA"}}],"reason_code":"VENDOR_EXTENSION"}}"#
                )
            })
            .collect();
        let doc = format!(
            r#"{{"format":"vendor-extension/v1","schema_fingerprint":"{}","vendor_id":"synthetic-vendor","adapter_version":"0.1.0","provenance":{{"source_form":"sidecar_file","sample_origin":"synthetic_sanitized","collected_at":"2026-11-13","section_name":null}},"nature":"vendor_reported","calibrated":false,"series":[{}]}}"#,
            bh_vendor::vendor_extension_schema_fingerprint(),
            series.join(",")
        );
        bh_vendor::ingest_bytes(doc.as_bytes(), bh_vendor::VENDOR_MAX_FILE_BYTES).unwrap()
    }

    #[test]
    fn vendor_panel_meta_deterministic_and_sorted() {
        // 输入故意反序（temperature < current_avg 字典序不成立 → 验证排序）。
        let ing = vendor_ingest_for_test(&["battery.temperature", "battery.current_avg"]);
        let m1 = vendor_panel_meta(&ing);
        let m2 = vendor_panel_meta(&ing);
        assert_eq!(
            serde_json::to_string(&m1).unwrap(),
            serde_json::to_string(&m2).unwrap(),
            "vendor 面板 DTO 必须确定性"
        );
        let ids: Vec<&str> = m1.series.iter().map(|s| s.series_id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted, "series 按 series_id 字典序");
        assert_eq!(ids[0], format!("battery.current_avg|{}", ing.source_id));
        for s in &m1.series {
            assert_eq!(s.clock, "wall_clock");
            assert_eq!(s.unit, "uA");
            assert_eq!(s.gaps.len(), 1);
            assert_eq!(s.gaps[0].reason_code, "PARTIAL_DATA");
        }
        assert_eq!(m1.vendor_id, "synthetic-vendor");
        assert_eq!(m1.provenance.sample_origin, "synthetic_sanitized");
    }

    #[test]
    fn vendor_panel_json_escapes_untrusted_metric() {
        let ing = vendor_ingest_for_test(&["<script>alert('x')</script>"]);
        let meta = vendor_panel_meta(&ing);
        let out = json_for_script(&meta).unwrap();
        assert!(!out.contains('<'), "嵌入 JSON 不得含原始 <");
        assert!(out.contains("\\u003c"));
        // HTML 表行侧：metric 名经 html_escape。
        assert_eq!(
            html_escape(&meta.series[0].metric_name),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;"
        );
    }

    /// P78：read-time B2 面板零信号呈现（null 窗显示 0 值/占位，不伪造四规则跳过）。
    fn b2_view_for_test() -> crate::history_findings_view::HistoryFindingsView {
        crate::history_findings_view::HistoryFindingsView {
            face: "findings/v1".to_string(),
            source_mode: "read-time".to_string(),
            source_id: "src".to_string(),
            report_version: 0,
            case: crate::findings::FindingsCase {
                records_sha256: "sha".to_string(),
                record_count: 0,
            },
            window: SummaryWindow {
                from: None,
                to: None,
                axis: None,
            },
            rules: Vec::new(),
            findings: Vec::new(),
            skipped: Vec::new(),
            matched_count: 0,
            emitted_count: 0,
            truncated: false,
            history_summaries: None,
        }
    }

    /// V10 bare 形状构造视图（bare 无 dumpstate header 无法 analyze 建 case，故无
    /// 真实 CLI 呈现样本）：形状取自 bare `history-findings` stdout——0 finding、
    /// 四规则声明齐全、仅 DOZE/STORM 两项 `INSUFFICIENT_SAMPLES`，不补 KWL/SCREEN。
    fn b2_bare_view_for_test() -> crate::history_findings_view::HistoryFindingsView {
        use crate::findings::{RuleDecl, SkippedRule};
        let mut view = b2_view_for_test();
        view.report_version = 35;
        view.case.record_count = 25;
        view.window = SummaryWindow {
            from: Some(1790687715308000),
            to: Some(1790687715595000),
            axis: Some("wall_clock".to_string()),
        };
        view.rules = [
            "B-DOZE-INTRUSION",
            "B-KWL-SESSION",
            "B-SCREEN-OFF-DRAIN",
            "B-WAKEUP-STORM",
        ]
        .iter()
        .map(|id| RuleDecl {
            rule_id: (*id).to_string(),
            description: format!("{id} 登记描述（启发式·非因果断言）"),
            thresholds: BTreeMap::new(),
        })
        .collect();
        view.skipped = vec![
            SkippedRule {
                rule_id: "B-DOZE-INTRUSION".to_string(),
                reason_code: "INSUFFICIENT_SAMPLES".to_string(),
                detail: "token Sd absent in history projection".to_string(),
            },
            SkippedRule {
                rule_id: "B-WAKEUP-STORM".to_string(),
                reason_code: "INSUFFICIENT_SAMPLES".to_string(),
                detail: "tokens wr/Ewa absent in history projection".to_string(),
            },
        ];
        view
    }

    fn skipped_ids(fragment: &str) -> Vec<String> {
        fragment
            .split("data-skipped=\"")
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap_or_default().to_string())
            .collect()
    }

    /// V10 bare：HTML 面板与 AI 选择都必须恰好呈现两项同序 skipped、0 finding，
    /// 不得补 KWL/SCREEN、不得补成四规则全跳过（构造视图，非真实 CLI 样本）。
    #[test]
    fn history_findings_view_bare_shape_presented_as_two_skips() {
        let view = b2_bare_view_for_test();
        let (_nav, section) = history_findings_panel(&view);
        assert_eq!(section.matches("data-finding=\"").count(), 0, "无 finding");
        assert_eq!(
            skipped_ids(&section),
            vec!["B-DOZE-INTRUSION".to_string(), "B-WAKEUP-STORM".to_string()],
            "skipped 恰两项且保持派生原序"
        );
        assert_eq!(section.matches("INSUFFICIENT_SAMPLES").count(), 2);
        assert!(!section.contains("data-skipped=\"B-KWL-SESSION\""));
        assert!(!section.contains("data-skipped=\"B-SCREEN-OFF-DRAIN\""));
        assert_eq!(
            section.matches("data-skipped=\"").count(),
            2,
            "不得补成四规则 skipped"
        );
        assert!(section.contains("findings：0 · skipped：2"));
        assert!(section.contains("无 B2 异常信号（规则评估完成；见跳过规则）"));
        assert_eq!(
            section.matches("data-rule=\"").count(),
            4,
            "规则声明仍 4 条"
        );

        let dto = crate::history_findings_view::select_ai(&view);
        assert!(dto.rows.is_empty());
        assert_eq!(
            (dto.findings_total, dto.selected_count, dto.omitted_count),
            (0, 0, 0)
        );
        assert_eq!(dto.skipped.len(), 2, "AI skipped 不得补成四规则");
        let ids: Vec<&str> = dto.skipped.iter().map(|s| s.rule_id.as_str()).collect();
        assert_eq!(ids, vec!["B-DOZE-INTRUSION", "B-WAKEUP-STORM"]);
        assert!(dto
            .skipped
            .iter()
            .all(|s| s.reason_code == "INSUFFICIENT_SAMPLES"));
        assert!(dto
            .skipped
            .iter()
            .all(|s| s.rule_id != "B-KWL-SESSION" && s.rule_id != "B-SCREEN-OFF-DRAIN"));
        assert!(!dto.truncated);
    }

    #[test]
    fn history_findings_panel_zero_signal_and_null_window() {
        let (nav, section) = history_findings_panel(&b2_view_for_test());
        assert_eq!(
            nav,
            "<button data-tab=\"history-findings\">B2 History</button>"
        );
        assert!(section.contains("id=\"tab-history-findings\""));
        assert!(section.contains("窗口：~ · findings：0 · skipped：0 · truncated：false"));
        assert!(section.contains("无 B2 异常信号（规则评估完成；见跳过规则）"));
        assert!(
            section.contains("report_version：0"),
            "0 值直接呈现，不用 null/~"
        );
        assert!(!section.contains("data-finding="));
        assert!(!section.contains("data-skipped="));
    }

    /// V13：敌意 entity_key／detail／records_sha256 一律转义，不产生可执行标签。
    #[test]
    fn history_findings_panel_escapes_hostile_fields() {
        let mut view = b2_view_for_test();
        view.case.records_sha256 = "sha\"><script>alert(3)</script>".to_string();
        view.rules = vec![crate::findings::RuleDecl {
            rule_id: "B-WAKEUP-STORM".to_string(),
            description: "<script>alert(4)</script>".to_string(),
            thresholds: BTreeMap::new(),
        }];
        view.findings = vec![crate::findings::Finding {
            finding_id: "B-WAKEUP-STORM-001".to_string(),
            rule_id: "B-WAKEUP-STORM".to_string(),
            nature: "derived".to_string(),
            entity_key: "\"><script>alert(1)</script>&'".to_string(),
            metric_name: "app.history.event".to_string(),
            observed: BTreeMap::new(),
            threshold: BTreeMap::new(),
            evidence_record_ids: vec!["ev<script>".to_string()],
            reason_code: "DERIVED_COMPUTATION".to_string(),
            dimensions: None,
            severity: None,
        }];
        view.skipped = vec![crate::findings::SkippedRule {
            rule_id: "B-KWL-SESSION".to_string(),
            reason_code: "PARTIAL_DATA".to_string(),
            detail: "</td></tr><script>alert(2)</script>".to_string(),
        }];
        let (_nav, section) = history_findings_panel(&view);
        assert!(!section.contains("<script>"), "不得产生可执行标签");
        assert!(!section.contains("</script>"));
        assert!(section.contains("&lt;script&gt;alert(1)&lt;/script&gt;&amp;&#39;"));
        assert!(section.contains("&lt;/td&gt;&lt;/tr&gt;&lt;script&gt;alert(2)"));
        assert!(section.contains("sha&quot;&gt;&lt;script&gt;alert(3)"));
        assert!(section.contains("data-finding=\"B-WAKEUP-STORM-001\""));
        assert!(section.contains("B2 history 异常信号（1 条"));
        assert!(section.contains("ev&lt;script&gt;"), "证据 ID 亦转义");
    }

    fn jbc_diag_for_test(
        rows: Vec<crate::jbc_diagnostics::JbcStopIndex>,
    ) -> crate::jbc_diagnostics::JbcDiagnostics {
        use crate::jbc_diagnostics::{
            JbcCalibration, JbcDiagnostics, JbcEvidenceGrade, JbcMetric, JbcTable, JbcUniverse,
        };
        let mut metrics = BTreeMap::new();
        for (name, num, den, reason) in [
            ("pair_coverage", Some(1), Some(1), None),
            ("completion_validity", Some(1), Some(1), None),
            ("completion_drop_ratio", Some(0), Some(1), None),
            ("stop_reason_share", None, Some(1), Some("no_stop_events")),
            (
                "success_finish_share",
                Some(0),
                Some(1),
                Some("table_unresolved"),
            ),
        ] {
            metrics.insert(
                name.to_string(),
                JbcMetric {
                    num,
                    den,
                    ppm: num.map(|_| 0),
                    zero_denominator_reason: reason.map(str::to_string),
                    metric_kind: "ratio".to_string(),
                    not_applicable_reason: None,
                },
            );
        }
        JbcDiagnostics {
            face: "jbc-diagnostics/v1".to_string(),
            source_id: "src".to_string(),
            report_version: Some(35),
            universe: JbcUniverse {
                pair_records: 1,
                completion_valid_records: 1,
                observed: 1,
                source: 1,
                dropped: 0,
                merged: 0,
            },
            table: JbcTable {
                state: "resolved".to_string(),
                table_id: Some("T12".to_string()),
                k: Some(1),
                reason: None,
                index_set: Some(vec![0]),
            },
            metrics,
            stop_reason_share: rows,
            evidence_grade: JbcEvidenceGrade {
                code_table: "A".to_string(),
                index_mapping: "B".to_string(),
                metrics: "A".to_string(),
            },
            calibration: JbcCalibration {
                state: "uncalibrated".to_string(),
            },
            pair_summary: crate::job_pairs::JobPairsSummary {
                paired: 1,
                ..Default::default()
            },
        }
    }

    /// V11：敌意 table/code/reason/source_id 等一律转义，null 不补 0。
    #[test]
    fn jbc_diagnostics_panel_escapes_hostile_fields_and_preserves_null() {
        let mut diag = jbc_diag_for_test(vec![crate::jbc_diagnostics::JbcStopIndex {
            index: 0,
            count: 0,
            ppm: None,
            code: Some("<script>alert(3)</script>".to_string()),
            name_state: "\"><script>alert(4)</script>".to_string(),
        }]);
        diag.source_id = "\"><script>alert(1)</script>&'".to_string();
        diag.report_version = None;
        diag.table.table_id = Some("<script>alert(2)</script>".to_string());
        diag.table.reason = Some("</td><script>alert(5)</script>".to_string());
        diag.table.index_set = None;
        diag.metrics
            .get_mut("completion_drop_ratio")
            .unwrap()
            .zero_denominator_reason = Some("\"><script>alert(6)</script>".to_string());
        let (nav, section) = jbc_diagnostics_panel(&diag);
        assert_eq!(
            nav,
            "<button data-tab=\"jbc-diagnostics\">JBC Diagnostics</button>"
        );
        assert!(!section.contains("<script>"), "不得产生可执行标签");
        assert!(!section.contains("</script>"));
        assert!(section.contains("&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;&amp;&#39;"));
        assert!(section.contains("&lt;script&gt;alert(2)&lt;/script&gt;"));
        assert!(section.contains("&lt;/td&gt;&lt;script&gt;alert(5)&lt;/script&gt;"));
        assert!(section.contains("&lt;script&gt;alert(3)&lt;/script&gt;"));
        assert!(section.contains("&quot;&gt;&lt;script&gt;alert(4)&lt;/script&gt;"));
        assert!(section.contains("&quot;&gt;&lt;script&gt;alert(6)&lt;/script&gt;"));
        assert!(section.contains("report_version：null"));
        assert!(section.contains("index_set=null"));
        assert!(section.contains("<td>null</td>"), "Option ppm 显示 null");
        assert!(!section.contains("truncated"));
    }

    /// V14：构造 17 行时 HTML 前 16＋total/shown/omitted；AI 仍≤8。
    #[test]
    fn jbc_diagnostics_panel_17_rows_caps_html_16_and_ai_8() {
        let rows: Vec<crate::jbc_diagnostics::JbcStopIndex> = (0..17)
            .map(|i| crate::jbc_diagnostics::JbcStopIndex {
                index: i,
                count: i + 1,
                ppm: Some(i * 10),
                code: Some("CANCELED".to_string()),
                name_state: "resolved".to_string(),
            })
            .collect();
        let mut diag = jbc_diag_for_test(rows);
        diag.pair_summary = crate::job_pairs::JobPairsSummary {
            paired: 2,
            scheduled_only: 3,
            completion_only: 4,
            invalid_only: 5,
            merged_groups: 6,
            dropped_completion_groups: 7,
        };
        let (_nav, section) = jbc_diagnostics_panel(&diag);
        let pair_line = r#"<div class="kv">pair_summary：paired=2 · scheduled_only=3 · completion_only=4 · invalid_only=5 · merged_groups=6 · dropped_completion_groups=7</div>"#;
        let universe_pos = section.find(r#"<div class="kv">universe："#).unwrap();
        let pair_pos = section.find(pair_line).expect("pair_summary 行文案");
        let table_pos = section.find(r#"<div class="kv">table："#).unwrap();
        assert!(
            universe_pos < pair_pos && pair_pos < table_pos,
            "pair_summary 行位置"
        );
        assert_eq!(section.matches("data-jbc-stop-index=\"").count(), 16);
        assert!(section.contains("total=17/shown=16/omitted=1"));
        assert!(!section.contains("truncated"));
        assert!(section.contains("data-jbc-stop-index=\"15\""));
        assert!(!section.contains("data-jbc-stop-index=\"16\""));
        let dto = crate::jbc_diagnostics_view::select_ai(&diag);
        assert_eq!(
            (dto.stop_reason_total, dto.selected_count, dto.omitted_count),
            (17, 8, 9)
        );
    }
}

#[cfg(test)]
mod cpu_frequency_panel_tests {
    use super::*;
    use crate::cpu_frequency::{
        CtfCpuFrequencyView, CtfFrequencyRow, GcfCpuFrequencyView, GcfFrequencyRow,
        CPU_FREQUENCY_FACE, CPU_FREQUENCY_SOURCE_MODE, CTF_METRIC, GCF_METRIC,
    };

    /// V14：敌意 source_id/entity/属性转义，null 不补 0；nav/section 为 P85 约定。
    #[test]
    fn ctf_panel_escapes_hostile_fields_and_preserves_null() {
        let view = CtfCpuFrequencyView {
            face: CPU_FREQUENCY_FACE.to_string(),
            source_mode: CPU_FREQUENCY_SOURCE_MODE.to_string(),
            source_id: "<img src=\"x\">'&".to_string(),
            report_version: Some(35),
            metric: CTF_METRIC.to_string(),
            record_total: 1,
            frequency_row_total: 1,
            rows: vec![CtfFrequencyRow {
                record_id: "rec<x>\"'&".to_string(),
                entity_key: "entity<b>\"'&".to_string(),
                freq_count: 2,
                frequency_index: 1,
                total_time_msec: None,
                screen_off_time_msec: None,
            }],
        };
        let (nav, section) = ctf_cpu_panel(&view);
        assert_eq!(nav, "<button data-tab=\"ctf\">CTF CPU Times</button>");
        assert!(section.contains("<section id=\"tab-ctf\">"));
        assert!(section.contains("source_id：&lt;img src=&quot;x&quot;&gt;&#39;&amp;"));
        assert!(section.contains("data-ctf-record=\"rec&lt;x&gt;&quot;&#39;&amp;\""));
        assert!(section.contains("data-frequency-index=\"1\""));
        assert!(section.contains("entity&lt;b&gt;&quot;&#39;&amp;"));
        assert!(section.contains("<td>null</td><td>null</td>"));
        assert!(!section.contains("<img"));
        assert!(!section.contains("<b>"));
    }

    /// V15：构造 201 行 GCF 视图 → HTML 仅展示 canonical 前 200 行并显示 total/shown/omitted。
    #[test]
    fn gcf_panel_201_rows_caps_html_200() {
        let rows: Vec<GcfFrequencyRow> = (0..201u64)
            .map(|i| GcfFrequencyRow {
                record_id: format!("rec-{i:03}"),
                frequency_index: i,
                freq_khz: 1000 + i as i64,
            })
            .collect();
        let view = GcfCpuFrequencyView {
            face: CPU_FREQUENCY_FACE.to_string(),
            source_mode: CPU_FREQUENCY_SOURCE_MODE.to_string(),
            source_id: "src-gcf".to_string(),
            report_version: Some(35),
            metric: GCF_METRIC.to_string(),
            record_total: 1,
            frequency_row_total: 201,
            rows,
        };
        let (nav, section) = gcf_cpu_panel(&view);
        assert_eq!(nav, "<button data-tab=\"gcf\">GCF CPU Frequency</button>");
        assert!(section.contains("<section id=\"tab-gcf\">"));
        assert_eq!(section.matches("data-gcf-record=\"").count(), 200);
        assert!(section.contains("total=201/shown=200/omitted=1"));
        assert!(section.contains("record_total：1"));
        assert!(section.contains("frequency_row_total：201"));
        assert!(section.contains("data-gcf-record=\"rec-199\""));
        assert!(!section.contains("data-gcf-record=\"rec-200\""));
    }
}

#[cfg(test)]
mod aggregated_wakelock_panel_tests {
    use super::*;
    use crate::aggregated_wakelock::{
        AggregatedWakelockView, AwlRow, AWL_FACE, AWL_METRIC, AWL_SOURCE_MODE,
    };

    /// V14：敌意 source_id/record_id/entity 转义，null 不补 0；nav/section 为 P86 约定。
    #[test]
    fn awl_panel_escapes_hostile_fields_and_preserves_null() {
        let view = AggregatedWakelockView {
            face: AWL_FACE.to_string(),
            source_mode: AWL_SOURCE_MODE.to_string(),
            source_id: "<img src=\"x\">'&".to_string(),
            report_version: Some(35),
            metric: AWL_METRIC.to_string(),
            record_total: 1,
            rows: vec![AwlRow {
                record_id: "rec<x>\"'&".to_string(),
                entity_key: "entity<b>\"'&".to_string(),
                total_time_msec: Some(75),
                bg_time_msec: None,
                evidence: bh_record::json::EvidenceStrengthDto::High,
            }],
        };
        let (nav, section) = awl_panel(&view);
        assert_eq!(
            nav,
            "<button data-tab=\"awl\">AWL Aggregated Wakelock</button>"
        );
        assert!(section.contains("<section id=\"tab-awl\">"));
        assert!(section.contains("source_id：&lt;img src=&quot;x&quot;&gt;&#39;&amp;"));
        assert!(section.contains("data-awl-record=\"rec&lt;x&gt;&quot;&#39;&amp;\""));
        assert!(section.contains("entity&lt;b&gt;&quot;&#39;&amp;"));
        assert!(section.contains("<td>75</td><td>null</td><td>high</td>"));
        assert!(!section.contains("<img"));
        assert!(!section.contains("<b>"));
        assert!(section.contains("不持久化"));
        assert!(section.contains("since reset 聚合而非逐 wakelock"));
        assert!(section.contains("UID 聚合按登记口径"));
        assert!(section.contains("无诊断/真机结论"));
        assert!(!section.contains("truncated"));
    }

    /// V13：构造 201 行 awl 视图 → HTML 仅展示 canonical 前 200 行并显示 total/shown/omitted；
    /// AI 选择仍 ≤8 且 total 不变。
    #[test]
    fn awl_panel_201_rows_caps_html_200() {
        let rows: Vec<AwlRow> = (0..201u64)
            .map(|i| AwlRow {
                record_id: format!("rec-{i:03}"),
                entity_key: format!("package|p|{i}"),
                total_time_msec: Some(1000 + i as i64),
                bg_time_msec: Some(i as i64),
                evidence: bh_record::json::EvidenceStrengthDto::High,
            })
            .collect();
        let view = AggregatedWakelockView {
            face: AWL_FACE.to_string(),
            source_mode: AWL_SOURCE_MODE.to_string(),
            source_id: "src-awl".to_string(),
            report_version: Some(35),
            metric: AWL_METRIC.to_string(),
            record_total: 201,
            rows,
        };
        let (nav, section) = awl_panel(&view);
        assert_eq!(
            nav,
            "<button data-tab=\"awl\">AWL Aggregated Wakelock</button>"
        );
        assert!(section.contains("<section id=\"tab-awl\">"));
        assert_eq!(section.matches("data-awl-record=\"").count(), 200);
        assert!(section.contains("total=201/shown=200/omitted=1"));
        assert!(section.contains("record_total：201"));
        assert!(section.contains("data-awl-record=\"rec-199\""));
        assert!(!section.contains("data-awl-record=\"rec-200\""));
        let dto = crate::aggregated_wakelock::select_awl_ai(&view);
        assert_eq!(
            (dto.record_total, dto.selected_count, dto.omitted_count),
            (201, 8, 193)
        );
        assert_eq!(dto.rows.len(), 8);
    }

    use crate::fgs_wmct::{
        FgsWmctRow, FgsWmctView, FGS_METRIC, FGS_WMCT_FACE, FGS_WMCT_SOURCE_MODE, WMCT_METRIC,
    };

    /// V14：fgs／wmct 敌意 source_id/record_id/entity 转义，null 不补 0；nav/section 约定。
    #[test]
    fn fgs_wmct_panels_escape_hostile_fields_and_preserve_null() {
        let fgs = FgsWmctView {
            face: FGS_WMCT_FACE.to_string(),
            source_mode: FGS_WMCT_SOURCE_MODE.to_string(),
            source_id: "<img src=\"x\">'&".to_string(),
            report_version: Some(35),
            metric: FGS_METRIC.to_string(),
            record_total: 1,
            rows: vec![FgsWmctRow {
                record_id: "rec<x>\"'&".to_string(),
                entity_key: "entity<b>\"'&".to_string(),
                total_time_msec: Some(75),
                count: None,
                evidence: bh_record::json::EvidenceStrengthDto::High,
            }],
        };
        let (nav, section) = fgs_panel(&fgs);
        assert_eq!(
            nav,
            "<button data-tab=\"fgs\">FGS Foreground Service</button>"
        );
        assert!(section.contains("<section id=\"tab-fgs\">"));
        assert!(section.contains("source_id：&lt;img src=&quot;x&quot;&gt;&#39;&amp;"));
        assert!(section.contains("data-fgs-record=\"rec&lt;x&gt;&quot;&#39;&amp;\""));
        assert!(section.contains("entity&lt;b&gt;&quot;&#39;&amp;"));
        assert!(section.contains("<td>75</td><td>null</td><td>high</td>"));
        assert!(!section.contains("<img"));
        assert!(!section.contains("<b>"));
        assert!(section.contains("不持久化"));
        assert!(section.contains("per-uid 聚合按登记口径"));
        assert!(section.contains("区别于 st.procState"));
        assert!(section.contains("AOSP 版本证据按登记口径"));
        assert!(section.contains("无能量/诊断/真机结论"));
        assert!(!section.contains("truncated"));

        let wmct = FgsWmctView {
            face: FGS_WMCT_FACE.to_string(),
            source_mode: FGS_WMCT_SOURCE_MODE.to_string(),
            source_id: "src<\"'&".to_string(),
            report_version: None,
            metric: WMCT_METRIC.to_string(),
            record_total: 1,
            rows: vec![FgsWmctRow {
                record_id: "wrec<x>'&".to_string(),
                entity_key: String::new(),
                total_time_msec: Some(0),
                count: Some(0),
                evidence: bh_record::json::EvidenceStrengthDto::High,
            }],
        };
        let (nav, section) = wmct_panel(&wmct);
        assert_eq!(
            nav,
            "<button data-tab=\"wmct\">WMCT WiFi Multicast</button>"
        );
        assert!(section.contains("<section id=\"tab-wmct\">"));
        assert!(section.contains("source_id：src&lt;&quot;&#39;&amp;"));
        assert!(section.contains("data-wmct-record=\"wrec&lt;x&gt;&#39;&amp;\""));
        assert!(section.contains("<td></td><td>0</td><td>0</td><td>high</td>"));
        assert!(!section.contains("<x>"));
        assert!(section.contains("不持久化"));
        assert!(section.contains("末行替换与 system entity 空串按登记口径"));
        assert!(section.contains("不含逐 uid wmc"));
        assert!(section.contains("无能量/诊断/真机结论"));
        assert!(section.contains("report_version：null"));
        assert!(!section.contains("truncated"));
    }

    /// V13：构造 201 行 fgs／wmct 视图 → HTML 仅展示 canonical 前 200 行并显示
    /// total/shown/omitted；AI 选择仍 ≤8 且 total 不变。
    #[test]
    fn fgs_wmct_panels_201_rows_cap_html_200() {
        for (is_fgs, widget) in [(true, "fgs"), (false, "wmct")] {
            let rows: Vec<FgsWmctRow> = (0..201u64)
                .map(|i| FgsWmctRow {
                    record_id: format!("rec-{i:03}"),
                    entity_key: format!("package|p|{i}"),
                    total_time_msec: Some(1000 + i as i64),
                    count: Some(i as i64),
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                })
                .collect();
            let view = FgsWmctView {
                face: FGS_WMCT_FACE.to_string(),
                source_mode: FGS_WMCT_SOURCE_MODE.to_string(),
                source_id: "src".to_string(),
                report_version: Some(35),
                metric: if is_fgs { FGS_METRIC } else { WMCT_METRIC }.to_string(),
                record_total: 201,
                rows,
            };
            let (nav, section) = if is_fgs {
                fgs_panel(&view)
            } else {
                wmct_panel(&view)
            };
            let attr = format!("data-{widget}-record=\"");
            assert!(nav.contains(&format!("data-tab=\"{widget}\"")));
            assert!(section.contains(&format!("<section id=\"tab-{widget}\">")));
            assert_eq!(section.matches(&attr).count(), 200);
            assert!(section.contains("total=201/shown=200/omitted=1"));
            assert!(section.contains("record_total：201"));
            assert!(section.contains(&format!("{attr}rec-199\"")));
            assert!(!section.contains(&format!("{attr}rec-200\"")));
            let dto = if is_fgs {
                crate::fgs_wmct::select_fgs_ai(&view)
            } else {
                crate::fgs_wmct::select_wmct_ai(&view)
            };
            assert_eq!(
                (dto.record_total, dto.selected_count, dto.omitted_count),
                (201, 8, 193)
            );
            assert_eq!(dto.rows.len(), 8);
        }
    }

    // ── 自适应预算 feedback 闭环（仅超限触发；未超限原路径原字节） ──

    #[test]
    fn thin_frame_buckets_stride_endpoints_and_truncated() {
        let buckets: Vec<serde_json::Value> = (0..1000i64)
            .map(|i| serde_json::json!({"index": i, "start_us": i, "end_us": i + 1, "value": {"float": i as f64}}))
            .collect();
        let mut frame = serde_json::json!({
            "schema_version": "timeline-frame/v1",
            "truncated": false,
            "series": [{"series_id": "s1", "buckets": buckets, "total": {"float": 0.0}, "gaps": []}],
        });
        thin_frame_buckets(&mut frame, 120);
        let b = frame["series"][0]["buckets"].as_array().unwrap();
        assert_eq!(b.len(), 120);
        assert_eq!(b[0]["index"], 0);
        assert_eq!(b[119]["index"], 999);
        assert_eq!(frame["truncated"], true);
        let mut small = serde_json::json!({"truncated": false, "series": [{"series_id": "s", "buckets": [1, 2, 3]}]});
        thin_frame_buckets(&mut small, 120);
        assert_eq!(small["series"][0]["buckets"].as_array().unwrap().len(), 3);
        assert_eq!(small["truncated"], false);
    }

    #[test]
    fn adaptive_vendor_cap_clamp_rounds_and_floor() {
        let mib = 1024 * 1024usize;
        let next = adaptive_vendor_cap(40 * mib, 51 * mib, None, 0).unwrap();
        assert!(next < 64 && next >= 4, "next={next}");
        assert!(next <= 16, "按比例收缩 next={next}");
        assert!(adaptive_vendor_cap(40 * mib, 51 * mib, Some(500), 6).is_none());
        assert!(adaptive_vendor_cap(40 * mib, 51 * mib, Some(4), 1).is_none());
        assert!(adaptive_vendor_cap(40 * mib, 10 * mib, None, 0).is_none());
        assert!(adaptive_vendor_cap(0, 51 * mib, None, 0).is_none());
        let a = adaptive_vendor_cap(40 * mib, 51 * mib, Some(500), 1).unwrap();
        assert!(a < 500, "单调下降 a={a}");
        let b = adaptive_vendor_cap(40 * mib, 51 * mib, Some(500), 1).unwrap();
        assert_eq!(a, b, "确定性");
    }

    #[test]
    fn adaptive_tl_budget_clamp_rounds_and_missing_data() {
        let mib = 1024 * 1024usize;
        let default = 7 * mib;
        let script = format!(
            "<script id=\"timeline-data\" type=\"application/json\">{}</script>",
            "x".repeat(5 * mib)
        );
        // overflow 1MiB → target = 5MiB − 1MiB − 256KiB。
        let next = adaptive_tl_budget(&script, 17 * mib, default, default, 0).unwrap();
        assert_eq!(next, 5 * mib - mib - 256 * 1024);
        // 大超出量 → clamp 到下限 512KiB。
        let next = adaptive_tl_budget(&script, 30 * mib, default, default, 0).unwrap();
        assert_eq!(next, 512 * 1024);
        // 已到下限仍超限 → 无法再收缩。
        assert!(adaptive_tl_budget(&script, 30 * mib, 512 * 1024, default, 1).is_none());
        // 轮数用尽。
        assert!(adaptive_tl_budget(&script, 17 * mib, default, default, 4).is_none());
        // 无 timeline-data（timeline=None）→ 不收缩。
        assert!(adaptive_tl_budget("", 17 * mib, default, default, 0).is_none());
    }

    fn adaptive_temp_dir(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "bh-output-adaptive-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn adaptive_case(tag: &str) -> (std::path::PathBuf, String) {
        use bh_domain::ids::Id32;
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::quality::Quality;
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{Clock, SegmentId};
        let dir = adaptive_temp_dir(tag);
        let scope = AggregationScope::since_charged();
        let source_id = Id32([7; 32]);
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: None,
            entity_key: bh_domain::entity::EntityKey(String::new()),
            record_kind: bh_domain::ids::RecordKind::Aggregate,
            metric_name: "checkin.meta".to_string(),
            scope_key: scope.scope_key(),
            source_id,
            record_id: Id32([1; 32]),
        };
        let rec = bh_record::StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values: std::collections::BTreeMap::new(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        };
        let mut builder = bh_store::CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[rec]).unwrap();
        builder.seal().unwrap();
        // B2/Timeline 身份谓词：case checkin.meta source_id 恰为 1 且等于输入 source_id。
        (dir, source_id.to_hex())
    }

    /// 40,000 行 ×400 字符源明细的大 view（默认预算下 JSON 数 MiB）。
    fn big_timeline_view(
        source_id: &str,
        bh: Option<crate::bh_report_model::BhReportData>,
    ) -> crate::history_timeline::HistoryTimelineView {
        use bh_history_events::model::{Header, VersionGate};
        let mut ctx = crate::history_timeline::TimelineContext::default();
        let big_val = "x".repeat(400);
        for i in 0..40_000i64 {
            ctx.source_events
                .push(crate::history_timeline::TimelineSourceEvent {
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
        ctx.bh_report_data = bh;
        let header = bh_history_events::HistoryEventsLine::Header(Header {
            contract: bh_history_events::CONTRACT.to_string(),
            source_id: source_id.to_string(),
            report_version: 35,
            version_gate: VersionGate {
                min: 35,
                max: 36,
                passed: true,
            },
        });
        crate::history_timeline::build_history_timeline_view_with_context(
            &[header],
            source_id,
            35,
            &ctx,
        )
    }

    /// 以纯 ASCII 双列行膨胀 BhReportData 至约 `approx_json_bytes`（v2 会再渲染一份）。
    fn inflated_bh_data(approx_json_bytes: usize) -> crate::bh_report_model::BhReportData {
        use crate::bh_report_model::*;
        let cell = "a".repeat(512);
        let row_count = (approx_json_bytes / 1050).max(1);
        let rows: Vec<BhRow> = (0..row_count)
            .map(|_| BhRow::new(vec![cell.clone(), cell.clone()]))
            .collect();
        BhReportData {
            system: BhSystemData {
                realtime_text: "21h".into(),
                sections: vec![BhSection {
                    id: "inflated-inline".into(),
                    title: "Inflated Inline:".into(),
                    kind: BhSectionKind::Inline,
                    tables: vec![BhTable {
                        headers: vec!["Name".into(), "Value".into()],
                        rows,
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                sidebar: vec![],
            },
            ..Default::default()
        }
    }

    fn tl_json_slice(html: &str) -> &str {
        const OPEN: &str = "<script id=\"timeline-data\" type=\"application/json\">";
        let start = html.find(OPEN).expect("缺 timeline-data 嵌入块") + OPEN.len();
        let end = html[start..].find("</script>").unwrap() + start;
        &html[start..end]
    }

    fn adaptive_v2_extra<'a>(
        power: &'a crate::power_insights::PowerInsightsView,
    ) -> crate::report_v2::HtmlV2Extra<'a> {
        crate::report_v2::HtmlV2Extra {
            power,
            panel_notes: Vec::new(),
            default_first_tab: Some("power".to_string()),
            timeline_job_pairs: None,
            suspend_chain: None,
            connectivity: None,
        }
    }

    fn adaptive_power_view(source_id: &str) -> crate::power_insights::PowerInsightsView {
        crate::power_insights::build_power_insights(
            &crate::power_insights::PowerInsightsInput {
                raw_records: &[],
                history_records: &[],
                lock_facts: None,
                clear_times_us: &[],
                overflow_time_us: None,
                report_version: Some(35),
                raw_text: None,
                vendor: None,
                power_window: None,
                report_timezone: None,
                extra_packages: &[],
                finding_windows: &[],
                evidence_gate: true,
                source_id,
            },
            &crate::power_insights::PowerInsightsConfig::default(),
        )
    }

    /// 合成 oversized v2（大 bh-report-data 侧车＋大 timeline）：默认路径 >16MiB，
    /// 自适应收缩后导出成功、≤16MiB、含采样注记与截断 notes；刚好不超限场景
    /// 与默认路径逐字节一致且 notes 为空。
    #[test]
    fn adaptive_v2_oversized_shrinks_and_under_limit_byte_identical() {
        let mib = 1024 * 1024usize;
        let (dir, sid) = adaptive_case("v2");
        let case = dir.clone();
        let view0 = big_timeline_view(&sid, None);
        let groups =
            crate::history_timeline::build_stat_groups(CaseReader::open(&case).unwrap().records());
        let j_default = tl_json_slice(
            &crate::history_timeline::timeline_panel_with_job_pairs(&view0, &groups, None)
                .unwrap()
                .data_script,
        )
        .len();
        assert!(
            j_default > 3 * mib,
            "前提：默认 timeline JSON 须足够大（{j_default}）"
        );

        // oversized：目标总长约 18MiB（bh 数据在 v2 计入 script＋渲染两份）。
        let s_over = (18 * mib - j_default) / 2;
        let view_over = big_timeline_view(&sid, Some(inflated_bh_data(s_over)));
        let power = adaptive_power_view(&sid);
        let out_over = dir.join("html-over");
        let (manifest, notes) = export_html_v2_with_notes(
            &case,
            &out_over,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&view_over),
            None,
            adaptive_v2_extra(&power),
        )
        .expect("oversized v2 必须自适应收缩后成功");
        let html = std::fs::read(out_over.join(HTML_REPORT_FILE)).unwrap();
        assert!(html.len() <= crate::history_timeline::MAX_HTML_WITH_HISTORY_BYTES);
        assert_eq!(notes.len(), 1, "收缩成功必须恰有一条截断注记");
        assert!(notes[0].contains("自适应截断"), "notes={notes:?}");
        let html_str = String::from_utf8_lossy(&html);
        assert!(html_str.contains("id=\"tl-sampling-note\""));
        assert!(html_str.contains("源明细按时间均匀抽样嵌入"));
        let j_final = tl_json_slice(&html_str).len();
        assert!(j_final < j_default, "timeline JSON 必须已收缩");
        let payload: serde_json::Value =
            serde_json::from_str(&tl_json_slice(&html_str).replace("\\u003c", "<")).unwrap();
        assert_eq!(payload["meta"]["source_reason"], "byte_limit");
        assert_eq!(payload["meta"]["source_sampled"], true);
        assert!(manifest.output_file_sha256.is_some());

        // 刚好不超限：目标总长约 15MiB；与默认公开入口逐字节一致、notes 为空。
        let s_under = (15 * mib - j_default) / 2;
        let view_under = big_timeline_view(&sid, Some(inflated_bh_data(s_under)));
        let out_a = dir.join("html-under-a");
        let out_b = dir.join("html-under-b");
        export_html_v2(
            &case,
            &out_a,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&view_under),
            None,
            adaptive_v2_extra(&power),
        )
        .unwrap();
        let (_m2, notes2) = export_html_v2_with_notes(
            &case,
            &out_b,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&view_under),
            None,
            adaptive_v2_extra(&power),
        )
        .unwrap();
        let a = std::fs::read(out_a.join(HTML_REPORT_FILE)).unwrap();
        let b = std::fs::read(out_b.join(HTML_REPORT_FILE)).unwrap();
        assert_eq!(a, b, "未超限 v2 必须与默认路径逐字节一致");
        assert!(notes2.is_empty(), "未收缩不得追加注记");
        assert!(a.len() > 14 * mib && a.len() <= 16 * mib, "len={}", a.len());
        let a_str = String::from_utf8_lossy(&a);
        assert_eq!(
            tl_json_slice(&a_str).len(),
            j_default,
            "未超限不得收缩 JSON"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// v1+timeline 共享同一 feedback 闭环：oversized 收缩成功；未超限逐字节一致。
    #[test]
    fn adaptive_v1_oversized_shrinks_and_under_limit_byte_identical() {
        let mib = 1024 * 1024usize;
        let (dir, sid) = adaptive_case("v1");
        let case = dir.clone();
        let view0 = big_timeline_view(&sid, None);
        let groups =
            crate::history_timeline::build_stat_groups(CaseReader::open(&case).unwrap().records());
        let j_default = tl_json_slice(
            &crate::history_timeline::timeline_panel_with_job_pairs(&view0, &groups, None)
                .unwrap()
                .data_script,
        )
        .len();
        assert!(j_default > 3 * mib);

        // v1 只嵌入一份 bh-report-data script：目标总长约 18MiB。
        let s_over = 18 * mib - j_default - mib / 2;
        let view_over = big_timeline_view(&sid, Some(inflated_bh_data(s_over)));
        let out_over = dir.join("html-over");
        let (_m, notes) = export_html_with_views_and_timeline_with_notes(
            &case,
            &out_over,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&view_over),
            None,
        )
        .expect("oversized v1 必须自适应收缩后成功");
        let html = std::fs::read(out_over.join(HTML_REPORT_FILE)).unwrap();
        assert!(html.len() <= crate::history_timeline::MAX_HTML_WITH_HISTORY_BYTES);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("自适应截断"));
        let html_str = String::from_utf8_lossy(&html);
        assert!(html_str.contains("源明细按时间均匀抽样嵌入"));
        assert!(tl_json_slice(&html_str).len() < j_default);

        let s_under = 15 * mib - j_default - mib / 2;
        let view_under = big_timeline_view(&sid, Some(inflated_bh_data(s_under)));
        let out_a = dir.join("html-under-a");
        let out_b = dir.join("html-under-b");
        export_html_with_views_and_timeline(
            &case,
            &out_a,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&view_under),
            None,
        )
        .unwrap();
        let (_m2, notes2) = export_html_with_views_and_timeline_with_notes(
            &case,
            &out_b,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&view_under),
            None,
        )
        .unwrap();
        let a = std::fs::read(out_a.join(HTML_REPORT_FILE)).unwrap();
        let b = std::fs::read(out_b.join(HTML_REPORT_FILE)).unwrap();
        assert_eq!(a, b, "未超限 v1+timeline 必须与默认路径逐字节一致");
        assert!(notes2.is_empty());
        assert!(a.len() > 14 * mib && a.len() <= 16 * mib, "len={}", a.len());
        let a_str = String::from_utf8_lossy(&a);
        assert_eq!(tl_json_slice(&a_str).len(), j_default);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 收缩到下限仍超限 → 保留 ResourceLimit fail-closed（v2 无部分输出目录）。
    #[test]
    fn adaptive_fail_closed_when_floor_still_exceeds() {
        let mib = 1024 * 1024usize;
        let (dir, sid) = adaptive_case("floor");
        let case = dir.clone();
        let view = big_timeline_view(&sid, Some(inflated_bh_data(17 * mib)));
        let power = adaptive_power_view(&sid);
        let out = dir.join("html-floor");
        let err = export_html_v2_with_notes(
            &case,
            &out,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&view),
            None,
            adaptive_v2_extra(&power),
        )
        .expect_err("非 timeline 主体超限必须 fail-closed");
        match err {
            OutputError::ResourceLimit(msg) => {
                // v1 中间检查点或 v2 最终检查点先触发均可（两者都 fail-closed）。
                assert!(
                    msg.contains("html v2 exceeds")
                        || msg.contains("html with history timeline exceeds"),
                    "msg={msg}"
                );
                assert!(
                    msg.contains("adaptive timeline/vendor truncation exhausted"),
                    "msg={msg}"
                );
            }
            other => panic!("期望 ResourceLimit，实际 {other:?}"),
        }
        assert!(!out.exists(), "fail-closed 不得创建输出目录");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
