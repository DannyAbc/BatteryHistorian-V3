//! CSV 沉降抽象（M1-2-b；M1-2-c 补齐真实格式化）。
//!
//! 真实 CSV 状态机见 `csv_state`；本模块保留 `CsvSink` 调用面、`RecordingCsv`（测试用）
//! 与 `CsvEntry` 实现。`AppCPUUsage`/`PowerState` 的 value 用 Go `time.Duration.String()`
//! 文本（GO:200-206、GO:286-288；本模块 `go_duration_string` 手工复刻 stdlib `time`）。
//! 锚点：`csv.State.AddEntry` / `AddEntryWithOpt` / `AddOptToEntry` / `PrintInstantEvent` /
//! `PrintAllReset` / `AddRebootEvent` / `HasRebootEvent` / `PrintRebootEvent` /
//! `StartWakeupReason` / `EndWakeupReason`。

use crate::types::{AppCPUUsage, PowerState, ServiceUID, TsBool, TsInt, TsString};

/// CSV 条目（对应 `csv.Entry` 的 desc/start/type/value/opt，另带区间键）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvEvent {
    pub desc: String,
    pub key: String,
    pub event_type: String,
    pub start: i64,
    pub value: String,
    pub opt: String,
}

/// `csv.EntryState` 接口（GetStartTime/GetType/GetKey/GetValue）的 Rust 形态。
pub trait CsvEntry {
    /// `GetStartTime`：`AddEntryWithOpt` 用它判断「尚未开始」（CSV:213）。
    fn csv_start_time(&self) -> i64;
    fn csv_type(&self) -> String;
    fn csv_key(&self, desc: &str) -> String;
    fn csv_value(&self) -> String;
}

impl CsvEntry for ServiceUID {
    fn csv_start_time(&self) -> i64 {
        self.start
    }
    fn csv_type(&self) -> String {
        "service".to_string()
    }
    fn csv_key(&self, _desc: &str) -> String {
        format!("{}:{}", self.uid, self.service)
    }
    fn csv_value(&self) -> String {
        self.service.clone()
    }
}

impl CsvEntry for TsInt {
    fn csv_start_time(&self) -> i64 {
        self.start
    }
    fn csv_type(&self) -> String {
        "int".to_string()
    }
    fn csv_key(&self, _desc: &str) -> String {
        String::new()
    }
    fn csv_value(&self) -> String {
        self.value.to_string()
    }
}

impl CsvEntry for TsBool {
    fn csv_start_time(&self) -> i64 {
        self.start
    }
    fn csv_type(&self) -> String {
        "bool".to_string()
    }
    fn csv_key(&self, _desc: &str) -> String {
        String::new()
    }
    fn csv_value(&self) -> String {
        if self.value { "true" } else { "false" }.to_string()
    }
}

impl CsvEntry for TsString {
    fn csv_start_time(&self) -> i64 {
        self.start
    }
    fn csv_type(&self) -> String {
        "string".to_string()
    }
    fn csv_key(&self, _desc: &str) -> String {
        String::new()
    }
    fn csv_value(&self) -> String {
        self.value.clone()
    }
}

impl CsvEntry for AppCPUUsage {
    fn csv_start_time(&self) -> i64 {
        self.start
    }
    fn csv_type(&self) -> String {
        "summary".to_string()
    }
    fn csv_key(&self, _desc: &str) -> String {
        format!("{}({})", self.uid, self.start)
    }
    /// `GetValue`（GO:200-206）：`<pkg|UID n>~<userTime>~<systemTime>`（Duration 文本）。
    fn csv_value(&self) -> String {
        let name = if self.pkg_name.is_empty() {
            format!("UID {}", self.uid)
        } else {
            self.pkg_name.clone()
        };
        format!(
            "{}~{}~{}",
            name,
            go_duration_string(self.user_time),
            go_duration_string(self.system_time)
        )
    }
}

impl CsvEntry for PowerState {
    fn csv_start_time(&self) -> i64 {
        self.start
    }
    fn csv_type(&self) -> String {
        "summary".to_string()
    }
    fn csv_key(&self, _desc: &str) -> String {
        format!("{}({})", self.name, self.battery_level)
    }
    /// `GetValue`（GO:286-288）：`<name>~<time 文本>~<count>`。
    fn csv_value(&self) -> String {
        format!(
            "{}~{}~{}",
            self.name,
            go_duration_string(self.time),
            self.count
        )
    }
}

/// `powerStateTimer`：只把时长写进 CSV（GO:312-325）。
pub struct PowerStateTimer<'a>(pub &'a PowerState);

impl CsvEntry for PowerStateTimer<'_> {
    fn csv_start_time(&self) -> i64 {
        self.0.start
    }
    fn csv_type(&self) -> String {
        "float".to_string()
    }
    fn csv_key(&self, desc: &str) -> String {
        self.0.csv_key(desc)
    }
    fn csv_value(&self) -> String {
        format!("{:.3}", self.0.time as f64 / 60_000.0)
    }
}

/// `csv.State` 的调用面（本批所需子集）。
pub trait CsvSink {
    fn add_entry(&mut self, desc: &str, entry: &dyn CsvEntry, start: i64);
    fn add_entry_with_opt(&mut self, desc: &str, entry: &dyn CsvEntry, start: i64, opt: &str);
    fn add_opt_to_entry(&mut self, desc: &str, entry: &dyn CsvEntry, opt: &str);
    fn print_instant_event(&mut self, event: CsvEvent);
    fn print_all_reset(&mut self, start: i64);
    fn add_reboot_event(&mut self, ts: i64);
    fn has_reboot_event(&self) -> bool;
    fn print_reboot_event(&mut self, ts: i64);
    fn start_wakeup_reason(&mut self, service: &str, ts: i64);
    fn end_wakeup_reason(&mut self, service: &str, ts: i64) -> Result<(), String>;
}

/// 记录型 sink：按调用顺序记录，供测试断言。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsvCall {
    Entry(CsvEvent),
    AllReset(i64),
    RebootEvent(i64),
    PrintReboot(i64),
    StartWakeup { service: String, ts: i64 },
    EndWakeup { service: String, ts: i64 },
}

#[derive(Debug, Default, Clone)]
pub struct RecordingCsv {
    pub calls: Vec<CsvCall>,
    reboot_pending: Option<i64>,
}

impl RecordingCsv {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> Vec<&CsvEvent> {
        self.calls
            .iter()
            .filter_map(|c| match c {
                CsvCall::Entry(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    pub fn entries_with_desc(&self, desc: &str) -> Vec<&CsvEvent> {
        self.entries()
            .into_iter()
            .filter(|e| e.desc == desc)
            .collect()
    }

    /// 合并相邻的完全相同调用（`AddEntryWithOpt` 双调用约定在 csv.State 中只产出一行）。
    /// 仅用于把「调用序列」还原为「语义事件序列」；真实文本格式化属 M1-2-c。
    pub fn unique_entries_with_desc(&self, desc: &str) -> Vec<&CsvEvent> {
        let mut out: Vec<&CsvEvent> = Vec::new();
        for e in self.entries_with_desc(desc) {
            if out.last().is_some_and(|prev| *prev == e) {
                continue;
            }
            out.push(e);
        }
        out
    }
}

impl CsvSink for RecordingCsv {
    fn add_entry(&mut self, desc: &str, entry: &dyn CsvEntry, start: i64) {
        self.calls.push(CsvCall::Entry(CsvEvent {
            desc: desc.to_string(),
            key: entry.csv_key(desc),
            event_type: entry.csv_type(),
            start,
            value: entry.csv_value(),
            opt: String::new(),
        }));
    }

    fn add_entry_with_opt(&mut self, desc: &str, entry: &dyn CsvEntry, start: i64, opt: &str) {
        self.calls.push(CsvCall::Entry(CsvEvent {
            desc: desc.to_string(),
            key: entry.csv_key(desc),
            event_type: entry.csv_type(),
            start,
            value: entry.csv_value(),
            opt: opt.to_string(),
        }));
    }

    fn add_opt_to_entry(&mut self, desc: &str, entry: &dyn CsvEntry, opt: &str) {
        let key = entry.csv_key(desc);
        // 覆盖对应条目的 opt（GO:228-238 AddOptToEntry 语义：未命中不做任何事）。
        for call in self.calls.iter_mut().rev() {
            if let CsvCall::Entry(e) = call {
                if e.desc == desc && e.key == key {
                    e.opt = opt.to_string();
                    return;
                }
            }
        }
    }

    fn print_instant_event(&mut self, event: CsvEvent) {
        self.calls.push(CsvCall::Entry(event));
    }

    fn print_all_reset(&mut self, start: i64) {
        self.calls.push(CsvCall::AllReset(start));
    }

    fn add_reboot_event(&mut self, ts: i64) {
        self.reboot_pending = Some(ts);
        self.calls.push(CsvCall::RebootEvent(ts));
    }

    fn has_reboot_event(&self) -> bool {
        self.reboot_pending.is_some()
    }

    fn print_reboot_event(&mut self, ts: i64) {
        if self.reboot_pending.take().is_some() {
            self.calls.push(CsvCall::PrintReboot(ts));
        }
    }

    fn start_wakeup_reason(&mut self, service: &str, ts: i64) {
        self.calls.push(CsvCall::StartWakeup {
            service: service.to_string(),
            ts,
        });
    }

    fn end_wakeup_reason(&mut self, service: &str, ts: i64) -> Result<(), String> {
        self.calls.push(CsvCall::EndWakeup {
            service: service.to_string(),
            ts,
        });
        Ok(())
    }
}

/// Go `time.Duration.String()`（stdlib time/format.go）对毫秒值的等价实现。
///
/// 例：`0` → `0s`、`1500` → `1.5s`、`61001` → `1m1.001s`、`250` → `250ms`。
pub fn go_duration_string(ms: i64) -> String {
    if ms == 0 {
        return "0s".to_string();
    }
    let neg = ms < 0;
    let ns: u128 = (ms as i128).unsigned_abs() * 1_000_000;
    let mut out = String::new();
    if ns < 1_000_000_000 {
        // < 1s：按 ns/µs/ms 取最小可用单位，小数位分别 0/3/6。
        let (prec, unit) = if ns < 1_000 {
            (0usize, "ns")
        } else if ns < 1_000_000 {
            (3, "µs")
        } else {
            (6, "ms")
        };
        let (int, frac) = split_frac(ns, prec);
        out.push_str(&format!("{}{}{}", int, frac, unit));
    } else {
        // >= 1s：秒 + 9 位小数（毫秒即 .001 形态），分钟/小时仅在非零时出现。
        let (secs, frac) = split_frac(ns, 9);
        let s = secs % 60;
        let mut rest = secs / 60;
        if rest > 0 {
            let m = rest % 60;
            rest /= 60;
            if rest > 0 {
                out.push_str(&format!("{}h", rest));
            }
            out.push_str(&format!("{}m", m));
        }
        out.push_str(&format!("{}{}s", s, frac));
    }
    if neg {
        format!("-{}", out)
    } else {
        out
    }
}

/// 把 `u` 按 `prec` 位小数拆成（整数部分, ".ddd" 或空串），尾部零不打印。
fn split_frac(u: u128, prec: usize) -> (u128, String) {
    if prec == 0 {
        return (u, String::new());
    }
    let div = 10u128.pow(prec as u32);
    let int = u / div;
    let rem = u % div;
    if rem == 0 {
        return (int, String::new());
    }
    let digits = format!("{:0width$}", rem, width = prec);
    (int, format!(".{}", digits.trim_end_matches('0')))
}

#[cfg(test)]
mod go_duration_tests {
    use super::go_duration_string;

    /// 推导依据：Go `time.Duration.String()`（stdlib time/format.go）。
    #[test]
    fn matches_go_duration_string() {
        assert_eq!(go_duration_string(0), "0s");
        assert_eq!(go_duration_string(1), "1ms");
        assert_eq!(go_duration_string(250), "250ms");
        assert_eq!(go_duration_string(1000), "1s");
        assert_eq!(go_duration_string(1500), "1.5s");
        assert_eq!(go_duration_string(61001), "1m1.001s");
        assert_eq!(go_duration_string(3661001), "1h1m1.001s");
        assert_eq!(go_duration_string(-1500), "-1.5s");
    }
}
