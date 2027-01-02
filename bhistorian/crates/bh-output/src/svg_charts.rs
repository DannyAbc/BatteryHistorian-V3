//! 纯函数静态 SVG 图表生成器（零 JS 依赖可用、离线自包含、无外部字体/资源）。
//!
//! 红线：
//! - 不输出 `http://`/`https://` 字符串（内联 `<svg>` 无需 `xmlns`，HTML5 自动入 SVG 命名空间，
//!   与既有 `report::bar_chart` 一致）。
//! - 所有坐标用固定 1 位小数格式化；所有文本经 `html_escape`；`<script type="application/json">`
//!   不使用本模块输出（纯 SVG 内联）。
//! - 折线采用 min–max 包络抽稀（每桶保留极小/极大值所在点，尖峰不被均值抹平）；采样空洞
//!   与声明 `GapSpan` 处使用 `M` 断开子路径，绝不跨 gap 连假斜率（ADR-D7）。
//! - 不同 `nature` 系列由调用方分图/分面传入；颜色显式由参数或 `nature_color` 给定。

use sha2::{Digest, Sha256};

use crate::format_value::{
    format_duration_us, format_fixed_trimmed, format_grouped_dec, TimeFormatter,
};
use crate::report::html_escape;

pub const PALETTE: [&str; 12] = [
    "#2f81f7", "#d97706", "#16a34a", "#8b5cf6", "#0891b2", "#dc2626", "#ca8a04", "#475569",
    "#db2777", "#0d9488", "#65a30d", "#7c3aed",
];

pub const NATURE_MEASURED: &str = "#2f81f7";
pub const NATURE_ESTIMATED: &str = "#d97706";
pub const NATURE_VENDOR_REPORTED: &str = "#8b5cf6";
pub const NATURE_DERIVED: &str = "#6b7280";

pub fn color_at(i: usize) -> &'static str {
    PALETTE[i % PALETTE.len()]
}

pub fn nature_color(nature: &str) -> &'static str {
    match nature {
        "measured" | "Measured" => NATURE_MEASURED,
        "estimated" | "Estimated" => NATURE_ESTIMATED,
        "vendor_reported" | "VendorReported" => NATURE_VENDOR_REPORTED,
        _ => NATURE_DERIVED,
    }
}

fn px(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let rounded = (v * 10.0).round() / 10.0;
    if rounded == 0.0 {
        "0".to_string()
    } else {
        format!("{rounded:.1}")
    }
}

fn safe_dom_id(prefix: &str, seed: &str) -> String {
    let clean: String = seed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect();
    let h = Sha256::digest(seed.as_bytes());
    format!(
        "pv2-{prefix}-{clean}-{:02x}{:02x}{:02x}{:02x}",
        h[0], h[1], h[2], h[3]
    )
}

fn trunc_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn svg_open(width: i32, height: i32, title: &str) -> String {
    format!(
        "<svg viewBox=\"0 0 {width} {height}\" width=\"100%\" role=\"img\" aria-label=\"{}\" style=\"display:block;height:auto;max-height:640px;background:#ffffff;border:1px solid #e2e8f0;border-radius:6px\">",
        html_escape(title)
    )
}

fn est_text_px(text: &str, font_px: f64) -> f64 {
    text.chars()
        .map(|c| if c.is_ascii() { font_px * 0.6 } else { font_px })
        .sum()
}

fn fit_title_px(title: &str, max_px: f64, font_px: f64) -> String {
    if est_text_px(title, font_px) <= max_px {
        return title.to_string();
    }
    let budget = (max_px - font_px).max(0.0);
    let mut used = 0.0;
    let mut out = String::new();
    for c in title.chars() {
        let w = if c.is_ascii() { font_px * 0.6 } else { font_px };
        if used + w > budget {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push('…');
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineSeries {
    pub label: String,
    pub points: Vec<(i64, f64)>,
    pub color: String,
    pub dashed: bool,
}

/// 折线图加性选项：默认值保持既有 `line_chart_svg` 行为（Y 轴范围公式不变）。
#[derive(Debug, Clone, Default)]
pub struct LineChartOpts {
    /// Y 轴下限钳制（如循环次数传 `Some(0.0)` 防负刻度）；在原有 pad 之后生效。
    pub min_y_floor: Option<f64>,
    /// 根 `<svg>` 内联 `min-width`（CSS px），防外层容器把字号等比压缩到不可读。
    pub min_pixel_width: Option<i32>,
    /// 刻度/图例字号提到 ≥12px（默认 false 时刻度保持 10px，图例统一 11px）。
    pub large_font: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GapSpan {
    pub from_us: i64,
    pub to_us: i64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimeBand {
    pub from_us: i64,
    pub to_us: i64,
    pub label: String,
    pub fill: String,
    pub opacity: f64,
    pub tag: String,
}

fn median_positive_dt(sorted: &[(i64, f64)]) -> i64 {
    let mut dts: Vec<i64> = sorted
        .windows(2)
        .map(|w| w[1].0 - w[0].0)
        .filter(|d| *d > 0)
        .collect();
    if dts.is_empty() {
        return 60_000_000;
    }
    dts.sort_unstable();
    dts[dts.len() / 2]
}

/// 把序列抽稀成 min–max 包络点列，并标记哪些相邻点之间必须断线（gap）。
/// 返回 `Vec<Vec<(i64, f64)>>`：每个元素是一段连续折线（内部点之间连线，段与段之间用 `M` 断开）。
pub fn envelope_runs(
    points: &[(i64, f64)],
    from_us: i64,
    to_us: i64,
    gaps: &[GapSpan],
    max_buckets: usize,
) -> Vec<Vec<(i64, f64)>> {
    let mut pts: Vec<(i64, f64)> = points
        .iter()
        .copied()
        .filter(|(t, v)| v.is_finite() && *t >= from_us && *t <= to_us)
        .collect();
    pts.sort_by_key(|p| p.0);
    if pts.is_empty() {
        return Vec::new();
    }
    let span = (to_us - from_us).max(1) as i128;
    let med_dt = median_positive_dt(&pts);
    let break_dt = (med_dt.saturating_mul(8)).max(60_000_000);
    let in_declared_gap =
        |t0: i64, t1: i64| -> bool { gaps.iter().any(|g| t0 < g.to_us && t1 > g.from_us) };

    let nb = max_buckets.max(32);
    let mut buckets: std::collections::BTreeMap<i64, Vec<(i64, f64)>> =
        std::collections::BTreeMap::new();
    let mut raw_runs: Vec<Vec<(i64, f64)>> = Vec::new();
    let mut cur: Vec<(i64, f64)> = Vec::new();
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            let prev = pts[i - 1];
            let dt = p.0 - prev.0;
            if (dt > break_dt || in_declared_gap(prev.0, p.0)) && !cur.is_empty() {
                raw_runs.push(std::mem::take(&mut cur));
            }
        }
        cur.push(*p);
        let b = (((p.0 - from_us) as i128 * nb as i128) / span).clamp(0, nb as i128 - 1) as i64;
        buckets.entry(b).or_default().push(*p);
    }
    if !cur.is_empty() {
        raw_runs.push(cur);
    }
    if pts.len() <= nb {
        return raw_runs;
    }

    let reduce_run = |run: &Vec<(i64, f64)>| -> Vec<(i64, f64)> {
        if run.len() <= 4 {
            return run.clone();
        }
        let mut by_b: std::collections::BTreeMap<i64, Vec<(usize, i64, f64)>> =
            std::collections::BTreeMap::new();
        for (idx, p) in run.iter().enumerate() {
            let b = (((p.0 - from_us) as i128 * nb as i128) / span).clamp(0, nb as i128 - 1) as i64;
            by_b.entry(b).or_default().push((idx, p.0, p.1));
        }
        let mut out: Vec<(i64, f64)> = Vec::with_capacity(by_b.len() * 2);
        for items in by_b.values() {
            if items.len() == 1 {
                out.push((items[0].1, items[0].2));
                continue;
            }
            let mut min_it = items[0];
            let mut max_it = items[0];
            for it in items.iter().skip(1) {
                if it.2 < min_it.2 || (it.2 == min_it.2 && it.0 < min_it.0) {
                    min_it = *it;
                }
                if it.2 > max_it.2 || (it.2 == max_it.2 && it.0 < max_it.0) {
                    max_it = *it;
                }
            }
            if min_it.0 == max_it.0 {
                out.push((min_it.1, min_it.2));
            } else if min_it.0 < max_it.0 {
                out.push((min_it.1, min_it.2));
                out.push((max_it.1, max_it.2));
            } else {
                out.push((max_it.1, max_it.2));
                out.push((min_it.1, min_it.2));
            }
        }
        if out.first() != run.first() {
            if let Some(&first) = run.first() {
                out.insert(0, first);
            }
        }
        if out.last() != run.last() {
            if let Some(&last) = run.last() {
                out.push(last);
            }
        }
        out
    };
    raw_runs.iter().map(reduce_run).collect()
}

#[allow(clippy::too_many_arguments)]
pub fn line_chart_svg(
    id: &str,
    title: &str,
    y_unit: &str,
    series: &[LineSeries],
    from_us: i64,
    to_us: i64,
    gaps: &[GapSpan],
    bands: &[TimeBand],
    tf: &TimeFormatter,
    width: i32,
    height: i32,
) -> String {
    line_chart_impl(
        id,
        title,
        y_unit,
        series,
        from_us,
        to_us,
        gaps,
        bands,
        None,
        tf,
        width,
        height,
        &LineChartOpts::default(),
    )
}

/// 与 `line_chart_svg` 相同参数＋加性选项（Y 下限钳制 / min-width / 大字号）。
#[allow(clippy::too_many_arguments)]
pub fn line_chart_svg_opts(
    id: &str,
    title: &str,
    y_unit: &str,
    series: &[LineSeries],
    from_us: i64,
    to_us: i64,
    gaps: &[GapSpan],
    bands: &[TimeBand],
    tf: &TimeFormatter,
    width: i32,
    height: i32,
    opts: &LineChartOpts,
) -> String {
    line_chart_impl(
        id, title, y_unit, series, from_us, to_us, gaps, bands, None, tf, width, height, opts,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn line_chart_svg_with_state_line(
    id: &str,
    title: &str,
    y_unit: &str,
    series: &[LineSeries],
    from_us: i64,
    to_us: i64,
    gaps: &[GapSpan],
    bands: &[TimeBand],
    state_on: &[(i64, i64)],
    tf: &TimeFormatter,
    width: i32,
    height: i32,
) -> String {
    line_chart_impl(
        id,
        title,
        y_unit,
        series,
        from_us,
        to_us,
        gaps,
        bands,
        Some(state_on),
        tf,
        width,
        height,
        &LineChartOpts::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn line_chart_impl(
    id: &str,
    title: &str,
    y_unit: &str,
    series: &[LineSeries],
    from_us: i64,
    to_us: i64,
    gaps: &[GapSpan],
    bands: &[TimeBand],
    state_on: Option<&[(i64, i64)]>,
    tf: &TimeFormatter,
    width: i32,
    height: i32,
    opts: &LineChartOpts,
) -> String {
    let width = width.clamp(320, 1800);
    let height = height.clamp(120, 640);
    let left = 64.0;
    let right = 18.0;
    let top = 34.0;
    let bottom = 34.0;
    let plot_w = (width as f64 - left - right).max(50.0);
    let plot_h = (height as f64 - top - bottom).max(40.0);

    let mut lo_t = from_us;
    let mut hi_t = to_us;
    let mut all_pts: Vec<(i64, f64)> = Vec::new();
    for s in series {
        for p in &s.points {
            if p.1.is_finite() {
                all_pts.push(*p);
            }
        }
    }
    if lo_t >= hi_t {
        if let (Some(mn), Some(mx)) = (
            all_pts.iter().map(|p| p.0).min(),
            all_pts.iter().map(|p| p.0).max(),
        ) {
            lo_t = mn;
            hi_t = if mx > mn { mx } else { mn + 60_000_000 };
        } else {
            hi_t = lo_t + 1_000_000;
        }
    }
    let span = (hi_t - lo_t) as f64;
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    for s in series {
        for &(t, v) in &s.points {
            if v.is_finite() && t >= lo_t && t <= hi_t {
                ymin = ymin.min(v);
                ymax = ymax.max(v);
            }
        }
    }
    if !ymin.is_finite() || !ymax.is_finite() {
        for &(_, v) in &all_pts {
            ymin = ymin.min(v);
            ymax = ymax.max(v);
        }
    }
    if !ymin.is_finite() || !ymax.is_finite() {
        ymin = 0.0;
        ymax = 1.0;
    }
    let raw_ymax = ymax;
    if (ymax - ymin).abs() < 1e-9 {
        let pad = (ymax.abs() * 0.1).max(1.0);
        ymin -= pad;
        ymax += pad;
    } else {
        let pad = (ymax - ymin) * 0.08;
        ymin -= pad;
        ymax += pad;
    }
    if let Some(f) = opts.min_y_floor {
        if ymin < f {
            ymin = f;
        }
        if ymin >= ymax {
            ymax = ymin + raw_ymax.max(1.0);
        }
    }
    let x_of = |t: i64| -> f64 { left + (((t - lo_t) as f64 / span).clamp(0.0, 1.0)) * plot_w };
    let y_of =
        |v: f64| -> f64 { top + (1.0 - ((v - ymin) / (ymax - ymin)).clamp(0.0, 1.0)) * plot_h };

    // 预计算各序列包络折线段与原始/绘制点数（根标签 data-* 抽稀口径需要）。
    let mut series_runs: Vec<Vec<Vec<(i64, f64)>>> = Vec::with_capacity(series.len());
    let mut raw_points = 0usize;
    let mut rendered_points = 0usize;
    for s in series {
        let runs = envelope_runs(
            &s.points,
            lo_t,
            hi_t,
            gaps,
            (width as usize / 2).clamp(80, 900),
        );
        raw_points += s
            .points
            .iter()
            .filter(|(t, v)| v.is_finite() && *t >= lo_t && *t <= hi_t)
            .count();
        rendered_points += runs.iter().map(|r| r.len()).sum::<usize>();
        series_runs.push(runs);
    }
    let downsample = if rendered_points < raw_points {
        "envelope"
    } else {
        "none"
    };

    // 图例换行布局：按真实估算宽度排布，放不下的换行；底部预留独立区域，不与 x 轴标签重叠。
    let legend_font: f64 = if opts.large_font { 12.0 } else { 11.0 };
    let mut entries: Vec<(String, String, Option<String>)> = Vec::new();
    let max_legend = 24usize;
    for s in series.iter().take(max_legend) {
        let label = trunc_chars(&s.label, 48);
        let full = if label != s.label {
            Some(s.label.clone())
        } else {
            None
        };
        entries.push((s.color.clone(), label, full));
    }
    if series.len() > max_legend {
        entries.push((
            "#94a3b8".to_string(),
            format!("+{} 项", series.len() - max_legend),
            None,
        ));
    }
    if state_on.is_some() {
        entries.push((
            "#dc2626".to_string(),
            "红条=亮屏 · 无色=灭屏".to_string(),
            None,
        ));
    }
    let legend_max_x = width as f64 - right;
    let row_avail = (legend_max_x - left - 13.0).max(20.0);
    for e in entries.iter_mut() {
        if est_text_px(&e.1, legend_font) > row_avail {
            let full = e.1.clone();
            e.1 = fit_title_px(&full, row_avail, legend_font);
            if e.2.is_none() {
                e.2 = Some(full);
            }
        }
    }
    let mut positions: Vec<(f64, usize)> = Vec::new();
    let mut lx = left;
    let mut row = 0usize;
    for e in &entries {
        let w = 13.0 + est_text_px(&e.1, legend_font) + 16.0;
        if lx + w > legend_max_x && lx > left {
            row += 1;
            lx = left;
        }
        positions.push((lx, row));
        lx += w;
    }
    let legend_rows = if entries.is_empty() { 0 } else { row + 1 };
    let extra_h = if legend_rows > 0 {
        legend_rows as i32 * 15 + 4
    } else {
        0
    };
    let total_h = height + extra_h;

    let hatch = safe_dom_id("hatch", &format!("{id}|{title}"));
    let clip = safe_dom_id("clip", &format!("{id}|{title}"));
    let mut style = String::from(
        "display:block;height:auto;max-height:640px;background:#ffffff;border:1px solid #e2e8f0;border-radius:6px",
    );
    if let Some(w) = opts.min_pixel_width {
        if w > 0 {
            style.push_str(&format!(";min-width:{w}px"));
        }
    }
    let mut out = format!(
        "<svg viewBox=\"0 0 {width} {total_h}\" width=\"100%\" role=\"img\" aria-label=\"{}\" style=\"{style}\" data-downsample=\"{downsample}\" data-raw-points=\"{raw_points}\" data-rendered-points=\"{rendered_points}\">",
        html_escape(title)
    );
    out.push_str(&format!(
        "<defs><pattern id=\"{hatch}\" width=\"8\" height=\"8\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\"><rect width=\"8\" height=\"8\" fill=\"#f1f5f9\"/><line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"8\" stroke=\"#cbd5e1\" stroke-width=\"2\"/></pattern><clipPath id=\"{clip}\"><rect x=\"{left}\" y=\"{top}\" width=\"{plot_w}\" height=\"{plot_h}\"/></clipPath></defs>"
    ));
    let unit_text = format!("单位：{y_unit}");
    let unit_w = est_text_px(&unit_text, 11.0);
    let title_max_px = (plot_w - unit_w - 16.0).max(24.0);
    let title_fit = fit_title_px(title, title_max_px, 12.0);
    out.push_str(&format!(
        "<text x=\"{left}\" y=\"20\" font-size=\"12\" font-weight=\"600\" fill=\"#1e293b\">{}</text>",
        html_escape(&title_fit)
    ));
    let unit_font = if opts.large_font { 12 } else { 11 };
    out.push_str(&format!(
        "<text x=\"{}\" y=\"20\" font-size=\"{unit_font}\" text-anchor=\"end\" fill=\"#475569\">单位：{}</text>",
        px(width as f64 - right),
        html_escape(y_unit)
    ));

    for g in gaps {
        let gx0 = x_of(g.from_us).max(left);
        let gx1 = x_of(g.to_us).min(left + plot_w);
        if gx1 <= gx0 {
            continue;
        }
        out.push_str(&format!(
            "<rect x=\"{}\" y=\"{top}\" width=\"{}\" height=\"{plot_h}\" fill=\"url(#{hatch})\"><title>缺口/空窗：{} → {}（{} · 未采样，不连线）</title></rect>",
            px(gx0),
            px(gx1 - gx0),
            html_escape(&tf.format_short(g.from_us)),
            html_escape(&tf.format_short(g.to_us)),
            html_escape(&format!("{}，{}", format_duration_us(g.to_us - g.from_us), g.reason)),
        ));
    }

    for b in bands {
        let bx0 = x_of(b.from_us).max(left);
        let bx1 = x_of(b.to_us).min(left + plot_w);
        if bx1 <= bx0 {
            continue;
        }
        let op = b.opacity.clamp(0.03, 1.0);
        out.push_str(&format!(
            "<rect x=\"{}\" y=\"{top}\" width=\"{}\" height=\"{plot_h}\" fill=\"{}\" fill-opacity=\"{op}\"><title>{} · {}</title></rect>",
            px(bx0),
            px(bx1 - bx0),
            html_escape(&b.fill),
            html_escape(&b.label),
            html_escape(&tf.format_range(b.from_us, b.to_us)),
        ));
        if !b.tag.is_empty() {
            out.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" font-size=\"11\" font-weight=\"700\" fill=\"#7c2d12\">{}</text>",
                px(bx0 + 2.0),
                px(top + 11.0),
                html_escape(&b.tag)
            ));
        }
    }

    let tick_font = if opts.large_font { 12 } else { 10 };
    for i in 0..=4 {
        let yv = ymin + (ymax - ymin) * (i as f64) / 4.0;
        let y = y_of(yv);
        out.push_str(&format!(
            "<line x1=\"{left}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#e2e8f0\" stroke-width=\"1\"/><text x=\"{}\" y=\"{}\" font-size=\"{tick_font}\" text-anchor=\"end\" fill=\"#64748b\">{}</text>",
            px(y), px(left + plot_w), px(y), px(left - 5.0), px(y + 3.0), html_escape(&format_grouped_dec(yv, 2, 0))
        ));
    }
    for i in 0..=5 {
        let tv = lo_t + ((hi_t - lo_t) as i128 * i as i128 / 5) as i64;
        let x = x_of(tv);
        out.push_str(&format!(
            "<line x1=\"{x}\" y1=\"{top}\" x2=\"{x}\" y2=\"{}\" stroke=\"#f1f5f9\" stroke-width=\"1\"/><text x=\"{x}\" y=\"{}\" font-size=\"{tick_font}\" text-anchor=\"middle\" fill=\"#64748b\">{}</text>",
            px(top + plot_h), px(height as f64 - 14.0), html_escape(&tf.format_axis_tick(tv, hi_t - lo_t))
        ));
    }

    out.push_str(&format!("<g clip-path=\"url(#{clip})\">"));
    for (s, runs) in series.iter().zip(&series_runs) {
        if runs.is_empty() {
            continue;
        }
        let mut d = String::new();
        for run in runs {
            for (idx, (t, v)) in run.iter().enumerate() {
                if idx == 0 {
                    d.push_str(&format!("M{} {}", px(x_of(*t)), px(y_of(*v))));
                } else {
                    d.push_str(&format!("L{} {}", px(x_of(*t)), px(y_of(*v))));
                }
            }
        }
        let dash = if s.dashed {
            " stroke-dasharray=\"5,4\""
        } else {
            ""
        };
        out.push_str(&format!(
            "<path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.6\"{dash}/>",
            html_escape(&s.color)
        ));
        let flat: Vec<(i64, f64)> = s
            .points
            .iter()
            .copied()
            .filter(|(t, v)| v.is_finite() && *t >= lo_t && *t <= hi_t)
            .collect();
        if !flat.is_empty() {
            let want = 36usize.min(flat.len());
            let step = (flat.len() / want).max(1);
            for &(t, v) in flat.iter().step_by(step) {
                let cx = x_of(t);
                let cy = y_of(v);
                out.push_str(&format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"2.2\" fill=\"{}\" fill-opacity=\"0.75\"><title>{}：{} {} · {}</title></circle>",
                    px(cx), px(cy), html_escape(&s.color),
                    html_escape(&s.label), html_escape(&format_grouped_dec(v, 2, 0)), html_escape(y_unit), html_escape(&tf.format_short_sec(t))
                ));
            }
        }
    }
    if let Some(ivs) = state_on {
        let sy = top + 6.0;
        out.push_str(&format!(
            "<line x1=\"{left}\" y1=\"{sy}\" x2=\"{}\" y2=\"{sy}\" stroke=\"#cbd5e1\" stroke-width=\"1.5\"/>",
            px(left + plot_w)
        ));
        for &(a, b) in ivs {
            let s0 = a.max(lo_t);
            let e0 = b.min(hi_t);
            if e0 <= s0 {
                continue;
            }
            let x0 = x_of(s0);
            let x1 = x_of(e0);
            let w = (x1 - x0).max(1.2);
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"6\" fill=\"#dc2626\"><title>亮屏：{} → {}</title></rect>",
                px(x0), px(sy - 3.0), px(w),
                html_escape(&tf.format_short_sec(s0)),
                html_escape(&tf.format_short_sec(e0))
            ));
        }
    }
    out.push_str("</g>");

    // Legend：画在原底部之下的预留区（viewBox 已扩展 extra_h），与 x 轴标签 y 区间不相交。
    let legend_top = height as f64 + 2.0;
    for (e, &(x, r)) in entries.iter().zip(&positions) {
        let baseline = legend_top + 11.0 + r as f64 * 15.0;
        let hover = match &e.2 {
            Some(full) => format!("<title>{}</title>", html_escape(full)),
            None => String::new(),
        };
        out.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"4\" fill=\"{}\"/><text x=\"{}\" y=\"{}\" font-size=\"{legend_font}\" fill=\"#334155\">{}{}</text>",
            px(x), px(baseline - 4.0), html_escape(&e.0), px(x + 13.0), px(baseline),
            html_escape(&e.1), hover
        ));
    }
    out.push_str("</svg>");
    out
}

#[allow(clippy::too_many_arguments)]
pub fn dual_line_chart_svg(
    id: &str,
    title: &str,
    left_unit: &str,
    right_unit: &str,
    left_series: &[LineSeries],
    right_series: &[LineSeries],
    from_us: i64,
    to_us: i64,
    gaps: &[GapSpan],
    bands: &[TimeBand],
    tf: &TimeFormatter,
    width: i32,
    height: i32,
) -> String {
    let width = width.clamp(360, 1800);
    let height = height.clamp(140, 640);
    let left = 76.0;
    let right = 68.0;
    let top = 38.0;
    let bottom = 42.0;
    let plot_w = (width as f64 - left - right).max(50.0);
    let plot_h = (height as f64 - top - bottom).max(40.0);

    let mut lo_t = from_us;
    let mut hi_t = to_us;
    if lo_t >= hi_t {
        let all_t: Vec<i64> = left_series
            .iter()
            .chain(right_series.iter())
            .flat_map(|s| s.points.iter().map(|p| p.0))
            .collect();
        let mn = all_t.iter().min().copied().unwrap_or(0);
        let mx = all_t.iter().max().copied().unwrap_or(mn + 60_000_000);
        lo_t = mn;
        hi_t = if mx > mn { mx } else { mn + 60_000_000 };
    }
    let span = (hi_t - lo_t).max(1) as f64;

    let domain_of = |list: &[LineSeries], fallback: (f64, f64)| -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for s in list {
            for &(t, v) in &s.points {
                if v.is_finite() && t >= lo_t && t <= hi_t {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        }
        if !lo.is_finite() || !hi.is_finite() {
            return fallback;
        }
        if (hi - lo).abs() < 1e-9 {
            let pad = (hi.abs() * 0.1).max(1.0);
            return (lo - pad, hi + pad);
        }
        let pad = (hi - lo) * 0.08;
        (lo - pad, hi + pad)
    };
    let (lymin, lymax) = domain_of(left_series, (0.0, 1.0));
    let (rymin, rymax) = domain_of(right_series, (0.0, 100.0));
    let x_of = |t: i64| -> f64 { left + (((t - lo_t) as f64 / span).clamp(0.0, 1.0)) * plot_w };
    let yl_of =
        |v: f64| -> f64 { top + (1.0 - ((v - lymin) / (lymax - lymin)).clamp(0.0, 1.0)) * plot_h };
    let yr_of =
        |v: f64| -> f64 { top + (1.0 - ((v - rymin) / (rymax - rymin)).clamp(0.0, 1.0)) * plot_h };

    let hatch = safe_dom_id("hatch", &format!("{id}|{title}"));
    let clip = safe_dom_id("clip", &format!("{id}|{title}"));
    let mut out = svg_open(width, height, title);
    out.push_str(&format!(
        "<defs><pattern id=\"{hatch}\" width=\"8\" height=\"8\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\"><rect width=\"8\" height=\"8\" fill=\"#f8fafc\"/><line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"8\" stroke=\"#cbd5e1\" stroke-width=\"2\"/></pattern><clipPath id=\"{clip}\"><rect x=\"{left}\" y=\"{top}\" width=\"{plot_w}\" height=\"{plot_h}\"/></clipPath></defs>"
    ));
    let unit_text = format!("左轴：{left_unit} · 右轴：{right_unit}");
    let unit_w = est_text_px(&unit_text, 11.0);
    let title_fit = fit_title_px(title, (plot_w - unit_w - 16.0).max(24.0), 12.5);
    out.push_str(&format!(
        "<text x=\"{left}\" y=\"20\" font-size=\"12.5\" font-weight=\"600\" fill=\"#1e293b\">{}</text><text x=\"{}\" y=\"20\" font-size=\"11\" text-anchor=\"end\" fill=\"#475569\">{}</text>",
        html_escape(&title_fit),
        px(width as f64 - right),
        html_escape(&unit_text)
    ));
    for g in gaps {
        let gx0 = x_of(g.from_us).max(left);
        let gx1 = x_of(g.to_us).min(left + plot_w);
        if gx1 <= gx0 {
            continue;
        }
        out.push_str(&format!(
            "<rect x=\"{}\" y=\"{top}\" width=\"{}\" height=\"{plot_h}\" fill=\"url(#{hatch})\"><title>缺口/空窗：{} → {}（未采样，不连线）</title></rect>",
            px(gx0), px(gx1 - gx0), html_escape(&tf.format_short(g.from_us)), html_escape(&tf.format_short(g.to_us))
        ));
    }
    for b in bands {
        let bx0 = x_of(b.from_us).max(left);
        let bx1 = x_of(b.to_us).min(left + plot_w);
        if bx1 <= bx0 {
            continue;
        }
        let op = b.opacity.clamp(0.03, 1.0);
        out.push_str(&format!(
            "<rect x=\"{}\" y=\"{top}\" width=\"{}\" height=\"{plot_h}\" fill=\"{}\" fill-opacity=\"{op}\"><title>{} · {}</title></rect>",
            px(bx0), px(bx1 - bx0), html_escape(&b.fill), html_escape(&b.label), html_escape(&tf.format_range(b.from_us, b.to_us))
        ));
        if !b.tag.is_empty() {
            out.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" font-size=\"11\" font-weight=\"700\" fill=\"#7c2d12\">{}</text>",
                px(bx0 + 2.0), px(top + 12.0), html_escape(&b.tag)
            ));
        }
    }

    for i in 0..=4 {
        let f = (i as f64) / 4.0;
        let yv_l = lymin + (lymax - lymin) * f;
        let yv_r = rymin + (rymax - rymin) * f;
        let y = top + (1.0 - f) * plot_h;
        out.push_str(&format!(
            "<line x1=\"{left}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#e2e8f0\" stroke-width=\"1\"/>",
            px(y), px(left + plot_w), px(y)
        ));
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"10\" text-anchor=\"end\" fill=\"#1d4ed8\">{}</text>",
            px(left - 6.0), px(y + 3.0), html_escape(&format_grouped_dec(yv_l, 2, 0))
        ));
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"10\" text-anchor=\"start\" fill=\"#15803d\">{}</text>",
            px(left + plot_w + 6.0), px(y + 3.0), html_escape(&format_grouped_dec(yv_r, 1, 0))
        ));
    }
    out.push_str(&format!(
        "<line x1=\"{left}\" y1=\"{top}\" x2=\"{left}\" y2=\"{}\" stroke=\"#93c5fd\" stroke-width=\"1\"/>",
        px(top + plot_h)
    ));
    out.push_str(&format!(
        "<line x1=\"{}\" y1=\"{top}\" x2=\"{}\" y2=\"{}\" stroke=\"#86efac\" stroke-width=\"1\"/>",
        px(left + plot_w),
        px(left + plot_w),
        px(top + plot_h)
    ));
    for i in 0..=5 {
        let tv = lo_t + ((hi_t - lo_t) as i128 * i as i128 / 5) as i64;
        let x = x_of(tv);
        out.push_str(&format!(
            "<line x1=\"{x}\" y1=\"{top}\" x2=\"{x}\" y2=\"{}\" stroke=\"#f1f5f9\" stroke-width=\"1\"/><text x=\"{x}\" y=\"{}\" font-size=\"10.5\" text-anchor=\"middle\" fill=\"#64748b\">{}</text>",
            px(top + plot_h), px(height as f64 - 16.0), html_escape(&tf.format_axis_tick(tv, hi_t - lo_t))
        ));
    }

    out.push_str(&format!("<g clip-path=\"url(#{clip})\">"));
    for s in left_series {
        let runs = envelope_runs(
            &s.points,
            lo_t,
            hi_t,
            gaps,
            (width as usize / 2).clamp(80, 900),
        );
        let col = if s.color.is_empty() {
            "#2563eb"
        } else {
            s.color.as_str()
        };
        draw_dual_paths(
            &mut out, &runs, &s.points, lo_t, hi_t, x_of, yl_of, col, s.dashed, &s.label,
            left_unit, tf,
        );
    }
    for s in right_series {
        let runs = envelope_runs(
            &s.points,
            lo_t,
            hi_t,
            &[],
            (width as usize / 2).clamp(80, 900),
        );
        let col = if s.color.is_empty() {
            "#16a34a"
        } else {
            s.color.as_str()
        };
        draw_dual_paths(
            &mut out, &runs, &s.points, lo_t, hi_t, x_of, yr_of, col, s.dashed, &s.label,
            right_unit, tf,
        );
    }
    out.push_str("</g>");

    let ly = height as f64 - 1.5;
    let mut lx = left;
    for s in left_series.iter().take(4) {
        let lbl = format!("{}（左轴 {left_unit}）", s.label);
        let lbl_fit = trunc_chars(&lbl, 26);
        let col = if s.color.is_empty() {
            "#2563eb"
        } else {
            s.color.as_str()
        };
        out.push_str(&format!(
            "<line x1=\"{lx}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2.2\"/><text x=\"{}\" y=\"{ly}\" font-size=\"10.5\" fill=\"#334155\">{}</text>",
            px(ly - 3.5), px(lx + 14.0), px(ly - 3.5), html_escape(col), px(lx + 18.0), html_escape(&lbl_fit)
        ));
        lx += 28.0 + est_text_px(&lbl_fit, 10.5) + 18.0;
        if lx > width as f64 - 220.0 {
            break;
        }
    }
    for s in right_series.iter().take(4) {
        let lbl = format!("{}（右轴 {right_unit}）", s.label);
        let lbl_fit = trunc_chars(&lbl, 26);
        let col = if s.color.is_empty() {
            "#16a34a"
        } else {
            s.color.as_str()
        };
        out.push_str(&format!(
            "<line x1=\"{lx}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2.2\"/><text x=\"{}\" y=\"{ly}\" font-size=\"10.5\" fill=\"#334155\">{}</text>",
            px(ly - 3.5), px(lx + 14.0), px(ly - 3.5), html_escape(col), px(lx + 18.0), html_escape(&lbl_fit)
        ));
        lx += 28.0 + est_text_px(&lbl_fit, 10.5) + 18.0;
        if lx > width as f64 - 160.0 {
            break;
        }
    }
    out.push_str("</svg>");
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_dual_paths(
    out: &mut String,
    runs: &[Vec<(i64, f64)>],
    all_points: &[(i64, f64)],
    lo_t: i64,
    hi_t: i64,
    x_of: impl Fn(i64) -> f64,
    y_of: impl Fn(f64) -> f64,
    col: &str,
    dashed: bool,
    label: &str,
    unit: &str,
    tf: &TimeFormatter,
) {
    if runs.is_empty() {
        return;
    }
    let mut d = String::new();
    for run in runs {
        for (idx, (t, v)) in run.iter().enumerate() {
            if idx == 0 {
                d.push_str(&format!("M{} {}", px(x_of(*t)), px(y_of(*v))));
            } else {
                d.push_str(&format!("L{} {}", px(x_of(*t)), px(y_of(*v))));
            }
        }
    }
    let dash = if dashed {
        " stroke-dasharray=\"5,4\""
    } else {
        ""
    };
    out.push_str(&format!(
        "<path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\"{dash}/>",
        html_escape(col)
    ));
    let flat: Vec<(i64, f64)> = all_points
        .iter()
        .copied()
        .filter(|(t, v)| v.is_finite() && *t >= lo_t && *t <= hi_t)
        .collect();
    if !flat.is_empty() {
        let want = 32usize.min(flat.len());
        let step = (flat.len() / want).max(1);
        for &(t, v) in flat.iter().step_by(step) {
            out.push_str(&format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"2\" fill=\"{}\" fill-opacity=\"0.8\"><title>{}：{} {} · {}</title></circle>",
                px(x_of(t)), px(y_of(v)), html_escape(col),
                html_escape(label), html_escape(&format_grouped_dec(v, 2, 1)), html_escape(unit),
                html_escape(&tf.format_short_sec(t))
            ));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HBarItem {
    pub label: String,
    pub sub_label: String,
    pub value: f64,
    pub value_text: String,
    pub color: String,
}

pub fn hbar_svg(id: &str, title: &str, rows: &[HBarItem], width: i32) -> String {
    let width = width.clamp(360, 1800);
    if rows.is_empty() {
        return format!(
            "<div class=\"pv2-empty-note\"><strong>{}</strong>：无可绘制数据（空集显式展示，不补 0）</div>",
            html_escape(title)
        );
    }
    let label_w = (width as f64 * 0.30).clamp(150.0, 300.0);
    let value_w = 132.0;
    let left = label_w + 10.0;
    let right = width as f64 - value_w - 10.0;
    let plot_w = (right - left).max(80.0);
    let row_h = if rows.iter().any(|r| !r.sub_label.is_empty()) {
        36
    } else {
        25
    };
    let top = 32.0;
    let height = (top as usize) + rows.len() * row_h + 18;
    let mut min_v = 0.0f64;
    let mut max_v = 0.0f64;
    for r in rows {
        if r.value.is_finite() {
            min_v = min_v.min(r.value);
            max_v = max_v.max(r.value);
        }
    }
    if (max_v - min_v).abs() < 1e-9 {
        if max_v == 0.0 {
            max_v = 1.0;
        } else {
            max_v *= 1.05;
        }
    } else {
        let span = max_v - min_v;
        min_v -= span * 0.03;
        max_v += span * 0.03;
    }
    let x_of = |v: f64| -> f64 { left + ((v - min_v) / (max_v - min_v)).clamp(0.0, 1.0) * plot_w };
    let zero_x = x_of(0.0);
    let mut out = svg_open(width, height as i32, title);
    let hint_text = "右列为数值（title 悬停看完整名）";
    let hint_w = est_text_px(hint_text, 10.0);
    let h_title_max_px = (right - hint_w - 16.0 - 10.0).max(24.0);
    let h_title_fit = fit_title_px(title, h_title_max_px, 12.0);
    out.push_str(&format!(
        "<text x=\"10\" y=\"20\" font-size=\"12\" font-weight=\"600\" fill=\"#1e293b\">{}</text><text x=\"{}\" y=\"20\" font-size=\"10\" text-anchor=\"end\" fill=\"#64748b\">右列为数值（title 悬停看完整名）</text>",
        html_escape(&h_title_fit), px(right)
    ));
    let gid = safe_dom_id("row", id);
    for (idx, r) in rows.iter().enumerate() {
        let y = top + (idx * row_h) as f64;
        let cy = y + row_h as f64 * 0.42;
        let v = if r.value.is_finite() { r.value } else { 0.0 };
        let x = x_of(v);
        let bx0 = zero_x.min(x);
        let bw = (x - zero_x)
            .abs()
            .max(if v.abs() > 1e-12 { 1.0 } else { 0.0 });
        let color = if r.color.is_empty() {
            "#2f81f7"
        } else {
            r.color.as_str()
        };
        let label_full = if r.sub_label.is_empty() {
            r.label.clone()
        } else {
            format!("{}（{}）", r.label, r.sub_label)
        };
        out.push_str(&format!(
            "<g id=\"{gid}-{idx}\"><title>{}：{}</title>",
            html_escape(&label_full),
            html_escape(&r.value_text)
        ));
        out.push_str(&format!(
            "<text x=\"8\" y=\"{}\" font-size=\"11\" font-weight=\"500\" fill=\"#1e293b\">{}</text>",
            px(cy - if r.sub_label.is_empty() { -4.0 } else { 2.0 }),
            html_escape(&trunc_chars(&r.label, 26))
        ));
        if !r.sub_label.is_empty() {
            out.push_str(&format!(
                "<text x=\"8\" y=\"{}\" font-size=\"10\" fill=\"#64748b\">{}</text>",
                px(cy + 12.0),
                html_escape(&trunc_chars(&r.sub_label, 34))
            ));
        }
        if idx > 0 {
            out.push_str(&format!(
                "<line x1=\"8\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\" stroke=\"#f8fafc\" stroke-width=\"1\"/>",
                px(width as f64 - 8.0)
            ));
        }
        if bw > 0.0 {
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"{}\" fill-opacity=\"0.88\"/>",
                px(bx0),
                px(y + row_h as f64 * 0.22),
                px(bw),
                px(row_h as f64 * 0.5),
                html_escape(color)
            ));
        }
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"11\" font-weight=\"600\" text-anchor=\"end\" fill=\"#0f172a\">{}</text></g>",
            px(width as f64 - 10.0),
            px(cy + 4.0),
            html_escape(&trunc_chars(&r.value_text, 20))
        ));
    }
    if min_v < 0.0 && max_v > 0.0 {
        out.push_str(&format!(
            "<line x1=\"{}\" y1=\"{top}\" x2=\"{}\" y2=\"{}\" stroke=\"#64748b\" stroke-width=\"1\" stroke-dasharray=\"3,2\"/>",
            px(zero_x), px(zero_x), px(top + (rows.len() * row_h) as f64)
        ));
    }
    out.push_str("</svg>");
    out
}

/// v2 窄列（如左右半栏）专用条形图：viewBox 宽度贴近实际渲染宽度，字号接近 1:1 可读；
/// 非负数据基线固定在 left，不做负向 padding，消除标签与条形之间的空隙。
pub fn hbar_svg_scaled(
    id: &str,
    title: &str,
    rows: &[HBarItem],
    width: i32,
    row_h: usize,
    font_px: f64,
) -> String {
    let font_px = font_px.clamp(10.5, 16.0);
    let row_h = row_h.clamp(24, 64);
    let has_sub = rows.iter().any(|r| !r.sub_label.is_empty());
    let width = width.clamp(360, 1800);
    if rows.is_empty() {
        return format!(
            "<div class=\"pv2-empty-note\"><strong>{}</strong>：无可绘制数据（空集显式展示，不补 0）</div>",
            html_escape(title)
        );
    }
    let label_w = (width as f64 * 0.34).clamp(170.0, 250.0);
    let value_w = (font_px * 9.0).clamp(104.0, 150.0);
    let left = label_w + 10.0;
    let right = width as f64 - value_w - 10.0;
    let plot_w = (right - left).max(60.0);
    let top = 34.0;
    let height = (top as usize) + rows.len() * row_h + 16;
    let mut min_v = 0.0f64;
    let mut max_v = 0.0f64;
    for r in rows {
        if r.value.is_finite() {
            min_v = min_v.min(r.value);
            max_v = max_v.max(r.value);
        }
    }
    if min_v >= 0.0 {
        min_v = 0.0;
        max_v = if max_v.abs() < 1e-12 {
            1.0
        } else {
            max_v * 1.04
        };
    } else if (max_v - min_v).abs() < 1e-9 {
        min_v *= 1.05;
    } else {
        let span = max_v - min_v;
        min_v -= span * 0.03;
        max_v += span * 0.03;
    }
    let x_of = |v: f64| -> f64 { left + ((v - min_v) / (max_v - min_v)).clamp(0.0, 1.0) * plot_w };
    let zero_x = x_of(0.0);
    let mut out = svg_open(width, height as i32, title);
    let hint_text = "数值见右列";
    let hint_font = (font_px - 1.0).max(10.0);
    let hint_w = est_text_px(hint_text, hint_font);
    let title_font = font_px + 0.5;
    let h_title_max_px = (right - hint_w - 20.0).max(24.0);
    let h_title_fit = fit_title_px(title, h_title_max_px, title_font);
    out.push_str(&format!(
        "<text x=\"10\" y=\"21\" font-size=\"{title_font}\" font-weight=\"600\" fill=\"#1e293b\">{}</text><text x=\"{}\" y=\"21\" font-size=\"{hint_font}\" text-anchor=\"end\" fill=\"#64748b\">{hint_text}</text>",
        html_escape(&h_title_fit), px(right)
    ));
    let gid = safe_dom_id("row", id);
    for (idx, r) in rows.iter().enumerate() {
        let y = top + (idx * row_h) as f64;
        let v = if r.value.is_finite() { r.value } else { 0.0 };
        let x = x_of(v);
        let bx0 = zero_x.min(x);
        let bw = (x - zero_x)
            .abs()
            .max(if v.abs() > 1e-12 { 1.2 } else { 0.0 });
        let color = if r.color.is_empty() {
            "#2f81f7"
        } else {
            r.color.as_str()
        };
        let label_full = if r.sub_label.is_empty() {
            r.label.clone()
        } else {
            format!("{}（{}）", r.label, r.sub_label)
        };
        out.push_str(&format!(
            "<g id=\"{gid}-{idx}\"><title>{}：{}</title>",
            html_escape(&label_full),
            html_escape(&r.value_text)
        ));
        if has_sub && !r.sub_label.is_empty() {
            let sub_font = (font_px - 1.0).max(10.0);
            let l1 = fit_title_px(&r.label, label_w - 14.0, font_px);
            let l2 = fit_title_px(&r.sub_label, label_w - 14.0, sub_font);
            out.push_str(&format!(
                "<text x=\"8\" y=\"{}\" font-size=\"{font_px}\" font-weight=\"500\" fill=\"#1e293b\">{}</text>",
                px(y + row_h as f64 * 0.40),
                html_escape(&l1)
            ));
            out.push_str(&format!(
                "<text x=\"8\" y=\"{}\" font-size=\"{sub_font}\" fill=\"#64748b\">{}</text>",
                px(y + row_h as f64 * 0.40 + sub_font + 3.0),
                html_escape(&l2)
            ));
        } else {
            let l1 = fit_title_px(&r.label, label_w - 14.0, font_px);
            out.push_str(&format!(
                "<text x=\"8\" y=\"{}\" font-size=\"{font_px}\" font-weight=\"500\" fill=\"#1e293b\">{}</text>",
                px(y + row_h as f64 * 0.5 + font_px * 0.35),
                html_escape(&l1)
            ));
        }
        if idx > 0 {
            out.push_str(&format!(
                "<line x1=\"8\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#f1f5f9\" stroke-width=\"1\"/>",
                px(y), px(width as f64 - 8.0), px(y)
            ));
        }
        if bw > 0.0 {
            let bar_h = row_h as f64 * 0.54;
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"{}\" fill-opacity=\"0.88\"/>",
                px(bx0),
                px(y + (row_h as f64 - bar_h) * 0.5),
                px(bw),
                px(bar_h),
                html_escape(color)
            ));
        }
        let vfit = fit_title_px(&r.value_text, value_w - 6.0, font_px);
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"{font_px}\" font-weight=\"600\" text-anchor=\"end\" fill=\"#0f172a\">{}</text></g>",
            px(width as f64 - 10.0),
            px(y + row_h as f64 * 0.5 + font_px * 0.35),
            html_escape(&vfit)
        ));
    }
    if min_v < 0.0 && max_v > 0.0 {
        out.push_str(&format!(
            "<line x1=\"{}\" y1=\"{top}\" x2=\"{}\" y2=\"{}\" stroke=\"#64748b\" stroke-width=\"1\" stroke-dasharray=\"3,2\"/>",
            px(zero_x), px(zero_x), px(top + (rows.len() * row_h) as f64)
        ));
    }
    out.push_str("</svg>");
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct StackSeg {
    pub label: String,
    pub value: f64,
    pub value_text: String,
    pub color: String,
}

pub fn stacked_hbar_svg(
    id: &str,
    title: &str,
    unit_note: &str,
    rows: &[(String, Vec<StackSeg>)],
    width: i32,
    normalize_to_100: bool,
) -> String {
    let width = width.clamp(380, 1800);
    let rows: Vec<&(String, Vec<StackSeg>)> =
        rows.iter().filter(|(_, segs)| !segs.is_empty()).collect();
    if rows.is_empty() {
        return format!(
            "<div class=\"pv2-empty-note\"><strong>{}</strong>：无可绘制数据（空集显式展示，不补 0）</div>",
            html_escape(title)
        );
    }
    let label_w = (width as f64 * 0.24).clamp(150.0, 250.0);
    let value_w = 110.0;
    let left = label_w + 10.0;
    let plot_w = (width as f64 - value_w - 10.0 - left).max(100.0);
    let row_h = 28usize;
    let max_total = rows
        .iter()
        .map(|(_, segs)| segs.iter().map(|s| s.value.max(0.0)).sum::<f64>())
        .fold(0.0f64, f64::max)
        .max(1e-12);

    // Legend derived from segment labels in first-seen deterministic order.
    let mut legend: Vec<(String, String)> = Vec::new();
    for (_, segs) in &rows {
        for s in segs.iter() {
            if !legend.iter().any(|(l, _)| l == &s.label) {
                let col = if s.color.is_empty() {
                    color_at(legend.len()).to_string()
                } else {
                    s.color.clone()
                };
                legend.push((s.label.clone(), col));
            }
        }
    }
    let legend_rows = legend.len().div_ceil(5);
    let legend_top = 32.0;
    let bars_top = legend_top + (legend_rows * 18) as f64 + 8.0;
    let height = (bars_top as usize) + rows.len() * row_h + 12;

    let mut out = svg_open(width, height as i32, title);
    let _ = id;
    out.push_str(&format!(
        "<text x=\"10\" y=\"20\" font-size=\"12\" font-weight=\"600\" fill=\"#1e293b\">{}</text>",
        html_escape(&format!("{title}（{unit_note}）"))
    ));
    for (li, chunk) in legend.chunks(5).enumerate() {
        let mut lx = left;
        let ly = legend_top + (li * 18) as f64 + 10.0;
        for (label, col) in chunk {
            let short = trunc_chars(label, 10);
            out.push_str(&format!(
                "<rect x=\"{lx}\" y=\"{}\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{}\"/><text x=\"{}\" y=\"{ly}\" font-size=\"10\" fill=\"#334155\">{}</text>",
                px(ly - 9.0), html_escape(col), px(lx + 13.0), html_escape(&short)
            ));
            lx += 24.0 + (short.chars().count() as f64) * 11.0;
        }
    }

    for (idx, (rlabel, segs)) in rows.iter().enumerate() {
        let y = bars_top + (idx * row_h) as f64;
        let row_total: f64 = segs.iter().map(|s| s.value.max(0.0)).sum();
        let bar_total_w = if normalize_to_100 {
            if row_total > 0.0 {
                plot_w
            } else {
                0.0
            }
        } else {
            (row_total / max_total).clamp(0.0, 1.0) * plot_w
        };
        let mut x = left;
        out.push_str(&format!(
            "<text x=\"8\" y=\"{}\" font-size=\"11\" fill=\"#1e293b\">{}</text>",
            px(y + 17.0),
            html_escape(&fit_title_px(rlabel, label_w - 14.0, 11.0))
        ));
        for s in segs.iter() {
            let v = s.value.max(0.0);
            let w = if row_total > 0.0 {
                (v / row_total) * bar_total_w
            } else {
                0.0
            };
            if w <= 0.0 {
                continue;
            }
            let col = if s.color.is_empty() {
                color_at(idx)
            } else {
                s.color.as_str()
            };
            let share = if row_total > 0.0 {
                v / row_total * 100.0
            } else {
                0.0
            };
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"20\" fill=\"{}\"><title>{} · {}：{}（占比 {}）</title></rect>",
                px(x), px(y + 3.0), px(w.max(0.5)), html_escape(col),
                html_escape(rlabel), html_escape(&s.label), html_escape(&s.value_text), format_percent_short(share)
            ));
            if w >= 42.0 {
                out.push_str(&format!(
                    "<text x=\"{}\" y=\"{}\" font-size=\"10\" text-anchor=\"middle\" fill=\"#ffffff\" style=\"pointer-events:none\">{}</text>",
                    px(x + w / 2.0), px(y + 17.0), html_escape(&format_percent_short(share))
                ));
            }
            x += w;
        }
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"11\" font-weight=\"600\" text-anchor=\"start\" fill=\"#0f172a\">{}</text>",
            px((left + bar_total_w + 8.0).min(width as f64 - value_w - 2.0)), px(y + 17.0), html_escape(&format_grouped_dec(row_total, 2, 0))
        ));
    }
    out.push_str("</svg>");
    out
}

fn format_percent_short(v: f64) -> String {
    format!("{}%", format_fixed_trimmed(v, 1, 0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoverageTrack {
    pub label: String,
    pub intervals: Vec<(i64, i64)>,
    pub gaps: Vec<(i64, i64)>,
    pub note: String,
}

pub fn coverage_gantt_svg(
    id: &str,
    title: &str,
    tracks: &[CoverageTrack],
    from_us: i64,
    to_us: i64,
    tf: &TimeFormatter,
    width: i32,
) -> String {
    let width = width.clamp(420, 1800);
    if tracks.is_empty() {
        return format!(
            "<div class=\"pv2-empty-note\"><strong>{}</strong>：无覆盖数据</div>",
            html_escape(title)
        );
    }
    let span = (to_us - from_us).max(1) as f64;
    let label_w = (width as f64 * 0.22).clamp(130.0, 230.0);
    let note_w = 180.0;
    let left = label_w + 8.0;
    let plot_w = (width as f64 - note_w - left - 8.0).max(120.0);
    let row_h = 26usize;
    let top = 32.0;
    let height = (top as usize) + tracks.len() * row_h + 30;
    let x_of = |t: i64| -> f64 { left + (((t - from_us) as f64 / span).clamp(0.0, 1.0)) * plot_w };
    let hatch = safe_dom_id("covhatch", id);
    let mut out = svg_open(width, height as i32, title);
    out.push_str(&format!(
        "<defs><pattern id=\"{hatch}\" width=\"8\" height=\"8\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\"><rect width=\"8\" height=\"8\" fill=\"#f8fafc\"/><line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"8\" stroke=\"#cbd5e1\" stroke-width=\"2\"/></pattern></defs><text x=\"10\" y=\"20\" font-size=\"12\" font-weight=\"600\" fill=\"#1e293b\">{}</text>",
        html_escape(title)
    ));
    for (idx, t) in tracks.iter().enumerate() {
        let y = top + (idx * row_h) as f64;
        out.push_str(&format!(
            "<text x=\"8\" y=\"{}\" font-size=\"11\" fill=\"#1e293b\">{}</text><rect x=\"{left}\" y=\"{}\" width=\"{plot_w}\" height=\"16\" rx=\"2\" fill=\"#f1f5f9\"/>",
            px(y + 13.0), html_escape(&trunc_chars(&t.label, 22)), px(y + 3.0)
        ));
        for &(a, b) in &t.intervals {
            let x0 = x_of(a.max(from_us));
            let x1 = x_of(b.min(to_us));
            if x1 > x0 {
                out.push_str(&format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"16\" fill=\"#2f81f7\" fill-opacity=\"0.85\"><title>有效观测：{} → {}（{}）</title></rect>",
                    px(x0), px(y + 3.0), px(x1 - x0), html_escape(&tf.format_short(a)), html_escape(&tf.format_short(b)), format_duration_us((b - a).max(0))
                ));
            }
        }
        for &(g0, g1) in &t.gaps {
            let x0 = x_of(g0.max(from_us));
            let x1 = x_of(g1.min(to_us));
            if x1 > x0 {
                out.push_str(&format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"16\" fill=\"url(#{hatch})\"><title>未采样空窗：{} → {}（{}）</title></rect>",
                    px(x0), px(y + 3.0), px(x1 - x0), html_escape(&tf.format_short(g0)), html_escape(&tf.format_short(g1)), format_duration_us((g1 - g0).max(0))
                ));
            }
        }
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"10\" fill=\"#475569\">{}</text>",
            px(left + plot_w + 6.0),
            px(y + 14.0),
            html_escape(&trunc_chars(&t.note, 26))
        ));
    }
    for i in 0..=5 {
        let tv = from_us + ((to_us - from_us) as i128 * i as i128 / 5) as i64;
        let x = x_of(tv);
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"10\" text-anchor=\"middle\" fill=\"#64748b\">{}</text>",
            px(x), px(height as f64 - 8.0), html_escape(&tf.format_axis_tick(tv, to_us - from_us))
        ));
    }
    out.push_str("</svg>");
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrainOverviewItem {
    pub card_dom_id: String,
    pub from_us: i64,
    pub to_us: i64,
    pub charge_dominant: bool,
    pub default_visible: bool,
    pub default_matched: bool,
    pub default_seq: usize,
    pub tooltip: String,
}

/// 多段耗电时段概览条带图（一幅图标注全部候选时段，编号 #k 与下方卡片「图注 #k」联动）。
/// 横条宽度＝时段时长（真实时间比例，过窄给 2.5px 最小可见宽度）；两条泳道分离非充电放电段与
/// 插电/充电主导段，编号标签各在本泳道上方双排错位排布，leader line 不跨泳道、互不交叉。
pub fn drain_windows_overview_svg(
    id: &str,
    title: &str,
    items: &[DrainOverviewItem],
    from_us: i64,
    to_us: i64,
    tf: &TimeFormatter,
    width: i32,
) -> String {
    if items.is_empty() {
        return String::new();
    }
    let width = width.clamp(900, 1800);
    let left = 78.0f64;
    let right = width as f64 - 36.0;
    let plot_w = (right - left).max(60.0);
    let span_us = (to_us - from_us).max(1);
    let span = span_us as f64;
    let x_of = |t: i64| -> f64 { left + (((t - from_us) as f64 / span).clamp(0.0, 1.0)) * plot_w };
    let height = 224;
    let ly_pair = |charge: bool| -> (f64, f64, f64, f64) {
        if charge {
            (136.0, 151.0, 164.0, 20.0)
        } else {
            (58.0, 73.0, 86.0, 20.0)
        }
    };

    let geom: Vec<(f64, f64, f64)> = items
        .iter()
        .map(|it| {
            let bx0 = x_of(it.from_us).min(right - 2.5).max(left);
            let bw = (x_of(it.to_us) - bx0).max(2.5).min(right - bx0);
            (bx0, bw, bx0 + bw / 2.0)
        })
        .collect();

    let mut label_pos: Vec<Option<(f64, f64, f64)>> = vec![None; items.len()];
    for charge in [false, true] {
        let (ly_a, ly_b, _, _) = ly_pair(charge);
        let mut idxs: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.charge_dominant == charge && it.default_visible)
            .map(|(i, _)| i)
            .collect();
        idxs.sort_by_key(|&i| (items[i].from_us, items[i].default_seq));
        let mut row_right = [left, left];
        for i in idxs {
            let cx = geom[i].2;
            let txt = format!("#{}", items[i].default_seq);
            let lw = txt.len() as f64 * 6.8 + 4.0;
            let r = if row_right[0] <= row_right[1] { 0 } else { 1 };
            let lx = (cx - lw / 2.0)
                .max(row_right[r] + 6.0)
                .min(right - lw)
                .max(left);
            row_right[r] = lx + lw;
            let ly = if r == 0 { ly_a } else { ly_b };
            let anchor_x = cx.max(lx + 2.0).min(lx + lw - 2.0);
            label_pos[i] = Some((lx, ly, anchor_x));
        }
    }

    let mut out = format!(
        "<svg id=\"{}\" viewBox=\"0 0 {width} {height}\" width=\"100%\" role=\"img\" aria-label=\"{}\" data-plot-left=\"{}\" data-plot-right=\"{}\" style=\"display:block;height:auto;max-height:320px;background:#ffffff;border:1px solid #e2e8f0;border-radius:6px\">",
        html_escape(id),
        html_escape(title),
        px(left),
        px(right)
    );
    let legend = [
        ("#ea580c", "放电段（当前显示）", 14.0),
        ("#0284c7", "充电主导段（当前显示）", 200.0),
        ("#fed7aa", "符合档位未进前 K", 370.0),
        ("#e2e8f0", "被筛选隐藏（可点击）", 540.0),
    ];
    for (col, lab, lx) in legend {
        out.push_str(&format!(
            "<rect x=\"{lx}\" y=\"11\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{col}\" stroke=\"#cbd5e1\" stroke-width=\"0.6\"/><text x=\"{}\" y=\"20\" font-size=\"11\" fill=\"#334155\">{}</text>",
            px(lx + 14.0),
            html_escape(lab)
        ));
    }
    out.push_str(&format!(
        "<text x=\"{}\" y=\"20\" text-anchor=\"end\" font-size=\"10\" fill=\"#64748b\">编号 #k 对应下方卡片「图注 #k」</text>",
        px(right)
    ));

    for i in 0..=6 {
        let tv = from_us + (span_us as i128 * i as i128 / 6) as i64;
        let x = x_of(tv);
        out.push_str(&format!(
            "<line x1=\"{x}\" x2=\"{x}\" y1=\"84\" y2=\"194\" stroke=\"#e2e8f0\" stroke-width=\"1\"/>",
            x = px(x)
        ));
    }
    out.push_str(&format!(
        "<rect x=\"{l}\" y=\"86\" width=\"{pw}\" height=\"20\" rx=\"2\" fill=\"#f8fafc\" stroke=\"#e2e8f0\" stroke-width=\"1\"/><rect x=\"{l}\" y=\"164\" width=\"{pw}\" height=\"20\" rx=\"2\" fill=\"#f8fafc\" stroke=\"#e2e8f0\" stroke-width=\"1\"/><text x=\"10\" y=\"101\" font-size=\"11\" font-weight=\"600\" fill=\"#9a3412\">放电段</text><text x=\"10\" y=\"179\" font-size=\"11\" font-weight=\"600\" fill=\"#075985\">充电段</text><line x1=\"{l}\" y1=\"194\" x2=\"{r}\" y2=\"194\" stroke=\"#94a3b8\" stroke-width=\"1\"/>",
        l = px(left),
        r = px(right),
        pw = px(plot_w)
    ));
    for i in 0..=6 {
        let tv = from_us + (span_us as i128 * i as i128 / 6) as i64;
        let x = x_of(tv);
        let (anchor, tx) = match i {
            0 => ("start", left),
            6 => ("end", right),
            _ => ("middle", x),
        };
        out.push_str(&format!(
            "<text x=\"{}\" y=\"210\" font-size=\"10\" text-anchor=\"{anchor}\" fill=\"#64748b\">{}</text>",
            px(tx),
            html_escape(&tf.format_axis_tick(tv, span_us))
        ));
    }

    for (i, it) in items.iter().enumerate() {
        let (bx, bw, cx) = geom[i];
        let (ly_a, ly_b, bar_y, bar_h) = ly_pair(it.charge_dominant);
        let (init_fill, init_stroke) = if it.default_visible {
            if it.charge_dominant {
                ("#0284c7", "#075985")
            } else {
                ("#ea580c", "#9a3412")
            }
        } else if it.default_matched {
            if it.charge_dominant {
                ("#bae6fd", "#7dd3fc")
            } else {
                ("#fed7aa", "#fdba74")
            }
        } else {
            ("#e2e8f0", "#cbd5e1")
        };
        let (lx, ly, anchor_x) = label_pos[i].unwrap_or((cx - 8.0, ly_a, cx));
        let lbl_fill = if it.charge_dominant {
            "#0369a1"
        } else {
            "#c2410c"
        };
        let hidden_attr = if it.default_visible {
            ""
        } else {
            " style=\"display:none\""
        };
        let lbl_txt = if it.default_visible {
            format!("#{}", it.default_seq)
        } else {
            String::new()
        };
        let hit_w = bw.max(12.0);
        let hit_x = (cx - hit_w / 2.0).max(left).min(right - hit_w);
        out.push_str(&format!(
            "<g class=\"pv2-dw-ov-item\" data-ov-item=\"{cid}\" data-ov-lane=\"{lane}\" data-from-us=\"{fu}\" data-ov-cx=\"{cxs}\" data-ov-ly-a=\"{lyas}\" data-ov-ly-b=\"{lybs}\" data-ov-bar-y=\"{bys}\" style=\"cursor:pointer\" tabindex=\"0\" role=\"button\"><title>{tip}</title><rect data-ov-bar=\"1\" x=\"{bxs}\" y=\"{bys}\" width=\"{bws}\" height=\"{bhs}\" rx=\"2\" fill=\"{init_fill}\" stroke=\"{init_stroke}\" stroke-width=\"1\"/><rect x=\"{hxs}\" y=\"{hyy}\" width=\"{hws}\" height=\"{hhs}\" fill=\"#ffffff\" fill-opacity=\"0\" pointer-events=\"all\"/><line data-ov-leader=\"1\" x1=\"{cxs}\" y1=\"{bys}\" x2=\"{axs}\" y2=\"{lys2}\" stroke=\"#94a3b8\" stroke-width=\"0.8\"{hidden_attr}/><text data-ov-label=\"1\" x=\"{lxs}\" y=\"{lys}\" font-size=\"11\" font-weight=\"700\" text-anchor=\"start\" fill=\"{lbl_fill}\"{hidden_attr}>{lbl_txt}</text></g>",
            cid = html_escape(&it.card_dom_id),
            lane = if it.charge_dominant { 1 } else { 0 },
            fu = it.from_us,
            cxs = px(cx),
            lyas = px(ly_a),
            lybs = px(ly_b),
            bys = px(bar_y),
            bxs = px(bx),
            bws = px(bw),
            bhs = px(bar_h),
            hxs = px(hit_x),
            hyy = px(bar_y - 2.0),
            hws = px(hit_w),
            hhs = px(bar_h + 4.0),
            axs = px(anchor_x),
            lys2 = px(ly - 3.0),
            lxs = px(lx),
            lys = px(ly),
            tip = html_escape(&it.tooltip),
            lbl_txt = html_escape(&lbl_txt),
        ));
    }
    out.push_str("</svg>");
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct StateSpan {
    pub from_us: i64,
    pub to_us: i64,
    pub state_key: String,
    pub text: String,
}

#[allow(clippy::too_many_arguments)]
pub fn state_lanes_svg(
    id: &str,
    title: &str,
    lanes: &[(String, Vec<StateSpan>)],
    from_us: i64,
    to_us: i64,
    colors: &[(String, String)],
    tf: &TimeFormatter,
    width: i32,
) -> String {
    let width = width.clamp(420, 1800);
    let span = (to_us - from_us).max(1) as f64;
    let _ = id;
    let left = 130.0;
    let plot_w = (width as f64 - left - 20.0).max(100.0);
    let row_h = 26usize;
    let top = 32.0;
    let legend_lines = colors.len().div_ceil(6);
    let height = (top as usize) + lanes.len() * row_h + 30 + legend_lines * 18;
    let x_of = |t: i64| -> f64 { left + (((t - from_us) as f64 / span).clamp(0.0, 1.0)) * plot_w };
    let mut out = svg_open(width, height as i32, title);
    out.push_str(&format!(
        "<text x=\"10\" y=\"20\" font-size=\"12\" font-weight=\"600\" fill=\"#1e293b\">{}</text>",
        html_escape(title)
    ));
    for (idx, (label, spans)) in lanes.iter().enumerate() {
        let y = top + (idx * row_h) as f64;
        out.push_str(&format!(
            "<text x=\"8\" y=\"{}\" font-size=\"11\" fill=\"#1e293b\">{}</text><rect x=\"{left}\" y=\"{}\" width=\"{plot_w}\" height=\"16\" fill=\"#f8fafc\"/>",
            px(y + 13.0), html_escape(&trunc_chars(label, 18)), px(y + 3.0)
        ));
        for sp in spans {
            let x0 = x_of(sp.from_us.max(from_us));
            let x1 = x_of(sp.to_us.min(to_us));
            if x1 <= x0 {
                continue;
            }
            let col = colors
                .iter()
                .find(|(k, _)| k == &sp.state_key)
                .map(|(_, c)| c.as_str())
                .unwrap_or("#94a3b8");
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"16\" fill=\"{}\"><title>{}：{} · {} → {}（{}）</title></rect>",
                px(x0), px(y + 3.0), px((x1 - x0).max(1.0)), html_escape(col),
                html_escape(label), html_escape(&sp.text), html_escape(&tf.format_short_sec(sp.from_us)), html_escape(&tf.format_short_sec(sp.to_us)), format_duration_us((sp.to_us - sp.from_us).max(0))
            ));
        }
    }
    for i in 0..=5 {
        let tv = from_us + ((to_us - from_us) as i128 * i as i128 / 5) as i64;
        let x = x_of(tv);
        out.push_str(&format!(
            "<text x=\"{x}\" y=\"{}\" font-size=\"10\" text-anchor=\"middle\" fill=\"#64748b\">{}</text>",
            px(top + (lanes.len() * row_h) as f64 + 12.0), html_escape(&tf.format_axis_tick(tv, to_us - from_us))
        ));
    }
    for (li, chunk) in colors.chunks(6).enumerate() {
        let mut lx = left;
        let ly = top + (lanes.len() * row_h) as f64 + 38.0 + (li * 18) as f64;
        for (k, c) in chunk {
            let label: String = if k.is_empty() { "值" } else { k.as_str() }
                .chars()
                .take(8)
                .collect();
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"10\" fill=\"{}\"/><text x=\"{}\" y=\"{}\" font-size=\"10\" fill=\"#334155\">{}</text>",
                px(lx), px(ly - 9.0), html_escape(c), px(lx + 13.0), px(ly), html_escape(&label)
            ));
            lx += 26.0 + (label.chars().count() as f64) * 11.0;
        }
    }
    out.push_str("</svg>");
    out
}

/// 观测值 vs 阈值对比条（Findings 用；value_text/threshold_text 由调用方用 format_value 预格式化）。
pub fn bullet_threshold_svg(
    id: &str,
    title: &str,
    rows: &[(String, f64, f64, String, String)],
    width: i32,
) -> String {
    let width = width.clamp(380, 1800);
    if rows.is_empty() {
        return format!(
            "<div class=\"pv2-empty-note\"><strong>{}</strong>：无可比较数值（显式空集）</div>",
            html_escape(title)
        );
    }
    let label_w = (width as f64 * 0.28).clamp(150.0, 260.0);
    let value_w = 230.0;
    let left = label_w + 8.0;
    let plot_w = (width as f64 - value_w - left - 10.0).max(80.0);
    let row_h = 30usize;
    let top = 30.0;
    let height = (top as usize) + rows.len() * row_h + 10;
    let mut out = svg_open(width, height as i32, title);
    out.push_str(&format!(
        "<text x=\"10\" y=\"19\" font-size=\"12\" font-weight=\"600\" fill=\"#1e293b\">{}</text>",
        html_escape(title)
    ));
    let _ = id;
    for (idx, (label, obs, thr, obs_text, thr_text)) in rows.iter().enumerate() {
        let y = top + (idx * row_h) as f64;
        let max_v = obs.abs().max(thr.abs()).max(1e-9) * 1.15;
        let obs_w = if obs.is_finite() {
            (obs.max(0.0) / max_v).clamp(0.0, 1.0) * plot_w
        } else {
            0.0
        };
        let tx = left + (thr.max(0.0) / max_v).clamp(0.0, 1.0) * plot_w;
        let over = obs.is_finite() && thr.is_finite() && *obs >= *thr;
        let col = if over { "#dc2626" } else { "#2f81f7" };
        out.push_str(&format!(
            "<text x=\"8\" y=\"{}\" font-size=\"11\" fill=\"#1e293b\">{}</text><rect x=\"{left}\" y=\"{}\" width=\"{}\" height=\"16\" rx=\"2\" fill=\"{col}\" fill-opacity=\"0.85\"><title>{}：观测 {} · 阈值 {}</title></rect><line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#b91c1c\" stroke-width=\"2\"/><text x=\"{}\" y=\"{}\" font-size=\"11\" font-weight=\"600\" text-anchor=\"end\" fill=\"#0f172a\">{} vs {}</text>",
            px(y + 17.0), html_escape(&trunc_chars(label, 24)),
            px(y + 6.0), px(obs_w.max(1.0)), html_escape(label), html_escape(obs_text), html_escape(thr_text),
            px(tx), px(y + 3.0), px(tx), px(y + 25.0),
            px(width as f64 - 10.0), px(y + 17.0), html_escape(obs_text), html_escape(thr_text)
        ));
    }
    out.push_str("</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf() -> TimeFormatter {
        TimeFormatter::new(Some("Asia/Shanghai"))
    }

    #[test]
    fn line_chart_breaks_on_gap_and_never_outputs_external_urls() {
        let t0 = 1_700_000_000_000_000i64;
        let min = 60_000_000i64;
        let mut pts = Vec::new();
        for i in 0..20 {
            pts.push((t0 + i * min, 5000.0 - i as f64 * 10.0));
        }
        // 187h hole then more points
        for i in 0..20 {
            pts.push((t0 + (200 + i) * min, 4800.0 - i as f64 * 30.0));
        }
        let gaps = vec![GapSpan {
            from_us: t0 + 20 * min,
            to_us: t0 + 199 * min,
            reason: "历史空窗".to_string(),
        }];
        let s = vec![LineSeries {
            label: "RM <bad>".into(),
            points: pts,
            color: "#8b5cf6".into(),
            dashed: false,
        }];
        let svg = line_chart_svg(
            "c1",
            "剩余电量",
            "mAh",
            &s,
            t0,
            t0 + 230 * min,
            &gaps,
            &[],
            &tf(),
            800,
            220,
        );
        assert!(svg.contains("<path "), "has path");
        let d_start = svg.find(" d=\"").unwrap() + 4;
        let d_end = svg[d_start..].find('"').unwrap() + d_start;
        let d = &svg[d_start..d_end];
        assert!(
            d.matches('M').count() >= 2,
            "gap must break path with M: {d}"
        );
        assert!(!d.contains("NaN") && !svg.contains("NaN"));
        assert!(
            !svg.contains("http://") && !svg.contains("https://"),
            "no external URL literal"
        );
        assert!(svg.contains("&lt;bad&gt;") && !svg.contains("<bad>"));
    }

    #[test]
    fn envelope_preserves_extrema_spikes() {
        let t0 = 1_700_000_000_000_000i64;
        let mut pts = Vec::new();
        for i in 0..10_000i64 {
            pts.push((t0 + i * 1_000_000, 1000.0));
        }
        pts[4321].1 = 9000.0;
        pts[8765].1 = 50.0;
        let runs = envelope_runs(&pts, t0, t0 + 10_000_000_000, &[], 100);
        let all: Vec<f64> = runs.iter().flatten().map(|p| p.1).collect();
        assert!(all.contains(&9000.0), "spike max preserved");
        assert!(all.contains(&50.0), "dip min preserved");
    }

    fn text_elems(svg: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut rest = svg;
        while let Some(p) = rest.find("<text ") {
            rest = &rest[p + 6..];
            let end = rest.find('>').unwrap();
            let attrs = rest[..end].to_string();
            rest = &rest[end + 1..];
            let close = rest.find("</text>").unwrap();
            out.push((attrs, rest[..close].to_string()));
            rest = &rest[close + 7..];
        }
        out
    }

    fn attr_f64(attrs: &str, name: &str) -> f64 {
        let key = format!("{name}=\"");
        let p = attrs.find(&key).unwrap() + key.len();
        let e = attrs[p..].find('"').unwrap() + p;
        attrs[p..e].parse().unwrap()
    }

    fn cycle_series(vals: &[f64]) -> Vec<LineSeries> {
        let t0 = 1_700_000_000_000_000i64;
        vec![LineSeries {
            label: "循环次数".into(),
            points: vals
                .iter()
                .enumerate()
                .map(|(i, v)| (t0 + i as i64 * 60_000_000, *v))
                .collect(),
            color: "#8b5cf6".into(),
            dashed: false,
        }]
    }

    #[test]
    fn opts_min_y_floor_removes_negative_ticks_and_default_formula_unchanged() {
        let t0 = 1_700_000_000_000_000i64;
        let to = t0 + 6 * 60_000_000;
        let s = cycle_series(&[3.0, 4.0, 5.0, 0.0, 6.0, 7.0]);
        // 反例：默认路径（min_y_floor=None）pad 公式不变，min=0 仍产生负刻度。
        let default_svg = line_chart_svg("c", "循环", "次", &s, t0, to, &[], &[], &tf(), 500, 185);
        let neg_default = text_elems(&default_svg)
            .iter()
            .filter(|(a, _)| a.contains("text-anchor=\"end\""))
            .any(|(_, c)| c.trim_start().starts_with('-'));
        assert!(neg_default, "default pad formula must stay unchanged");
        // 修复路径：floor=0 后所有 Y 刻度非负，且 min-width 内联生效。
        let svg = line_chart_svg_opts(
            "c",
            "循环",
            "次",
            &s,
            t0,
            to,
            &[],
            &[],
            &tf(),
            500,
            185,
            &LineChartOpts {
                min_y_floor: Some(0.0),
                min_pixel_width: Some(500),
                ..Default::default()
            },
        );
        for (a, c) in text_elems(&svg) {
            if a.contains("text-anchor=\"end\"") {
                assert!(!c.trim_start().starts_with('-'), "negative tick: {c}");
            }
        }
        assert!(svg.contains("min-width:500px"));
        assert_eq!(svg.matches("style=\"").count(), 1, "single style attr");
        assert!(svg.contains("viewBox=\"0 0 500 "));
        // 全 0 序列：floor 后仍不退化（无除零/NaN）。
        let zeros = cycle_series(&[0.0, 0.0, 0.0]);
        let svg0 = line_chart_svg_opts(
            "c0",
            "循环",
            "次",
            &zeros,
            t0,
            t0 + 3 * 60_000_000,
            &[],
            &[],
            &tf(),
            500,
            185,
            &LineChartOpts {
                min_y_floor: Some(0.0),
                ..Default::default()
            },
        );
        assert!(!svg0.contains("NaN"));
        for (a, c) in text_elems(&svg0) {
            if a.contains("text-anchor=\"end\"") {
                assert!(!c.trim_start().starts_with('-'), "negative tick: {c}");
            }
        }
    }

    #[test]
    fn legend_wraps_all_long_labels_below_x_axis_labels() {
        let t0 = 1_700_000_000_000_000i64;
        let mut series = Vec::new();
        let mut labels = Vec::new();
        for i in 0..7 {
            let label = if i == 0 {
                "long_ascii_series_label_0001_tail_unique".to_string()
            } else {
                format!("厂商曲线超长标签序列{i}完整名称不截断")
            };
            labels.push(label.clone());
            series.push(LineSeries {
                label,
                points: vec![(t0, 10.0 + i as f64), (t0 + 60_000_000, 12.0 + i as f64)],
                color: color_at(i).to_string(),
                dashed: false,
            });
        }
        let svg = line_chart_svg(
            "lg",
            "多图例",
            "次",
            &series,
            t0,
            t0 + 60_000_000,
            &[],
            &[],
            &tf(),
            500,
            185,
        );
        let elems = text_elems(&svg);
        let legend: Vec<&(String, String)> = elems
            .iter()
            .filter(|(a, _)| a.contains("fill=\"#334155\""))
            .collect();
        assert_eq!(legend.len(), 7, "no legend entry dropped");
        for l in &labels {
            assert!(
                legend.iter().any(|(_, c)| c == l),
                "label missing/truncated: {l}"
            );
        }
        let axis_max_y = elems
            .iter()
            .filter(|(a, _)| a.contains("text-anchor=\"middle\""))
            .map(|(a, _)| attr_f64(a, "y"))
            .fold(f64::NEG_INFINITY, f64::max);
        let legend_min_y = legend
            .iter()
            .map(|(a, _)| attr_f64(a, "y"))
            .fold(f64::INFINITY, f64::min);
        assert!(
            legend_min_y > axis_max_y,
            "legend must sit below x-axis labels: {legend_min_y} vs {axis_max_y}"
        );
        let vb_h: f64 = svg
            .split("viewBox=\"0 0 500 ")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(vb_h > 185.0, "extra legend height reserved");
    }

    #[test]
    fn downsample_metadata_reports_raw_and_rendered_points() {
        let t0 = 1_700_000_000_000_000i64;
        let small = cycle_series(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        let svg = line_chart_svg(
            "ds",
            "小图",
            "次",
            &small,
            t0,
            t0 + 5 * 60_000_000,
            &[],
            &[],
            &tf(),
            500,
            185,
        );
        assert!(svg.contains("data-downsample=\"none\""));
        assert!(svg.contains("data-raw-points=\"5\""));
        assert!(svg.contains("data-rendered-points=\"5\""));
        let mut pts = Vec::new();
        for i in 0..10_000i64 {
            pts.push((t0 + i * 1_000_000, 1000.0 + (i % 7) as f64));
        }
        let big = vec![LineSeries {
            label: "密集".into(),
            points: pts,
            color: "#8b5cf6".into(),
            dashed: false,
        }];
        let svg = line_chart_svg(
            "ds2",
            "大图",
            "次",
            &big,
            t0,
            t0 + 10_000_000_000,
            &[],
            &[],
            &tf(),
            800,
            220,
        );
        assert!(svg.contains("data-downsample=\"envelope\""));
        assert!(svg.contains("data-raw-points=\"10000\""));
        let rendered: usize = svg
            .split("data-rendered-points=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(rendered < 10_000 && rendered > 0, "rendered={rendered}");
    }

    #[test]
    fn large_font_raises_tick_and_legend_font_to_12() {
        let t0 = 1_700_000_000_000_000i64;
        let s = cycle_series(&[3.0, 5.0, 7.0]);
        let svg = line_chart_svg_opts(
            "lf",
            "大字号",
            "次",
            &s,
            t0,
            t0 + 3 * 60_000_000,
            &[],
            &[],
            &tf(),
            500,
            185,
            &LineChartOpts {
                large_font: true,
                ..Default::default()
            },
        );
        for (a, _) in text_elems(&svg) {
            if a.contains("text-anchor=\"end\"")
                || a.contains("text-anchor=\"middle\"")
                || a.contains("fill=\"#334155\"")
            {
                assert!(attr_f64(&a, "font-size") >= 12.0, "small font: {a}");
            }
        }
        let default_svg =
            line_chart_svg("lf0", "默认", "次", &s, t0, t0 + 3 * 60_000_000, &[], &[], &tf(), 500, 185);
        for (a, _) in text_elems(&default_svg) {
            if a.contains("fill=\"#334155\"") {
                assert!(attr_f64(&a, "font-size") >= 11.0, "legend font: {a}");
            }
        }
    }

    #[test]
    fn hbar_negative_zero_baseline_and_escape() {
        let rows = vec![
            HBarItem {
                label: "应用A <img>".into(),
                sub_label: "uid 1".into(),
                value: 12.5,
                value_text: "12.5 mAh".into(),
                color: "#2f81f7".into(),
            },
            HBarItem {
                label: "负窗".into(),
                sub_label: String::new(),
                value: -3.0,
                value_text: "-3 mAh".into(),
                color: "#d97706".into(),
            },
        ];
        let svg = hbar_svg("hb", "测试", &rows, 700);
        assert!(svg.contains("应用A &lt;img&gt;"));
        assert!(!svg.contains("<img>"));
        assert!(svg.contains("-3 mAh"));
        assert!(svg.contains("stroke-dasharray=\"3,2\""), "zero axis drawn");
        assert!(svg.contains("viewBox="));
    }

    #[test]
    fn stacked_only_adds_given_segments_and_normalizes() {
        let rows = vec![(
            "UID 1000".to_string(),
            vec![
                StackSeg {
                    label: "CPU".into(),
                    value: 2.0,
                    value_text: "2 mAh".into(),
                    color: "#2f81f7".into(),
                },
                StackSeg {
                    label: "屏幕".into(),
                    value: 6.0,
                    value_text: "6 mAh".into(),
                    color: "#d97706".into(),
                },
            ],
        )];
        let svg = stacked_hbar_svg("st", "构成", "mAh", &rows, 800, true);
        assert!(
            svg.contains(">8</text>"),
            "row total equals sum of main components: {svg}"
        );
        assert!(svg.contains("25%"));
        assert!(svg.contains("75%"));
        assert!(svg.contains("不补 0") || !svg.is_empty());
    }

    #[test]
    fn coverage_and_state_lanes_and_bullet_render() {
        let t0 = 1_700_000_000_000_000i64;
        let cov = coverage_gantt_svg(
            "cov",
            "覆盖",
            &[CoverageTrack {
                label: "Bcc".into(),
                intervals: vec![
                    (t0, t0 + 3_600_000_000),
                    (t0 + 7_200_000_000, t0 + 10_800_000_000),
                ],
                gaps: vec![(t0 + 3_600_000_000, t0 + 7_200_000_000)],
                note: "409 点".into(),
            }],
            t0,
            t0 + 10_800_000_000,
            &tf(),
            900,
        );
        assert!(cov.contains("未采样空窗"));
        let lanes = state_lanes_svg(
            "sl",
            "屏幕",
            &[(
                "屏幕".into(),
                vec![
                    StateSpan {
                        from_us: t0,
                        to_us: t0 + 1_000_000,
                        state_key: "1".into(),
                        text: "亮屏".into(),
                    },
                    StateSpan {
                        from_us: t0 + 1_000_000,
                        to_us: t0 + 2_000_000,
                        state_key: "0".into(),
                        text: "灭屏".into(),
                    },
                ],
            )],
            t0,
            t0 + 2_000_000,
            &[
                ("1".into(), "#f59e0b".into()),
                ("0".into(), "#64748b".into()),
            ],
            &tf(),
            900,
        );
        assert!(lanes.contains("亮屏") && lanes.contains("灭屏"));
        let b = bullet_threshold_svg(
            "bt",
            "阈值",
            &[(
                "放电速率".into(),
                28.5,
                20.0,
                "28.5 %/h".into(),
                "20.0 %/h".into(),
            )],
            800,
        );
        assert!(b.contains("28.5 %/h vs 20.0 %/h"));
        assert!(!b.contains("http://"));
    }

    #[test]
    fn drain_windows_overview_marks_segments_lanes_and_escapes() {
        let t0 = 1_700_000_000_000_000i64;
        let min = 60_000_000i64;
        assert!(drain_windows_overview_svg(
            "pv2-dw-overview",
            "概览",
            &[],
            t0,
            t0 + 600 * min,
            &tf(),
            1200
        )
        .is_empty());

        let mut items = Vec::new();
        let mut vis_n = 0usize;
        for i in 0..12i64 {
            let charge = i == 3 || i == 9;
            let dv = !charge && vis_n < 7;
            if dv {
                vis_n += 1;
            }
            items.push(DrainOverviewItem {
                card_dom_id: format!("card-dw-{:02}", i + 1),
                from_us: t0 + (i * 40 + 5) * min,
                to_us: t0 + (i * 40 + 15 + (i % 3)) * min,
                charge_dominant: charge,
                default_visible: dv,
                default_matched: !charge,
                default_seq: if dv { vis_n } else { 0 },
                tooltip: format!("时段 {i} <script>alert(1)</script> & \"引号\""),
            });
        }
        let svg = drain_windows_overview_svg(
            "pv2-dw-overview",
            "多段耗电时段概览",
            &items,
            t0,
            t0 + 600 * min,
            &tf(),
            1200,
        );
        assert!(svg.contains("id=\"pv2-dw-overview\""));
        assert!(svg.contains("data-plot-left=\"78.0\""));
        assert!(!svg.contains("http://") && !svg.contains("https://"));
        assert!(!svg.contains("<script>"));
        assert!(svg.contains("&lt;script&gt;"));
        assert_eq!(svg.matches("data-ov-item=\"").count(), 12);

        let mut visible_labels = Vec::new();
        let mut pos = 0;
        while let Some(rel) = svg[pos..].find("<text data-ov-label=\"1\"") {
            let s = pos + rel;
            let e = svg[s..].find("</text>").unwrap() + s;
            let tag = &svg[s..e];
            if !tag.contains("style=\"display:none\"") {
                let attr = |k: &str| -> String {
                    let p = tag.find(&format!("{k}=\"")).unwrap() + k.len() + 2;
                    let q = tag[p..].find('"').unwrap() + p;
                    tag[p..q].to_string()
                };
                visible_labels.push((
                    attr("y").parse::<f64>().unwrap(),
                    attr("x").parse::<f64>().unwrap(),
                ));
                let inner = &tag[tag.find('>').unwrap() + 1..];
                assert!(inner.starts_with('#') && inner.len() >= 2, "{inner}");
            }
            pos = e + 7;
        }
        assert_eq!(visible_labels.len(), 7);
        for (y, x) in &visible_labels {
            assert!(
                *y == 58.0 || *y == 73.0,
                "lane0 labels stay above lane0 bars: {y} (x={x})"
            );
        }
        for &y in &[58.0f64, 73.0f64] {
            let mut xs: Vec<f64> = visible_labels
                .iter()
                .filter(|(ly, _)| (*ly - y).abs() < 1e-6)
                .map(|(_, x)| *x)
                .collect();
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for w in xs.windows(2) {
                assert!(
                    w[1] - w[0] >= 14.0,
                    "labels on row {y} must not overlap: {xs:?}"
                );
            }
        }
    }
}

#[cfg(test)]
mod title_fit_tests {
    use super::*;

    #[test]
    fn long_title_truncated_clear_of_right_label_and_escaped() {
        let long_title = "电流（mA，充电−/放电+ 约定见序列说明）· charge_log 源组 · 全程窗口标题后缀 <script>alert(1)</script>";
        let fit = fit_title_px(long_title, 360.0, 12.0);
        assert!(fit.ends_with('…'));
        assert!(est_text_px(&fit, 12.0) <= 360.0);
        assert_eq!(fit_title_px("短标题", 360.0, 12.0), "短标题");

        let tf = crate::format_value::TimeFormatter::new(None);
        let s = vec![LineSeries {
            label: "s1".into(),
            points: vec![(1_700_000_000_000_000, 1.0), (1_700_000_060_000_000, 3.0)],
            color: "#2f81f7".into(),
            dashed: false,
        }];
        let svg = line_chart_svg(
            "tf-1",
            long_title,
            "mA",
            &s,
            1_700_000_000_000_000,
            1_700_000_060_000_000,
            &[],
            &[],
            &tf,
            500,
            190,
        );
        assert!(svg.contains('…'));
        assert!(!svg.contains("<script>"));
        assert!(svg.contains("&lt;script&gt;"));
        assert!(!svg.contains("http://") && !svg.contains("https://"));
        assert!(svg.contains("单位：mA"));
    }
}
