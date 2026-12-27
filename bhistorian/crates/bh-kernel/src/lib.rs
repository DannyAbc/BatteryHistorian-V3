//! bh-kernel（设计 7.2 / 实施文档 §2）
//!
//! M1-5：kernel trace 语义迁移（冻结 `kernel/kernel.go`、`scripts/kernel_trace.py`，
//! SRC-014/015）。纯 Rust 运行时：suspend 锚点提取、jiffy 秒→UTC 微秒转换、
//! wakesource activate/deactivate 状态机与 raw 区间；运行时不调用 Python。
//!
//! 受控入口：`parse_kernel_trace`（header → 锚点 → 转换 → 状态机 → canonical CSV）。
//! 不产 records/v1 投影；CSV 排序键 = `kernel_csv_order_key/v1`。

pub mod convert;
pub mod parse;

pub use convert::{calibrate, convert_trace, ConvertedEvent, SuspendAnchor, TraceCalibration};
pub use parse::CSV_HEADER;
pub use parse::{parse_events, render_canonical_csv, KernelWakeInterval, ParseOutcome};

/// 支持设备（`kernel/kernel.go:32-37`、`scripts/kernel_trace.py:40-45`）。
/// 设备是 codename，不从 model 猜测。
pub const SUPPORTED_DEVICES: [&str; 4] = ["hammerhead", "shamu", "flounder", "flounder_lte"];

/// trace 首部固定文本（`kernel.go:39-40` `TraceFileRE = ^# tracer: nop\n`）。
pub const TRACE_HEADER: &str = "# tracer: nop\n";

/// `kernel.IsSupportedDevice` 等价。
pub fn is_supported_device(device: &str) -> bool {
    SUPPORTED_DEVICES.contains(&device)
}

/// `kernel.IsTrace` 等价：首字节起匹配 `# tracer: nop\n`。
pub fn is_trace(content: &[u8]) -> bool {
    content.starts_with(TRACE_HEADER.as_bytes())
}

/// kernel trace 错误。
///
/// 错误出口（PLAN「错误出口」）：`UnsupportedDevice`／`NotATraceFile` 属
/// `UNSUPPORTED_FORMAT`；其余属 `INPUT_CORRUPT`。原脚本的 IndexError／静默
/// return 一律改为确定性错误（显式安全分歧，legacy ⑤）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KernelError {
    /// 非白名单设备（`kernel_trace.py:40-45`、`analyzer.go:273`）。
    UnsupportedDevice { device: String },
    /// trace 首部不是 `# tracer: nop\n`（`kernel.go:151-153`）。
    NotATraceFile,
    /// 无 suspend enter／exit（原脚本 `main:200-201` 静默 return）。
    NoSuspendData,
    /// 有效锚点 < 2（原脚本 `:85-86` 直接取 keys[1]）。
    InsufficientAnchors,
    /// 数据起点后无任何可转换事件行。
    NoConvertedEvents,
    /// 数据起点后无可识别 wakesource 行（Go `matched=false`）。
    NoWakeSourceData,
    /// 日期/小数非法（Python strptime／Go time.Parse 等价）。
    InvalidTime { detail: String },
    /// 行结构非法（jiffy 非有限、列缺失等）。
    MalformedLine { line_no: usize, detail: String },
    /// 整数/微秒溢出（不饱和为 0）。
    Overflow { detail: String },
}

impl KernelError {
    /// 稳定错误码（`contracts/error-codes.json`）：UNSUPPORTED_FORMAT／INPUT_CORRUPT。
    pub fn code(&self) -> &'static str {
        match self {
            KernelError::UnsupportedDevice { .. } | KernelError::NotATraceFile => {
                "UNSUPPORTED_FORMAT"
            }
            _ => "INPUT_CORRUPT",
        }
    }
}

impl std::fmt::Display for KernelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KernelError::UnsupportedDevice { device } => {
                write!(
                    f,
                    "device {device} not supported for kernel trace file parsing"
                )
            }
            KernelError::NotATraceFile => {
                write!(f, "trace file does not start with \"# tracer: nop\"")
            }
            KernelError::NoSuspendData => {
                write!(f, "no suspend entry/exit found in bug report")
            }
            KernelError::InsufficientAnchors => {
                write!(
                    f,
                    "kernel trace conversion needs at least 2 valid suspend anchors"
                )
            }
            KernelError::NoConvertedEvents => {
                write!(f, "no trace event could be converted to UTC")
            }
            KernelError::NoWakeSourceData => {
                write!(f, "no wake source events found in converted kernel trace")
            }
            KernelError::InvalidTime { detail } => write!(f, "invalid time: {detail}"),
            KernelError::MalformedLine { line_no, detail } => {
                write!(f, "line {line_no}: {detail}")
            }
            KernelError::Overflow { detail } => write!(f, "overflow: {detail}"),
        }
    }
}

impl std::error::Error for KernelError {}

/// 一次 kernel trace 解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelTrace {
    /// raw 区间：闭合先后序；EOF 区间按激活行序。
    pub intervals: Vec<KernelWakeInterval>,
    /// 状态机收集的非致命错误（重复 activate／孤立 deactivate／未知 transition／
    /// 非法时间），按 wire 顺序。
    pub errors: Vec<String>,
    /// canonical CSV（`kernel_csv_order_key/v1` 升序，6 列＋header）。
    pub csv: String,
}

/// kernel trace 全链路（`kernel.IsTrace` → `kernel_trace.py` 转换 → `kernel.Parse`）。
///
/// 顺序契约：header 与设备校验先于转换（未知设备在转换前失败）；锚点不足、
/// 无转换输出、无可识别 wakesource 行均为确定性错误，不返回空成功。
pub fn parse_kernel_trace(
    trace: &str,
    bugreport: &str,
    device: &str,
) -> Result<KernelTrace, KernelError> {
    if !is_trace(trace.as_bytes()) {
        return Err(KernelError::NotATraceFile);
    }
    let calibration = calibrate(bugreport, device)?;
    let events = convert_trace(trace, &calibration)?;
    let outcome = parse_events(&events);
    if !outcome.matched {
        return Err(KernelError::NoWakeSourceData);
    }
    let csv = render_canonical_csv(&outcome.intervals);
    Ok(KernelTrace {
        intervals: outcome.intervals,
        errors: outcome.errors,
        csv,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUGREPORT: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:5.1/LMY47D/123456:user/release-keys'\n\
------ SECTION DUMPSYS (dmesg) ------\n\
[  10.000000] PM: suspend entry 2015-05-28 19:50:00.000000000 UTC\n\
[  10.000000] Suspending console (enabled)\n\
[  12.000000] PM: suspend exit 2015-05-28 19:50:02.000000000 UTC\n\
[  20.000000] PM: suspend entry 2015-05-28 19:50:10.000000000 UTC\n\
[  20.000000] Suspending console (enabled)\n\
[  22.000000] PM: suspend exit 2015-05-28 19:50:12.000000000 UTC\n";

    const TRACE: &str = "# tracer: nop\n\
# buffer stats: buffer started\n\
# TASK-PID CPU# |||| TIMESTAMP FUNCTION\n\
<idle>-0 [001] d..2 10.100000: wakeup_source_activate: [timerfd] state=0x1\n\
<idle>-0 [001] d..2 10.900000: wakeup_source_deactivate: [timerfd] state=0x2\n\
<idle>-0 [001] d..2 20.100000: wakeup_source_activate: eventpoll state=0x3\n\
<idle>-0 [001] d..2 20.900000: wakeup_source_deactivate: eventpoll state=0x4\n";

    #[test]
    fn kernel_parse_kernel_trace_full_chain() {
        let out = parse_kernel_trace(TRACE, BUGREPORT, "hammerhead").unwrap();
        assert_eq!(
            out.csv,
            "metric,type,start_time,end_time,value,opt\n\
Kernel Wakesource,service,1432842600100,1432842600900,[timerfd],\n\
Kernel Wakesource,service,1432842610100,1432842610900,eventpoll,\n"
        );
        assert_eq!(out.intervals.len(), 2);
        assert!(out.errors.is_empty());
    }

    #[test]
    fn kernel_parse_kernel_trace_rejects_bad_header_and_device() {
        assert_eq!(
            parse_kernel_trace("not a trace\n", BUGREPORT, "hammerhead").unwrap_err(),
            KernelError::NotATraceFile
        );
        let err = parse_kernel_trace(TRACE, BUGREPORT, "unknown").unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        assert_eq!(
            err.to_string(),
            "device unknown not supported for kernel trace file parsing"
        );
    }

    #[test]
    fn kernel_parse_kernel_trace_rejects_no_wakesource() {
        // 事件行可转换时间，但第 4 列起无 `<transition>:` token → WakeSourceRE 不匹配。
        let trace = "# tracer: nop\n# buffer stats: buffer started\n\
<idle>-0 [001] d..2 10.100000: sched_switch prev_comm=swapper\n";
        assert_eq!(
            parse_kernel_trace(trace, BUGREPORT, "hammerhead").unwrap_err(),
            KernelError::NoWakeSourceData
        );
    }

    #[test]
    fn kernel_is_trace_requires_exact_header() {
        assert!(is_trace(b"# tracer: nop\nrest"));
        assert!(!is_trace(b"# tracer: nop"));
        assert!(!is_trace(b"# tracer: function\n"));
    }
}
