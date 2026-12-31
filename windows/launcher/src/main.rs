// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
//! BH-V3 Windows 桌面启动器（`bh-desktop.exe`）。
//!
//! 职责边界与 macOS 外壳 `ServerManager` 对齐：启动同目录的 `bhistorian serve --port 0 --no-open`
//! 子进程，从 stderr 读取带一次性 token 的启动地址，等 `/api/health` 就绪后用 Edge 应用窗口
//! （`--app`）打开 `/app` 工作台；窗口关闭或启动器退出时停止本地服务（Windows Job Object 兜底）。
//! 没有 Edge 时退回默认浏览器。

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("bh-desktop 仅支持 Windows；其它平台请直接运行 `bhistorian serve`。");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::fs::{create_dir_all, OpenOptions};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::{mpsc, Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    struct BasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    struct ExtendedLimitInformation {
        basic_limit_information: BasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: u32,
            info: *const c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
    }

    struct JobObject {
        handle: *mut c_void,
    }

    impl JobObject {
        fn new_kill_on_close() -> Option<Self> {
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let info = ExtendedLimitInformation {
                    basic_limit_information: BasicLimitInformation {
                        per_process_user_time_limit: 0,
                        per_job_user_time_limit: 0,
                        limit_flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                        minimum_working_set_size: 0,
                        maximum_working_set_size: 0,
                        active_process_limit: 0,
                        affinity: 0,
                        priority_class: 0,
                        scheduling_class: 0,
                    },
                    io_info: IoCounters {
                        read_operation_count: 0,
                        write_operation_count: 0,
                        other_operation_count: 0,
                        read_transfer_count: 0,
                        write_transfer_count: 0,
                        other_transfer_count: 0,
                    },
                    process_memory_limit: 0,
                    job_memory_limit: 0,
                    peak_process_memory_used: 0,
                    peak_job_memory_used: 0,
                };
                let ok = SetInformationJobObject(
                    handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    &info as *const ExtendedLimitInformation as *const c_void,
                    std::mem::size_of::<ExtendedLimitInformation>() as u32,
                );
                if ok == 0 {
                    CloseHandle(handle);
                    return None;
                }
                Some(Self { handle })
            }
        }

        fn assign(&self, child: &Child) -> bool {
            unsafe { AssignProcessToJobObject(self.handle, child.as_raw_handle() as *mut c_void) != 0 }
        }
    }

    impl Drop for JobObject {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn message_box(title: &str, body: &str, warning: bool) {
        let t = wide(title);
        let b = wide(body);
        let utype = if warning { 0x30 } else { 0x40 };
        unsafe {
            MessageBoxW(std::ptr::null_mut(), b.as_ptr(), t.as_ptr(), utype);
        }
    }

    fn local_app_data() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
    }

    fn find_bhistorian() -> Option<PathBuf> {
        if let Some(custom) = std::env::var_os("BHISTORIAN_BIN") {
            let p = PathBuf::from(custom);
            if p.is_file() {
                return Some(p);
            }
        }
        let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let candidates = [
            exe_dir.join("bhistorian.exe"),
            exe_dir.join("cli").join("bhistorian.exe"),
        ];
        candidates.into_iter().find(|p| p.is_file())
    }

    fn find_edge() -> Option<PathBuf> {
        if let Some(custom) = std::env::var_os("BH_EDGE_BIN") {
            let p = PathBuf::from(custom);
            if p.is_file() {
                return Some(p);
            }
        }
        let mut roots: Vec<PathBuf> = Vec::new();
        for var in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
            if let Some(v) = std::env::var_os(var) {
                roots.push(PathBuf::from(v));
            }
        }
        roots.push(PathBuf::from(r"C:\Program Files (x86)"));
        roots.push(PathBuf::from(r"C:\Program Files"));
        for root in roots {
            let p = root
                .join("Microsoft")
                .join("Edge")
                .join("Application")
                .join("msedge.exe");
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    fn extract_launch_url(line: &str) -> Option<String> {
        let start = line.find("http://127.0.0.1:")?;
        let rest = &line[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '）' || c == ')' || c == '"')
            .unwrap_or(rest.len());
        let url = &rest[..end];
        let (base, token) = url.split_once("/?t=")?;
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(format!("{base}/?t={token}"))
    }

    fn health_ok(port: u16) -> bool {
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let req = format!(
            "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        );
        if stream.write_all(req.as_bytes()).is_err() {
            return false;
        }
        let mut buf = [0u8; 256];
        let n = stream.read(&mut buf).unwrap_or(0);
        let head = String::from_utf8_lossy(&buf[..n]);
        head.starts_with("HTTP/1.1 200")
    }

    fn open_with_default_browser(url: &str) {
        let _ = Command::new("cmd.exe")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    fn stop_child(child: &mut Child) {
        let _ = child.kill();
        let _ = child.wait();
    }

    pub(super) fn run() {
        let support = local_app_data().join("BH-V3");
        let reports = support.join("reports");
        let logs = support.join("logs");
        let log_path = logs.join("serve.log");
        if let Err(e) = create_dir_all(&reports).and_then(|_| create_dir_all(&logs)) {
            message_box(
                "BH-V3",
                &format!("无法创建数据目录：{}（{e}）", support.display()),
                true,
            );
            return;
        }

        let Some(bh) = find_bhistorian() else {
            message_box(
                "BH-V3",
                "找不到内置的 bhistorian.exe，请确认 BH-V3 目录完整（bhistorian.exe 应与 bh-desktop.exe 位于同一目录）。",
                true,
            );
            return;
        };

        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .ok();
        let log_arc = Arc::new(Mutex::new(log_file));
        let write_log = |line: &str| {
            if let Ok(mut guard) = log_arc.lock() {
                if let Some(f) = guard.as_mut() {
                    let _ = writeln!(f, "{line}");
                    let _ = f.flush();
                }
            }
        };
        write_log(&format!("=== bh-desktop 启动：{} ===", bh.display()));

        let mut cmd = Command::new(&bh);
        cmd.args([
            "serve",
            "--port",
            "0",
            "--bind",
            "127.0.0.1",
            "--no-open",
            "--out-dir",
        ])
        .arg(&reports)
        .args(["--max-upload-mb", "8192", "--max-uncompressed-mb", "8192"])
        .current_dir(&support)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
        if let Some(dir) = bh.parent() {
            let vendor = dir.join("bh-vendor-convert.exe");
            if vendor.is_file() {
                cmd.env("BH_VENDOR_CONVERT", &vendor);
            }
        }
        let mut server = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                message_box("BH-V3", &format!("无法启动本地分析服务：{e}"), true);
                return;
            }
        };
        let job = JobObject::new_kill_on_close();
        if let Some(j) = &job {
            j.assign(&server);
        }

        let (tx, rx) = mpsc::channel::<String>();
        let log_err = Arc::clone(&log_arc);
        if let Some(stderr) = server.stderr.take() {
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Ok(mut guard) = log_err.lock() {
                        if let Some(f) = guard.as_mut() {
                            let _ = writeln!(f, "{line}");
                        }
                    }
                    let _ = tx.send(line);
                }
            });
        }
        let log_out = Arc::clone(&log_arc);
        if let Some(stdout) = server.stdout.take() {
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Ok(mut guard) = log_out.lock() {
                        if let Some(f) = guard.as_mut() {
                            let _ = writeln!(f, "{line}");
                        }
                    }
                }
            });
        }

        let deadline = Instant::now() + Duration::from_secs(30);
        let mut launch_url: Option<String> = None;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(line) => {
                    if let Some(url) = extract_launch_url(&line) {
                        launch_url = Some(url);
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Ok(Some(status)) = server.try_wait() {
                        message_box(
                            "BH-V3",
                            &format!(
                                "本地分析服务启动失败（退出代码 {}）。详情见日志：{}",
                                status.code().unwrap_or(-1),
                                log_path.display()
                            ),
                            true,
                        );
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let Some(launch_url) = launch_url else {
            stop_child(&mut server);
            message_box(
                "BH-V3",
                &format!(
                    "等待本地分析服务启动超时。详情见日志：{}",
                    log_path.display()
                ),
                true,
            );
            return;
        };

        let Some((base, token)) = launch_url.split_once("/?t=") else {
            stop_child(&mut server);
            message_box("BH-V3", "本地服务返回的启动地址格式异常。", true);
            return;
        };
        let port: u16 = base
            .rsplit(':')
            .next()
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        let app_url = format!("{base}/app?t={token}");

        let ready_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < ready_deadline && !health_ok(port) {
            thread::sleep(Duration::from_millis(150));
        }

        if let Some(edge) = find_edge() {
            let profile = support.join("edge-profile");
            let _ = create_dir_all(&profile);
            write_log(&format!("Edge: {} / {app_url}", edge.display()));
            let edge_child = Command::new(&edge)
                .arg(format!("--app={app_url}"))
                .arg(format!("--user-data-dir={}", profile.display()))
                .args([
                    "--window-size=1340,840",
                    "--no-first-run",
                    "--no-default-browser-check",
                    "--disable-sync",
                    "--disable-background-mode",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(mut edge_child) = edge_child {
                loop {
                    if let Ok(Some(_)) = edge_child.try_wait() {
                        break;
                    }
                    if let Ok(Some(status)) = server.try_wait() {
                        message_box(
                            "BH-V3",
                            &format!(
                                "本地分析服务异常退出（退出代码 {}）。详情见日志：{}",
                                status.code().unwrap_or(-1),
                                log_path.display()
                            ),
                            true,
                        );
                        let _ = edge_child.kill();
                        break;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
                stop_child(&mut server);
                drop(job);
                return;
            }
        }

        write_log("未找到可用的 Edge，退回默认浏览器");
        open_with_default_browser(&app_url);
        message_box(
            "BH-V3",
            &format!(
                "BH-V3 已在默认浏览器中打开工作台。\n点击“确定”将退出并停止本地分析服务。\n\n输出目录：{}\n日志：{}",
                reports.display(),
                log_path.display()
            ),
            false,
        );
        stop_child(&mut server);
        drop(job);
    }
}
