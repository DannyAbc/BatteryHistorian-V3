//! 真实 CSV 状态机（M1-2-c）。
//!
//! `CSV` = 冻结树 `csv/csv.go`。锚点：常量 CSV:27-39、`StartEvent`/`EndEvent`/`HasEvent`
//! CSV:84-114、`NewState` CSV:154-163、reboot 三方法 CSV:166-188、`AddEntry`/`AddEntryWithOpt`
//! CSV:192-227、`AddOptToEntry` CSV:231-237、`stripQuotes` CSV:241-248、`Print` CSV:251-264、
//! `PrintEvent` CSV:267-269、`PrintInstantEvent` CSV:272-274、`assignRunningEvent` CSV:279-287、
//! wakeup reason 组 CSV:290-357、`PrintAllReset` CSV:360-370、`PrintActiveEvent` CSV:374-381。
//!
//! 写出目标为内部 `String` 缓冲（Go 侧为 `io.Writer`）：`AnalyzeHistory` 决定把缓冲接到
//! 真实输出还是丢弃。字段引号规则手写复刻 Go `encoding/csv` Writer 的 `fieldNeedsQuotes`
//! （stdlib csv/writer.go）：字段含 `,` `"` `\r` `\n`、等于 `\.`、或以空白字符开头时整体加
//! 双引号，内部 `"` 双写；行尾 `\n`。
//!
//! 偏差：`entries` 用 `BTreeMap`（按 metric+identifier 定序）代替 Go map 的随机迭代序；
//! `PrintAllReset` 的逐项输出顺序因此确定，测试统一用归一化比较。

use std::collections::BTreeMap;

use crate::csv_sink::{CsvEntry, CsvEvent, CsvSink};

/// `FileHeader`（CSV:29）。
pub const FILE_HEADER: &str = "metric,type,start_time,end_time,value,opt";
/// `UnknownWakeup`（CSV:32）。
pub const UNKNOWN_WAKEUP: &str = "Unknown wakeup reason";
/// `CPURunning`（CSV:35）。
pub const CPU_RUNNING: &str = "CPU running";
/// `Reboot`（CSV:38）。
pub const REBOOT: &str = "Reboot";

/// `csv.Entry`（CSV:42-54）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CsvRecord {
    pub desc: String,
    pub start: i64,
    pub event_type: String,
    pub value: String,
    pub opt: String,
    pub identifier: String,
}

/// `RunningEvent`（CSV:116-119）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct RunningEvent {
    entry: CsvRecord,
    end: i64,
}

/// `wakeupReason`（CSV:121-124）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct WakeupReason {
    name: String,
    start: i64,
}

/// `csv.State`（CSV:127-146）。
#[derive(Debug, Clone, Default)]
pub struct CsvState {
    out: String,
    entries: BTreeMap<(String, String), CsvRecord>,
    running_event: Option<RunningEvent>,
    wakeup_reason_buf: String,
    cur_wakeup_reason: Option<WakeupReason>,
    reboot_event: Option<CsvRecord>,
}

impl CsvState {
    /// `NewState`（CSV:154-163）：`printHeader` 时先写表头。
    pub fn new(print_header: bool) -> Self {
        let mut s = Self::default();
        if print_header {
            s.out.push_str(FILE_HEADER);
            s.out.push('\n');
        }
        s
    }

    /// 已写出的 CSV 文本。
    pub fn output(&self) -> &str {
        &self.out
    }

    pub fn into_output(self) -> String {
        self.out
    }

    /// `HasEvent`（CSV:92-99）。
    pub fn has_event(&self, metric: &str, identifier: &str) -> bool {
        self.entries
            .contains_key(&(metric.to_string(), identifier.to_string()))
    }

    /// `StartEvent`（CSV:84-89）：已活跃时无操作；否则委托 `AddEntryWithOpt` 入表，
    /// **不打印任何行**（事件仍未结束，CSV:92-99 的 `HasEvent` 同源判定）。
    pub fn start_event(&mut self, e: CsvEvent) {
        if self.has_event(&e.desc, &e.key) {
            return;
        }
        let guard_zero = e.start == 0;
        self.insert_active(
            CsvRecord {
                desc: e.desc,
                start: e.start,
                event_type: e.event_type,
                value: e.value,
                opt: e.opt,
                identifier: e.key,
            },
            guard_zero,
        );
    }

    /// `EndEvent`（CSV:103-113）：仅当事件仍活跃时关闭。
    pub fn end_event(&mut self, metric: &str, identifier: &str, cur_time: i64) {
        if !self.has_event(metric, identifier) {
            return;
        }
        let key = (metric.to_string(), identifier.to_string());
        if let Some(e) = self.entries.get(&key).cloned() {
            if metric == CPU_RUNNING {
                // Go 的 EndEvent 走 AddEntry→AddEntryWithOpt，CPURunning 命中时延迟打印（CSV:202-205）。
                self.assign_running_event(Some(RunningEvent {
                    entry: e,
                    end: cur_time,
                }));
            } else {
                self.print(&e.desc, &e.event_type, e.start, cur_time, &e.value, &e.opt);
            }
            // 关闭旧区间后从 map 删除（CSV:210）。
            self.entries.remove(&key);
        }
    }

    /// `PrintEvent`（CSV:267-269）。
    pub fn print_event(&mut self, metric: &str, e: &crate::csv_parse::Event) {
        self.print(metric, &e.event_type, e.start, e.end, &e.value, &e.opt);
    }

    /// `PrintActiveEvent`（CSV:374-381）。
    pub fn print_active_event(&mut self, metric: &str, end_ms: i64) {
        let matching: Vec<CsvRecord> = self
            .entries
            .values()
            .filter(|e| e.desc == metric)
            .cloned()
            .collect();
        for e in matching {
            self.print(&e.desc, &e.event_type, e.start, end_ms, &e.value, &e.opt);
            self.entries.remove(&(e.desc.clone(), e.identifier.clone()));
        }
    }

    /// `Print`（CSV:251-264）：stripQuotes 后按 Go csv.Writer 语义写出。
    fn print(
        &mut self,
        desc: &str,
        event_type: &str,
        start: i64,
        end: i64,
        value: &str,
        opt: &str,
    ) {
        let value = strip_quotes(value);
        let opt = strip_quotes(opt);
        self.write_entry(desc, event_type, start, end, &value, &opt);
    }

    fn write_entry(
        &mut self,
        desc: &str,
        event_type: &str,
        start: i64,
        end: i64,
        value: &str,
        opt: &str,
    ) {
        let start = start.to_string();
        let end = end.to_string();
        write_csv_record(&mut self.out, &[desc, event_type, &start, &end, value, opt]);
    }

    /// `assignRunningEvent`（CSV:279-287）。
    fn assign_running_event(&mut self, new_event: Option<RunningEvent>) {
        if self.running_event.is_some() {
            let end = self.running_event.as_ref().expect("running event").end;
            let value = self.wakeup_reasons(end);
            self.wakeup_reason_buf.clear();
            let mut e = self.running_event.take().expect("running event").entry;
            e.value = value;
            self.print(&e.desc, &e.event_type, e.start, end, &e.value, &e.opt);
        }
        self.running_event = new_event;
    }

    /// `StartWakeupReason`（CSV:290-299）。
    fn start_wakeup_reason(&mut self, service: &str, cur_time: i64) {
        if let Some(wr) = self.cur_wakeup_reason.clone() {
            self.append_wakeup_reason(&wr, cur_time);
        }
        self.cur_wakeup_reason = Some(WakeupReason {
            name: service.to_string(),
            start: cur_time,
        });
    }

    /// `EndWakeupReason`（CSV:302-317）。
    fn end_wakeup_reason_impl(&mut self, service: &str, cur_time: i64) -> Result<(), String> {
        if let Some(wr) = self.cur_wakeup_reason.clone() {
            if wr.name != service {
                return Err(format!(
                    "tried to end a different wakeup reason (\"{}\") than was started (\"{}\")",
                    service, wr.name
                ));
            }
            self.append_wakeup_reason(&wr, cur_time);
            self.cur_wakeup_reason = None;
            return Ok(());
        }
        self.append_wakeup_reason(
            &WakeupReason {
                name: service.to_string(),
                start: cur_time,
            },
            cur_time,
        );
        Ok(())
    }

    /// `appendWakeupReason`（CSV:322-340）。
    fn append_wakeup_reason(&mut self, wr: &WakeupReason, cur_time: i64) {
        if !self.wakeup_reason_buf.is_empty() {
            self.wakeup_reason_buf.push('|');
        }
        let n = strip_quotes(&wr.name);
        if wr.start == cur_time {
            self.wakeup_reason_buf
                .push_str(&format!("{}~{}", cur_time, n));
        } else {
            self.wakeup_reason_buf
                .push_str(&format!("{}~{}~{}", wr.start, cur_time, n));
        }
    }

    /// `wakeupReasons`（CSV:343-357）：无原因时补 UnknownWakeup，整体加双引号。
    fn wakeup_reasons(&mut self, cur_time: i64) -> String {
        if let Some(wr) = self.cur_wakeup_reason.clone() {
            self.append_wakeup_reason(&wr, cur_time);
        }
        if self.wakeup_reason_buf.is_empty() {
            let t = match &self.running_event {
                Some(re) => re.entry.start,
                None => cur_time,
            };
            self.append_wakeup_reason(
                &WakeupReason {
                    name: UNKNOWN_WAKEUP.to_string(),
                    start: t,
                },
                cur_time,
            );
        }
        format!("\"{}\"", self.wakeup_reason_buf)
    }

    /// `AddEntryWithOpt` 的插入分支（CSV:206-227），`StartEvent` 与 `AddEntryWithOpt` 共用。
    ///
    /// `guard_zero` 对应 Go 的 `newState.GetStartTime() == 0`「尚未开始」判定（CSV:213），
    /// 与入表所用的 `start`（Go 的 `curTime`）未必相同。入表不打印任何行。
    fn insert_active(&mut self, record: CsvRecord, guard_zero: bool) {
        // running 事件可能没有 wakeup reason，故不参与空值判断（CSV:212-215）。
        if guard_zero || (record.value.is_empty() && record.desc != CPU_RUNNING) {
            return;
        }
        if record.desc == CPU_RUNNING {
            // 先结清上一个 running 事件（CSV:216-219）。
            self.assign_running_event(None);
        }
        self.entries
            .insert((record.desc.clone(), record.identifier.clone()), record);
    }
}

impl CsvSink for CsvState {
    /// `AddEntry`（CSV:192-194）。
    fn add_entry(&mut self, desc: &str, entry: &dyn CsvEntry, start: i64) {
        self.add_entry_with_opt(desc, entry, start, "");
    }

    /// `AddEntryWithOpt`（CSV:198-227）。
    fn add_entry_with_opt(
        &mut self,
        desc: &str,
        new_state: &dyn CsvEntry,
        cur_time: i64,
        opt: &str,
    ) {
        let key = (desc.to_string(), new_state.csv_key(desc));
        if let Some(e) = self.entries.get(&key).cloned() {
            if desc == CPU_RUNNING {
                // 延迟到下一次 running 事件再打印，wakeup reason 可能后到（CSV:202-205）。
                self.assign_running_event(Some(RunningEvent {
                    entry: e,
                    end: cur_time,
                }));
            } else {
                self.print(&e.desc, &e.event_type, e.start, cur_time, &e.value, &e.opt);
            }
            self.entries.remove(&key);
            return;
        }
        let identifier = new_state.csv_key(desc);
        let guard_zero = new_state.csv_start_time() == 0;
        self.insert_active(
            CsvRecord {
                desc: desc.to_string(),
                start: cur_time,
                event_type: new_state.csv_type(),
                value: new_state.csv_value(),
                opt: opt.to_string(),
                identifier,
            },
            guard_zero,
        );
    }

    /// `AddOptToEntry`（CSV:231-237）：未命中无操作。
    fn add_opt_to_entry(&mut self, desc: &str, entry: &dyn CsvEntry, opt: &str) {
        let key = (desc.to_string(), entry.csv_key(desc));
        if let Some(e) = self.entries.get_mut(&key) {
            e.opt = opt.to_string();
        }
    }

    fn print_instant_event(&mut self, event: CsvEvent) {
        self.print(
            &event.desc,
            &event.event_type,
            event.start,
            event.start,
            &event.value,
            &event.opt,
        );
    }

    /// `PrintAllReset`（CSV:360-370）。
    fn print_all_reset(&mut self, cur_time: i64) {
        let entries = std::mem::take(&mut self.entries);
        for (_, mut e) in entries {
            if e.desc == CPU_RUNNING {
                e.value = self.wakeup_reasons(cur_time);
                self.wakeup_reason_buf.clear();
            }
            self.print(&e.desc, &e.event_type, e.start, cur_time, &e.value, &e.opt);
        }
        self.assign_running_event(None);
        self.entries.clear();
    }

    /// `AddRebootEvent`（CSV:172-179）。
    fn add_reboot_event(&mut self, ts: i64) {
        self.reboot_event = Some(CsvRecord {
            desc: REBOOT.to_string(),
            start: ts,
            event_type: "bool".to_string(),
            value: "true".to_string(),
            opt: String::new(),
            identifier: String::new(),
        });
    }

    /// `HasRebootEvent`（CSV:166-168）。
    fn has_reboot_event(&self) -> bool {
        self.reboot_event.is_some()
    }

    /// `PrintRebootEvent`（CSV:183-188）。
    fn print_reboot_event(&mut self, ts: i64) {
        if let Some(e) = self.reboot_event.take() {
            self.print(&e.desc, &e.event_type, e.start, ts, &e.value, &e.opt);
        }
    }

    fn start_wakeup_reason(&mut self, service: &str, ts: i64) {
        CsvState::start_wakeup_reason(self, service, ts);
    }

    fn end_wakeup_reason(&mut self, service: &str, ts: i64) -> Result<(), String> {
        self.end_wakeup_reason_impl(service, ts)
    }
}

/// `stripQuotes`（CSV:241-248）：仅当首尾同为引号时去掉。
fn strip_quotes(value: &str) -> String {
    let b = value.as_bytes();
    if b.len() >= 2 && b[0] == b'"' && b[b.len() - 1] == b'"' {
        return value[1..value.len() - 1].to_string();
    }
    value.to_string()
}

/// Go `encoding/csv` Writer 的 `fieldNeedsQuotes`（stdlib csv/writer.go）。
fn field_needs_quotes(field: &str) -> bool {
    if field.is_empty() {
        return false;
    }
    if field == "\\." {
        return true;
    }
    if field.contains(',') || field.contains('"') || field.contains('\r') || field.contains('\n') {
        return true;
    }
    match field.chars().next() {
        Some(c) => c.is_whitespace(),
        None => false,
    }
}

fn write_field(out: &mut String, field: &str) {
    if !field_needs_quotes(field) {
        out.push_str(field);
        return;
    }
    out.push('"');
    for c in field.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    out.push('"');
}

fn write_csv_record(out: &mut String, fields: &[&str]) {
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_field(out, f);
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ServiceUID, TsBool, TsInt};

    /// Go csv.Writer 引号规则（stdlib writer.go）。
    #[test]
    fn writer_quotes_like_go_encoding_csv() {
        let mut out = String::new();
        write_csv_record(&mut out, &["a", "b,c", "x\"y", " leading", "plain", ""]);
        assert_eq!(out, "a,\"b,c\",\"x\"\"y\",\" leading\",plain,\n");

        let mut out = String::new();
        write_csv_record(&mut out, &["dotted", "cr", "lf"]);
        assert_eq!(out, "dotted,cr,lf\n");

        let mut out = String::new();
        write_csv_record(&mut out, &[r"\.", "a\rb", "a\nb"]);
        assert_eq!(out, "\"\\.\",\"a\rb\",\"a\nb\"\n");
    }

    /// `stripQuotes`（CSV:241-248）。
    #[test]
    fn strip_quotes_only_when_both_ends_quoted() {
        assert_eq!(strip_quotes("\"com.x\""), "com.x");
        assert_eq!(
            strip_quotes("\"TYPE_WIFI:\"CONNECTED\"\""),
            "TYPE_WIFI:\"CONNECTED\""
        );
        assert_eq!(strip_quotes("\"\"\"\""), "\"\"");
        assert_eq!(strip_quotes("\"open"), "\"open");
        assert_eq!(strip_quotes("plain"), "plain");
        assert_eq!(strip_quotes("\""), "\"");
    }

    /// `AddEntry` 双调用约定：第一次只关闭旧区间，第二次才开启新区间（CSV:198-227）。
    #[test]
    fn int_entry_double_call_closes_then_opens() {
        let mut s = CsvState::new(true);
        let mut v = TsInt::default();
        v.assign(1000, "1", true, "Brightness", &mut s)
            .expect("assign");
        v.assign(2000, "2", true, "Brightness", &mut s)
            .expect("assign");
        assert_eq!(
            s.output(),
            "metric,type,start_time,end_time,value,opt\n\
             Brightness,int,1000,2000,1,\n"
        );
    }

    /// 空值/start==0 守卫与 CPURunning 例外（CSV:212-215）。
    #[test]
    fn empty_value_guard_except_cpu_running() {
        let mut s = CsvState::new(false);
        let empty = TsBool {
            start: 100,
            value: false,
            data: String::new(),
        };
        // value 为 "false" 非空，会进入 entries（打印发生在关闭区间时）。
        s.add_entry("Bool", &empty, 100);
        assert!(s.has_event("Bool", ""));

        let mut s = CsvState::new(false);
        let zero = TsBool::default();
        s.add_entry("Bool", &zero, 100); // start==0 → 不记
        assert!(s.output().is_empty());

        let svc = ServiceUID::new(100, "", "1000"); // value 空且非 CPURunning → 不记
        s.add_entry("Service", &svc, 100);
        assert!(s.output().is_empty());
    }

    /// wakeup reason 缓冲：瞬时、区间、管道分隔、UnknownWakeup 与整体引号（CSV:290-357）。
    #[test]
    fn wakeup_reason_strings() {
        let mut s = CsvState::new(false);
        s.start_wakeup_reason("abc", 1000);
        s.end_wakeup_reason("abc", 2000).expect("end");
        s.start_wakeup_reason("def", 2500);
        assert_eq!(s.wakeup_reasons(3000), "\"1000~2000~abc|2500~3000~def\"");

        let mut s = CsvState::new(false);
        s.end_wakeup_reason("instant", 500).expect("end");
        assert_eq!(s.wakeup_reasons(500), "\"500~instant\"");

        let mut s = CsvState::new(false);
        assert_eq!(s.wakeup_reasons(900), format!("\"900~{}\"", UNKNOWN_WAKEUP));
    }

    /// EndWakeupReason 与当前原因不匹配时报错（CSV:304-306）。
    #[test]
    fn end_wakeup_reason_mismatch_errors() {
        let mut s = CsvState::new(false);
        s.start_wakeup_reason("abc", 1);
        let err = s.end_wakeup_reason("def", 2);
        assert!(err.is_err());
    }
}
