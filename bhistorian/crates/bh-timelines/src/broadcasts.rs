//! broadcasts/broadcasts.go:30-293 语义迁移：旧 fg/bg 正则与主循环 peek 不回退、
//! 错误收集继续、CSV 头在 Parse 入口即写出（无匹配输入也成功输出 header-only）。
//! 时区经 chrono-tz IANA 库按报告 location 换算墙上时间（`time_stamp_to_ms_in`）。
//! 另支持 Android 17 无 fg/bg 后缀的 `Historical broadcasts summary:`：解析带可选
//! 毫秒的 `enq=… disp=… fin=…`，负 dispatch/finish、1970 未派发哨兵等无效项只累计
//! `skipped_summary` 而不升级为整源错误，写出独立 metric（不冒充 fg/bg）。
//! i64 运算按 Go 语义环绕（wrapping）。

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::btime::{parse_duration_with_days, time_stamp_to_ms_in, time_zone};
use crate::csvline::CsvState;
use crate::subexp::{subexp_names, Captures, Regex};

static HISTORICAL_SECTION_START_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"Historical broadcasts summary \[",
        r"(?P<type>(foreground|background))",
        r"\]"
    ))
});
static HISTORICAL_FULL_START_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"Historical Broadcast ",
        r"(?P<type>(foreground|background)) #(?P<id>\d+)"
    ))
});
static HISTORICAL_START_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"#(?P<id>\d+): act="));
static HISTORICAL_OFFSETS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?P<dispatchSign>[+-]?)(?P<dispatchOffset>[^\s]+)\s+dispatch",
        r"\s+",
        r"(?P<finishSign>[+-]?)(?P<finishOffset>[^\s]+)\s+finish"
    ))
});
static HISTORICAL_ENQUEUE_CLOCK_TIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"enq=(?P<enqueueTimeStamp>[\d-]+\s+[\d:]+)"));
static HISTORICAL_MODERN_ENQ_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"enq=(?P<enqueueTimeStamp>[\d-]+\s+[\d:]+)(\.(?P<enqueueFrac>\d+))? ",
        r"disp=(?P<dispatchTimeStamp>[\d-]+\s+[\d:]+\.?\d*) fin=(?P<finishTimeStamp>[\d-]+\s+[\d:]+\.?\d*)"
    ))
});
static ACTIVE_START_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"Active Ordered Broadcast ",
        r"(?P<type>(foreground|background)) #(?P<id>\d+)"
    ))
});
static ACTIVE_ENQUEUE_CLOCK_TIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"enqueueClockTime=(?P<enqueueTimeStamp>[\d-]+\s+[\d:]+)"));
static ACTIVE_OFFSET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"dispatchTime=[^(]*",
        r"\(",
        r"(?P<sign>[+-]?)",
        r"(?P<dispatchOffset>[^\s]+)",
        r" since enq"
    ))
});
static UID_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"uid=(?P<uid>\S+)"));

const MAX_OFFSET_MS: i64 = 365 * 24 * 3_600 * 1000;

/// 完整 broadcasts 解析结果：除 CSV 与旧格式 errors 外，附现代 report summary
/// 有效记录数（每条 2 行 CSV）与跳过记录数。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BroadcastDetailed {
    pub csv: String,
    pub errors: Vec<String>,
    pub valid_summary_records: u64,
    pub skipped_summary: u64,
}

struct Parser<'a> {
    lines: Vec<&'a str>,
    idx: usize,
    loc: String,
    cur_historical_section: String,
    in_report_summary: bool,
    valid_summary_records: u64,
    skipped_summary: u64,
    csv: CsvState,
    historical_broadcasts_uids: HashMap<String, HashMap<String, String>>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str {
        if self.valid() {
            self.lines[self.idx]
        } else {
            ""
        }
    }

    fn line(&mut self) -> &'a str {
        if !self.valid() {
            return "";
        }
        let l = self.lines[self.idx];
        self.idx += 1;
        l
    }

    fn valid(&self) -> bool {
        self.idx < self.lines.len()
    }

    fn parse_historical_broadcast(&mut self, id: &str) -> Result<(), String> {
        let result = match subexp_names(&HISTORICAL_OFFSETS_RE, self.peek()) {
            Some(r) => r,
            None => return Err(format!("#{id}: missing dispatch and finish offsets")),
        };
        self.line();
        if result.get("dispatchSign") == "-" || result.get("finishSign") == "-" {
            return Err(format!("#{id}: negative offset"));
        }
        let disp_off = parse_duration_with_days(result.get("dispatchOffset"))
            .map_err(|e| format!("#{id}: err parsing dispatch offset: {e}"))?;
        let finish_off = parse_duration_with_days(result.get("finishOffset"))
            .map_err(|e| format!("#{id}: err parsing finish offset: {e}"))?;
        if disp_off > MAX_OFFSET_MS || finish_off > MAX_OFFSET_MS {
            return Err(format!("#{id}: offset is too large"));
        }
        let result = match subexp_names(&HISTORICAL_ENQUEUE_CLOCK_TIME_RE, self.peek()) {
            Some(r) => r,
            None => return Err(format!("#{id}: missing broadcast enqueue timestamp")),
        };
        self.line();
        let enq_ms = time_stamp_to_ms_in(result.get("enqueueTimeStamp"), "", &self.loc)
            .map_err(|e| format!("#{id}: err parsing enqueue timestamp: {e}"))?;
        let uid = self.lookup_uid(id);
        let disp_ms = enq_ms.wrapping_add(disp_off);
        let section = self.cur_historical_section.clone();
        self.csv.print(
            &format!("Broadcast Enqueue ({section})"),
            "string",
            enq_ms,
            disp_ms,
            id,
            &uid,
        );
        let finish_ms = disp_ms.wrapping_add(finish_off);
        self.csv.print(
            &format!("Broadcast Dispatch ({section})"),
            "string",
            disp_ms,
            finish_ms,
            id,
            &uid,
        );
        Ok(())
    }

    fn parse_report_summary_broadcast(&mut self, id: &str) {
        let Some(offsets) = subexp_names(&HISTORICAL_OFFSETS_RE, self.peek()) else {
            self.skipped_summary += 1;
            return;
        };
        self.line();
        let neg = offsets.get("dispatchSign") == "-" || offsets.get("finishSign") == "-";
        let disp_off = parse_duration_with_days(offsets.get("dispatchOffset"));
        let finish_off = parse_duration_with_days(offsets.get("finishOffset"));
        let (Ok(disp_off), Ok(finish_off)) = (disp_off, finish_off) else {
            if self.peek().contains("enq=") {
                self.line();
            }
            self.skipped_summary += 1;
            return;
        };
        if neg
            || disp_off < 0
            || finish_off < 0
            || disp_off > MAX_OFFSET_MS
            || finish_off > MAX_OFFSET_MS
        {
            if self.peek().contains("enq=") {
                self.line();
            }
            self.skipped_summary += 1;
            return;
        }
        let Some(enq) = subexp_names(&HISTORICAL_MODERN_ENQ_RE, self.peek()) else {
            if self.peek().contains("enq=") {
                self.line();
            }
            self.skipped_summary += 1;
            return;
        };
        self.line();
        let disp_wall = enq.get("dispatchTimeStamp");
        let fin_wall = enq.get("finishTimeStamp");
        if disp_wall.starts_with("1970-01-01") || fin_wall.starts_with("1970-01-01") {
            self.skipped_summary += 1;
            return;
        }
        let Ok(enq_ms) = time_stamp_to_ms_in(
            enq.get("enqueueTimeStamp"),
            enq.get("enqueueFrac"),
            &self.loc,
        ) else {
            self.skipped_summary += 1;
            return;
        };
        let disp_ms = enq_ms.wrapping_add(disp_off);
        let finish_ms = disp_ms.wrapping_add(finish_off);
        if disp_ms < 0 || finish_ms < disp_ms {
            self.skipped_summary += 1;
            return;
        }
        self.csv.print(
            "Broadcast Enqueue (report summary)",
            "string",
            enq_ms,
            disp_ms,
            id,
            "",
        );
        self.csv.print(
            "Broadcast Dispatch (report summary)",
            "string",
            disp_ms,
            finish_ms,
            id,
            "",
        );
        self.valid_summary_records += 1;
    }

    fn lookup_uid(&self, id: &str) -> String {
        self.historical_broadcasts_uids
            .get(&self.cur_historical_section)
            .and_then(|uids| uids.get(id))
            .cloned()
            .unwrap_or_default()
    }

    fn parse_active_broadcast(&mut self, broadcast_type: &str, id: &str) -> Result<(), String> {
        let mut enq_ms: i64 = 0;
        let mut uid = String::new();
        while self.valid() {
            let cur = self.peek();
            if cur.contains("uid=") {
                if let Some(result) = subexp_names(&UID_RE, cur) {
                    self.line();
                    uid = result.get("uid").to_string();
                    continue;
                }
            }
            if let Some(result) = subexp_names(&ACTIVE_ENQUEUE_CLOCK_TIME_RE, cur) {
                self.line();
                match time_stamp_to_ms_in(result.get("enqueueTimeStamp"), "", &self.loc) {
                    Ok(v) => enq_ms = v,
                    Err(e) => {
                        return Err(format!("#{id}: err parsing enqueue timestamp: {e}"));
                    }
                }
                break;
            }
            if cur.trim().is_empty() || ACTIVE_START_RE.is_match(cur) {
                return Err(format!("#{id}: missing broadcast enqueue timestamp"));
            }
            self.line();
        }
        if enq_ms == 0 {
            return Err(format!("#{id}: missing broadcast enqueue timestamp"));
        }
        let result = match subexp_names(&ACTIVE_OFFSET_RE, self.peek()) {
            Some(r) => r,
            None => return Err(format!("#{id}: missing dispatch offset")),
        };
        self.line();
        let mut disp_ms: i64 = -1;
        if result.get("sign") != "-" {
            let disp_off = parse_duration_with_days(result.get("dispatchOffset"))
                .map_err(|e| format!("#{id}: err parsing dispatch offset: {e}"))?;
            if disp_off > MAX_OFFSET_MS {
                return Err(format!("#{id}: offset is too large"));
            }
            disp_ms = enq_ms.wrapping_add(disp_off);
        }
        self.csv.print(
            &format!("Active Broadcast ({broadcast_type})"),
            "string",
            enq_ms,
            disp_ms,
            id,
            &uid,
        );
        Ok(())
    }

    fn parse_historical_uid(&mut self, broadcast_type: &str, id: &str) -> Result<(), String> {
        self.line();
        while self.valid() {
            let cur = self.peek();
            if cur.contains("uid=") {
                if let Some(result) = subexp_names(&UID_RE, cur) {
                    self.line();
                    self.historical_broadcasts_uids
                        .entry(broadcast_type.to_string())
                        .or_default()
                        .insert(id.to_string(), result.get("uid").to_string());
                    return Ok(());
                }
            } else if cur.trim().is_empty() || HISTORICAL_FULL_START_RE.is_match(cur) {
                break;
            }
            self.line();
        }
        Err(format!(
            "#{id} ({broadcast_type}): full historical broadcast info missing UID"
        ))
    }
}

fn caps_type_id(caps: &Captures) -> (String, String) {
    (caps.get("type").to_string(), caps.get("id").to_string())
}

pub fn parse(f: &str) -> (String, Vec<String>) {
    let d = parse_detailed(f);
    (d.csv, d.errors)
}

pub fn parse_detailed(f: &str) -> BroadcastDetailed {
    let loc = match time_zone(f) {
        Ok(l) => l,
        Err(e) => {
            return BroadcastDetailed {
                csv: String::new(),
                errors: vec![e],
                ..Default::default()
            };
        }
    };
    let mut p = Parser {
        lines: f.split('\n').collect(),
        idx: 0,
        loc,
        cur_historical_section: String::new(),
        in_report_summary: false,
        valid_summary_records: 0,
        skipped_summary: 0,
        csv: CsvState::new(),
        historical_broadcasts_uids: HashMap::new(),
    };
    let mut errs: Vec<String> = Vec::new();
    while p.valid() {
        let l = p.line();
        // 各正则必要字面量子串前置过滤，避免对全报告每行做 Vec<char> 分配与回溯匹配。
        if l.contains("Active Ordered Broadcast") {
            if let Some(result) = subexp_names(&ACTIVE_START_RE, l) {
                p.in_report_summary = false;
                let (broadcast_type, id) = caps_type_id(&result);
                if let Err(e) = p.parse_active_broadcast(&broadcast_type, &id) {
                    errs.push(e);
                }
                continue;
            }
        }
        if l.contains("Historical Broadcast ") {
            if let Some(result) = subexp_names(&HISTORICAL_FULL_START_RE, l) {
                p.in_report_summary = false;
                let (broadcast_type, id) = caps_type_id(&result);
                if let Err(e) = p.parse_historical_uid(&broadcast_type, &id) {
                    errs.push(e);
                }
                continue;
            }
        }
        if l.trim() == "Historical broadcasts summary:" {
            p.cur_historical_section.clear();
            p.in_report_summary = true;
            continue;
        }
        if l.contains("Historical broadcasts summary [") {
            if let Some(result) = subexp_names(&HISTORICAL_SECTION_START_RE, l) {
                p.in_report_summary = false;
                p.cur_historical_section = result.get("type").to_string();
                continue;
            }
        }
        if p.in_report_summary {
            let trimmed = l.trim();
            if trimmed.is_empty() || trimmed.starts_with("------") {
                p.in_report_summary = false;
                continue;
            }
            if l.contains(": act=") && l.contains('#') {
                if let Some(result) = subexp_names(&HISTORICAL_START_RE, l) {
                    let id = result.get("id").to_string();
                    p.parse_report_summary_broadcast(&id);
                }
            }
            continue;
        }
        if p.cur_historical_section.is_empty() {
            continue;
        }
        if l.trim().is_empty() {
            p.cur_historical_section = String::new();
            continue;
        }
        if l.contains(": act=") && l.contains('#') {
            if let Some(result) = subexp_names(&HISTORICAL_START_RE, l) {
                let id = result.get("id").to_string();
                if let Err(e) = p.parse_historical_broadcast(&id) {
                    errs.push(e);
                }
            }
        }
    }
    BroadcastDetailed {
        csv: p.csv.into_string(),
        errors: errs,
        valid_summary_records: p.valid_summary_records,
        skipped_summary: p.skipped_summary,
    }
}
