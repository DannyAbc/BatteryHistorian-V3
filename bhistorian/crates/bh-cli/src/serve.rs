//! 本机网页服务（`bhistorian serve`）：纯 `std::net` HTTP/1.1，不引入额外外部 crate。
//! 修改说明（Apache-2.0 §4(b)）：任务 job_id 扩展支持日志主体 slug，并保留旧两段数字格式兼容。
//!
//! 安全默认值：绑定 127.0.0.1、128 位随机 token、Cookie（HttpOnly + SameSite=Strict）或 `?t=` 鉴权、
//! Host 白名单（防 DNS rebinding）、POST 强制 `X-BH-Token` 自定义头并校验 Origin（防 CSRF）、
//! 拒绝 Transfer-Encoding 与重复 Content-Length（防请求走私歧义）、Content-Length 限容流式写盘、
//! 服务端生成的 upload/job id 白名单格式（杜绝目录穿越与 NTFS ADS 注入）、单任务串行执行。

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use super::pipeline::{
    open_url_in_browser, run_report_pipeline, sanitize_client_filename, ReportOptions,
};

const DEFAULT_PORT: u16 = 9999;
const DEFAULT_MAX_UPLOAD_MB: u64 = 512;
const DEFAULT_KEEP_CASES: usize = 20;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_REQUEST_LINE_BYTES: usize = 8 * 1024;
const MAX_JOB_JSON_BYTES: u64 = 64 * 1024;
const MAX_EXTRA_UPLOADS: usize = 9;
const COOKIE_NAME: &str = "bh_token";

#[derive(Debug, Clone)]
pub(crate) struct ServeConfig {
    pub port: u16,
    pub bind: IpAddr,
    pub open: bool,
    pub out_dir: PathBuf,
    pub max_upload_bytes: u64,
    pub keep_cases: usize,
    pub max_uncompressed_mb: Option<u64>,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            bind: IpAddr::from([127, 0, 0, 1]),
            open: true,
            out_dir: PathBuf::from("bh-web-reports"),
            max_upload_bytes: DEFAULT_MAX_UPLOAD_MB * 1024 * 1024,
            keep_cases: DEFAULT_KEEP_CASES,
            max_uncompressed_mb: None,
        }
    }
}

fn parse_u64_flag(flag: &str, val: &str, min: u64, max: u64) -> Result<u64, String> {
    let n: u64 = val
        .parse()
        .map_err(|_| format!("{flag} 需为 {min}..={max} 的整数，收到 {val:?}"))?;
    if !(min..=max).contains(&n) {
        return Err(format!("{flag} 需为 {min}..={max} 的整数，收到 {val:?}"));
    }
    Ok(n)
}

pub(crate) fn parse_serve_args(args: &[String]) -> Result<ServeConfig, String> {
    let mut cfg = ServeConfig::default();
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        // 与主 CLI `parse_opts` 一致采用后者覆盖前者：bh-web.bat 先传默认 `--port 9999 --out-dir ...` 再透传用户 %* 参数时，
        // 用户执行 `bh-web.bat --port 9998` 能正常覆盖默认端口，而不是报「重复的 --port」。
        if flag == "--no-open" {
            cfg.open = false;
            i += 1;
            continue;
        }
        let val = args
            .get(i + 1)
            .ok_or_else(|| format!("参数 {flag} 缺少值"))?;
        match flag {
            "--port" => cfg.port = parse_u64_flag("--port", val, 0, 65535)? as u16,
            "--bind" => {
                cfg.bind = val.parse::<IpAddr>().map_err(|_| {
                    format!("--bind 需为合法 IP 地址（如 127.0.0.1），收到 {val:?}")
                })?;
            }
            "--out-dir" => cfg.out_dir = PathBuf::from(val),
            "--max-upload-mb" => {
                let mb = parse_u64_flag("--max-upload-mb", val, 1, 8192)?;
                cfg.max_upload_bytes = mb * 1024 * 1024;
            }
            "--keep" => cfg.keep_cases = parse_u64_flag("--keep", val, 0, 10_000)? as usize,
            "--max-uncompressed-mb" => {
                cfg.max_uncompressed_mb = Some(parse_u64_flag(
                    "--max-uncompressed-mb",
                    val,
                    1,
                    super::MAX_UNCOMPRESSED_MB_CEILING,
                )?);
            }
            other => return Err(format!("未知选项 {other:?}")),
        }
        i += 2;
    }
    Ok(cfg)
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn fill_random(buf: &mut [u8]) -> bool {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(
                halg: *mut c_void,
                pbbuffer: *mut u8,
                cbbuffer: u32,
                dwflags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x2;
        let st = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if st == 0 {
            return true;
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(mut f) = File::open("/dev/urandom") {
            if f.read_exact(buf).is_ok() {
                return true;
            }
        }
    }
    false
}

fn random_hex(byte_len: usize) -> String {
    let mut raw = vec![0u8; byte_len.max(1)];
    if !fill_random(&mut raw) {
        let mut h = Sha256::new();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let stack_addr = &raw as *const _ as usize;
        h.update(nanos.to_le_bytes());
        h.update(std::process::id().to_le_bytes());
        h.update(stack_addr.to_le_bytes());
        h.update(now_millis().to_le_bytes());
        let digest = h.finalize();
        for (i, b) in raw.iter_mut().enumerate() {
            *b = digest[i % 32];
        }
    }
    let mut s = String::with_capacity(byte_len * 2);
    for b in &raw {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub(crate) fn is_valid_job_id(id: &str) -> bool {
    if id.len() > 48 {
        return false;
    }
    let Some(rest) = id.strip_prefix("job-") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('-').collect();
    if !(parts.len() == 2 || parts.len() == 3) {
        return false;
    }
    if !parts[..2]
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    parts.len() == 2
        || !parts[2].is_empty()
            && parts[2].len() <= 20
            && parts[2]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_valid_upload_id(id: &str) -> bool {
    id.len() == 17
        && id.starts_with('u')
        && id[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn host_port_ok(authority: &str, port: u16) -> bool {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((addr, after)) = rest.split_once(']') else {
            return false;
        };
        if addr != "::1" {
            return false;
        }
        if after.is_empty() {
            return true;
        }
        return after
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .is_some_and(|p| p == port);
    }
    if let Some((name, pstr)) = authority.rsplit_once(':') {
        if !matches!(
            name.to_ascii_lowercase().as_str(),
            "127.0.0.1" | "localhost"
        ) {
            return false;
        }
        return pstr.parse::<u16>().ok() == Some(port);
    }
    matches!(
        authority.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost"
    )
}

fn is_allowed_host(host: &str, port: u16) -> bool {
    !host.is_empty() && host_port_ok(host, port)
}

fn is_allowed_origin(origin: &str, port: u16) -> bool {
    let Some(authority) = origin.strip_prefix("http://") else {
        return false;
    };
    let auth_part = authority.split('/').next().unwrap_or("");
    !auth_part.is_empty() && host_port_ok(auth_part, port)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let h1 = (bytes[i + 1] as char).to_digit(16);
                let h2 = (bytes[i + 2] as char).to_digit(16);
                if let (Some(a), Some(b)) = (h1, h2) {
                    out.push(((a << 4) | b) as u8);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(q: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

struct HttpRequest {
    method: String,
    raw_path: String,
    query: HashMap<String, String>,
    headers: Vec<(String, String)>,
    content_length: Option<u64>,
    initial_body: Vec<u8>,
}

impl HttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn cookie_token(&self) -> Option<&str> {
        let cookie = self.header("cookie")?;
        for part in cookie.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                if k == COOKIE_NAME {
                    return Some(v);
                }
            }
        }
        None
    }
}

enum HeaderReadError {
    Io,
    TooLarge,
    Bad,
}

fn find_double_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn read_request(stream: &mut TcpStream) -> Result<HttpRequest, HeaderReadError> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        if let Some(pos) = find_double_crlf(&buf) {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(HeaderReadError::TooLarge);
        }
        let n = stream.read(&mut chunk).map_err(|_| HeaderReadError::Io)?;
        if n == 0 {
            return Err(HeaderReadError::Io);
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let header_slice = &buf[..header_end];
    let text = std::str::from_utf8(header_slice).map_err(|_| HeaderReadError::Bad)?;
    let mut lines = text.split("\r\n");
    let req_line = lines.next().ok_or(HeaderReadError::Bad)?;
    if req_line.len() > MAX_REQUEST_LINE_BYTES || req_line.bytes().any(|b| b.is_ascii_control()) {
        return Err(HeaderReadError::Bad);
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() != 3 {
        return Err(HeaderReadError::Bad);
    }
    let method = parts[0];
    let target = parts[1];
    let version = parts[2];
    if !matches!(version, "HTTP/1.1" | "HTTP/1.0") || !target.starts_with('/') || target.is_empty()
    {
        return Err(HeaderReadError::Bad);
    }

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut content_length: Option<u64> = None;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(HeaderReadError::Bad);
        }
        let Some((k, v)) = line.split_once(':') else {
            return Err(HeaderReadError::Bad);
        };
        let key = k.trim().to_ascii_lowercase();
        if key.is_empty() || key.bytes().any(|b| !b.is_ascii_graphic() || b == b':') {
            return Err(HeaderReadError::Bad);
        }
        let value = v.trim().to_string();
        if key == "content-length" {
            if content_length.is_some() {
                return Err(HeaderReadError::Bad);
            }
            let parsed: u64 = value.parse().map_err(|_| HeaderReadError::Bad)?;
            content_length = Some(parsed);
        } else if key == "transfer-encoding" || key == "upgrade" {
            return Err(HeaderReadError::Bad);
        }
        headers.push((key, value));
    }

    let (raw_path, query_str) = target.split_once('?').unwrap_or((target, ""));
    Ok(HttpRequest {
        method: method.to_string(),
        raw_path: raw_path.to_string(),
        query: parse_query(query_str),
        headers,
        content_length,
        initial_body: buf[header_end + 4..].to_vec(),
    })
}

struct BodyReader<'a> {
    prefix: &'a [u8],
    pos: usize,
    stream: &'a mut TcpStream,
}

impl Read for BodyReader<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos < self.prefix.len() {
            let n = (self.prefix.len() - self.pos).min(out.len());
            out[..n].copy_from_slice(&self.prefix[self.pos..self.pos + n]);
            self.pos += n;
            return Ok(n);
        }
        self.stream.read(out)
    }
}

fn write_response_head(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    extra: &[(&str, &str)],
    content_length: u64,
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {content_length}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n"
    );
    for (k, v) in extra {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

fn send_bytes(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    extra: &[(&str, &str)],
    body: &[u8],
) {
    if write_response_head(
        stream,
        status,
        reason,
        content_type,
        extra,
        body.len() as u64,
    )
    .is_ok()
    {
        let _ = stream.write_all(body);
        let _ = stream.flush();
    }
}

fn send_json(stream: &mut TcpStream, status: u16, reason: &str, value: &serde_json::Value) {
    let bytes = serde_json::to_vec(value).unwrap_or_else(|_| b"{\"error\":\"serialize\"}".to_vec());
    send_bytes(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        &[],
        &bytes,
    );
}

fn send_error_json(stream: &mut TcpStream, status: u16, reason: &str, msg: impl Into<String>) {
    send_json(
        stream,
        status,
        reason,
        &serde_json::json!({ "error": msg.into() }),
    );
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        303 => "See Other",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        414 => "URI Too Long",
        422 => "Unprocessable Entity",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "OK",
    }
}

fn send_status_json(stream: &mut TcpStream, status: u16, msg: impl Into<String>) {
    send_error_json(stream, status, status_reason(status), msg);
}

fn send_html(stream: &mut TcpStream, html: &str, extra: &[(&str, &str)]) {
    send_bytes(
        stream,
        200,
        "OK",
        "text/html; charset=utf-8",
        extra,
        html.as_bytes(),
    );
}

pub(super) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(super) fn js_str(s: &str) -> String {
    serde_json::to_string(s)
        .unwrap_or_else(|_| "\"\"".to_string())
        .replace('<', "\\u003c")
}

struct JobRecord {
    id: String,
    filename: String,
    status: String,
    stage: String,
    detail: String,
    report_url: Option<String>,
    download_url: Option<String>,
    error: Option<String>,
    notes: Vec<String>,
    vendor_warnings: Vec<String>,
    vendor_applied: bool,
    record_count: u64,
    parse: String,
    html_sha256: String,
    started_ms: u64,
    elapsed_ms: Option<u64>,
}

impl JobRecord {
    fn to_json(&self, now_ms: u64) -> serde_json::Value {
        let elapsed = self
            .elapsed_ms
            .unwrap_or_else(|| now_ms.saturating_sub(self.started_ms));
        serde_json::json!({
            "job_id": self.id,
            "filename": self.filename,
            "status": self.status,
            "stage": self.stage,
            "detail": self.detail,
            "report_url": self.report_url,
            "download_url": self.download_url,
            "error": self.error,
            "notes": self.notes,
            "vendor_warnings": self.vendor_warnings,
            "vendor_applied": self.vendor_applied,
            "record_count": self.record_count,
            "parse": self.parse,
            "html_sha256": self.html_sha256,
            "elapsed_ms": elapsed,
        })
    }
}

#[derive(Default)]
struct InnerState {
    running_id: Option<String>,
    jobs: Vec<JobRecord>,
    input_hashes: HashMap<String, String>,
}

struct AppState {
    config: ServeConfig,
    out_dir: PathBuf,
    token: String,
    local_port: u16,
    inner: Mutex<InnerState>,
}

#[derive(serde::Deserialize)]
struct StartJobBody {
    main_upload: String,
    pm_upload: Option<String>,
    kt_upload: Option<String>,
    kdev: Option<String>,
    extra_uploads: Option<Vec<String>>,
    timezone: Option<String>,
    sample_origin: Option<String>,
    vendor: Option<bool>,
}

pub(crate) fn cmd_serve(args: &[String]) -> Result<ExitCode, String> {
    let cfg = parse_serve_args(args)?;
    let out_dir =
        std::path::absolute(&cfg.out_dir).map_err(|e| format!("--out-dir 路径无效：{e}"))?;
    fs::create_dir_all(&out_dir)
        .map_err(|e| format!("无法创建 --out-dir {}：{e}", out_dir.display()))?;

    let listener = TcpListener::bind((cfg.bind, cfg.port)).map_err(|e| {
        format!(
            "无法绑定 {}:{}（端口可能被占用，可用 --port 指定其它端口）：{e}",
            cfg.bind, cfg.port
        )
    })?;
    let local_port = listener.local_addr().map(|a| a.port()).unwrap_or(cfg.port);
    let token = random_hex(16);
    let host_for_url = match cfg.bind {
        IpAddr::V6(v6) => format!("[{v6}]"),
        IpAddr::V4(v4) => v4.to_string(),
    };
    let url = format!("http://{host_for_url}:{local_port}/?t={token}");

    eprintln!("============================================================");
    eprintln!("BH-Restructure 本地报告服务（bhistorian serve，预览版）");
    eprintln!("浏览器上传入口（含一次性会话 token）: {url}");
    eprintln!(
        "监听地址: {}:{}（Ctrl+C 或关闭本窗口停止服务）",
        cfg.bind, local_port
    );
    eprintln!("报告与任务输出目录: {}", out_dir.display());
    eprintln!(
        "单文件上传上限: {} MiB；保留最近 {} 个任务目录；同一时刻只执行 1 个分析",
        cfg.max_upload_bytes / (1024 * 1024),
        cfg.keep_cases
    );
    if !cfg.bind.is_loopback() {
        eprintln!("【安全警告】你显式绑定了非回环地址 {}：同一网络中的其它设备可能访问本服务。请勿在不可信网络暴露。", cfg.bind);
    }
    eprintln!("============================================================");

    if cfg.open {
        if let Err(e) = open_url_in_browser(&url) {
            eprintln!("提示：自动打开浏览器失败（{e}），请手动复制上面的 URL 到浏览器打开。");
        }
    }

    let state = Arc::new(AppState {
        config: cfg,
        out_dir,
        token,
        local_port,
        inner: Mutex::new(InnerState {
            running_id: None,
            jobs: Vec::new(),
            input_hashes: HashMap::new(),
        }),
    });

    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let st = Arc::clone(&state);
                thread::spawn(move || {
                    handle_connection(stream, st);
                });
            }
            Err(e) => {
                eprintln!("serve: 接受连接失败：{e}");
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    Ok(ExitCode::from(0))
}

fn lock_inner<'a>(state: &'a AppState) -> std::sync::MutexGuard<'a, InnerState> {
    state.inner.lock().unwrap_or_else(|e| e.into_inner())
}

fn handle_connection(mut stream: TcpStream, state: Arc<AppState>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(180)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(120)));
    let _ = stream.set_nodelay(true);

    let req = match read_request(&mut stream) {
        Ok(r) => r,
        Err(HeaderReadError::TooLarge) => {
            send_status_json(&mut stream, 431, "请求头过大（上限 64 KiB）");
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        Err(HeaderReadError::Bad) => {
            send_status_json(
                &mut stream,
                400,
                "非法 HTTP 请求（不支持 Transfer-Encoding / 重复 Content-Length / 折行头）",
            );
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        Err(HeaderReadError::Io) => return,
    };

    if state.config.bind.is_loopback() {
        let host_ok = req
            .header("host")
            .is_some_and(|h| is_allowed_host(h, state.local_port));
        if !host_ok {
            send_status_json(&mut stream, 403, "拒绝非本机 Host 请求（防 DNS rebinding）");
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
    }

    if req.method == "OPTIONS" {
        send_status_json(&mut stream, 403, "本服务不开放跨源访问");
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }

    if req.method == "GET" && req.raw_path == "/api/health" {
        send_json(
            &mut stream,
            200,
            "OK",
            &serde_json::json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }),
        );
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }

    let header_token_ok = req
        .header("x-bh-token")
        .is_some_and(|t| t == state.token.as_str());
    let query_token_ok = req.query.get("t").is_some_and(|t| t == &state.token);
    let cookie_token_ok = req.cookie_token().is_some_and(|t| t == state.token);
    if !(header_token_ok || query_token_ok || cookie_token_ok) {
        if req.raw_path.starts_with("/api/") {
            send_status_json(&mut stream, 401, "缺少或无效的访问 token");
        } else {
            send_bytes(
                &mut stream,
                401,
                "Unauthorized",
                "text/html; charset=utf-8",
                &[],
                UNAUTHORIZED_HTML.as_bytes(),
            );
        }
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }

    if matches!(req.method.as_str(), "POST" | "DELETE") {
        if !header_token_ok {
            send_status_json(
                &mut stream,
                403,
                "POST/DELETE 必须携带有效的 X-BH-Token 请求头",
            );
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        if let Some(origin) = req.header("origin") {
            if !is_allowed_origin(origin, state.local_port) {
                send_status_json(&mut stream, 403, "拒绝跨站 Origin 的提交");
                let _ = stream.shutdown(Shutdown::Both);
                return;
            }
        }
    }

    route_request(&mut stream, &req, &state);
    let _ = stream.shutdown(Shutdown::Both);
}

fn route_request(stream: &mut TcpStream, req: &HttpRequest, state: &Arc<AppState>) {
    match (req.method.as_str(), req.raw_path.as_str()) {
        ("GET", "/") => {
            let html = render_upload_page(state);
            let cookie_val = format!(
                "{COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Strict",
                state.token
            );
            send_html(stream, &html, &[("Set-Cookie", &cookie_val)]);
            return;
        }
        ("GET", "/watch-pending") => {
            send_html(stream, PENDING_HTML, &[]);
            return;
        }
        ("GET", "/app") => {
            let html = render_workbench_page(state);
            let cookie_val = format!(
                "{COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Strict",
                state.token
            );
            send_html(stream, &html, &[("Set-Cookie", &cookie_val)]);
            return;
        }
        ("GET", "/api/history") => {
            handle_history(stream, state);
            return;
        }
        ("GET", "/api/duplicates") => {
            handle_duplicates(stream, req, state);
            return;
        }
        ("POST", "/api/uploads") => {
            handle_upload(stream, req, state);
            return;
        }
        ("POST", "/api/jobs") => {
            handle_start_job(stream, req, state);
            return;
        }
        ("GET", "/api/jobs") => {
            let now = now_millis();
            let inner = lock_inner(state);
            let jobs: Vec<serde_json::Value> =
                inner.jobs.iter().take(50).map(|j| j.to_json(now)).collect();
            let running = inner.running_id.clone();
            let keep = state.config.keep_cases;
            drop(inner);
            send_json(
                stream,
                200,
                "OK",
                &serde_json::json!({
                    "running": running,
                    "jobs": jobs,
                    "keep": keep,
                    "max_upload_mb": state.config.max_upload_bytes / (1024 * 1024),
                }),
            );
            return;
        }
        _ => {}
    }

    if req.method == "POST" {
        if let Some(id) = req.raw_path.strip_prefix("/api/jobs/") {
            if let Some(id) = id.strip_suffix("/reupload") {
                handle_reupload(stream, id, state);
                return;
            }
        }
    }

    if req.method == "DELETE" {
        if let Some(id) = req.raw_path.strip_prefix("/api/jobs/") {
            handle_delete_job(stream, id, state);
            return;
        }
        if let Some(id) = req.raw_path.strip_prefix("/api/uploads/") {
            handle_delete_upload(stream, id, state);
            return;
        }
    }

    if req.method == "GET" {
        if let Some(id) = req.raw_path.strip_prefix("/watch/") {
            if is_valid_job_id(id) {
                let html = render_watch_page(id, state);
                send_html(stream, &html, &[]);
            } else {
                send_status_json(stream, 404, "无效的任务 ID");
            }
            return;
        }
        if let Some(id) = req.raw_path.strip_prefix("/api/jobs/") {
            handle_job_status(stream, id, state);
            return;
        }
        if let Some(rest) = req.raw_path.strip_prefix("/cases/") {
            handle_report_file(stream, rest, req, state);
            return;
        }
    }

    if matches!(
        req.raw_path.as_str(),
        "/" | "/app" | "/api/uploads" | "/api/jobs" | "/api/history" | "/api/duplicates" | "/watch-pending"
    ) {
        send_status_json(stream, 405, "该路径不支持此 HTTP 方法");
    } else {
        send_status_json(stream, 404, "路径不存在");
    }
}

fn handle_upload(stream: &mut TcpStream, req: &HttpRequest, state: &AppState) {
    let Some(len) = req.content_length else {
        send_status_json(stream, 411, "上传文件必须提供 Content-Length");
        return;
    };
    if len == 0 {
        send_status_json(stream, 400, "上传文件为空（0 字节）");
        return;
    }
    if len > state.config.max_upload_bytes {
        send_status_json(
            stream,
            413,
            format!(
                "文件大小 {:.1} MiB 超过单文件上限 {} MiB",
                len as f64 / (1024.0 * 1024.0),
                state.config.max_upload_bytes / (1024 * 1024)
            ),
        );
        return;
    }

    let raw_name = req
        .query
        .get("name")
        .cloned()
        .unwrap_or_else(|| "bugreport.zip".to_string());
    let display_name = sanitize_client_filename(&raw_name).replace(':', "_");

    let uploads_root = state.out_dir.join("_uploads");
    if let Err(e) = fs::create_dir_all(&uploads_root) {
        send_status_json(stream, 500, format!("无法创建上传暂存目录：{e}"));
        return;
    }
    let mut upload_id = format!("u{}", random_hex(8));
    let mut up_dir = uploads_root.join(&upload_id);
    for _ in 0..3 {
        if !up_dir.exists() {
            break;
        }
        upload_id = format!("u{}", random_hex(8));
        up_dir = uploads_root.join(&upload_id);
    }
    if let Err(e) = fs::create_dir(&up_dir) {
        send_status_json(stream, 500, format!("创建上传暂存目录失败：{e}"));
        return;
    }

    let part_path = up_dir.join("payload.part");
    let final_path = up_dir.join("payload");
    let stream_result: io::Result<[u8; 32]> = (|| {
        let mut out_file = File::create(&part_path)?;
        let mut reader = BodyReader {
            prefix: &req.initial_body,
            pos: 0,
            stream: &mut *stream,
        };
        let mut hasher = Sha256::new();
        let mut remaining = len;
        let mut buf = vec![0u8; 64 * 1024];
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            let n = reader.read(&mut buf[..want])?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "客户端连接提前结束，上传不完整",
                ));
            }
            out_file.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            remaining -= n as u64;
        }
        out_file.flush()?;
        drop(out_file);
        let digest: [u8; 32] = hasher.finalize().into();
        Ok(digest)
    })();

    let digest = match stream_result {
        Ok(d) => d,
        Err(_) => {
            let _ = fs::remove_dir_all(&up_dir);
            return;
        }
    };
    if fs::rename(&part_path, &final_path).is_err() {
        let _ = fs::remove_dir_all(&up_dir);
        send_status_json(stream, 500, "保存上传文件失败");
        return;
    }
    let mut sha_hex = String::with_capacity(64);
    for b in digest {
        sha_hex.push_str(&format!("{b:02x}"));
    }
    let meta = serde_json::json!({
        "name": display_name,
        "size": len,
        "sha256": sha_hex,
    });
    let _ = fs::write(
        up_dir.join("meta.json"),
        serde_json::to_vec(&meta).unwrap_or_default(),
    );

    send_json(
        stream,
        201,
        "Created",
        &serde_json::json!({
            "upload_id": upload_id,
            "size": len,
            "name": display_name,
            "sha256": sha_hex,
        }),
    );
}

fn upload_payload_path(state: &AppState, id: &str) -> Option<PathBuf> {
    if !is_valid_upload_id(id) {
        return None;
    }
    let p = state.out_dir.join("_uploads").join(id).join("payload");
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

fn upload_display_name(state: &AppState, id: &str) -> String {
    let meta_path = state.out_dir.join("_uploads").join(id).join("meta.json");
    fs::read(meta_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
        .unwrap_or_else(|| "upload".to_string())
}

fn safe_ext(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        ".zip"
    } else if lower.ends_with(".txt") {
        ".txt"
    } else {
        ".bin"
    }
}

type StagedInputs = (PathBuf, Option<PathBuf>, Option<PathBuf>, Vec<PathBuf>);

fn safe_main_fs_name(orig: &str) -> String {
    let base = orig.rsplit(['/', '\\']).next().unwrap_or(orig);
    let mut cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "_");
    }
    let trimmed = cleaned.trim_matches(['.', '_']).to_string();
    let mut name = if trimmed.is_empty() {
        format!("bugreport{}", safe_ext(orig))
    } else {
        trimmed
    };
    let first_seg = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(first_seg.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (first_seg.len() == 4
            && (first_seg.starts_with("COM") || first_seg.starts_with("LPT"))
            && matches!(first_seg.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        name = format!("f_{name}");
    }
    name
}

fn copy_into_dir(src: &Path, dst_dir: &Path, file_name: &str) -> io::Result<PathBuf> {
    let dst = dst_dir.join(file_name);
    fs::copy(src, &dst)?;
    Ok(dst)
}

fn job_slug_from_source_name(source_name: &str) -> String {
    let base = source_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(source_name);
    let stem = Path::new(base)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| base.to_string());
    let stem_trimmed = stem.trim();
    let lower = stem_trimmed.to_ascii_lowercase();
    let without_prefix = if let Some(rest) = lower.strip_prefix("bugreport-") {
        &stem_trimmed[stem_trimmed.len() - rest.len()..]
    } else if let Some(rest) = lower.strip_prefix("bugreport_") {
        &stem_trimmed[stem_trimmed.len() - rest.len()..]
    } else {
        stem_trimmed
    };

    let mut slug = String::with_capacity(20);
    let mut last_underscore = true;
    for b in without_prefix.bytes() {
        if slug.len() >= 20 {
            break;
        }
        let ch = if b.is_ascii_alphanumeric() { b } else { b'_' };
        if ch == b'_' {
            if last_underscore {
                continue;
            }
            last_underscore = true;
        } else {
            last_underscore = false;
        }
        slug.push(ch as char);
    }
    let trimmed = slug.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "report".to_string()
    } else {
        trimmed
    }
}

fn new_job_id(out_dir: &Path, source_name: &str) -> String {
    let slug = job_slug_from_source_name(source_name);
    for _ in 0..32 {
        let rand_suffix: u32 = {
            let h = random_hex(4);
            u32::from_str_radix(&h, 16).unwrap_or(0) % 1_000_000
        };
        let cand = format!("job-{}-{rand_suffix:06}-{slug}", now_millis());
        if !out_dir.join(&cand).exists() {
            return cand;
        }
    }
    format!(
        "job-{}-{:06}-{slug}",
        now_millis(),
        (now_millis() % 1_000_000) as u32
    )
}

fn opt_id(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn handle_start_job(stream: &mut TcpStream, req: &HttpRequest, state: &Arc<AppState>) {
    let Some(len) = req.content_length else {
        send_status_json(stream, 411, "POST JSON 需要 Content-Length");
        return;
    };
    if len == 0 || len > MAX_JOB_JSON_BYTES {
        send_status_json(stream, 400, "任务请求 JSON 大小须在 1..=65536 字节之间");
        return;
    }
    let mut body_bytes = Vec::with_capacity(len as usize);
    {
        let mut reader = BodyReader {
            prefix: &req.initial_body,
            pos: 0,
            stream: &mut *stream,
        };
        let mut remaining = len;
        let mut chunk = [0u8; 8192];
        while remaining > 0 {
            let want = remaining.min(chunk.len() as u64) as usize;
            match reader.read(&mut chunk[..want]) {
                Ok(0) | Err(_) => {
                    send_status_json(stream, 400, "读取任务 JSON 请求体不完整");
                    return;
                }
                Ok(n) => {
                    body_bytes.extend_from_slice(&chunk[..n]);
                    remaining -= n as u64;
                }
            }
        }
    }
    let body: StartJobBody = match serde_json::from_slice(&body_bytes) {
        Ok(b) => b,
        Err(e) => {
            send_status_json(stream, 400, format!("任务 JSON 解析失败：{e}"));
            return;
        }
    };

    let extra_ids: Vec<String> = body
        .extra_uploads
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if extra_ids.len() > MAX_EXTRA_UPLOADS {
        send_status_json(
            stream,
            400,
            format!(
                "额外快照最多 {MAX_EXTRA_UPLOADS} 个（含主输入总数 ≤ {}）",
                MAX_EXTRA_UPLOADS + 1
            ),
        );
        return;
    }
    if !is_valid_upload_id(&body.main_upload)
        || upload_payload_path(state, &body.main_upload).is_none()
    {
        send_status_json(
            stream,
            400,
            "主 bugreport 上传文件不存在或 upload_id 无效，请重新上传",
        );
        return;
    }
    let mut staging_ids: Vec<String> = vec![body.main_upload.clone()];
    if let Some(pm) = opt_id(&body.pm_upload) {
        if upload_payload_path(state, pm).is_none() {
            send_status_json(stream, 400, "Power Monitor 上传文件无效，请重新上传");
            return;
        }
        staging_ids.push(pm.to_string());
    }
    let kt_ref = opt_id(&body.kt_upload);
    if let Some(kt) = kt_ref {
        if upload_payload_path(state, kt).is_none() {
            send_status_json(stream, 400, "Kernel Trace 上传文件无效，请重新上传");
            return;
        }
        staging_ids.push(kt.to_string());
    }
    for id in &extra_ids {
        if upload_payload_path(state, id).is_none() {
            send_status_json(stream, 400, "额外快照上传文件无效，请重新上传");
            return;
        }
        staging_ids.push(id.clone());
    }

    let kdev_clean = body.kdev.as_deref().map(str::trim).map(str::to_string);
    if kt_ref.is_some() != kdev_clean.as_deref().is_some_and(|s| !s.is_empty()) {
        send_status_json(
            stream,
            400,
            "Kernel Trace 与 Kernel Device 必须成对提供（或都不填）",
        );
        return;
    }

    let main_src = upload_payload_path(state, &body.main_upload).unwrap();
    let main_orig_name = upload_display_name(state, &body.main_upload);

    let job_id = new_job_id(&state.out_dir, &main_orig_name);
    let job_dir = state.out_dir.join(&job_id);
    let input_dir = job_dir.join("input");
    if let Err(e) = fs::create_dir_all(&input_dir) {
        send_status_json(stream, 500, format!("创建任务目录失败：{e}"));
        return;
    }

    let staged: io::Result<StagedInputs> = (|| {
        let main_dst = copy_into_dir(&main_src, &input_dir, &safe_main_fs_name(&main_orig_name))?;
        let mut pm_dst = None;
        let mut kt_dst = None;
        if let Some(pm) = opt_id(&body.pm_upload) {
            let nm = upload_display_name(state, pm);
            pm_dst = Some(copy_into_dir(
                &upload_payload_path(state, pm).unwrap(),
                &input_dir,
                &format!("pm_input{}", safe_ext(&nm)),
            )?);
        }
        if let Some(kt) = kt_ref {
            kt_dst = Some(copy_into_dir(
                &upload_payload_path(state, kt).unwrap(),
                &input_dir,
                &format!("kt_input{}", safe_ext(&upload_display_name(state, kt))),
            )?);
        }
        let mut snap_dsts = Vec::new();
        for (idx, id) in extra_ids.iter().enumerate() {
            let nm = upload_display_name(state, id);
            snap_dsts.push(copy_into_dir(
                &upload_payload_path(state, id).unwrap(),
                &input_dir,
                &format!("snap_{idx}{}", safe_ext(&nm)),
            )?);
        }
        Ok((main_dst, pm_dst, kt_dst, snap_dsts))
    })();

    let (main_dst, pm_dst, kt_dst, snap_dsts) = match staged {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_dir_all(&job_dir);
            send_status_json(stream, 500, format!("整理上传文件到任务目录失败：{e}"));
            return;
        }
    };

    let opts = ReportOptions {
        input: main_dst,
        out_dir: Some(job_dir.clone()),
        open: false,
        timezone: body.timezone.filter(|s| !s.trim().is_empty()),
        display_timezone: None,
        sample_origin: body.sample_origin.filter(|s| !s.trim().is_empty()),
        extra_snapshots: snap_dsts,
        power_monitor: pm_dst,
        kernel_trace: kt_dst,
        kernel_device: kdev_clean.filter(|s| !s.is_empty()),
        no_vendor: body.vendor == Some(false),
        legacy_ui: false,
        max_entries: None,
        max_uncompressed_mb: state.config.max_uncompressed_mb,
    };

    {
        let mut inner = lock_inner(state);
        if let Some(running) = inner.running_id.clone() {
            drop(inner);
            let _ = fs::remove_dir_all(&job_dir);
            send_json(
                stream,
                409,
                "Conflict",
                &serde_json::json!({
                    "error": format!("已有任务 {running} 正在分析，请等它完成后再提交（可稍后在下方任务列表中打开结果）"),
                    "running_job": running,
                }),
            );
            return;
        }
        inner.running_id = Some(job_id.clone());
        inner.jobs.insert(
            0,
            JobRecord {
                id: job_id.clone(),
                filename: main_orig_name,
                status: "running".to_string(),
                stage: "queued".to_string(),
                detail: "任务已创建，准备开始分析".to_string(),
                report_url: None,
                download_url: None,
                error: None,
                notes: Vec::new(),
                vendor_warnings: Vec::new(),
                vendor_applied: false,
                record_count: 0,
                parse: String::new(),
                html_sha256: String::new(),
                started_ms: now_millis(),
                elapsed_ms: None,
            },
        );
        if inner.jobs.len() > 200 {
            inner.jobs.truncate(200);
        }
    }

    for sid in &staging_ids {
        if is_valid_upload_id(sid) {
            let _ = fs::remove_dir_all(state.out_dir.join("_uploads").join(sid));
        }
    }

    let st = Arc::clone(state);
    let jid = job_id.clone();
    thread::spawn(move || run_job_worker(st, jid, opts));

    send_json(
        stream,
        202,
        "Accepted",
        &serde_json::json!({
            "job_id": job_id,
            "status": "running",
            "watch_url": format!("/watch/{job_id}"),
        }),
    );
}

fn run_job_worker(state: Arc<AppState>, job_id: String, opts: ReportOptions) {
    let start = Instant::now();
    let cb_state = Arc::clone(&state);
    let cb_id = job_id.clone();
    let progress = move |stage: &str, detail: &str| {
        let mut inner = lock_inner(&cb_state);
        if let Some(j) = inner.jobs.iter_mut().find(|j| j.id == cb_id) {
            j.stage = stage.to_string();
            j.detail = detail.to_string();
        }
    };

    let result = run_report_pipeline(&opts, Some(&progress));
    let elapsed_ms = start.elapsed().as_millis() as u64;
    let mut disk_summary = serde_json::Value::Null;

    {
        let mut inner = lock_inner(&state);
        if let Some(j) = inner.jobs.iter_mut().find(|j| j.id == job_id) {
            let display_name = j.filename.clone();
            j.elapsed_ms = Some(elapsed_ms);
            match &result {
                Ok(o) => {
                    j.status = "done".to_string();
                    j.stage = "done".to_string();
                    j.detail = "报告生成完成".to_string();
                    j.report_url = Some(format!("/cases/{job_id}/report.html"));
                    j.download_url = Some(format!("/cases/{job_id}/report.html?download=1"));
                    j.notes = o.notes.clone();
                    j.vendor_warnings = o.vendor_warnings.clone();
                    j.vendor_applied = o.vendor_applied;
                    j.record_count = o.record_count;
                    j.parse = o.parse.clone();
                    j.html_sha256 = o.html_sha256.clone();
                    disk_summary = serde_json::json!({
                        "job_id": job_id,
                        "filename": display_name,
                        "status": "done",
                        "record_count": o.record_count,
                        "source_id": o.source_id,
                        "parse": o.parse,
                        "vendor_applied": o.vendor_applied,
                        "vendor_warnings": o.vendor_warnings,
                        "notes": o.notes,
                        "html_sha256": o.html_sha256,
                        "elapsed_ms": elapsed_ms,
                    });
                }
                Err(pe) => {
                    j.status = "error".to_string();
                    j.stage = "error".to_string();
                    j.detail = "分析未完成".to_string();
                    j.error = Some(pe.message.clone());
                    disk_summary = serde_json::json!({
                        "job_id": job_id,
                        "filename": display_name,
                        "status": "error",
                        "error": pe.message,
                        "code": pe.code,
                        "elapsed_ms": elapsed_ms,
                    });
                }
            }
        }
        if inner.running_id.as_deref() == Some(job_id.as_str()) {
            inner.running_id = None;
        }
    }

    if let Ok(o) = &result {
        eprintln!(
            "[serve] 任务 {job_id} 完成：record_count={} parse={} vendor={} 报告={}（{} ms）",
            o.record_count,
            o.parse,
            o.vendor_applied,
            o.report_path.display(),
            elapsed_ms
        );
    } else if let Err(pe) = &result {
        eprintln!(
            "[serve] 任务 {job_id} 失败：{}（{} ms）",
            pe.message, elapsed_ms
        );
    }

    let _ = fs::write(
        state.out_dir.join(&job_id).join("job-result.json"),
        serde_json::to_vec_pretty(&disk_summary).unwrap_or_default(),
    );
    cleanup_old_jobs(&state.out_dir, state.config.keep_cases, &job_id);
    cleanup_stale_uploads(&state.out_dir);
}

fn cleanup_old_jobs(out_dir: &Path, keep: usize, protect_id: &str) {
    if keep == 0 {
        return;
    }
    let Ok(rd) = fs::read_dir(out_dir) else {
        return;
    };
    let mut dirs: Vec<(SystemTime, PathBuf, String)> = Vec::new();
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        if !is_valid_job_id(&name) || name == protect_id {
            continue;
        }
        let Ok(ft) = ent.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let mt = ent
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(UNIX_EPOCH);
        dirs.push((mt, ent.path(), name));
    }
    dirs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.2.cmp(&a.2)));
    let keep_others = keep.saturating_sub(1);
    for (_, path, _) in dirs.into_iter().skip(keep_others) {
        let _ = fs::remove_dir_all(path);
    }
}

fn cleanup_stale_uploads(out_dir: &Path) {
    let uploads_root = out_dir.join("_uploads");
    let Ok(rd) = fs::read_dir(&uploads_root) else {
        return;
    };
    let cutoff = Duration::from_secs(3600);
    let now = SystemTime::now();
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        if !is_valid_upload_id(&name) {
            continue;
        }
        if let Ok(meta) = ent.metadata().and_then(|m| m.modified()) {
            if now
                .duration_since(meta)
                .map(|d| d > cutoff)
                .unwrap_or(false)
            {
                let _ = fs::remove_dir_all(ent.path());
            }
        }
    }
}

fn delete_job(state: &AppState, id: &str) -> Result<(), (u16, String)> {
    if !is_valid_job_id(id) {
        return Err((404, "无效的任务 ID".to_string()));
    }
    let known = {
        let inner = lock_inner(state);
        if inner.running_id.as_deref() == Some(id)
            || inner
                .jobs
                .iter()
                .any(|j| j.id == id && j.status == "running")
        {
            return Err((409, "正在运行或排队的任务不能删除".to_string()));
        }
        inner.jobs.iter().any(|j| j.id == id)
    };

    let job_dir = state.out_dir.join(id);
    let dir_exists = match fs::symlink_metadata(&job_dir) {
        Ok(meta) => {
            let ft = meta.file_type();
            if ft.is_symlink() || !ft.is_dir() {
                return Err((400, "任务路径不是安全的报告目录，拒绝删除".to_string()));
            }
            true
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err((500, format!("无法检查任务目录：{e}"))),
    };
    if !known && !dir_exists {
        return Err((404, "未找到该任务（可能已被删除或自动清理）".to_string()));
    }
    if dir_exists {
        match fs::remove_dir_all(&job_dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err((500, format!("删除任务目录失败：{e}"))),
        }
    }

    lock_inner(state).jobs.retain(|j| j.id != id);
    Ok(())
}

fn handle_delete_job(stream: &mut TcpStream, id: &str, state: &AppState) {
    match delete_job(state, id) {
        Ok(()) => send_json(
            stream,
            200,
            "OK",
            &serde_json::json!({ "job_id": id, "status": "deleted" }),
        ),
        Err((status, message)) => send_status_json(stream, status, message),
    }
}

fn handle_delete_upload(stream: &mut TcpStream, id: &str, state: &AppState) {
    match delete_upload(state, id) {
        Ok(()) => send_json(
            stream,
            200,
            "OK",
            &serde_json::json!({ "upload_id": id, "status": "deleted" }),
        ),
        Err((status, message)) => send_status_json(stream, status, message),
    }
}

fn handle_reupload(stream: &mut TcpStream, id: &str, state: &AppState) {
    match prepare_reupload(state, id) {
        Ok(v) => send_json(stream, 201, "Created", &v),
        Err((status, message)) => send_status_json(stream, status, message),
    }
}

fn handle_history(stream: &mut TcpStream, state: &AppState) {
    let now = now_millis();
    let inner = lock_inner(state);
    let jobs = collect_history(&state.out_dir, &inner, now);
    let running = inner.running_id.clone();
    let keep = state.config.keep_cases;
    let max_upload_mb = state.config.max_upload_bytes / (1024 * 1024);
    drop(inner);
    send_json(
        stream,
        200,
        "OK",
        &serde_json::json!({
            "running": running,
            "jobs": jobs,
            "keep": keep,
            "max_upload_mb": max_upload_mb,
        }),
    );
}

fn handle_duplicates(stream: &mut TcpStream, req: &HttpRequest, state: &AppState) {
    let raw = req
        .query
        .get("sha256")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if raw.len() != 64 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        send_status_json(stream, 400, "sha256 需为 64 位十六进制摘要");
        return;
    }
    let matches = find_duplicate_jobs(state, &raw);
    send_json(
        stream,
        200,
        "OK",
        &serde_json::json!({ "sha256": raw, "matches": matches }),
    );
}

fn handle_job_status(stream: &mut TcpStream, id: &str, state: &AppState) {
    if !is_valid_job_id(id) {
        send_status_json(stream, 404, "无效的任务 ID");
        return;
    }
    let now = now_millis();
    {
        let inner = lock_inner(state);
        if let Some(j) = inner.jobs.iter().find(|j| j.id == id) {
            let v = j.to_json(now);
            drop(inner);
            send_json(stream, 200, "OK", &v);
            return;
        }
    }
    let report_path = state
        .out_dir
        .join(id)
        .join("html")
        .join(bh_output::HTML_REPORT_FILE);
    if report_path.is_file() {
        let summary = fs::read(state.out_dir.join(id).join("job-result.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        send_json(
            stream,
            200,
            "OK",
            &serde_json::json!({
                "job_id": id,
                "filename": "历史报告（服务重启后恢复索引）",
                "status": "done",
                "stage": "done",
                "detail": "报告文件已在磁盘上就绪",
                "report_url": format!("/cases/{id}/report.html"),
                "download_url": format!("/cases/{id}/report.html?download=1"),
                "error": serde_json::Value::Null,
                "notes": summary.get("notes").cloned().unwrap_or_else(|| serde_json::json!([])),
                "vendor_warnings": summary.get("vendor_warnings").cloned().unwrap_or_else(|| serde_json::json!([])),
                "vendor_applied": summary.get("vendor_applied").and_then(|v| v.as_bool()).unwrap_or(false),
                "record_count": summary.get("record_count").and_then(|v| v.as_u64()).unwrap_or(0),
                "parse": summary.get("parse").and_then(|v| v.as_str()).unwrap_or(""),
                "html_sha256": summary.get("html_sha256").and_then(|v| v.as_str()).unwrap_or(""),
                "elapsed_ms": summary.get("elapsed_ms").and_then(|v| v.as_u64()).unwrap_or(0),
            }),
        );
        return;
    }
    send_status_json(stream, 404, "未找到该任务（可能已被自动清理）");
}

fn job_id_timestamp_ms(id: &str) -> u64 {
    id.split('-')
        .nth(1)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
}

fn main_input_in_job_dir(job_dir: &Path) -> Option<PathBuf> {
    let rd = fs::read_dir(job_dir.join("input")).ok()?;
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| {
            let n = p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            !(n.starts_with("pm_input") || n.starts_with("kt_input") || n.starts_with("snap_"))
        })
        .collect();
    files.sort();
    files.into_iter().next()
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn sha256_file_hex(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex_encode(&hasher.finalize()))
}

/// 把磁盘上的单个 `job-*` 任务目录还原成与 `JobRecord::to_json` 同形的条目。
/// 与 macOS 外壳 `JobItem.fromDisk` 保持同一字段口径；`job-result.json` 缺少 `filename`
/// （旧版本任务）时回退为 input 目录里的主输入文件名。
fn disk_job_record(out_dir: &Path, id: &str) -> Option<serde_json::Value> {
    let job_dir = out_dir.join(id);
    for ancestor in [out_dir, job_dir.as_path()] {
        let meta = fs::symlink_metadata(ancestor).ok()?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return None;
        }
    }
    let result_path = job_dir.join("job-result.json");
    let html_path = job_dir
        .join("html")
        .join(bh_output::HTML_REPORT_FILE);
    let has_result = result_path.is_file();
    let has_html = html_path.is_file();
    if !has_result && !has_html {
        return None;
    }
    let summary: serde_json::Value = if has_result {
        fs::read(&result_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(serde_json::Value::Null)
    } else {
        serde_json::Value::Null
    };
    let status = summary
        .get("status")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if has_html {
                "done".to_string()
            } else {
                "error".to_string()
            }
        });
    let filename = summary
        .get("filename")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            main_input_in_job_dir(&job_dir)
                .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
        })
        .unwrap_or_else(|| id.to_string());
    let date_path = if has_html { &html_path } else { &result_path };
    let date_ms = fs::metadata(date_path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let report_url = if has_html {
        serde_json::json!(format!("/cases/{id}/report.html"))
    } else {
        serde_json::Value::Null
    };
    let download_url = if has_html {
        serde_json::json!(format!("/cases/{id}/report.html?download=1"))
    } else {
        serde_json::Value::Null
    };
    Some(serde_json::json!({
        "job_id": id,
        "filename": filename,
        "status": status,
        "stage": if status == "done" { "done".to_string() } else { status.clone() },
        "detail": "",
        "report_url": report_url,
        "download_url": download_url,
        "error": summary.get("error").cloned().unwrap_or(serde_json::Value::Null),
        "notes": summary.get("notes").cloned().unwrap_or_else(|| serde_json::json!([])),
        "vendor_warnings": summary.get("vendor_warnings").cloned().unwrap_or_else(|| serde_json::json!([])),
        "vendor_applied": summary.get("vendor_applied").and_then(|v| v.as_bool()).unwrap_or(false),
        "record_count": summary.get("record_count").and_then(|v| v.as_u64()).unwrap_or(0),
        "parse": summary.get("parse").and_then(|v| v.as_str()).unwrap_or(""),
        "html_sha256": summary.get("html_sha256").and_then(|v| v.as_str()).unwrap_or(""),
        "elapsed_ms": summary.get("elapsed_ms").and_then(|v| v.as_u64()).unwrap_or(0),
        "date_ms": date_ms,
    }))
}

/// 历史列表 = 磁盘 `job-*` 目录 + 本次会话内存任务（内存条目覆盖同 id 的磁盘条目）。
fn collect_history(out_dir: &Path, inner: &InnerState, now_ms: u64) -> Vec<serde_json::Value> {
    let mut items: HashMap<String, (u64, u64, serde_json::Value)> = HashMap::new();
    if let Ok(rd) = fs::read_dir(out_dir) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            if !is_valid_job_id(&name) {
                continue;
            }
            if let Some(v) = disk_job_record(out_dir, &name) {
                let ts = job_id_timestamp_ms(&name);
                let date_ms = v.get("date_ms").and_then(|x| x.as_u64()).unwrap_or(0);
                items.insert(name, (ts, date_ms, v));
            }
        }
    }
    for j in &inner.jobs {
        if !(j.status == "done" || j.status == "running" || j.error.is_some()) {
            continue;
        }
        let mut v = j.to_json(now_ms);
        v["date_ms"] = serde_json::json!(j.started_ms);
        let ts = job_id_timestamp_ms(&j.id);
        items.insert(j.id.clone(), (ts, j.started_ms, v));
    }
    let mut list: Vec<(u64, u64, serde_json::Value)> = items.into_values().collect();
    list.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    list.into_iter().take(100).map(|(_, _, v)| v).collect()
}

/// 在已完成任务里找主输入文件 SHA256 相同的报告，哈希按 job id 缓存在内存里。
fn find_duplicate_jobs(state: &AppState, target_sha: &str) -> Vec<serde_json::Value> {
    let mut hashes = std::mem::take(&mut lock_inner(state).input_hashes);
    let mut matches: Vec<(u64, u64, serde_json::Value)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(&state.out_dir) {
        for ent in rd.flatten() {
            let id = ent.file_name().to_string_lossy().into_owned();
            if !is_valid_job_id(&id) {
                continue;
            }
            let Some(v) = disk_job_record(&state.out_dir, &id) else {
                continue;
            };
            if v.get("status").and_then(|s| s.as_str()) != Some("done")
                || v.get("report_url").map(|u| u.is_null()).unwrap_or(true)
            {
                continue;
            }
            seen.push(id.clone());
            let hash = match hashes.get(&id) {
                Some(h) => Some(h.clone()),
                None => main_input_in_job_dir(&state.out_dir.join(&id))
                    .and_then(|p| sha256_file_hex(&p))
                    .inspect(|h| {
                        hashes.insert(id.clone(), h.clone());
                    }),
            };
            if hash.as_deref() == Some(target_sha) {
                let ts = job_id_timestamp_ms(&id);
                let date_ms = v.get("date_ms").and_then(|x| x.as_u64()).unwrap_or(0);
                matches.push((ts, date_ms, v));
            }
        }
    }
    hashes.retain(|k, _| seen.iter().any(|s| s == k));
    lock_inner(state).input_hashes = hashes;
    matches.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    matches.into_iter().map(|(_, _, v)| v).collect()
}

fn delete_upload(state: &AppState, id: &str) -> Result<(), (u16, String)> {
    if !is_valid_upload_id(id) {
        return Err((404, "无效的上传 ID".to_string()));
    }
    let dir = state.out_dir.join("_uploads").join(id);
    match fs::symlink_metadata(&dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err((400, "上传暂存路径不安全，拒绝删除".to_string()));
            }
            fs::remove_dir_all(&dir).map_err(|e| (500, format!("删除上传暂存失败：{e}")))?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err((500, format!("无法检查上传目录：{e}"))),
    }
    Ok(())
}

/// 失败任务重试：把任务目录里保留的主输入重新做成一个 upload，供客户端再次提交 `POST /api/jobs`。
fn prepare_reupload(state: &AppState, id: &str) -> Result<serde_json::Value, (u16, String)> {
    if !is_valid_job_id(id) {
        return Err((404, "无效的任务 ID".to_string()));
    }
    let job_dir = state.out_dir.join(id);
    let meta = fs::symlink_metadata(&job_dir)
        .map_err(|_| (404, "未找到该任务目录（可能已被删除或自动清理）".to_string()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err((400, "任务路径不安全".to_string()));
    }
    let main = main_input_in_job_dir(&job_dir)
        .ok_or_else(|| (404, "该任务缺少可重试的输入文件".to_string()))?;
    let display = fs::read(job_dir.join("job-result.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| {
            v.get("filename")
                .and_then(|f| f.as_str())
                .map(str::to_string)
        })
        .or_else(|| {
            main.file_name()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| id.to_string());

    let uploads_root = state.out_dir.join("_uploads");
    fs::create_dir_all(&uploads_root)
        .map_err(|e| (500, format!("无法创建上传暂存目录：{e}")))?;
    let mut upload_id = format!("u{}", random_hex(8));
    let mut up_dir = uploads_root.join(&upload_id);
    for _ in 0..3 {
        if !up_dir.exists() {
            break;
        }
        upload_id = format!("u{}", random_hex(8));
        up_dir = uploads_root.join(&upload_id);
    }
    fs::create_dir(&up_dir).map_err(|e| (500, format!("创建上传暂存目录失败：{e}")))?;
    let final_path = up_dir.join("payload");
    let copied: io::Result<(u64, [u8; 32])> = (|| {
        let mut src = File::open(&main)?;
        let mut dst = File::create(&final_path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut size = 0u64;
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            size += n as u64;
        }
        dst.flush()?;
        Ok((size, hasher.finalize().into()))
    })();
    let (size, digest) = match copied {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_dir_all(&up_dir);
            return Err((500, format!("复制任务输入文件失败：{e}")));
        }
    };
    let sha_hex = hex_encode(&digest);
    let meta = serde_json::json!({ "name": display, "size": size, "sha256": sha_hex });
    let _ = fs::write(
        up_dir.join("meta.json"),
        serde_json::to_vec(&meta).unwrap_or_default(),
    );
    Ok(serde_json::json!({
        "upload_id": upload_id,
        "size": size,
        "name": display,
        "sha256": sha_hex,
    }))
}

fn handle_report_file(stream: &mut TcpStream, rest: &str, req: &HttpRequest, state: &AppState) {
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() != 2 || parts[1] != bh_output::HTML_REPORT_FILE || !is_valid_job_id(parts[0]) {
        send_status_json(stream, 404, "报告路径无效");
        return;
    }
    let path = state
        .out_dir
        .join(parts[0])
        .join("html")
        .join(bh_output::HTML_REPORT_FILE);
    let Ok(mut f) = File::open(&path) else {
        send_status_json(stream, 404, "报告文件不存在或尚未生成");
        return;
    };
    let Ok(meta) = f.metadata() else {
        send_status_json(stream, 500, "读取报告文件信息失败");
        return;
    };
    let download = req.query.get("download").map(|v| v == "1").unwrap_or(false);
    let cd;
    let extra: Vec<(&str, &str)> = if download {
        cd = format!("attachment; filename=\"bh-report-{}.html\"", parts[0]);
        vec![("Content-Disposition", cd.as_str())]
    } else {
        Vec::new()
    };
    if write_response_head(
        stream,
        200,
        "OK",
        "text/html; charset=utf-8",
        &extra,
        meta.len(),
    )
    .is_err()
    {
        return;
    }
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if stream.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let _ = stream.flush();
}

fn render_upload_page(state: &AppState) -> String {
    let out_dir_esc = html_escape(&state.out_dir.display().to_string());
    UPLOAD_PAGE_HTML
        .replace("__BH_TOKEN_JSON__", &js_str(&state.token))
        .replace("__VERSION__", &html_escape(env!("CARGO_PKG_VERSION")))
        .replace("__OUT_DIR__", &out_dir_esc)
        .replace(
            "__MAX_MB__",
            &(state.config.max_upload_bytes / (1024 * 1024)).to_string(),
        )
}

fn render_workbench_page(state: &AppState) -> String {
    super::serve_workbench::render(
        &state.token,
        env!("CARGO_PKG_VERSION"),
        &state.out_dir.display().to_string(),
        state.config.max_upload_bytes / (1024 * 1024),
    )
}

fn render_watch_page(job_id: &str, state: &AppState) -> String {
    WATCH_PAGE_HTML
        .replace("__BH_TOKEN_JSON__", &js_str(&state.token))
        .replace("__JOB_ID_JSON__", &js_str(job_id))
}

const UNAUTHORIZED_HTML: &str = r###"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>需要访问令牌 - BH-Restructure</title>
<style>body{font-family:system-ui,-apple-system,"Segoe UI","Microsoft YaHei",sans-serif;background:#f6f8fb;color:#1e293b;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}.card{background:#fff;border:1px solid #e2e8f0;border-radius:14px;padding:32px;max-width:560px;box-shadow:0 8px 28px rgba(15,23,42,.06)}h1{font-size:20px;margin:0 0 12px}p{line-height:1.7;color:#475569}code{background:#f1f5f9;padding:2px 6px;border-radius:6px}</style></head>
<body><div class="card"><h1>需要有效的访问令牌（401）</h1>
<p>本机服务已开启会话令牌保护，防止本机其它网页跨站提交或读取你的 bugreport。</p>
<p>请从启动服务的控制台窗口复制完整地址（形如 <code>http://127.0.0.1:端口/?t=...</code>）到浏览器打开。</p></div></body></html>
"###;

const PENDING_HTML: &str = r###"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>正在准备分析 - BH-Restructure</title>
<style>body{font-family:system-ui,-apple-system,"Segoe UI","Microsoft YaHei",sans-serif;background:#f6f8fb;color:#1e293b;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}.card{background:#fff;border:1px solid #e2e8f0;border-radius:14px;padding:32px 36px;max-width:560px;box-shadow:0 8px 28px rgba(15,23,42,.06)}.spinner{width:34px;height:34px;border:4px solid #dbeafe;border-top-color:#2563eb;border-radius:50%;animation:sp 0.9s linear infinite;margin-bottom:16px}@keyframes sp{to{transform:rotate(360deg)}}h1{font-size:19px;margin:0 0 10px}p{line-height:1.7;color:#475569;margin:6px 0}</style></head>
<body><div class="card"><div class="spinner"></div><h1>正在上传文件并启动分析…</h1>
<p>本页由「开始分析」按钮自动打开。上传完成后本页会自动进入任务进度视图，并在分析完成后自动展示报告。</p>
<p>若原上传页提示上传失败或你无需等待，可直接关闭本标签页。</p></div></body></html>
"###;

const UPLOAD_PAGE_HTML: &str = r###"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>耗电分析报告</title>
<style>
:root{color-scheme:light}
*{box-sizing:border-box}
body{font-family:system-ui,-apple-system,"Segoe UI","Microsoft YaHei",sans-serif;background:#f5f7fb;color:#0f172a;margin:0;line-height:1.6}
.wrap{max-width:880px;margin:0 auto;padding:32px 20px 56px}
.topbar{display:flex;align-items:flex-start;justify-content:space-between;gap:16px;margin-bottom:22px;flex-wrap:wrap}
h1{font-size:24px;margin:0;font-weight:700;letter-spacing:.2px;color:#0f172a}
.sub{color:#64748b;font-size:14px;margin:5px 0 0}
.lang-switch{display:inline-flex;background:#fff;border:1px solid #dbe3ef;border-radius:999px;padding:3px;box-shadow:0 2px 6px rgba(15,23,42,.04)}
.lang-btn{border:0;background:transparent;color:#475569;padding:4px 12px;border-radius:999px;font-size:12px;font-weight:600;cursor:pointer;font-family:inherit}
.lang-btn.on{background:#1d4ed8;color:#fff}
.card{background:#fff;border:1px solid #e5eaf3;border-radius:14px;padding:22px 24px;margin-bottom:18px;box-shadow:0 4px 16px rgba(15,23,42,.035)}
.card-h{display:flex;align-items:center;gap:10px;margin:0 0 14px}
.card-h h2{font-size:16px;margin:0;font-weight:700;color:#0f172a}
.step-num{display:inline-flex;align-items:center;justify-content:center;width:24px;height:24px;border-radius:50%;background:#eaf1ff;color:#1d4ed8;font-size:13px;font-weight:700;flex:none}
.sr-file{position:absolute;left:-9999px;width:1px;height:1px;opacity:0;overflow:hidden}
.drop{border:2px dashed #b9ccf5;background:#f8faff;border-radius:12px;padding:28px 20px;text-align:center;transition:border-color .15s,background .15s}
.drop.dragover{border-color:#2563eb;background:#eff6ff}
.drop-icon{width:38px;height:38px;margin:0 auto 8px;color:#3b82f6;display:block}
.drop-title{font-size:16px;font-weight:600;color:#1e293b}
.drop-sub{font-size:13px;color:#64748b;margin:4px 0 14px}
.pick-btn{display:inline-block;background:#fff;color:#1d4ed8;border:1px solid #93c5fd;border-radius:8px;padding:7px 20px;font-size:14px;font-weight:600;cursor:pointer;user-select:none}
.pick-btn:hover{background:#eff6ff}
.file-meta{margin-top:14px;font-size:14px;color:#0f172a;font-weight:600;word-break:break-all}
.cap-hint{font-size:12px;color:#94a3b8;margin-top:2px}
.opt-row{display:flex;align-items:flex-start;gap:10px;cursor:pointer;padding:10px 12px;border:1px solid #eef2f7;border-radius:10px;background:#fbfcfe}
.opt-row input[type=checkbox]{width:17px;height:17px;margin:3px 0 0;accent-color:#2563eb;flex:none}
.opt-title{display:block;font-size:14px;font-weight:600;color:#1e293b}
.opt-desc{display:block;font-size:12px;color:#64748b;margin-top:2px;line-height:1.55}
.auto-note{font-size:12px;color:#64748b;margin:10px 2px 0}
details.soon{margin-top:14px;border-top:1px solid #eef2f7;padding-top:10px}
details.soon summary{cursor:pointer;font-size:13px;color:#475569;font-weight:600;user-select:none;list-style-position:inside}
.soon-body{margin-top:10px;background:#f8fafc;border:1px solid #e9eef6;border-radius:10px;padding:12px 14px}
.soon-intro{font-size:12px;color:#64748b;margin:0 0 10px}
.soon-row{padding:8px 0;border-top:1px dashed #e2e8f0}
.soon-row:first-of-type{border-top:0;padding-top:0}
.soon-head{display:flex;align-items:center;justify-content:space-between;gap:8px;font-size:13px;color:#334155}
.soon-tag{display:inline-block;font-size:11px;font-weight:600;color:#92400e;background:#fef3c7;border-radius:999px;padding:1px 8px;white-space:nowrap}
.soon-row p{margin:3px 0 0;font-size:12px;color:#64748b}
.actions{display:flex;align-items:center;gap:14px;margin-top:18px;flex-wrap:wrap}
button.primary{background:#2563eb;color:#fff;border:none;border-radius:10px;padding:11px 32px;font-size:15px;font-weight:600;cursor:pointer;transition:background .15s;font-family:inherit}
button.primary:hover:not(:disabled){background:#1d4ed8}
button.primary:disabled{background:#cbd5e1;color:#64748b;cursor:not-allowed}
.hint{font-size:13px;color:#64748b}
.alert{margin-top:16px;border-radius:10px;padding:12px 14px;font-size:13px;line-height:1.65;display:none}
.alert.err{display:block;background:#fef2f2;border:1px solid #fecaca;color:#991b1b}
.alert.info{display:block;background:#eff6ff;border:1px solid #bfdbfe;color:#1e40af}
.alert.ok{display:block;background:#f0fdf4;border:1px solid #bbf7d0;color:#166534}
.alert a{font-weight:700;color:inherit;text-decoration:underline}
.jobs-h{font-size:16px;margin:0 0 12px;font-weight:700;color:#0f172a}
.job-row{border:1px solid #e8edf5;border-radius:10px;padding:13px 15px;margin-bottom:10px;background:#fff}
.job-row:last-child{margin-bottom:0}
.job-row .row1{display:flex;align-items:center;gap:10px;flex-wrap:wrap;justify-content:space-between}
.job-name{font-weight:600;font-size:14px;color:#1e293b;word-break:break-all}
.pill{display:inline-block;padding:2px 10px;border-radius:999px;font-size:12px;font-weight:600;flex:none}
.pill.running{background:#fef3c7;color:#92400e}
.pill.done{background:#dcfce7;color:#166534}
.pill.error{background:#fee2e2;color:#991b1b}
.job-sub{font-size:12px;color:#64748b;margin-top:5px;word-break:break-all}
.prog-track{height:4px;background:#eef2f7;border-radius:4px;overflow:hidden;margin-top:8px}
.prog-bar{height:4px;background:#3b82f6;border-radius:4px;transition:width .3s}
.job-actions{display:flex;gap:14px;flex-wrap:wrap;margin-top:8px;font-size:13px}
.job-actions a{color:#2563eb;text-decoration:none;font-weight:600}
.job-actions a:hover{text-decoration:underline}
.notes-box{margin-top:8px;font-size:12px;color:#475569;background:#f8fafc;border-radius:8px;padding:6px 10px}
.notes-box summary{cursor:pointer;color:#64748b}
.notes-box ul{margin:6px 0 2px 18px;padding:0;line-height:1.6}
.empty-box{font-size:13px;color:#94a3b8;padding:10px 0}
.footer{font-size:12px;color:#64748b;margin-top:18px;line-height:1.8}
code.inline{font-family:ui-monospace,Consolas,monospace;background:#f1f5f9;padding:1px 5px;border-radius:4px;font-size:11px;word-break:break-all}
@media(max-width:600px){.wrap{padding:20px 12px 40px}.card{padding:18px 16px}h1{font-size:21px}}
</style>
</head>
<body>
<div class="wrap">
  <div class="topbar">
    <div>
      <h1 data-i18n="appTitle">耗电分析报告</h1>
      <p class="sub" data-i18n="appSub">本机离线分析 · 选择日志文件后一键生成可视化报告</p>
    </div>
    <div class="lang-switch" role="group" aria-label="Language">
      <button type="button" class="lang-btn on" data-lang="zh">中文</button>
      <button type="button" class="lang-btn" data-lang="en">EN</button>
    </div>
  </div>

  <div class="card">
    <div class="card-h"><span class="step-num">1</span><h2 data-i18n="step1Title">选择日志文件</h2></div>
    <div class="drop" id="dropzone">
      <svg class="drop-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 16V4m0 0l-4.5 4.5M12 4l4.5 4.5"/><path d="M4 15v3.5A1.5 1.5 0 005.5 20h13a1.5 1.5 0 001.5-1.5V15"/></svg>
      <div class="drop-title" data-i18n="dropTitle">将 bugreport 文件拖到此处</div>
      <div class="drop-sub" data-i18n="dropSub">支持 .zip 压缩包或 .txt 主文本文件，也可点击下方按钮选择</div>
      <label for="file-input" class="pick-btn" data-i18n="pickBtn">选择文件</label>
      <input type="file" id="file-input" accept=".zip,.txt" class="sr-file">
      <div class="file-meta" id="file-meta">尚未选择文件</div>
      <div class="cap-hint"><span data-i18n="maxSizePrefix">单文件大小上限 </span><span>__MAX_MB__ MiB</span></div>
    </div>
  </div>

  <div class="card">
    <div class="card-h"><span class="step-num">2</span><h2 data-i18n="step2Title">确认选项并分析</h2></div>
    <label class="opt-row" for="vendor-input">
      <input type="checkbox" id="vendor-input" checked>
      <span>
        <span class="opt-title" data-i18n="optVendor">自动识别并附加扩展电源数据</span>
        <span class="opt-desc" data-i18n="optVendorDesc">如日志内包含可识别的私有电源数据且本机具备转换组件，会自动尝试解析；未包含、缺少组件或转换失败时自动跳过，不影响主报告。</span>
      </span>
    </label>
    <p class="auto-note" data-i18n="autoNote">设备型号、系统版本与报告时区均自动从日志读取，无需手动填写任何文字参数。</p>

    <details class="soon" id="adv-panel">
      <summary data-i18n="soonSummary">更多数据叠加能力说明（网页端后续提供支持）</summary>
      <div class="soon-body">
        <p class="soon-intro" data-i18n="soonIntro">以下能力网页端暂未开放入口，后续版本将提供支持；当前如需使用，可通过命令行 report 的对应参数执行：</p>
        <div class="soon-row">
          <div class="soon-head"><strong data-i18n="soonPmT">外部功耗仪数据叠加</strong><span class="soon-tag" data-i18n="soonBadge">后续支持</span></div>
          <p data-i18n="soonPmD">命令行支持 report --power-monitor-input &lt;纯文本日志&gt;（不支持 zip）。文件格式或采样未通过校验时导出会中止并提示原因。</p>
        </div>
        <div class="soon-row">
          <div class="soon-head"><strong data-i18n="soonKtT">内核跟踪数据叠加</strong><span class="soon-tag" data-i18n="soonBadge">后续支持</span></div>
          <p data-i18n="soonKtD">命令行支持 report --kernel-trace-input &lt;trace 文件&gt; --kernel-device &lt;设备代号&gt;（两项须成对）。校验不通过时导出会中止并提示原因。</p>
        </div>
        <div class="soon-row">
          <div class="soon-head"><strong data-i18n="soonSnapT">多快照 mAh 差分</strong><span class="soon-tag" data-i18n="soonBadge">后续支持</span></div>
          <p data-i18n="soonSnapD">命令行支持重复传入 --power-snapshot &lt;快照路径&gt;（至少 2 份，须同一设备、同一次开机并通过版本与身份门校验）。</p>
        </div>
        <div class="soon-row">
          <div class="soon-head"><strong data-i18n="soonTzT">手动指定报告时区</strong><span class="soon-tag" data-i18n="soonBadge">后续支持</span></div>
          <p data-i18n="soonTzD">当前报告展示时区始终自动读取日志中的时区设置；网页端手动覆盖时区将在后续版本提供。</p>
        </div>
      </div>
    </details>

    <div class="actions">
      <button type="button" class="primary" id="start-btn" disabled>开始分析</button>
      <span class="hint" id="status-text">选择文件后点击「开始分析」，报告完成后会自动打开。</span>
    </div>
    <div class="alert" id="alert" role="alert"></div>
  </div>

  <div class="card">
    <h2 class="jobs-h" data-i18n="jobsTitle">最近任务与报告</h2>
    <div id="history"><div class="hint" data-i18n="jobsLoading">正在读取任务列表…</div></div>
  </div>

  <div class="footer">
    <div><span data-i18n="footerVer">版本</span>：bhistorian __VERSION__ · <span data-i18n="footerOut">输出目录</span>：<code class="inline">__OUT_DIR__</code></div>
    <div data-i18n="footerPrivacy">隐私与安全：服务仅监听本机回环地址（127.0.0.1），带会话令牌与跨站防护；所有解析与报告生成均在本机完成，不向外部服务器发送数据。关闭服务控制台窗口即停止服务；已保存的 report.html 可随时离线双击打开。</div>
  </div>
</div>
<script>
const BH_TOKEN = __BH_TOKEN_JSON__;
const $ = (id) => document.getElementById(id);
const fileInput = $("file-input");
const startBtn = $("start-btn");
let selectedFile = null;
let starting = false;
let anyRunning = false;
let curLang = "zh";
let curStatusKey = "statusIdle";
let lastAlert = null;
let lastFileSizeText = "";

const I18N = {
  zh: {
    title: "耗电分析报告",
    appTitle: "耗电分析报告",
    appSub: "本机离线分析 · 选择日志文件后一键生成可视化报告",
    step1Title: "选择日志文件",
    dropTitle: "将 bugreport 文件拖到此处",
    dropSub: "支持 .zip 压缩包或 .txt 主文本文件，也可点击下方按钮选择",
    pickBtn: "选择文件",
    maxSizePrefix: "单文件大小上限 ",
    step2Title: "确认选项并分析",
    optVendor: "自动识别并附加扩展电源数据",
    optVendorDesc: "如日志内包含可识别的私有电源数据且本机具备转换组件，会自动尝试解析；未包含、缺少组件或转换失败时自动跳过，不影响主报告。",
    autoNote: "设备型号、系统版本与报告时区均自动从日志读取，无需手动填写任何文字参数。",
    soonSummary: "更多数据叠加能力说明（网页端后续提供支持）",
    soonIntro: "以下能力网页端暂未开放入口，后续版本将提供支持；当前如需使用，可通过命令行 report 的对应参数执行：",
    soonBadge: "后续支持",
    soonPmT: "外部功耗仪数据叠加",
    soonPmD: "命令行支持 report --power-monitor-input <纯文本日志>（不支持 zip）。文件格式或采样未通过校验时导出会中止并提示原因。",
    soonKtT: "内核跟踪数据叠加",
    soonKtD: "命令行支持 report --kernel-trace-input <trace 文件> --kernel-device <设备代号>（两项须成对）。校验不通过时导出会中止并提示原因。",
    soonSnapT: "多快照 mAh 差分",
    soonSnapD: "命令行支持重复传入 --power-snapshot <快照路径>（至少 2 份，须同一设备、同一次开机并通过版本与身份门校验）。",
    soonTzT: "手动指定报告时区",
    soonTzD: "当前报告展示时区始终自动读取日志中的时区设置；网页端手动覆盖时区将在后续版本提供。",
    jobsTitle: "最近任务与报告",
    jobsLoading: "正在读取任务列表…",
    jobsEmpty: "暂无任务。选择文件后点击「开始分析」即可生成第一份报告。",
    footerVer: "版本",
    footerOut: "输出目录",
    footerPrivacy: "隐私与安全：服务仅监听本机回环地址（127.0.0.1），带会话令牌与跨站防护；所有解析与报告生成均在本机完成，不向外部服务器发送数据。关闭服务控制台窗口即停止服务；已保存的 report.html 可随时离线双击打开。",
    noFile: "尚未选择文件",
    statusIdle: "选择文件后点击「开始分析」，报告完成后会自动打开。",
    statusUploadingMain: "正在把文件上传到本机服务（全程本机，不发送外部服务器）…",
    statusCreating: "正在创建分析任务…",
    statusRunning: "任务已开始！正在新标签页打开进度与报告；下方列表也会实时更新。",
    statusBusy: "有任务正在分析中，完成后再提交下一个（按钮会在完成后恢复）。",
    statusFailed: "未能启动分析，请查看下方错误原因后重试。",
    btnStart: "开始分析",
    btnUploading: "正在上传…",
    alertUploading: "正在本机上传并创建分析任务，请稍候…",
    alertStartedPre: "分析任务已开始！若浏览器未自动打开新标签页，可点击",
    alertStartedLink: "这里查看进度与报告",
    startFailPrefix: "启动失败：",
    running: "分析中",
    done: "已完成",
    error: "失败",
    openReport: "打开报告",
    downloadHtml: "下载离线 HTML",
    viewProgress: "查看进度页",
    elapsed: "耗时",
    recordsUnit: "条记录",
    hasExt: "含扩展数据",
    notesSummaryPre: "查看提示与说明（",
    notesSummaryPost: " 条）",
    extWarnPrefix: "数据提示：",
    extDataApplied: "已附加扩展电源数据",
    stageQueued: "排队准备中",
    stageVendor: "检查扩展数据",
    stageAnalyze: "解析并封存数据",
    stageExport: "生成可视化报告",
    stageDone: "已完成"
  },
  en: {
    title: "Battery Drain Report",
    appTitle: "Battery Drain Report",
    appSub: "Local offline analysis · pick a log file and generate an interactive report",
    step1Title: "Select log file",
    dropTitle: "Drag and drop your bugreport file here",
    dropSub: "Supports .zip archives or .txt main text files, or click below to browse",
    pickBtn: "Choose file",
    maxSizePrefix: "Max file size: ",
    step2Title: "Options & run",
    optVendor: "Auto-detect and attach extension power data",
    optVendorDesc: "If recognizable private power data exists and a local converter is present, it will be parsed automatically; otherwise it is skipped without affecting the main report.",
    autoNote: "Device model, OS version and report timezone are read from the log automatically — nothing to type.",
    soonSummary: "More data overlay capabilities (coming later to web UI)",
    soonIntro: "The features below do not have web form entries yet and will be supported in a later version. For now you can use the corresponding CLI report flags:",
    soonBadge: "Coming soon",
    soonPmT: "External power monitor overlay",
    soonPmD: "CLI supports report --power-monitor-input <plain text log> (zip not accepted). Export aborts with a clear error if format or sample validation fails.",
    soonKtT: "Kernel trace overlay",
    soonKtD: "CLI supports report --kernel-trace-input <trace file> --kernel-device <device codename> (both required together). Validation failure aborts export with an error.",
    soonSnapT: "Multi-snapshot mAh delta",
    soonSnapD: "CLI supports repeating --power-snapshot <snapshot path> (at least 2 snapshots from the same boot and device passing version/identity gates).",
    soonTzT: "Manual report timezone override",
    soonTzD: "Report display timezone is currently always read from the log; manual web override will be provided in a later version.",
    jobsTitle: "Recent jobs & reports",
    jobsLoading: "Loading jobs…",
    jobsEmpty: "No jobs yet. Select a file and click Start Analysis to generate your first report.",
    footerVer: "Version",
    footerOut: "Output folder",
    footerPrivacy: "Privacy & security: listens only on loopback (127.0.0.1) with session token and cross-site guards. Parsing and report generation run entirely on this machine and send nothing to external servers. Close the server console window to stop; saved report.html files open offline anytime.",
    noFile: "No file selected yet",
    statusIdle: "Select a file and click Start Analysis; the report will open automatically when ready.",
    statusUploadingMain: "Uploading file to the local service (stays on this machine)…",
    statusCreating: "Creating analysis job…",
    statusRunning: "Job started! Progress/report is opening in a browser tab; the list below also updates live.",
    statusBusy: "A job is currently running. Submit the next one after it finishes (the button re-enables automatically).",
    statusFailed: "Could not start analysis. See the error message below and retry.",
    btnStart: "Start Analysis",
    btnUploading: "Uploading…",
    alertUploading: "Uploading locally and creating analysis job, please wait…",
    alertStartedPre: "Analysis job started! If a new browser tab did not open automatically, click ",
    alertStartedLink: "here to view progress and report",
    startFailPrefix: "Failed to start: ",
    running: "Running",
    done: "Done",
    error: "Failed",
    openReport: "Open report",
    downloadHtml: "Download offline HTML",
    viewProgress: "View progress",
    elapsed: "Elapsed",
    recordsUnit: "records",
    hasExt: "extension data attached",
    notesSummaryPre: "Notes & details (",
    notesSummaryPost: ")",
    extWarnPrefix: "Data note: ",
    extDataApplied: "Extension power data attached",
    stageQueued: "Queued",
    stageVendor: "Checking extension data",
    stageAnalyze: "Parsing & sealing case",
    stageExport: "Generating report",
    stageDone: "Done"
  }
};

function t(key) { return (I18N[curLang] && I18N[curLang][key]) || I18N.zh[key] || key; }

function esc(s) {
  return String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}
function withToken(url, extra) {
  if (!url) return "#";
  const sep = url.includes("?") ? "&" : "?";
  return url + sep + "t=" + encodeURIComponent(BH_TOKEN) + (extra ? "&" + extra : "");
}
function fmtSize(n) {
  if (n >= 1024 * 1024 * 1024) return (n / (1024 * 1024 * 1024)).toFixed(2) + " GiB";
  if (n >= 1024 * 1024) return (n / (1024 * 1024)).toFixed(1) + " MiB";
  return (n / 1024).toFixed(1) + " KiB";
}
function renderAlert() {
  const el = $("alert");
  if (!lastAlert) { el.className = "alert"; el.innerHTML = ""; return; }
  el.className = "alert " + lastAlert.kind;
  el.innerHTML = curLang === "en" ? lastAlert.en : lastAlert.zh;
}
function showAlertPair(kind, zh, en) { lastAlert = { kind, zh, en }; renderAlert(); }
function setStatus(key) { curStatusKey = key; $("status-text").textContent = t(key); }
function paintFileMeta() {
  $("file-meta").textContent = selectedFile ? (curLang === "zh" ? "已选择：" : "Selected: ") + selectedFile.name + "（" + lastFileSizeText + "）" : t("noFile");
}
function syncStartButton() {
  startBtn.disabled = starting || anyRunning || !selectedFile;
  startBtn.textContent = starting ? t("btnUploading") : t("btnStart");
  if (anyRunning && !starting && curStatusKey !== "statusRunning") setStatus("statusBusy");
  else if (!anyRunning && !starting && curStatusKey === "statusBusy") setStatus("statusIdle");
}
function applyStaticI18n() {
  document.documentElement.lang = curLang === "en" ? "en" : "zh-CN";
  document.title = t("title");
  document.querySelectorAll("[data-i18n]").forEach((el) => {
    const k = el.getAttribute("data-i18n");
    if (k) el.textContent = t(k);
  });
  document.querySelectorAll("[data-lang]").forEach((b) => {
    b.className = "lang-btn" + (b.getAttribute("data-lang") === curLang ? " on" : "");
  });
  paintFileMeta();
  $("status-text").textContent = t(curStatusKey);
  renderAlert();
  syncStartButton();
}
function setLang(l) {
  if (l !== "zh" && l !== "en") return;
  curLang = l;
  applyStaticI18n();
  refreshJobs();
}
document.querySelectorAll("[data-lang]").forEach((b) => {
  b.addEventListener("click", () => setLang(b.getAttribute("data-lang")));
});

fileInput.addEventListener("change", () => {
  selectedFile = (fileInput.files && fileInput.files.length) ? fileInput.files[0] : null;
  lastFileSizeText = selectedFile ? fmtSize(selectedFile.size) : "";
  paintFileMeta();
  syncStartButton();
});

const dz = $("dropzone");
dz.addEventListener("dragover", (e) => { e.preventDefault(); dz.classList.add("dragover"); });
dz.addEventListener("dragleave", () => dz.classList.remove("dragover"));
dz.addEventListener("drop", (e) => {
  e.preventDefault();
  dz.classList.remove("dragover");
  if (e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files.length) {
    selectedFile = e.dataTransfer.files[0];
    lastFileSizeText = fmtSize(selectedFile.size);
    paintFileMeta();
    syncStartButton();
  }
});

async function uploadOne(file) {
  const res = await fetch("/api/uploads?name=" + encodeURIComponent(file.name), {
    method: "POST",
    headers: { "X-BH-Token": BH_TOKEN, "Content-Type": "application/octet-stream" },
    body: file
  });
  const txt = await res.text();
  let data = {};
  try { data = JSON.parse(txt); } catch (_) {}
  if (!res.ok) throw new Error(data.error || ("HTTP " + res.status + "：" + txt.slice(0, 200)));
  return data.upload_id;
}

async function onStart() {
  if (startBtn.disabled || starting || !selectedFile) return;
  lastAlert = null;
  renderAlert();
  starting = true;
  setStatus("statusUploadingMain");
  showAlertPair("info", I18N.zh.alertUploading, I18N.en.alertUploading);
  syncStartButton();

  try {
    const mainId = await uploadOne(selectedFile);
    setStatus("statusCreating");
    const body = { main_upload: mainId, vendor: $("vendor-input").checked };
    const res = await fetch("/api/jobs?t=" + encodeURIComponent(BH_TOKEN), {
      method: "POST",
      headers: { "X-BH-Token": BH_TOKEN, "Content-Type": "application/json" },
      body: JSON.stringify(body)
    });
    const txt = await res.text();
    let data = {};
    try { data = JSON.parse(txt); } catch (_) {}
    if (!res.ok || !data.job_id) {
      throw new Error(data.error || ("HTTP " + res.status));
    }

    const watchUrl = "/watch/" + encodeURIComponent(data.job_id) + "?t=" + encodeURIComponent(BH_TOKEN);
    // Create the job on the server before opening the progress page, so popup-blocking or
    // same-tab navigation hosts never lose an already-started analysis job.
    const a = document.createElement("a");
    a.href = watchUrl;
    a.target = "_blank";
    a.rel = "noopener";
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);

    setStatus("statusRunning");
    const zhHtml = esc(I18N.zh.alertStartedPre) + "<a href=\"" + esc(watchUrl) + "\" target=\"_blank\" rel=\"noopener\">" + esc(I18N.zh.alertStartedLink) + "</a>";
    const enHtml = esc(I18N.en.alertStartedPre) + "<a href=\"" + esc(watchUrl) + "\" target=\"_blank\" rel=\"noopener\">" + esc(I18N.en.alertStartedLink) + "</a>";
    showAlertPair("ok", zhHtml, enHtml);
    refreshJobs();
  } catch (err) {
    const msg = err && err.message ? err.message : String(err);
    showAlertPair("err", esc(I18N.zh.startFailPrefix + msg), esc(I18N.en.startFailPrefix + msg));
    setStatus("statusFailed");
  } finally {
    starting = false;
    syncStartButton();
  }
}

startBtn.addEventListener("click", onStart);

function stageLabel(stage) {
  const map = { queued: "stageQueued", vendor: "stageVendor", analyze: "stageAnalyze", export: "stageExport", done: "stageDone" };
  return map[stage] ? t(map[stage]) : (stage || "");
}
function stagePct(stage) {
  if (stage === "analyze") return 45;
  if (stage === "export") return 80;
  if (stage === "done") return 100;
  return 15;
}
function renderNotes(j) {
  const items = [];
  (j.vendor_warnings || []).forEach((w) => items.push(t("extWarnPrefix") + w));
  (j.notes || []).forEach((w) => items.push(w));
  if (!items.length) return "";
  return "<details class=\"notes-box\"><summary>" + esc(t("notesSummaryPre") + items.length + t("notesSummaryPost")) + "</summary><ul>" +
    items.map((x) => "<li>" + esc(x) + "</li>").join("") + "</ul></details>";
}

async function refreshJobs() {
  try {
    const res = await fetch("/api/jobs", { headers: { "X-BH-Token": BH_TOKEN }, cache: "no-store" });
    if (!res.ok) return;
    const data = await res.json();
    anyRunning = !!data.running;
    syncStartButton();
    const box = $("history");
    const jobs = data.jobs || [];
    if (!jobs.length) {
      box.innerHTML = "<div class=\"empty-box\">" + esc(t("jobsEmpty")) + "</div>";
      return;
    }
    box.innerHTML = jobs.map((j) => {
      const running = j.status === "running";
      const done = j.status === "done";
      const pillCls = running ? "running" : (done ? "done" : "error");
      const pillText = running ? t("running") : (done ? t("done") : t("error"));
      let sub = t("elapsed") + " " + ((j.elapsed_ms || 0) / 1000).toFixed(1) + "s";
      if (running) sub += " · " + stageLabel(j.stage);
      if (done) sub += " · " + j.record_count + " " + t("recordsUnit");
      if (done && j.vendor_applied) sub += " · " + t("hasExt");
      let actions = "";
      if (running) {
        actions += "<a href=\"" + esc(withToken("/watch/" + j.job_id)) + "\" target=\"_blank\" rel=\"noopener\">" + esc(t("viewProgress")) + "</a>";
      }
      if (done && j.report_url) {
        actions += "<a class=\"open-report-link\" href=\"" + esc(withToken(j.report_url)) + "\" target=\"_blank\" rel=\"noopener\">" + esc(t("openReport")) + "</a>";
        actions += "<a href=\"" + esc(withToken(j.report_url, "download=1")) + "\">" + esc(t("downloadHtml")) + "</a>";
      }
      if (j.status === "error" && j.error) {
        sub += " · " + j.error;
      }
      const tipAttr = (done && j.html_sha256) ? (" title=\"SHA256 " + esc(j.html_sha256) + " · parse=" + esc(j.parse) + "\"") : "";
      const prog = running ? "<div class=\"prog-track\"><div class=\"prog-bar\" style=\"width:" + stagePct(j.stage) + "%\"></div></div>" : "";
      return "<div class=\"job-row\" data-job-id=\"" + esc(j.job_id) + "\" data-status=\"" + esc(j.status) + "\"" + tipAttr + ">" +
        "<div class=\"row1\"><span class=\"job-name\">" + esc(j.filename) + "</span><span class=\"pill " + pillCls + "\">" + esc(pillText) + "</span></div>" +
        "<div class=\"job-sub\">" + esc(sub) + "</div>" + prog +
        (actions ? "<div class=\"job-actions\">" + actions + "</div>" : "") +
        renderNotes(j) +
        "</div>";
    }).join("");
  } catch (_) {}
}

refreshJobs();
setInterval(refreshJobs, 1500);
</script>
</body>
</html>
"###;

const WATCH_PAGE_HTML: &str = r###"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>正在分析 - 耗电分析报告</title>
<style>
body{font-family:system-ui,-apple-system,"Segoe UI","Microsoft YaHei",sans-serif;background:#f5f7fb;color:#0f172a;margin:0;line-height:1.6}
.wrap{max-width:760px;margin:48px auto;padding:0 20px}
.topline{display:flex;justify-content:flex-end;margin-bottom:10px}
.lang-switch{display:inline-flex;background:#fff;border:1px solid #dbe3ef;border-radius:999px;padding:3px}
.lang-btn{border:0;background:transparent;color:#475569;padding:4px 12px;border-radius:999px;font-size:12px;font-weight:600;cursor:pointer;font-family:inherit}
.lang-btn.on{background:#1d4ed8;color:#fff}
.card{background:#fff;border:1px solid #e5eaf3;border-radius:16px;padding:28px 32px;box-shadow:0 8px 24px rgba(15,23,42,.05)}
h1{font-size:21px;margin:0 0 6px;word-break:break-all}
.sub{font-size:13px;color:#64748b;margin-bottom:20px;word-break:break-all}
.steps{display:flex;gap:8px;margin:20px 0;flex-wrap:wrap}
.step{flex:1;min-width:110px;padding:10px;border-radius:10px;background:#f1f5f9;color:#64748b;font-size:13px;text-align:center;font-weight:600}
.step.active{background:#dbeafe;color:#1d4ed8;box-shadow:inset 0 0 0 1px #93c5fd}
.step.done-step{background:#dcfce7;color:#166534}
.spinner{width:26px;height:26px;border:4px solid #dbeafe;border-top-color:#2563eb;border-radius:50%;animation:sp .9s linear infinite;display:inline-block;vertical-align:middle;margin-right:10px}
@keyframes sp{to{transform:rotate(360deg)}}
.detail{color:#334155;font-size:14px}
.err-box{margin-top:18px;padding:14px;border-radius:10px;background:#fef2f2;border:1px solid #fecaca;color:#991b1b;font-size:14px;word-break:break-all;display:none}
.ok-box{margin-top:18px;padding:14px;border-radius:10px;background:#f0fdf4;border:1px solid #bbf7d0;color:#166534;font-size:14px;display:none}
.links{margin-top:20px;display:flex;gap:18px;flex-wrap:wrap;font-size:14px}
a{color:#2563eb;text-decoration:none;font-weight:600}
a:hover{text-decoration:underline}
.back{margin-top:22px;display:inline-block;font-size:13px;color:#64748b;font-weight:400}
</style>
</head>
<body>
<div class="wrap">
  <div class="topline">
    <div class="lang-switch" role="group" aria-label="Language">
      <button type="button" class="lang-btn on" data-lang="zh">中文</button>
      <button type="button" class="lang-btn" data-lang="en">EN</button>
    </div>
  </div>
  <div class="card">
    <h1 id="title">正在分析日志…</h1>
    <div class="sub" id="job-line">任务</div>
    <div class="steps" id="steps">
      <div class="step" data-step="0" data-label-zh="1. 数据准备" data-label-en="1. Prepare">1. 数据准备</div>
      <div class="step" data-step="1" data-label-zh="2. 解析数据" data-label-en="2. Parse">2. 解析数据</div>
      <div class="step" data-step="2" data-label-zh="3. 生成报告" data-label-en="3. Report">3. 生成报告</div>
      <div class="step" data-step="3" data-label-zh="4. 完成" data-label-en="4. Done">4. 完成</div>
    </div>
    <div><span class="spinner" id="spinner"></span><span id="detail" class="detail">等待任务状态…</span></div>
    <div class="err-box" id="err-box"></div>
    <div class="ok-box" id="ok-box">分析完成！即将自动在本标签页打开报告。若未自动跳转，请点击下方「立即打开报告」。</div>
    <div class="links" id="done-links" style="display:none"></div>
    <a class="back" href="/">← 返回上传首页</a>
  </div>
</div>
<script>
const BH_TOKEN = __BH_TOKEN_JSON__;
const JOB_ID = __JOB_ID_JSON__;
let curLang = "zh";
let redirected = false;
let timer = null;
let lastJob = null;

const WTXT = {
  zh: {
    taskPrefix: "任务 ", analyzingPrefix: "正在分析：", waitStatus: "等待任务状态…",
    elapsed: "（已用时 ", okBody: "分析完成！即将自动在本标签页打开报告。若未自动跳转，请点击下方「立即打开报告」。",
    okExtra1: "（记录数 ", okExtra2: "）", openNow: "立即打开报告", download: "下载离线 report.html",
    notFound: "未找到该任务（可能已被自动清理或服务已重启）。", failPrefix: "分析未完成：",
    backText: "← 返回上传首页（可提交其它文件）", titlePrefix: "正在分析 - 耗电分析报告", titleDone: "耗电分析报告"
  },
  en: {
    taskPrefix: "Job ", analyzingPrefix: "Analyzing: ", waitStatus: "Waiting for job status…",
    elapsed: " (elapsed ", okBody: "Analysis complete! The report will open automatically in this tab. Click 'Open report now' below if it does not redirect.",
    okExtra1: " (records ", okExtra2: ")", openNow: "Open report now", download: "Download offline report.html",
    notFound: "Job not found (it may have been cleaned up or the server restarted).", failPrefix: "Analysis failed: ",
    backText: "← Back to upload page", titlePrefix: "Analyzing - Battery Drain Report", titleDone: "Battery Drain Report"
  }
};
function wt(k) { return WTXT[curLang][k] || WTXT.zh[k]; }
function esc(s) {
  return String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}
function withToken(url) {
  const sep = url.includes("?") ? "&" : "?";
  return url + sep + "t=" + encodeURIComponent(BH_TOKEN);
}
function stageIndex(stage) {
  if (stage === "vendor" || stage === "queued") return 0;
  if (stage === "analyze") return 1;
  if (stage === "export") return 2;
  if (stage === "done") return 3;
  return 0;
}
function paintSteps(idx) {
  document.querySelectorAll(".step").forEach((el) => {
    const i = parseInt(el.getAttribute("data-step"), 10);
    el.className = "step" + (i < idx ? " done-step" : (i === idx ? " active" : ""));
    el.textContent = el.getAttribute(curLang === "en" ? "data-label-en" : "data-label-zh");
  });
}
document.querySelector(".back").href = "/?t=" + encodeURIComponent(BH_TOKEN);
function applyLangChrome() {
  document.documentElement.lang = curLang === "en" ? "en" : "zh-CN";
  document.querySelectorAll("[data-lang]").forEach((b) => {
    b.className = "lang-btn" + (b.getAttribute("data-lang") === curLang ? " on" : "");
  });
  document.querySelector(".back").textContent = wt("backText");
  paintSteps(lastJob ? stageIndex(lastJob.stage) : 0);
  paintJob(lastJob);
}
function paintJob(data) {
  if (!data) {
    document.getElementById("title").textContent = wt("analyzingPrefix").replace(/：$/, "…");
    document.getElementById("detail").textContent = wt("waitStatus");
    return;
  }
  document.getElementById("job-line").textContent = wt("taskPrefix") + JOB_ID;
  if (data.status === "running") {
    document.getElementById("title").textContent = data.filename ? (wt("analyzingPrefix") + data.filename) : wt("titlePrefix");
    document.title = wt("titlePrefix");
  } else {
    document.getElementById("title").textContent = data.filename || wt("titleDone");
  }
  document.getElementById("detail").textContent = (data.detail || data.stage || wt("waitStatus")) + wt("elapsed") + ((data.elapsed_ms || 0) / 1000).toFixed(1) + "s）";
  paintSteps(stageIndex(data.stage));

  if (data.status === "done") {
    clearInterval(timer);
    paintSteps(3);
    document.getElementById("spinner").style.display = "none";
    const okBox = document.getElementById("ok-box");
    okBox.style.display = "block";
    okBox.textContent = wt("okBody") + wt("okExtra1") + data.record_count + wt("okExtra2");
    const links = document.getElementById("done-links");
    links.style.display = "flex";
    links.innerHTML = "<a href=\"" + esc(withToken(data.report_url)) + "\">" + esc(wt("openNow")) + "</a>" +
      "<a href=\"" + esc(withToken(data.download_url)) + "\">" + esc(wt("download")) + "</a>";
    if (!redirected) {
      redirected = true;
      setTimeout(() => { window.location.replace(withToken(data.report_url)); }, 250);
    }
  } else if (data.status === "error") {
    clearInterval(timer);
    document.getElementById("spinner").style.display = "none";
    const eb = document.getElementById("err-box");
    eb.style.display = "block";
    eb.textContent = wt("failPrefix") + (data.error || "");
  }
}
document.querySelectorAll("[data-lang]").forEach((b) => {
  b.addEventListener("click", () => { curLang = b.getAttribute("data-lang"); applyLangChrome(); });
});
applyLangChrome();

async function poll() {
  try {
    const res = await fetch("/api/jobs/" + encodeURIComponent(JOB_ID) + "?t=" + encodeURIComponent(BH_TOKEN), {
      headers: { "X-BH-Token": BH_TOKEN },
      cache: "no-store"
    });
    const data = await res.json().catch(() => ({}));
    if (res.status === 404) {
      clearInterval(timer);
      document.getElementById("spinner").style.display = "none";
      document.getElementById("detail").textContent = wt("notFound");
      const eb = document.getElementById("err-box");
      eb.style.display = "block";
      eb.textContent = data.error || wt("notFound");
      return;
    }
    if (!res.ok) return;
    lastJob = data;
    paintJob(data);
  } catch (_) {}
}
poll();
timer = setInterval(poll, 800);
</script>
</body>
</html>
"###;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serve_arg_parser_defaults_and_errors() {
        let c = parse_serve_args(&[]).unwrap();
        assert_eq!(c.port, 9999);
        assert!(c.bind.is_loopback() && c.open);
        assert_eq!(c.max_upload_bytes, 512 * 1024 * 1024);
        assert_eq!(c.max_uncompressed_mb, None);

        let c2 = parse_serve_args(&[
            "--port".into(),
            "0".into(),
            "--bind".into(),
            "127.0.0.1".into(),
            "--no-open".into(),
            "--max-upload-mb".into(),
            "64".into(),
            "--keep".into(),
            "5".into(),
            "--max-uncompressed-mb".into(),
            "8192".into(),
        ])
        .unwrap();
        assert_eq!(c2.port, 0);
        assert!(!c2.open);
        assert_eq!(c2.max_upload_bytes, 64 * 1024 * 1024);
        assert_eq!(c2.keep_cases, 5);
        assert_eq!(c2.max_uncompressed_mb, Some(8192));

        // bh-web.bat 默认参数在前、用户透传参数在后：后者覆盖前者，端口覆盖场景可用
        let c3 = parse_serve_args(&[
            "--port".into(),
            "9999".into(),
            "--out-dir".into(),
            "D:/default".into(),
            "--port".into(),
            "9998".into(),
        ])
        .unwrap();
        assert_eq!(c3.port, 9998);

        for bad in [
            vec!["--port", "abc"],
            vec!["--port", "99999"],
            vec!["--bind", "not-an-ip"],
            vec!["--keep", "-1"],
            vec!["--max-uncompressed-mb", "0"],
            vec!["--max-uncompressed-mb", "8193"],
        ] {
            let args: Vec<String> = bad.iter().map(|s| s.to_string()).collect();
            let err = parse_serve_args(&args).unwrap_err();
            assert!(!err.contains("未知选项"), "{err}");
            assert!(!err.contains("缺少值"), "{err}");
        }
    }

    #[test]
    fn id_and_host_and_origin_guards() {
        assert!(is_valid_job_id("job-1766851200000-42"));
        assert!(is_valid_job_id("job-1766851200000-000042-NOH_AN00"));
        assert!(!is_valid_job_id("job-1766851200000-000042-"));
        assert!(!is_valid_job_id("job-1766851200000-000042-bad-slug"));
        assert!(!is_valid_job_id("job-1766851200000-000042-../../etc"));
        assert!(!is_valid_job_id(
            "job-1766851200000-000042-THIS_SLUG_IS_WAY_TOO_LONG"
        ));
        assert!(!is_valid_job_id("job-1"));
        assert!(!is_valid_job_id("../job-1-2"));
        assert!(!is_valid_job_id("job-1-2/report.html"));

        assert!(is_valid_upload_id("u0123456789abcdef"));
        assert!(!is_valid_upload_id("u0123456789abcde"));
        assert!(!is_valid_upload_id("uABCDEF0123456789"));

        assert!(is_allowed_host("127.0.0.1:9999", 9999));
        assert!(is_allowed_host("localhost:9999", 9999));
        assert!(is_allowed_host("[::1]:9999", 9999));
        assert!(!is_allowed_host("evil.example:9999", 9999));
        assert!(!is_allowed_host("127.0.0.1:8888", 9999));
        assert!(!is_allowed_host("", 9999));

        assert!(is_allowed_origin("http://127.0.0.1:9999", 9999));
        assert!(is_allowed_origin("http://localhost:9999", 9999));
        assert!(!is_allowed_origin("https://127.0.0.1:9999", 9999));
        assert!(!is_allowed_origin("http://evil.example", 9999));
        assert!(!is_allowed_origin("null", 9999));

        assert_eq!(safe_main_fs_name("../../evil:ads.zip"), "evil_ads.zip");
        assert_eq!(safe_main_fs_name("CON.zip"), "f_CON.zip");
        assert_eq!(safe_main_fs_name("bugreport-NOH.zip"), "bugreport-NOH.zip");
        assert_eq!(
            job_slug_from_source_name("bugreport-NOH-AN00.zip"),
            "NOH_AN00"
        );
        assert_eq!(
            job_slug_from_source_name("../../evil name!.zip"),
            "evil_name"
        );
        assert_eq!(job_slug_from_source_name("报告.txt"), "report");
        assert_eq!(
            job_slug_from_source_name("bugreport-very-long-device-name-2026.zip")
                .chars()
                .count(),
            20
        );
        let generated = new_job_id(
            Path::new("/nonexistent-bh-job-id-test"),
            "bugreport-NOH-AN00-HUAWEINOH-2026.zip",
        );
        assert!(is_valid_job_id(&generated), "{generated}");
        assert!(generated.contains("NOH_AN00"), "{generated}");
        assert!(generated.len() <= 48, "{generated}");
        assert!(!safe_main_fs_name("..").contains(".."));

        let q = parse_query("t=abc&name=bugreport%2B1%20x.zip");
        assert_eq!(q.get("t").map(String::as_str), Some("abc"));
        assert_eq!(q.get("name").map(String::as_str), Some("bugreport+1 x.zip"));
    }

    #[test]
    fn upload_page_clean_vendor_neutral_zero_text_input_and_future_items_labeled() {
        let h = UPLOAD_PAGE_HTML;
        assert!(h.contains("id=\"file-input\"") && h.contains("id=\"start-btn\""));
        assert!(h.contains("id=\"vendor-input\"") && h.contains("id=\"adv-panel\""));
        assert!(
            !h.contains("<input type=\"text\""),
            "no text inputs on clean default page"
        );
        assert!(
            !h.contains("<details class=\"soon\" id=\"adv-panel\" open"),
            "future capabilities collapsed by default"
        );
        for banned in [
            "小米",
            "华为",
            "cheetah",
            "charge_logger",
            "madrid",
            "NOH",
            "MCA",
        ] {
            assert!(
                !h.contains(banned),
                "page copy must not bind specific vendor/device tokens: {banned}"
            );
        }
        assert!(
            h.contains("后续版本将提供支持")
                && h.contains("data-lang=\"zh\"")
                && h.contains("data-lang=\"en\"")
        );
        assert!(
            WATCH_PAGE_HTML.contains("window.location.replace")
                && !WATCH_PAGE_HTML.contains("厂商数据")
        );
    }

    #[test]
    fn delete_job_removes_only_job_directory_and_never_running_jobs() {
        fn record(id: &str, status: &str) -> JobRecord {
            JobRecord {
                id: id.to_string(),
                filename: "bugreport.zip".to_string(),
                status: status.to_string(),
                stage: status.to_string(),
                detail: String::new(),
                report_url: None,
                download_url: None,
                error: None,
                notes: Vec::new(),
                vendor_warnings: Vec::new(),
                vendor_applied: false,
                record_count: 0,
                parse: String::new(),
                html_sha256: String::new(),
                started_ms: now_millis(),
                elapsed_ms: None,
            }
        }

        let root = std::env::temp_dir().join(format!(
            "bh-delete-job-test-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let id = "job-1766851200000-000042-test";
        let job_dir = root.join(id);
        fs::create_dir_all(job_dir.join("input")).unwrap();
        let original = root.join("original.zip");
        fs::write(&original, b"original bugreport").unwrap();
        let state = AppState {
            config: ServeConfig::default(),
            out_dir: root.clone(),
            token: "test-token".to_string(),
            local_port: 9999,
            inner: Mutex::new(InnerState {
                running_id: None,
                jobs: vec![record(id, "done")],
                input_hashes: HashMap::new(),
            }),
        };

        delete_job(&state, id).unwrap();
        assert!(!job_dir.exists());
        assert!(original.is_file());
        assert!(lock_inner(&state).jobs.is_empty());
        assert_eq!(delete_job(&state, id).unwrap_err().0, 404);
        assert_eq!(delete_job(&state, "../job-1-2").unwrap_err().0, 404);

        fs::create_dir_all(&job_dir).unwrap();
        {
            let mut inner = lock_inner(&state);
            inner.running_id = Some(id.to_string());
            inner.jobs.push(record(id, "running"));
        }
        assert_eq!(delete_job(&state, id).unwrap_err().0, 409);
        assert!(job_dir.is_dir());
        assert!(original.is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn delete_job_rejects_symlink_job_directory() {
        let root = std::env::temp_dir().join(format!(
            "bh-delete-symlink-test-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let target = root.join("original");
        fs::create_dir_all(&target).unwrap();
        let id = "job-1766851200000-000043-test";
        std::os::unix::fs::symlink(&target, root.join(id)).unwrap();
        let state = AppState {
            config: ServeConfig::default(),
            out_dir: root.clone(),
            token: "test-token".to_string(),
            local_port: 9999,
            inner: Mutex::new(InnerState::default()),
        };
        assert_eq!(delete_job(&state, id).unwrap_err().0, 400);
        assert!(target.is_dir());
        assert!(fs::symlink_metadata(root.join(id))
            .unwrap()
            .file_type()
            .is_symlink());
        let _ = fs::remove_dir_all(root);
    }

    fn temp_state(tag: &str) -> (AppState, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "bh-{tag}-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&root).unwrap();
        let state = AppState {
            config: ServeConfig::default(),
            out_dir: root.clone(),
            token: "test-token".to_string(),
            local_port: 9999,
            inner: Mutex::new(InnerState::default()),
        };
        (state, root)
    }

    fn write_disk_job(
        root: &Path,
        id: &str,
        input_name: &str,
        input_bytes: &[u8],
        result: Option<serde_json::Value>,
        html: bool,
    ) {
        let dir = root.join(id);
        fs::create_dir_all(dir.join("input")).unwrap();
        fs::write(dir.join("input").join(input_name), input_bytes).unwrap();
        if let Some(r) = result {
            fs::write(
                dir.join("job-result.json"),
                serde_json::to_vec_pretty(&r).unwrap(),
            )
            .unwrap();
        }
        if html {
            fs::create_dir_all(dir.join("html")).unwrap();
            fs::write(
                dir.join("html").join(bh_output::HTML_REPORT_FILE),
                b"<!doctype html>",
            )
            .unwrap();
        }
    }

    fn live_record(id: &str, filename: &str, status: &str) -> JobRecord {
        JobRecord {
            id: id.to_string(),
            filename: filename.to_string(),
            status: status.to_string(),
            stage: status.to_string(),
            detail: String::new(),
            report_url: (status == "done").then(|| format!("/cases/{id}/report.html")),
            download_url: None,
            error: (status == "error").then(|| "failed live".to_string()),
            notes: Vec::new(),
            vendor_warnings: Vec::new(),
            vendor_applied: false,
            record_count: 0,
            parse: String::new(),
            html_sha256: String::new(),
            started_ms: now_millis(),
            elapsed_ms: Some(1_000),
        }
    }

    #[test]
    fn history_merges_disk_and_live_jobs() {
        let (state, root) = temp_state("history-test");
        let done_id = "job-1766851200000-000101-done";
        let noname_id = "job-1766851200001-000102-noname";
        let err_id = "job-1766851200002-000103-err";
        let empty_id = "job-1766851200003-000104-empty";
        let live_id = "job-1766851300000-000105-live";

        write_disk_job(
            &root,
            done_id,
            "bugreport-A.zip",
            b"a",
            Some(serde_json::json!({
                "job_id": done_id, "filename": "bugreport-A.zip", "status": "done",
                "record_count": 12, "elapsed_ms": 3456, "html_sha256": "abc"
            })),
            true,
        );
        write_disk_job(
            &root,
            noname_id,
            "bugreport-noname.txt",
            b"n",
            Some(serde_json::json!({ "job_id": noname_id, "status": "done" })),
            true,
        );
        // 无 html 且带旧式错误结果的目录：显示为失败，无 report_url
        write_disk_job(
            &root,
            err_id,
            "bugreport-err.zip",
            b"e",
            Some(serde_json::json!({
                "job_id": err_id, "filename": "bugreport-err.zip", "status": "error", "error": "boom"
            })),
            false,
        );
        fs::create_dir_all(root.join(empty_id)).unwrap();
        fs::create_dir_all(root.join("other-dir")).unwrap();

        {
            let mut inner = lock_inner(&state);
            inner.jobs.push(live_record(live_id, "live.zip", "running"));
            // 内存条目覆盖同 id 的磁盘条目
            let mut done_live = live_record(done_id, "bugreport-A.zip", "done");
            done_live.record_count = 99;
            inner.jobs.push(done_live);
        }

        let history = collect_history(&root, &lock_inner(&state), now_millis());
        let ids: Vec<&str> = history
            .iter()
            .filter_map(|v| v["job_id"].as_str())
            .collect();
        assert_eq!(ids, vec![live_id, err_id, noname_id, done_id]);

        let by_id = |id: &str| {
            history
                .iter()
                .find(|v| v["job_id"].as_str() == Some(id))
                .unwrap()
                .clone()
        };
        let done = by_id(done_id);
        assert_eq!(done["record_count"].as_u64(), Some(99), "live record wins");
        assert_eq!(done["filename"].as_str(), Some("bugreport-A.zip"));
        let noname = by_id(noname_id);
        assert_eq!(noname["filename"].as_str(), Some("bugreport-noname.txt"));
        assert_eq!(
            noname["report_url"].as_str(),
            Some(format!("/cases/{noname_id}/report.html").as_str())
        );
        let err = by_id(err_id);
        assert_eq!(err["status"].as_str(), Some("error"));
        assert_eq!(err["error"].as_str(), Some("boom"));
        assert!(err["report_url"].is_null());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn duplicates_match_completed_inputs_and_cache_hashes() {
        let (state, root) = temp_state("dup-test");
        let hello_sha = sha256_file_hex_bytes(b"hello bugreport");
        let ok_id = "job-1766851200000-000201-match";
        let other_id = "job-1766851200001-000202-other";
        let err_id = "job-1766851200002-000203-err";
        write_disk_job(
            &root,
            ok_id,
            "bugreport-match.zip",
            b"hello bugreport",
            Some(serde_json::json!({ "job_id": ok_id, "filename": "bugreport-match.zip", "status": "done", "record_count": 3 })),
            true,
        );
        write_disk_job(
            &root,
            other_id,
            "bugreport-other.zip",
            b"something else",
            Some(serde_json::json!({ "job_id": other_id, "filename": "bugreport-other.zip", "status": "done" })),
            true,
        );
        // 同内容但失败的任务不算重复
        write_disk_job(
            &root,
            err_id,
            "bugreport-err.zip",
            b"hello bugreport",
            Some(serde_json::json!({ "job_id": err_id, "filename": "bugreport-err.zip", "status": "error", "error": "boom" })),
            false,
        );

        let matches = find_duplicate_jobs(&state, &hello_sha);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0]["job_id"].as_str(), Some(ok_id));
        assert_eq!(
            matches[0]["report_url"].as_str(),
            Some(format!("/cases/{ok_id}/report.html").as_str())
        );
        let cached = lock_inner(&state).input_hashes.clone();
        assert_eq!(cached.get(ok_id).map(String::as_str), Some(hello_sha.as_str()));
        assert!(!cached.contains_key(err_id));

        // 命中缓存后结果一致
        let again = find_duplicate_jobs(&state, &hello_sha);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0]["job_id"].as_str(), Some(ok_id));
        assert!(find_duplicate_jobs(&state, &"0".repeat(64)).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    fn sha256_file_hex_bytes(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        hex_encode(&h.finalize())
    }

    #[test]
    fn reupload_and_delete_upload_roundtrip() {
        let (state, root) = temp_state("reupload-test");
        let failed_id = "job-1766851200000-000301-fail";
        write_disk_job(
            &root,
            failed_id,
            "bugreport-NOH.zip",
            b"failed input bytes",
            Some(serde_json::json!({
                "job_id": failed_id, "filename": "bugreport-NOH.zip", "status": "error", "error": "boom"
            })),
            false,
        );

        let prep = prepare_reupload(&state, failed_id).unwrap();
        let upload_id = prep["upload_id"].as_str().unwrap().to_string();
        assert!(is_valid_upload_id(&upload_id));
        assert_eq!(prep["name"].as_str(), Some("bugreport-NOH.zip"));
        assert_eq!(prep["size"].as_u64(), Some(18));
        assert_eq!(
            prep["sha256"].as_str(),
            Some(sha256_file_hex_bytes(b"failed input bytes").as_str())
        );
        assert_eq!(
            fs::read(upload_payload_path(&state, &upload_id).unwrap()).unwrap(),
            b"failed input bytes"
        );
        assert_eq!(upload_display_name(&state, &upload_id), "bugreport-NOH.zip");
        // 原任务输入仍在
        assert!(root.join(failed_id).join("input").join("bugreport-NOH.zip").is_file());

        delete_upload(&state, &upload_id).unwrap();
        assert!(upload_payload_path(&state, &upload_id).is_none());
        assert!(!root.join("_uploads").join(&upload_id).exists());
        // 已删除的上传再次删除保持幂等
        delete_upload(&state, &upload_id).unwrap();
        assert_eq!(delete_upload(&state, "../u0123456789abcdef").unwrap_err().0, 404);
        assert_eq!(prepare_reupload(&state, "job-1766851200000-000302-missing").unwrap_err().0, 404);
        assert_eq!(prepare_reupload(&state, "../job-1-2").unwrap_err().0, 404);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn workbench_page_has_shell_views_and_expected_endpoints() {
        let h = crate::serve_workbench::WORKBENCH_HTML;
        for id in [
            "id=\"sidebar\"",
            "id=\"job-list\"",
            "id=\"new-analysis\"",
            "id=\"dropzone\"",
            "id=\"vendor-input\"",
            "id=\"start-btn\"",
            "id=\"view-home\"",
            "id=\"view-progress\"",
            "id=\"view-report\"",
            "id=\"report-frame\"",
            "id=\"progress-retry\"",
            "id=\"modal-backdrop\"",
            "id=\"ctx-menu\"",
        ] {
            assert!(h.contains(id), "workbench page missing {id}");
        }
        for endpoint in ["/api/history", "/api/duplicates", "/reupload", "/api/uploads/", "/api/jobs"] {
            assert!(h.contains(endpoint), "workbench page missing endpoint {endpoint}");
        }
        assert!(h.contains("id=\"lang-toggle\"") && h.contains("langToggle"));
        assert!(!h.contains("<script src=") && !h.contains("http://") && !h.contains("https://"));
        for banned in ["小米", "华为", "cheetah", "charge_logger", "madrid", "NOH", "MCA"] {
            assert!(
                !h.contains(banned),
                "workbench copy must not bind specific vendor/device tokens: {banned}"
            );
        }
        let rendered = crate::serve_workbench::render("tok123", "0.2.3", r"D:\reports", 8192);
        assert!(rendered.contains("\"tok123\""));
        assert!(rendered.contains("const MAX_MB = 8192;"));
        assert!(rendered.contains(r#""D:\\reports""#));
    }
}
