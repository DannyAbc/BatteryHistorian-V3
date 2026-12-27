//! `activity.Parse`（activity/activity.go:36-681）冻结闭包迁移：三类日志段、
//! partial 多行事件、referenceYear/Month、PID 映射、packages UID 猜测、进程区间
//! 与 raw／canonical 输出。
//!
//! 时区：经 chrono-tz IANA 库解析报告时区并将墙上时间换算为 UTC epoch ms
//! （`time_stamp_to_ms_in`；非法 IANA 名确定性 INPUT_CORRUPT）。
//! 显式安全分歧（登记 registry/meta）：①不移植 `missing time zone line in bug report`
//! stdout 杂讯；②Go active map
//! 原始遍历序无定义——raw 段内保留冻结流式写出序，canonical 用
//! `activity_csv_order_key/v1`；crate 侧 active map 按 (metric,identifier) 升序
//! 输出，属未发布原始序的确定性实现细节。

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use crate::btime::{parse_duration, time_stamp_to_ms, time_stamp_to_ms_in, time_zone, TIME_LAYOUT};
use crate::csvline::{encode_record, strip_quotes, Entry, FILE_HEADER};
use crate::packages::{app_id_from_string, guess_package, PackageInfo};
use crate::subexp::{subexp_names, Regex};

const EVENT_LOG_SECTION: &str = "EVENT LOG";
const SYSTEM_LOG_SECTION: &str = "SYSTEM LOG";
const LAST_LOGCAT_SECTION: &str = "LAST LOGCAT";

const STRICT_MODE_PRE: &str = "StrictMode policy violation;";
const NATIVE_CRASH_START: &str = "*** *** *** *** *** *** *** *** *** *** *** *** *** *** *** ***";
const AM_PROC: &str = "Activity Manager Proc";
const AM_WTF: &str = "am_wtf";
const CRASHES: &str = "Crashes";
const UNKNOWN_TIME: i64 = -1;
const FOURTEEN_DAYS_MS: i128 = 14 * 86_400 * 1_000;

static LOG_ENTRY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?P<month>\d+)-(?P<day>\d+)\s+(?P<timeStamp>[^.]+)[.](?P<remainder>\d+)\s+",
        r"(?P<uid>\S+\s+)?(?P<pid>\d+)\s+\d+\s+\S+\s+(?P<event>\S+)\s*:(?P<details>.*)"
    ))
});

static CRASH_START_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^FATAL\sEXCEPTION:\s+(?P<source>.+)"));

static CRASH_PROCESS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Process:\s(?P<process>\S+)\s*,\s*PID:\s(?P<pid>.+)"));

static NATIVE_CRASH_PROCESS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"name:\s+(?P<thread>\S+)\s+>>>\s+(?P<process>\S+)\s+<<<"));

static CHOREOGRAPHER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Skipped (?P<numFrames>\d+) frames!"));

static GC_PAUSE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?P<type>(Background partial|Background sticky|Explicit))",
        r" concurrent mark sweep GC.*paused\s+(?P<pausedDur>[^\s]+)"
    ))
});

static BUG_REPORT_SECTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"------\s+(?P<section>.*)\s+-----"));

static PID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"PID #(?P<pid>\d+): ProcessRecord[^:]+:(?P<app>[^/]+)/(?P<uid>.*)\}")
});

static DUMPSTATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"==\sdumpstate:\s(?P<timestamp>\d+-\d+-\d+\s\d+:\d+:\d+)"));

/// 单个日志段：冻结 `activity.Log`（StartMs + 该段流式 CSV）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityLog {
    pub start_ms: i64,
    pub csv: String,
}

/// activity.Parse 结果：logs 按段名升序（＝ Go `json.Marshal` map 键序），
/// warnings/errors 按 wire 序，canonical CSV 为 CLI 唯一 stdout 内容。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityResult {
    pub logs: BTreeMap<String, ActivityLog>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub canonical_csv: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Partial {
    desc: String,
    start: i64,
    metric_type: String,
    value: String,
    opt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    metric: String,
    identifier: String,
}

#[derive(Debug, Clone, Default)]
struct ActiveEntry {
    desc: String,
    start: i64,
    metric_type: String,
    value: String,
    opt: String,
}

/// canonical 化所需的已写出记录（值已 `stripQuotes`，与 Go 桥回读一致）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    rank: u8,
    desc: String,
    metric_type: String,
    start: i64,
    end: i64,
    value: String,
    opt: String,
}

#[derive(Debug, Default)]
struct CsvState {
    rank: u8,
    buf: String,
    active: BTreeMap<Key, ActiveEntry>,
    rows: Vec<Row>,
}

impl CsvState {
    fn new(rank: u8, print_header: bool) -> CsvState {
        let mut s = CsvState {
            rank,
            ..CsvState::default()
        };
        if print_header {
            s.buf.push_str(FILE_HEADER);
            s.buf.push('\n');
        }
        s
    }

    fn print(
        &mut self,
        desc: &str,
        metric_type: &str,
        start: i64,
        end: i64,
        value: &str,
        opt: &str,
    ) {
        let value = strip_quotes(value);
        let opt = strip_quotes(opt);
        let start_s = start.to_string();
        let end_s = end.to_string();
        self.buf.push_str(&encode_record(&[
            desc,
            metric_type,
            &start_s,
            &end_s,
            &value,
            &opt,
        ]));
        self.buf.push('\n');
        self.rows.push(Row {
            rank: self.rank,
            desc: desc.to_string(),
            metric_type: metric_type.to_string(),
            start,
            end,
            value,
            opt,
        });
    }

    fn print_instant_event(&mut self, e: &Entry) {
        self.print(&e.desc, &e.metric_type, e.start, e.start, &e.value, &e.opt);
    }

    fn has_event(&self, metric: &str, identifier: &str) -> bool {
        self.active.contains_key(&Key {
            metric: metric.to_string(),
            identifier: identifier.to_string(),
        })
    }

    fn add_entry_with_opt(&mut self, e: &Entry, identifier: &str, cur_time: i64) {
        let key = Key {
            metric: e.desc.clone(),
            identifier: identifier.to_string(),
        };
        if let Some(existing) = self.active.get(&key).cloned() {
            self.print(
                &existing.desc,
                &existing.metric_type,
                existing.start,
                cur_time,
                &existing.value,
                &existing.opt,
            );
            self.active.remove(&key);
            return;
        }
        if e.start == 0 || e.value.is_empty() {
            return;
        }
        self.active.insert(
            key,
            ActiveEntry {
                desc: e.desc.clone(),
                start: cur_time,
                metric_type: e.metric_type.clone(),
                value: e.value.clone(),
                opt: e.opt.clone(),
            },
        );
    }

    fn start_event(&mut self, e: &Entry, identifier: &str) {
        if self.has_event(&e.desc, identifier) {
            return;
        }
        self.add_entry_with_opt(e, identifier, e.start);
    }

    fn end_event(&mut self, metric: &str, identifier: &str, cur_time: i64) {
        if !self.has_event(metric, identifier) {
            return;
        }
        self.add_entry_with_opt(
            &Entry {
                desc: metric.to_string(),
                start: cur_time,
                metric_type: String::new(),
                value: String::new(),
                opt: String::new(),
            },
            identifier,
            cur_time,
        );
    }

    fn print_active_event(&mut self, metric: &str, end_ms: i64) {
        let keys: Vec<Key> = self
            .active
            .iter()
            .filter(|(_, e)| e.desc == metric)
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            if let Some(e) = self.active.remove(&k) {
                self.print(&e.desc, &e.metric_type, e.start, end_ms, &e.value, &e.opt);
            }
        }
    }

    fn print_all_reset(&mut self, cur_time: i64) {
        let entries: Vec<ActiveEntry> = self.active.values().cloned().collect();
        for e in entries {
            self.print(&e.desc, &e.metric_type, e.start, cur_time, &e.value, &e.opt);
        }
        self.active.clear();
    }

    fn take_buf(&mut self) -> String {
        std::mem::take(&mut self.buf)
    }
}

/// `strconv.Atoi` 语义与错误文本（activity.go:191,625,651）。
fn atoi(s: &str) -> Result<i64, String> {
    let err = |reason: &str| format!("strconv.Atoi: parsing {s:?}: {reason}");
    let (neg, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(err("invalid syntax"));
    }
    let mut acc: u64 = 0;
    for b in digits.bytes() {
        acc = acc
            .checked_mul(10)
            .and_then(|a| a.checked_add((b - b'0') as u64))
            .ok_or_else(|| err("value out of range"))?;
    }
    let limit = if neg {
        i64::MAX as u64 + 1
    } else {
        i64::MAX as u64
    };
    if acc > limit {
        return Err(err("value out of range"));
    }
    Ok(if neg {
        (acc as i64).wrapping_neg()
    } else {
        acc as i64
    })
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

fn section_rank(name: &str) -> u8 {
    match name {
        EVENT_LOG_SECTION => 0,
        SYSTEM_LOG_SECTION => 1,
        LAST_LOGCAT_SECTION => 2,
        _ => 3,
    }
}

fn append_csvs(csv1: &str, csv2: &str) -> String {
    let mut s = csv1.to_string();
    if !s.is_empty() && !s.ends_with('\n') {
        s.push('\n');
    }
    s.push_str(csv2);
    s
}

fn extract_pid_mappings(contents: &str) -> (HashMap<String, Vec<AppInfo>>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut mapping: HashMap<String, Vec<AppInfo>> = HashMap::new();
    for line in contents.split('\n') {
        if !line.contains("PID #") {
            continue;
        }
        if let Some(caps) = subexp_names(&PID_RE, line) {
            let raw_uid = caps.get("uid");
            let (base_uid, err) = app_id_from_string(raw_uid);
            let uid = if err.is_some() {
                warnings.push(format!("invalid uid: {raw_uid}"));
                String::new()
            } else {
                base_uid.to_string()
            };
            mapping
                .entry(caps.get("pid").to_string())
                .or_default()
                .push(AppInfo {
                    name: caps.get("app").to_string(),
                    uid,
                });
        }
    }
    (mapping, warnings)
}

fn dump_state(contents: &str) -> Result<(i64, i64), String> {
    let _loc = time_zone(contents)?;
    for line in contents.split('\n') {
        if !line.contains("dumpstate:") {
            continue;
        }
        if let Some(caps) = subexp_names(&DUMPSTATE_RE, line) {
            let ts = caps.get("timestamp");
            time_stamp_to_ms(ts, "")?;
            let year: i64 = ts[0..4].parse().map_err(|_| {
                format!("parsing time {ts:?} as {TIME_LAYOUT:?}: cannot parse as 2006")
            })?;
            let month: i64 = ts[5..7].parse().map_err(|_| {
                format!("parsing time {ts:?} as {TIME_LAYOUT:?}: cannot parse as 01")
            })?;
            return Ok((year, month));
        }
    }
    Err("could not find dumpstate information in bugreport".to_string())
}

fn proc_to_uid(pkgs: &[PackageInfo], process: &str) -> (String, Option<String>) {
    let (pkg, err) = guess_package(process, "", pkgs);
    if err.is_none() {
        if let Some(p) = pkg {
            return (p.uid.to_string(), None);
        }
    }
    (String::new(), err)
}

fn verify_len(event_name: &str, parts: &[&str], n: usize) -> (Option<String>, Option<String>) {
    if parts.len() < n {
        return (
            None,
            Some(format!("{event_name}: got {} parts, want {n}", parts.len())),
        );
    }
    if parts.len() > n {
        return (
            Some(format!(
                "{event_name}: got {} parts, expected {n}",
                parts.len()
            )),
            None,
        );
    }
    (None, None)
}

#[derive(Debug, Clone)]
struct AppInfo {
    name: String,
    uid: String,
}

struct Parser<'a> {
    reference_year: i64,
    reference_month: i64,
    loc: String,
    pid_mappings: HashMap<String, Vec<AppInfo>>,
    partial: Partial,
    last_event_type: String,
    state: CsvState,
    rows: Vec<Row>,
    pkgs: &'a [PackageInfo],
}

impl<'a> Parser<'a> {
    fn full_timestamp(
        &self,
        month: &str,
        day: &str,
        partial_timestamp: &str,
        remainder: &str,
    ) -> Result<i64, String> {
        let parsed_month = atoi(month)?;
        if !(1..=12).contains(&parsed_month) {
            return Err(format!("invalid month: {parsed_month}"));
        }
        let mut year = self.reference_year;
        if self.reference_month - parsed_month < -1 {
            year -= 1;
        } else if self.reference_month == 12 && parsed_month == 1 {
            year += 1;
        }
        let timestamp = format!("{year}-{month}-{day} {partial_timestamp}");
        let day_num = atoi(day)?;
        let dim = days_in_month(year, parsed_month);
        // Go time.Parse 的日历日校验（time/format.go）：超出当月天数即错误。
        if !(1..=dim).contains(&day_num) {
            return Err(format!(
                "parsing time {timestamp:?} as {TIME_LAYOUT:?}: day out of range"
            ));
        }
        time_stamp_to_ms_in(&timestamp, remainder, &self.loc)
    }

    fn print_partial(&mut self) {
        let e = self.partial.clone();
        if !e.desc.is_empty() && e.start != 0 && !e.value.is_empty() {
            self.state.print_instant_event(&Entry {
                desc: e.desc,
                start: e.start,
                metric_type: e.metric_type,
                value: e.value,
                opt: e.opt,
            });
        }
        self.partial = Partial::default();
    }

    fn output_csv(&mut self, cur_ms: i64) -> String {
        self.print_partial();
        self.state.print_active_event(AM_PROC, UNKNOWN_TIME);
        self.state.print_all_reset(cur_ms);
        let buf = self.state.take_buf();
        let mut rows = std::mem::take(&mut self.state.rows);
        self.rows.append(&mut rows);
        buf
    }

    fn pid_info(&self, pid: &str) -> (String, String) {
        match self.pid_mappings.get(pid) {
            None => (format!("Unknown PID {pid}"), String::new()),
            Some(apps) => {
                let mut names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
                names.sort_unstable();
                let app_name = names.join("|");
                let uid = if apps.len() == 1 {
                    apps[0].uid.clone()
                } else {
                    String::new()
                };
                (app_name, uid)
            }
        }
    }

    fn parse_event(
        &mut self,
        timestamp: i64,
        event: &str,
        details: &str,
        pid: &str,
    ) -> (Option<String>, Option<String>) {
        let pkgs = self.pkgs;
        if self.last_event_type != event {
            self.print_partial();
            self.last_event_type = event.to_string();
        }
        match event {
            "DEBUG" => {
                if details == NATIVE_CRASH_START {
                    self.partial.start = timestamp;
                    return (None, None);
                }
                let start_ms = self.partial.start;
                let mut err = None;
                if start_ms != 0 {
                    if let Some(caps) = subexp_names(&NATIVE_CRASH_PROCESS_RE, details) {
                        let (uid, e) = proc_to_uid(pkgs, caps.get("process"));
                        err = e;
                        let value = format!("{}: {}", caps.get("process"), caps.get("thread"));
                        self.state.print_instant_event(&Entry {
                            desc: "Native crash".to_string(),
                            start: start_ms,
                            metric_type: "service".to_string(),
                            value,
                            opt: uid,
                        });
                        self.partial = Partial::default();
                    }
                }
                (None, err)
            }
            "StrictMode" => {
                if details.starts_with(STRICT_MODE_PRE) {
                    self.print_partial();
                    let value = details
                        .strip_prefix(STRICT_MODE_PRE)
                        .unwrap_or(details)
                        .trim()
                        .to_string();
                    self.partial = Partial {
                        desc: "StrictMode policy violation".to_string(),
                        start: timestamp,
                        metric_type: "service".to_string(),
                        value,
                        opt: String::new(),
                    };
                    return (None, None);
                }
                if self.partial.start != 0 && details.starts_with("at") {
                    let (pkg, err) = guess_package(details, "", pkgs);
                    let skip = match pkg {
                        None => true,
                        Some(p) => err.is_some() || p.pkg_name == "android",
                    };
                    if skip {
                        return (None, None);
                    }
                    self.partial.opt = pkg.unwrap().uid.to_string();
                    self.print_partial();
                    return (None, None);
                }
                self.print_partial();
                (None, None)
            }
            "dumpstate" => {
                if details.contains("begin") {
                    self.state.print_instant_event(&Entry {
                        desc: "Logcat misc".to_string(),
                        start: timestamp,
                        metric_type: "string".to_string(),
                        value: "bug report collection triggered".to_string(),
                        opt: String::new(),
                    });
                }
                (None, None)
            }
            "BluetoothAdapter" => {
                if details.contains("startLeScan()") {
                    let (app_name, uid) = self.pid_info(pid);
                    self.state.print_instant_event(&Entry {
                        desc: "Bluetooth Scan".to_string(),
                        start: timestamp,
                        metric_type: "service".to_string(),
                        value: format!("{app_name} (PID: {pid})"),
                        opt: uid,
                    });
                }
                (None, None)
            }
            "AndroidRuntime" => {
                if let Some(caps) = subexp_names(&CRASH_START_RE, details) {
                    self.partial.value = caps.get("source").to_string();
                    return (None, None);
                }
                if let Some(caps) = subexp_names(&CRASH_PROCESS_RE, details) {
                    if !self.partial.value.is_empty() {
                        let source = self.partial.value.clone();
                        let (uid, err) = proc_to_uid(pkgs, caps.get("process"));
                        let value = format!("{}: {source}", caps.get("process"));
                        self.state.print_instant_event(&Entry {
                            desc: CRASHES.to_string(),
                            start: timestamp,
                            metric_type: "service".to_string(),
                            value,
                            opt: uid,
                        });
                        self.partial = Partial::default();
                        return (None, err);
                    }
                }
                (None, None)
            }
            "art" => {
                if let Some(caps) = subexp_names(&GC_PAUSE_RE, details) {
                    let t = match caps.get("type") {
                        "Background partial" => "Background (partial)",
                        "Background sticky" => "Background (sticky)",
                        "Explicit" => "Foreground",
                        other => {
                            return (None, Some(format!("got unknown GC Pause type: {other}")))
                        }
                    };
                    let dur = match parse_duration(caps.get("pausedDur")) {
                        Ok(d) => d,
                        Err(e) => return (None, Some(e)),
                    };
                    self.state.print_instant_event(&Entry {
                        desc: format!("GC Pause - {t}"),
                        start: timestamp,
                        metric_type: "service".to_string(),
                        value: dur.to_string(),
                        opt: String::new(),
                    });
                    return (None, None);
                }
                (None, None)
            }
            "Choreographer" => {
                if let Some(caps) = subexp_names(&CHOREOGRAPHER_RE, details) {
                    let (_, uid) = self.pid_info(pid);
                    self.state.print_instant_event(&Entry {
                        desc: "Choreographer (skipped frames)".to_string(),
                        start: timestamp,
                        metric_type: "service".to_string(),
                        value: caps.get("numFrames").to_string(),
                        opt: uid,
                    });
                    return (None, None);
                }
                (None, None)
            }
            AM_WTF => {
                if details.starts_with('[') {
                    self.print_partial();
                    self.partial = Partial {
                        desc: AM_WTF.to_string(),
                        start: timestamp,
                        metric_type: "service".to_string(),
                        value: details.trim_matches(&['[', ']'][..]).to_string(),
                        opt: String::new(),
                    };
                    return (None, None);
                }
                if self.partial.desc != AM_WTF {
                    return (
                        None,
                        Some(format!("am_wtf event with non expected format: {AM_WTF}")),
                    );
                }
                self.partial.value.push('\n');
                self.partial.value.push_str(details.trim_matches(']'));
                (None, None)
            }
            "am_low_memory" => {
                let details = details.trim_matches(&['[', ']'][..]);
                self.state.print_instant_event(&Entry {
                    desc: "AM Low Memory".to_string(),
                    start: timestamp,
                    metric_type: "service".to_string(),
                    value: details.to_string(),
                    opt: String::new(),
                });
                (None, None)
            }
            "am_anr" => {
                let details = details.trim_matches(&['[', ']'][..]);
                self.parse_anr(timestamp, details)
            }
            "am_proc_start" | "am_proc_died" => {
                let details = details.trim_matches(&['[', ']'][..]);
                self.parse_proc(timestamp, details, event)
            }
            "dvm_lock_sample" => {
                let details = details.trim_matches(&['[', ']'][..]);
                let parts: Vec<&str> = details.split(',').collect();
                let (warning, err) = verify_len("dvm_lock_sample", &parts, 9);
                if err.is_some() {
                    return (warning, err);
                }
                let (uid, e) = proc_to_uid(pkgs, parts[0]);
                self.state.print_instant_event(&Entry {
                    desc: "Long dvm_lock_sample".to_string(),
                    start: timestamp,
                    metric_type: "service".to_string(),
                    value: details.to_string(),
                    opt: uid,
                });
                (warning, e)
            }
            _ => {
                let details = details.trim_matches(&['[', ']'][..]);
                self.state.print_instant_event(&Entry {
                    desc: event.to_string(),
                    start: timestamp,
                    metric_type: "service".to_string(),
                    value: details.to_string(),
                    opt: String::new(),
                });
                (None, None)
            }
        }
    }

    fn parse_anr(&mut self, timestamp: i64, v: &str) -> (Option<String>, Option<String>) {
        let pkgs = self.pkgs;
        let parts: Vec<&str> = v.split(',').collect();
        let (warning, err) = verify_len("am_anr", &parts, 5);
        if err.is_some() {
            return (warning, err);
        }
        let (uid, e) = proc_to_uid(pkgs, parts[2]);
        self.state.print_instant_event(&Entry {
            desc: "ANR".to_string(),
            start: timestamp,
            metric_type: "service".to_string(),
            value: v.to_string(),
            opt: uid,
        });
        (warning, e)
    }

    fn parse_proc(&mut self, timestamp: i64, v: &str, t: &str) -> (Option<String>, Option<String>) {
        match t {
            "am_proc_start" => {
                let parts: Vec<&str> = v.split(',').collect();
                let (warning, err) = verify_len("am_proc_start", &parts, 6);
                if err.is_some() {
                    return (warning, err);
                }
                let pid = parts[1];
                if let Err(e) = atoi(pid) {
                    return (
                        warning,
                        Some(format!("am_proc_start: could not parse pid {pid}: {e}")),
                    );
                }
                let uid = match app_id_from_string(parts[2]) {
                    (_, Some(e)) => {
                        return (
                            warning,
                            Some(format!(
                                "am_proc_start: could not parse uid {}: {e}",
                                parts[2]
                            )),
                        )
                    }
                    (u, None) => u,
                };
                self.state.start_event(
                    &Entry {
                        desc: AM_PROC.to_string(),
                        start: timestamp,
                        metric_type: "service".to_string(),
                        value: v.to_string(),
                        opt: uid.to_string(),
                    },
                    pid,
                );
                (warning, None)
            }
            "am_proc_died" => {
                let parts: Vec<&str> = v.split(',').collect();
                let (warning, err) = verify_len("am_proc_died", &parts, 3);
                if err.is_some() {
                    return (warning, err);
                }
                let pid = parts[1];
                if let Err(e) = atoi(pid) {
                    return (
                        warning,
                        Some(format!("am_proc_died: could not parse pid {pid}: {e}")),
                    );
                }
                if !self.state.has_event(AM_PROC, pid) {
                    self.state.start_event(
                        &Entry {
                            desc: AM_PROC.to_string(),
                            start: UNKNOWN_TIME,
                            metric_type: "service".to_string(),
                            value: v.to_string(),
                            opt: String::new(),
                        },
                        pid,
                    );
                }
                self.state.end_event(AM_PROC, pid, timestamp);
                (warning, None)
            }
            other => (None, Some(format!("unknown transition: {other}"))),
        }
    }
}

/// 全部日志段的 canonical 化：`activity_csv_order_key/v1` 升序，完全同键按
/// 原 wire index（`sort_by` 稳定）；单 header，Go CSV LF/引号语义。
fn canonical_csv(rows: &[Row]) -> String {
    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_by(|a, b| {
        (
            a.rank,
            a.start,
            a.end,
            &a.desc,
            &a.metric_type,
            &a.value,
            &a.opt,
        )
            .cmp(&(
                b.rank,
                b.start,
                b.end,
                &b.desc,
                &b.metric_type,
                &b.value,
                &b.opt,
            ))
    });
    let mut out = String::new();
    out.push_str(FILE_HEADER);
    out.push('\n');
    for r in sorted {
        out.push_str(&encode_record(&[
            &r.desc,
            &r.metric_type,
            &r.start.to_string(),
            &r.end.to_string(),
            &r.value,
            &r.opt,
        ]));
        out.push('\n');
    }
    out
}

/// activity.Parse（activity.go:221-307）：错误收集继续，warnings 不升级为错误。
pub fn parse_activity(f: &str, pkgs: &[PackageInfo]) -> ActivityResult {
    parse_activity_sections(f, pkgs, None)
}

/// 可只解析指定日志段（如 Timeline 只需 `EVENT LOG`）；`None` 与 `parse_activity` 完全一致。
pub fn parse_activity_sections(
    f: &str,
    pkgs: &[PackageInfo],
    only_sections: Option<&[&str]>,
) -> ActivityResult {
    let mut res = ActivityResult::default();
    let loc = match time_zone(f) {
        Ok(l) => l,
        Err(e) => {
            res.errors.push(e);
            return res;
        }
    };
    let (pid_mappings, warnings) = extract_pid_mappings(f);
    let (reference_year, reference_month) = match dump_state(f) {
        Ok(v) => v,
        Err(e) => {
            res.warnings = warnings;
            res.errors.push(format!(
                "could not find dumpstate information in the bugreport: {e}"
            ));
            return res;
        }
    };
    res.warnings = warnings;

    let mut p = Parser {
        reference_year,
        reference_month,
        loc,
        pid_mappings,
        partial: Partial::default(),
        last_event_type: String::new(),
        state: CsvState::new(0, false),
        rows: Vec::new(),
        pkgs,
    };
    let mut logs: BTreeMap<String, ActivityLog> = BTreeMap::new();
    let mut last_timestamp: i64 = 0;
    let mut log_name: Option<String> = None;

    for line in f.split('\n') {
        if line.starts_with('-') {
            if let Some(caps) = subexp_names(&BUG_REPORT_SECTION_RE, line) {
                let s = caps.get("section");
                if let Some(name) = log_name.take() {
                    let out = p.output_csv(last_timestamp);
                    if let Some(log) = logs.get_mut(&name) {
                        log.csv = append_csvs(&log.csv, &out);
                    }
                }
                let section = if s.starts_with(EVENT_LOG_SECTION) {
                    Some(EVENT_LOG_SECTION)
                } else if s.starts_with(SYSTEM_LOG_SECTION) {
                    Some(SYSTEM_LOG_SECTION)
                } else if s.starts_with(LAST_LOGCAT_SECTION) {
                    Some(LAST_LOGCAT_SECTION)
                } else {
                    None
                };
                let Some(section) = section else {
                    // 其余段退出当前 log，不再解析后续行。
                    continue;
                };
                if let Some(allowed) = only_sections {
                    if !allowed.contains(&section) {
                        log_name = None;
                        continue;
                    }
                }
                p.state = CsvState::new(section_rank(section), !logs.contains_key(section));
                if logs.contains_key(section) {
                    res.errors
                        .push(format!("section {section:?} encountered more than once"));
                } else {
                    logs.insert(section.to_string(), ActivityLog::default());
                }
                log_name = Some(section.to_string());
                continue;
            }
        }
        let Some(name) = log_name.as_ref() else {
            continue;
        };
        if !line
            .trim_start()
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_digit())
        {
            continue;
        }
        let Some(caps) = subexp_names(&LOG_ENTRY_RE, line) else {
            continue;
        };
        let timestamp = p.full_timestamp(
            caps.get("month"),
            caps.get("day"),
            caps.get("timeStamp"),
            caps.get("remainder"),
        );
        let timestamp = match timestamp {
            Ok(ts) => ts,
            Err(e) => {
                // Go 先赋 lastTimestamp（错误路径为 0）再收集错误。
                last_timestamp = 0;
                res.errors.push(e);
                continue;
            }
        };
        last_timestamp = timestamp;
        if let Some(log) = logs.get_mut(name) {
            if (timestamp as i128) > (log.start_ms as i128) + FOURTEEN_DAYS_MS {
                log.start_ms = timestamp;
            }
            if timestamp < log.start_ms {
                res.errors.push(format!(
                    "expect log timestamps in sorted order, got section start: {}, event timestamp: {}",
                    log.start_ms, timestamp
                ));
                log.start_ms = timestamp;
            }
        }
        let (warning, err) = p.parse_event(
            timestamp,
            caps.get("event"),
            caps.get("details").trim(),
            caps.get("pid"),
        );
        if let Some(e) = err {
            res.errors.push(e);
        }
        if let Some(w) = warning {
            if !w.is_empty() {
                res.warnings.push(w);
            }
        }
    }
    if let Some(name) = log_name {
        let out = p.output_csv(last_timestamp);
        if let Some(log) = logs.get_mut(&name) {
            log.csv = append_csvs(&log.csv, &out);
        }
    }
    res.canonical_csv = canonical_csv(&p.rows);
    res.logs = logs;
    res
}
