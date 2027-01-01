//! Vendor R4 可读图表面板（决策 2A：对所有带 vendor sidecar 的导出生效）。
//!
//! 硬锚点（p34 与 cli_m4_vendor_display_query）：
//! - `data-tab="vendor"`、`id="tab-vendor"`、`厂商上报·未独立校准`、`PARTIAL_DATA`、`vendor-extension/v1`、
//!   CSP、无 `http://`/`https://` 字面量（SVG 不带 xmlns，脚本不用 createElementNS）；
//! - `vendor-frame-data` / `vendor-meta-data` 由 `report.rs` 原样生成并在 `vendor_scripts` 原样输出，本模块不动；
//! - 渲染为 Rust 预渲染静态 SVG＋轻量显隐 JS（仅切 `style.display` 与 `.pv2-on`，无浮点/日期格式化）；
//!   双跑逐字节确定，无 vendor case 时 `report.rs` 不调用本模块（nav/section/script 全空）。

use std::collections::BTreeMap;

use bh_vendor::{VendorClock, VendorIngest, VendorSeries};

use crate::format_value::{
    convert_vendor_value, format_converted_display, format_duration_us, format_int_grouped,
    vendor_metric_zh, vendor_state_text, TimeFormatter,
};
use crate::report::html_escape;
use crate::svg_charts::{
    line_chart_svg, line_chart_svg_opts, state_lanes_svg, LineChartOpts, LineSeries, StateSpan,
};

const VENDOR_R4_JS: &str = r#"
(function () {
  "use strict";
  var root = document.getElementById("tab-vendor");
  if (!root) return;
  function selectPreset(key) {
    if (!key) return false;
    var scopes = root.querySelectorAll("[data-vp-scope]");
    var found = false;
    for (var i = 0; i < scopes.length; i++) {
      var match = scopes[i].getAttribute("data-vp-scope") === key;
      scopes[i].style.display = match ? "" : "none";
      if (match) found = true;
    }
    if (!found) return false;
    var btns = root.querySelectorAll("button[data-vp-preset]");
    for (var j = 0; j < btns.length; j++) {
      if (btns[j].getAttribute("data-vp-preset") === key) btns[j].classList.add("pv2-on");
      else btns[j].classList.remove("pv2-on");
    }
    var sels = root.querySelectorAll("select[data-vp-dw-select]");
    for (var k = 0; k < sels.length; k++) {
      sels[k].value = (key.indexOf("dw:") === 0) ? key : "";
    }
    return true;
  }
  window.BhVendorSelectPreset = selectPreset;
  var btns = root.querySelectorAll("button[data-vp-preset]");
  for (var i = 0; i < btns.length; i++) {
    btns[i].addEventListener("click", function () { selectPreset(this.getAttribute("data-vp-preset")); });
  }
  var sels = root.querySelectorAll("select[data-vp-dw-select]");
  for (var j = 0; j < sels.length; j++) {
    sels[j].addEventListener("change", function () {
      var v = this.value;
      if (v) selectPreset(v);
    });
  }
})();
"#;

struct SeriesInfo<'a> {
    s: &'a VendorSeries,
    metric_zh: String,
    unit_label: String,
    is_constant: bool,
    converted_vals: Vec<f64>,
    group_key: String,
    group_title: String,
    is_state: bool,
}

fn family_of(metric_name: &str) -> String {
    let parts: Vec<&str> = metric_name.split('.').collect();
    if metric_name.starts_with("mca.") && parts.len() >= 2 {
        parts[1].to_string()
    } else {
        parts[0].to_string()
    }
}

fn clock_tag(c: VendorClock) -> &'static str {
    match c {
        VendorClock::WallClock => "wall_clock",
        VendorClock::ElapsedRealtime => "elapsed_realtime",
        VendorClock::Uptime => "uptime",
        VendorClock::KernelMonotonic => "kernel_monotonic",
    }
}

/// 循环次数孤立单点 0 毛刺检测：仅当两端都有正常正邻居时判定（边界点不判，
/// 避免误判真实清零）。返回 (毛刺处数, 剔除毛刺后的值序列)；原始样本不改。
fn cycle_glitch_stats(vals: &[f64]) -> (usize, Vec<f64>) {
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

fn fmt_cycle_val(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format_int_grouped(v.round() as i64)
    } else {
        format!("{v:.2}")
    }
}

pub fn render_vendor_r4(
    v: &VendorIngest,
    report_timezone: Option<&str>,
    drain_windows: &[(String, String, i64, i64)],
) -> (String, String, String) {
    let tf = TimeFormatter::new(report_timezone);
    let nav = "<button data-tab=\"vendor\">Vendor</button>".to_string();

    let mut infos: Vec<SeriesInfo<'_>> = Vec::new();
    let mut const_infos: Vec<&SeriesInfo<'_>> = Vec::new();
    for s in &v.document.series {
        let mut vals: Vec<f64> = Vec::with_capacity(s.samples.len());
        for sm in &s.samples {
            vals.push(convert_vendor_value(&s.unit, sm.value).value);
        }
        let first_v = vals.first().copied().unwrap_or(0.0);
        let is_const = vals.len() <= 1 || vals.iter().all(|v| (*v - first_v).abs() < 1e-12);
        let dv0 = convert_vendor_value(&s.unit, 0);
        let unit_label = dv0.unit_label.clone();
        let m_lower = s.metric_name.to_ascii_lowercase();
        let is_state = vendor_state_text(&s.metric_name, &s.unit, 0).is_some();
        let (group_key, group_title) = if is_state {
            let what = if m_lower.contains("screen") {
                "屏幕状态"
            } else if m_lower.contains("thermal") {
                "热等级状态"
            } else {
                "离散状态"
            };
            (
                format!("state|{}", s.metric_name),
                format!("{what}阶梯（{}）", s.unit),
            )
        } else if s.unit == "us" || s.unit == "ms" || s.unit == "s" {
            (
                format!("dur|{}", family_of(&s.metric_name)),
                format!("时长类（ms）· {}", family_of(&s.metric_name)),
            )
        } else {
            let seg_match = |keys: &[&str]| {
                keys.iter()
                    .any(|k| m_lower == *k || m_lower.ends_with(&format!(".{k}")))
            };
            let is_cycle = seg_match(&["cycle", "bms_cycle_count"]);
            let is_fcc = seg_match(&["fcc"]);
            let is_soh = seg_match(&["soh"]);
            let is_soc = seg_match(&[
                "soc", "uisoc", "capacity", "ui_soc", "rsoc", "raw_soc", "mapped_soc",
            ]);
            let kind = if unit_label == "mAh" {
                if m_lower == "rm" || m_lower.ends_with(".rm") {
                    "rm"
                } else {
                    "mah"
                }
            } else if unit_label == "mA" {
                "cur"
            } else if unit_label == "mV" {
                "volt"
            } else if unit_label == "°C" {
                "temp"
            } else if unit_label == "%" {
                "pct"
            } else {
                "other"
            };
            let label = match kind {
                "rm" => "剩余电量 RM（mAh）".to_string(),
                "cur" => "电流（mA，充电−/放电+ 约定见序列说明）".to_string(),
                "volt" => "电压（mV）".to_string(),
                "temp" => "温度（°C）".to_string(),
                "pct" => "电量/健康百分比（%）".to_string(),
                "mah" => "电量（mAh）".to_string(),
                _ if !unit_label.is_empty() => format!("物理量（{unit_label}）"),
                _ => "数值".to_string(),
            };
            // 精确尾段优先：循环次数 / BMS 满充 FCC / SOH / SOC 各自独立分组，
            // 避免循环次数落进「物理量（次）」、SOC 与 SOH 混称「电量/健康百分比」。
            let (kind, label) = if is_cycle {
                let t = if unit_label.is_empty() {
                    "电池循环次数（BMS）".to_string()
                } else {
                    format!("电池循环次数（BMS）（{unit_label}）")
                };
                ("cycle", t)
            } else if is_fcc {
                let t = if unit_label.is_empty() {
                    "BMS 满充容量".to_string()
                } else {
                    format!("BMS 满充容量（{unit_label}）")
                };
                ("fcc", t)
            } else if unit_label == "%" && is_soh {
                ("soh", "电池健康度 SOH（%）".to_string())
            } else if unit_label == "%" && is_soc {
                ("soc", "剩余电量 SOC（%）".to_string())
            } else {
                (kind, label)
            };
            let fam = family_of(&s.metric_name);
            (
                format!("{kind}|{fam}|{}", clock_tag(s.clock)),
                format!("{label} · {fam} 源组"),
            )
        };
        infos.push(SeriesInfo {
            s,
            metric_zh: vendor_metric_zh(&s.metric_name),
            unit_label,
            is_constant: is_const,
            converted_vals: vals,
            group_key,
            group_title,
            is_state,
        });
    }
    // 分组索引（按 group_key 字典序稳定）
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut group_titles: BTreeMap<String, String> = BTreeMap::new();
    for (i, info) in infos.iter().enumerate() {
        if info.is_constant {
            const_infos.push(&infos[i]);
            continue;
        }
        groups.entry(info.group_key.clone()).or_default().push(i);
        group_titles.insert(info.group_key.clone(), info.group_title.clone());
    }
    const_infos.sort_by(|a, b| a.s.metric_name.cmp(&b.s.metric_name));

    // 预设 scope 定义：full / 24h / 1h + 高耗电时段联动（dw:<idx>）
    struct ScopeDef {
        key: String,
        label: String,
        fixed_range: Option<(i64, i64)>,
    }
    let mut scopes: Vec<ScopeDef> = vec![
        ScopeDef {
            key: "full".to_string(),
            label: "全程".to_string(),
            fixed_range: None,
        },
        ScopeDef {
            key: "24h".to_string(),
            label: "近 24 h".to_string(),
            fixed_range: Some((0, 24 * 3_600_000_000i64)),
        },
        ScopeDef {
            key: "1h".to_string(),
            label: "近 1 h".to_string(),
            fixed_range: Some((0, 3_600_000_000i64)),
        },
    ];
    for (i, (label, _, a, b)) in drain_windows.iter().take(8).enumerate() {
        let _ = label;
        scopes.push(ScopeDef {
            key: format!("dw:{i}"),
            label: format!("时段 {}", i + 1),
            fixed_range: Some((*a, *b)),
        });
    }

    let mut total_samples = 0usize;
    let mut total_gaps = 0usize;
    let mut total_gap_us = 0i64;
    for s in &v.document.series {
        total_samples += s.samples.len();
        total_gaps += s.gaps.len();
        for g in &s.gaps {
            total_gap_us += (g.to - g.from).max(0);
        }
    }

    let mut h = String::new();
    h.push_str("<section id=\"tab-vendor\">\n<div class=\"pv2-root\">\n");
    h.push_str("<h2>厂商电池与充电曲线（vendor-extension/v1 · 厂商上报·未独立校准）</h2>\n");
    h.push_str("<p class=\"note\">厂商上报·未独立校准：nature=vendor_reported，不与 Estimated/measured 求和或跨 nature 混轴归一化。灰斜纹为厂商声明缺口（PARTIAL_DATA 等登记原因码），曲线在缺口与大间隔处断线、不补 0；所有数值已按声明单位换算为可读单位。</p>\n");
    h.push_str(&format!(
        "<p class=\"note\">vendor_id：{} · adapter_version：{} · 来源：{}/{} · 采集日期：{} · 显示时区：{}</p>\n",
        html_escape(&v.document.vendor_id),
        html_escape(&v.document.adapter_version),
        match v.document.provenance.source_form {
            bh_vendor::SourceForm::BugreportSection => "bugreport_section",
            bh_vendor::SourceForm::SidecarFile => "sidecar_file",
        },
        html_escape(&v.document.provenance.sample_origin),
        html_escape(&v.document.provenance.collected_at),
        html_escape(&tf.tz_note()),
    ));

    // 顶部 KPI 概览
    h.push_str("<div class=\"pv2-kpis\">");
    for (lab, val, sub) in [
        (
            "序列总数",
            format_int_grouped(v.document.series.len() as i64),
            format!(
                "常量折叠 {} 条 · 曲线序列 {} 条",
                const_infos.len(),
                infos.len() - const_infos.len()
            ),
        ),
        (
            "有效采样点",
            format_int_grouped(total_samples as i64),
            "各 series 样本合计".to_string(),
        ),
        (
            "声明缺口",
            format!("{} 处", format_int_grouped(total_gaps as i64)),
            format!(
                "累计 {} · PARTIAL_DATA 等登记码",
                format_duration_us(total_gap_us)
            ),
        ),
        (
            "非墙上时间序列",
            format!(
                "{} 条",
                v.document
                    .series
                    .iter()
                    .filter(|s| s.clock != VendorClock::WallClock)
                    .count()
            ),
            "非 wall_clock 单独时钟域分面，不与墙上时间混轴".to_string(),
        ),
    ] {
        h.push_str(&format!(
            "<div class=\"pv2-kpi\"><div class=\"pv2-kpi-label\">{}</div><div class=\"pv2-kpi-val\">{}</div><div class=\"pv2-kpi-sub\">{}</div></div>",
            html_escape(lab), html_escape(&val), html_escape(&sub)
        ));
    }
    h.push_str("</div>");

    // 恒定参数徽章墙
    if !const_infos.is_empty() {
        h.push_str(&format!(
            "<h3>全程恒定参数（{} 条已折叠为数值徽章，不占折行）</h3>\n<div class=\"pv2-kpis\">",
            const_infos.len()
        ));
        for info in &const_infos {
            let sm0 = info.s.samples.first().map(|sm| sm.value).unwrap_or(0);
            let dv = convert_vendor_value(&info.s.unit, sm0);
            h.push_str(&format!(
                "<div class=\"pv2-kpi\" title=\"{metric} · 声明单位 {unit} · 原始整数 {raw}\"><div class=\"pv2-kpi-label\">{zh}</div><div class=\"pv2-kpi-val\" style=\"font-size:16px\">{txt}</div><div class=\"pv2-kpi-sub\">{metric_short} · 恒值</div></div>",
                metric = html_escape(&info.s.metric_name),
                unit = html_escape(&info.s.unit),
                raw = sm0,
                zh = html_escape(&info.metric_zh),
                txt = html_escape(&dv.text),
                metric_short = html_escape(info.s.metric_name.split('.').next_back().unwrap_or(""))
            ));
        }
        h.push_str("</div>\n");
    }

    // 预设工具条
    h.push_str("<div class=\"pv2-toolbar\"><span class=\"pv2-note\">曲线窗口预设：</span>");
    for sc in scopes.iter().take(3) {
        let cls = if sc.key == "full" {
            "pv2-btn pv2-on"
        } else {
            "pv2-btn"
        };
        h.push_str(&format!(
            "<button type=\"button\" class=\"{cls}\" data-vp-preset=\"{}\">{}</button>",
            html_escape(&sc.key),
            html_escape(&sc.label)
        ));
    }
    if scopes.len() > 3 {
        h.push_str("<label class=\"pv2-note\">联动高耗电时段 <select class=\"pv2-select\" data-vp-dw-select=\"1\"><option value=\"\">选择时段…</option>");
        for sc in scopes.iter().skip(3) {
            let idx_txt = sc.key.strip_prefix("dw:").unwrap_or("0");
            let di: usize = idx_txt.parse::<usize>().unwrap_or(0);
            let extra = drain_windows
                .get(di)
                .map(|(l, _, _, _)| l.clone())
                .unwrap_or_default();
            h.push_str(&format!(
                "<option value=\"{key}\">{lab} · {extra}</option>",
                key = html_escape(&sc.key),
                lab = html_escape(&sc.label),
                extra = html_escape(&extra)
            ));
        }
        h.push_str("</select></label>");
    }
    h.push_str("<span class=\"pv2-note\">图例：━ vendor_reported（厂商上报·未独立校准）  ▨ 灰色斜纹＝声明缺口 PARTIAL_DATA</span></div>\n");

    // 各 scope 预渲染面板组（保留 #vendor-timeline 容器 id 兼容原样式与挂载点）
    h.push_str("<div id=\"vendor-timeline\">");
    for (si, sc) in scopes.iter().enumerate() {
        let disp = if si == 0 { "" } else { "display:none" };
        h.push_str(&format!(
            "<div data-vp-scope=\"{}\" style=\"{disp}\">",
            html_escape(&sc.key)
        ));
        h.push_str("<div class=\"pv2-grid-charts\">");
        for (gkey, idxs) in &groups {
            let gtitle = group_titles
                .get(gkey)
                .cloned()
                .unwrap_or_else(|| gkey.clone());
            let is_state = infos[idxs[0]].is_state;
            // 计算本组各序列在 scope 下的时间范围
            let (mut gmin, mut gmax) = (i64::MAX, i64::MIN);
            for &idx in idxs {
                let s = infos[idx].s;
                for sm in &s.samples {
                    gmin = gmin.min(sm.t);
                    gmax = gmax.max(sm.t);
                }
            }
            if gmin > gmax {
                continue;
            }
            let (from_us, to_us) = match sc.fixed_range {
                None => (gmin, if gmax > gmin { gmax } else { gmin + 60_000_000 }),
                Some((fa, fb)) => {
                    if sc.key.starts_with("dw:") {
                        (fa.min(fb), if fb > fa { fb } else { fa + 60_000_000 })
                    } else {
                        // 24h/1h 用 (fa=0, fb=窗口宽度 µs)
                        let w = fb.max(1);
                        let end = gmax;
                        (end - w, end)
                    }
                }
            };
            let span_us = (to_us - from_us).max(1);

            // 本组样本计数
            let is_cycle_group = gkey.starts_with("cycle|");
            let mut cycle_notes: Vec<String> = Vec::new();
            let mut total_in_scope = 0usize;
            let mut series_list: Vec<LineSeries> = Vec::new();
            let mut lanes: Vec<(String, Vec<StateSpan>)> = Vec::new();
            let mut gap_union: Vec<crate::svg_charts::GapSpan> = Vec::new();
            for (si_local, &idx) in idxs.iter().enumerate() {
                let info = &infos[idx];
                let s = info.s;
                for g in &s.gaps {
                    gap_union.push(crate::svg_charts::GapSpan {
                        from_us: g.from,
                        to_us: g.to,
                        reason: g.reason_code.clone(),
                    });
                }
                let p0 = s.samples.partition_point(|sm| sm.t < from_us);
                let p1 = s.samples.partition_point(|sm| sm.t <= to_us);
                total_in_scope += p1.saturating_sub(p0);
                let col = crate::svg_charts::color_at(si_local).to_string();
                if is_state {
                    let mut spans: Vec<StateSpan> = Vec::new();
                    for (k, sm) in s.samples.iter().enumerate() {
                        let next_t = s
                            .samples
                            .get(k + 1)
                            .map(|n| n.t)
                            .unwrap_or(to_us)
                            .min(to_us);
                        if next_t <= sm.t {
                            continue;
                        }
                        if next_t <= from_us || sm.t >= to_us {
                            continue;
                        }
                        let raw = sm.value;
                        let txt = vendor_state_text(&s.metric_name, &s.unit, raw)
                            .unwrap_or_else(|| format!("状态 {raw}"));
                        let key = txt.clone();
                        spans.push(StateSpan {
                            from_us: sm.t.max(from_us),
                            to_us: next_t,
                            state_key: key,
                            text: txt,
                        });
                    }
                    lanes.push((info.metric_zh.clone(), spans));
                } else {
                    let pts: Vec<(i64, f64)> = s
                        .samples
                        .iter()
                        .map(|sm| {
                            let val = convert_vendor_value(&s.unit, sm.value).value;
                            (sm.t, val)
                        })
                        .collect();
                    if is_cycle_group {
                        let wvals: Vec<f64> = pts
                            .iter()
                            .filter(|(t, _)| *t >= from_us && *t <= to_us)
                            .map(|(_, v)| *v)
                            .collect();
                        let (gc, kept) = cycle_glitch_stats(&wvals);
                        if let (Some(&f), Some(&l)) = (kept.first(), kept.last()) {
                            let mut note = if gc > 0 {
                                format!(
                                    "原始数据含异常 0 值回落 {gc} 处（前后相邻计数正常，原值保留未删改，坐标轴下限已钳制为 0） · 首末值：{} → {} 次（首末剔除单点 0 毛刺）",
                                    fmt_cycle_val(f),
                                    fmt_cycle_val(l)
                                )
                            } else {
                                format!(
                                    "首末值：{} → {} 次",
                                    fmt_cycle_val(f),
                                    fmt_cycle_val(l)
                                )
                            };
                            if idxs.len() > 1 {
                                note = format!("{}：{note}", info.metric_zh);
                            }
                            cycle_notes.push(note);
                        }
                    }
                    let label = if idxs.len() > 1 {
                        format!(
                            "{}（{}）",
                            info.metric_zh,
                            s.metric_name.split('.').next_back().unwrap_or("")
                        )
                    } else {
                        info.metric_zh.clone()
                    };
                    series_list.push(LineSeries {
                        label,
                        points: pts,
                        color: col,
                        dashed: si_local % 3 == 2,
                    });
                }
            }

            let y_unit = if is_state {
                "状态"
            } else if infos[idxs[0]].unit_label.is_empty() {
                "ms（时长）"
            } else {
                infos[idxs[0]].unit_label.as_str()
            };
            let svg = if is_state {
                let colors: Vec<(String, String)> = vec![
                    ("灭屏".to_string(), "#94a3b8".to_string()),
                    ("亮屏".to_string(), "#f59e0b".to_string()),
                    ("未插/否".to_string(), "#94a3b8".to_string()),
                    ("插电/是".to_string(), "#16a34a".to_string()),
                    ("热等级 Lv.0".to_string(), "#86efac".to_string()),
                    ("热等级 Lv.1".to_string(), "#fde047".to_string()),
                    ("热等级 Lv.2".to_string(), "#fb923c".to_string()),
                    ("热等级 Lv.3".to_string(), "#ef4444".to_string()),
                ];
                state_lanes_svg(
                    &format!("vp-{si}-{gkey}"),
                    &format!("{gtitle}（vendor_reported）"),
                    &lanes,
                    from_us,
                    to_us,
                    &colors,
                    &tf,
                    500,
                )
            } else if is_cycle_group {
                line_chart_svg_opts(
                    &format!("vp-{si}-{gkey}"),
                    &format!("{gtitle} · {label}", label = sc.label),
                    y_unit,
                    &series_list,
                    from_us,
                    to_us,
                    &gap_union,
                    &[],
                    &tf,
                    500,
                    185,
                    &LineChartOpts {
                        min_y_floor: Some(0.0),
                        min_pixel_width: Some(500),
                        large_font: true,
                    },
                )
            } else {
                line_chart_svg(
                    &format!("vp-{si}-{gkey}"),
                    &format!("{gtitle} · {label}", label = sc.label),
                    y_unit,
                    &series_list,
                    from_us,
                    to_us,
                    &gap_union,
                    &[],
                    &tf,
                    500,
                    185,
                )
            };
            let svg = if is_cycle_group {
                format!("<div style=\"overflow-x:auto\">{svg}</div>")
            } else {
                svg
            };
            let cycle_note = if cycle_notes.is_empty() {
                String::new()
            } else {
                format!(" · {}", cycle_notes.join(" · "))
            };
            let _ = span_us;

            h.push_str(&format!(
                "<div class=\"pv2-card\"><h3>{title}</h3><p class=\"pv2-note\">窗口 {range}（{dur}） · 窗内样本 {cnt} 点 · nature=vendor_reported{cycle_note}</p>{svg}</div>",
                title = html_escape(&gtitle),
                range = html_escape(&tf.format_range(from_us, to_us)),
                dur = html_escape(&format_duration_us(to_us - from_us)),
                cnt = total_in_scope,
                cycle_note = html_escape(&cycle_note),
                svg = svg,
            ));
        }
        h.push_str("</div></div>\n");
    }

    h.push_str(
        "</div>
",
    ); // close #vendor-timeline

    // 全序列数值统计表（可读换算值）
    h.push_str("<h3>序列数值统计（全序列 · 已换算单位）</h3>\n<div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>序列（中文名 / 原 metric）</th><th>单位</th><th>点数</th><th>最新值</th><th>最小</th><th>最大</th><th>平均</th><th>有效跨度（可读）</th><th>缺口（次数/总时长）</th></tr></thead><tbody>\n");
    for info in &infos {
        let s = info.s;
        let dv_last = s
            .samples
            .last()
            .map(|sm| convert_vendor_value(&s.unit, sm.value).text)
            .unwrap_or_else(|| "—".to_string());
        let vmin = info
            .converted_vals
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let vmax = info
            .converted_vals
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let vavg = if !info.converted_vals.is_empty() {
            info.converted_vals.iter().sum::<f64>() / info.converted_vals.len() as f64
        } else {
            f64::NAN
        };
        let mut min_txt = if vmin.is_finite() {
            format_converted_display(&info.unit_label, vmin)
        } else {
            "—".to_string()
        };
        if info.group_key.starts_with("cycle|") {
            let (gc, kept) = cycle_glitch_stats(&info.converted_vals);
            if gc > 0 {
                if let Some(clean_min) = kept.iter().copied().reduce(f64::min) {
                    min_txt = format!(
                        "{min_txt}（含毛刺 0，剔除单点毛刺后最低 {}）",
                        fmt_cycle_val(clean_min)
                    );
                }
            }
        }
        let max_txt = if vmax.is_finite() {
            format_converted_display(&info.unit_label, vmax)
        } else {
            "—".to_string()
        };
        let avg_txt = if vavg.is_finite() {
            format_converted_display(&info.unit_label, vavg)
        } else {
            "—".to_string()
        };
        let span_txt = if s.clock == VendorClock::WallClock {
            format!(
                "{} → {}",
                tf.format_short(s.valid_from),
                tf.format_short(s.valid_to)
            )
        } else {
            format!(
                "{}（{}，非墙上时间）",
                format_duration_us((s.valid_to - s.valid_from).max(0)),
                clock_tag(s.clock)
            )
        };
        let gap_us: i64 = s.gaps.iter().map(|g| (g.to - g.from).max(0)).sum();
        let gap_txt = if s.gaps.is_empty() {
            "0 处".to_string()
        } else {
            format!("{} 处 / {}", s.gaps.len(), format_duration_us(gap_us))
        };
        let unit_disp = if info.unit_label.is_empty() {
            "时长".to_string()
        } else {
            info.unit_label.clone()
        };
        h.push_str(&format!(
            "<tr><td>{}<br><span class=\"pv2-muted\">{}</span></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&info.metric_zh),
            html_escape(&s.metric_name),
            html_escape(&unit_disp),
            format_int_grouped(s.samples.len() as i64),
            html_escape(&dv_last),
            html_escape(&min_txt),
            html_escape(&max_txt),
            html_escape(&avg_txt),
            html_escape(&span_txt),
            html_escape(&gap_txt),
        ));
    }
    h.push_str("</tbody></table></div>\n");

    // 原始 µs / reason_code 明细折叠区（保留 p34/cli_m4 字符串与审计追溯）
    let mut raw_rows = String::new();
    for s in &v.document.series {
        let series_id = bh_vendor::VendorExtension::series_id(&s.metric_name, &v.source_id);
        let gaps_str = if s.gaps.is_empty() {
            "~".to_string()
        } else {
            s.gaps
                .iter()
                .map(|g| format!("{}..{} ({})", g.from, g.to, g.reason_code))
                .collect::<Vec<_>>()
                .join("; ")
        };
        raw_rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}..{}</td><td>{}</td><td>{}</td></tr>\n",
            html_escape(&series_id),
            html_escape(&s.metric_name),
            html_escape(&s.unit),
            html_escape(&s.entity_ref),
            s.valid_from,
            s.valid_to,
            html_escape(&s.reason_code),
            html_escape(&gaps_str),
        ));
    }
    h.push_str(&format!(
        "<details class=\"pv2-details\"><summary>原始 series 明细（raw µs valid 区间、reason_code、声明 gaps 与 schema_fingerprint）</summary><p class=\"note\">nature 元数据见 series-data 与 Series 页签；下列 µs 值为契约原始整数，供精确核对。schema_fingerprint（vendor-extension/v1 指纹）：<code>{fp}</code></p><div class=\"pv2-table-wrap\"><table class=\"pv2-tbl\"><thead><tr><th>series_id</th><th>metric</th><th>unit</th><th>entity</th><th>valid 区间（us）</th><th>reason_code</th><th>gaps</th></tr></thead><tbody>{raw_rows}</tbody></table></div></details>\n",
        fp = html_escape(&v.document.schema_fingerprint),
        raw_rows = raw_rows,
    ));

    h.push_str("</div>\n</section>");
    let script_block = format!("<script>{VENDOR_R4_JS}</script>");
    (nav, h, script_block)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_vendor::{VendorEpoch, VendorSample};

    fn series(metric: &str, unit: &str, vals: &[(i64, i64)]) -> VendorSeries {
        let t0 = 1_700_000_000_000_000i64;
        let samples: Vec<VendorSample> = vals
            .iter()
            .map(|&(i, v)| VendorSample {
                t: t0 + i * 60_000_000,
                value: v,
            })
            .collect();
        VendorSeries {
            metric_name: metric.to_string(),
            entity_ref: "hardware:battery".to_string(),
            unit: unit.to_string(),
            clock: VendorClock::WallClock,
            epoch: VendorEpoch::UnixUs,
            valid_from: samples.first().unwrap().t,
            valid_to: samples.last().unwrap().t,
            samples,
            gaps: vec![],
            reason_code: "VENDOR_EXTENSION".to_string(),
        }
    }

    fn ingest(series: Vec<VendorSeries>) -> VendorIngest {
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

    fn html(v: &VendorIngest) -> String {
        let (_, h, _) = render_vendor_r4(v, Some("Asia/Shanghai"), &[]);
        h
    }

    fn assert_no_negative_y_ticks(h: &str) {
        let mut rest = h;
        while let Some(p) = rest.find("<text ") {
            rest = &rest[p + 6..];
            let end = rest.find('>').unwrap();
            let attrs = &rest[..end];
            rest = &rest[end + 1..];
            let close = rest.find("</text>").unwrap();
            let content = &rest[..close];
            rest = &rest[close + 7..];
            if attrs.contains("text-anchor=\"end\"") {
                assert!(
                    !content.trim_start().starts_with('-'),
                    "negative axis tick: {content}"
                );
            }
        }
    }

    #[test]
    fn cycle_glitch_annotated_with_first_last_and_nonnegative_axis() {
        let v = ingest(vec![series(
            "mca.csv.bms_cycle_count",
            "count",
            &[(0, 3), (1, 4), (2, 5), (3, 0), (4, 6), (5, 7)],
        )]);
        let h = html(&v);
        assert!(!h.contains("物理量（次）"), "cycle must not fall into 物理量");
        assert!(h.contains("电池循环次数（BMS）"));
        assert!(h.contains("异常 0 值回落 1 处"));
        assert!(h.contains("原值保留未删改"));
        assert!(h.contains("首末值：3 → 7 次"));
        assert!(h.contains("首末剔除单点 0 毛刺"));
        assert!(h.contains("含毛刺 0"), "stats min must flag glitch 0");
        assert!(h.contains("剔除单点毛刺后最低 3"));
        assert_no_negative_y_ticks(&h);
        assert!(h.contains("min-width:500px"));
    }

    #[test]
    fn clean_cycle_has_first_last_without_glitch_warning() {
        let v = ingest(vec![series(
            "mca.csv.bms_cycle_count",
            "count",
            &[(0, 27), (1, 28), (2, 30)],
        )]);
        let h = html(&v);
        assert!(h.contains("电池循环次数（BMS）"));
        assert!(h.contains("首末值：27 → 30 次"));
        assert!(!h.contains("异常 0 值"), "no false glitch warning");
        assert!(!h.contains("含毛刺 0"));
        assert_no_negative_y_ticks(&h);
    }

    #[test]
    fn fcc_soh_soc_split_into_distinct_cards() {
        let v = ingest(vec![
            series("mca.csv.fcc", "mAh", &[(0, 4300), (1, 4350)]),
            series("mca.csv.soh", "percent", &[(0, 92), (1, 91)]),
            series("mca.csv.uisoc", "percent", &[(0, 80), (1, 75)]),
        ]);
        let h = html(&v);
        assert!(h.contains("BMS 满充容量（mAh）"));
        assert!(h.contains("电池健康度 SOH（%）"));
        assert!(h.contains("剩余电量 SOC（%）"));
        assert!(!h.contains("电量/健康百分比（%）"), "no mixed pct title");
        for card in h.split("<div class=\"pv2-card\">").skip(1) {
            if card.contains("电池健康度 SOH（%）") {
                assert!(!card.contains("剩余电量 SOC（%）"), "SOH/SOC same card");
            }
            if card.contains("剩余电量 SOC（%）") {
                assert!(!card.contains("电池健康度 SOH（%）"), "SOC/SOH same card");
            }
        }
    }
}
