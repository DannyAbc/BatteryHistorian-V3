//! 一步报告流水线（CLI `report` 与本机网页 `serve` 共用；布局对齐 `tools/bh-report.ps1`）。
//!
//! 编排：主输入解析（文件直用 / 目录选主 txt）→ 可选厂商子进程 probe+convert（ADR-D6：不链接
//! `bh-vendor-convert` crate，仅调同目录可执行文件，失败自动降级）→ `bh_engine::analyze*` 封存 case →
//! `run_v2_export_html_inner`（或 `legacy_ui` 时的 `cmd_export`）。默认不打开浏览器。

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use bh_output::OutputError;
use sha2::{Digest, Sha256};

use super::{
    budget_with_limits, error_object, run_v2_export_html_inner, DedicatedExportInputs,
    HistoryFindingsError, V2ExportFailure, V2ExportFlags,
};

#[derive(Debug, Clone, Default)]
pub(crate) struct ReportOptions {
    pub input: PathBuf,
    pub out_dir: Option<PathBuf>,
    pub open: bool,
    pub timezone: Option<String>,
    pub display_timezone: Option<String>,
    pub sample_origin: Option<String>,
    pub extra_snapshots: Vec<PathBuf>,
    pub power_monitor: Option<PathBuf>,
    pub kernel_trace: Option<PathBuf>,
    pub kernel_device: Option<String>,
    pub no_vendor: bool,
    pub legacy_ui: bool,
    pub max_entries: Option<u32>,
    pub max_uncompressed_mb: Option<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct ReportOutcome {
    pub out_dir: PathBuf,
    pub case_dir: PathBuf,
    pub html_dir: PathBuf,
    pub report_path: PathBuf,
    pub record_count: u64,
    pub source_id: String,
    pub parse: String,
    pub vendor_applied: bool,
    pub vendor_warnings: Vec<String>,
    pub notes: Vec<String>,
    pub html_sha256: String,
}

#[derive(Debug, Clone)]
pub(crate) struct PipelineError {
    pub exit: ExitCode,
    pub code: String,
    pub message: String,
    pub already_reported: bool,
}

impl PipelineError {
    pub fn from_output(e: &OutputError) -> Self {
        Self {
            exit: ExitCode::from(e.exit_code()),
            code: e.code().to_string(),
            message: e.message().to_string(),
            already_reported: false,
        }
    }

    pub fn usage(msg: impl Into<String>) -> Self {
        Self::from_output(&OutputError::Usage(msg.into()))
    }

    pub fn input(msg: impl Into<String>) -> Self {
        Self::from_output(&OutputError::InputCorrupt(msg.into()))
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            exit: ExitCode::from(5),
            code: "INTERNAL".to_string(),
            message: msg.into(),
            already_reported: false,
        }
    }

    pub fn already_reported(exit: ExitCode, message: impl Into<String>) -> Self {
        Self {
            exit,
            code: "INPUT_CORRUPT".to_string(),
            message: message.into(),
            already_reported: true,
        }
    }

    fn from_engine(e: &bh_engine::EngineError) -> Self {
        let (code_exit, obj) = error_object(e);
        Self {
            exit: ExitCode::from(code_exit),
            code: obj.code,
            message: obj.message,
            already_reported: false,
        }
    }

    pub fn to_error_object_json(&self) -> String {
        let obj = bh_engine::ErrorObject {
            code: self.code.clone(),
            severity: "error".to_string(),
            message: self.message.clone(),
            source: "bh-cli".to_string(),
            locator: None,
            details: None,
        };
        serde_json::to_string(&obj).unwrap_or_else(|_| "{\"code\":\"INTERNAL\"}".to_string())
    }
}

fn history_failure_message_and_code(e: &HistoryFindingsError) -> (u8, String) {
    match e {
        HistoryFindingsError::Engine(ee) => {
            let (c, obj) = error_object(ee);
            (c, obj.message)
        }
        HistoryFindingsError::Events(ev) => {
            let c = match ev.kind {
                bh_history_events::ErrorKind::UnsupportedVersion => 3,
                bh_history_events::ErrorKind::InputCorrupt => 2,
            };
            (c, format!("history events 解析未通过：{:?}", ev.kind))
        }
        HistoryFindingsError::Serialize(m) | HistoryFindingsError::TimelineCorrupt(m) => {
            (2, m.clone())
        }
    }
}

pub(crate) fn sha256_file_hex(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push_str(&format!("{b:02x}"));
    }
    Ok(s)
}

pub(crate) fn open_url_in_browser(url: &str) -> io::Result<()> {
    open_target(url)
}

pub(crate) fn open_path_in_browser(path: &Path) -> io::Result<()> {
    open_target(&path_to_file_url(path))
}

pub(crate) fn warn_if_open_failed(path: &Path) {
    if let Err(e) = open_path_in_browser(path) {
        eprintln!(
            "警告：报告已生成但打开浏览器失败（{}）：{e}",
            path.display()
        );
    }
}

fn open_target(target: &str) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut c_void,
                operation: *const u16,
                file: *const u16,
                parameters: *const u16,
                directory: *const u16,
                show_cmd: i32,
            ) -> *mut c_void;
        }
        // rundll32 url.dll,FileProtocolHandler 在部分 Windows 11 环境会静默不弹窗，
        // 改用 ShellExecuteW 走系统默认的 URL 关联打开浏览器。
        const SW_SHOWNORMAL: i32 = 1;
        let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize > 32 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    }
}

pub(crate) fn path_to_file_url(path: &Path) -> String {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut s = abs.to_string_lossy().replace('\\', "/");
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    let mut out = String::from("file://");
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b':' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn sanitize_stem(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['.', '_']);
    if trimmed.is_empty() {
        "report".to_string()
    } else {
        trimmed.chars().take(60).collect()
    }
}

pub(crate) fn default_report_out_dir(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|s| sanitize_stem(&s.to_string_lossy()))
        .unwrap_or_else(|| "report".to_string());
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("bh-reports")
        .join(format!("{stem}-{stamp}"))
}

fn resolve_main_input(input: &Path) -> Result<PathBuf, PipelineError> {
    if input.is_file() {
        return Ok(input.to_path_buf());
    }
    if !input.exists() {
        return Err(PipelineError::input(format!(
            "输入路径不存在：{}",
            input.display()
        )));
    }
    if !input.is_dir() {
        return Err(PipelineError::input(format!(
            "输入不是常规文件或目录：{}",
            input.display()
        )));
    }
    let rd = fs::read_dir(input)
        .map_err(|e| PipelineError::input(format!("读取目录失败 {}：{e}", input.display())))?;
    let mut files: Vec<(u64, String, PathBuf)> = Vec::new();
    for ent in rd.flatten() {
        let Ok(ft) = ent.file_type() else { continue };
        if !ft.is_file() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().into_owned();
        let len = ent.metadata().map(|m| m.len()).unwrap_or(0);
        files.push((len, name, ent.path()));
    }
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    if let Some((_, _, p)) = files
        .iter()
        .find(|(_, n, _)| n.starts_with("bugreport-") && n.ends_with(".txt"))
    {
        return Ok(p.clone());
    }
    let me = input.join("main_entry.txt");
    if me.is_file() {
        if let Ok(content) = fs::read_to_string(&me) {
            let rel = content.trim();
            if !rel.is_empty() && !rel.contains("..") {
                let p = input.join(rel);
                if p.is_file() {
                    return Ok(p);
                }
            }
        }
    }
    if let Some((_, _, p)) = files
        .iter()
        .find(|(len, n, _)| n.ends_with(".txt") && *len > 1_048_576)
    {
        return Ok(p.clone());
    }
    Err(PipelineError::input(format!(
        "目录中找不到主 bugreport 文件（bugreport-*.txt 或 >1MB 的 *.txt）：{}",
        input.display()
    )))
}

fn is_valid_iana_shape(s: &str) -> bool {
    let mut parts = s.split('/');
    let Some(first) = parts.next() else {
        return false;
    };
    let mut chars = first.chars();
    let Some(c0) = chars.next() else { return false };
    if !c0.is_ascii_alphabetic() {
        return false;
    }
    let seg_ok = |seg: &str| {
        !seg.is_empty()
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
    };
    if !seg_ok(&first[1..]) {
        return false;
    }
    parts.all(seg_ok)
}

fn extract_getprop_prop(text: &str, key: &str) -> Option<String> {
    let needle = format!("[{key}]:");
    let pos = text.find(&needle)?;
    let after = &text[pos + needle.len()..];
    let lb = after.find('[')?;
    let rest = &after[lb + 1..];
    let rb = rest.find(']')?;
    let val = rest[..rb].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

pub(crate) fn sanitize_client_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("input");
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .take(120)
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        "input.bin".to_string()
    } else {
        cleaned
    }
}

fn find_vendor_converter() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BH_VENDOR_CONVERT").map(PathBuf::from) {
        if p.is_file() {
            return Some(p);
        }
        return None;
    }
    let exe_name = format!("bh-vendor-convert{}", std::env::consts::EXE_SUFFIX);
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let mut dirs = vec![dir.to_path_buf()];
            if let Some(parent) = dir.parent() {
                dirs.push(parent.to_path_buf());
            }
            for d in dirs {
                let cand = d.join(&exe_name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

const VENDOR_STDOUT_CAP: u64 = 4 * 1024 * 1024;
const VENDOR_STDERR_CAP: u64 = 256 * 1024;

fn run_child(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
) -> io::Result<(i32, Vec<u8>, Vec<u8>)> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn()?;
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_h = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = out_pipe.take() {
            let _ = p.by_ref().take(VENDOR_STDOUT_CAP).read_to_end(&mut buf);
        }
        buf
    });
    let err_h = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = err_pipe.take() {
            let _ = p.by_ref().take(VENDOR_STDERR_CAP).read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_h.join();
            let _ = err_h.join();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("child exceeded timeout {}s", timeout.as_secs()),
            ));
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let out_bytes = out_h.join().unwrap_or_default();
    let err_bytes = err_h.join().unwrap_or_default();
    Ok((status.code().unwrap_or(-1), out_bytes, err_bytes))
}

fn push_bounded_warnings(v: &serde_json::Value, out: &mut Vec<String>) {
    let Some(arr) = v.get("warnings").and_then(|w| w.as_array()) else {
        return;
    };
    for s in arr.iter().filter_map(|x| x.as_str()) {
        if out.len() >= 32 {
            break;
        }
        let compact = s
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let trimmed: String = compact.chars().take(400).collect();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    }
}

/// 厂商转换警告读取：权威来源为 `--report`（`bh-vendor-convert-report/1`）的 `warnings` 数组；
/// 同时兼容 stdout JSON 顶层 `warnings`（前向兼容，按内容去重）。
fn collect_convert_warnings(conv_report_path: &Path, stdout_bytes: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Ok(bytes) = fs::read(conv_report_path) {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            push_bounded_warnings(&v, &mut out);
        }
    }
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(stdout_bytes) {
        push_bounded_warnings(&v, &mut out);
    }
    out
}

fn stderr_tail(stderr: &[u8], stdout: &[u8], max_chars: usize) -> String {
    let raw = if stderr.is_empty() { stdout } else { stderr };
    let s = String::from_utf8_lossy(raw);
    let compact: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let n = compact.chars().count();
    compact.chars().skip(n.saturating_sub(max_chars)).collect()
}

fn try_vendor_sidecar(
    input: &Path,
    analyze_input: &Path,
    out_dir: &Path,
    opts: &ReportOptions,
    notes: &mut Vec<String>,
    vendor_warnings: &mut Vec<String>,
) -> Option<PathBuf> {
    let Some(vc) = find_vendor_converter() else {
        notes.push(
            "未找到 bh-vendor-convert 可执行文件，跳过厂商转换（主报告不受影响）".to_string(),
        );
        return None;
    };
    let probe_out = match run_child(
        &vc,
        &[OsString::from("probe"), input.as_os_str().to_os_string()],
        Duration::from_secs(60),
    ) {
        Ok(v) => v,
        Err(e) => {
            if e.kind() == io::ErrorKind::TimedOut {
                notes.push("厂商 probe 超时（60 秒），跳过厂商转换（主报告不受影响）".to_string());
            } else {
                notes.push(format!("厂商 probe 启动失败（{e}），跳过厂商转换"));
            }
            return None;
        }
    };
    if probe_out.0 != 0 {
        let tail = stderr_tail(&probe_out.2, &probe_out.1, 240);
        notes.push(format!(
            "厂商 probe 返回退出码 {}，跳过厂商转换{}",
            probe_out.0,
            if tail.is_empty() {
                String::new()
            } else {
                format!("：{tail}")
            }
        ));
        return None;
    }
    let pj: serde_json::Value = match serde_json::from_slice(&probe_out.1) {
        Ok(v) => v,
        Err(_) => {
            notes.push("厂商 probe 输出非 JSON，跳过厂商转换".to_string());
            return None;
        }
    };
    let matched = pj
        .get("families")
        .and_then(|f| f.as_array())
        .is_some_and(|arr| {
            arr.iter()
                .any(|f| f.get("status").and_then(|s| s.as_str()) == Some("matched"))
        });
    if !matched {
        let unsupported = pj
            .get("families")
            .and_then(|f| f.as_array())
            .is_some_and(|arr| {
                arr.iter()
                    .any(|f| f.get("status").and_then(|s| s.as_str()) == Some("unsupported"))
            });
        notes.push(if unsupported {
            "厂商 probe 发现尚无解码器的资产（unsupported），未执行 convert，也未生成时段 mAh 归因"
                .to_string()
        } else {
            "厂商 probe 完成但未命中已登记内容签名（families 中无 matched），未执行 convert"
                .to_string()
        });
        return None;
    }

    let mut props_tz: Option<String> = None;
    let mut props_dev: Option<String> = None;
    let props_src = if opts.input.is_dir() {
        analyze_input
    } else {
        input
    };
    let source_budget = budget_with_limits(opts.max_entries, opts.max_uncompressed_mb);
    if let Ok(m) = bh_source::read_main_entry_bytes(props_src, &source_budget) {
        let text = String::from_utf8_lossy(&m.bytes);
        props_tz = extract_getprop_prop(&text, "persist.sys.timezone");
        props_dev = extract_getprop_prop(&text, "ro.product.device");
    }

    let tz = opts
        .timezone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(props_tz);

    let origin = opts
        .sample_origin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| props_dev.map(|d| d.split_whitespace().collect::<Vec<_>>().join("_")))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "user-supplied".to_string());

    let sidecar = out_dir.join("vendor-extension.json");
    let conv_report = out_dir.join("convert-report.json");
    // 防止复用 --out 目录时误用上一次残留的旧 sidecar：本次 convert 前必须先清掉目标路径。
    if sidecar.exists() {
        if let Err(e) = fs::remove_file(&sidecar) {
            notes.push(format!(
                "无法清理旧的厂商 sidecar 文件（{e}），跳过厂商转换以避免误用旧数据"
            ));
            return None;
        }
    }
    let mut args: Vec<OsString> = vec![
        OsString::from("convert"),
        input.as_os_str().to_os_string(),
        OsString::from("--out"),
        sidecar.as_os_str().to_os_string(),
        OsString::from("--report"),
        conv_report.as_os_str().to_os_string(),
        OsString::from("--sample-origin"),
        OsString::from(&origin),
    ];
    if let Some(tz_val) = tz.as_deref() {
        if !is_valid_iana_shape(tz_val) {
            notes.push(format!("时区 {tz_val:?} 非 IANA 形式，跳过厂商转换（可显式传 --timezone，如 Asia/Shanghai）"));
            return None;
        }
        args.push(OsString::from("--timezone"));
        args.push(OsString::from(tz_val));
    }

    let (rc, stdout, stderr) = match run_child(&vc, &args, Duration::from_secs(300)) {
        Ok(v) => v,
        Err(e) => {
            if e.kind() == io::ErrorKind::TimedOut {
                notes.push(
                    "厂商 convert 超时（300 秒），已终止转换子进程并降级生成主报告".to_string(),
                );
            } else {
                notes.push(format!(
                    "厂商 convert 启动失败（{e}），降级为无厂商页签报告"
                ));
            }
            return None;
        }
    };
    if rc == 0 && sidecar.is_file() {
        vendor_warnings.extend(collect_convert_warnings(&conv_report, &stdout));
        return Some(sidecar);
    }
    if let Ok(bytes) = fs::read(&conv_report) {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            let mut fail_ws = Vec::new();
            push_bounded_warnings(&v, &mut fail_ws);
            if let Some(first) = fail_ws.first() {
                notes.push(format!("厂商 convert 报告提示：{first}"));
            }
        }
    }
    let tail = stderr_tail(&stderr, &stdout, 240);
    notes.push(format!(
        "厂商 convert 未产出 sidecar（退出码 {rc}{}），已降级生成主报告",
        if tail.is_empty() {
            String::new()
        } else {
            format!("：{tail}")
        }
    ));
    None
}

pub(crate) type ProgressFn<'a> = dyn Fn(&str, &str) + 'a;

pub(crate) fn run_report_pipeline(
    opts: &ReportOptions,
    progress: Option<&ProgressFn<'_>>,
) -> Result<ReportOutcome, PipelineError> {
    let notify = |stage: &str, detail: &str| {
        if let Some(cb) = progress {
            cb(stage, detail);
        }
    };

    let analyze_input = resolve_main_input(&opts.input)?;
    for path in [&opts.power_monitor, &opts.kernel_trace]
        .into_iter()
        .flatten()
    {
        if !path.is_file() {
            return Err(PipelineError::input(format!(
                "辅助输入文件不存在：{}",
                path.display()
            )));
        }
    }
    if opts.kernel_trace.is_some() != opts.kernel_device.is_some() {
        return Err(PipelineError::usage(
            "--kernel-trace-input 与 --kernel-device 必须同时提供",
        ));
    }
    if opts
        .kernel_device
        .as_deref()
        .is_some_and(|s| s.trim().is_empty())
    {
        return Err(PipelineError::usage("--kernel-device 不得为空字符串"));
    }
    for s in &opts.extra_snapshots {
        if !s.is_file() {
            return Err(PipelineError::input(format!(
                "--power-snapshot 文件不存在：{}",
                s.display()
            )));
        }
    }

    let out_dir = match opts.out_dir.as_deref() {
        Some(p) => std::path::absolute(p)
            .map_err(|e| PipelineError::input(format!("--out 路径无效：{e}")))?,
        None => default_report_out_dir(&analyze_input),
    };
    fs::create_dir_all(&out_dir).map_err(|e| {
        PipelineError::input(format!("创建输出目录失败 {}：{e}", out_dir.display()))
    })?;
    let case_dir = out_dir.join("case");
    let html_dir = out_dir.join("html");
    if case_dir.exists() {
        return Err(PipelineError::input(format!(
            "case 目录已存在（避免覆盖已有数据）：{}（请换一个 --out 目录）",
            case_dir.display()
        )));
    }

    let mut notes: Vec<String> = Vec::new();
    let mut vendor_warnings: Vec<String> = Vec::new();
    notify("vendor", "正在探测/转换厂商私有数据（可选，失败自动降级）");
    let vendor_sidecar = if opts.no_vendor {
        notes
            .push("厂商转换已禁用（--no-vendor / vendor=false），未执行 probe/convert".to_string());
        None
    } else {
        try_vendor_sidecar(
            &opts.input,
            &analyze_input,
            &out_dir,
            opts,
            &mut notes,
            &mut vendor_warnings,
        )
    };
    let vendor_applied = vendor_sidecar.is_some();

    notify("analyze", "正在解析并封存 case 目录（analyze）");
    let budget = budget_with_limits(opts.max_entries, opts.max_uncompressed_mb);
    let analyzed = match vendor_sidecar.as_deref() {
        Some(vp) => bh_engine::analyze_with_vendor(&analyze_input, &case_dir, &budget, vp),
        None => bh_engine::analyze(&analyze_input, &case_dir, &budget),
    };
    let outcome = analyzed.map_err(|e| PipelineError::from_engine(&e))?;

    notify(
        "export",
        "正在生成 v2 HTML 报告（耗电洞察 / Timeline / 厂商面板）",
    );
    if opts.legacy_ui {
        let mut argv: Vec<String> = vec![
            "--case".to_string(),
            case_dir.to_string_lossy().into_owned(),
            "--format".to_string(),
            "html".to_string(),
            "--out".to_string(),
            html_dir.to_string_lossy().into_owned(),
            "--history-input".to_string(),
            analyze_input.to_string_lossy().into_owned(),
            "--job-pairs-input".to_string(),
            analyze_input.to_string_lossy().into_owned(),
        ];
        if let Some(pm) = opts.power_monitor.as_deref() {
            argv.push("--power-monitor-input".to_string());
            argv.push(pm.to_string_lossy().into_owned());
        }
        if let Some(kt) = opts.kernel_trace.as_deref() {
            argv.push("--kernel-trace-input".to_string());
            argv.push(kt.to_string_lossy().into_owned());
            if let Some(kdev) = opts.kernel_device.as_deref() {
                argv.push("--kernel-device".to_string());
                argv.push(kdev.to_string());
            }
        }
        match super::cmd_export_with_source_budget(&argv, &budget, &mut notes) {
            Ok(code) if code == ExitCode::from(0) => {}
            Ok(code) => {
                return Err(PipelineError::already_reported(
                    code,
                    "legacy HTML 导出失败（详见上方 stderr ErrorObject）",
                ))
            }
            Err(e) => {
                return Err(PipelineError::usage(format!("legacy 导出参数错误：{e}")));
            }
        }
    } else {
        let power_snapshots = if opts.extra_snapshots.is_empty() {
            Vec::new()
        } else {
            let mut v = vec![analyze_input.clone()];
            v.extend(opts.extra_snapshots.iter().cloned());
            v
        };
        let v2f = V2ExportFlags {
            ui_v2: true,
            open: false,
            insights_input: None,
            power_snapshots,
            display_timezone: opts.display_timezone.clone(),
            rest_args: Vec::new(),
        };
        let d = DedicatedExportInputs {
            job_pairs: None,
            history: Some(analyze_input.clone()),
            pm: opts.power_monitor.clone(),
            kt: opts.kernel_trace.clone(),
            kdev: opts.kernel_device.clone(),
            jbc: None,
            ctf: None,
            gcf: None,
            awl: None,
            fgs: None,
            wmct: None,
            // read-time 新数据面：以主输入自动派生（与 history 同模式），CLI/GUI 双入口一致。
            suspend_chain: Some(analyze_input.clone()),
            connectivity: Some(analyze_input.clone()),
        };
        match run_v2_export_html_inner(&case_dir, &html_dir, &v2f, &d, &budget, &mut notes) {
            Ok(_) => {}
            Err(V2ExportFailure::Output(e)) => {
                return Err(PipelineError::from_output(&e));
            }
            Err(V2ExportFailure::History(h)) => {
                let (code, msg) = history_failure_message_and_code(&h);
                return Err(PipelineError {
                    exit: ExitCode::from(code),
                    code: "INPUT_CORRUPT".to_string(),
                    message: format!(
                        "{msg}（Power Monitor / Kernel Trace 或 history 输入需满足解析与身份门）"
                    ),
                    already_reported: false,
                });
            }
            Err(V2ExportFailure::Reported(code)) => {
                return Err(PipelineError::already_reported(
                    code,
                    "多快照 --power-snapshot 或面板预处理校验失败（详见服务端/控制台错误输出）",
                ));
            }
            Err(V2ExportFailure::HistoryIdentity(e)) => {
                return Err(PipelineError::from_output(&e));
            }
        }
    }

    let report_path = html_dir.join(bh_output::HTML_REPORT_FILE);
    if !report_path.is_file() {
        return Err(PipelineError::internal(format!(
            "导出成功但未找到报告文件：{}",
            report_path.display()
        )));
    }
    let html_sha256 = sha256_file_hex(&report_path)
        .map_err(|e| PipelineError::input(format!("计算报告 SHA256 失败：{e}")))?;
    notify("done", "报告已生成");

    Ok(ReportOutcome {
        out_dir,
        case_dir,
        html_dir,
        report_path,
        record_count: outcome.record_count,
        source_id: outcome.source_id,
        parse: format!("{:?}", outcome.parse),
        vendor_applied,
        vendor_warnings,
        notes,
        html_sha256,
    })
}

pub(crate) fn cmd_report(args: &[String]) -> Result<ExitCode, String> {
    let mut opts = ReportOptions::default();
    let mut input: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let take_value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| "参数缺少值".to_string())
        };
        match args[i].as_str() {
            "--input" => input = Some(PathBuf::from(take_value(&mut i)?)),
            "--out" => opts.out_dir = Some(PathBuf::from(take_value(&mut i)?)),
            "--timezone" => opts.timezone = Some(take_value(&mut i)?),
            "--display-timezone" => {
                let value = take_value(&mut i)?;
                value
                    .parse::<chrono_tz::Tz>()
                    .map_err(|_| format!("未知 IANA 展示时区 {value:?}"))?;
                opts.display_timezone = Some(value);
            }
            "--sample-origin" => opts.sample_origin = Some(take_value(&mut i)?),
            "--power-monitor-input" => {
                opts.power_monitor = Some(PathBuf::from(take_value(&mut i)?))
            }
            "--kernel-trace-input" => opts.kernel_trace = Some(PathBuf::from(take_value(&mut i)?)),
            "--kernel-device" => opts.kernel_device = Some(take_value(&mut i)?),
            "--power-snapshot" => opts
                .extra_snapshots
                .push(PathBuf::from(take_value(&mut i)?)),
            "--max-entries" => {
                opts.max_entries = Some(super::parse_max_entries(&take_value(&mut i)?)?)
            }
            "--max-uncompressed-mb" => {
                opts.max_uncompressed_mb =
                    Some(super::parse_max_uncompressed_mb(&take_value(&mut i)?)?)
            }
            "--open" => opts.open = true,
            "--no-vendor" => opts.no_vendor = true,
            "--legacy-ui" => opts.legacy_ui = true,
            other => return Err(format!("未知选项 {other:?}")),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| "report 需要 --input".to_string())?;
    opts.input = input;
    if opts.legacy_ui && opts.display_timezone.is_some() {
        return Err("--display-timezone 仅支持 v2 报告，不能搭配 --legacy-ui".to_string());
    }

    match run_report_pipeline(&opts, None) {
        Ok(outcome) => {
            if opts.open {
                warn_if_open_failed(&outcome.report_path);
            }
            let json = serde_json::json!({
                "out_dir": outcome.out_dir,
                "case_dir": outcome.case_dir,
                "html_dir": outcome.html_dir,
                "report_path": outcome.report_path,
                "record_count": outcome.record_count,
                "source_id": outcome.source_id,
                "parse": outcome.parse,
                "vendor_applied": outcome.vendor_applied,
                "vendor_warnings": outcome.vendor_warnings,
                "notes": outcome.notes,
                "html_sha256": outcome.html_sha256,
            });
            println!("{}", serde_json::to_string_pretty(&json).unwrap());
            Ok(ExitCode::from(0))
        }
        Err(pe) => {
            if !pe.already_reported {
                eprintln!("{}", pe.to_error_object_json());
            }
            Ok(pe.exit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn file_url_percent_encodes_and_uses_slashes() {
        let u = path_to_file_url(Path::new("D:/a b/中文 report.html"));
        assert!(u.starts_with("file:///D:/a%20b/"), "{u}");
        assert!(u.contains("%E4%B8%AD%E6%96%87"), "{u}");
        assert!(!u.contains(' ') && !u.contains('\\'), "{u}");
        assert!(u.ends_with("report.html"), "{u}");
    }

    #[test]
    fn iana_shape_and_client_name_sanitizing() {
        assert!(is_valid_iana_shape("Asia/Shanghai"));
        assert!(is_valid_iana_shape("UTC"));
        assert!(is_valid_iana_shape("Etc/GMT+8"));
        assert!(!is_valid_iana_shape("/Asia"));
        assert!(!is_valid_iana_shape("Asia//Shanghai"));
        assert!(!is_valid_iana_shape("../etc/passwd"));
        assert!(!is_valid_iana_shape("9Asia/Shanghai"));

        assert_eq!(sanitize_client_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_client_filename("..\\..\\a.zip"), "a.zip");
        assert_eq!(sanitize_client_filename(".."), "input.bin");
        assert_eq!(sanitize_client_filename("bugreport.zip"), "bugreport.zip");
        assert!(!sanitize_client_filename("x\0\n.zip").contains('\0'));
    }

    #[test]
    fn convert_warnings_read_from_report_file_and_dedup_stdout() {
        let dir = std::env::temp_dir().join(format!("bh-vendor-warn-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let report = dir.join("convert-report.json");
        let long_w = "x".repeat(500);
        let report_json = serde_json::json!({
            "format": "bh-vendor-convert-report/1",
            "status": "ok",
            "warnings": [
                "同一输入含 3 段 charge_logger CSV，仅解码首段；未解码：a.csv, b.csv",
                "warn with\nnewline",
                12345,
                "",
                long_w,
            ]
        });
        fs::write(&report, serde_json::to_vec(&report_json).unwrap()).unwrap();
        let stdout = serde_json::to_vec(&serde_json::json!({
            "status": "ok",
            "warnings": ["warn with newline", "stdout extra warning"]
        }))
        .unwrap();
        let ws = collect_convert_warnings(&report, &stdout);
        assert_eq!(
            ws.len(),
            4,
            "report warnings + deduped stdout extra: {ws:?}"
        );
        assert!(ws[0].contains("未解码：a.csv, b.csv"));
        assert_eq!(ws[1], "warn with newline");
        assert!(ws[2].chars().count() == 400, "per-warning cap 400 chars");
        assert_eq!(ws[3], "stdout extra warning");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn run_child_timeout_kills_long_running_child() {
        let start = Instant::now();
        let err = run_child(
            Path::new("powershell"),
            &[
                OsString::from("-NoProfile"),
                OsString::from("-Command"),
                OsString::from("Start-Sleep -Seconds 10"),
            ],
            Duration::from_millis(300),
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timeout returns promptly: {:?}",
            start.elapsed()
        );

        let ok = run_child(
            Path::new("cmd"),
            &[OsString::from("/c"), OsString::from("echo hello")],
            Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(ok.0, 0);
        assert!(String::from_utf8_lossy(&ok.1).contains("hello"));
    }
}
