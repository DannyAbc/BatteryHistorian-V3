//! v2 增强外壳（`--ui-v2`）：Timeline T0/T1 保护、分组导航、安全 `switchTab`、面板拼装。
//!
//! 硬红线（AC-Z2 / AC-TL）：
//! - `assemble_v2_html` 只在 `export_html_inner` 的 `Some(v2)` 分支调用；非 v2 的 `v1_html` 不经过本模块。
//! - `history_timeline.rs`/`bh_tables_ui.*` 零改动；`#tab-timeline` 内部 inner（含 `<h2>{tl_h2}</h2>`、`{tl_block}{frame_block}`）
//!   逐字节取自非 v2 同源拼接结果，只重写开标签 `<section id="tab-timeline" ...>` 的 `class="active"`。
//! - `V2_CSS` 所有规则选择器（无逗号分支）一律以 `.pv2-root` 开头，`#tab-timeline` 及其祖先不带 `pv2-root`；
//!   类名全 `pv2-` 前缀，内部选中态用 `.pv2-on` 不用 `.active`；不含 `#tl-`/`.tl-`/`.cs-`/`.bh-` 选择器。
//! - T1 `attach_timeline_bridge` 在唯一锚点 `// __BH_DOM_END__` 前纯插入 `window.BhTimelineBridge` 定义，
//!   挂载零副作用；锚点计数非 1 或形态不符时原字符串返回并 `attached=false`（自动回退 T0）。
//!
//! 冻结约定（owner 2026-12-27 决策 D3=A，明文规则）：
//! - v1 非 v2 默认 HTML 继续受整页 SHA 冻结保护，任何改动不得让 v1 默认输出字节漂移。
//! - v2（`--ui-v2`）新 UI 不新增整页 HTML SHA 冻结；只配结构/语义断言（DOM 结构、id/锚点、CSP 自包含、
//!   关键内嵌 JSON 或代码锚点哈希）＋ Node `vm` 行为测试，必要时用 `tools/ui-check/cdp_v2_smoke.mjs` 真浏览器复核。
//! - v2 共享的 v1 时间轴/B2/表格等继承块仍按其既有冻结测试保护；v2 自身外壳不引入新的整页冻结钉。
//! - Timeline 字节自适应截断（2027-01-02）：仅当最终 HTML（v1+timeline 或本模块 assemble 后）
//!   将超 `MAX_HTML_WITH_HISTORY_BYTES`（16MiB）时，`export_html_inner` 以 feedback 闭环（≤4 轮）
//!   把共享面板构建预算收缩为 target＝当前 timeline-data JSON 实际长度−超出量−256KiB 安全余量，
//!   clamp 到 [512KiB, 默认 7MiB 预算]；v1+timeline 与 v2 走同一面板构建路径，同源逐字节继承。
//!   未超限输入走原路径、原预算、原字节（上述冻结不变式不受影响）；收缩到下限仍超限保留
//!   ResourceLimit fail-closed。规则常量见 `history_timeline.rs` 顶部注释。
//! - Vendor 渲染字节预算（2027-01-02）：timeline 收缩到下限后仍超限时，闭环继续按
//!   `adaptive_vendor_cap` 收缩 vendor 每序列窗内点数（首轮基准 64、下限 4、独立 ≤6 轮，预算模式下 scopes 精简为全程、frames 宽度下限 24，
//!   桶包络抽稀保留首末与桶内极值，卡片注记显式声明）；frames 查询宽度随 cap 联动
//!   （800px→clamp(120, 800×cap/256)）；vendor 载荷计量含 section＋script_block＋scripts。
//!   `render_vendor_r4_with_budget(None)` 与旧渲染逐字节一致。vendor 渲染置于闭环内同源重建（v1/v2 共用）。
//! - 超限自适应顺序修订（2027-01-02，优先保住 Timeline/曲线分辨率）：
//!   ① Timeline 紧凑载荷（省略 JS 未使用的 groups 原始行、重复 rust_tables 去重，采样与默认预算不变）；
//!   ② Vendor scopes 精简为全程（24h/1h/高耗电时段视图省略，曲线点不抽稀）；
//!   ③ 收缩 Vendor 每序列点数上限（桶包络抽稀，保留首末与极值；独立 ≤6 轮）；
//!   ④ 仍超限才收缩 Timeline 采样预算（紧凑载荷下预算只约束可抽样部分，固定表+样本下限 256KiB，
//!      pct 最低档允许 lane 24/curve 32/source 128；默认可见泳道优先保留至 2000 项；必要时回退同档最小抽样）。
//!   默认可见泳道（cpu_running/kernel_uptime/job 等）在预算紧张时优先于隐藏泳道/源明细保留细节。
//!   未超限输入仍走原路径、原字节；`timeline_panel_with_job_pairs_and_budget` 默认 compact=false 逐字节不变。

use std::collections::BTreeMap;

use bh_record::StandardRecord;

use crate::report::{html_escape, json_for_script};
use crate::{OutputError, SummaryWindow};

pub const BRIDGE_ANCHOR: &str = "// __BH_DOM_END__";

const CSS_ANCHOR: &str = "#vendor-timeline svg { max-width: 100%; }";

/// 非 v2 `report.rs` 模板里原 nav 切页脚本渲染后的精确文本（单花括号版）。
/// 仅在 v2 分支移除它，避免与 `switchTab` 双重绑定及 `main section` 全局清扫。
const ORIG_NAV_JS_RENDERED: &str = r#"document.querySelectorAll("nav button").forEach(function (btn) {
  btn.addEventListener("click", function () {
    document.querySelectorAll("nav button").forEach(function (b) { b.classList.remove("active"); });
    document.querySelectorAll("main section").forEach(function (s) { s.classList.remove("active"); });
    btn.classList.add("active");
    document.getElementById("tab-" + btn.dataset.tab).classList.add("active");
  });
});"#;

pub const V2_CSS: &str = r#"
.pv2-root { font-size: 12px; color: #1c2733; box-sizing: border-box; }
.pv2-root h2 { font-size: 15px; margin: 0 0 10px; }
.pv2-root h3 { font-size: 13px; margin: 10px 0 6px; }
.pv2-root h4 { font-size: 12px; margin: 8px 0 4px; }
.pv2-root p { margin: 4px 0; }
.pv2-root .pv2-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(320px, 1fr)); gap: 10px; margin: 8px 0; }
.pv2-root .pv2-grid-2 { display: grid; grid-template-columns: repeat(auto-fit, minmax(440px, 1fr)); gap: 12px; margin: 8px 0; }
.pv2-root .pv2-ov-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; margin: 8px 0; }
.pv2-root .pv2-grid-charts { display: grid; grid-template-columns: repeat(auto-fit, minmax(480px, 1fr)); gap: 12px; margin: 8px 0; }
.pv2-root .pv2-card { border: 1px solid #e3e8ee; border-radius: 8px; padding: 10px 12px; background: #ffffff; margin-bottom: 10px; min-width: 0; box-sizing: border-box; }
.pv2-root .pv2-kpis { display: grid; grid-template-columns: repeat(auto-fit, minmax(145px, 1fr)); gap: 8px; margin: 8px 0 12px; }
.pv2-root .pv2-kpi { background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 6px; padding: 8px 10px; min-width: 0; }
.pv2-root .pv2-kpi-label { font-size: 11px; color: #64748b; }
.pv2-root .pv2-kpi-val { font-size: 18px; font-weight: 700; color: #0f3d6e; margin-top: 2px; }
.pv2-root .pv2-kpi-sub { font-size: 11px; color: #64748b; margin-top: 2px; word-break: break-word; }
.pv2-root .pv2-mstrip { display: grid; grid-template-columns: repeat(auto-fit, minmax(120px, 1fr)); gap: 8px; margin: 8px 0; }
.pv2-root .pv2-metric { background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 6px; padding: 6px 8px; }
.pv2-root .pv2-metric-label { font-size: 11px; color: #64748b; }
.pv2-root .pv2-metric-val { font-size: 15px; font-weight: 700; color: #0f172a; margin-top: 2px; }
.pv2-root .pv2-metric-sub { font-size: 10px; color: #64748b; word-break: break-word; }
.pv2-root .pv2-toolbar { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; margin: 8px 0 12px; padding: 8px 10px; background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 6px; }
.pv2-root .pv2-btn { background: #ffffff; color: #1e293b; border: 1px solid #cbd5e1; border-radius: 4px; padding: 4px 10px; font-size: 12px; cursor: pointer; }
.pv2-root .pv2-btn.pv2-on { background: #2f81f7; color: #ffffff; border-color: #2f81f7; }
.pv2-root .pv2-btn-primary { background: #2f81f7; color: #ffffff; border: 1px solid #2f81f7; border-radius: 4px; padding: 4px 10px; font-size: 12px; cursor: pointer; }
.pv2-root .pv2-select { padding: 3px 6px; border: 1px solid #cbd5e1; border-radius: 4px; font-size: 12px; background: #ffffff; }
.pv2-root .pv2-input { padding: 4px 8px; border: 1px solid #cbd5e1; border-radius: 4px; font-size: 12px; min-width: 170px; }
.pv2-root .pv2-badge { display: inline-block; padding: 1px 8px; border-radius: 10px; font-size: 11px; background: #eef2f6; color: #1e293b; margin-left: 4px; }
.pv2-root .pv2-b-measured { color: #2f81f7; background: #eff6ff; }
.pv2-root .pv2-b-estimated { color: #d97706; background: #fffbeb; }
.pv2-root .pv2-b-vendor { color: #8b5cf6; background: #f5f3ff; }
.pv2-root .pv2-b-derived { color: #475569; background: #f1f5f9; }
.pv2-root .pv2-b-warn { color: #b45309; background: #fff7ed; }
.pv2-root .pv2-b-ok { color: #15803d; background: #f0fdf4; }
.pv2-root .pv2-note { font-size: 12px; color: #57606a; margin: 4px 0; line-height: 1.5; }
.pv2-root .pv2-muted { color: #64748b; font-size: 11px; }
.pv2-root .pv2-table-wrap { overflow-x: auto; margin: 6px 0; }
.pv2-root .pv2-tbl { border-collapse: collapse; width: 100%; font-size: 12px; background: #ffffff; }
.pv2-root .pv2-tbl th { border: 1px solid #e3e8ee; background: #f0f3f7; padding: 4px 8px; text-align: left; vertical-align: top; }
.pv2-root .pv2-tbl td { border: 1px solid #e3e8ee; padding: 4px 8px; text-align: left; vertical-align: top; }
.pv2-root .pv2-details { margin: 10px 0; border: 1px solid #e3e8ee; border-radius: 6px; padding: 6px 10px; background: #fcfcfd; }
.pv2-root .pv2-details summary { cursor: pointer; font-weight: 600; color: #334155; }
.pv2-root .pv2-bar-outer { height: 8px; background: #e2e8f0; border-radius: 4px; overflow: hidden; min-width: 50px; margin-top: 4px; }
.pv2-root .pv2-bar-inner { height: 8px; background: #d97706; }
.pv2-root .pv2-head-row { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; margin-bottom: 4px; }
.pv2-root .pv2-win-title { font-size: 14px; font-weight: 700; color: #0f172a; }
.pv2-root .pv2-chip { border: 1px solid #cbd5e1; background: #ffffff; border-radius: 14px; padding: 2px 10px; font-size: 11px; cursor: pointer; margin-right: 6px; }
.pv2-root .pv2-chip.pv2-on { background: #0f3d6e; color: #ffffff; border-color: #0f3d6e; }
.pv2-root .pv2-tl-context { border: 1px solid #bfdbfe; background: #eff6ff; border-radius: 6px; padding: 6px 10px; margin-bottom: 8px; font-size: 12px; }
.pv2-root .pv2-ctx-inner { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; }
.pv2-root .pv2-mod-nav { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; padding: 8px 10px; background: #f1f5f9; border: 1px solid #dbe3ec; border-radius: 6px; margin: 0 0 10px 0; }
.pv2-root .pv2-mod-nav-label { font-size: 12px; font-weight: 600; color: #334155; margin-right: 4px; }
.pv2-root .pv2-explain { background: #f8fafc; border-left: 4px solid #2f81f7; }
.pv2-root .pv2-explain-row { margin: 3px 0; font-size: 12px; line-height: 1.55; color: #334155; }
.pv2-root .pv2-explain-k { font-weight: 600; color: #0f3d6e; }
.pv2-root .pv2-gcf-scroll { max-height: 540px; overflow-y: auto; overflow-x: auto; border: 1px solid #cbd5e1; border-radius: 6px; background: #ffffff; }
.pv2-root .pv2-gcf-scroll svg { display: block; max-height: none; }
.pv2-root .ov-info-zone .ov-grid { grid-template-columns: repeat(auto-fit, minmax(330px, 1fr)); }
.pv2-root .pv2-mono-sm { font-family: ui-monospace, monospace; font-size: 11px; word-break: break-all; }
.pv2-root .pv2-help-details { margin: 4px 0 8px; }
.pv2-root .pv2-help-details summary { display: inline-block; cursor: pointer; font-size: 11px; font-weight: 600; color: #2f81f7; background: #eff6ff; border: 1px solid #bfdbfe; border-radius: 11px; padding: 2px 9px; list-style: none; }
.pv2-root .pv2-help-details summary::-webkit-details-marker { display: none; }
.pv2-root .pv2-help-details[open] summary { background: #2f81f7; color: #ffffff; }
.pv2-root .pv2-help-body { margin-top: 6px; padding: 8px 10px; background: #f8fafc; border: 1px solid #e2e8f0; border-left: 3px solid #2f81f7; border-radius: 4px; }
.pv2-root .pv2-explain { background: #ffffff; border-left: 0; padding: 0; margin-bottom: 0; }
.pv2-root .pv2-scr-swatch { display: inline-block; width: 20px; height: 6px; background: #dc2626; border-radius: 1px; margin-right: 6px; vertical-align: middle; }
.pv2-root .pv2-wrap-full { word-break: break-all; overflow-wrap: anywhere; }
.pv2-root .pv2-kpi-sm .pv2-kpi { padding: 5px 8px; }
.pv2-root .pv2-scroll-tbl { max-height: 380px; overflow: auto; }
.pv2-root .pv2-sub-note { font-size: 11px; color: #64748b; line-height: 1.45; margin: 3px 0; }
.pv2-root svg [data-ov-item]:focus rect[data-ov-bar] { stroke-width: 2.5px; }
.pv2-root[hidden] { display: none; }
.pv2-root .pv2-model-cov-warn { border-left: 4px solid #d97706; background: #fffbeb; }
.pv2-root .pv2-model-cov-warn > div { color: #b45309; font-weight: 600; font-size: 12px; line-height: 1.5; }
.pv2-root .pv2-current-dialog { border: 1px solid #cbd5e1; border-radius: 8px; padding: 12px 16px; max-width: 96vw; width: 1160px; box-sizing: border-box; }
.pv2-root .pv2-current-dialog::backdrop { background: rgba(15, 23, 42, .45); }
.pv2-root .pv2-current-dialog .pv2-toolbar { margin-top: 6px; }
"#;

const V2_TIMELINE_CALIBRATION_CSS: &str = r#"
.pv2-root .pv2-tl-en { display: none; }
.pv2-root:lang(en) .pv2-tl-en { display: inline; }
.pv2-root:lang(en) .pv2-tl-zh { display: none; }
"#;

pub struct HtmlV2Extra<'a> {
    pub power: &'a crate::power_insights::PowerInsightsView,
    pub panel_notes: Vec<(String, String)>,
    pub default_first_tab: Option<String>,
    /// 传给 Timeline 面板的 job_pairs：仅当用户显式传 `--job-pairs-input` 时给出；
    /// v2 自动聚合派生的 job_pairs 只进 Job Pairs 页签，不悄悄改变 Timeline 预计算载荷（守 AC-TL1）。
    pub timeline_job_pairs: Option<&'a crate::job_pairs::JobPairsView>,
    /// read-time 休眠-唤醒链面（v2-only；None 时不渲染，v1 默认零漂移）。
    pub suspend_chain: Option<&'a bh_timelines::suspend_chain::SuspendChainView>,
    /// read-time 射频/网络/后台事实面（v2-only；None 时不渲染，v1 默认零漂移）。
    pub connectivity: Option<&'a bh_timelines::connectivity_facts::ConnectivityFactsView>,
}

pub struct V2BuildContext<'a> {
    pub records: &'a [StandardRecord],
    pub caps: &'a bh_store::CaseCapabilities,
    pub detail: Option<&'a bh_store::CapabilityDetail>,
    pub series_meta: &'a bh_query::SeriesMetadata,
    pub window: &'a SummaryWindow,
    pub power_facts: crate::ai_context::PowerFacts,
    pub findings: &'a crate::findings::FindingsReport,
    pub tz_name: Option<String>,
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
    pub timeline_view: Option<&'a crate::history_timeline::HistoryTimelineView>,
    pub suspend_chain: Option<&'a bh_timelines::suspend_chain::SuspendChainView>,
    pub connectivity: Option<&'a bh_timelines::connectivity_facts::ConnectivityFactsView>,
}

/// 向非 v2 `v1_html` 的 `<style>` 内 `{tl_css}` 之前注入 `.pv2-root` 作用域 CSS。
/// 供非 v2 vendor R4（vendor 区用了 `.pv2-*` 类）和 v2 共用。
pub fn inject_scoped_css_into_v1(html: &str) -> String {
    if html.contains(V2_CSS) || !html.contains(CSS_ANCHOR) {
        return html.to_string();
    }
    let anchor_full = format!("{CSS_ANCHOR}\n");
    if html.contains(&anchor_full) {
        html.replacen(&anchor_full, &format!("{CSS_ANCHOR}\n{V2_CSS}"), 1)
    } else {
        html.replacen(CSS_ANCHOR, &format!("{CSS_ANCHOR}{V2_CSS}"), 1)
    }
}

pub fn attach_timeline_bridge(tl_script: &str) -> (String, bool) {
    if tl_script.is_empty()
        || tl_script.matches(BRIDGE_ANCHOR).count() != 1
        || !tl_script.contains("window.addEventListener(\"resize\"")
        || !tl_script.contains("var domainSel")
    {
        return (tl_script.to_string(), false);
    }
    let bridge_body = TIMELINE_BRIDGE_JS.trim_start_matches(['\r', '\n']);
    let hook = format!("{bridge_body}\n{BRIDGE_ANCHOR}");
    let out = tl_script.replacen(BRIDGE_ANCHOR, &hook, 1);
    (out, true)
}

const TIMELINE_BRIDGE_JS: &str = r#"
window.BhTimelineBridge = {
  getDomainState: function () {
    return { domain: state.domain.slice(), domainPreset: state.domainPreset, selectValue: domainSel.value };
  },
  focusWindow: function (startMs, endMs) {
    startMs = Number(startMs); endMs = Number(endMs);
    if (!isFinite(startMs) || !isFinite(endMs) || !(endMs > startMs)) return false;
    var b = state.baseDomain;
    if (b && b.length === 2 && isFinite(b[0]) && isFinite(b[1])) {
      var dom = BHTL.clampDomain([startMs, endMs], b);
      if (!(dom[1] > dom[0])) return false;
      state.domain = dom;
    } else {
      state.domain = [startMs, endMs];
    }
    state.domainPreset = "custom";
    domainSel.value = "custom";
    setErr("");
    render();
    return true;
  },
  restoreDomainState: function (snap) {
    if (!snap || !snap.domain || snap.domain.length !== 2) return false;
    var a = Number(snap.domain[0]), b = Number(snap.domain[1]);
    if (!isFinite(a) || !isFinite(b) || !(b > a)) return false;
    state.domain = [a, b];
    state.domainPreset = snap.domainPreset || "custom";
    domainSel.value = snap.selectValue || "custom";
    setErr("");
    render();
    return true;
  }
};"#;

/// `(sec_start, inner_start, inner_end, sec_end)`：section 非嵌套（全仓面板 inner 均无 `<section>`）。
pub fn find_section_bounds(html: &str, id: &str) -> Option<(usize, usize, usize, usize)> {
    let open_prefix = format!("<section id=\"{id}\"");
    let s = html.find(&open_prefix)?;
    let gt = html[s..].find('>')? + s;
    let close = "</section>";
    let ce = html[gt + 1..].find(close)? + gt + 1;
    Some((s, gt + 1, ce, ce + close.len()))
}

fn replace_section(html: &str, id: &str, new_section: &str) -> Result<String, OutputError> {
    let (s, _is, _ie, e) = find_section_bounds(html, id)
        .ok_or_else(|| OutputError::Internal(format!("v2 splice missing section {id}")))?;
    let mut out = String::with_capacity(html.len() - (e - s) + new_section.len());
    out.push_str(&html[..s]);
    out.push_str(new_section);
    out.push_str(&html[e..]);
    Ok(out)
}

fn button_html(key: &str, label: &str) -> String {
    format!(
        "<button data-tab=\"{}\">{label}</button>",
        html_escape(key),
        label = html_escape(label)
    )
}

fn build_nav(groups: &[(String, Vec<(String, String)>)], first_key: &str) -> String {
    let mut h = String::from("<nav>\n");
    for (gi, (gname, items)) in groups.iter().enumerate() {
        if items.is_empty() {
            continue;
        }
        if gi > 0 && h != "<nav>\n" {
            h.push_str("<span style=\"color:#64748b;padding:6px 4px;font-size:12px\" aria-hidden=\"true\">│</span>");
        }
        let _ = gname;
        for (key, label) in items {
            let mut b = button_html(key, label);
            if key == first_key {
                b = b.replacen("<button ", "<button class=\"active\" ", 1);
            }
            h.push_str(&b);
            h.push('\n');
        }
    }
    h.push_str("</nav>");
    h
}

pub fn assemble_v2_html(
    v1_html: &str,
    tl_script: &str,
    extra: &HtmlV2Extra<'_>,
    ctx: &V2BuildContext<'_>,
) -> Result<String, OutputError> {
    let (bridged_tl_script, bridge_attached) = attach_timeline_bridge(tl_script);

    // 1. 收集 v1 各 section inner（作为新面板 `<details>` 原始数据区，只保留一份，避免 id 重复）
    let section_ids = [
        "summary",
        "capabilities",
        "series",
        "timeline",
        "evidence",
        "findings",
        "vendor",
        "job-pairs",
        "history-findings",
        "jbc-diagnostics",
        "ctf",
        "gcf",
        "awl",
        "fgs",
        "wmct",
    ];
    let mut raw_inners: BTreeMap<String, String> = BTreeMap::new();
    for id in section_ids {
        if let Some((_s, is, ie, _e)) = find_section_bounds(v1_html, &format!("tab-{id}")) {
            raw_inners.insert(id.to_string(), v1_html[is..ie].to_string());
        }
    }
    if let Some(s) = raw_inners.get_mut("summary") {
        let legacy_ov = crate::report_overview::render_summary_overview_cards(
            ctx.records,
            ctx.overview_raw_text,
        );
        if !legacy_ov.is_empty() && s.contains(&legacy_ov) {
            *s = s.replacen(&legacy_ov, "", 1);
        }
    }

    let pctx = crate::report_v2_panels::PanelsCtx {
        records: ctx.records,
        caps: ctx.caps,
        detail: ctx.detail,
        series_meta: ctx.series_meta,
        window: ctx.window,
        power_facts: ctx.power_facts.clone(),
        findings: ctx.findings,
        tz_name: ctx.tz_name.clone(),
        job_pairs: ctx.job_pairs,
        history_findings: ctx.history_findings,
        jbc: ctx.jbc,
        ctf: ctx.ctf,
        gcf: ctx.gcf,
        awl: ctx.awl,
        fgs: ctx.fgs,
        wmct: ctx.wmct,
        fgs_lifecycle_events: ctx.fgs_lifecycle_events,
        overview_raw_text: ctx.overview_raw_text,
        power: extra.power,
        panel_notes: &extra.panel_notes,
        raw_inner: &raw_inners,
        timeline_view: ctx.timeline_view,
        suspend_chain: ctx.suspend_chain,
        connectivity: ctx.connectivity,
    };

    // 2. 首屏 key（仅在该页签实际挂载时采用）
    let has_tl_section = raw_inners.contains_key("timeline");
    let has_power_section = true; // tab-power 总是挂（内部含降级/累计说明）
    let first_key = match extra.default_first_tab.as_deref() {
        Some("power") if has_power_section => "power".to_string(),
        Some("summary") => "summary".to_string(),
        Some("timeline") if has_tl_section => "timeline".to_string(),
        _ => {
            if extra.power.has_battery_data {
                "power".to_string()
            } else if has_tl_section {
                "timeline".to_string()
            } else {
                "summary".to_string()
            }
        }
    };

    // 3. 构建所有 v2 section 并替换（Timeline 保持原 inner 不动，只重写开标签）
    let mut html = inject_scoped_css_into_v1(v1_html);

    // 先组装面板字符串（不依赖 html 可变借用）
    let sec_summary = crate::report_v2_panels::summary_section(&pctx);
    let sec_power = crate::report_v2_panels::power_section(&pctx, bridge_attached);
    let sec_caps = crate::report_v2_panels::capabilities_section(&pctx);
    let sec_series = crate::report_v2_panels::series_section(&pctx);
    let sec_ev = crate::report_v2_panels::evidence_section(&pctx);
    let sec_find = crate::report_v2_panels::findings_section(&pctx);
    let sec_jp = crate::report_v2_panels::job_pairs_section(&pctx);
    let sec_b2 = crate::report_v2_panels::b2_section(&pctx);
    let sec_jbc = crate::report_v2_panels::jbc_section(&pctx);
    let sec_ctf = crate::report_v2_panels::ctf_section(&pctx);
    let sec_gcf = crate::report_v2_panels::gcf_section(&pctx);
    let sec_awl = crate::report_v2_panels::awl_section(&pctx);
    let sec_fgs = crate::report_v2_panels::fgs_section(&pctx);
    let sec_wmct = crate::report_v2_panels::wmct_section(&pctx);
    let sec_suspend_chain = crate::report_v2_panels::suspend_chain_section(&pctx);
    let sec_connectivity = crate::report_v2_panels::connectivity_section(&pctx);

    html = replace_section(&html, "tab-summary", &sec_summary)?;
    html = replace_section(&html, "tab-capabilities", &sec_caps)?;
    html = replace_section(&html, "tab-series", &sec_series)?;
    html = replace_section(&html, "tab-evidence", &sec_ev)?;
    html = replace_section(&html, "tab-findings", &sec_find)?;
    if let Some(s) = sec_jp {
        if find_section_bounds(&html, "tab-job-pairs").is_some() {
            html = replace_section(&html, "tab-job-pairs", &s)?;
        }
    }
    if let Some(s) = sec_b2 {
        if find_section_bounds(&html, "tab-history-findings").is_some() {
            html = replace_section(&html, "tab-history-findings", &s)?;
        }
    }
    if let Some(s) = sec_jbc {
        if find_section_bounds(&html, "tab-jbc-diagnostics").is_some() {
            html = replace_section(&html, "tab-jbc-diagnostics", &s)?;
        }
    }
    if let Some(s) = sec_ctf {
        if find_section_bounds(&html, "tab-ctf").is_some() {
            html = replace_section(&html, "tab-ctf", &s)?;
        }
    }
    if let Some(s) = sec_gcf {
        if find_section_bounds(&html, "tab-gcf").is_some() {
            html = replace_section(&html, "tab-gcf", &s)?;
        }
    }
    if let Some(s) = sec_awl {
        if find_section_bounds(&html, "tab-awl").is_some() {
            html = replace_section(&html, "tab-awl", &s)?;
        }
    }
    if let Some(s) = sec_fgs {
        if find_section_bounds(&html, "tab-fgs").is_some() {
            html = replace_section(&html, "tab-fgs", &s)?;
        }
    }
    if let Some(s) = sec_wmct {
        if find_section_bounds(&html, "tab-wmct").is_some() {
            html = replace_section(&html, "tab-wmct", &s)?;
        }
    }

    // Timeline 开标签重写，inner 逐字不动
    let (ts, tis, tie, te) = find_section_bounds(&html, "tab-timeline")
        .ok_or_else(|| OutputError::Internal("v2 missing tab-timeline".into()))?;
    let tl_inner = html[tis..tie].to_string();
    let tl_sec = format!("<section id=\"tab-timeline\">{tl_inner}</section>");
    html = format!("{}{}{}", &html[..ts], tl_sec, &html[te..]);

    // 在 Timeline 前插入 tab-power 与 T1 上下文条，校准面板置于 Timeline section 之后（均在 <main> 内 section 之外）
    let (ts2, _tis2, _tie2, _te2) = find_section_bounds(&html, "tab-timeline")
        .ok_or_else(|| OutputError::Internal("v2 missing tab-timeline before insert".into()))?;
    let ctx_bar = if bridge_attached {
        "<div class=\"pv2-root pv2-tl-context\" id=\"pv2-tl-context\" hidden><div class=\"pv2-ctx-inner\"><span id=\"pv2-tl-context-text\"></span><span><button type=\"button\" class=\"pv2-btn\" id=\"pv2-tl-restore\">恢复之前时间范围</button> <button type=\"button\" class=\"pv2-btn\" id=\"pv2-tl-reset\">回到默认缩放</button> <button type=\"button\" class=\"pv2-btn\" id=\"pv2-tl-dismiss\">收起提示（保持当前视图）</button></span></div></div>\n"
    } else {
        ""
    };
    let tl_calibration =
        crate::report_v2_panels::timeline_calibration_panel(&pctx, first_key != "timeline");
    let tl_outer = format!("{ctx_bar}{tl_calibration}");
    let mut insert_block = format!("{tl_outer}{sec_power}\n");
    if let Some(s) = sec_suspend_chain {
        insert_block.push_str(&s);
        insert_block.push('\n');
    }
    if let Some(s) = sec_connectivity {
        insert_block.push_str(&s);
        insert_block.push('\n');
    }
    html = format!("{}{}{}", &html[..ts2], insert_block, &html[ts2..]);

    // 统一顶层 `<section>` active class（确保全页恰 1 个 section.active）
    let main_s = html
        .find("<main>")
        .ok_or_else(|| OutputError::Internal("v2 missing <main>".into()))?
        + "<main>".len();
    let main_e = html[main_s..]
        .find("</main>")
        .map(|p| main_s + p)
        .ok_or_else(|| OutputError::Internal("v2 missing </main>".into()))?;
    let main_body = &html[main_s..main_e];
    let desired_order = [
        "summary",
        "power",
        "vendor",
        "timeline",
        "job-pairs",
        "fgs",
        "jbc-diagnostics",
        "awl",
        "wmct",
        "suspend-chain",
        "history-findings",
        "findings",
        "ctf",
        "gcf",
        "connectivity",
        "capabilities",
        "series",
        "evidence",
    ];
    let mut main_cur = main_body.to_string();
    let mut ctx_bar_keep = String::new();
    if !ctx_bar.is_empty() {
        if let Some(cp) = main_cur.find(ctx_bar) {
            ctx_bar_keep = ctx_bar.to_string();
            main_cur.replace_range(cp..cp + ctx_bar.len(), "");
        }
    }
    let mut tl_calib_keep = String::new();
    if !tl_calibration.is_empty() {
        if let Some(cp) = main_cur.find(&tl_calibration) {
            tl_calib_keep = tl_calibration.clone();
            main_cur.replace_range(cp..cp + tl_calibration.len(), "");
        }
    }
    let mut sec_map: BTreeMap<String, String> = BTreeMap::new();
    for k in desired_order {
        let id = format!("tab-{k}");
        if let Some((s, _is, _ie, e)) = find_section_bounds(&main_cur, &id) {
            sec_map.insert(k.to_string(), main_cur[s..e].to_string());
            main_cur.replace_range(s..e, "");
        }
    }
    let mut rebuilt_body = String::with_capacity(main_body.len());
    let mut present_keys: Vec<String> = Vec::new();
    for k in desired_order {
        if let Some(sec) = sec_map.remove(k) {
            if k == "timeline" {
                rebuilt_body.push_str(&ctx_bar_keep);
            }
            let gt = sec
                .find('>')
                .ok_or_else(|| OutputError::Internal(format!("v2 bad section tag for {k}")))?;
            let cls = if k == first_key {
                " class=\"active\""
            } else {
                ""
            };
            rebuilt_body.push_str(&format!("<section id=\"tab-{k}\"{cls}>"));
            rebuilt_body.push_str(&sec[gt + 1..]);
            rebuilt_body.push('\n');
            if k == "timeline" {
                rebuilt_body.push_str(&tl_calib_keep);
                rebuilt_body.push('\n');
            }
            present_keys.push(k.to_string());
        }
    }
    if !main_cur.trim().is_empty() {
        rebuilt_body.push_str(&main_cur);
    }
    html = format!("{}{}{}", &html[..main_s], rebuilt_body, &html[main_e..]);

    // 分组 nav（只列实际挂载的页签）
    let has = |k: &str| present_keys.iter().any(|p| p == k);
    let pick = |k: &str, label: &str| -> Option<(String, String)> {
        if has(k) {
            Some((k.to_string(), label.to_string()))
        } else {
            None
        }
    };
    let pick_first = |cands: &[&str], label: &str| -> Option<(String, String)> {
        for c in cands {
            if has(c) {
                return Some(((*c).to_string(), label.to_string()));
            }
        }
        None
    };
    let job_label = if has("job-pairs") && has("fgs") {
        "任务与 FGS"
    } else if has("job-pairs") {
        "Job Pairs"
    } else if has("fgs") {
        "前台服务 FGS"
    } else {
        "JBC 诊断"
    };
    let lock_label = if has("awl") && has("wmct") {
        "唤醒与组播锁"
    } else if has("awl") {
        "AWL 唤醒锁"
    } else {
        "组播锁 WMCT"
    };
    let cap_label = if has("capabilities") && has("series") {
        "能力与序列"
    } else if has("capabilities") {
        "Capabilities"
    } else {
        "Series"
    };
    let groups: Vec<(String, Vec<(String, String)>)> = vec![
        (
            "总览".into(),
            [
                pick("summary", "Summary"),
                pick("power", "耗电洞察"),
                pick("vendor", "Vendor"),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
        (
            "时间轴".into(),
            [pick("timeline", "Timeline")]
                .into_iter()
                .flatten()
                .collect(),
        ),
        (
            "后台与锁".into(),
            [
                pick_first(&["job-pairs", "fgs", "jbc-diagnostics"], job_label),
                pick_first(&["awl", "wmct"], lock_label),
                pick("suspend-chain", "休眠链 Suspend"),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
        (
            "异常信号".into(),
            [pick_first(&["history-findings", "findings"], "异常信号")]
                .into_iter()
                .flatten()
                .collect(),
        ),
        (
            "CPU".into(),
            [pick_first(&["ctf", "gcf"], "CPU 频率")]
                .into_iter()
                .flatten()
                .collect(),
        ),
        (
            "射频与网络".into(),
            [pick("connectivity", "连接事实 Connectivity")]
                .into_iter()
                .flatten()
                .collect(),
        ),
        (
            "数据与证据".into(),
            [
                pick_first(&["capabilities", "series"], cap_label),
                pick("evidence", "Evidence"),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
    ];
    let merged_group_members: Vec<Vec<&str>> = vec![
        vec!["job-pairs", "fgs", "jbc-diagnostics"],
        vec!["awl", "wmct"],
        vec!["history-findings", "findings"],
        vec!["ctf", "gcf"],
        vec!["capabilities", "series"],
    ];
    let mut shell_groups: Vec<ShellTabGroup> = Vec::new();
    for members in merged_group_members {
        let present: Vec<String> = members
            .into_iter()
            .filter(|m| has(m))
            .map(|m| m.to_string())
            .collect();
        if present.len() > 1 {
            shell_groups.push(ShellTabGroup {
                lead: present[0].clone(),
                members: present,
            });
        }
    }
    let nav_new = build_nav(&groups, &first_key);
    let nav_s2 = html
        .find("<nav>")
        .ok_or_else(|| OutputError::Internal("v2 missing nav 2".into()))?;
    let nav_e2 = html[nav_s2..]
        .find("</nav>")
        .map(|p| nav_s2 + p + "</nav>".len())
        .ok_or_else(|| OutputError::Internal("v2 missing nav close 2".into()))?;
    let mut out = format!("{}{}{}", &html[..nav_s2], nav_new, &html[nav_e2..]);

    // 移除原全局 nav 清扫脚本（v2 专用 switchTab 取代）
    if out.matches(ORIG_NAV_JS_RENDERED).count() == 1 {
        out = out.replacen(ORIG_NAV_JS_RENDERED, "", 1);
    }

    // 吸顶顶部视图按钮条（独立 <style> 块，不混入受作用域校验的 V2_CSS 切片）
    if !out.contains("pv2-sticky-nav-style") {
        if let Some(head_pos) = out.rfind("</head>") {
            out.insert_str(
                head_pos,
                "<style data-pv2-sticky-nav=\"pv2-sticky-nav-style\">nav { position: sticky; top: 0; z-index: 60; box-shadow: 0 1px 4px rgba(15,23,42,0.18); }</style>\n",
            );
        }
    }

    // 替换 bridged tl_script（若在 v1 中存在原 tl_script 文本）
    if bridge_attached && tl_script != bridged_tl_script && out.matches(tl_script).count() == 1 {
        out = out.replacen(tl_script, &bridged_tl_script, 1);
    }

    // 顶部 header 换成 v2 整洁版（去掉抓取时间/容器/主条目，保留 v1 header 字节不动）
    if let Some(hs) = out.find("<header class=\"ov-top\">") {
        if let Some(rel_he) = out[hs..].find("</header>") {
            let he = hs + rel_he + "</header>".len();
            let v2_header = crate::report_overview::render_v2_top_header(
                ctx.records,
                ctx.overview_raw_text,
                ctx.tz_name.as_deref(),
            );
            out.replace_range(hs..he, &v2_header);
        }
    }
    if out.matches("<html lang=\"en\">").count() == 1 {
        out = out.replacen("<html lang=\"en\">", "<html lang=\"zh-CN\">", 1);
    }
    if out
        .matches("<title>bhistorian static report</title>")
        .count()
        == 1
    {
        out = out.replacen(
            "<title>bhistorian static report</title>",
            "<title>耗电分析报告</title>",
            1,
        );
    }

    // v2 专属补充 CSS（独立 <style> 标签且带属性，不混入 V2_CSS，不影响 v1 与非 v2 vendor R4）
    if let Some(head_pos) = out.rfind("</head>") {
        let extra_css_tag = format!(
            "<style data-pv2-extra-style=\"1\">{}{}</style>\n",
            crate::report_v2_i18n::V2_EXTRA_CSS,
            V2_TIMELINE_CALIBRATION_CSS
        );
        out.insert_str(head_pos, &extra_css_tag);
    }

    // 在 </body> 前追加 v2 外壳脚本（i18n 脚本单独 <script> 标签放在其后，互不混入）
    let shell_js = build_v2_shell_script(&present_keys, &shell_groups, bridge_attached)?;
    if let Some(body_pos) = out.rfind("</body>") {
        out.insert_str(body_pos, &shell_js);
    }
    let lang_dock = "<div class=\"pv2-lang-dock\" role=\"group\" aria-label=\"报告语言\"><button type=\"button\" class=\"pv2-lang-btn pv2-lang-on\" data-pv2-lang=\"zh\">中文</button><button type=\"button\" class=\"pv2-lang-btn\" data-pv2-lang=\"en\">EN</button></div>\n";
    let i18n_tag = crate::report_v2_i18n::v2_i18n_script_tag()?;
    if let Some(body_pos) = out.rfind("</body>") {
        out.insert_str(body_pos, lang_dock);
        out.insert_str(body_pos + lang_dock.len(), &i18n_tag);
    }

    // 严格自检：恰 1 个顶层 section.active、恰 1 个 nav button.active、无嵌套/额外 <section>
    let main_s2 = out.find("<main>").unwrap_or(0);
    let main_e2 = out.find("</main>").unwrap_or(out.len());
    let main_slice = &out[main_s2..main_e2];
    let sections_total = main_slice.matches("<section ").count();
    if sections_total != present_keys.len() {
        return Err(OutputError::Internal(format!(
            "v2 section nesting check failed: sections_total={sections_total} present_keys={}",
            present_keys.len()
        )));
    }
    let active_sec_count = main_slice.matches("<section id=\"tab-").count();
    let active_sec_tag_count = main_slice
        .split("<section ")
        .skip(1)
        .filter(|s| s[..s.find('>').unwrap_or(0)].contains("class=\"active\""))
        .count();
    let nav_s_safe = nav_s2_final(&out);
    let nav_slice = if nav_s_safe < main_s2 {
        &out[nav_s_safe..main_s2]
    } else {
        ""
    };
    let active_nav_count = nav_slice.matches("<button class=\"active\"").count();
    if active_sec_tag_count != 1 || active_nav_count != 1 || active_sec_count != present_keys.len()
    {
        return Err(OutputError::Internal(format!(
            "v2 active uniqueness failed: sec_active={active_sec_tag_count} nav_active={active_nav_count}"
        )));
    }
    Ok(out)
}

fn nav_s2_final(html: &str) -> usize {
    html.find("<nav>").unwrap_or(0)
}

#[derive(serde::Serialize)]
struct ShellTabGroup {
    lead: String,
    members: Vec<String>,
}

fn build_v2_shell_script(
    v2_tabs: &[String],
    shell_groups: &[ShellTabGroup],
    bridge_attached: bool,
) -> Result<String, OutputError> {
    let tabs_json = json_for_script(&v2_tabs)?;
    let groups_json = json_for_script(&shell_groups)?;
    // ES5 兼容脚本：禁止 toLocaleString / new Date / Date.now / Math.random / 外部请求。
    // 所有排序比较只读 Rust 预写整数 data-* 属性（整数差在 ±2^53 内精确，无浮点舍入）。
    let js_body = r##"
"use strict";
var V2_TABS = __TABS_JSON__;
var V2_GROUPS = __GROUPS_JSON__;
var tlCtxActive = false;
var tlCtxDismissed = false;
var tlCtxOriginSnap = null;

function byId(id) { return document.getElementById(id); }
function currentScrollY() {
  if (typeof window.pageYOffset === "number") return window.pageYOffset;
  if (document.documentElement && typeof document.documentElement.scrollTop === "number") return document.documentElement.scrollTop;
  return 0;
}
function navHeightPx() {
  var n = document.querySelector ? document.querySelector("nav") : null;
  if (n) {
    if (typeof n.offsetHeight === "number" && n.offsetHeight > 0) return n.offsetHeight;
    if (n.getBoundingClientRect) { var r = n.getBoundingClientRect(); if (r && r.height) return r.height; }
  }
  return 0;
}
function scrollToY(y) {
  if (typeof window.scrollTo === "function") { try { window.scrollTo(0, y); } catch (e) {} }
}
function scrollElementBelowNav(el) {
  if (!el || !el.getBoundingClientRect) return;
  var r = el.getBoundingClientRect();
  if (!r || typeof r.top !== "number") return;
  var y = r.top + currentScrollY() - navHeightPx() - 8;
  scrollToY(y > 0 ? y : 0);
}
function syncTlContext(key) {
  var ctx = byId("pv2-tl-context");
  if (ctx) ctx.hidden = (key !== "timeline" || !tlCtxActive || tlCtxDismissed);
  var calibration = byId("pv2-timeline-calibration");
  if (calibration) calibration.hidden = (key !== "timeline");
}
function groupForKey(key) {
  for (var g = 0; g < V2_GROUPS.length; g++) {
    if (V2_GROUPS[g].members.indexOf(key) >= 0) return V2_GROUPS[g];
  }
  return null;
}
function switchTab(key) {
  if (V2_TABS.indexOf(key) < 0) return false;
  var target = byId("tab-" + key);
  if (!target) return false;
  var keepY = currentScrollY();
  var grp = groupForKey(key);
  var activeKeys = grp ? grp.members : [key];
  var leadKey = grp ? grp.lead : key;
  for (var i = 0; i < V2_TABS.length; i++) {
    var s = byId("tab-" + V2_TABS[i]);
    if (s) {
      if (activeKeys.indexOf(V2_TABS[i]) >= 0) s.classList.add("active");
      else s.classList.remove("active");
    }
  }
  var btns = document.querySelectorAll("nav button[data-tab]");
  for (var j = 0; j < btns.length; j++) {
    if (btns[j].getAttribute("data-tab") === leadKey) btns[j].classList.add("active");
    else btns[j].classList.remove("active");
  }
  syncTlContext(key);
  var mainEl = document.querySelector ? document.querySelector("main") : null;
  var targetY = null;
  if (mainEl && typeof mainEl.offsetTop === "number" && mainEl.offsetTop >= 0) {
    targetY = mainEl.offsetTop - navHeightPx();
  } else if (mainEl && mainEl.getBoundingClientRect) {
    var curAfterToggle = currentScrollY();
    var mr = mainEl.getBoundingClientRect();
    if (mr && typeof mr.top === "number") targetY = mr.top + curAfterToggle - navHeightPx();
  }
  if (targetY !== null && targetY >= 0) {
    if (keepY > targetY + 4) scrollToY(targetY);
    else scrollToY(keepY);
  } else {
    scrollToY(keepY);
  }
  if (key === "timeline" && byId("tl-svg-host")) {
    var ev;
    try { ev = new Event("resize"); }
    catch (e) { ev = document.createEvent("Event"); ev.initEvent("resize", false, false); }
    window.dispatchEvent(ev);
  }
  return true;
}

var navBtns = document.querySelectorAll("nav button[data-tab]");
for (var ni = 0; ni < navBtns.length; ni++) {
  navBtns[ni].addEventListener("click", function () { switchTab(this.getAttribute("data-tab")); });
}

function closestAttr(el, attrName) {
  var t = el;
  while (t && t !== document) {
    if (t.getAttribute && t.getAttribute(attrName) !== null) return t;
    t = t.parentNode;
  }
  return null;
}

document.addEventListener("click", function (ev) {
  var t = closestAttr(ev.target, "data-v2-goto");
  if (!t) return;
  var key = t.getAttribute("data-v2-goto");
  if (!switchTab(key)) return;
  if (key === "vendor") {
    var vp = t.getAttribute("data-vendor-preset");
    if (vp && typeof window.BhVendorSelectPreset === "function") window.BhVendorSelectPreset(vp);
  }
  var anchor = t.getAttribute("data-v2-anchor");
  if (anchor && key !== "timeline") {
    var card = byId(anchor);
    if (card && card.getAttribute("data-dw-card") === "1") {
      var chgEl0 = byId("pv2-include-charge");
      if (card.getAttribute("data-charge-dom") === "1" && chgEl0) chgEl0.checked = true;
      var tierEl0 = byId("pv2-tier");
      if (tierEl0) {
        var tlist = (" " + (card.getAttribute("data-tiers") || "") + " ");
        if (tlist.indexOf(" " + tierEl0.value + " ") < 0) {
          var firstTier = String(card.getAttribute("data-tiers") || "").split(" ")[0];
          if (firstTier) tierEl0.value = firstTier;
        }
      }
      applyPowerFilter();
      if (card.style.display === "none") {
        var maxEl0 = byId("pv2-max-show");
        if (maxEl0) maxEl0.value = "999";
        applyPowerFilter();
      }
      var fold0 = card.querySelector ? card.querySelector("details.pv2-dw-fold") : null;
      if (fold0) fold0.open = true;
    }
    scrollElementBelowNav(card);
  }
});

document.addEventListener("click", function (ev) {
  var t = closestAttr(ev.target, "data-v2-scroll");
  if (!t) return;
  var id = t.getAttribute("data-v2-scroll");
  var el = byId(id);
  if (el) scrollElementBelowNav(el);
});

// T0：仅打开 Timeline（切页＋宽度自校正，不改横轴/筛选）
document.addEventListener("click", function (ev) {
  var t = closestAttr(ev.target, "data-tl-open");
  if (!t) return;
  switchTab("timeline");
});

// T1：用户显式点击「在 Timeline 聚焦此窗」
document.addEventListener("click", function (ev) {
  var t = closestAttr(ev.target, "data-tl-focus");
  if (!t) return;
  var br = window.BhTimelineBridge;
  if (!br) return;
  var fromMs = Number(t.getAttribute("data-tl-focus-from-ms"));
  var toMs = Number(t.getAttribute("data-tl-focus-to-ms"));
  var wasActive = tlCtxActive;
  var snapBefore = br.getDomainState();
  var ok = br.focusWindow(fromMs, toMs);
  if (!ok) {
    var card0 = closestAttr(t, "data-dw-card");
    var msg = card0 && card0.querySelector ? card0.querySelector(".pv2-tl-msg") : null;
    if (msg) msg.textContent = "该时段不在 Timeline 可用时间范围内";
    return;
  }
  if (!wasActive) tlCtxOriginSnap = snapBefore;
  tlCtxActive = true;
  tlCtxDismissed = false;
  var ctxText = byId("pv2-tl-context-text");
  if (ctxText) {
    var label = t.getAttribute("data-ctx-label") || "";
    var extra = t.getAttribute("data-narrow-warn") === "1" ? "（窗口窄于全时段 1/512，滚轮缩小/拖拽平移可用，继续放大按 Timeline 原生步进规则调整）" : "";
    ctxText.textContent = label + extra;
  }
  switchTab("timeline");
  var ctxBar = byId("pv2-tl-context");
  if (ctxBar) scrollElementBelowNav(ctxBar);
});

(function () {
  var rb = byId("pv2-tl-restore"), zb = byId("pv2-tl-reset"), db = byId("pv2-tl-dismiss");
  if (rb) rb.addEventListener("click", function () {
    var br = window.BhTimelineBridge;
    if (br && tlCtxOriginSnap) br.restoreDomainState(tlCtxOriginSnap);
    tlCtxOriginSnap = null; tlCtxActive = false; tlCtxDismissed = false;
    syncTlContext("timeline");
  });
  if (zb) zb.addEventListener("click", function () {
    var z = byId("tl-zoom-reset");
    if (z) z.click();
    tlCtxOriginSnap = null; tlCtxActive = false; tlCtxDismissed = false;
    syncTlContext("timeline");
  });
  if (db) db.addEventListener("click", function () {
    tlCtxDismissed = true;
    syncTlContext("timeline");
  });
})();

// 耗电时段卡筛选（先按档位+充电过滤，再按所选排序，最后取前 K；整数属性比较）
function applyPowerFilter() {
  var host = byId("pv2-win-cards");
  if (!host) return;
  var tierEl = byId("pv2-tier"), maxEl = byId("pv2-max-show"), sortEl = byId("pv2-win-sort"), chgEl = byId("pv2-include-charge");
  var tier = tierEl ? tierEl.value : "standard";
  var maxShow = maxEl ? parseInt(maxEl.value, 10) : 8;
  if (!(maxShow > 0)) maxShow = 8;
  var sortMode = sortEl ? sortEl.value : "time";
  var includeCharge = chgEl ? !!chgEl.checked : false;
  var cards = host.querySelectorAll("[data-dw-card]");
  var arr = [];
  for (var i = 0; i < cards.length; i++) arr.push(cards[i]);
  var sortKey = "data-sort-mah";
  if (sortMode === "pcth") sortKey = "data-sort-pcth";
  else if (sortMode === "dur") sortKey = "data-sort-dur";
  arr.sort(function (a, b) {
    if (sortMode === "time") {
      var fa0 = Number(a.getAttribute("data-from-us") || "0");
      var fb0 = Number(b.getAttribute("data-from-us") || "0");
      if (fa0 !== fb0) return fa0 < fb0 ? -1 : 1;
    } else {
      var va = Number(a.getAttribute(sortKey) || "0");
      var vb = Number(b.getAttribute(sortKey) || "0");
      if (va !== vb) return vb > va ? 1 : -1;
    }
    var fa = Number(a.getAttribute("data-from-us") || "0");
    var fb = Number(b.getAttribute("data-from-us") || "0");
    if (fa !== fb) return fa < fb ? -1 : 1;
    var ra = parseInt(a.getAttribute("data-rank-int") || "0", 10);
    var rb = parseInt(b.getAttribute("data-rank-int") || "0", 10);
    return ra - rb;
  });
  var matched = 0, visible = 0;
  var ovState = {};
  for (var k = 0; k < arr.length; k++) {
    var c = arr[k];
    var tiers = " " + (c.getAttribute("data-tiers") || "") + " ";
    var chargeDom = c.getAttribute("data-charge-dom") === "1";
    var tierOk = tiers.indexOf(" " + tier + " ") >= 0;
    var chgOk = includeCharge || !chargeDom;
    var show = false;
    if (tierOk && chgOk) {
      matched++;
      if (matched <= maxShow) { show = true; visible++; }
    }
    c.style.display = show ? "" : "none";
    host.appendChild(c);
    var cidKey = c.getAttribute("id");
    if (cidKey) ovState[cidKey] = { seq: show ? visible : 0, matched: tierOk && chgOk, charge: chargeDom };
    if (c.querySelector) {
      var sb = c.querySelector("[data-dw-seq-badge]");
      if (sb) {
        if (show) { sb.textContent = "图注 #" + visible; if (sb.style) sb.style.display = ""; }
        else { sb.textContent = ""; if (sb.style) sb.style.display = "none"; }
      }
      var sq = c.querySelector("[data-dw-seqnum]");
      if (sq) {
        if (show) { sq.textContent = "#" + visible; if (sq.style) sq.style.display = ""; }
        else { sq.textContent = ""; if (sq.style) sq.style.display = "none"; }
      }
    }
  }
  var vc = byId("pv2-visible-count");
  if (vc) {
    var tip = "";
    if (matched === 0 && !includeCharge) tip = "（可切换宽松档或勾选含插电时段）";
    vc.textContent = "符合当前筛选 " + matched + " 个 · 当前显示 " + visible + " 个" + tip;
  }
  syncDrainOverview(ovState);
}
["pv2-tier", "pv2-max-show", "pv2-win-sort", "pv2-include-charge"].forEach(function (id) {
  var el = byId(id);
  if (el) {
    el.addEventListener("change", applyPowerFilter);
  }
});

function applyCardRows(card) {
  if (!card) return;
  var sel = card.querySelector ? card.querySelector("select.pv2-app-sort") : null;
  var fsel = card.querySelector ? card.querySelector("select.pv2-app-filter") : null;
  var tbody = card.querySelector ? card.querySelector("tbody.pv2-app-tbody") : null;
  if (!tbody) return;
  var key = sel ? sel.value : "hold";
  var mode = fsel ? fsel.value : "all";
  var showAll = card.getAttribute("data-show-all") === "1";
  var rows = [];
  for (var i = 0; i < tbody.rows.length; i++) rows.push(tbody.rows[i]);
  var attr = "data-k-hold";
  if (key === "cov") attr = "data-k-cov";
  else if (key === "job") attr = "data-k-job";
  else if (key === "jobc") attr = "data-k-jobc";
  else if (key === "cpu") attr = "data-k-cpu";
  else if (key === "wake") attr = "data-k-wake";
  else if (key === "etw") attr = "data-k-etw";
  rows.sort(function (a, b) {
    var va = Number(a.getAttribute(attr) || "0"), vb = Number(b.getAttribute(attr) || "0");
    if (va !== vb) return vb - va;
    return Number(a.getAttribute("data-uid-num") || "0") - Number(b.getAttribute("data-uid-num") || "0");
  });
  var visIdx = 0, totalShownFilter = 0;
  for (var r = 0; r < rows.length; r++) {
    var row = rows[r];
    var sysRow = row.getAttribute("data-sys") === "1";
    var passFilter = (mode === "all" || !sysRow);
    if (passFilter) totalShownFilter++;
    var extraHidden = (!showAll && row.getAttribute("data-extra") === "1");
    var show = passFilter && !extraHidden;
    row.style.display = show ? "" : "none";
    tbody.appendChild(row);
    if (show) {
      visIdx++;
      var c0 = row.cells ? row.cells[0] : null;
      if (c0) c0.textContent = String(visIdx);
    }
  }
  var btn = card.querySelector ? card.querySelector("button[data-toggle-rest]") : null;
  if (btn) {
    var passHidden = 0, passTotal = 0;
    for (var q2 = 0; q2 < rows.length; q2++) {
      var rw = rows[q2];
      var passF = (mode === "all" || rw.getAttribute("data-sys") !== "1");
      if (passF) {
        passTotal++;
        if (rw.getAttribute("data-extra") === "1") passHidden++;
      }
    }
    btn.style.display = passTotal > 10 ? "" : "none";
    btn.textContent = showAll ? "收起非 Top 10 行" : ("展开其余 " + passHidden + " 个 UID");
  }
}
(function () {
  var host = byId("pv2-win-cards");
  if (!host) return;
  host.addEventListener("change", function (ev) {
    var t = ev.target;
    if (!t || !t.className) return;
    var cn = String(t.className);
    if (cn.indexOf("pv2-app-sort") >= 0 || cn.indexOf("pv2-app-filter") >= 0) {
      applyCardRows(closestAttr(t, "data-dw-card"));
    }
  });
  host.addEventListener("click", function (ev) {
    var t = closestAttr(ev.target, "data-toggle-rest");
    if (!t) return;
    var card = closestAttr(t, "data-dw-card");
    if (!card) return;
    var cur = card.getAttribute("data-show-all") === "1";
    card.setAttribute("data-show-all", cur ? "0" : "1");
    applyCardRows(card);
  });
})();

(function () {
  var bOpen = byId("pv2-dw-open-all"), bClose = byId("pv2-dw-close-all"), hostEl = byId("pv2-win-cards");
  function setAllFolds(openState) {
    if (!hostEl || !hostEl.querySelectorAll) return;
    var cards = hostEl.querySelectorAll("[data-dw-card]");
    for (var i = 0; i < cards.length; i++) {
      if (cards[i].style && cards[i].style.display === "none") continue;
      var f = cards[i].querySelector ? cards[i].querySelector("details.pv2-dw-fold") : null;
      if (f) f.open = openState;
    }
  }
  if (bOpen && bOpen.addEventListener) bOpen.addEventListener("click", function () { setAllFolds(true); });
  if (bClose && bClose.addEventListener) bClose.addEventListener("click", function () { setAllFolds(false); });
})();

// Capabilities 状态筛选 chips
var capChips = document.querySelectorAll("[data-cap-chip]");
for (var ci = 0; ci < capChips.length; ci++) {
  capChips[ci].addEventListener("click", function () {
    var want = this.getAttribute("data-cap-chip");
    for (var j = 0; j < capChips.length; j++) {
      if (capChips[j].getAttribute("data-cap-chip") === want) capChips[j].classList.add("pv2-on");
      else capChips[j].classList.remove("pv2-on");
    }
    var rows = document.querySelectorAll("[data-cap-row]");
    for (var k = 0; k < rows.length; k++) {
      var st = rows[k].getAttribute("data-cap-status");
      rows[k].style.display = (want === "all" || st === want) ? "" : "none";
    }
  });
}

// Series 过滤
function applySeriesFilter() {
  var qEl = byId("pv2-series-q"), nEl = byId("pv2-series-n"), tb = byId("pv2-series-tbody");
  if (!tb) return;
  var q = qEl ? String(qEl.value).toLowerCase() : "";
  var n = nEl ? nEl.value : "all";
  for (var i = 0; i < tb.rows.length; i++) {
    var tr = tb.rows[i];
    var nok = (n === "all" || tr.getAttribute("data-nature") === n);
    var tok = (q === "" || String(tr.textContent).toLowerCase().indexOf(q) >= 0);
    tr.style.display = (nok && tok) ? "" : "none";
  }
}
["pv2-series-q", "pv2-series-n"].forEach(function (id) {
  var el = byId(id);
  if (el) { el.addEventListener("input", applySeriesFilter); el.addEventListener("change", applySeriesFilter); }
});

// Evidence 过滤（新主表 #pv2-ev-tbody；原 #evidence-table 在 <details> 中由原脚本独立过滤）
function applyEvFilter() {
  var qEl = byId("pv2-ev-q"), mEl = byId("pv2-ev-metric"), tb = byId("pv2-ev-tbody");
  if (!tb) return;
  var q = qEl ? String(qEl.value).toLowerCase() : "";
  var m = mEl ? mEl.value : "all";
  for (var i = 0; i < tb.rows.length; i++) {
    var tr = tb.rows[i];
    var mok = (m === "all" || tr.getAttribute("data-metric") === m);
    var tok = (q === "" || String(tr.textContent).toLowerCase().indexOf(q) >= 0);
    tr.style.display = (mok && tok) ? "" : "none";
  }
}
["pv2-ev-q", "pv2-ev-metric"].forEach(function (id) {
  var el = byId(id);
  if (el) { el.addEventListener("input", applyEvFilter); el.addEventListener("change", applyEvFilter); }
});

// 通用预渲染 SVG 组切换（CTF 亮/灭屏/全部、Job 视图等；纯显隐无计算）
document.addEventListener("click", function (ev) {
  var t = closestAttr(ev.target, "data-v2-sview");
  if (!t) return;
  var group = t.getAttribute("data-v2-sgroup");
  var want = t.getAttribute("data-v2-sview");
  var btns = document.querySelectorAll("[data-v2-sview]");
  for (var i = 0; i < btns.length; i++) {
    if (btns[i].getAttribute("data-v2-sgroup") === group) {
      if (btns[i].getAttribute("data-v2-sview") === want) btns[i].classList.add("pv2-on");
      else btns[i].classList.remove("pv2-on");
    }
  }
  var boxes = document.querySelectorAll("[data-v2-sbox]");
  for (var j = 0; j < boxes.length; j++) {
    if (boxes[j].getAttribute("data-v2-sbox") === group) {
      boxes[j].style.display = (boxes[j].getAttribute("data-v2-sid") === want) ? "" : "none";
    }
  }
});

(function () {
  var sel = byId("pv2-snap-sort");
  if (!sel) return;
  sel.addEventListener("change", function () {
    var host = byId("pv2-snap-cards");
    if (!host) return;
    var mode = this.value;
    var cards = host.querySelectorAll("[data-snap-card]");
    var arr = [];
    for (var i = 0; i < cards.length; i++) arr.push(cards[i]);
    arr.sort(function (a, b) {
      if (mode !== "time") {
        var k = mode === "mah" ? "data-sort-mah" : "data-sort-rate";
        var va = Number(a.getAttribute(k) || "0"), vb = Number(b.getAttribute(k) || "0");
        if (va !== vb) return vb > va ? 1 : -1;
      }
      return Number(a.getAttribute("data-from-us") || "0") - Number(b.getAttribute("data-from-us") || "0");
    });
    for (var j = 0; j < arr.length; j++) host.appendChild(arr[j]);
  });
})();
(function () {
  var ct = byId("pv2-cum-top");
  if (!ct) return;
  ct.addEventListener("change", function () {
    var n = parseInt(this.value, 10);
    if (!(n > 0)) n = 20;
    var rows = document.querySelectorAll("tr[data-cum-rank]");
    for (var i = 0; i < rows.length; i++) {
      var r = parseInt(rows[i].getAttribute("data-cum-rank") || "999", 10);
      rows[i].style.display = r <= n ? "" : "none";
    }
  });
})();
// 多段耗电时段概览图：标签编号 = 下方当前显示顺序（图注 #k），标签位置沿时间从左到右双排防重叠排布。
function syncDrainOverview(ovState) {
  var svg = byId("pv2-dw-overview");
  if (!svg || !svg.querySelectorAll) return;
  var plotLeft = Number(svg.getAttribute("data-plot-left") || "78");
  var plotRight = Number(svg.getAttribute("data-plot-right") || "1164");
  var groups = svg.querySelectorAll("[data-ov-item]");
  var layout = [];
  var shownCount = 0, extraCount = 0;
  for (var i = 0; i < groups.length; i++) {
    var g = groups[i];
    var st = ovState[g.getAttribute("data-ov-item")];
    if (!st || !g.querySelector) continue;
    var bar = g.querySelector("[data-ov-bar]");
    var lbl = g.querySelector("[data-ov-label]");
    var ln = g.querySelector("[data-ov-leader]");
    var fill, stroke, op;
    if (st.seq > 0) {
      shownCount++;
      fill = st.charge ? "#0284c7" : "#ea580c";
      stroke = st.charge ? "#075985" : "#9a3412";
      op = "0.95";
    } else if (st.matched) {
      extraCount++;
      fill = st.charge ? "#bae6fd" : "#fed7aa";
      stroke = st.charge ? "#7dd3fc" : "#fdba74";
      op = "1";
    } else {
      fill = "#e2e8f0";
      stroke = "#cbd5e1";
      op = "1";
    }
    if (bar) {
      bar.setAttribute("fill", fill);
      bar.setAttribute("stroke", stroke);
      bar.setAttribute("fill-opacity", op);
    }
    if (st.seq <= 0) {
      if (lbl && lbl.style) lbl.style.display = "none";
      if (ln && ln.style) ln.style.display = "none";
      continue;
    }
    layout.push({
      lbl: lbl, ln: ln, seq: st.seq,
      lane: g.getAttribute("data-ov-lane") === "1" ? 1 : 0,
      fromUs: Number(g.getAttribute("data-from-us") || "0"),
      cx: Number(g.getAttribute("data-ov-cx") || "0"),
      lyA: Number(g.getAttribute("data-ov-ly-a") || "58"),
      lyB: Number(g.getAttribute("data-ov-ly-b") || "73"),
      barY: Number(g.getAttribute("data-ov-bar-y") || "86")
    });
  }
  layout.sort(function (a, b) {
    if (a.lane !== b.lane) return a.lane - b.lane;
    if (a.fromUs !== b.fromUs) return a.fromUs < b.fromUs ? -1 : 1;
    if (a.cx !== b.cx) return a.cx < b.cx ? -1 : 1;
    return a.seq - b.seq;
  });
  var rowRight = { 0: plotLeft, 1: plotLeft, 2: plotLeft, 3: plotLeft };
  for (var j = 0; j < layout.length; j++) {
    var it = layout[j];
    var txt = "#" + it.seq;
    var lw = txt.length * 6.8 + 4;
    var r = rowRight[it.lane * 2] <= rowRight[it.lane * 2 + 1] ? 0 : 1;
    var lx = it.cx - lw / 2;
    if (lx < rowRight[it.lane * 2 + r] + 6) lx = rowRight[it.lane * 2 + r] + 6;
    if (lx + lw > plotRight) lx = plotRight - lw;
    if (lx < plotLeft) lx = plotLeft;
    rowRight[it.lane * 2 + r] = lx + lw;
    var ly = r === 0 ? it.lyA : it.lyB;
    var ax = it.cx;
    if (ax < lx + 2) ax = lx + 2;
    if (ax > lx + lw - 2) ax = lx + lw - 2;
    if (it.lbl) {
      it.lbl.textContent = txt;
      it.lbl.setAttribute("x", lx.toFixed(1));
      it.lbl.setAttribute("y", ly.toFixed(1));
      if (it.lbl.style) it.lbl.style.display = "";
    }
    if (it.ln) {
      it.ln.setAttribute("x1", it.cx.toFixed(1));
      it.ln.setAttribute("y1", it.barY.toFixed(1));
      it.ln.setAttribute("x2", ax.toFixed(1));
      it.ln.setAttribute("y2", (ly - 3).toFixed(1));
      if (it.ln.style) it.ln.style.display = "";
    }
  }
  var sumEl = byId("pv2-dw-ov-summary");
  if (sumEl) {
    sumEl.textContent = "当前图注标注 " + shownCount + " 段（编号与下方当前显示卡片一一对应）"
      + (extraCount > 0 ? "；另有 " + extraCount + " 段符合当前档位但未进前 K（浅色横条，点击也可跳转）" : "") + "。";
  }
}

function jumpToDrainWindow(cid) {
  if (!cid) return;
  var card = byId(cid);
  if (!card) return;
  var chgEl0 = byId("pv2-include-charge");
  if (card.getAttribute("data-charge-dom") === "1" && chgEl0 && !chgEl0.checked) chgEl0.checked = true;
  var tierEl0 = byId("pv2-tier");
  if (tierEl0) {
    var tlist = " " + (card.getAttribute("data-tiers") || "") + " ";
    if (tlist.indexOf(" " + tierEl0.value + " ") < 0) {
      var firstTier = String(card.getAttribute("data-tiers") || "").split(" ")[0];
      if (firstTier) tierEl0.value = firstTier;
    }
  }
  applyPowerFilter();
  if (card.style.display === "none") {
    var maxEl0 = byId("pv2-max-show");
    if (maxEl0) maxEl0.value = "999";
    applyPowerFilter();
  }
  var foldEl = card.querySelector ? card.querySelector("details.pv2-dw-fold") : null;
  if (foldEl) foldEl.open = true;
  scrollElementBelowNav(card);
  if (card.style) {
    card.style.boxShadow = "0 0 0 3px rgba(245,158,11,0.55)";
    if (typeof setTimeout === "function") {
      setTimeout(function () { card.style.boxShadow = ""; }, 1800);
    }
  }
}

document.addEventListener("click", function (ev) {
  var t = closestAttr(ev.target, "data-ov-item");
  if (!t) return;
  jumpToDrainWindow(t.getAttribute("data-ov-item"));
});
document.addEventListener("keydown", function (ev) {
  var t = closestAttr(ev.target, "data-ov-item");
  if (!t) return;
  var k = ev ? (ev.key || ev.keyCode) : "";
  if (k === "Enter" || k === " " || k === 13 || k === 32) {
    if (ev && ev.preventDefault) ev.preventDefault();
    jumpToDrainWindow(t.getAttribute("data-ov-item"));
  }
});
applyPowerFilter();
"##;
    let mut body = js_body
        .replace("__TABS_JSON__", &tabs_json)
        .replace("__GROUPS_JSON__", &groups_json);
    if !bridge_attached {
        let start_marker = "document.addEventListener(\"click\", function (ev) {\n  var t = closestAttr(ev.target, \"data-tl-focus\");";
        if let (Some(s), Some(fn_pos)) = (
            body.find(start_marker),
            body.find("function applyPowerFilter() {"),
        ) {
            if s < fn_pos {
                let cut_end = body[..fn_pos].rfind("//").unwrap_or(fn_pos);
                body.replace_range(s..cut_end, "");
            }
        }
        assert!(
            !body.contains("BhTimelineBridge"),
            "non-bridge shell JS must not reference BhTimelineBridge"
        );
    }
    Ok(format!("<script>\n{body}\n</script>\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn timeline_calibration_css_and_shell_stay_outside_frozen_dom() {
        for css in [super::V2_CSS, super::V2_TIMELINE_CALIBRATION_CSS] {
            for line in css.lines() {
                let line = line.trim();
                if line.contains('{') {
                    assert!(line.starts_with(".pv2-root"), "unscoped CSS: {line}");
                }
            }
            for forbidden in ["#tl-", ".tl-", ".cs-", ".bh-"] {
                assert!(!css.contains(forbidden));
            }
        }
        assert!(!super::V2_CSS.contains(".pv2-tl-en"));
        assert!(super::V2_TIMELINE_CALIBRATION_CSS.contains(".pv2-root:lang(en) .pv2-tl-en"));

        let js = super::build_v2_shell_script(
            &["power".to_string(), "timeline".to_string()],
            &[],
            false,
        )
        .expect("shell script");
        assert!(js.contains("byId(\"pv2-timeline-calibration\")"));
        assert!(js.contains("calibration.hidden = (key !== \"timeline\")"));
        assert!(!js.contains("timeline-data"));
        assert!(!js.contains("tl-controls"));
        assert!(!js.contains("innerHTML"));
    }
}
