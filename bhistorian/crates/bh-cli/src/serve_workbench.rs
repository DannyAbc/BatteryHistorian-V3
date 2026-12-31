//! 桌面工作台页面（`GET /app`）：参考 macOS 外壳（侧栏最近分析 + 拖放首页 + 三步进度 + 内嵌报告）
//! 的浏览器版外壳，复用 `serve` 的上传/任务/历史/去重接口，仅依赖本机服务，不引入外部资源。

use super::serve::{html_escape, js_str};

pub(super) fn render(token: &str, version: &str, out_dir: &str, max_upload_mb: u64) -> String {
    WORKBENCH_HTML
        .replace("__BH_TOKEN_JSON__", &js_str(token))
        .replace("__VERSION_JSON__", &js_str(version))
        .replace("__OUT_DIR_JSON__", &js_str(out_dir))
        .replace("__MAX_MB__", &html_escape(&max_upload_mb.to_string()))
}

pub(super) const WORKBENCH_HTML: &str = r###"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>BH-V3</title>
<style>
:root{
  color-scheme: light dark;
  --bg:#ececee; --card-bg:#ffffff; --sidebar-bg:#e3e3e6;
  --text:#1d1d1f; --text-2:#6e6e73; --text-3:#8e8e93;
  --sep:rgba(0,0,0,.12); --border:rgba(0,0,0,.14);
  --accent:#0071e3; --accent-soft:rgba(0,113,227,.12);
  --green:#34c759; --orange:#ff9500; --red:#ff3b30;
  --hover:rgba(0,0,0,.055); --selected:rgba(0,113,227,.16);
  --shadow:0 10px 30px rgba(0,0,0,.16);
  --check-fg:#ffffff;
  --mono:ui-monospace,SFMono-Regular,Consolas,monospace;
}
@media (prefers-color-scheme: dark){
  :root{
    --bg:#1e1e1e; --card-bg:#2c2c2e; --sidebar-bg:#2b2b2d;
    --text:#f5f5f7; --text-2:#a1a1a6; --text-3:#8e8e93;
    --sep:rgba(255,255,255,.14); --border:rgba(255,255,255,.16);
    --accent:#0a84ff; --accent-soft:rgba(10,132,255,.2);
    --green:#30d158; --orange:#ff9f0a; --red:#ff453a;
    --hover:rgba(255,255,255,.07); --selected:rgba(10,132,255,.32);
    --shadow:0 12px 34px rgba(0,0,0,.55);
    --check-fg:#2c2c2e;
  }
}
*{box-sizing:border-box}
html,body{height:100%;margin:0}
body{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI","Microsoft YaHei",system-ui,sans-serif;background:var(--bg);color:var(--text);font-size:13px;line-height:1.45;overflow:hidden}
button{font-family:inherit}
[hidden]{display:none !important}
#app{display:flex;height:100vh}
#app.sidebar-hidden #sidebar{display:none}

#sidebar{width:242px;flex:none;background:var(--sidebar-bg);border-right:1px solid var(--sep);display:flex;flex-direction:column;min-width:0}
.sidebar-top{padding:16px 12px 0}
#new-analysis{width:100%;height:32px;border-radius:8px;border:1px solid var(--border);background:var(--card-bg);color:var(--text);font-size:13px;font-weight:500;cursor:pointer;display:flex;align-items:center;justify-content:center;gap:6px}
#new-analysis:hover{background:var(--hover)}
#new-analysis svg{width:12px;height:12px}
.sidebar-heading{padding:18px 16px 6px;font-size:11.5px;font-weight:600;color:var(--text-2)}
#job-list{flex:1;overflow-y:auto;padding:0 6px 8px}
.job-item{display:flex;align-items:center;gap:8px;padding:8px 8px;border-radius:7px;cursor:pointer;user-select:none}
.job-item:hover{background:var(--hover)}
.job-item.selected{background:var(--selected)}
.job-dot{width:14px;height:14px;flex:none;display:inline-flex;align-items:center;justify-content:center}
.job-text{min-width:0;flex:1}
.job-name{font-size:12.5px;font-weight:500;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.job-sub{font-size:11px;color:var(--text-2);margin-top:3px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.job-more{opacity:0;border:none;background:transparent;color:var(--text-2);cursor:pointer;width:22px;height:22px;border-radius:5px;flex:none;font-size:14px;line-height:1;padding:0}
.job-item:hover .job-more,.job-item.selected .job-more,.job-more:focus-visible{opacity:1}
.job-more:hover{background:var(--hover);color:var(--text)}
#sidebar-empty{padding:24px 10px;text-align:center;font-size:12px;color:var(--text-3)}
.sidebar-footer{display:flex;align-items:center;gap:6px;padding:10px 12px 10px 14px;border-top:1px solid var(--sep);font-size:11px;color:var(--text-2)}
#server-status{flex:1;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
#lang-toggle{border:none;background:transparent;color:var(--text-2);font-size:11px;font-weight:600;cursor:pointer;padding:2px 6px;border-radius:5px;flex:none}
#lang-toggle:hover{background:var(--hover);color:var(--text)}

#content{flex:1;display:flex;flex-direction:column;min-width:0;background:var(--bg)}
#topbar{height:46px;flex:none;display:flex;align-items:center;gap:6px;padding:0 12px;border-bottom:1px solid var(--sep);background:var(--bg)}
.topbar-title{flex:1;min-width:0;display:flex;flex-direction:column;line-height:1.25;padding-left:4px}
#win-title{font-size:13px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
#win-subtitle{font-size:11px;color:var(--text-2);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.tb-btn{width:30px;height:28px;border-radius:6px;border:none;background:transparent;color:var(--text);display:inline-flex;align-items:center;justify-content:center;cursor:pointer;flex:none}
.tb-btn:hover:not(:disabled){background:var(--hover)}
.tb-btn:disabled{opacity:.32;cursor:default}
.tb-btn svg{width:16px;height:16px}
#views{flex:1;position:relative;min-height:0;display:flex}
.view{flex:1;display:flex;flex-direction:column;min-width:0;min-height:0}

#view-home{overflow-y:auto}
.home-scroll{flex:1;display:flex;flex-direction:column;align-items:center;padding:28px 48px 24px}
.home-stack{width:100%;max-width:680px;display:flex;flex-direction:column;gap:14px;margin:auto 0}
.home-title{font-size:28px;font-weight:600;margin:0;letter-spacing:.2px}
.home-sub{font-size:14px;color:var(--text-2);margin:5px 0 0}
.dropzone{height:204px;border-radius:14px;border:1.5px dashed var(--border);background:var(--card-bg);display:flex;flex-direction:column;align-items:center;justify-content:center;gap:9px;text-align:center;transition:background .15s,border-color .15s;padding:12px}
.dropzone.dragover{border-color:var(--accent);background:var(--accent-soft);box-shadow:inset 0 0 0 1px var(--accent)}
.dropzone svg.drop-icon{width:38px;height:38px;color:var(--accent)}
.drop-title{font-size:17px;font-weight:600}
.drop-sub{font-size:12.5px;color:var(--text-2)}
button.btn{border-radius:7px;border:1px solid var(--border);background:var(--card-bg);color:var(--text);font-size:13px;padding:5px 14px;cursor:pointer}
button.btn:hover:not(:disabled){background:var(--hover)}
button.btn:disabled{opacity:.5;cursor:default}
button.btn.large{padding:6px 18px;font-size:13.5px}
button.btn.small{padding:2px 10px;font-size:11.5px;border-radius:6px}
button.btn.primary{background:var(--accent);border-color:transparent;color:#fff;height:36px;min-width:112px;font-size:14px;font-weight:600;padding:0 22px;border-radius:8px}
button.btn.primary:hover:not(:disabled){background:var(--accent);filter:brightness(1.08)}
button.btn.primary:disabled{background:var(--border);color:var(--text-3);filter:none}
button.btn.default{background:var(--accent);border-color:transparent;color:#fff}
button.btn.default:hover:not(:disabled){background:var(--accent);filter:brightness(1.08)}
button.btn.danger{background:var(--red);border-color:transparent;color:#fff}
button.btn.danger:hover:not(:disabled){background:var(--red);filter:brightness(1.08)}
button.btn.link{border:none;background:transparent;color:var(--accent);padding:4px 2px;font-size:12.5px}
.selected-box{display:flex;align-items:center;gap:12px;padding:10px 14px;background:var(--card-bg);border:1px solid var(--border);border-radius:10px}
.selected-box .doc-icon{width:22px;height:22px;color:var(--text-2);flex:none}
.selected-text{flex:1;min-width:0}
.selected-name{font-size:13.5px;font-weight:500;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.selected-size{font-size:11.5px;color:var(--text-2);margin-top:2px}
.options-card{background:var(--card-bg);border:1px solid var(--border);border-radius:12px;padding:16px 18px 14px;display:flex;flex-direction:column;gap:12px}
.opt-row{display:flex;flex-direction:column;gap:4px}
.opt-line{display:flex;align-items:center;gap:8px;font-size:13px;font-weight:500;cursor:pointer}
.opt-line.disabled{color:var(--text-2);cursor:default}
.opt-line input[type=checkbox]{width:14px;height:14px;accent-color:var(--accent);margin:0}
.badge{font-size:10.5px;font-weight:600;color:var(--accent);background:var(--accent-soft);border-radius:5px;padding:2px 7px;white-space:nowrap}
.opt-hint{font-size:11.5px;color:var(--text-2);margin-left:22px;line-height:1.45}
.options-card .sep{height:1px;background:var(--sep)}
.home-actions{display:flex;align-items:center;gap:14px;min-height:36px}
.home-error{font-size:12.5px;color:var(--red);flex:1;line-height:1.4;word-break:break-word}
.privacy{font-size:11.5px;color:var(--text-3)}

#view-progress{overflow-y:auto}
.progress-wrap{flex:1;display:flex;flex-direction:column;align-items:center;justify-content:center;padding:32px 50px}
.progress-stack{width:100%;max-width:620px;display:flex;flex-direction:column;gap:16px}
.progress-status{font-size:12.5px;font-weight:600;color:var(--accent)}
.progress-status.fail{color:var(--red)}
.progress-status.done{color:var(--green)}
.progress-title{font-size:24px;font-weight:600;line-height:1.25;word-break:break-word}
.progress-card{position:relative;background:var(--card-bg);border:1px solid var(--border);border-radius:14px;padding:24px;display:flex;flex-direction:column;gap:16px}
.spinner{width:18px;height:18px;border:2px solid var(--accent-soft);border-top-color:var(--accent);border-radius:50%;animation:spin .9s linear infinite;display:inline-block;flex:none}
#progress-spinner{position:absolute;top:20px;right:22px}
@keyframes spin{to{transform:rotate(360deg)}}
.steps{display:flex;gap:16px;flex-wrap:wrap}
.step{display:flex;align-items:center;gap:8px;font-size:13px;font-weight:500;color:var(--text-2)}
.step svg{width:18px;height:18px;flex:none;color:var(--text-3)}
.step.active{color:var(--text)}
.step.active svg{color:var(--accent)}
.step.done{color:var(--text)}
.step.done svg{color:var(--green)}
.step.failed{color:var(--text)}
.step.failed svg{color:var(--red)}
.progress-elapsed{font-size:12.5px;color:var(--text-2)}
.progress-detail{font-size:13px;line-height:1.5;min-height:1.2em}
.progress-detail.fail{color:var(--red);word-break:break-word}
.progress-hint{font-size:11.5px;color:var(--text-2)}
.progress-buttons{display:flex;align-items:center;gap:10px;flex-wrap:wrap}
.progress-details{margin:0;background:var(--card-bg);border:1px solid var(--border);border-radius:8px;padding:10px;max-height:150px;overflow:auto;font-family:var(--mono);font-size:11.5px;white-space:pre-wrap;word-break:break-all}

#view-report{position:relative}
#report-frame{position:absolute;inset:0;width:100%;height:100%;border:0;background:#fff}
.report-loading{position:absolute;inset:0;display:flex;align-items:center;justify-content:center;gap:10px;background:var(--bg);font-size:14px;color:var(--text-2)}

#toast{position:fixed;left:50%;bottom:22px;transform:translateX(-50%);background:rgba(40,40,42,.92);color:#fff;font-size:12.5px;font-weight:500;border-radius:8px;padding:8px 16px;opacity:0;pointer-events:none;transition:opacity .25s;z-index:60;white-space:nowrap}
#toast.show{opacity:1}

#modal-backdrop{position:fixed;inset:0;background:rgba(0,0,0,.3);display:flex;align-items:center;justify-content:center;z-index:50}
.modal{width:min(430px,calc(100vw - 48px));background:var(--card-bg);border:1px solid var(--border);border-radius:12px;box-shadow:var(--shadow);padding:20px 20px 16px;display:flex;flex-direction:column;gap:10px}
.modal h2{margin:0;font-size:15px;font-weight:600}
.modal p{margin:0;font-size:12.5px;line-height:1.6;color:var(--text-2);white-space:pre-line;word-break:break-word}
.modal-actions{display:flex;justify-content:flex-end;gap:8px;margin-top:8px;flex-wrap:wrap}

#ctx-menu{position:fixed;z-index:55;background:var(--card-bg);border:1px solid var(--border);border-radius:8px;box-shadow:var(--shadow);padding:4px;min-width:172px;display:flex;flex-direction:column}
.ctx-item{border:none;background:transparent;color:var(--text);font-size:12.5px;text-align:left;padding:6px 10px;border-radius:5px;cursor:pointer;white-space:nowrap}
.ctx-item:hover:not(:disabled){background:var(--accent);color:#fff}
.ctx-item:disabled{color:var(--text-3);cursor:default}
.ctx-sep{height:1px;background:var(--sep);margin:4px 4px}
</style>
</head>
<body>
<div id="app">
  <aside id="sidebar">
    <div class="sidebar-top">
      <button id="new-analysis" type="button">
        <svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M6 1.5v9M1.5 6h9"/></svg>
        <span data-i18n="newAnalysis">新建分析</span>
      </button>
    </div>
    <div class="sidebar-heading" data-i18n="recentReports">最近分析</div>
    <div id="job-list"></div>
    <div id="sidebar-empty" data-i18n="emptyHistory">暂无分析记录</div>
    <div class="sidebar-footer">
      <span class="job-dot" id="server-dot" style="color:var(--orange)"><svg viewBox="0 0 14 14" width="12" height="12"><circle cx="7" cy="7" r="4" fill="currentColor"/></svg></span>
      <span id="server-status"></span>
      <button id="lang-toggle" type="button"></button>
    </div>
  </aside>
  <main id="content">
    <header id="topbar">
      <button class="tb-btn" id="tb-sidebar" type="button">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M9 4v16"/></svg>
      </button>
      <div class="topbar-title"><span id="win-title">BH-V3</span><span id="win-subtitle"></span></div>
      <button class="tb-btn" id="tb-home" type="button">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M3 11l9-7 9 7"/><path d="M5 10v10h14V10"/></svg>
      </button>
      <button class="tb-btn" id="tb-open" type="button">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a2 2 0 012-2h4l2 2h8a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2z"/><path d="M12 11v6M9 14h6"/></svg>
      </button>
      <button class="tb-btn" id="tb-export" type="button">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M12 15V4"/><path d="M8 8l4-4 4 4"/><path d="M4 14v4a2 2 0 002 2h12a2 2 0 002-2v-4"/></svg>
      </button>
      <button class="tb-btn" id="tb-browser" type="button">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6"/><path d="M20 4l-9 9"/><path d="M18 14v4a2 2 0 01-2 2H6a2 2 0 01-2-2V8a2 2 0 012-2h4"/></svg>
      </button>
    </header>
    <div id="views">
      <section id="view-home" class="view">
        <div class="home-scroll">
          <div class="home-stack">
            <div>
              <h1 class="home-title">BH-V3</h1>
              <p class="home-sub" data-i18n="appSubtitle"></p>
            </div>
            <div class="dropzone" id="dropzone">
              <svg class="drop-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 16V4m0 0l-4.5 4.5M12 4l4.5 4.5"/><path d="M4 15v3.5A1.5 1.5 0 005.5 20h13a1.5 1.5 0 001.5-1.5V15"/></svg>
              <div class="drop-title" data-i18n="dropTitle"></div>
              <div class="drop-sub" data-i18n="dropSubtitle"></div>
              <button type="button" class="btn large" id="pick-main" data-i18n="pickFile"></button>
            </div>
            <div class="selected-box" id="selected-box" hidden>
              <svg class="doc-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"><path d="M7 3h7l4 4v14H7z"/><path d="M14 3v4h4"/></svg>
              <div class="selected-text"><div class="selected-name" id="selected-name"></div><div class="selected-size" id="selected-size"></div></div>
              <button type="button" class="btn small" id="btn-change" data-i18n="change"></button>
              <button type="button" class="btn small" id="btn-remove" data-i18n="remove"></button>
            </div>
            <div class="options-card">
              <div class="opt-row">
                <label class="opt-line" for="vendor-input"><input type="checkbox" id="vendor-input" checked><span data-i18n="vendorToggle"></span></label>
                <div class="opt-hint" data-i18n="vendorHint"></div>
              </div>
              <div class="sep"></div>
              <div class="opt-row">
                <div class="opt-line disabled"><input type="checkbox" id="trace-input" disabled><span data-i18n="traceToggle"></span><span class="badge" data-i18n="upcomingBadge"></span></div>
                <div class="opt-hint" data-i18n="traceUpcomingHint"></div>
              </div>
            </div>
            <div class="home-actions">
              <button type="button" class="btn primary" id="start-btn" disabled data-i18n="startAnalysis"></button>
              <div class="home-error" id="home-error" hidden></div>
            </div>
            <div class="privacy" data-i18n="privacyNote"></div>
          </div>
        </div>
      </section>
      <section id="view-progress" class="view" hidden>
        <div class="progress-wrap">
          <div class="progress-stack">
            <div class="progress-status" id="progress-status"></div>
            <div class="progress-title" id="progress-title"></div>
            <div class="progress-card">
              <span class="spinner" id="progress-spinner"></span>
              <div class="steps" id="progress-steps">
                <div class="step"><svg viewBox="0 0 24 24"></svg><span data-i18n="stagePrepare"></span></div>
                <div class="step"><svg viewBox="0 0 24 24"></svg><span data-i18n="stageParse"></span></div>
                <div class="step"><svg viewBox="0 0 24 24"></svg><span data-i18n="stageExport"></span></div>
              </div>
              <div class="progress-elapsed" id="progress-elapsed"></div>
              <div class="progress-detail" id="progress-detail"></div>
              <div class="progress-hint" data-i18n="backgroundHint"></div>
              <div class="progress-buttons">
                <button type="button" class="btn default" id="progress-retry" data-i18n="retryAnalysis" hidden></button>
                <button type="button" class="btn" id="progress-back" data-i18n="backToHome"></button>
                <button type="button" class="btn link" id="progress-details-btn" data-i18n="viewDetails" hidden></button>
              </div>
            </div>
            <pre class="progress-details" id="progress-details" hidden></pre>
          </div>
        </div>
      </section>
      <section id="view-report" class="view" hidden>
        <iframe id="report-frame" title="Report"></iframe>
        <div class="report-loading" id="report-loading"><span class="spinner"></span><span data-i18n="loadingReport"></span></div>
      </section>
    </div>
  </main>
</div>
<input type="file" id="file-input" accept=".zip,.txt" hidden>
<div id="modal-backdrop" hidden>
  <div class="modal" role="dialog" aria-modal="true">
    <h2 id="modal-title"></h2>
    <p id="modal-body"></p>
    <div class="modal-actions" id="modal-actions"></div>
  </div>
</div>
<div id="ctx-menu" hidden></div>
<div id="toast"></div>
<script>
const BH_TOKEN = __BH_TOKEN_JSON__;
const VERSION = __VERSION_JSON__;
const OUT_DIR = __OUT_DIR_JSON__;
const MAX_MB = __MAX_MB__;
const MAX_BYTES = MAX_MB * 1024 * 1024;
const $ = (id) => document.getElementById(id);

const I18N = {
  zh: {
    appName: "BH-V3",
    appSubtitle: "Android Bugreport 耗电与后台分析",
    newAnalysis: "新建分析",
    recentReports: "最近分析",
    emptyHistory: "暂无分析记录",
    serverStarting: "正在启动本地服务…",
    serverReady: "本地服务已就绪",
    serverStopped: "本地服务已断开",
    exportMenu: "导出报告…",
    browserMenu: "在浏览器中打开",
    toggleSidebarMenu: "显示/隐藏侧栏",
    openMenu: "打开 Bugreport…",
    dropTitle: "拖入 bugreport 文件",
    dropSubtitle: "支持 .zip 或 .txt，仅在本机处理",
    pickFile: "选择文件…",
    change: "更换",
    remove: "移除",
    vendorToggle: "附带厂商电源数据",
    vendorHint: "自动识别支持的私有日志，识别失败不影响主报告",
    traceToggle: "附加 Kernel Trace",
    upcomingBadge: "后续支持",
    traceUpcomingHint: "后续将支持：选择 Trace 文件和设备代号后附加；当前暂不开放",
    startAnalysis: "开始分析",
    checkingDuplicate: "检查已有报告…",
    privacyNote: "本机离线分析 · 支持 Android 12–16（兼容部分早期日志）",
    errorSelectZipTxt: "请选择 .zip 或 .txt 格式的 bugreport 文件",
    errorFileUnreadable: "无法读取该文件，请检查文件权限",
    errorFileTooLarge: "文件超过 " + MAX_MB + " MB 大小上限",
    errorUploadNetwork: "上传失败，请检查本地服务是否在运行",
    duplicateTitle: "该日志已有分析报告",
    duplicateBody: "发现内容相同的已完成报告。可以直接打开已有报告，或重新生成一份。\n删除已有报告后，再次分析将不再提示。",
    duplicateOpenExisting: "打开已有报告",
    duplicateReanalyze: "仍然重新分析",
    uploadingMain: "正在上传日志文件…",
    creatingJob: "正在创建分析任务…",
    stagePrepare: "准备数据",
    stageParse: "解析日志",
    stageExport: "生成报告",
    stageDetailQueued: "任务已创建，即将开始",
    stageDetailVendor: "正在识别并转换厂商扩展电源数据",
    stageDetailAnalyze: "正在解析电池状态与后台行为日志",
    stageDetailExport: "正在生成离线可视化报告",
    statusRunning: "正在分析",
    statusDone: "已完成",
    statusFailed: "分析失败",
    preparingTask: "正在准备分析",
    elapsedPrefix: "已用",
    backgroundHint: "可切换到侧栏查看其他报告，当前任务会在后台继续",
    viewDetails: "查看详情",
    loadingReport: "正在加载报告…",
    retryAnalysis: "重新分析",
    backToHome: "返回新建分析",
    deleteTitle: "删除这份报告副本？",
    deleteBody: "只删除本机生成的报告和缓存，不会删除原始 bugreport 文件。",
    deleteConfirm: "删除",
    deleteRunningError: "正在运行或排队的任务不能删除",
    deleteFailed: "删除失败",
    exportSuccess: "报告已导出",
    contextOpenReport: "打开",
    deleteItem: "删除…",
    serviceLostTitle: "本地服务连接已中断",
    serviceLostBody: "本地服务已停止或断开。可以重新载入页面恢复连接，已生成的报告文件不会丢失。",
    reload: "重新载入",
    ok: "好",
    cancel: "取消",
    recordsUnit: "条记录",
    langToggle: "EN"
  },
  en: {
    appName: "BH-V3",
    appSubtitle: "Android Bugreport Power & Background Analyzer",
    newAnalysis: "New Analysis",
    recentReports: "Recent",
    emptyHistory: "No reports yet",
    serverStarting: "Starting local service…",
    serverReady: "Local service ready",
    serverStopped: "Local service disconnected",
    exportMenu: "Export Report…",
    browserMenu: "Open in Browser",
    toggleSidebarMenu: "Toggle Sidebar",
    openMenu: "Open Bugreport…",
    dropTitle: "Drop a bugreport file",
    dropSubtitle: "Supports .zip or .txt. Processed locally only.",
    pickFile: "Choose File…",
    change: "Change",
    remove: "Remove",
    vendorToggle: "Include vendor power data",
    vendorHint: "Automatically detects supported private logs; failures do not affect the main report",
    traceToggle: "Attach Kernel Trace",
    upcomingBadge: "Coming soon",
    traceUpcomingHint: "Planned: attach a Trace file and device codename when enabled. Currently unavailable.",
    startAnalysis: "Analyze",
    checkingDuplicate: "Checking existing reports…",
    privacyNote: "Offline on-device analysis · Built for Android 12–16 (with legacy checkin support)",
    errorSelectZipTxt: "Please choose a bugreport file in .zip or .txt format",
    errorFileUnreadable: "Cannot read this file. Please check its permissions.",
    errorFileTooLarge: "File exceeds the " + MAX_MB + " MB size limit",
    errorUploadNetwork: "Upload failed. Check that the local service is running.",
    duplicateTitle: "This log has already been analyzed",
    duplicateBody: "An identical completed report was found. You can open it directly or generate a new report.\nDeleting the existing report removes this prompt.",
    duplicateOpenExisting: "Open Existing Report",
    duplicateReanalyze: "Analyze Again",
    uploadingMain: "Uploading bugreport…",
    creatingJob: "Creating analysis job…",
    stagePrepare: "Prepare",
    stageParse: "Parse",
    stageExport: "Export",
    stageDetailQueued: "Job created, starting shortly",
    stageDetailVendor: "Detecting and converting vendor power data",
    stageDetailAnalyze: "Parsing battery and background activity logs",
    stageDetailExport: "Generating self-contained HTML report",
    statusRunning: "Analyzing",
    statusDone: "Completed",
    statusFailed: "Failed",
    preparingTask: "Preparing analysis",
    elapsedPrefix: "Elapsed",
    backgroundHint: "You can switch to other reports in the sidebar while this job continues",
    viewDetails: "Details",
    loadingReport: "Loading report…",
    retryAnalysis: "Analyze Again",
    backToHome: "New Analysis",
    deleteTitle: "Delete this report copy?",
    deleteBody: "Only generated reports and cached data are removed. Your original bugreport file is untouched.",
    deleteConfirm: "Delete",
    deleteRunningError: "A running or queued analysis cannot be deleted",
    deleteFailed: "Delete failed",
    exportSuccess: "Report exported",
    contextOpenReport: "Open",
    deleteItem: "Delete…",
    serviceLostTitle: "Local service disconnected",
    serviceLostBody: "The local service stopped or disconnected. Reload the page to reconnect; previously generated reports are still saved on disk.",
    reload: "Reload",
    ok: "OK",
    cancel: "Cancel",
    recordsUnit: "records",
    langToggle: "中文"
  }
};

function initialLang() {
  try {
    const saved = localStorage.getItem("bh-lang");
    if (saved === "zh" || saved === "en") return saved;
  } catch (_) {}
  return (navigator.language || "zh").toLowerCase().startsWith("zh") ? "zh" : "en";
}
let lang = initialLang();
function t(key) {
  const v = (I18N[lang] && I18N[lang][key] != null) ? I18N[lang][key] : I18N.zh[key];
  return v != null ? v : key;
}
function esc(s) {
  return String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}
function withToken(url, extra) {
  if (!url) return "#";
  const sep = url.includes("?") ? "&" : "?";
  return url + sep + "t=" + encodeURIComponent(BH_TOKEN) + (extra ? "&" + extra : "");
}
function fmtSize(n) {
  if (n >= 1073741824) return (n / 1073741824).toFixed(2) + " GiB";
  if (n >= 1048576) return (n / 1048576).toFixed(1) + " MiB";
  if (n >= 1024) return (n / 1024).toFixed(1) + " KiB";
  return n + " B";
}
function pad2(n) { return (n < 10 ? "0" : "") + n; }
function fmtDate(ms) {
  const d = new Date(ms || 0);
  return pad2(d.getMonth() + 1) + "-" + pad2(d.getDate()) + " " + pad2(d.getHours()) + ":" + pad2(d.getMinutes());
}
function fmtElapsed(ms) {
  const s = Math.max(0, Math.floor((ms || 0) / 1000));
  return pad2(Math.floor(s / 60)) + ":" + pad2(s % 60);
}

let items = [];
let selectedJobId = null;
let view = "home";
let currentJobId = null;
let currentFilename = "";
let pendingFilename = "";
let selectedFile = null;
let checkingDuplicate = false;
let prepSeq = 0;
let progressView = null;
let retryAction = null;
let reportLoadedJobId = null;
let pollInFlight = false;
let serverState = "starting";
let serviceLostShown = false;
let homeErrorKey = null;
let toastTimer = null;

const STEP_ICONS = {
  pending: '<circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="1.6"/>',
  active: '<circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-dasharray="3 3.5"/>',
  done: '<circle cx="12" cy="12" r="9" fill="currentColor"/><path d="M8 12.6l2.8 2.8 5.2-6" fill="none" stroke="var(--check-fg)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
  failed: '<circle cx="12" cy="12" r="9" fill="currentColor"/><path d="M8.5 8.5l7 7M15.5 8.5l-7 7" fill="none" stroke="var(--check-fg)" stroke-width="2" stroke-linecap="round"/>'
};

function stageIndex(stage) {
  if (stage === "analyze") return 1;
  if (stage === "export") return 2;
  if (stage === "done") return 3;
  return 0;
}
function stageShort(stage) {
  if (stage === "analyze") return t("stageParse");
  if (stage === "export") return t("stageExport");
  if (stage === "vendor") return t("stagePrepare");
  return t("statusRunning");
}
function friendlyStage(stage) {
  if (stage === "vendor") return t("stageDetailVendor");
  if (stage === "analyze") return t("stageDetailAnalyze");
  if (stage === "export") return t("stageDetailExport");
  return t("stageDetailQueued");
}

function showToast(message) {
  const el = $("toast");
  el.textContent = message;
  el.classList.add("show");
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove("show"), 3200);
}

function showModal(title, body, buttons) {
  $("modal-title").textContent = title;
  $("modal-body").textContent = body;
  const box = $("modal-actions");
  box.innerHTML = "";
  buttons.forEach((b) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "btn " + (b.cls || "");
    btn.textContent = b.label;
    btn.addEventListener("click", () => {
      hideModal();
      if (b.onClick) b.onClick();
    });
    box.appendChild(btn);
  });
  $("modal-backdrop").hidden = false;
}
function hideModal() { $("modal-backdrop").hidden = true; }

function setView(name) {
  view = name;
  $("view-home").hidden = name !== "home";
  $("view-progress").hidden = name !== "preparing" && name !== "job";
  $("view-report").hidden = name !== "report";
  paintChrome();
  updateTopbar();
  renderSidebar();
}

function paintChrome() {
  let title = t("appName");
  let sub = t("appSubtitle");
  if (view === "report" && currentJobId) {
    title = currentFilename || t("appName");
    sub = "BH-V3 · " + currentJobId;
  } else if (view === "job" && currentJobId) {
    const it = items.find((x) => x.job_id === currentJobId);
    title = currentFilename || t("appName");
    sub = (it && it.status === "running") ? t("statusRunning") : t("statusFailed");
  } else if (view === "preparing" && progressView) {
    title = progressView.filename;
    sub = t("preparingTask");
  }
  $("win-title").textContent = title;
  $("win-subtitle").textContent = sub;
  document.title = title;
}

function updateTopbar() {
  $("tb-sidebar").title = t("toggleSidebarMenu");
  $("tb-home").title = t("newAnalysis");
  $("tb-open").title = t("openMenu");
  $("tb-export").title = t("exportMenu");
  $("tb-browser").title = t("browserMenu");
  $("tb-export").disabled = !(view === "report" && currentJobId);
  $("tb-browser").disabled = !(currentJobId && (view === "report" || view === "job"));
}

function paintServerState() {
  const dot = $("server-dot");
  const label = $("server-status");
  if (serverState === "ready") { dot.style.color = "var(--green)"; label.textContent = t("serverReady"); }
  else if (serverState === "offline") { dot.style.color = "var(--red)"; label.textContent = t("serverStopped"); }
  else { dot.style.color = "var(--orange)"; label.textContent = t("serverStarting"); }
}
function setServerState(next) {
  if (next === serverState) return;
  const prev = serverState;
  serverState = next;
  paintServerState();
  if (next === "ready") { serviceLostShown = false; }
  if (next === "offline" && prev === "ready" && !serviceLostShown) {
    serviceLostShown = true;
    showModal(t("serviceLostTitle"), t("serviceLostBody"), [{ label: t("reload"), cls: "default", onClick: () => location.reload() }]);
  }
}

let sidebarSig = "";
function renderSidebar() {
  const list = $("job-list");
  const html = items.map((it) => {
    const running = it.status === "running";
    const done = it.status === "done";
    const color = running ? "var(--accent)" : (done ? "var(--green)" : "var(--red)");
    let sub;
    if (running) sub = t("statusRunning") + " · " + stageShort(it.stage);
    else if (done) sub = fmtDate(it.date_ms) + " · " + (it.record_count || 0) + " " + t("recordsUnit");
    else sub = t("statusFailed");
    const sel = it.job_id === selectedJobId ? " selected" : "";
    return '<div class="job-item' + sel + '" data-id="' + esc(it.job_id) + '" title="' + esc((it.filename || "") + "\n" + it.job_id) + '">' +
      '<span class="job-dot" style="color:' + color + '"><svg viewBox="0 0 14 14" width="14" height="14"><circle cx="7" cy="7" r="4" fill="currentColor"/></svg></span>' +
      '<div class="job-text"><div class="job-name">' + esc(it.filename || it.job_id) + '</div><div class="job-sub">' + esc(sub) + '</div></div>' +
      '<button class="job-more" type="button" data-more="' + esc(it.job_id) + '" title="…">⋯</button>' +
      '</div>';
  }).join("");
  const sig = (selectedJobId || "") + "|" + html;
  if (sig === sidebarSig) return;
  sidebarSig = sig;
  $("sidebar-empty").hidden = items.length > 0;
  list.innerHTML = html;
}

function paintHomeError() {
  const e = $("home-error");
  const msg = homeErrorKey ? t(homeErrorKey) : "";
  e.textContent = msg;
  e.hidden = !msg;
}
function setHomeError(key) {
  homeErrorKey = key || null;
  paintHomeError();
}
function paintHomeSelection() {
  const box = $("selected-box");
  if (selectedFile) {
    box.hidden = false;
    $("selected-name").textContent = selectedFile.name;
    $("selected-size").textContent = fmtSize(selectedFile.size);
  } else {
    box.hidden = true;
  }
  const btn = $("start-btn");
  btn.disabled = !selectedFile || checkingDuplicate;
  btn.textContent = checkingDuplicate ? t("checkingDuplicate") : t("startAnalysis");
}

function paintSteps(mode) {
  document.querySelectorAll("#progress-steps .step").forEach((el, i) => {
    let state;
    if (mode === "failed") state = "failed";
    else if (mode === 3) state = "done";
    else if (i < mode) state = "done";
    else if (i === mode) state = "active";
    else state = "pending";
    el.className = "step " + state;
    el.querySelector("svg").innerHTML = STEP_ICONS[state];
  });
}

function paintProgress() {
  const p = progressView;
  if (!p) return;
  $("progress-status").textContent = p.kind === "preparing" ? t("preparingTask") : (p.kind === "running" ? t("statusRunning") : t("statusFailed"));
  $("progress-status").className = "progress-status" + (p.kind === "failed" ? " fail" : "");
  $("progress-title").textContent = p.filename || "";
  const detail = p.kind === "running" ? friendlyStage(p.stage) : (p.detail || "");
  $("progress-detail").textContent = detail;
  $("progress-detail").className = "progress-detail" + (p.kind === "failed" ? " fail" : "");
  const elapsed = p.baseElapsed + ((p.kind === "preparing" || p.kind === "running") ? (Date.now() - p.stamp) : 0);
  $("progress-elapsed").textContent = t("elapsedPrefix") + " " + fmtElapsed(elapsed);
  $("progress-spinner").hidden = !(p.kind === "preparing" || p.kind === "running");
  $("progress-retry").hidden = p.kind !== "failed";
  $("progress-details-btn").hidden = !(p.kind === "failed" && !!p.detailsText);
  $("progress-details").hidden = !(p.kind === "failed" && p.detailsExpanded && !!p.detailsText);
  $("progress-details").textContent = p.detailsText || "";
  paintSteps(p.kind === "failed" ? "failed" : p.stepIndex);
}

function showHome() {
  currentJobId = null;
  currentFilename = "";
  selectedJobId = null;
  progressView = null;
  retryAction = null;
  setView("home");
  paintHomeSelection();
}

function showPreparing(filename, message, onRetry) {
  prepSeq++;
  selectedJobId = null;
  currentJobId = null;
  progressView = {
    kind: "preparing", filename: filename, detail: message, stage: "",
    detailsText: "", detailsExpanded: false, stepIndex: -1, baseElapsed: 0, stamp: Date.now()
  };
  retryAction = onRetry || null;
  if (view !== "preparing") setView("preparing");
  else { paintChrome(); paintProgress(); }
  renderSidebar();
}
function updatePreparingMessage(message) {
  if (!progressView || progressView.kind !== "preparing") return;
  progressView.detail = message;
  paintProgress();
}
function showPreparingFailure(filename, message, onRetry) {
  prepSeq++;
  progressView = {
    kind: "failed", filename: filename, detail: message, stage: "",
    detailsText: "", detailsExpanded: false, stepIndex: -1, baseElapsed: 0, stamp: Date.now()
  };
  retryAction = onRetry || null;
  checkingDuplicate = false;
  if (view !== "preparing") setView("preparing");
  paintChrome();
  paintProgress();
  paintHomeSelection();
}

function paintJobProgress(item) {
  if (item.status === "running") {
    progressView = {
      kind: "running", filename: item.filename || currentFilename, detail: "", stage: item.stage || "",
      detailsText: "", detailsExpanded: false, stepIndex: stageIndex(item.stage),
      baseElapsed: item.elapsed_ms || 0, stamp: Date.now()
    };
    retryAction = null;
  } else {
    progressView = {
      kind: "failed", filename: item.filename || currentFilename, detail: item.error || t("statusFailed"), stage: "",
      detailsText: item.detail || "", detailsExpanded: false, stepIndex: -1,
      baseElapsed: item.elapsed_ms || 0, stamp: Date.now()
    };
    retryAction = () => retryJob(item);
  }
  paintChrome();
  paintProgress();
}

function showJob(item) {
  if (item.status === "done" && item.report_url) {
    showReport(item);
    return;
  }
  currentJobId = item.job_id;
  currentFilename = item.filename || item.job_id;
  selectedJobId = item.job_id;
  setView("job");
  paintJobProgress(item);
}

function showReport(item) {
  currentJobId = item.job_id;
  currentFilename = item.filename || item.job_id;
  selectedJobId = item.job_id;
  loadReportFrame(item.job_id, item.report_url);
  setView("report");
}

function loadReportFrame(jobId, reportPath) {
  const frame = $("report-frame");
  const loading = $("report-loading");
  if (reportLoadedJobId === jobId) {
    loading.hidden = true;
    return;
  }
  reportLoadedJobId = jobId;
  loading.hidden = false;
  frame.onload = () => { loading.hidden = true; };
  frame.src = withToken(reportPath || ("/cases/" + encodeURIComponent(jobId) + "/report.html"));
}

function postPollState() {
  if (view === "job" && currentJobId) {
    const it = items.find((x) => x.job_id === currentJobId);
    if (!it) return;
    currentFilename = it.filename || currentFilename;
    if (it.status === "done" && it.report_url) {
      showReport(it);
    } else if (it.status === "running" || it.status === "error" || it.status === "failed") {
      paintJobProgress(it);
    }
  }
}

async function pollHistory() {
  if (pollInFlight) return;
  pollInFlight = true;
  try {
    const res = await fetch("/api/history", { headers: { "X-BH-Token": BH_TOKEN }, cache: "no-store" });
    if (!res.ok) throw new Error("HTTP " + res.status);
    const data = await res.json();
    items = data.jobs || [];
    setServerState("ready");
    renderSidebar();
    postPollState();
  } catch (_) {
    setServerState("offline");
  } finally {
    pollInFlight = false;
  }
}

function acceptFile(file) {
  setHomeError(null);
  if (!file) return;
  const name = (file.name || "").toLowerCase();
  if (!(name.endsWith(".zip") || name.endsWith(".txt"))) {
    setHomeError("errorSelectZipTxt");
    return;
  }
  if (file.size === 0) {
    setHomeError("errorFileUnreadable");
    return;
  }
  if (file.size > MAX_BYTES) {
    setHomeError("errorFileTooLarge");
    return;
  }
  selectedFile = file;
  paintHomeSelection();
}

function uploadFile(file, onProgress) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/api/uploads?name=" + encodeURIComponent(file.name));
    xhr.setRequestHeader("X-BH-Token", BH_TOKEN);
    xhr.setRequestHeader("Content-Type", "application/octet-stream");
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && e.total > 0) onProgress(e.loaded / e.total);
    };
    xhr.onload = () => {
      let data = {};
      try { data = JSON.parse(xhr.responseText); } catch (_) {}
      if (xhr.status >= 200 && xhr.status < 300 && data.upload_id) resolve(data);
      else reject(new Error(data.error || ("HTTP " + xhr.status)));
    };
    xhr.onerror = () => reject(new Error(t("errorUploadNetwork")));
    xhr.send(file);
  });
}

async function fetchDuplicates(sha) {
  try {
    const res = await fetch("/api/duplicates?sha256=" + encodeURIComponent(sha), {
      headers: { "X-BH-Token": BH_TOKEN }, cache: "no-store"
    });
    if (!res.ok) return [];
    const data = await res.json();
    return data.matches || [];
  } catch (_) {
    return [];
  }
}

function deleteUpload(uploadId) {
  if (!uploadId) return Promise.resolve();
  return fetch("/api/uploads/" + encodeURIComponent(uploadId), {
    method: "DELETE", headers: { "X-BH-Token": BH_TOKEN }
  }).catch(() => {});
}

async function createJobFromUpload(uploadId) {
  updatePreparingMessage(t("creatingJob"));
  const res = await fetch("/api/jobs", {
    method: "POST",
    headers: { "X-BH-Token": BH_TOKEN, "Content-Type": "application/json" },
    body: JSON.stringify({ main_upload: uploadId, vendor: $("vendor-input").checked })
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok || !data.job_id) throw new Error(data.error || ("HTTP " + res.status));
  checkingDuplicate = false;
  const jobId = data.job_id;
  currentJobId = jobId;
  currentFilename = pendingFilename;
  selectedJobId = jobId;
  const optimistic = {
    job_id: jobId, filename: pendingFilename, status: "running", stage: "queued",
    detail: "", elapsed_ms: 0, record_count: 0, date_ms: Date.now()
  };
  if (!items.some((x) => x.job_id === jobId)) items.unshift(optimistic);
  setView("job");
  paintJobProgress(optimistic);
  pollHistory();
}

function showDuplicateDialog(upload, matches) {
  const first = matches[0];
  showModal(t("duplicateTitle"), t("duplicateBody"), [
    { label: t("duplicateOpenExisting"), cls: "default", onClick: () => {
        deleteUpload(upload.upload_id);
        checkingDuplicate = false;
        const item = items.find((x) => x.job_id === first.job_id) || first;
        showReport(item);
      } },
    { label: t("duplicateReanalyze"), cls: "", onClick: () => {
        createJobFromUpload(upload.upload_id).catch((err) => {
          showPreparingFailure(pendingFilename, (err && err.message) ? err.message : String(err),
            () => { if (selectedFile) requestAnalysis(selectedFile); });
        });
      } },
    { label: t("cancel"), cls: "", onClick: () => {
        deleteUpload(upload.upload_id);
        checkingDuplicate = false;
        showHome();
      } }
  ]);
}

async function requestAnalysis(file) {
  if (!file || checkingDuplicate) return;
  checkingDuplicate = true;
  pendingFilename = file.name;
  paintHomeSelection();
  showPreparing(file.name, t("uploadingMain"), () => { requestAnalysis(file); });
  const seq = prepSeq;
  try {
    const up = await uploadFile(file, (frac) => {
      if (seq !== prepSeq || view !== "preparing") return;
      updatePreparingMessage(t("uploadingMain") + (frac < 1 ? " " + Math.floor(frac * 100) + "%" : ""));
    });
    if (seq !== prepSeq) { deleteUpload(up.upload_id); return; }
    updatePreparingMessage(t("checkingDuplicate"));
    const matches = await fetchDuplicates(up.sha256);
    if (seq !== prepSeq) { deleteUpload(up.upload_id); return; }
    if (matches.length) {
      showDuplicateDialog(up, matches);
      return;
    }
    await createJobFromUpload(up.upload_id);
  } catch (err) {
    if (seq !== prepSeq) return;
    showPreparingFailure(file.name, (err && err.message) ? err.message : String(err), () => { requestAnalysis(file); });
  }
}

async function retryJob(item) {
  if (checkingDuplicate) return;
  checkingDuplicate = true;
  pendingFilename = item.filename || item.job_id;
  showPreparing(pendingFilename, t("uploadingMain"), () => { retryJob(item); });
  try {
    const res = await fetch("/api/jobs/" + encodeURIComponent(item.job_id) + "/reupload", {
      method: "POST", headers: { "X-BH-Token": BH_TOKEN }
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || !data.upload_id) throw new Error(data.error || ("HTTP " + res.status));
    await createJobFromUpload(data.upload_id);
  } catch (err) {
    showPreparingFailure(pendingFilename, (err && err.message) ? err.message : String(err),
      () => { retryJob(item); });
  }
}

function openItem(item) {
  if (item.status === "done" && item.report_url) showReport(item);
  else showJob(item);
}

function downloadReport(item) {
  const path = item.report_url || ("/cases/" + encodeURIComponent(item.job_id) + "/report.html");
  const a = document.createElement("a");
  a.href = withToken(path, "download=1");
  a.download = "";
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  showToast(t("exportSuccess"));
}

function confirmDelete(item) {
  if (item.status === "running") {
    showModal("BH-V3", t("deleteRunningError"), [{ label: t("ok"), cls: "default" }]);
    return;
  }
  showModal(t("deleteTitle"), (item.filename || "") + "\n" + t("deleteBody"), [
    { label: t("deleteConfirm"), cls: "danger", onClick: async () => {
        try {
          const res = await fetch("/api/jobs/" + encodeURIComponent(item.job_id), {
            method: "DELETE", headers: { "X-BH-Token": BH_TOKEN }
          });
          const data = await res.json().catch(() => ({}));
          if (!res.ok) {
            showModal("BH-V3", t("deleteFailed") + "：" + (data.error || ("HTTP " + res.status)), [{ label: t("ok"), cls: "default" }]);
            return;
          }
          if (selectedJobId === item.job_id) {
            reportLoadedJobId = null;
            showHome();
          }
          pollHistory();
        } catch (err) {
          showModal("BH-V3", t("deleteFailed") + "：" + ((err && err.message) ? err.message : String(err)), [{ label: t("ok"), cls: "default" }]);
        }
      } },
    { label: t("cancel"), cls: "" }
  ]);
}

function hideCtxMenu() { $("ctx-menu").hidden = true; }
function openCtxMenu(item, anchor) {
  const m = $("ctx-menu");
  m.innerHTML = "";
  const add = (label, onClick, disabled) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "ctx-item";
    b.textContent = label;
    b.disabled = !!disabled;
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      hideCtxMenu();
      if (onClick) onClick();
    });
    m.appendChild(b);
  };
  const sep = () => {
    const d = document.createElement("div");
    d.className = "ctx-sep";
    m.appendChild(d);
  };
  add(t("contextOpenReport"), () => openItem(item), false);
  if (item.status === "done" && item.report_url) {
    add(t("browserMenu"), () => window.open(withToken(item.report_url), "_blank"), false);
    add(t("exportMenu"), () => downloadReport(item), false);
  }
  sep();
  add(t("deleteItem"), () => confirmDelete(item), item.status === "running");
  m.hidden = false;
  const r = anchor.getBoundingClientRect();
  const w = m.offsetWidth;
  const h = m.offsetHeight;
  let left = Math.min(r.left, window.innerWidth - w - 8);
  let top = r.bottom + 4;
  if (top + h > window.innerHeight - 8) top = r.top - h - 4;
  m.style.left = Math.max(8, left) + "px";
  m.style.top = Math.max(8, top) + "px";
}

function applyI18n() {
  document.documentElement.lang = lang === "zh" ? "zh-CN" : "en";
  document.querySelectorAll("[data-i18n]").forEach((el) => {
    el.textContent = t(el.getAttribute("data-i18n"));
  });
  $("lang-toggle").textContent = t("langToggle");
  paintServerState();
  renderSidebar();
  paintHomeError();
  paintHomeSelection();
  paintProgress();
  paintChrome();
  updateTopbar();
}

$("job-list").addEventListener("click", (e) => {
  const more = e.target.closest(".job-more");
  if (more) {
    e.stopPropagation();
    const id = more.getAttribute("data-more");
    const item = items.find((x) => x.job_id === id);
    if (item) openCtxMenu(item, more);
    return;
  }
  const row = e.target.closest(".job-item");
  if (!row) return;
  const id = row.getAttribute("data-id");
  const item = items.find((x) => x.job_id === id);
  if (item) openItem(item);
});
$("new-analysis").addEventListener("click", () => showHome());
$("tb-sidebar").addEventListener("click", () => $("app").classList.toggle("sidebar-hidden"));
$("tb-home").addEventListener("click", () => showHome());
$("tb-open").addEventListener("click", () => $("file-input").click());
$("tb-export").addEventListener("click", () => {
  const item = items.find((x) => x.job_id === currentJobId) ||
    { job_id: currentJobId, report_url: "/cases/" + encodeURIComponent(currentJobId || "") + "/report.html" };
  downloadReport(item);
});
$("tb-browser").addEventListener("click", () => {
  if (!currentJobId) return;
  window.open(withToken("/cases/" + encodeURIComponent(currentJobId) + "/report.html"), "_blank");
});
$("progress-retry").addEventListener("click", () => { if (retryAction) retryAction(); });
$("progress-back").addEventListener("click", () => showHome());
$("progress-details-btn").addEventListener("click", () => {
  if (!progressView || progressView.kind !== "failed") return;
  progressView.detailsExpanded = !progressView.detailsExpanded;
  paintProgress();
});
$("lang-toggle").addEventListener("click", () => {
  lang = lang === "zh" ? "en" : "zh";
  try { localStorage.setItem("bh-lang", lang); } catch (_) {}
  applyI18n();
});

$("pick-main").addEventListener("click", () => $("file-input").click());
$("btn-change").addEventListener("click", () => $("file-input").click());
$("btn-remove").addEventListener("click", () => { selectedFile = null; setHomeError(null); paintHomeSelection(); });
$("start-btn").addEventListener("click", () => { if (selectedFile && !checkingDuplicate) requestAnalysis(selectedFile); });
$("file-input").addEventListener("change", () => {
  const f = $("file-input").files && $("file-input").files[0];
  $("file-input").value = "";
  if (!f) return;
  if (view !== "home") showHome();
  acceptFile(f);
});
const dz = $("dropzone");
["dragenter", "dragover"].forEach((ev) => dz.addEventListener(ev, (e) => { e.preventDefault(); dz.classList.add("dragover"); }));
dz.addEventListener("dragleave", () => dz.classList.remove("dragover"));
dz.addEventListener("drop", (e) => {
  e.preventDefault();
  dz.classList.remove("dragover");
  const f = e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files[0];
  if (f) {
    if (view !== "home") showHome();
    acceptFile(f);
  }
});
window.addEventListener("dragover", (e) => e.preventDefault());
window.addEventListener("drop", (e) => e.preventDefault());
document.addEventListener("click", () => hideCtxMenu());
document.addEventListener("keydown", (e) => { if (e.key === "Escape") hideCtxMenu(); });

setInterval(() => {
  if (!progressView) return;
  if (progressView.kind === "preparing" || progressView.kind === "running") {
    const elapsed = progressView.baseElapsed + (Date.now() - progressView.stamp);
    $("progress-elapsed").textContent = t("elapsedPrefix") + " " + fmtElapsed(elapsed);
  }
}, 1000);

applyI18n();
showHome();
pollHistory();
setInterval(pollHistory, 1200);
</script>
</body>
</html>
"###;
