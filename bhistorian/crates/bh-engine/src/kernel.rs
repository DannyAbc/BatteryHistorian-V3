//! M1-5 kernel trace 双输入编排：bugreport＋trace → 预算/熵扫描 →
//! `bh_kernel::parse_kernel_trace`（header → 锚点 → 转换 → 状态机）→ canonical CSV。
//!
//! 错误出口（PLAN「错误出口」）：未知设备／非 trace 文件 → `UnsupportedFormat`
//! （`analyzer.go:273` 原文 `device <name> not supported for kernel trace file parsing`）；
//! 缺锚点／坏行／非法时间／状态机错误 → `InputCorrupt`；I/O → `SourceError::Io`。
//! 显式安全分歧：原脚本锚点不足可 IndexError、缺 suspend 数据静默 return，
//! 此处一律确定性报错，不返回空成功。

use std::path::Path;

use bh_source::{scan_reader, SourceBudget, SourceError};

use crate::EngineError;

/// kernel-trace 提取结果（`kernel-trace/v1`）：raw 区间 + canonical CSV。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelTraceOutcome {
    /// raw 区间：闭合先后序；EOF 区间按激活行序。
    pub intervals: Vec<bh_kernel::KernelWakeInterval>,
    /// canonical CSV（成功出口唯一 stdout 内容；`kernel_csv_order_key/v1` 升序）。
    pub csv: String,
}

/// `kernel-trace --bugreport --trace --device` 引擎入口。
///
/// 顺序契约：设备校验先于读取与转换；trace 首部必须匹配 `# tracer: nop\n`。
pub fn extract_kernel_trace(
    bugreport: &Path,
    trace: &Path,
    device: &str,
    budget: &SourceBudget,
) -> Result<KernelTraceOutcome, EngineError> {
    // 未知设备在转换前失败（`kernel_trace.py:40-45` + `analyzer.go:271-274`）。
    if !bh_kernel::is_supported_device(device) {
        return Err(EngineError::Source(SourceError::UnsupportedFormat {
            detail: format!("device {device} not supported for kernel trace file parsing"),
        }));
    }
    let bugreport_bytes = read_scan(bugreport, budget)?;
    let trace_bytes = read_scan(trace, budget)?;

    let bugreport_text = std::str::from_utf8(&bugreport_bytes).map_err(|e| {
        EngineError::Source(SourceError::InputCorrupt {
            detail: format!("{}: not valid UTF-8: {e}", bugreport.display()),
        })
    })?;
    let trace_text = std::str::from_utf8(&trace_bytes).map_err(|e| {
        EngineError::Source(SourceError::InputCorrupt {
            detail: format!("{}: not valid UTF-8: {e}", trace.display()),
        })
    })?;

    let parsed =
        bh_kernel::parse_kernel_trace(trace_text, bugreport_text, device).map_err(kernel_error)?;
    // 状态机收集的非致命错误（重复 activate／孤立 deactivate／未知 transition／
    // 非法时间）按 wire 顺序拼接为 INPUT_CORRUPT，不发布部分 CSV。
    if !parsed.errors.is_empty() {
        return Err(EngineError::Source(SourceError::InputCorrupt {
            detail: parsed.errors.join("\n"),
        }));
    }
    Ok(KernelTraceOutcome {
        intervals: parsed.intervals,
        csv: parsed.csv,
    })
}

/// 读文件 + 预算/哈希扫描（与 powermonitor 同口径；I/O → INPUT_IO）。
fn read_scan(path: &Path, budget: &SourceBudget) -> Result<Vec<u8>, EngineError> {
    let bytes = std::fs::read(path).map_err(|e| {
        EngineError::Source(SourceError::Io {
            detail: format!("{}: {e}", path.display()),
        })
    })?;
    let _ = scan_reader(&bytes[..], budget)?;
    Ok(bytes)
}

/// `bh_kernel::KernelError` → 引擎错误（UNSUPPORTED_FORMAT／INPUT_CORRUPT）。
fn kernel_error(e: bh_kernel::KernelError) -> EngineError {
    let detail = e.to_string();
    EngineError::Source(if e.code() == "UNSUPPORTED_FORMAT" {
        SourceError::UnsupportedFormat { detail }
    } else {
        SourceError::InputCorrupt { detail }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/kernel")
            .join(name)
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bh-engine-kernel-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const EXPECTED_CSV: &str = "metric,type,start_time,end_time,value,opt\n\
Kernel Wakesource,service,1432842600100,1432842600900,[timerfd],\n\
Kernel Wakesource,service,1432842610100,1432842610900,eventpoll,\n";

    #[test]
    fn kernel_extract_all_four_devices() {
        for device in bh_kernel::SUPPORTED_DEVICES {
            let bugreport = fixture(&format!("synthetic-{device}.bugreport.txt"));
            let trace = fixture(&format!("synthetic-{device}.trace.txt"));
            let out =
                extract_kernel_trace(&bugreport, &trace, device, &SourceBudget::default()).unwrap();
            assert_eq!(out.csv, EXPECTED_CSV, "device {device}");
            assert_eq!(out.intervals.len(), 2, "device {device}");
            assert_eq!(out.intervals[0].wake_source, "[timerfd]");
            assert_eq!(out.intervals[0].start_utc_ms, 1_432_842_600_100);
            assert_eq!(out.intervals[0].end_utc_ms, 1_432_842_600_900);
            assert_eq!(out.intervals[1].wake_source, "eventpoll");
            assert_eq!(out.intervals[1].start_utc_ms, 1_432_842_610_100);
            // 源行号（trace 1 起始，数据事件在第 4/5/6/7 行）。
            assert_eq!(out.intervals[0].activate_line, 4);
            assert_eq!(out.intervals[0].close_line, Some(5));
        }
    }

    #[test]
    fn kernel_extract_unknown_device_is_unsupported_format() {
        let bugreport = fixture("synthetic-hammerhead.bugreport.txt");
        let trace = fixture("synthetic-hammerhead.trace.txt");
        let err = extract_kernel_trace(&bugreport, &trace, "unknown", &SourceBudget::default())
            .unwrap_err();
        let EngineError::Source(SourceError::UnsupportedFormat { detail }) = err else {
            panic!("未知设备必须是 UNSUPPORTED_FORMAT: {err}");
        };
        assert_eq!(
            detail,
            "device unknown not supported for kernel trace file parsing"
        );
    }

    #[test]
    fn kernel_extract_single_anchor_is_input_corrupt() {
        let dir = temp_dir("oneanchor");
        let bugreport = dir.join("one.bugreport.txt");
        std::fs::write(
            &bugreport,
            "[  10.000000] PM: suspend entry 2015-05-28 19:50:00.000000000 UTC\n\
[  10.000000] Suspending console (enabled)\n\
[  12.000000] PM: suspend exit 2015-05-28 19:50:02.000000000 UTC\n",
        )
        .unwrap();
        let trace = fixture("synthetic-hammerhead.trace.txt");
        let err = extract_kernel_trace(&bugreport, &trace, "hammerhead", &SourceBudget::default())
            .unwrap_err();
        assert!(
            matches!(err, EngineError::Source(SourceError::InputCorrupt { .. })),
            "单锚点必须是 INPUT_CORRUPT: {err}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn kernel_extract_bad_header_is_unsupported_format() {
        let dir = temp_dir("header");
        let trace = dir.join("bad.trace.txt");
        std::fs::write(&trace, "# tracer: function\n10.1: x\n").unwrap();
        let bugreport = fixture("synthetic-hammerhead.bugreport.txt");
        let err = extract_kernel_trace(&bugreport, &trace, "hammerhead", &SourceBudget::default())
            .unwrap_err();
        assert!(
            matches!(
                err,
                EngineError::Source(SourceError::UnsupportedFormat { .. })
            ),
            "非法 trace header 必须是 UNSUPPORTED_FORMAT: {err}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn kernel_extract_missing_trace_is_input_io() {
        let bugreport = fixture("synthetic-hammerhead.bugreport.txt");
        let err = extract_kernel_trace(
            &bugreport,
            &fixture("no-such-trace.txt"),
            "hammerhead",
            &SourceBudget::default(),
        )
        .unwrap_err();
        assert!(
            matches!(err, EngineError::Source(SourceError::Io { .. })),
            "缺失 trace 必须是 INPUT_IO: {err}"
        );
    }

    #[test]
    fn kernel_extract_transition_errors_are_input_corrupt() {
        let dir = temp_dir("transition");
        let trace = dir.join("dup.trace.txt");
        std::fs::write(
            &trace,
            "# tracer: nop\n\
# buffer stats: buffer started\n\
<idle>-0 [001] d..2 10.100000: wakeup_source_activate: [timerfd] state=0x1\n\
<idle>-0 [001] d..2 10.200000: wakeup_source_activate: [timerfd] state=0x2\n\
<idle>-0 [001] d..2 10.900000: wakeup_source_deactivate: [timerfd] state=0x3\n",
        )
        .unwrap();
        let bugreport = fixture("synthetic-hammerhead.bugreport.txt");
        let err = extract_kernel_trace(&bugreport, &trace, "hammerhead", &SourceBudget::default())
            .unwrap_err();
        let EngineError::Source(SourceError::InputCorrupt { detail }) = err else {
            panic!("重复 activate 必须是 INPUT_CORRUPT: {err}");
        };
        assert_eq!(
            detail,
            "two positive transitions for \"Kernel Wakesource\", wakesource \"[timerfd]\""
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
