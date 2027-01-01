//! v2 报告中英文切换与 v2 专属补充样式（owner 2026-12-27 反馈第 1/3/4/5 项）。
//!
//! 边界：
//! - 仅由 `report_v2::assemble_v2_html` 调用；v1 默认导出与非 v2 vendor R4 输出字节零改动（v1 整页 SHA 冻结）。
//! - 默认中文（`<html lang="zh-CN">`），右下角固定「中文 / EN」切换按钮即时切换，不依赖外部网络或存储。
//! - 只翻译 v2 外壳/模块界面与 nav/header 文案；`#tab-timeline`（Timeline 冻结 inner）、`<code>` 原始标识、
//!   以及 `data-i18n-skip="1"` 的底部原始字段区保留原文，防止破坏原始审计字段与 Timeline 交互。
//! - 词典与模板正则规则（捕获组递归翻译）全部由确定性排序生成。

/// v2 专属补充 CSS：独立 `<style data-pv2-extra-style="1">` 输出，不并入受 scope 测试约束的 `V2_CSS`。
pub const V2_EXTRA_CSS: &str = r#"
.pv2-root .pv2-dw-card { padding: 0; overflow: hidden; margin-bottom: 8px; }
.pv2-root .pv2-dw-fold, .pv2-snap-fold, .pv2-find-fold { margin: 0; }
.pv2-root .pv2-dw-fold > summary.pv2-dw-sum, .pv2-snap-fold > summary.pv2-dw-sum { list-style: none; cursor: pointer; padding: 10px 36px 10px 14px; background: #ffffff; user-select: none; position: relative; border-radius: 8px; }
.pv2-snap-fold > summary.pv2-dw-sum { border-bottom: 0; }
.pv2-root .pv2-dw-fold > summary.pv2-dw-sum:hover, .pv2-snap-fold > summary.pv2-dw-sum:hover, .pv2-find-fold > summary.pv2-find-sum:hover { background: #f8fafc; }
.pv2-root .pv2-dw-fold[open] > summary.pv2-dw-sum, .pv2-snap-fold[open] > summary.pv2-dw-sum { background: #f8fafc; border-bottom: 1px solid #e2e8f0; border-radius: 8px 8px 0 0; }
.pv2-root summary.pv2-dw-sum::-webkit-details-marker, .pv2-root summary.pv2-find-sum::-webkit-details-marker, .pv2-snap-fold summary.pv2-dw-sum::-webkit-details-marker { display: none; }
.pv2-root summary.pv2-dw-sum::after, .pv2-snap-fold summary.pv2-dw-sum::after, .pv2-find-fold summary.pv2-find-sum::after { content: ""; position: absolute; right: 14px; top: 16px; width: 7px; height: 7px; border-top: 2px solid #64748b; border-right: 2px solid #64748b; transform: rotate(45deg); }
.pv2-root summary.pv2-dw-sum::after, .pv2-snap-fold summary.pv2-dw-sum::after { top: 19px; }
.pv2-root .pv2-dw-fold[open] > summary.pv2-dw-sum::after, .pv2-snap-fold[open] > summary.pv2-dw-sum::after, .pv2-find-fold[open] > summary.pv2-find-sum::after { transform: rotate(135deg); top: 15px; }
.pv2-root .pv2-dw-fold[open] > summary.pv2-dw-sum::after, .pv2-snap-fold[open] > summary.pv2-dw-sum::after { top: 16px; }
.pv2-root .pv2-dw-sum-main { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; min-width: 0; }
.pv2-root .pv2-dw-seqnum { display: inline-flex; align-items: center; justify-content: center; min-width: 36px; height: 24px; padding: 0 8px; border-radius: 12px; background: #0f3d6e; color: #ffffff; font-size: 13px; font-weight: 700; line-height: 24px; box-sizing: border-box; font-variant-numeric: tabular-nums; }
.pv2-root .pv2-dw-range { font-size: 13px; font-weight: 600; color: #0f172a; font-variant-numeric: tabular-nums; }
.pv2-root .pv2-dw-dur { font-size: 12px; color: #475569; background: #eef2f6; border-radius: 4px; padding: 1px 7px; }
.pv2-root .pv2-dw-snap-tag { font-size: 13px; font-weight: 700; color: #0f3d6e; }
.pv2-root .pv2-dw-sum-ov { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin-top: 7px; }
.pv2-root .pv2-dw-ov-caption { font-size: 11px; color: #64748b; margin-right: 2px; }
.pv2-root .pv2-dw-chip { display: inline-flex; align-items: baseline; gap: 5px; padding: 2px 8px; background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 6px; font-size: 12px; line-height: 1.45; }
.pv2-root .pv2-dw-chip-main { background: #fff7ed; border-color: #fed7aa; }
.pv2-root .pv2-dw-chip-k { color: #64748b; font-size: 11px; }
.pv2-root .pv2-dw-chip-v { color: #0f172a; font-weight: 600; }
.pv2-root .pv2-dw-chip-main .pv2-dw-chip-v { color: #b45309; font-size: 13px; }
.pv2-root .pv2-dw-badges { margin-left: auto; display: inline-flex; flex-wrap: wrap; align-items: center; gap: 4px; }
.pv2-root .pv2-dw-badges .pv2-badge { margin-left: 0; }
.pv2-root .pv2-dw-body { padding: 10px 12px 12px; }
.pv2-root details.pv2-card.pv2-details { padding: 8px 12px; margin-bottom: 10px; }
.pv2-root details.pv2-card.pv2-details > summary { font-size: 13px; color: #0f3d6e; }
.pv2-find-fold summary.pv2-find-sum { list-style: none; cursor: pointer; position: relative; padding: 0 26px 0 0; user-select: none; }
.pv2-find-fold summary.pv2-find-sum::after { top: 6px; }
.pv2-find-fold[open] summary.pv2-find-sum { margin-bottom: 6px; }
.pv2-root .pv2-gcf-chips { display: flex; flex-wrap: wrap; gap: 6px; padding: 10px 12px; background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 8px; margin: 6px 0 10px; }
.pv2-root .pv2-gcf-chip { display: inline-flex; align-items: center; gap: 5px; background: #ffffff; border: 1px solid #cbd5e1; border-radius: 5px; padding: 2px 7px; font-size: 12px; line-height: 1.4; }
.pv2-root .pv2-gcf-chip-idx { color: #64748b; font-size: 11px; font-family: ui-monospace, Consolas, monospace; }
.pv2-root .pv2-gcf-chip-mhz { color: #0f3d6e; font-weight: 600; }
.pv2-root .pv2-pair-grid { align-items: stretch; }
.pv2-root .pv2-pair-card { display: flex; flex-direction: column; }
.pv2-root .pv2-pair-h { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; margin: 0 0 8px; padding: 0; height: 20px; line-height: 20px; font-size: 13px; font-weight: 600; color: #0f172a; white-space: nowrap; }
.pv2-root .pv2-pair-h-sub { font-size: 11px; font-weight: 400; color: #64748b; }
.pv2-root .pv2-pair-wrap { margin: 0; overflow-x: auto; }
.pv2-root table.pv2-pair-tbl { table-layout: fixed; font-size: 12px; }
.pv2-root table.pv2-pair-tbl thead th { height: 30px; padding: 4px 8px; font-size: 12px; line-height: 20px; box-sizing: border-box; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.pv2-root table.pv2-pair-tbl tbody td { height: 44px; padding: 4px 8px; font-size: 12px; line-height: 15px; vertical-align: middle; box-sizing: border-box; white-space: nowrap; overflow: hidden; }
.pv2-root .pv2-pair-l1 { display: block; font-size: 12px; line-height: 15px; color: #1e293b; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.pv2-root .pv2-pair-l2 { display: block; font-size: 11px; line-height: 14px; margin-top: 1px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.pv2-root .pv2-pair-num { font-variant-numeric: tabular-nums; font-weight: 600; color: #0f172a; }
.pv2-root .pv2-pair-strong { font-weight: 600; color: #0f172a; font-variant-numeric: tabular-nums; }
header.pv2-top-header { background: #101820; color: #ffffff; padding: 14px 20px; }
header.pv2-top-header .pv2-top-bar { display: flex; align-items: center; justify-content: space-between; gap: 12px; margin-bottom: 10px; }
header.pv2-top-header .pv2-top-title-wrap { display: flex; align-items: baseline; gap: 12px; flex-wrap: wrap; }
header.pv2-top-header .pv2-top-title { font-size: 18px; font-weight: 700; color: #ffffff; letter-spacing: .3px; }
header.pv2-top-header .pv2-top-subtitle { font-size: 12px; color: #9fb3c8; }
header.pv2-top-header .pv2-top-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 8px 12px; }
header.pv2-top-header .pv2-top-cell { background: rgba(255,255,255,.05); border: 1px solid rgba(159,179,200,.18); border-radius: 6px; padding: 6px 10px; min-width: 0; }
header.pv2-top-header .pv2-top-k { font-size: 11px; color: #9fb3c8; line-height: 16px; }
header.pv2-top-header .pv2-top-v { font-size: 13px; font-weight: 600; color: #f8fafc; line-height: 20px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.pv2-lang-dock { position: fixed; right: 16px; bottom: 16px; z-index: 90; display: flex; align-items: center; background: #ffffff; border: 1px solid #cbd5e1; border-radius: 999px; padding: 3px; box-shadow: 0 4px 14px rgba(15,23,42,.16); }
.pv2-lang-btn { border: 0; background: transparent; color: #334155; padding: 4px 10px; border-radius: 999px; font-size: 12px; font-weight: 600; cursor: pointer; line-height: 1.4; font-family: system-ui, -apple-system, "Segoe UI", "Microsoft YaHei", sans-serif; }
.pv2-lang-btn.pv2-lang-on { background: #0f3d6e; color: #ffffff; }
"#;

const I18N_JS_TEMPLATE: &str = r###"(function () {
  "use strict";
  var DICT = __I18N_DICT_JSON__;
  var RAW_RULES = __I18N_RULES_JSON__;
  var RULES = [];
  for (var ri = 0; ri < RAW_RULES.length; ri++) {
    try { RULES.push({ re: new RegExp(RAW_RULES[ri][0]), repl: RAW_RULES[ri][1] }); } catch (e) {}
  }
  var hasOwn = function (o, k) { return Object.prototype.hasOwnProperty.call(o, k); };
  function hasCjk(s) { return /[\u3400-\u9fff]/.test(s); }

  function trStrDepth(s, depth) {
    if (typeof s !== "string" || !s) return s;
    if (hasOwn(DICT, s)) return DICT[s];
    var m0 = s.match(/^(\s*)([\s\S]*?)(\s*)$/);
    var lead = m0 ? m0[1] : "", core = m0 ? m0[2] : s, trail = m0 ? m0[3] : "";
    if (!core || !hasCjk(core)) return s;
    if (hasOwn(DICT, core)) return lead + DICT[core] + trail;
    if (depth < 2) {
      for (var i = 0; i < RULES.length; i++) {
        var m = RULES[i].re.exec(core);
        if (!m) continue;
        var caps = [core];
        for (var j = 1; j < m.length; j++) caps.push(trStrDepth(m[j], depth + 1));
        var out = RULES[i].repl;
        for (var k = caps.length - 1; k >= 1; k--) {
          out = out.split("\x01" + k + "\x01").join(caps[k]);
        }
        if (out.charAt(0) === "," || out.charAt(0) === ";" || out.charAt(0) === "." || out.charAt(0) === ")") lead = lead.replace(/\s+$/, "");
        return lead + out + trail;
      }
    }
    return s;
  }
  function trStr(s) { return trStrDepth(s, 0); }

  var api = { translate: trStr, setLang: function () { return false; }, getLang: function () { return "zh"; }, refresh: function () {} };
  if (typeof window !== "undefined") window.BhI18n = api;
  if (typeof globalThis !== "undefined") globalThis.BhI18n = api;
  if (typeof document === "undefined" || !document || !document.addEventListener) return;

  var lang = "zh";
  var busy = false;
  var origTitle = document.title || "";
  var nodeOrig = typeof WeakMap !== "undefined" ? new WeakMap() : null;
  var trackedNodes = [];
  var elAttrOrig = typeof WeakMap !== "undefined" ? new WeakMap() : null;
  var trackedEls = [];
  var observer = null;
  var ATTRS = ["title", "placeholder", "aria-label"];

  function isSkippedEl(el) {
    if (!el || el.nodeType !== 1) return false;
    var tag = (el.tagName || "").toUpperCase();
    if (tag === "SCRIPT" || tag === "STYLE" || tag === "CODE" || tag === "PRE") return true;
    if (el.id === "tab-timeline") return true;
    if (el.getAttribute && el.getAttribute("data-i18n-skip") === "1") return true;
    var cn = el.className && typeof el.className === "string" ? el.className : "";
    if (cn.indexOf("pv2-lang-dock") >= 0) return true;
    return false;
  }

  function visitEn(node) {
    if (node.nodeType === 3) {
      var v = node.nodeValue;
      if (!v || !hasCjk(v)) return;
      var en = trStr(v);
      if (en !== v) {
        if (nodeOrig && !nodeOrig.has(node)) trackedNodes.push(node);
        else if (!nodeOrig) trackedNodes.push(node);
        if (nodeOrig) nodeOrig.set(node, v);
        node.nodeValue = en;
      }
      return;
    }
    if (node.nodeType !== 1 || !node.getAttribute || !node.setAttribute) return;
    if (elAttrOrig) {
      if (!elAttrOrig.has(node)) { trackedEls.push(node); elAttrOrig.set(node, {}); }
    } else {
      if (trackedEls.indexOf(node) < 0) trackedEls.push(node);
      if (!node.__bhAttrOrig) node.__bhAttrOrig = {};
    }
    var store = nodeOrig && elAttrOrig ? elAttrOrig.get(node) : node.__bhAttrOrig;
    for (var i = 0; i < ATTRS.length; i++) {
      var a = ATTRS[i];
      var av = node.getAttribute(a);
      if (av && hasCjk(av)) {
        if (!(a in store)) store[a] = av;
        var te = trStr(av);
        if (te !== av) node.setAttribute(a, te);
      }
    }
  }

  function walk(root) {
    if (!root) return;
    if (root.nodeType === 1 && isSkippedEl(root)) return;
    visitEn(root);
    var kids = root.childNodes;
    if (!kids) return;
    for (var i = 0; i < kids.length; i++) walk(kids[i]);
  }

  function rootsList() {
    var list = [];
    if (!document.querySelectorAll) return list;
    var pv = document.querySelectorAll(".pv2-root");
    for (var i = 0; i < pv.length; i++) list.push(pv[i]);
    var nav = document.querySelector ? document.querySelector("nav") : null;
    if (nav) list.push(nav);
    var hdr = document.querySelector ? document.querySelector("header.pv2-top-header") : null;
    if (hdr) list.push(hdr);
    return list;
  }

  function applyAllEnglish() {
    var roots = rootsList();
    for (var i = 0; i < roots.length; i++) walk(roots[i]);
    if (document.documentElement) document.documentElement.lang = "en";
    if (document.title !== undefined) document.title = trStr(origTitle);
  }

  function restoreAllChinese() {
    for (var i = 0; i < trackedNodes.length; i++) {
      var tn = trackedNodes[i];
      if (tn && tn.parentNode) {
        if (nodeOrig && nodeOrig.has(tn)) tn.nodeValue = nodeOrig.get(tn);
      }
    }
    for (var j = 0; j < trackedEls.length; j++) {
      var el = trackedEls[j];
      var store = elAttrOrig ? elAttrOrig.get(el) : el.__bhAttrOrig;
      if (el && store && el.setAttribute) {
        for (var a = 0; a < ATTRS.length; a++) {
          var key = ATTRS[a];
          if (key in store && store[key] !== undefined) el.setAttribute(key, store[key]);
        }
      }
    }
    trackedNodes = [];
    trackedEls = [];
    if (typeof WeakMap !== "undefined") { nodeOrig = new WeakMap(); elAttrOrig = new WeakMap(); }
    if (document.documentElement) document.documentElement.lang = "zh-CN";
    if (document.title !== undefined) document.title = origTitle;
  }

  function paintDock() {
    if (!document.querySelectorAll) return;
    var btns = document.querySelectorAll("[data-pv2-lang]");
    for (var i = 0; i < btns.length; i++) {
      var want = btns[i].getAttribute("data-pv2-lang");
      btns[i].className = "pv2-lang-btn" + (want === lang ? " pv2-lang-on" : "");
      if (btns[i].setAttribute) btns[i].setAttribute("aria-pressed", want === lang ? "true" : "false");
    }
  }

  function setLang(next) {
    if (next !== "en" && next !== "zh") return false;
    lang = next;
    busy = true;
    if (lang === "en") applyAllEnglish();
    else restoreAllChinese();
    busy = false;
    if (observer && observer.takeRecords) observer.takeRecords();
    paintDock();
    return true;
  }

  function refresh() {
    if (busy) return;
    busy = true;
    if (lang === "en") applyAllEnglish();
    busy = false;
    if (observer && observer.takeRecords) observer.takeRecords();
  }

  api.setLang = setLang;
  api.getLang = function () { return lang; };
  api.refresh = refresh;

  var btns = document.querySelectorAll ? document.querySelectorAll("[data-pv2-lang]") : [];
  for (var b = 0; b < btns.length; b++) {
    btns[b].addEventListener("click", function () { setLang(this.getAttribute("data-pv2-lang")); });
  }
  paintDock();

  if (typeof MutationObserver !== "undefined" && document.body) {
    var scheduled = false;
    observer = new MutationObserver(function () {
      if (busy || lang !== "en" || scheduled) return;
      scheduled = true;
      setTimeout(function () {
        scheduled = false;
        if (busy || lang !== "en") return;
        busy = true;
        applyAllEnglish();
        busy = false;
        if (observer && observer.takeRecords) observer.takeRecords();
      }, 0);
    });
    observer.observe(document.body, { childList: true, subtree: true, characterData: true });
  }
})();"###;

const DICT_JSON_RAW: &str = r###"{
"(未命名 wakelock)": "(unnamed wakelock)",
"/data 实际可用 (Available)": "/data Available",
"/data 已用": "/data Used",
"/data 总容量": "/data Total",
"0 命中（规则已评估）": "0 hits (rule evaluated)",
"? pwi 具名系统项为什么和下方文本段 Global 分量数值不同？": "? Why do pwi named items differ from Global components below?",
"? 屏幕 mAh、比例分摊 mAh 与 Σuid 分母口径详解": "? Screen mAh, proportional smear & Σuid denominator details",
"? 库仑计曲线口径与换算依据": "? Coulomb counter curve basis & conversion",
"? 档位门限与筛选排序规则": "? Tier thresholds, filtering & sorting",
"? 概念与口径说明（点击展开）": "? Concepts & scope notes (click to expand)",
"AC 供电": "AC power",
"AOSP STATS_SINCE_CHARGED 累计口径（自上次充电会话累计，非选中时段差分），为模型估算值（含比例分摊），不与 measured 库仑计或窗口掉电相加。图表与排名已合并为下表的「数值 + 同行内联条形」。": "AOSP STATS_SINCE_CHARGED cumulative scope (accumulated since last charge session, not selected-window delta); model-estimated values (including proportional smear), never summed with measured Coulomb or window drain. Chart and ranking are merged into value + inline bar rows below.",
"AWL 唤醒锁": "AWL Wakelocks",
"AWL 非零持锁时长 Top 10": "Top 10 Non-zero Wakelock Holds (AWL)",
"Android 版本": "Android version",
"B2 声明规则": "B2 declared rules",
"B2 本次无异常命中（或全部规则跳过；见下方跳过原因）。": "No B2 rule hits this time (or all rules skipped; see skip reasons below).",
"B2 规则命中/跳过计数": "B2 rule hits / skips",
"Battery History「Wifi multicast」状态区间参考": "Battery History 'Wifi multicast' State Intervals (reference)",
"BatteryStats 估算满充容量（参考）": "BatteryStats estimated full charge capacity (reference)",
"BatteryStats 格式": "BatteryStats format",
"BatteryStats 格式版本": "BatteryStats format version",
"Bcc 库仑计": "Bcc",
"Bcc 库仑计原始读数（mAh，剩余电量口径：放电下降、充电上升，与 SOC 曲线同向）": "Raw Bcc Coulomb reading (mAh, remaining-capacity direction: falls on discharge, rises on charge, aligned with SOC)",
"Bcc 换算剩余电量参考": "Bcc remaining ref.",
"Bcc 换算剩余电量参考（由累计放出口径换算，与 SOC 同向）": "Converted remaining charge reference from Bcc (converted from cumulative discharge, aligned with SOC)",
"CPU 列可用": "CPU column available",
"CPU 列已隐藏：本窗内各 UID 的 Dcpu 折算 CPU 时间均为 0，不展示全 0 列。": "CPU column hidden: Dcpu-derived CPU time is 0 for all UIDs in this window; all-zero columns are hidden.",
"CPU 支持的频率档位清单（GCF = Global CPU Frequency data，system.cpu_freq_table）：列出日志里每个频率编号（frequency_index）对应的频率值（kHz，页面已换算为 MHz）。它是一份静态查找表，供上方 CTF 把频率编号翻译成 MHz。": "CPU supported frequency levels (GCF = Global CPU Frequency data, system.cpu_freq_table): lists the frequency value (kHz, shown here in MHz) for each frequency index in the log. It is a static lookup table used to translate frequency indices into MHz for CTF above.",
"CPU 时间": "CPU Time",
"CPU 时间排序可用": "CPU time sorting available",
"CPU 架构 (ABI)": "CPU ABI",
"CPU 频率": "CPU Frequency",
"Dcpu CPU 数据": "Dcpu CPU data",
"Dcpu CPU 步桶": "Dcpu step buckets",
"Dcpu 样本": "Dcpu samples",
"Doze 休眠期内唤醒锁持有": "Wakelock held during Doze",
"Doze 时长": "Doze duration",
"Doze 期间唤醒占比偏高": "High wakeup share during Doze",
"Estimated power use (mAh) 文本段（AOSP 设备端模型分量）": "Estimated power use (mAh) text section (AOSP on-device model components)",
"Event Log 观测到的起止时刻（按包名匹配）": "Start/stop timestamps seen in Event Log (matched by package)",
"Global 各硬件分量 mAh 明细表（整机分量与其中 apps 分量对照，点击展开）": "Global hardware component mAh table (device component vs app portion, click to expand)",
"History 中未检出 Wifi multicast 状态区间。": "No Wifi multicast state intervals detected in History.",
"JBC pair_summary 六项审计计数": "JBC pair_summary six audit counters",
"JBC 比例指标 %": "JBC ratio metrics %",
"JBC 诊断": "JBC Diagnostics",
"Job / 唤醒 / 白名单（仅列非零项）": "Jobs / wakeups / whitelist (non-zero only)",
"Job Pairs 完成侧的统计诊断（jbc-diagnostics/v1，JBC = Job Battery Completion 完成记录）：汇总配对覆盖率、完成记录有效率/丢弃比，以及各“停止原因索引”出现的次数与占比。": "Completion-side diagnostics for Job Pairs (jbc-diagnostics/v1, JBC = Job Battery Completion records): summarizes pairing coverage, completion validity/drop ratio, and count/share per stop-reason index.",
"Job 数": "Jobs",
"Kernel 版本": "Kernel version",
"Metric 记录分布（条）": "Metric record counts",
"Metric 记录分布（条，点击展开）": "Metric record distribution (click to expand)",
"ROM 与构建信息": "ROM & build info",
"ROM 信息": "ROM info",
"RSOC 相对电量": "RSOC relative charge",
"SOC 变化（Bl）": "SOC change (Bl)",
"SOC 曲线（%，稀疏断线）": "SOC curve (%, gaps left open)",
"SOC 电量 Bl": "SOC Bl",
"SOC 电量百分比（Bl，measured，稀疏处断线不插值）": "SOC percentage (Bl, measured, gaps left un-interpolated)",
"Swap / ZRAM 总量": "Swap / ZRAM total",
"Top 10 实体 CPU 驻留时长按频率档位堆叠（全部）": "Top 10 entities CPU residency by frequency level (all)",
"Top 10 实体灭屏驻留时长按频率档位堆叠": "Top 10 entities screen-off residency by frequency level",
"Top 15 UID 分量 mAh 堆叠": "Top 15 UID component mAh stack",
"Top 15 UID 硬件分量堆叠图（按 UID 行首总 mAh 排序，点击展开）": "Top 15 UID hardware component stack (sorted by row-total mAh, click to expand)",
"Top 分量（mAh）": "Top components (mAh)",
"UI 电量": "UI battery level",
"UI 电量百分比": "UI battery percent",
"UI 电量百分比（uisoc）": "UI battery percent (uisoc)",
"USB 连接": "USB connected",
"UTC 回退诚实标注": "UTC fallback (explicitly labeled)",
"UTC（默认：未获取报告时区或时区名未识别）": "UTC (default: report timezone missing or unrecognized)",
"WiFi 组播锁 WMCT": "WiFi Multicast Lock WMCT",
"WiFi 组播锁时间（WMCT = WiFi Multicast，system.wifi_multicast）：统计系统范围内持有 WiFi 组播锁（WifiManager.MulticastLock）的累计时长与次数。组播锁允许应用接收局域网组播/广播包（如 mDNS 设备发现、SSDP 投屏发现、DLNA）。": "WiFi multicast lock time (WMCT = WiFi Multicast, system.wifi_multicast): cumulative time and acquisition count of the WiFi MulticastLock system-wide. A multicast lock lets apps receive LAN multicast/broadcast packets (e.g. mDNS discovery, SSDP casting, DLNA).",
"WiFi 组播锁累计持锁时长": "WiFi multicast lock cumulative duration",
"WiFi 组播锁（系统汇总）": "WiFi multicast lock (system total)",
"checkin pws 模型算耗（对照）": "checkin pws model drain (reference)",
"derived 工具派生": "derived (tool-computed)",
"derived 派生": "derived",
"dumpsys meminfo 用量": "dumpsys meminfo usage",
"estimated 模型估算": "estimated (model estimate)",
"health 码（Good=2）是 Android 电池安全状态码（无过热/过压/硬件故障告警），与容量 SOH 无关；未获取到厂商 SOH 提示时不猜测 SOH 数值。": "The health code (Good=2) is Android's battery safety status (no overheat/overvoltage/hardware fault) and is unrelated to capacity SOH. When no vendor SOH hint is available, SOH is not guessed.",
"history Bl 电量（measured）": "history Bl charge (measured)",
"history w / Ejb 活动": "history w / Ejb activity",
"measured 实测": "measured",
"measured 设备观测": "measured (device observed)",
"metric（主） / source（副）": "metric (main) / source (sub)",
"nature 条数": "Series count by nature",
"nature 构成": "Nature breakdown",
"nature（含义）": "Nature (meaning)",
"per-UID 累计耗电明细与筛选（点击展开；展开后可切换前 10 / 20 / 50 / 全部）": "Per-UID cumulative drain table & filter (click to expand; Top 10 / 20 / 50 / all once open)",
"proportionalSmearMah：模型比例分摊到该 UID 的子项": "proportionalSmearMah: model-smear share attributed to this UID",
"pwi 具名系统项 mAh（checkin 非 uid 行直读，与 power.use.* 交叉核对；点击展开）": "pwi named system items mAh (read from non-uid checkin rows, cross-checked with power.use.*; click to expand)",
"pwi 行数": "pwi row count",
"pws battery_capacity_mah · 标称基准": "pws battery_capacity_mah · nominal baseline",
"record_id（短）": "record_id (short)",
"screenPowerMah：总 mAh 中归属屏幕分量的子项": "screenPowerMah: screen component portion inside total mAh",
"series nature 条数分布": "Series count by nature",
"vendor_reported 厂商上报": "vendor_reported (vendor-reported)",
"w 记录池覆盖": "w record pool coverage",
"· 异常偏低": " · abnormally low",
"Σ delta —（不可归因）": "Σ delta — (not attributable)",
"—（canonical 未单列对应 power.use.* 项，值仍来自原始 pwi 行）": "— (no matching canonical power.use.* entry; value still taken from raw pwi row)",
"—（无时间戳）": "— (no timestamp)",
"“学习容量上下界”对应 BatteryStats 燃料计学习到的满充容量 min–max learned（bt 字段原始 µAh 换算为 mAh），当前日志未提供完整上下界；该字段不是额定容量。": "Learned capacity bounds correspond to BatteryStats fuel-gauge min–max learned full charge capacity (bt raw µAh converted to mAh); complete bounds are absent in this log. They are not rated capacity.",
"一致（": "Match (",
"下钻": "Drill down",
"不支持": "Unsupported",
"不足 10 桶，隐藏 CPU 列": "Fewer than 10 buckets; CPU column hidden",
"与 power.use.* 投影交叉核对": "Cross-check with power.use.* projection",
"丢弃完成组": "Dropped completion groups",
"两端时刻": "Endpoint times",
"个": "items",
"中": "Medium",
"为什么没有时间段：原始 gcf 行（wire 格式 9,0,l,gcf,<频率×N>）只上报一串频率数值，不带生效起止时间或核心编号，因此它是静态档位表而非时间序列。同一 MHz 数值若重复出现，多为不同 CPU 簇各自频率表顺序拼接所致。": "Why there is no time range: raw gcf lines (wire format 9,0,l,gcf,<freq×N>) report only a list of frequencies with no validity timestamps or core IDs, so this is a static table rather than a time series. Repeated MHz values usually come from concatenated frequency tables of different CPU clusters.",
"为什么没有时间段：该列表本身不携带生效起止时间，所以这里不标注时间段；下方的「#数字」只是日志给每个频率值编的序号（frequency_index），用来和上方驻留表对号，不代表先后顺序或耗时。": "Why no time range is shown: this list carries no validity start/end times. '#number' is only the log's frequency_index label used to cross-reference CTF above — it is not an execution order or duration.",
"为什么耗电（窗内上下文证据）": "Why power was used (in-window context evidence)",
"主分量合计 mAh": "Main components sum (mAh)",
"主库仑计剩余电量与 SOC 对照曲线（同图双轴 · 左轴 mAh / 右轴 %）": "Coulomb remaining charge vs SOC (dual axis · left mAh / right %)",
"主库仑计曲线（剩余电量参考 mAh）": "Primary coulomb curve (remaining mAh reference)",
"主曲线为厂商 RM 剩余电量（vendor_reported 未独立校准）": "Main curve is vendor RM remaining charge (vendor_reported, uncalibrated)",
"主曲线为厂商电流梯形积分折算的剩余电量参考（derived）": "Main curve is remaining-charge reference from trapezoidal integration of vendor current (derived)",
"主条目": "Main entry",
"亮屏": "Screen on",
"亮屏 vs 灭屏/Doze vs 充电中 硬件耗电构成（点击展开）": "Hardware drain breakdown: screen on vs screen off/Doze vs charging (click to expand)",
"亮屏占比": "Screen-on share",
"人话原因": "Reason",
"仅 case 规则事实比较（未加载 B2 history）· 非因果断言": "Case-level rule comparisons only (B2 history not loaded) · not causal claims",
"仅完成侧": "Completion only",
"仅调度侧": "Scheduled only",
"以下为工具原始输出字段（保留精确单位、原始键名与原始属性，供审计核对；默认折叠，原始区内保留原文不随语言切换）。": "Raw tool output fields below (exact units, original keys and attributes kept for audit; collapsed by default, raw zone stays verbatim regardless of language).",
"任务与 FGS": "Jobs & FGS",
"任务完成原因诊断 JBC": "Job Completion Diagnostics JBC",
"任务配对 Job Pairs": "Job Pairs",
"传感器": "Sensors",
"估算满充容量": "Estimated full charge capacity",
"低": "Low",
"值": "Value",
"值摘要（已格式化）": "Value summary (formatted)",
"做待机掉电、夜间耗电、异常唤醒分析的人——这是本组里与“什么时候耗电/被谁唤醒”最直接相关的规则模块。": "For analysts investigating standby drain, overnight battery loss, or abnormal wakeups — the rule module most directly tied to when drain occurs and what wakes the device.",
"停止原因份额": "Stop-reason share",
"停止原因码表未解析，仅按索引计数显示，不猜中文名": "Stop-reason code table unresolved; showing index counts only without guessing names",
"停止原因索引计数": "Stop-reason index counts",
"停止（stop）": "Stop",
"充入": "Charged in",
"充电中": "Charging",
"充电主导": "Charge-dominant",
"充电主导段（当前显示）": "Charge (shown)",
"充电段": "Charge segments",
"充电状态": "Charge status",
"充电电量回落异常": "Charge level drop anomaly",
"充电重叠占比": "Charging overlap share",
"全程（total_delta，首→末）": "Full span (total_delta, first → last)",
"全部": "All",
"全部 UID": "All UIDs",
"全部 metric": "All metrics",
"全部 nature": "All natures",
"全部匹配": "All matches",
"全部展开": "Expand all",
"全部收起": "Collapse all",
"全部配对组": "All paired groups",
"全部驻留时长": "Total residency",
"全部（最多 100）": "All (max 100)",
"共": "Total",
"关于“时长为 0 为什么还有记录”：原始 checkin awl 行里存在 total=0、bg=0 的记录项（表示该实体在统计结构里被登记过，但本统计窗口内累计持锁为 0 ms，对唤醒持锁耗电没有时长贡献）。为免干扰阅读，主图和主表默认只列非零项，0 ms 条目收在下方折叠区中完整保留可查。": "About 0 ms entries: raw checkin awl lines can include total=0, bg=0 records (the entity is registered in stats but accumulated 0 ms of lock time in this window, contributing no wakelock drain). To keep the main view clean, the main views list non-zero items and all 0 ms entries are preserved in the collapsed section below.",
"其中 apps mAh": "Of which apps mAh",
"其中后台": "Of which background",
"其中屏幕 mAh": "Of which screen mAh",
"其中比例分摊 mAh": "Of which smear mAh",
"具名系统项（原始 key）": "Named system item (raw key)",
"内存": "Memory",
"内存 (RAM)": "Memory (RAM)",
"内核/uid 0 持锁": "Kernel / uid 0 locks",
"内核可见总量 (MemTotal)": "Kernel-visible total (MemTotal)",
"分析「哪个应用把 CPU 拉在高频档位上跑」的耗电分析者与系统调优工程师。注意它按应用拆分，不是按 CPU 核心（cpu0/cpu1…）拆分。": "For battery analysts and system tuners asking which apps push the CPU to high frequencies. Broken down by app/UID, not by CPU core (cpu0/cpu1…).",
"分母＝全部 pwi uid 行 mAh 总和，非整机实测掉电": "Denominator = sum of all pwi uid rows (mAh), not measured device drain",
"列含义：其中屏幕 mAh 指该 UID 总耗电中归属屏幕分量的部分（原始列 screenPowerMah）；其中比例分摊 mAh 指 AOSP 模型把未直接归到具体应用的系统功耗按比例摊派给该 UID 的份额（原始列 proportionalSmearMah）。两列均为累计总 mAh 的子项，已含在总 mAh 内，不可再加到总 mAh 上。": "Columns: screen mAh is the screen component portion of this UID's total (screenPowerMah); smear mAh is the AOSP model's proportional share of unattributed system power smeared to this UID (proportionalSmearMah). Both are sub-items already included in total mAh — do not add them to total mAh again.",
"前台服务 FGS": "Foreground Services FGS",
"前台服务的存在本身不直接等于异常耗电（例如正常听歌也是前台服务），但累计时长占整个统计窗口的比例越高，说明该服务在窗口内持续未被系统冻结/回收的时间越长；若同时伴随长唤醒锁、频繁网络或 CPU 活动，就会增加持续耗电。": "A foreground service is not inherently abnormal (e.g. music playback), but a high share of the window means it stayed unfrozen for longer; combined with long wakelocks or frequent network/CPU activity, it increases continuous drain.",
"前台服务累计时长 Top 10（具体起止时刻见下表）": "Top 10 foreground service cumulative durations (event timestamps in table below)",
"前台服务累计时长明细与起止事件表（前 50 项，点击展开）": "Foreground service duration & event timestamps (top 50, click to expand)",
"前台服务（FGS = Foreground Service，app.foreground_service）：应用通过通知栏常驻通知声明正在执行用户可感知的任务（如音乐播放、导航、同步、语音助手）。系统给予较高优先级，不轻易冻结或回收。": "Foreground Service (FGS, app.foreground_service): an app declares a user-visible ongoing task via a persistent notification (music, navigation, sync, voice assistant), receiving higher priority against freezing/reclaim.",
"前往耗电洞察时段榜 →": "Go to Power Insights window list →",
"剩余电量 RM": "Remaining charge RM",
"剩余电量 RM（charge_log）": "Remaining charge RM (charge_log)",
"剩余电量 RM（fg）": "Remaining charge RM (fg)",
"区域 (locale)": "Locale",
"单任务累计运行时长 Top": "Single-job cumulative runtime Top",
"单任务累计运行时长 Top 10": "Top 10 single-job cumulative runtime",
"单任务累计运行时长明细（前 20）": "Single-job runtime details (top 20)",
"单次唤醒锁持有超长": "Single wakelock hold too long",
"占 Σuid 比例": "Share of Σuid",
"占比 %": "Share %",
"占比 —": "Share —",
"占比（%）": "Share (%)",
"占统计窗口比例": "Share of stats window",
"厂商 RM 对照掉电": "Vendor RM reference drain",
"厂商 RM 对照曲线（vendor_reported）": "Vendor RM reference curve (vendor_reported)",
"厂商 SOH 健康度提示": "Vendor SOH hint",
"厂商上报 VendorReported": "Vendor-reported",
"厂商上报·未独立校准": "Vendor-reported · not independently calibrated",
"厂商扩展旁路数据（独立声明）": "Vendor extension sidecar data (separately declared)",
"厂商电流梯形积分（充电−/放电+ 约定）": "Vendor current trapezoidal integral (charge− / discharge+ convention)",
"历史时序规则信号（B2 History）": "History Sequence Signals (B2 History)",
"原因码": "Reason code",
"原始 AWL 字段表（ms 原值与 evidence 字段）": "Raw AWL field table (raw ms values & evidence fields)",
"原始 B2 History Findings 表与 evidence_record_ids": "Raw B2 History findings table & evidence_record_ids",
"原始 CTF 字段表（原始频率索引、msec 列与 record 属性）": "Raw CTF field table (raw frequency index, msec columns & record attributes)",
"原始 GCF 频率表（kHz 原值）": "Raw GCF frequency table (raw kHz)",
"原始 JBC 诊断输出（原始 ppm 整数与全部字段）": "Raw JBC diagnostics output (raw ppm integers & all fields)",
"原始 capabilities / capability-detail 表（含 verified commit/anchor 与原始枚举串）": "Raw capabilities / capability-detail tables (with verified commit/anchor & raw enums)",
"原始 findings 表（finding_id、evidence_record_ids、原始 observed/threshold JSON）": "Raw findings table (finding_id, evidence_record_ids, raw observed/threshold JSON)",
"原始 series-metadata 全表（完整 schema_fingerprint）": "Raw series-metadata table (full schema_fingerprint)",
"原始值（kHz）": "Raw value (kHz)",
"原始字段表（ms 原值与 record 属性）": "Raw field table (raw ms values & record attributes)",
"原始电量 raw_soc": "Raw charge raw_soc",
"原始统计与计数明细（metric 计数表、原始微秒时间窗口与契约版本号）": "Raw statistics & counts (metric counts, raw microsecond window & schema versions)",
"原始证据表（完整 record_id、原始 time 串、values JSON 与原过滤框）": "Raw evidence table (full record_id, raw time string, values JSON & original filter)",
"原文本行首汇总为": "Original header summary line reads",
"参考口径不完整，仅完成已有项对照": "Reference baselines incomplete; compared available items only",
"口径": "Basis",
"口径与当前数据说明": "Methodology & current data notes",
"可读时间": "Readable time",
"右列为数值（title 悬停看完整名）": "Values on right (hover title for full name)",
"各数据源有效观测覆盖（蓝=有效采样，灰斜纹=声明/检出空窗）": "Effective coverage per source (blue = sampled, hatched gray = declared/detected gaps)",
"各状态硬件分量 mAh 堆叠": "Hardware component mAh stack by state",
"各记录 time 字段最大值减最小值": "Max minus min of record time fields",
"各领域能力状态 100% 构成": "Domain capability status 100% breakdown",
"合并组": "Merged groups",
"同样运行 10 秒，跑在 500 MHz 和跑在 3,000 MHz 的功耗相差数倍。看某个应用的驻留时长是否集中在高 MHz 档位、以及灭屏驻留是否依然落在高档位，比只看总 CPU 时间更能发现高频耗电行为。": "Running 10 s at 500 MHz vs 3,000 MHz can differ several-fold in power. Seeing whether an app's residency clusters in high-MHz levels — especially while screen is off — reveals high-frequency drain patterns that total CPU time alone misses.",
"名": "items",
"名次": "Rank",
"名称状态": "Name status",
"后台 Job（WorkManager / JobScheduler 任务）是待机与夜间耗电的常见来源。这里直接给出“单任务累计运行时长”和“按实体（应用）聚合运行/后台时长”：某应用后台任务运行时间很长、次数很多，就值得去 Timeline 的 JobScheduler 泳道看它的执行时段与对应亮屏/唤醒情况。": "Background jobs (WorkManager / JobScheduler) are a common source of standby and overnight drain. Shown here are per-job cumulative runtime and per-entity (app) total/background runtime: if an app runs jobs for long or very often, check its JobScheduler lane on Timeline together with screen-on and wakeup events.",
"后台与锁": "Background & Locks",
"后台时长": "Background time",
"后台运行": "Background runtime",
"含 nature 来源标注": "With nature tags",
"含插电/充电时段": "Include plugged/charging windows",
"启动（start）": "Start",
"启发式阈值 · 事实比较 · 非因果断言；观测值与阈值已按单位格式化，原始 JSON 在折叠区。": "Heuristic thresholds · factual comparison · non-causal; observed values and thresholds formatted by unit, raw JSON in collapsed sections.",
"命中项给出观测值 vs 阈值的事实对比和关联记录，便于顺着 entity 去 Timeline 或耗电洞察核对；但阈值是启发式经验值，命中不等于因果定性。": "Hits compare observed values against thresholds with linked evidence, helping you cross-check the entity on Timeline or Power Insights. Thresholds are heuristic; a hit is not a causal verdict.",
"品牌 / 产品": "Brand / product",
"唤醒与组播锁": "Wakelocks & Multicast",
"唤醒事件密集聚簇（唤醒风暴）": "Wakeup storm cluster",
"唤醒原因 wr Top5（全机上下文 · 完整字符串换行显示，悬停整行提示）": "Top 5 wakeup reasons (wr, device-wide · full text wrapped, hover row for details)",
"唤醒锁": "Wakelock",
"唤醒锁名 Top5（按窗内持有总时长，锁名完整显示，悬停整行看时长）": "Top 5 wakelock names (by total hold time in window, full names, hover row for duration)",
"唤醒锁名 Top5（history w 位 tag 观察分段窗内累计 · 非独占单锁持有）": "Top 5 wakelock names (history w-flag tag-observation segments in window · non-exclusive per-lock holds)",
"口径说明：此处按 history w 全局位的闭合 tag 观察分段累计窗内重叠（未闭合不外推），不等于 checkin partial_time_msec（分摊时间）或 partial_total_duration_msec（非分摊实际总时长，since-reset 累计），也不等于 w 全局位总时长（并发合并）。单锁权威累计见 Timeline 内 Userspace Wakelocks checkin 表。": "Scope note: sums window overlap over closed history w-flag tag-observation segments (unclosed not projected). Differs from checkin partial_time_msec (apportioned time) and partial_total_duration_msec (non-pooled actual total, since-reset), and from total w-flag held time (concurrency merged). For authoritative per-lock totals see the Userspace Wakelocks checkin table in Timeline.",
"窗内无 ≥1 秒的已闭合 w 位 tag 观察分段": "No closed w-flag tag-observation segments ≥1 s in this window",
"唤醒锁连续长持有会话": "Long continuous wakelock session",
"唤醒锁长持有": "Long wakelock hold",
"唤醒锁（WakeLock）会阻止 CPU 进入深度休眠（suspend）。其中后台持锁时长（bg_time_msec）最值得关注：亮屏持锁有时属于正常使用，灭屏/后台仍长时间持锁则会直接拉长 CPU 唤醒时间、增加耗电。可拿这里的 uid/包名去 Timeline 的 Userspace wakelock 泳道找具体发生时刻。": "WakeLocks prevent deep CPU suspend. Background hold time (bg_time_msec) matters most: screen-on locks can be normal, whereas long background/screen-off holds extend CPU awake time and drain battery. Use the uid/package here to find exact occurrences in Timeline's Userspace wakelock lane.",
"回到默认缩放": "Reset to default zoom",
"图顶红色横条 = 亮屏 · 无色 = 灭屏": "Red bar at chart top = screen on · uncolored = screen off",
"在 Timeline 聚焦此窗": "Focus this window in Timeline",
"在 Vendor 查看该时段曲线": "View this window's curves in Vendor",
"在电池上 · 亮屏": "On battery · screen on",
"在电池上 · 灭屏/Doze": "On battery · screen off / Doze",
"均率 —": "Avg rate —",
"基于 Android Bugreport 的耗电与后台行为分析": "Battery drain & background behavior analysis from Android bugreport",
"基于 batterystats 历史事件流（history projection）重建状态区间后评估的 4 类时序规则：B-DOZE-INTRUSION（Doze 休眠期内持有唤醒锁）、B-KWL-SESSION（单个唤醒锁连续持有超阈值）、B-SCREEN-OFF-DRAIN（灭屏时段掉电速率达阈值）、B-WAKEUP-STORM（滑动窗口内唤醒事件密集聚簇）。": "Four time-sequence rules evaluated after reconstructing state intervals from the batterystats history stream (history projection): B-DOZE-INTRUSION (wakelock held in Doze), B-KWL-SESSION (single wakelock session over threshold), B-SCREEN-OFF-DRAIN (screen-off drain rate at threshold), B-WAKEUP-STORM (dense wakeup cluster in sliding window).",
"基于 batterystats 历史投影声明 6 条时序规则：默认评估 B-CHG-ANOMALY、B-DSG-RAPID、B-SCREEN-OFF-DRAIN（灭屏掉电速率）、B-WAKEUP-STORM（唤醒聚簇）；B-KWL-SESSION 与 B-DOZE-INTRUSION 两条锁区间规则默认跳过（RULE_PENDING_VALIDATION），显式开启 enabled=1 后也须通过 Ewl 流一致性门与 checkin app.wakelock 对账门。": "Six history sequence rules are declared: B-CHG-ANOMALY, B-DSG-RAPID, B-SCREEN-OFF-DRAIN and B-WAKEUP-STORM run by default; B-KWL-SESSION and B-DOZE-INTRUSION are skipped by default (RULE_PENDING_VALIDATION), and even when explicitly enabled with enabled=1 must pass the Ewl stream consistency gate and checkin app.wakelock reconciliation gate.",
"长锁与 Doze 侵入结论不再直接采信 history w/Ewl 事件流配对：w 是系统全局嵌套位（裸 w= 只是 tag 观察），Ewl 裸值为起始快照且 +/- 受 mRecordAllHistory 门控。排查单锁长持有时请优先看 checkin Userspace Wakelocks 聚合表（partial_max_duration_msec / partial_total_duration_msec）与 Timeline 锁泳道对照。": "Long-lock and Doze intrusion claims no longer trust raw w/Ewl event pairing: w is a global nesting flag (bare w= is tag observation), and bare Ewl values are start snapshots while +/- transitions are gated by mRecordAllHistory. For per-lock holds prefer the checkin Userspace Wakelocks table (partial_max_duration_msec / partial_total_duration_msec) and cross-check Timeline lanes.",
"规则结果属于“启发式阈值下的事实比较”，不是因果判决；默认跳过的锁规则在下方「跳过规则与原因」及上方提示中给出明确 reason_code。开启的锁规则若出现跳行、重复 acquire、孤儿释放、池身份未解析或与 checkin 单次最长/累计矛盾，会整规则 skip 而不输出部分区间（未闭合会话绝不外推到窗末）。": "Rule results are heuristic factual comparisons, not causal verdicts. Default-skipped lock rules show explicit reason_code values above and in Skipped Rules. Enabled lock rules skip atomically (zero partial intervals) on parse skips, duplicate acquires, orphan releases, unresolved pool identities, or checkin max/total mismatches; unclosed sessions are never projected to window end.",
"异常信号为启发式规则的事实比较（非因果断言）；部分 legacy 规则在现代 checkin 版本因缺少对应输入指标而跳过；B2 的 B-KWL-SESSION 与 B-DOZE-INTRUSION 两条 history 锁区间规则因 v36 锁状态语义未过一致性/对账门而默认跳过（reason_code=RULE_PENDING_VALIDATION，见 B2 模块跳过原因，不计入上方 B2 条数），长锁请以 checkin Userspace Wakelocks 聚合表为准。合计 0 条不等于「设备无异常」。case 规则与 B2 history 规则明细分别见对应页签。": "Signals are heuristic factual comparisons (non-causal). Some legacy rules skip on modern checkin versions lacking input metrics. The two B2 history lock-interval rules (B-KWL-SESSION and B-DOZE-INTRUSION) are skipped by default pending lock-state consistency and checkin reconciliation (reason_code=RULE_PENDING_VALIDATION, see B2 module skip reasons; excluded from the B2 count above), so use the checkin Userspace Wakelocks aggregate table for long locks. A total of 0 does not mean no device issues. Case and B2 history details are in their respective tabs.",
"基于 case 中的 checkin 聚合记录（records/v1）运行的固定阈值规则扫描（findings/v1，A/B 类规则）：例如“唤醒锁长持有”“Doze 期间唤醒占比偏高”“单次唤醒锁持有超长”等。": "Fixed-threshold rule scan over case checkin aggregate records (records/v1, findings/v1 A/B rules), such as long wakelock holds, high Doze wakeup share, or overly long single wakelock holds.",
"基带 (Radio)": "Baseband (Radio)",
"多快照差分 per-app mAh（精确时窗差分 · Estimated）": "Multi-snapshot per-app mAh (exact window delta · Estimated)",
"多段耗电时段概览图": "Multi-segment Drain Overview",
"多段耗电时段概览图（一幅图标注全部候选时段 · 点击色条或编号跳转对应时段卡）": "Drain windows overview (all candidate windows in one chart · click bar or label to jump)",
"多源时间曲线总览（库仑计与 SOC 对照）": "Multi-source timeline overview (Coulomb vs SOC)",
"存储": "Storage",
"学习容量上下界（learned，非额定）": "Learned capacity bounds (learned, not rated)",
"学习容量范围": "Learned capacity range",
"它只说明「有哪些频率档位可选」（频率越高通常功耗越大），本身不说明任何应用在什么时间跑了多少电；分析谁在耗电请看上方 CTF、Timeline 或耗电洞察。": "It only tells which frequency levels exist (higher MHz usually means higher power), not which app used them or when. To see who consumes power, use CTF above, Timeline, or Power Insights.",
"安全补丁": "Security patch",
"安全补丁级别": "Security patch level",
"完成记录丢弃比": "Completion drop ratio",
"完成记录有效率": "Completion validity ratio",
"完整": "Complete",
"定位 (GNSS)": "GNSS (location)",
"实体": "Entity",
"实体 / 锁": "Entity / lock",
"实际可用 (MemAvailable)": "MemAvailable",
"容器": "Container",
"对耗电分析的作用": "Why it matters for battery",
"小时率": "Hourly rate",
"屏幕": "Screen",
"屏幕状态": "Screen state",
"展开逐次时刻明细": "Expand individual timestamps",
"工具派生": "Tool-derived",
"工具派生 Derived": "Derived (tool-computed)",
"已充满": "Full",
"已声明": "Declared",
"已检参考项未触发显著偏离判据": "Checked reference items did not trigger divergence thresholds",
"已禁用 CPU 排序不显示全 0": "CPU sort disabled; all-zero column hidden",
"已经在看 Job Pairs、想进一步知道“这些后台任务是怎么结束的（正常完成、超时、配额限制、被系统取消等）”的分析者。": "For readers of Job Pairs who want to know how background jobs ended (finished normally, timeout, quota limit, system cancel, etc.).",
"序列定义数": "Series definitions",
"序列数据性质构成（nature，点击展开）": "Series nature composition (click to expand)",
"序列来源性质 Series": "Series Nature Catalog",
"库仑计剩余电量参考": "Coulomb charge",
"库仑计剩余电量曲线（放电下降、充电上升），与 SOC 曲线同向对照。": "Coulomb remaining-charge curve (falls on discharge, rises on charge), compared in the same direction as SOC.",
"应用": "App",
"应用 / Job": "App / job",
"应用 / UID": "App / UID",
"应用 / 实体": "App / entity",
"应用 CPU 频率驻留明细表（前 20 个实体，点击展开）": "App CPU frequency residency table (top 20 entities, click to expand)",
"应用/实体": "App / entity",
"应用侧": "App share",
"应用大值耗电速率异常": "App high drain-rate anomaly",
"应用频率驻留时间 CTF": "App Frequency Residency CTF",
"应用（包名，悬停看全量包名）": "App (package name, hover for full name)",
"底座/空闲": "Idle / base",
"异常信号": "Signals",
"异常信号为启发式规则的事实比较（非因果断言）；部分 legacy 规则在现代 checkin 版本因缺少对应输入指标而跳过，合计 0 条不等于「设备无异常」。case 规则与 B2 history 规则明细分别见「异常信号」页对应分组。": "Signals are factual comparisons under heuristic rules (not causal claims); some legacy rules are skipped on modern checkin versions lacking input metrics, so a total of 0 does NOT mean 'device has no issues'. Case rules and B2 history rules are grouped separately under Signals.",
"异常信号按规则分布": "Signals by rule",
"异常信号（case）": "Signals (case)",
"异常信号（case＋B2）": "Signals (case + B2)",
"归属说明：checkin 的 wmct 行 uid 恒为 0（系统全局汇总值，不带应用名），所以实体列显示为系统汇总。本模块的时间信息同时给出统计窗口区间，以及 Battery History 中 Wifi multicast 状态泳道的记录区间（两者口径不同，并列参考、不求和）。": "Attribution note: checkin wmct rows always carry uid 0 (system-wide aggregate, no app name), so entity is shown as system total. Time references show both the checkin accumulation window and Wifi multicast state intervals from Battery History (different bases, shown side by side, never summed).",
"当前日志中对应分项存在缺失或单边未列出，两通道数值不可逐项强行对齐。": "Some corresponding items are missing or only listed on one side in this log, so values from the two channels cannot be aligned item by item.",
"当前显示顺序编号（与概览图编号一一对应）": "Current display sequence number (matches #label in overview chart)",
"当前电荷计数": "Current charge counter",
"当前电荷计数 (Charge counter)": "Charge counter",
"当前电量": "Current charge",
"当前观测段未拆出满足非充电主导与质量门的高耗电时段（可切「宽松」档或勾选「含插电/充电时段」查看候选；下方累计耗电与硬件分量仍完整可用）": "No high-drain segments meeting non-charge and quality gates were split out in this observation span (try Relaxed tier or enable Include charging segments); cumulative drain and hardware breakdowns below remain fully available.",
"循环次数": "Cycle count",
"循环次数 (BMS)": "Cycle count (BMS)",
"循环次数 (BatteryCycleCount)": "Cycle count (BatteryCycleCount)",
"快照墙钟时间缺失（按快照序号排列）": "Snapshot wall-clock missing (ordered by snapshot index)",
"快照窗 Top per-app mAh delta": "Snapshot window top per-app mAh delta",
"快照窗排序": "Snapshot window sort",
"总时长": "Total time",
"总时长（含条形）": "Total time (with bar)",
"总览": "Overview",
"总览摘要": "Summary",
"总驻留时长": "Total residency",
"恢复之前时间范围": "Restore previous range",
"想快速筛出值得进一步下钻线索的耗电分析者。注意：它与上方 B2 History 不同——Findings 看聚合累计表，B2 看逐条历史事件时间流。": "For battery analysts triaging leads worth deeper investigation. Unlike B2 History above, Findings scans aggregate tables while B2 reads time-ordered history events.",
"想知道“哪些应用长时间挂在后台前台服务上”的耗电分析者与用户。": "For analysts and users asking which apps stay on long-running foreground services.",
"成功完成份额": "Successful finish share",
"打开 Timeline（不改缩放）": "Open Timeline (keep zoom)",
"把 Android JobScheduler 的两类记录按（UID + Job 服务名）配对的结果：调度/运行侧统计（jb：跑了多久、跑了几次、后台跑了多久）与任务完成记录（jbc：任务结束及停止原因计数）。": "Pairing of two Android JobScheduler record types by (UID + job service name): schedule/run stats (jb: duration, count, background time) and completion records (jbc: job finish & stop-reason counts).",
"抓取时刻 (dumpstate)": "Capture time (dumpstate)",
"抓取时间": "Capture time",
"报告时区": "Report timezone",
"报告版本不在该能力的支持范围内": "Report version is outside the supported range for this capability",
"报告语言": "Report language",
"持续时长": "Duration",
"持锁时长": "Lock hold time",
"指标族分布": "Metric family distribution",
"指标族分布（Top 12）": "Metric family distribution (Top 12)",
"指纹（短）": "Fingerprint (short)",
"按 CPU 时间": "By CPU time",
"按 Job 运行时长": "By job runtime",
"按 SOC 掉电速率 %/h 降序": "By SOC drain rate %/h desc",
"按 Σ delta mAh 降序": "By Σ delta mAh desc",
"按 Σ 均率 mAh/h 降序": "By Σ mean rate mAh/h desc",
"按临时白名单次数": "By temp whitelist count",
"按唤醒 Ewa 次数": "By wakeup (Ewa) count",
"按唤醒锁持有时长": "By wakelock hold time",
"按应用 / UID 统计的 CPU 频率驻留时长（app.cpu_freq_time）：在统计时间段内，每个应用分别在各档 CPU 频率上累计运行了多少毫秒（总驻留），其中在灭屏状态下累计运行了多少毫秒（灭屏驻留）。": "Per-app / UID CPU frequency residency (app.cpu_freq_time): within the statistics period, how many milliseconds each app ran cumulatively at each CPU frequency level (total residency), including screen-off milliseconds (screen-off residency).",
"按应用聚合累计运行 Top 10": "Top 10 apps by cumulative runtime",
"按应用聚合运行时长": "By per-app aggregated runtime",
"按应用聚合运行时长（前 20）": "Per-app aggregated runtime (top 20)",
"按快照时间先后": "By snapshot time",
"按时间先后（默认）": "By time (default)",
"按窗口掉电 mAh 降序": "By window drain mAh desc",
"按窗口时长降序": "By window duration desc",
"损坏": "Dead",
"掉电": "Drain",
"排序": "Sort",
"排查“为什么某项指标没有数值/显示不全”的分析者和工具开发者。它不是耗电数据本身，而是数据完整度与可信边界的说明。": "For analysts and tool developers asking why a metric is missing or incomplete. This describes data completeness and trust boundaries, not battery drain itself.",
"排查“后台任务频繁执行拖耗电”的分析者，以及需要核对调度与完成是否一致的开发者。": "For analysts investigating drain from frequent background jobs and developers checking schedule/completion consistency.",
"排查“待机时 WiFi 电流偏高 / 网络唤醒耗电”的分析者，或怀疑有应用频繁做局域网发现的开发者。": "For analysts investigating high WiFi idle current or network wakeups, or developers suspecting frequent LAN discovery by an app.",
"排查“息屏后 CPU 不睡觉、待机掉电快”的耗电分析者。与下方 WMCT（单一 WiFi 组播锁）不同，AWL 覆盖 CPU 唤醒锁这一大类。": "For analysts investigating CPU failing to sleep after screen-off and fast standby drain. Unlike WMCT below (WiFi multicast lock only), AWL covers CPU wakelocks broadly.",
"插电/充电主导（默认隐藏）": "Plugged/charge-dominant (hidden by default)",
"插电/是": "Plugged / yes",
"支持的频率档位 GCF": "Supported Levels GCF",
"收起提示（保持当前视图）": "Dismiss banner (keep current view)",
"收起非 Top 10 行": "Collapse to Top 10",
"放电 —": "Discharge —",
"放电与耗电数据速览（仅列数值事实）": "Discharge & drain facts at a glance (factual values only)",
"放电中": "Discharging",
"放电时段拆解榜（库仑计端点掉电）": "Discharge window breakdown (Coulomb endpoint drain)",
"放电步快速掉电": "Rapid discharge step",
"放电段": "Discharge segments",
"放电段（当前显示）": "Discharge (shown)",
"故障": "Failure",
"数值不同：": "Different value: ",
"数值见右列": "Values on right",
"数据与证据": "Data & Evidence",
"数据来源：bugreport 头部、getprop、bootconfig、/proc/meminfo、dumpsys meminfo/battery、df 与 canonical records；缺失项不显示、不补 0。括号内原始 kB 与 GiB 均按 1024 进制换算（bootconfig 标称值保留原字符串）。": "Sources: bugreport header, getprop, bootconfig, /proc/meminfo, dumpsys meminfo/battery, df and canonical records; missing items are omitted, never zero-filled. kB and GiB in parentheses use 1024-based conversion (bootconfig nominal strings kept verbatim).",
"数据源": "Data source",
"数据源有效观测覆盖（各数据源采样时间段与未采样间隔）": "Effective observation coverage by source (sampled spans vs gaps)",
"数据里有什么时间、没有什么时间：checkin 的 fgs 聚合行只有「累计时长（ms）+ 次数」两列，没有单次运行的起止时间戳。因此下方同时标出两类真实存在的时间：① 每个累计值所属的统计窗口起止时间（来自记录时间字段 bt.start_clock_time 与抓取时刻）；② Event Log 中实际记录到的 am_foreground_service_start / stop 事件发生时刻（按包名匹配列出，供逐次核对）。": "What time data exists: checkin fgs aggregate rows carry only cumulative duration (ms) and count, not per-run start/stop timestamps. Two real time references are shown below: (1) the accumulation window bounds (from record time bt.start_clock_time to dump time), and (2) actual am_foreground_service_start / stop events found in Event Log matched by package name.",
"整体解析状态": "Overall parse status",
"整机": "Device total",
"整机分量 mAh（含内联条形）": "Device-level component mAh (with inline bar)",
"无 CTF 行记录（空集显式展示）。": "No CTF rows recorded (shown explicitly as empty).",
"无 FGS 记录（空集显式展示）。": "No FGS records (shown explicitly as empty).",
"无 WMCT 数据可绘制": "No WMCT data to plot",
"无 WMCT 记录": "No WMCT records",
"无 WMCT 记录（空集显式展示）。": "No WMCT records (shown explicitly as empty).",
"无单任务调度运行时长数据。": "No single-job scheduled runtime data.",
"无带调度时长统计的 Job Pairs 行。": "No Job Pairs rows with scheduled runtime.",
"无异常信号（规则评估完成或未满足前置条件；见下方跳过规则说明）。": "No signal hits (rules evaluated or preconditions unmet; see skipped rules below).",
"无效": "Invalid",
"无效记录 (invalid)": "Invalid records",
"无线充电连接": "Wireless charger",
"无非零 AWL 持锁时长记录。": "No non-zero AWL lock hold durations.",
"无频率档位记录。": "No frequency level entries.",
"时区设置": "Timezone setting",
"时段 per-app mAh 口径：": "In-window per-app mAh basis:",
"时段内 per-app mAh：—（单快照无时段内 pwi 差分，不把自充电累计 mAh 摊入时段；提供多快照 --power-snapshot 可看精确 mAh）": "In-window per-app mAh: — (single snapshot has no in-window pwi delta; since-charged cumulative mAh is not prorated into windows; supply multiple --power-snapshot files for exact mAh)",
"时段净充入": "Net charge in window",
"时段净放电（电流积分）": "Net discharge in window (current integral)",
"时段卡片默认折叠，标题行依次给出顺序编号、时段与耗电概览；点击标题行展开局部曲线、应用归因与上下文证据，点击上方概览图色条会自动定位并展开对应时段。": "Window cards are collapsed by default showing sequence number, time range and drain summary. Click the header row to expand local curve, app attribution and context; click a bar in the overview chart above to locate and auto-expand that window.",
"时段掉电": "Window drain",
"时段掉电（库仑计端点差）": "Window drain (Coulomb endpoint delta)",
"时段边界由库仑计端点样本自动划分（起点 → 终点均为完整可读时刻，时区见页首）；掉电为库仑计首末读数差值，非估算平均电流。": "Window boundaries are derived from Coulomb endpoint samples (start → end in full readable timestamps, timezone in header); drain is the first-to-last Coulomb reading difference, not estimated average current.",
"时长 ms 堆叠": "Duration ms stack",
"时间口径：这是整段统计时间内的累计时长（没有逐秒变化曲线），统计时间段＝本次统计开始时刻（日志 bt.start_clock_time）至抓取报告时刻，具体起止见下方「统计时间段」一行。频率换算：CTF 的频率编号（frequency_index）与下方「CPU 支持的频率档位表（GCF）」里的编号一一对应。": "Time basis: cumulative durations over the statistics period (not a per-second curve); period = statistics start (log bt.start_clock_time) to report capture time (see Statistics period below). Frequency mapping: CTF frequency indices match indices in the CPU supported levels table (GCF) below.",
"时间序列的“来源身份证”目录（series-metadata/v1）：列出每条曲线/序列的 nature（来源性质）、解析器来源 adapter_ref 和 schema 指纹。": "Origin catalog of time series (series-metadata/v1): nature (provenance kind), adapter_ref and schema fingerprint per curve/series.",
"时间轴": "Timeline",
"映射电量 mapped_soc": "Mapped charge mapped_soc",
"显示前": "Show top",
"显示口径：": "Scope:",
"最大化学容量 Qmax": "Max chemical capacity Qmax",
"有效样本不足，未产出结果": "Insufficient valid samples; no result produced",
"有限证据浏览（可读时间、单位值摘要）": "Limited evidence browser (readable time, formatted values)",
"未充电": "Not charging",
"未加锁时 WiFi 芯片/固件会过滤组播与广播包以降低功耗；持有组播锁后，设备必须接收并上报更多局域网广播/组播流量，WiFi 子系统更难进入深度省电状态。持锁时间越长，潜在的 WiFi 待机耗电越高。": "Without the lock, WiFi firmware filters multicast/broadcast packets to save power; holding a multicast lock forces the device to receive and deliver more LAN traffic, preventing deep WiFi power saving. Longer holds increase potential WiFi standby drain.",
"未匹配包名（checkin.uid 未含该 uid）": "Package unmatched (uid absent from checkin.uid)",
"未单列": "Not itemized",
"未在电池上（充电中）· 亮屏": "Not on battery (charging) · screen on",
"未定义": "Undefined",
"未展示、降级或未核验说明（显式原因，不静默消失）": "Hidden, degraded or unverified panels (explicit reasons, never silently dropped)",
"未归因": "Unaccounted",
"未形成单一时钟观测窗（详情见下方折叠区）": "No single-clock observation window (see collapsed details below)",
"未提供主报告文本（仅 case 导出时 Estimated power use 段不可用；可传 --history-input/--insights-input 获取）": "Main report text not provided (Estimated power use section unavailable in case-only export; pass --history-input/--insights-input)",
"未提供单一墙上时钟窗口": "No single wall-clock window available",
"未提供多快照输入。需要时段内精确 per-app mAh 时：传 ≥2 份同次开机（bt.start_clock_time_msec 相同、同设备）的 bugreport/快照路径给重复旗标": "No multi-snapshot input. For exact in-window per-app mAh, pass ≥2 same-boot bugreport/snapshot paths (identical bt.start_clock_time_msec and same device) via the repeatable flag",
"未提供状态码": "Status code not provided",
"未提供（日志无循环计数字段）": "Not provided (no cycle count field in log)",
"未插/否": "Unplugged / no",
"未检出可用于高耗电时段拆解的库仑计（Bcc/厂商 RM）或电池电流序列（有效点不足）；下方仍展示可用的累计耗电 mAh 与硬件分量": "No coulomb counter (Bcc/vendor RM) or battery current series with enough valid points for high-drain segmentation; available cumulative mAh and hardware breakdowns are still shown below.",
"未知": "Unknown",
"未获取": "Not available",
"未获取连续库仑计时间轴": "Continuous coulomb timeline not available",
"未获取（固定下限 10 mAh）": "Not available (fixed floor 10 mAh)",
"未解析": "Unresolved",
"未评估的跳过规则（前置条件不满足，显式登记）": "Skipped rules (preconditions unmet, explicitly recorded)",
"未识别标签": "Unrecognized label",
"未识别标签（": "Unrecognized label (",
"本 case/输入无可用 pwi uid 行（累计 per-app 显式空，不猜 0）。": "No usable pwi uid rows in this case/input (cumulative per-app left explicitly empty, never guessed as 0).",
"本图已换算为剩余电量参考（mAh，与 SOC 同向），窗口掉电取原始 Bcc 端点差。": "Plotted as remaining-charge reference (mAh, aligned with SOC); window drain uses raw Bcc endpoint difference.",
"本时段与快照差分窗边界一致（容差 ≤30 s）：下方 per-app mAh 为 AOSP 模型差分（Estimated），非实测": "Window boundaries match a snapshot delta window (tolerance ≤30 s): per-app mAh below is an AOSP model delta (Estimated), not measured",
"本段 Global 主分量合计": "Sum of Global main components in this section",
"本窗口内未记录 wr 唤醒原因事件": "No wr wakeup reason events recorded in this window",
"本表只描述数据来源性质，不包含具体曲线数值；数值曲线请去「Timeline」或「耗电洞察」查看。": "This table describes data provenance only, not curve values; see Timeline or Power Insights for numeric curves.",
"本页模块跳转：": "Jump to module on this page:",
"条事件": " events",
"条形＝总时长相对比例": "Bars show relative total duration",
"构建类型 / 签名": "Build type / tags",
"查看 Vendor 曲线": "View Vendor curves",
"查看归因 →": "View attribution →",
"查看解析警告 →": "View parse warnings →",
"标注": "Labels",
"标称 / 设计容量": "Rated / design capacity",
"标称 / 设计容量（power_profile）": "Rated / design capacity (power_profile)",
"核心比例指标（ppm 已换算为可读百分比 %）": "Core ratio metrics (ppm converted to readable %)",
"模块 · CPU 支持的频率档位表（GCF）": "Module · CPU Supported Frequency Levels (GCF)",
"模块 · WiFi 组播锁（WMCT）": "Module · WiFi Multicast Lock (WMCT)",
"模块 · 任务完成与停止原因诊断（JBC Diagnostics）": "Module · Job Completion & Stop Reasons (JBC Diagnostics)",
"模块 · 前台服务（FGS）": "Module · Foreground Services (FGS)",
"模块 · 历史时序规则信号（B2 History）": "Module · History Sequence Rule Signals (B2 History)",
"模块 · 后台任务运行配对（Job Pairs）": "Module · Background Job Pairing (Job Pairs)",
"模块 · 序列来源性质目录（Series）": "Module · Series Nature Catalog (Series)",
"模块 · 应用 CPU 频率驻留时间（CTF）": "Module · App CPU Frequency Residency (CTF)",
"模块 · 聚合唤醒锁（AWL）": "Module · Aggregated Wakelock (AWL)",
"模块 · 聚合记录规则信号（Findings）": "Module · Aggregate Record Rule Signals (Findings)",
"模块 · 解析能力矩阵（Capabilities）": "Module · Parse Capability Matrix (Capabilities)",
"模型 mAh（含内联条形）": "Model mAh (with inline bar)",
"模型估算": "Model estimate",
"模型估算 Estimated": "Estimated (model)",
"模型算耗 / 模型放电区间": "Model drain / model discharge range",
    "实测放电（battery.discharge.total_mah）": "Measured discharge (battery.discharge.total_mah)",
"模型算耗 —": "Model drain —",
"模型计算估算·非实测": "Model estimate · not measured",
"横条宽度＝时段时长（真实时间比例，过窄给最小可见宽度）；「放电段」为非充电主导时段，「充电段」为插电/充电主导时段（默认隐藏）。编号「#k」按下方当前显示卡片的排列顺序给出，与卡片右上角「图注 #k」一一对应；悬停色条可看完整起止、时长与掉电。支持 Tab 聚焦后回车跳转。": "Bar width = window duration (true time scale, minimum visible width for narrow windows); 'discharge' bars are non-charge-dominant windows, 'charge' bars are plugged/charge-dominant windows (hidden by default). Label '#k' follows current card display order and matches 'Legend #k' on cards; hover a bar for full bounds, duration and drain. Tab to focus and Enter to jump.",
"次": "times",
"次数": "Count",
"次数 —": "Count —",
"次数（含后台）": "Count (incl. background)",
"正常": "Good",
"每行左侧为 UID 与包名简称（左对齐），横条自左向右堆叠各非零主分量（颜色见图例），条尾数值即该 UID 非零主分量合计 mAh（与条紧邻、不隔空留白）。堆叠只取不含 `:` 的主分量（`cpu:fg` 等子键不重复相加）；UID 括号明细常与行首总 mAh 存在原文三位有效数字舍入差。`pwi` checkin 与本段是两次 dumpsys，累计值有秒级微差，分别展示不跨源相加。": "Each row shows UID and short package name on the left; bars stack non-zero main components left-to-right (legend colors), and the value at bar end is the sum of non-zero main components (adjacent to the bar). Stacks include only main keys without ':' (subkeys like cpu:fg are not double-counted). UID parenthetical parts often differ slightly from row-total mAh due to 3-significant-digit rounding in the original log. pwi checkin and this section come from two separate dumpsys calls with second-level timing differences, so they are shown separately and never summed across sources.",
"注记": "Notes",
"注：状态区间为布尔 On/Off 首尾跨度，与 checkin 累计持锁计时口径不同，不必相等，仅作发生时段参考。": "Note: state intervals span On/Off transitions in Battery History and need not equal checkin cumulative lock time; used only as timing reference.",
"满充/设计容量基准": "Full-charge / design capacity baseline",
"满充学习容量 FCC": "Learned full charge capacity FCC",
"灭屏": "Screen off",
"灭屏下前台服务活跃": "Foreground service active with screen off",
"灭屏时段掉电速率偏高": "High screen-off drain rate",
"灭屏驻留时长": "Screen-off residency",
"点击展开或收起说明": "Click to expand or collapse help",
"点击跳转到下方对应时段卡片": "Click to jump to the matching window card below",
"热等级": "Thermal status",
"状态": "Status",
"状态含义：完整（Complete）= 按已登记布局完整解析；部分（Partial）= 部分字段或部分条目未满足解析门；不支持（Unsupported）= 布局版本未登记或不在支持范围（附原登记原因码，如 VERSION_UNREGISTERED）。": "Status meanings: Complete = parsed fully per registered layout; Partial = some fields/entries failed parse gates; Unsupported = layout version unregistered or out of scope (original reason code such as VERSION_UNREGISTERED kept).",
"状态块": "State block",
"状态已映射为中文：完整 Complete / 部分 Partial / 不支持 Unsupported。部分与不支持项不伪造数值，原因用中文解释并保留原登记码。": "Statuses: Complete / Partial / Unsupported. Partial and unsupported items never fabricate values; reasons explain why and keep the original registered code.",
"状态筛选：": "Filter status:",
"环境光/接近": "Light / proximity",
"用于下限比例参考": "Used as reference floor",
"用户操作": "User activity",
"由其它观测工具派生": "Derived from other observed tools",
"由工具规则派生计算": "Derived by tool rules",
"电压 / 温度": "Voltage / temperature",
"电池健康": "Battery health",
"电池健康与状态": "Battery health & status",
"电池健康度 SOH": "Battery state of health (SOH)",
"电池循环次数": "Battery cycle count",
"电池技术": "Battery chemistry (technology)",
"电池温度": "Battery temperature",
"电池温度（charge_log）": "Battery temperature (charge_log)",
"电池温度（fg）": "Battery temperature (fg)",
"电池电压": "Battery voltage",
"电池电压（charge_log）": "Battery voltage (charge_log)",
"电池电压（fg）": "Battery voltage (fg)",
"电池电流": "Battery current",
"电池电流曲线（mA）": "Battery current curve (mA)",
"电池电流曲线（mca.* 电池电流约定：放电正/充电负）": "Battery current curve (mca.* convention: positive on discharge, negative on charge)",
"电池电流（charge_log）": "Battery current (charge_log)",
"电池电流（fg）": "Battery current (fg)",
"电池电流（放电正/充电负）": "Battery current (discharge+ / charge−)",
"电池（实时与容量状态）": "Battery (live & capacity state)",
"电流积分对照（净）": "Current integral reference (net)",
"电量百分比": "Charge percent",
"直接给出可疑时间窗的线索：唤醒锁长会话说明某 uid 长时间阻止 CPU 休眠；唤醒风暴说明短时间内唤醒事件密集（如闹钟/推送/网络唤醒反复触发）；Doze 侵入与灭屏掉电则定位系统已进入省电态却仍被拉起的时段。可点卡片上的「打开 Timeline」去对照泳道。": "Provides concrete windows to investigate: long wakelock sessions block CPU suspend for one uid; wakeup storms show dense wakeups in a short span (alarms/push/network); Doze intrusion and screen-off drain locate periods where the system was pulled out of power-saving states. Use Open Timeline on cards to inspect lanes.",
"相机": "Camera",
"相邻快照窗 per-app mAh 差分（Estimated 模型估算，非实测）；负值＝估算重分摊忠实保留。": "Per-app mAh delta between adjacent snapshots (Estimated model, not measured); negative values reflect model re-attribution and are preserved as-is.",
"看耗电洞察时段 →": "View Power Insights windows →",
"瞬时电压 voltage_now": "Instant voltage (voltage_now)",
"瞬时电流 current_now": "Instant current (current_now)",
"硬件分量（中文 / 原始 key）": "Hardware component (label / raw key)",
"硬件标称（bootconfig DDR）": "Hardware nominal (bootconfig DDR)",
"窗内 CPU 全 0，隐藏 CPU 列": "CPU time all 0 in window; CPU column hidden",
"窗内 delta mAh": "In-window delta mAh",
"窗内 mAh delta（Estimated）": "In-window mAh delta (Estimated)",
"窗内净充入曲线": "In-window net charge curve",
"窗内唤醒锁累计持有时长（— 表示未持锁，该行因 Job/白名单活动入榜）": "Cumulative wakelock hold in window (— = no lock held; row listed due to job/whitelist activity)",
"窗内 tag 分段持锁时长（history w 位 tag 观察分段累计，非独占单锁、非 checkin 累计）": "Window tag-segment hold duration (history w-flag tag-observation segments, non-exclusive and not a checkin cumulative total)",
"该 UID 窗内 tag 分段合并覆盖时长 ÷ 窗口时长": "Merged tag-segment coverage duration in window for this UID divided by window duration",
"窗内库仑计样本": "In-window coulomb samples",
"窗内应用活动排名（实测行为指标 · 非 mAh）": "In-window app activity ranking (measured behavior metrics · not mAh)",
"窗内掉电曲线": "In-window drain curve",
"窗内无持续 ≥1 秒的可归因 wakelock 锁名区间": "No attributable wakelock name intervals ≥1 s in this window",
"包含充电段，端点净变化不能作为纯放电排名": "Contains charging; endpoint delta excluded from discharge ranking",
    "采样间隔超过自适应阈值，缺少连续放电判定依据": "Sampling interval exceeds adaptive threshold; continuous discharge cannot be established",
    "数据源声明的采样缺口/覆盖不足": "Declared sampling gap or insufficient coverage",
"窗内电池电流": "In-window battery current",
"窗口起点 → 窗口终点": "Window start → end",
"端点差": "Endpoint delta",
"端点跨度": "Endpoint span",
"符合档位未进前 K": "Beyond Top K",
"类型": "Type",
"系统": "System",
"系统/全局": "System / global",
"系统/空实体键": "System / empty entity key",
"系统健康状态码 (health)": "System health code (health)",
"系统提示": "System hint",
"系统级累计值": "System-level aggregate",
"索引 / 码常量": "Index / code constant",
"累计 per-app 耗电量（mAh）": "Cumulative per-app mAh",
"累计估算 mAh（含内联条形）": "Cumulative estimated mAh (with inline bar)",
"累计口径非时段差分；完整分项与硬件构成见「耗电洞察」页。": "Cumulative basis, not window delta; see Power Insights for full breakdown and hardware components.",
"累计持锁汇总": "Cumulative lock summary",
"累计持锁汇总（checkin 系统汇总）": "Cumulative lock summary (checkin system total)",
"累计时长": "Cumulative duration",
"累计运行": "Cumulative runtime",
"红条=亮屏 · 无色=灭屏": "Red = screen on",
"组播锁 WMCT": "Multicast Lock WMCT",
"统计口径": "Aggregation scope",
"统计时间段（checkin 累计归属区间）：": "Statistics period (checkin accumulation span):",
"统计时间段（累计归属区间）：": "Statistics period (accumulation span):",
"统计窗口（累计时长归属区间）：": "Accumulation window (span for cumulative durations):",
"编号 #k 对应下方卡片「图注 #k」": "#k matches 'Legend #k' below",
"缺少时序库仑计/电流序列，未生成高耗电时段卡": "No time-series coulomb/current data; high-drain window cards not generated",
"缺少频率档位对照表（GCF），暂不能换算为 MHz（未匹配档位标「档位 #编号」）": "Frequency table (GCF) missing; cannot convert to MHz yet (unmatched indices shown as Level #n)",
"耗电分析报告": "Battery Drain Report",
"耗电分析报告 · bhistorian": "Battery Drain Report · bhistorian",
"耗电概览": "Drain summary",
"耗电洞察": "Power Insights",
"耗电洞察（高耗电时段拆解与窗内应用归因）": "Power Insights (High-Drain Windows & In-Window Attribution)",
"联动顺序：先用「档位 + 含插电/充电时段」筛出候选集合，再按「排序方式」排列，最后取「显示前 K 个」。「含插电/充电时段」是独立的充电时段包含开关，不勾选时只显示非充电主导时段；勾选后充电主导时段也会参与筛选与排序。右侧计数实时显示「符合筛选总数」与「当前显示数」，当符合数 ≤ K 时调大 K 不会改变卡片数。": "Filter order: tier + include-charge filter the candidate set first, then sort mode orders them, then Top K limits the count. Include plugged/charging windows is an independent switch: unchecked shows only non-charge-dominant windows; checked lets charge-dominant windows also match and sort. The counter shows matched vs displayed counts; if matched ≤ K, raising K won't add cards.",
"聚合唤醒锁 AWL": "Aggregated Wakelock AWL",
"聚合唤醒锁（AWL = Aggregated Wakelock，app.aggregated_wakelock）：系统按 UID/组件标签汇总记录的应用唤醒锁持有统计，给出总持锁时长（total_time_msec）和后台持锁时长（bg_time_msec）。它不同于 Timeline 里逐次的 wakelock 名称记录，而是按实体汇总的时长表。": "Aggregated Wakelock (AWL, app.aggregated_wakelock): per-UID/component wakelock summary from the system, giving total hold time (total_time_msec) and background hold time (bg_time_msec). Unlike per-name Timeline wakelock entries, this is an entity-aggregated duration table.",
"聚合记录规则信号（Findings）": "Aggregate Record Signals (Findings)",
"能力 / 字段": "Capability / field",
"能力与序列": "Capabilities & Series",
"能力完整或无需附加说明": "Capability complete or no extra note needed",
"能力状态堆叠构成": "Capability status breakdown",
"自本次充电以来 per-app 累计耗电（Estimated mAh，前 8 项，点击展开）": "Cumulative per-app drain since last charge (Estimated mAh, top 8, click to expand)",
"自本次充电以来累计耗电专区（since-charged · Estimated 模型估算）": "Cumulative Since-Charge Drain (since-charged · Estimated model)",
"自窗口起点净充入 mAh（端点归零）": "Net charge from window start (mAh, zeroed at start)",
"自窗口起点累计掉电 mAh（端点归零）": "Cumulative drain from window start (mAh, zeroed at start)",
"良好": "Good",
"蓝牙": "Bluetooth",
"蓝线为库仑计剩余电量参考（mAh，左轴，放电下降、充电上升），绿线为 history Bl 实测 SOC（%，右轴），两者同向对照、共用同一时间横轴。浅橙色带为非充电主导强度前 8 时段。": "Blue line: coulomb remaining-charge reference (mAh, left axis, falls on discharge / rises on charge). Green line: measured history Bl SOC (%, right axis). Both move in the same direction on a shared time axis. Light orange bands mark the top 8 non-charge drain segments by intensity.",
"蓝线为库仑计剩余电量参考（mAh，左轴；本机 Bcc 原始读数为累计放出电量口径，已换算为与 SOC 同向的剩余口径），绿线为 history Bl 实测 SOC（%，右轴，稀疏采样间隔过大处断线不插值）。两线共用同一时间横轴，仅作走势对照、不混算单位。浅橙色带为非充电主导强度前 8 时段（悬停看起止与掉电）。": "Blue line: coulomb remaining-charge reference (mAh, left axis; this device's raw Bcc counts cumulative discharge and was converted to a remaining-charge basis aligned with SOC). Green line: measured history Bl SOC (%, right axis, gaps left un-interpolated). Shared time axis for trend comparison only; units are never mixed. Light orange bands mark top 8 non-charge segments by intensity (hover for bounds and drain).",
"蜂窝射频": "Cellular radio",
"行首汇总与参考口径显著偏离（未提升为上方 KPI）：": "Header summary diverges markedly from reference baselines (not promoted to KPIs above):",
"行首汇总数值对照：": "Header summary comparison:",
"被筛选隐藏（可点击）": "Hidden (clickable)",
"覆盖占比": "Coverage share",
"观测与解析概况": "Observation & parse overview",
"观测值 vs 阈值": "Observed vs threshold",
"观测值 vs 阈值对比（竖线＝阈值）": "Observed vs threshold (vertical line = threshold)",
"观测跨度": "Observation span",
"规则": "Rule",
"规则声明": "Rule declaration",
"规则结果属于“启发式阈值下的事实比较”，不是因果判决（例如唤醒锁长会话若跨 history 记录边界会被标 censored，表示区间右端被截断）；部分规则若缺少前置 token 或遇到解析跳变会被跳过并在下方列出原因。与底部「聚合记录规则信号（Findings）」的区别：B2 读时间序列历史事件，Findings 读 checkin 聚合累计值。": "Rule results are factual comparisons under heuristic thresholds, not causal verdicts (e.g. a wakelock session crossing a history boundary is marked censored, meaning its right edge is truncated). Rules missing required tokens or hitting parse discontinuities are skipped with reasons below. Difference from Aggregate Record Signals (Findings): B2 reads time-ordered history events, Findings reads checkin cumulative aggregates.",
"规则评估清单（本次 0 命中）": "Evaluated rules list (0 hits this time)",
"规范记录数": "Canonical records",
"视图切换：": "View:",
"视频": "Video",
"解析器对这份 bugreport 各数据字段的“支持程度清单”（capabilities/v1 类别级 + capability-detail/v1 字段级）：哪些字段完整解析、哪些部分解析、哪些不支持。": "Support matrix for fields in this bugreport (capabilities/v1 category-level + capability-detail/v1 field-level): which fields parse fully, partially, or are unsupported.",
"解析提示：": "Parse note: ",
"解析能力矩阵 Capabilities": "Parse Capabilities Matrix",
"解析警告与降级来源": "Parse warnings & degraded sources",
"计数": "Count",
"记录总数": "Total records",
"记录时间字段跨度": "Record time span",
"设备": "Device",
"设备与 Android": "Device & Android",
"设备与系统信息（固定信息在前，电池/内存/存储等状态读数在后）": "Device & system info (fixed info first, battery/memory/storage state readings after)",
"设备与系统概览": "Device & system overview",
"设备代号 (device)": "Device codename",
"设备信息": "Device info",
"设备型号": "Device model",
"设备直接观测/记录": "Directly observed / recorded by device",
"设备观测 Measured": "Measured (device observed)",
"该 UID 窗内唤醒锁合并区间覆盖时长 ÷ 窗口时长": "Merged wakelock intervals inside window ÷ window duration",
"该字段布局版本未登记，按登记规则处理（未强行猜列）": "Layout version for this field is unregistered; handled per registry rules (columns are not guessed)",
"该时段不在 Timeline 可用时间范围内": "This window is outside the Timeline range",
"说明": "Details",
"说明：w 池覆盖": "Note: w pool coverage",
"说明：主列与 apps 列是「整机分量」与「其中应用部分」的关系（差额属于系统/内核/未按应用分摊部分），两者并列展示、不做简单减法归因；时长为该硬件分量在统计窗口内的工作时长原文换算。": "Note: main column and apps column relate as device-level component vs app-attributed portion (remainder belongs to system/kernel/unattributed parts), shown side by side without simple subtraction; duration is working time of that hardware component in the window.",
"读数注意两点：① 下方“索引计数”统计的是各停止原因上的累计次数（同一任务组可有多次停止计数，因此计数合计可大于上方配对组数），占比分母为这些计数之和；② 若码表状态为 unresolved（当前固件的停止原因码数量/映射未在工具码表中登记），只能如实展示索引编号与占比，不能猜测它对应的中文原因名。": "Two reading notes: (1) index counts below are cumulative counts per stop reason (one job group can have multiple stop counts, so total counts can exceed paired groups); percentages use the sum of these counts as denominator. (2) If code table state is unresolved (stop-reason count/mapping for this firmware is not registered in the tool table), only raw indices and shares are shown without guessing reason names.",
"谁需要看": "Who should read this",
"调度与完成均观测到": "Both schedule and completion observed",
"超限项": "Over-limit",
"跨空窗净变化参考（非连续观测，窗内未采样，不进高耗电排名）": "Cross-gap net change reference (discontinuous, unsampled inside, excluded from high-drain ranking)",
"跳过原因": "Skip reason",
"跳过规则与原因": "Skipped rules & reasons",
"过冷": "Cold",
"过压": "Over voltage",
"过滤 metric / entity / 值摘要 / id…": "Filter metric / entity / value summary / id…",
"过滤 series_id / metric / 来源…": "Filter series_id / metric / source…",
"过热": "Overheat",
"这些数据逐字取自日志 checkin 的 pwi 具名行（屏幕 scrn、蜂窝 cell、通话 phone、Wi-Fi wifi、空闲 idle、未归因 unacc 等），与 canonical 投影的 power.use.* 完全同源（右侧给出交叉核对结果）。具名系统项在 pwi 中每类通常只有一行整机值，因此「行数=1」是原始格式本身，不是漏加。": "These values are taken verbatim from checkin pwi named rows (screen scrn, cellular cell, phone phone, Wi-Fi wifi, idle, unaccounted unacc, etc.) and share the exact same source as canonical power.use.* (cross-checked on the right). Each named system item typically has one device-level row in pwi, so 'row count = 1' reflects the raw format itself, not missing aggregation.",
"这是 CPU 支持的频率档位清单（静态对照表），不是实际运行频率的变化曲线，只回答「这台设备的 CPU 支持哪些频率档位」，并给上方「应用 CPU 频率驻留」里的频率编号提供 MHz 对照。": "This is the list of frequency levels supported by the CPU (a static lookup table), not a curve of actual runtime frequencies. It answers only which levels this CPU supports and maps the frequency indices in CPU Frequency Residency above to MHz.",
"这是什么": "What it is",
"进入耗电洞察 →": "Open Power Insights →",
"逐索引停止原因分布": "Stop-reason distribution by index",
"通话": "Phone call",
"避免误判耗电口径：Measured（设备观测）是系统记录的实测值；Estimated（模型估算）是按功率模型算出的估算耗电；VendorReported（厂商上报）来自厂商私有日志、未经工具独立校准；Derived（工具派生）是工具二次计算的序列。不同 nature 不能直接相加或当同一精度比较。": "Avoid mixing measurement bases: Measured is observed by the system; Estimated is computed by a power model; VendorReported comes from vendor-private logs without independent calibration by this tool; Derived is computed secondarily by this tool. Different natures must not be summed directly or treated as equal precision.",
"部分": "Partial",
"部分数据缺失或解析不完整": "Some data missing or partially parsed",
"配对完整": "Fully paired",
"配对完整 (paired)": "Fully paired (paired)",
"配对审计计数分布": "Pairing audit counters",
"配对状态构成（单条汇总）": "Pairing status breakdown",
"配对覆盖率": "Pair coverage",
"配对记录总数": "Total paired records",
"配置信息": "Configuration info",
"采样间隔超自适应阈值": "Sample interval exceeds adaptive threshold",
"重分摊": "Re-attributed",
"闪光灯": "Flashlight",
"闪存标称（bootconfig UFS）": "Flash nominal (bootconfig UFS)",
"间接帮助判断后台任务是否被频繁打断重启：如果某类任务大量因超时/异常原因结束，可能导致 JobScheduler 稍后重试、反复拉起进程，间接增加耗电。": "Indirectly reveals frequent job interruption/restart: many jobs ending by timeout or abnormal reasons may cause JobScheduler retries and repeated process starts, adding drain indirectly.",
"间接帮助：当你发现某类耗电指标缺失（如某个传感器/蓝牙分量没有值）时，先来这里确认是解析器按登记规则主动跳过（未猜列、未补 0），而不是把缺失误当成 0 耗电。": "Indirect help: when a power metric is missing (e.g. a sensor/Bluetooth component), check here first to confirm the parser skipped it per registered rules (no guessed columns or zero-filling) instead of mistaking missing data for zero drain.",
"阈值 —": "Threshold —",
"隐藏系统提示 UID": "Hide system-hint UIDs",
"需要核对「这台设备的 CPU 支持哪些频率档位」或把上方驻留统计里的频率编号换算成 MHz 的人。": "For anyone checking which frequency levels this CPU supports or translating frequency indices in CTF residency into MHz.",
"需要确认“图上这条线是实测的还是估算的/厂商自报的”的分析者；普通看结论的用户一般不需要逐行阅读。": "For analysts checking whether a curve is measured, model-estimated or vendor-reported; casual readers usually don't need row-by-row detail.",

"非零持锁明细（同序 Top 10）": "Non-zero hold details (same-order Top 10)",
"音频": "Audio",
"项数占比 %": "Item share %",
"顺序": "Order",
"频率值已按下方「CPU 支持的频率档位表」换算为 MHz 显示": "Frequencies converted to MHz using the CPU supported levels table below",
"频率编号（frequency_index）": "Frequency index (frequency_index)",
"频率（MHz）": "Frequency (MHz)",
"首末全程对照（全程 Top ≠ 各时段 Top）": "First-to-last full-span comparison (full-span Top ≠ per-window Top)",
"驻留 Top3 档位（时长与占比）": "Top 3 residency levels (duration & share)",
"高": "High",
"默认/其他": "Default / other",
"默认标准档高耗电时段": "Default standard-tier high-drain windows",
"（BatteryStats 估算参考值）": "(BatteryStats estimate for reference)",
"（一键脚本对应参数": " (one-click script flag",
"（原文未含 Capacity 行）": "(original text has no Capacity line)",
"（可切换宽松档或勾选含插电时段）": " (try Relaxed tier or enable include-charge)",
"（已达上限截断）": "(truncated at cap)",
"（异常偏低，不建议用于健康度判断）": "(abnormally low; not recommended for health assessment)",
"（窗口窄于全时段 1/512，滚轮缩小/拖拽平移可用，继续放大按 Timeline 原生步进规则调整）": " (window narrower than 1/512 of full span; use wheel/drag to pan and Timeline's native step limits for further zoom)",
"）。门不过会在写盘前拒绝（零部分文件）。": "). Gate failures abort before any files are written (no partial outputs).",
"，原始未命名/子项桶）": ", raw unnamed/sub-item bucket)",
"：无可比较数值（显式空集）": ": no comparable values (explicit empty set)",
"：无可绘制数据（空集显式展示，不补 0）": ": no plottable data (shown explicitly as empty, not zero-filled)",
"：无覆盖数据": ": no coverage data",
"经典 BH 汇总表（System Stats / App Stats · 同源 canonical）": "Classic BH summary tables (System Stats / App Stats · same canonical source)",
"未加载经典 BH 汇总数据源（无 history/Timeline 输入）；不拼装备用裸 JSON 表。": "Classic BH summary source not loaded (no history/Timeline input); no fallback raw-JSON table is assembled.",
"与 Timeline 底部经典面板同源（BhReportData，零重复解析原始文本）；核心 Aggregated Checkin Stats 默认展开，其余分节、Battery History 与 App Stats 默认折叠。": "Same source as the classic panel at the bottom of Timeline (BhReportData, zero re-parsing of raw text); the core Aggregated Checkin Stats is expanded by default, other sections, Battery History and App Stats are collapsed by default.",
"该分节无数据行（不伪造空表）。": "This section has no data rows (no fake empty table).",
"无 App Stats 数据行。": "No App Stats data rows.",
"数据源中无核心 Summary 分节（不伪造空表）。": "The source has no core Summary section (no fake empty table).",
"补充口径行（非经典原表）": "Supplementary scope row (not part of the classic table)",
"灭屏总时长（battery.time.screen_off_realtime_msec）": "Total screen-off time (battery.time.screen_off_realtime_msec)",
"Screen Off Uptime（灭屏期间 CPU 清醒时长，非灭屏总时长）": "Screen Off Uptime (CPU awake time while screen off, not total screen-off time)",
"数据源注记：": "Source notes:",
"口径注记：① Screen On/Off Discharge Rate 以 checkin 整数百分比 ÷ 对应亮/灭屏时长，短窗口受整数舍入影响大（亮屏极短时 0% 即显示 0.00%/hr）；上方「亮屏 / 灭屏实测放电速率」按库仑计 mAh 折算，口径与统计窗口不同，两者不可直接互推。② App Wakeup Alarms 汇总自各应用 checkin apk.wakeups 字段；按闹钟名明细（App Wakeup Alarms 分节）另含 *job.deadline* 等 JobScheduler 到期闹钟，两口径合计可能不一致。③ Device Idle Mode Enabled Time 读 misc.device_idle_mode_enabled_time_msec，部分 ROM 该字段恒 0；Device Idling Time 读 device_idling_time_msec（Idling 汇总）；前者为 0 不代表未进入 Doze，Doze 时长以 Idling 行为准。": "Scope notes: (1) Screen On/Off Discharge Rate uses the checkin integer percentage divided by the corresponding screen-on/off duration; short windows are heavily affected by integer rounding (a very short screen-on window with 0% shows 0.00%/hr). The 'Screen on/off measured discharge rate' above is derived from coulomb-counter mAh, with a different scope and window, so the two cannot be directly inter-converted. (2) App Wakeup Alarms aggregates each app's checkin apk.wakeups field; the per-alarm-name detail (App Wakeup Alarms section) additionally includes JobScheduler deadline alarms such as *job.deadline*, so the two totals may differ. (3) Device Idle Mode Enabled Time reads misc.device_idle_mode_enabled_time_msec, which is always 0 on some ROMs; Device Idling Time reads device_idling_time_msec (Idling aggregate). A 0 in the former does not mean Doze was never entered; use the Idling row for Doze duration.",
"电池循环次数（BMS）": "Battery cycle count (BMS)",
"电池循环次数（BMS）（次）": "Battery cycle count (BMS) (cycles)",
"BMS 满充容量（mAh）": "BMS full charge capacity (mAh)",
"BMS 满充容量": "BMS full charge capacity",
"电池健康度 SOH（%）": "Battery state of health SOH (%)",
"剩余电量 SOC（%）": "Remaining charge SOC (%)",
"电池状态摘要（窗口读数与健康）": "Battery status summary (window readings & health)",
"窗口首/末 SOC（%）": "Window start/end SOC (%)",
"实测掉电（mAh）": "Measured drain (mAh)",
"灭屏掉电速率": "Screen-off drain rate",
"亮屏掉电速率": "Screen-on drain rate",
"电池温度（°C）": "Battery temperature (°C)",
"电池电压（mV）": "Battery voltage (mV)",
"电池电流末值（mA）": "Battery current, last value (mA)",
"插拔/充电状态": "Plug/charge state",
"项目": "Item",
"读数": "Reading",
"口径与来源": "Scope & source",
"设备与系统信息（固定信息在前，电池/内存等状态读数在后）": "Device & system info (fixed info first, battery/memory state readings after)",
"设备与系统信息（固定信息在前，电池/存储等状态读数在后）": "Device & system info (fixed info first, battery/storage state readings after)",
"设备与系统信息（固定信息在前，电池状态与健康读数在后）": "Device & system info (fixed info first, battery state & health readings after)",
"窗口内 checkin 库仑计有效观测覆盖（短窗补充）": "In-window checkin coulomb-counter effective coverage (short-window supplement)",
"厂商长周期电流与 SOC 覆盖图（全周期）": "Vendor long-period current & SOC coverage (full period)",
"展开大图": "Expand large view",
"近 1h": "Last 1h",
"近 24h": "Last 24h",
"本次放电": "This discharge",
"全周期": "Full period",
"放电电流放大": "Discharge current zoom",
"关闭": "Close",
"范围：": "Range:",
"电池电流曲线（mA）· 大图": "Battery current curve (mA) · large view",
"大图已展开，关闭后返回此处。": "Large view is open; it returns here when closed.",
"无点序列可交互（展示预渲染静态图）；范围切换与放电放大不可用。": "No point series for interaction (showing pre-rendered static chart); range switching and discharge zoom are unavailable.",
"N/A（未获取厂商长周期序列）——本卡不拿 checkin 短窗冒充长周期厂商图。": "N/A (no vendor long-period series obtained) — this card does not pass off the checkin short window as a vendor long-period chart.",
"本图为窗口内 checkin 库仑计短窗覆盖（补充性质）；厂商长周期全周期覆盖见下方独立整行卡。": "This chart is the in-window checkin coulomb-counter short-window coverage (supplementary); vendor full-period coverage is in the standalone full-width card below.",
"读数来自已解析厂商 sidecar（vendor_reported，未独立校准）与 canonical 库仑计；缺失项显式 N/A 并注明原因，不补假 0。电流符号约定：放电正/充电负。": "Readings come from the parsed vendor sidecar (vendor_reported, not independently calibrated) and the canonical coulomb counter; missing items show explicit N/A with a reason, never zero-filled. Current sign convention: discharge positive / charge negative.",
"充电电流取绝对值（原始充电电流为负）；放电电流为正。charging_*_ma 与 charging_*_abs_ma 同值。": "Charging current is shown as absolute value (raw charging current is negative); discharge current is positive. charging_*_ma equals charging_*_abs_ma.",
"mean 含短时亮屏/负载尖峰；median 代表窗口典型底电流；均为放电侧样本（充电为负，另计绝对值口径）。": "mean includes brief screen-on / load spikes; median represents the window's typical baseline current; both are discharge-side samples (charging is negative, with a separate absolute-value scope).",
"N/A（未获取厂商循环序列）": "N/A (no vendor cycle series obtained)",
"厂商 BMS 序列 · 首末值": "Vendor BMS series · first/last",
"Y 轴：自动": "Y axis: auto"
}"###;

const RULES_JSON_RAW: &str = r###"[
[
"^非充电主导放电时段掉电（标准档筛选，当前\\ ([\\s\\S]+?)\\ 条\\ ·\\ 起止均含完整日期与秒）$",
"Non-charge-dominant drain windows (standard-tier filter, currently \u00011\u0001 · full timestamps)"
],
[
"^命中\\ ([\\s\\S]+?)\\ ·\\ 展示\\ ([\\s\\S]+?)$",
"Matched \u00011\u0001 · shown \u00012\u0001"
],
[
"^case：命中\\ ([\\s\\S]+?)\\ 展示\\ ([\\s\\S]+?)\\ ·\\ B2：命中\\ ([\\s\\S]+?)\\ 展示\\ ([\\s\\S]+?)（默认跳过锁规则不计入）$",
"case: matched \u00011\u0001 shown \u00012\u0001 · B2: matched \u00013\u0001 shown \u00014\u0001 (default-skipped lock rules excluded)"
],
[
"^厂商\\ BMS\\ 序列\\ ·\\ 首末值（剔除单点\\ 0\\ 毛刺\\ ([\\s\\S]+?)\\ 处）$",
"Vendor BMS series · first/last (removed \u00011\u0001 single-point 0 glitches)"
],
[
"^([0-9,\\.]+)\\ →\\ ([0-9,\\.]+)\\ 次$",
"\u00011\u0001 → \u00012\u0001 cycles"
],
[
"^电流均值/中位数口径：([\\s\\S]+?)$",
"Current mean/median scope: \u00011\u0001"
],
[
"^容量与电池字段来源：标称/设计容量取\\ power_profile（checkin\\ pws\\ battery_capacity_mah）；厂商\\ SOH\\ 提示取\\ getprop\\ 的\\ vendor\\.smc\\.sohUxTitle（厂商智能充电上报，未经独立校准）；当前电荷计数取\\ dumpsys\\ battery\\ 的\\ Charge\\ counter（原始单位\\ µAh\\ 换算为\\ mAh）；模型算耗与放电区间取\\ checkin\\ pws（computed_power_mah\\ /\\ min_drained_power_mah–max_drained_power_mah）。([\\s\\S]+?)\\ ([\\s\\S]+?)其余来源：bootconfig、/proc/meminfo、dumpsys\\ meminfo、df\\ 与\\ canonical\\ records。$",
"Capacity & battery field sources: rated/design capacity from power_profile (checkin pws battery_capacity_mah); vendor SOH hint from getprop vendor.smc.sohUxTitle (vendor smart-charging report, not independently calibrated); charge counter from dumpsys battery Charge counter (raw µAh converted to mAh); model drain and discharge range from checkin pws (computed_power_mah / min_drained_power_mah–max_drained_power_mah). \u00011\u0001 \u00012\u0001Other sources: bootconfig, /proc/meminfo, dumpsys meminfo, df and canonical records."
],
[
"^状态含义：paired=调度侧与完成侧都观测到；scheduled_only=只见调度/运行统计、未见完成记录；completion_only=只见完成记录、未见调度统计（常见于跨统计重置或进程被杀）；invalid=记录结构无效。read\\-time\\ 临时计算，不写入\\ case；缺失侧显示原值/汇总而不补\\ 0。统计窗口参考：([\\s\\S]+?)（([\\s\\S]+?)）。$",
"State meanings: paired = both schedule and completion observed; scheduled_only = schedule/run stats seen without completion records; completion_only = completion records seen without schedule stats (common across stats resets or process kills); invalid = malformed record structure. Computed read-time, not written into case; missing sides keep raw values/summaries without zero-filling. Statistics window reference: \u00011\u0001 (\u00012\u0001)."
],
[
"^（行首\\ Capacity\\ 解析值\\ ([\\s\\S]+?)、Computed\\ drain\\ 解析值\\ ([\\s\\S]+?)）；([\\s\\S]+?)（判据：Capacity\\ 偏离标称容量\\ <0\\.3\\ 倍或\\ >3\\.0\\ 倍，或\\ Computed\\ drain\\ 与\\ pws\\ 模型算耗相差\\ >2\\ 倍且绝对差\\ ≥50\\ mAh）。上方\\ KPI\\ 仍列标称容量、pws\\ 模型算耗与本段\\ Global\\ 合计（([\\s\\S]+?)）供独立对照；下方\\ Global\\ 与\\ UID\\ 分量逐项摘自日志原文（Estimated\\ 模型估算、非实测），各\\ UID\\ 子分量未单列时长显示「—」（不补\\ 0）。$",
" (header Capacity parsed as \u00011\u0001, Computed drain parsed as \u00012\u0001); \u00013\u0001 (criteria: Capacity <0.3× or >3.0× nominal, or Computed drain differs from pws model drain by >2× and ≥50 mAh absolute). KPIs above still list nominal capacity, pws model drain and Global component sum (\u00014\u0001) for independent comparison; Global and UID components below are quoted item by item from log text (Estimated model estimates, not measured), with '—' for un-itemized UID sub-items (never zero-filled)."
],
[
"^二者都是日志真实字段，但来自\\ BatteryStats\\ 两条不同的模型汇总输出通道：pwi\\ 具名行是\\ checkin\\ 的\\ System\\.PowerUseItem\\ 汇总（含\\ unacc\\ 未归因桶与比例分摊），下方文本段\\ Estimated\\ power\\ use\\ 的\\ Global\\ 是文本\\ dump\\ 的硬件分量树。([\\s\\S]+?)这属于设备端模型层的归集/分摊差异，不可把两表相加或把任一方当成实测值。若看具体哪些应用耗电，优先看上方\\ pwi\\ uid\\ 行排名与各窗口行为证据；若看硬件大类构成，参考下方文本段\\ Global\\ 并注意其\\ Estimated\\ 属性。$",
"Both are real log fields, but come from two different BatteryStats model summary channels: pwi named rows are checkin's System.PowerUseItem summary (including unaccounted 'unacc' bucket and proportional smear), while Global in the Estimated power use text section is the text dump's hardware component tree. \u00011\u0001This is a device-side model attribution/smear difference — do not add the two tables together or treat either as measured drain. To see which apps use power, prefer pwi uid rankings and per-window behavior evidence above; for hardware category mix, refer to Global below keeping its Estimated nature in mind."
],
[
"^方向说明：本机\\ Bcc\\ 原始读数为累计放出电量口径（放电时数值上升、充电时下降；与\\ Bl\\ 电量%\\ 对照\\ ([\\s\\S]+?)\\ 组有效变化中\\ ([\\s\\S]+?)\\ 组方向相反），因此原始\\ Bcc\\ 曲线与下行的\\ SOC\\ 曲线天然镜像反向。上图已换算为剩余电量参考（满充外推参考约\\ ([\\s\\S]+?)\\ mAh\\ −\\ 当前\\ Bcc）展示，与\\ SOC\\ 同向；时段掉电取窗内原始\\ Bcc\\ 末端减首端（换算常数相消，等于库仑计实测放出\\ mAh）。$",
"Direction note: raw Bcc on this device counts cumulative discharge (rises on discharge, falls on charge; direction opposes Bl SOC% in \u00012\u0001 of \u00011\u0001 valid changes), so raw Bcc mirrors SOC. The chart above plots a converted remaining-charge reference (extrapolated full-charge reference ~\u00013\u0001 mAh − current Bcc), aligned with SOC; window drain uses end minus start of raw Bcc (conversion constant cancels out, equal to measured Coulomb mAh discharged)."
],
[
"^默认折叠。点击上方标题展开全部\\ ([\\s\\S]+?)\\ 条配对行；原始毫秒整数见对应单元格\\ title（悬停），停止原因列为原始索引编号=次数（未映射码表时不猜测中文原因名）。source_mode=([\\s\\S]+?)\\ ·\\ report_version=([\\s\\S]+?)。$",
"Collapsed by default. Click the summary above to expand all \u00011\u0001 paired rows; raw millisecond integers are in cell title tooltips, and stop_reason_counts are raw index=count pairs (reason names are not guessed when the code table is unmapped). source_mode=\u00012\u0001 · report_version=\u00013\u0001."
],
[
"^原始区间时间戳与排序整数（µs\\ /\\ milli）：from_us=([\\s\\S]+?)\\ ·\\ to_us=([\\s\\S]+?)\\ ·\\ intensity_sort_milli=([\\s\\S]+?)\\ ·\\ mah_sort_milli=([\\s\\S]+?)\\ ·\\ pcth_sort_milli=([\\s\\S]+?)$",
"Raw interval timestamps & sort integers (µs / milli): from_us=\u00011\u0001 · to_us=\u00012\u0001 · intensity_sort_milli=\u00013\u0001 · mah_sort_milli=\u00014\u0001 · pcth_sort_milli=\u00015\u0001"
],
[
"^“学习容量上下界”对应\\ BatteryStats\\ 燃料计学习到的满充容量\\ min–max\\ learned（bt\\ 字段原始\\ µAh\\ 换算为\\ mAh）。([\\s\\S]+?)。$",
"Learned capacity bounds correspond to BatteryStats fuel-gauge min–max learned full-charge capacity (raw bt µAh converted to mAh). \u00011\u0001."
],
[
"^（行首\\ Capacity\\ 解析值\\ ([\\s\\S]+?)、Computed\\ drain\\ 解析值\\ ([\\s\\S]+?)）。偏离依据：([\\s\\S]+?)。因此上方\\ KPI\\ 改列标称容量、Global\\ 分量合计（([\\s\\S]+?)）与\\ checkin\\ pws\\ 模型算耗作交叉对照，而不直接采用行首汇总；下方\\ Global\\ 与\\ UID\\ 分量仍逐项摘自日志原文（Estimated\\ 模型估算、非实测，未按行首值修改），各\\ UID\\ 子分量未单列时长显示「—」（不补\\ 0）。$",
" (header Capacity parsed as \u00011\u0001, Computed drain parsed as \u00012\u0001). Divergence basis: \u00013\u0001. KPIs above therefore show nominal capacity, Global main component sum (\u00014\u0001) and checkin pws model drain for cross-reference instead of the header summary. Global and UID components below are still quoted verbatim from log text (Estimated model values, not measured, not modified by header values); UID sub-items not itemized show '—' (never zero-filled)."
],
[
"^isSystem/shouldHide\\ 标志仅作提示不过滤（全\\ uid\\ 忠实）；C1\\ 列不足未取到屏幕/分摊子项的\\ pwi\\ uid\\ 行\\ ([\\s\\S]+?)\\ 条（对应子列显式「—」，不补\\ 0）。$",
"isSystem/shouldHide flags are informational only (all UIDs kept faithfully); \u00011\u0001 pwi uid rows lacked C1 columns for screen/smear sub-items (shown as —, never zero-filled)."
],
[
"^总览曲线按源分面、不同\\ nature\\ 不混轴不求和；橙色\\ \\#1…\\ 色带为非充电主导强度前\\ 8\\ 时段（悬停看起止与掉电）。时区\\ ([\\s\\S]+?)（([\\s\\S]+?)）$",
"Overview curves are faceted by source; different natures never share a normalized axis or get summed. Orange #1… bands mark the top 8 non-charge segments by intensity (hover for bounds and drain). Timezone \u00011\u0001 (\u00012\u0001)"
],
[
"^码表状态：([\\s\\S]+?)（K_obs=([\\s\\S]+?)）\\ ·\\ 证据等级\\ code_table=([\\s\\S]+?)\\ index_mapping=([\\s\\S]+?)\\ metrics=([\\s\\S]+?)\\ ·\\ 校准：([\\s\\S]+?)（uncalibrated）$",
"Code table state: \u00011\u0001 (K_obs=\u00012\u0001) · evidence code_table=\u00013\u0001 index_mapping=\u00014\u0001 metrics=\u00015\u0001 · calibration: \u00016\u0001 (uncalibrated)"
],
[
"^以当前日志读数为例：pwi\\ unacc\\ 为\\ ([\\s\\S]+?)、pwi\\ wifi\\ 为\\ ([\\s\\S]+?)，而文本段\\ Global\\ wifi\\ 为\\ ([\\s\\S]+?)——同一名义类别在两个通道上数值差异显著时，反映的是模型归集/分摊通道差异而非解析错误。$",
"Example from this log: pwi unacc is \u00011\u0001, pwi wifi is \u00012\u0001, while text Global wifi is \u00013\u0001 — large differences for the same nominal category across the two channels reflect model attribution/smear channels rather than a parsing error."
],
[
"^主表显示\\ canonical\\ 序前\\ ([\\s\\S]+?)\\ 条（总记录\\ ([\\s\\S]+?)\\ 条）；wall_clock\\ 按报告时区（([\\s\\S]+?)）格式化，非墙上时钟显示相对时长与时钟域徽标（不把\\ elapsed\\ 当\\ 1970\\ 日期）。完整原始\\ values\\ 与过滤表见底部折叠区或\\ export\\ \\-\\-format\\ ndjson。$",
"Main table shows first \u00011\u0001 records in canonical order (of \u00011\u0001 total). wall_clock is formatted in report timezone (\u00012\u0001); non-wall-clock times show relative duration and clock-domain badges (elapsed is never treated as 1970 dates). Full raw values and original filter table are in the bottom collapsed section or via export --format ndjson."
],
[
"^record_total=([\\s\\S]+?)\\ ·\\ 单位已从\\ ms\\ 换算为可读时长\\ ·\\ 当前统计窗口：([\\s\\S]+?)（时区\\ ([\\s\\S]+?)）。$",
"record_total=\u00011\u0001 · durations converted from ms · statistics period: \u00012\u0001 (timezone \u00013\u0001)."
],
[
"^报告时区完整时分秒\\ ·\\ 库仑计样本\\ ([\\s\\S]+?)\\ 点（中位间隔\\ ([\\s\\S]+?)）\\ ·\\ 观测覆盖\\ ([\\s\\S]+?)\\ ·\\ 强度名次\\ \\#([\\s\\S]+?)（同池内排序序号）$",
"Full timestamps in report timezone · \u00011\u0001 coulomb samples (median interval \u00012\u0001) · coverage \u00013\u0001 · intensity rank #\u00014\u0001 (within candidate pool)"
],
[
"^行首\\ Computed\\ drain\\ ([\\s\\S]+?)\\ 与\\ checkin\\ pws\\ 模型算耗\\ ([\\s\\S]+?)\\ 相差\\ ([\\s\\S]+?)\\ 倍（超过\\ 2\\ 倍且绝对差\\ ≥50\\ mAh）$",
"Header Computed drain \u00011\u0001 differs from checkin pws model drain \u00012\u0001 by \u00013\u0001× (>2× and absolute difference ≥50 mAh)"
],
[
"^首末全程对照窗（全程\\ Top\\ ≠\\ 各时段\\ Top）。负值＝估算重分摊非负消耗。([\\s\\S]+?)$",
"First-to-last full-span delta window (full-span Top ≠ per-window Top). Negative values are model re-attribution, not negative consumption. \u00011\u0001"
],
[
"^时段内\\ per\\-app\\ mAh：—（不把累计\\ mAh\\ 摊入时段）；本时段与\\ ([\\s\\S]+?)\\ 个相邻快照差分窗相交，点击底部「查看相交快照差分窗」查看精确\\ mAh$",
"In-window per-app mAh: — (cumulative mAh not prorated into windows); this window overlaps \u00011\u0001 adjacent snapshot delta windows (see buttons below to view exact mAh)"
],
[
"^默认「标准」档门限：时长\\ ≥5\\ min、单窗端点掉电\\ ≥\\ ([\\s\\S]+?)（标称容量基准\\ ([\\s\\S]+?)）、放电折算速率\\ ≥10\\ mA（内部筛选门限，页面不展示估算平均电流）、充电重叠\\ <50%\\ 且净放电、观测质量\\ ∈\\ \\{高,\\ 中\\}。档位只筛不重算；时段边界由库仑计/电流数据启发式划分。下方筛选器按「档位\\ \\+\\ 含插电开关\\ →\\ 所选排序\\ →\\ 前\\ K\\ 个」生效。$",
"Default 'Standard' tier thresholds: duration ≥5 min, window endpoint drain ≥ \u00011\u0001 (of nominal baseline \u00012\u0001), discharge-implied rate ≥10 mA (internal filter threshold; estimated average current is not shown on page), charging overlap <50% with net discharge, and quality ∈ {High, Medium}. Tiers filter only, never recompute; window boundaries are heuristically split from Coulomb/current data. Filters below apply in order: tier + include-charge switch → chosen sort → top K."
],
[
"^（按时间分布绘制于图顶部，悬停红条看该段起止）\\ ·\\ ([\\s\\S]+?)\\ ·\\ 曲线\\ =\\ ([\\s\\S]+?)$",
"(drawn along chart top by time; hover red bars for interval bounds) · \u00011\u0001 · curve = \u00012\u0001"
],
[
"^插电/充电主导时段（默认隐藏）\\ ·\\ 观测质量：([\\s\\S]+?)\\ ·\\ 样本\\ ([\\s\\S]+?)\\ 点$",
"Plugged/charge-dominant window (hidden by default) · quality: \u00011\u0001 · \u00012\u0001 samples"
],
[
"^注：本次解析共记录\\ ([\\s\\S]+?)\\ 条警告，受展示预算约束仅内嵌前\\ ([\\s\\S]+?)\\ 条摘要（单条最长\\ 160\\ 字符），其余未嵌入报告。$",
"Note: \u00011\u0001 warnings were recorded in total; display budget embeds only the first \u00012\u0001 summaries (max 160 chars each) and omits the rest from the report."
],
[
"^不可用辅助来源（对应泳道/叠加不可用而不伪造数据）：([\\s\\S]+?)$",
"Unavailable auxiliary sources (matching lanes/overlays left unavailable without fabricating data): \u00011\u0001"
],
[
"^当前图注标注\\ ([\\s\\S]+?)\\ 段（编号与下方当前显示卡片一一对应）([\\s\\S]+?)。$",
"Legend currently marks \u00011\u0001 segments (numbers match displayed cards below)\u00011\u0001."
],
[
"^本次声明规则\\ ([\\s\\S]+?)\\ 条，命中信号\\ ([\\s\\S]+?)\\ 条，跳过（未评估）([\\s\\S]+?)\\ 条。“无异常信号”不等于“设备无异常”——跳过（INSUFFICIENT_SAMPLES）表示当前输入缺少该规则要求的\\ metric，规则根本没有执行比较（例如缺少\\ app\\.foreground、system\\.kernel_wakelock、app\\.wakelock\\ 等逐条指标时相关规则只能跳过）。$",
"Declared rules: \u00011\u0001, signal hits: \u00011\u0001, skipped (not evaluated): \u00013\u0001. 'No signals' does not mean 'no device issues' — a skip (INSUFFICIENT_SAMPLES) means the input lacks metrics required by that rule and the comparison never ran (for example missing app.foreground, system.kernel_wakelock or app.wakelock metrics forces related rules to skip)."
],
[
"^本窗亮屏占比\\ ([\\s\\S]+?)（亮屏时长\\ ([\\s\\S]+?)\\ /\\ 窗口时长\\ ([\\s\\S]+?)，共\\ ([\\s\\S]+?)\\ 段亮屏区间）$",
"Screen-on share \u00011\u0001 in this window (screen-on \u00012\u0001 / window \u00013\u0001, \u00014\u0001 screen-on intervals)"
],
[
"^finding_id：([\\s\\S]+?)\\ ·\\ 实体：([\\s\\S]+?)\\ ·\\ 指标：([\\s\\S]+?)$",
"finding_id: \u00011\u0001 · entity: \u00012\u0001 · metric: \u00013\u0001"
],
[
"^共\\ ([\\s\\S]+?)\\ 个频率条目（编号\\ \\#([\\s\\S]+?)–\\#([\\s\\S]+?)），频率范围\\ ([\\s\\S]+?)–([\\s\\S]+?)\\ MHz（原始单位\\ kHz\\ ÷\\ 1000）。$",
"\u00011\u0001 frequency entries (indices #\u00012\u0001–#\u00013\u0001), range \u00014\u0001–\u00015\u0001 MHz (raw unit kHz ÷ 1000)."
],
[
"^行首\\ Capacity\\ ([\\s\\S]+?)\\ 仅为标称容量\\ ([\\s\\S]+?)\\ 的\\ ([\\s\\S]+?)\\ 倍（低于\\ 0\\.3\\ 或高于\\ 3\\.0\\ 判据）$",
"Header Capacity \u00011\u0001 is only \u00013\u0001× the nominal capacity \u00012\u0001 (outside 0.3–3.0× threshold)"
],
[
"^Σ\\ 全部\\ pwi\\ uid\\ 行（截断前总和）：([\\s\\S]+?)$",
"Σ all pwi uid rows (before truncation): \u00011\u0001"
],
[
"^库仑计剩余电量参考曲线（Bcc\\ 换算）\\ ·\\ ([\\s\\S]+?)$",
"Coulomb remaining-charge reference (converted from Bcc) · \u00011\u0001"
],
[
"^强度名次\\ \\#([\\s\\S]+?)\\ ·\\ 命中档位\\ ([\\s\\S]+?)\\ ·\\ 观测质量：([\\s\\S]+?)$",
"Intensity rank #\u00011\u0001 · tiers matched: \u00012\u0001 · quality: \u00013\u0001"
],
[
"^case\\ ([\\s\\S]+?)\\ 条\\ ·\\ B2\\ history\\ ([\\s\\S]+?)\\ 条（启发式·非因果）$",
"case \u00011\u0001 · B2 history \u00012\u0001 (heuristic · non-causal)"
],
[
"^观测\\ report_version=([\\s\\S]+?)\\ ·\\ ([\\s\\S]+?)\\ ·\\ 规则阈值与跳过原因透明展示。$",
"Observed report_version=\u00011\u0001 · \u00012\u0001 · rule thresholds and skip reasons shown transparently."
],
[
"^([\\s\\S]+?)（时区\\ ([\\s\\S]+?)）·\\ record_total=([\\s\\S]+?)。累计时长为该窗口内多次运行加总；下方\\ Event\\ Log\\ 起止事件来自\\ logcat\\ 事件缓冲，缓冲起点可能早于统计窗口，两者并列不互推。$",
"\u00011\u0001 (timezone \u00012\u0001) · record_total=\u00013\u0001. Cumulative duration sums multiple runs inside this window; Event Log start/stop events below come from the logcat event buffer, which may start earlier than the statistics window. Shown side by side without inferring one from the other."
],
[
"^Event\\ Log\\ 缓冲内未检索到包名\\ ([\\s\\S]+?)\\ 的\\ am_foreground_service_start/stop\\ 记录（可能早于日志缓冲起点，不代表未运行）。$",
"No am_foreground_service_start/stop events for package \u00011\u0001 in Event Log buffer (may predate buffer start; does not prove it never ran)."
],
[
"^record_total\\ ([\\s\\S]+?)\\ ·\\ 合并组\\ ([\\s\\S]+?)$",
"record_total \u00011\u0001 · merged groups \u00012\u0001"
],
[
"^库仑计剩余电量与\\ SOC\\ 同图对照\\ ·\\ ([\\s\\S]+?)$",
"Coulomb remaining charge & SOC overlay · \u00011\u0001"
],
[
"^当前日志读数折合\\ ([\\s\\S]+?)（原始\\ bt\\ 字段\\ ([\\s\\S]+?)–([\\s\\S]+?)\\ µAh），不是额定容量；相对标称容量异常偏低时会在行内标明$",
"Current log values correspond to \u00011\u0001 (raw bt fields \u00012\u0001–\u00013\u0001 µAh), not rated capacity; abnormally low values vs nominal are flagged inline"
],
[
"^canonical\\ 明细（未截断：共\\ ([\\s\\S]+?)\\ 条）$",
"Canonical rows (untruncated: \u00011\u0001 total)"
],
[
"^实体：([\\s\\S]+?)\\ ·\\ 指标：([\\s\\S]+?)\\ ·\\ nature=([\\s\\S]+?)$",
"Entity: \u00011\u0001 · metric: \u00012\u0001 · nature=\u00013\u0001"
],
[
"^整体解析状态：([\\s\\S]+?)（([\\s\\S]+?)）\\ ·\\ 类别级能力项\\ ([\\s\\S]+?)\\ 项。$",
"Overall parse status: \u00011\u0001 (\u00012\u0001) · \u00013\u0001 category capability entries."
],
[
"^频率编号\\ ↔\\ MHz\\ 完整对照表（共\\ ([\\s\\S]+?)\\ 项，点击展开；供精确检索编号）$",
"Frequency index ↔ MHz full table (\u00011\u0001 items, click to expand; for exact index lookup)"
],
[
"^当前日志该学习容量\\ ([\\s\\S]+?)\\ 相对标称容量\\ ([\\s\\S]+?)\\ mAh\\ 异常偏低（已在行内标明），不代表额定容量，也不建议单独用于健康度判断$",
"Learned capacity \u00011\u0001 in this log is abnormally low relative to nominal capacity \u00012\u0001 mAh (flagged inline); it is not rated capacity and should not be used alone for health assessment"
],
[
"^part1=([\\s\\S]+?)\\ ·\\ user/后缀\\ ([\\s\\S]+?)$",
"part1=\u00011\u0001 · user/suffix \u00012\u0001"
],
[
"^其余非零持锁明细（第\\ ([\\s\\S]+?)–([\\s\\S]+?)\\ 名，共\\ ([\\s\\S]+?)\\ 项，点击展开）$",
"Remaining non-zero lock holds (rank \u00011\u0001–\u00012\u0001, \u00013\u0001 items, click to expand)"
],
[
"^符合当前筛选\\ ([\\s\\S]+?)\\ 个\\ ·\\ 当前显示\\ ([\\s\\S]+?)\\ 个$",
"Matched \u00011\u0001 · Showing \u00012\u0001"
],
[
"^符合当前筛选\\ ([\\s\\S]+?)\\ 个\\ ·\\ 当前显示\\ ([\\s\\S]+?)\\ 个（可切换宽松档或勾选含插电时段）$",
"Matched \u00011\u0001 · Showing \u00012\u0001 (try Relaxed tier or enable include-charge)"
],
[
"^共\\ ([\\s\\S]+?)\\ 条异常信号([\\s\\S]+?)\\ ·\\ 跳过规则\\ ([\\s\\S]+?)\\ 条。$",
"\u00011\u0001 signal hits\u00012\u0001 · \u00013\u0001 rules skipped."
],
[
"^非零项共\\ ([\\s\\S]+?)\\ 条；0\\ ms\\ 条目\\ ([\\s\\S]+?)\\ 条已收在底部折叠区（不占用主视图，点击展开可查）。$",
"\u00011\u0001 non-zero entries; \u00012\u0001 zero-ms entries are in the collapsed section below (kept out of main views, click to inspect)."
],
[
"^当前日志厂商\\ SOH\\ 提示为\\ ([\\s\\S]+?)，与\\ health\\ 安全状态码口径独立（health=2\\ Good\\ 只表示无过热/过压等硬件安全告警，因此\\ SOH\\ 非\\ 100%\\ 时仍可显示\\ Good）。$",
"Vendor SOH hint in this log is \u00011\u0001, independent of the health safety code (health=2 Good only means no hardware safety alarms like overheat/overvoltage, so Good can coexist with SOH below 100%)."
],
[
"^（警告\\ ([\\s\\S]+?)\\ 条，不可用辅助来源\\ ([\\s\\S]+?)\\ 个；点击展开查看）$",
" (\u00011\u0001 warnings, \u00012\u0001 unavailable auxiliary sources; click to expand)"
],
[
"^Dcpu\\ 样本不足（全文件\\ ([\\s\\S]+?)\\ 个时间桶\\ <\\ 10），已禁用\\ CPU\\ 排序$",
"Insufficient Dcpu samples (\u00011\u0001 time buckets < 10 in file); CPU sorting disabled"
],
[
"^history\\ Bl（窗内\\ ([\\s\\S]+?)\\ 点）$",
"history Bl (\u00011\u0001 points in window)"
],
[
"^…仅展开前\\ 100\\ 条，共\\ ([\\s\\S]+?)\\ 条$",
"…showing first 100 of \u00011\u0001 items"
],
[
"^停止原因索引计数明细表（共\\ ([\\s\\S]+?)\\ 项，点击展开）$",
"Stop-reason index count table (\u00011\u0001 items, click to expand)"
],
[
"^实体标签为系统/UID\\ 名（([\\s\\S]+?)），非包名前缀，未按包名匹配\\ Event\\ Log\\ 组件事件。$",
"Entity label is a system/UID name (\u00011\u0001), not a package prefix; component events were not matched by package in Event Log."
],
[
"^畸形/无法解析\\ UID\\ 行\\ ([\\s\\S]+?)\\ 条已跳过登记（未强行解析）。$",
"\u00011\u0001 malformed/unparseable UID rows skipped and logged (not force-parsed)."
],
[
"^ΣTop应用\\ delta\\ ([\\s\\S]+?)$",
"Σ top app delta \u00011\u0001"
],
[
"^原始状态\\ ([\\s\\S]+?)\\ ·\\ 解析警告\\ ([\\s\\S]+?)\\ 条（见下方）$",
"Raw status \u00011\u0001 · \u00012\u0001 parse warnings (see below)"
],
[
"^时区：([\\s\\S]+?)\\ ·\\ 日志观测窗口：([\\s\\S]+?)\\ ·\\ 本页先列设备与系统固定/状态信息，再列观测概况与耗电相关事实数值；不作异常等级评价。$",
"Timezone: \u00011\u0001 · log observation window: \u00012\u0001 · this page lists fixed/status device info first, then observation and drain facts; no severity grading is made."
],
[
"^能力与字段状态明细表（共\\ ([\\s\\S]+?)\\ 项，点击展开后可按状态筛选）$",
"Capability & field status table (\u00011\u0001 items, click to expand then filter by status)"
],
[
"^([\\s\\S]+?)（自窗内首点归零）\\ ·\\ ([\\s\\S]+?)$",
"\u00011\u0001 (zeroed at first point in window) · \u00012\u0001"
],
[
"^0\\ ms\\ 时长条目（共\\ ([\\s\\S]+?)\\ 条，累计持锁为\\ 0，默认折叠不占用主表）$",
"0 ms duration entries (\u00011\u0001 items, 0 accumulated lock time, collapsed by default)"
],
[
"^主库仑计曲线（([\\s\\S]+?)）\\ ·\\ ([\\s\\S]+?)\\ ([\\s\\S]+?)$",
"Primary coulomb curve (\u00011\u0001) · \u00012\u0001 \u00013\u0001"
],
[
"^序列来源性质明细表（共\\ ([\\s\\S]+?)\\ 条，点击展开后可按\\ nature\\ /\\ 关键词过滤）$",
"Series nature table (\u00011\u0001 series, click to expand then filter by nature / keyword)"
],
[
"^未识别标签（\\?\\?\\?，共\\ ([\\s\\S]+?)\\ 行）$",
"Unrecognized label (???, \u00011\u0001 rows)"
],
[
"^频率编号\\ \\#([\\s\\S]+?)\\ ·\\ 原始\\ ([\\s\\S]+?)\\ kHz$",
"Frequency index #\u00011\u0001 · raw \u00012\u0001 kHz"
],
[
"^([\\s\\S]+?)\\ →\\ ([\\s\\S]+?)（跨度\\ ([\\s\\S]+?)，状态=([\\s\\S]+?)）$",
"\u00011\u0001 → \u00012\u0001 (span \u00013\u0001, state=\u00014\u0001)"
],
[
"^厂商\\ RM\\ 曲线\\ ·\\ ([\\s\\S]+?)$",
"Vendor RM curve · \u00011\u0001"
],
[
"^未定义（health=([\\s\\S]+?)）$",
"Undefined (health=\u00011\u0001)"
],
[
"^（state=([\\s\\S]+?)，原因：([\\s\\S]+?)）。$",
" (state=\u00011\u0001, reason: \u00012\u0001)."
],
[
"^([\\s\\S]+?)\\ —\\ 窗内累计持有\\ ([\\s\\S]+?)$",
"\u00011\u0001 — held for \u00012\u0001 in window"
],
[
"^([\\s\\S]+?)\\ →\\ ([\\s\\S]+?)（跨度\\ ([\\s\\S]+?)，值=([\\s\\S]+?)）$",
"\u00011\u0001 → \u00012\u0001 (span \u00013\u0001, value=\u00014\u0001)"
],
[
"^([\\s\\S]+?)\\ 点\\ ·\\ 中位间隔\\ ([\\s\\S]+?)$",
"\u00011\u0001 points · median interval \u00012\u0001"
],
[
"^([\\s\\S]+?)：观测\\ ([\\s\\S]+?)\\ ·\\ 阈值\\ ([\\s\\S]+?)$",
"\u00011\u0001: observed \u00012\u0001 · threshold \u00013\u0001"
],
[
"^·\\ UID\\ 实体数\\ ([\\s\\S]+?)$",
"· UID entities \u00011\u0001"
],
[
"^未采样空窗：([\\s\\S]+?)\\ →\\ ([\\s\\S]+?)（([\\s\\S]+?)）$",
"Unsampled gap: \u00011\u0001 → \u00012\u0001 (\u00013\u0001)"
],
[
"^本窗不可归因（状态\\ ([\\s\\S]+?)；端点缺\\ pwi\\ uid\\ 数据，显式留空不猜\\ 0）$",
"Not attributable in this window (status \u00011\u0001; endpoint pwi uid data missing, left blank rather than guessed as 0)"
],
[
"^缺口/空窗：([\\s\\S]+?)\\ →\\ ([\\s\\S]+?)（([\\s\\S]+?)\\ ·\\ 未采样，不连线）$",
"Gap: \u00011\u0001 → \u00012\u0001 (\u00013\u0001 · unsampled, line not connected)"
],
[
"^([\\s\\S]+?)（([\\s\\S]+?)，health=([\\s\\S]+?)）—\\ 安全状态码，不是容量健康度\\ SOH$",
"\u00011\u0001 (\u00012\u0001, health=\u00013\u0001) — safety status code, not capacity SOH"
],
[
"^uid\\ 0\\ 关联\\ ([\\s\\S]+?)\\ 条记录（共享 UID\\ 归因白名单口径）$",
"uid 0 linked to \u00011\u0001 records (shared UID attribution whitelist basis)"
],
[
"^严格\\ ([\\s\\S]+?)\\ ·\\ 宽松\\ ([\\s\\S]+?)$",
"Strict \u00011\u0001 · Relaxed \u00012\u0001"
],
[
"^主库仑计剩余电量\\ ([\\s\\S]+?)$",
"Primary coulomb remaining charge \u00011\u0001"
],
[
"^实体：([\\s\\S]+?)\\ ·\\ 指标：([\\s\\S]+?)$",
"Entity: \u00011\u0001 · metric: \u00012\u0001"
],
[
"^左轴：([\\s\\S]+?)\\ ·\\ 右轴：([\\s\\S]+?)$",
"Left: \u00011\u0001 · Right: \u00012\u0001"
],
[
"^已用\\ ([\\s\\S]+?)\\ /\\ 空闲\\ ([\\s\\S]+?)$",
"Used \u00011\u0001 / Free \u00012\u0001"
],
[
"^有效观测：([\\s\\S]+?)\\ →\\ ([\\s\\S]+?)（([\\s\\S]+?)）$",
"Observed: \u00011\u0001 → \u00012\u0001 (\u00013\u0001)"
],
[
"^查看相交快照窗\\ \\#([\\s\\S]+?)\\ mAh$",
"View overlapping snapshot window #\u00011\u0001 mAh"
],
[
"^缺口/空窗：([\\s\\S]+?)\\ →\\ ([\\s\\S]+?)（未采样，不连线）$",
"Gap: \u00011\u0001 → \u00012\u0001 (unsampled, line not connected)"
],
[
"^首次\\ ([\\s\\S]+?)\\ ·\\ 最近\\ ([\\s\\S]+?)$",
"First \u00011\u0001 · latest \u00012\u0001"
],
[
"^([\\s\\S]+?)\\ ·\\ ([\\s\\S]+?)：([\\s\\S]+?)（占比\\ ([\\s\\S]+?)）$",
"\u00011\u0001 · \u00012\u0001: \u00013\u0001 (\u00014\u0001)"
],
[
"^([\\s\\S]+?)\\ —\\ 窗内记录\\ ([\\s\\S]+?)$",
"\u00011\u0001 — \u00012\u0001 recorded in window"
],
[
"^([\\s\\S]+?)\\ 点\\ ·\\ 中位\\ ([\\s\\S]+?)$",
"\u00011\u0001 points · median \u00012\u0001"
],
[
"^本次输入记录了\\ ([\\s\\S]+?)\\ 条解析警告（含\\ packages\\ /\\ uid\\-map\\ /\\ history\\ /\\ Event\\ 等解析诊断，具体条目见「总览摘要」页「解析警告与降级来源」面板）。$",
"\u00011\u0001 parse warnings were recorded for this input (including packages / uid-map / history / Event diagnostics; see 'Parse warnings & degraded sources' on the Summary page)."
],
[
"^系统\\ ([\\s\\S]+?)（uid\\ ([\\s\\S]+?)）$",
"System \u00011\u0001 (uid \u00012\u0001)"
],
[
"^跨度\\ ([\\s\\S]+?)（时间域\\ ([\\s\\S]+?)）$",
"Span \u00011\u0001 (clock domain \u00012\u0001)"
],
[
"^高耗电时段\\ \\#([\\s\\S]+?)（([\\s\\S]+?)）$",
"High-drain window #\u00011\u0001 (\u00012\u0001)"
],
[
"^([\\s\\S]+?)\\ →\\ ([\\s\\S]+?)（跨度\\ ([\\s\\S]+?)）$",
"\u00011\u0001 → \u00012\u0001 (span \u00013\u0001)"
],
[
"^([\\s\\S]+?)（时区\\ ([\\s\\S]+?)）·\\ ([\\s\\S]+?)。下方可切换「全部驻留」与「灭屏驻留」两种口径。$",
"\u00011\u0001 (timezone \u00012\u0001) · \u00013\u0001. Switch between 'Total residency' and 'Screen-off residency' below."
],
[
"^Job\\ ([\\s\\S]+?)\\ ·\\ ([\\s\\S]+?)\\ 次$",
"Job \u00011\u0001 · \u00012\u0001 runs"
],
[
"^停止原因\\ \\#([\\s\\S]+?)：([\\s\\S]+?)\\ 次$",
"Stop reason #\u00011\u0001: \u00011\u0001 times"
],
[
"^全文件\\ ([\\s\\S]+?)\\ 桶（([\\s\\S]+?)）$",
"\u00011\u0001 buckets in file (\u00012\u0001)"
],
[
"^放电时段\\ \\#([\\s\\S]+?)：([\\s\\S]+?)（报告时区）$",
"Discharge window #\u00011\u0001: \u00012\u0001 (report timezone)"
],
[
"^时间：([\\s\\S]+?)（时长\\ ([\\s\\S]+?)）$",
"Time: \u00011\u0001 (duration \u00012\u0001)"
],
[
"^档位\\ ([\\s\\S]+?)\\ 频率\\ ([\\s\\S]+?)\\ MHz$",
"Level \u00011\u0001 frequency \u00011\u0001 MHz"
],
[
"^热等级\\ Lv\\.([\\s\\S]+?)$",
"Thermal level Lv.\u00011\u0001"
],
[
"^统计窗口起止：([\\s\\S]+?)（以上各行共用此统计窗口；各记录\\ time\\ 字段为该窗口起点锚点）。$",
"Statistics window bounds: \u00011\u0001 (all rows above share this window; each record's time field anchors its start)."
],
[
"^亮屏：([\\s\\S]+?)\\ →\\ ([\\s\\S]+?)$",
"Screen on: \u00011\u0001 → \u00012\u0001"
],
[
"^厂商\\ RM（([\\s\\S]+?)）$",
"Vendor RM (\u00011\u0001)"
],
[
"^后台\\ ([\\s\\S]+?)\\ ·\\ ([\\s\\S]+?)\\ 个\\ Job$",
"Background \u00011\u0001 · \u00012\u0001 jobs"
],
[
"^登记原因码：([\\s\\S]+?)$",
"Registered reason code: \u00011\u0001"
],
[
"^端点积分差\\ ([\\s\\S]+?)\\ mAh$",
"Endpoint integral delta \u00011\u0001 mAh"
],
[
"^身份门模式：([\\s\\S]+?)（同\\ start_clock\\ 锚点、同设备或指纹回退已通过门控）$",
"Identity gate mode: \u00011\u0001 (same start_clock anchor, same device or fingerprint fallback verified)"
],
[
"^亮屏时长\\ ([\\s\\S]+?)$",
"Screen-on duration \u00011\u0001"
],
[
"^原始状态\\ ([\\s\\S]+?)\\ ·\\ 无已记录时间线解析警告$",
"Raw status \u00011\u0001 · no recorded timeline parse warnings"
],
[
"^展开全部\\ ([\\s\\S]+?)\\ 段起止时刻$",
"Expand all \u00011\u0001 intervals"
],
[
"^展开其余\\ ([\\s\\S]+?)\\ 个\\ UID$",
"Show remaining \u00011\u0001 UIDs"
],
[
"^快照窗\\ ([\\s\\S]+?)（([\\s\\S]+?)）$",
"Snapshot window \u00011\u0001 (\u00012\u0001)"
],
[
"^曲线\\ =\\ ([\\s\\S]+?)；本窗口未获取\\ S\\ 亮屏状态区间。$",
"Curve = \u00011\u0001; S screen-on state intervals not available for this window."
],
[
"^模型算耗\\ ([\\s\\S]+?)\\ mAh$",
"Model drain \u00011\u0001 mAh"
],
[
"^电流积分（([\\s\\S]+?)，derived）$",
"Current integral (\u00011\u0001, derived)"
],
[
"^第\\ ([\\s\\S]+?)\\ 行：([\\s\\S]+?)$",
"Row \u00011\u0001: \u00012\u0001"
],
[
"^观测质量：([\\s\\S]+?)$",
"Quality: \u00011\u0001"
],
[
"^连接状态：([\\s\\S]+?)$",
"Connection: \u00011\u0001"
],
[
"^([\\s\\S]+?)（右轴\\ ([\\s\\S]+?)）$",
"\u00011\u0001 (right, \u00012\u0001)"
],
[
"^([\\s\\S]+?)（左轴\\ ([\\s\\S]+?)）$",
"\u00011\u0001 (left, \u00012\u0001)"
],
[
"^([\\s\\S]+?)（时区\\ ([\\s\\S]+?)）·\\ wmct\\ uid\\ 恒为\\ 0（系统全局汇总，不分包名）$",
"\u00011\u0001 (timezone \u00012\u0001) · wmct uid is always 0 (system-wide total, no package split)"
],
[
"^([\\s\\S]+?)（索引\\ ([\\s\\S]+?)）$",
"\u00011\u0001 (index \u00011\u0001)"
],
[
"^Σ均率\\ ([\\s\\S]+?)\\ mAh/h$",
"Σ mean rate \u00011\u0001 mAh/h"
],
[
"^上升\\ ([\\s\\S]+?)（([\\s\\S]+?)\\ %/h）$",
"Rose \u00011\u0001 (\u00012\u0001 %/h)"
],
[
"^下降\\ ([\\s\\S]+?)（([\\s\\S]+?)\\ %/h）$",
"Dropped \u00011\u0001 (\u00012\u0001 %/h)"
],
[
"^图注\\ \\#([\\s\\S]+?)$",
"Legend #\u00011\u0001"
],
[
"^强度\\ \\#([\\s\\S]+?)$",
"Intensity #\u00011\u0001"
],
[
"^放电\\ ([\\s\\S]+?)–([\\s\\S]+?)\\ mAh$",
"Discharge \u00011\u0001–\u00012\u0001 mAh"
],
[
"^档位\\ \\#([\\s\\S]+?)$",
"Level #\u00011\u0001"
],
[
"^白名单\\ ([\\s\\S]+?)\\ 次$",
"\u00011\u0001 whitelist times"
],
[
"^端点差\\ ([\\s\\S]+?)\\ mAh（正=掉电、负=净充入）$",
"Endpoint delta \u00011\u0001 mAh (positive = drain, negative = net charge)"
],
[
"^索引\\ \\#([\\s\\S]+?)$",
"Index #\u00011\u0001"
],
[
"^非零共\\ ([\\s\\S]+?)\\ 项$",
"\u00011\u0001 non-zero items"
],
[
"^；另有\\ ([\\s\\S]+?)\\ 段符合当前档位但未进前\\ K（浅色横条，点击也可跳转）$",
"; plus \u00011\u0001 more matching current tier but beyond Top K (light-colored bars, also clickable)"
],
[
"^([\\s\\S]+?)\\ /\\ ([\\s\\S]+?)（后台）$",
"\u00011\u0001 / \u00012\u0001 (background)"
],
[
"^([\\s\\S]+?)\\ 等\\ ([\\s\\S]+?)\\ 包$",
"\u00011\u0001 and \u00012\u0001 packages"
],
[
"^([\\s\\S]+?)（共\\ ([\\s\\S]+?)\\ 项）$",
"\u00011\u0001 (\u00011\u0001 items)"
],
[
"^([\\s\\S]+?)（等\\ ([\\s\\S]+?)\\ 包）$",
"\u00011\u0001 (and \u00012\u0001 packages)"
],
[
"^主锁：([\\s\\S]+?)$",
"Top lock: \u00011\u0001"
],
[
"^偏移\\ ([\\s\\S]+?)$",
"Offset \u00011\u0001"
],
[
"^单位：([\\s\\S]+?)$",
"Unit: \u00011\u0001"
],
[
"^厂商\\ ([\\s\\S]+?)（vendor_reported）$",
"Vendor \u00011\u0001 (vendor_reported)"
],
[
"^原码：([\\s\\S]+?)$",
"Raw code: \u00011\u0001"
],
[
"^另有\\ ([\\s\\S]+?)\\ 个\\ UID\\ 仅有不足\\ 1\\ 秒的瞬时持锁或无窗内非零活动指标，未列入应用活动排名$",
"\u00011\u0001 additional UIDs have only <1 s transient locks or no non-zero activity metrics in window and are omitted from the app activity ranking"
],
[
"^另有\\ ([\\s\\S]+?)\\ 个窗内累计持有不足\\ 1\\ 秒的锁名未列入\\ Top5（不计入排名，避免极短持锁格式化为零分钟的噪声）$",
"\u00011\u0001 additional lock names held <1 s in window are omitted from Top 5 (excluded from ranking to avoid zero-minute formatting noise)"
],
[
"^同为\\ ([\\s\\S]+?)）$",
"both \u00011\u0001)"
],
[
"^唤醒\\ ([\\s\\S]+?)\\ 次$",
"\u00011\u0001 wakeups"
],
[
"^实体：([\\s\\S]+?)$",
"Entity: \u00011\u0001"
],
[
"^已用\\ ([\\s\\S]+?)$",
"Used \u00011\u0001"
],
[
"^时区\\ ([\\s\\S]+?)$",
"Timezone \u00011\u0001"
],
[
"^时区：([\\s\\S]+?)\\ ·\\ 数据来源分面展示，不跨\\ nature\\ 求和。时段内\\ per\\-app\\ mAh\\ 只在多快照差分边界吻合时给精确值；单快照绝不把累计\\ mAh\\ 摊入时段。$",
"Timezone: \u00011\u0001 · sources shown in separate facets, never summed across natures. Exact per-app mAh within a window is given only when multi-snapshot delta boundaries match; a single snapshot's cumulative mAh is never prorated into windows."
],
[
"^时长\\ ([\\s\\S]+?)$",
"Duration \u00011\u0001"
],
[
"^状态\\ ([\\s\\S]+?)$",
"Status \u00011\u0001"
],
[
"^空闲\\ ([\\s\\S]+?)$",
"Idle \u00011\u0001"
],
[
"^窗长\\ ([\\s\\S]+?)$",
"Window \u00011\u0001"
],
[
"^累计\\ ([\\s\\S]+?)\\ 次$",
"\u00011\u0001 times total"
],
[
"^阈值\\ ([\\s\\S]+?)$",
"Threshold \u00011\u0001"
],
[
"^共\\ ([\\s\\S]+?)\\ 次$",
"\u00011\u0001 times"
],
[
"^共\\ ([\\s\\S]+?)\\ 段$",
"\u00011\u0001 segments"
],
[
"^([\\s\\S]+?)（([\\s\\S]+?)\\ 个条目）$",
"\u00011\u0001 (\u00012\u0001 entries)"
],
[
"^([\\s\\S]+?)\\ 个$",
"\u00011\u0001 items"
],
[
"^([\\s\\S]+?)\\ 个硬件主分量相加（自洽校验）$",
"\u00011\u0001 main hardware components summed (self-consistency check)"
],
[
"^([\\s\\S]+?)\\ 条$",
"\u00011\u0001 items"
],
[
"^([\\s\\S]+?)\\ 桶$",
"\u00011\u0001 buckets"
],
[
"^([\\s\\S]+?)\\ 桶可用$",
"\u00011\u0001 buckets available"
],
[
"^([\\s\\S]+?)\\ 桶（不足\\ 10）$",
"\u00011\u0001 buckets (< 10)"
],
[
"^([\\s\\S]+?)\\ 次$",
"\u00011\u0001 times"
],
[
"^([\\s\\S]+?)\\ 次（BatteryCycleCount）$",
"\u00011\u0001 cycles (BatteryCycleCount)"
],
[
"^([\\s\\S]+?)\\ 点（vendor）$",
"\u00011\u0001 points (vendor)"
],
[
"^([\\s\\S]+?)\\ 窗内净充入$",
"\u00011\u0001 window charge"
],
[
"^([\\s\\S]+?)\\ 窗内累计掉电$",
"\u00011\u0001 window drain"
],
[
"^([\\s\\S]+?)\\ 组$",
"\u00011\u0001 groups"
],
[
"^([\\s\\S]+?)\\ 项$",
"\u00011\u0001 items"
],
[
"^([\\s\\S]+?)（vendor_reported\\ 未校准）$",
"\u00011\u0001 (vendor_reported, uncalibrated)"
],
[
"^([\\s\\S]+?)（不混入应用行）$",
"\u00011\u0001 (not mixed into app rows)"
],
[
"^([\\s\\S]+?)（净充入幅度为正显示）$",
"\u00011\u0001 (net charge magnitude shown as positive)"
],
[
"^([\\s\\S]+?)（厂商智能充电上报属性）$",
"\u00011\u0001 (vendor smart-charging reported property)"
],
[
"^([\\s\\S]+?)（放电正/充电负，vendor_reported）$",
"\u00011\u0001 (discharge+ / charge−, vendor_reported)"
],
[
"^([\\s\\S]+?)（类别级）$",
"\u00011\u0001 (category-level)"
],
[
"^([\\s\\S]+?)（系统/内核或共享\\ UID）$",
"\u00011\u0001 (system/kernel or shared UID)"
],
[
"^([\\s\\S]+?)（起点锚点）$",
"\u00011\u0001 (start anchor)"
]
]"###;

pub fn v2_i18n_script_tag() -> Result<String, crate::OutputError> {
    let dict: std::collections::BTreeMap<String, String> =
        serde_json::from_str(DICT_JSON_RAW).expect("embedded i18n dict valid JSON");
    let rules: Vec<(String, String)> =
        serde_json::from_str(RULES_JSON_RAW).expect("embedded i18n rules valid JSON");
    let dict_json = crate::report::json_for_script(&dict)?;
    let rules_json = crate::report::json_for_script(&rules)?;
    assert_eq!(I18N_JS_TEMPLATE.matches("__I18N_DICT_JSON__").count(), 1);
    assert_eq!(I18N_JS_TEMPLATE.matches("__I18N_RULES_JSON__").count(), 1);
    let js = I18N_JS_TEMPLATE
        .replace("__I18N_DICT_JSON__", &dict_json)
        .replace("__I18N_RULES_JSON__", &rules_json);
    Ok(format!("<script>\n{js}\n</script>\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn v2_extra_css_and_i18n_script_are_scoped_and_deterministic() {
        assert!(super::V2_EXTRA_CSS.contains("pv2-dw-seqnum"));
        assert!(super::V2_EXTRA_CSS.contains("pv2-pair-tbl"));
        assert!(super::V2_EXTRA_CSS.contains("pv2-lang-dock"));
        assert!(!super::V2_EXTRA_CSS.contains("#tl-"));
        assert!(!super::V2_EXTRA_CSS.contains("tab-timeline"));
        let a = super::v2_i18n_script_tag().unwrap();
        let b = super::v2_i18n_script_tag().unwrap();
        assert_eq!(a, b, "i18n script bytes must be deterministic");
        assert!(a.starts_with("<script>\n") && a.ends_with("\n</script>\n"));
        assert!(a.contains("window.BhI18n"));
        assert!(a.contains("MutationObserver"));
    }
}
