//! read-time 休眠-唤醒链面（suspend_chain）。
//!
//! 解析主 bugreport 原始文本（不依赖 canonical 投影）：
//! - `DUMP OF SERVICE suspend_control_internal:` 的 WAKELOCK STATS 表（kernel/native）
//!   与 `----- Suspend Stats -----`／`Suspend Info:` 计数块；口径＝自开机累计（since_boot）。
//! - KERNEL LOG（logcat -b kernel -v threadtime）的 `I PM : suspend entry (s2idle)` /
//!   `suspend exit` 配对序列。本面自带 threadtime 解析器，与既有 dmesg 面（原始 boot
//!   时间戳格式）完全独立，不改 dmesg/uevent 行为。
//!
//! 纯字符串解析（不引 regex crate）；视图可序列化供 v2 面板与 ai-context 有界摘要复用。

use serde::Serialize;

/// 自开机累计口径注记（suspend_control_internal 表与 Suspend Stats 均为 since_boot）。
pub const SINCE_BOOT_NOTE_ZH: &str =
    "suspend_control_internal 的 wakelock 表与 Suspend Stats/Suspend Info 计数均为自开机累计（since_boot），\
     窗口长于 since_charged 电池统计窗；含充电时段，不能与窗口内放电 mAh 直接相减。";

/// threadtime 序列与 since_boot 表的窗口差注记。
pub const WINDOW_CALIBER_NOTE_ZH: &str =
    "KERNEL LOG threadtime 的 suspend entry/exit 序列仅覆盖内核日志缓冲窗口（可能短于自开机累计），\
     其次数/间隔为日志缓冲内观测；与 since_boot 累计计数口径不同，二者并列不相加。";

/// 单条 wakelock 统计（suspend_control_internal WAKELOCK STATS 表行）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct WakelockRow {
    pub name: String,
    pub pid: String,
    /// Native / Kernel。
    pub kind: String,
    /// Active / Inactive。
    pub status: String,
    pub active_count: Option<i64>,
    pub total_time_ms: Option<i64>,
    pub max_time_ms: Option<i64>,
    pub event_count: Option<i64>,
    pub wakeup_count: Option<i64>,
    pub expire_count: Option<i64>,
    pub prevent_suspend_ms: Option<i64>,
}

/// Suspend Stats / Suspend Info 计数块（since_boot 累计）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SuspendStats {
    pub success: Option<i64>,
    pub fail: Option<i64>,
    pub attempts: Option<i64>,
    pub failed_suspends: Option<i64>,
    pub total_suspend_time_ms: Option<i64>,
}

/// 一次 suspend entry/exit 事件（threadtime 时刻，ms 为日志内相对毫秒）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuspendEvent {
    pub time_ms: i64,
    /// entry / exit。
    pub kind: String,
    /// entry 的休眠模式（如 s2idle；exit 为空）。
    pub mode: String,
}

/// entry/exit 配对序列统计。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SuspendSequence {
    pub entry_count: u64,
    pub exit_count: u64,
    /// 成功配对（entry 后紧跟 exit）次数。
    pub paired_count: u64,
    /// 未配对 entry（abort/失败：entry 后未等到 exit 又来 entry 或日志结束）。
    pub abort_count: u64,
    /// 相邻 entry 平均间隔 ms。
    pub avg_interval_ms: Option<i64>,
    /// 配对 entry→exit 平均时长 ms。
    pub avg_duration_ms: Option<i64>,
    /// 有界事件序列（供面板展示；计数仍按全量扫描）。
    pub events: Vec<SuspendEvent>,
    /// 事件序列是否因上限被截断。
    pub events_truncated: bool,
}

/// suspend_chain read-time 视图。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SuspendChainView {
    pub source_id: String,
    /// 窗口口径标签（since_boot）。
    pub window_caliber: String,
    pub wakelocks: Vec<WakelockRow>,
    /// 解析到的 wakelock 表行总数。
    pub wakelock_total: u64,
    pub stats: SuspendStats,
    pub sequence: SuspendSequence,
    pub notes: Vec<String>,
}

/// 事件序列存储上限（计数按全量；展示有界）。
const MAX_EVENTS: usize = 4096;
/// wakelock 表存储上限（按 total_time 降序保留；total 仍按全量）。
const MAX_WAKELOCKS: usize = 400;

fn parse_ms_field(s: &str) -> Option<i64> {
    let t = s.trim();
    if t == "---" || t.is_empty() {
        return None;
    }
    let digits = t.strip_suffix("ms").unwrap_or(t).trim();
    digits.parse::<i64>().ok()
}

fn parse_count_field(s: &str) -> Option<i64> {
    let t = s.trim();
    if t == "---" || t.is_empty() {
        return None;
    }
    t.parse::<i64>().ok()
}

/// 解析 suspend_control_internal 段（wakelock 表＋计数块）。
fn parse_suspend_control(text: &str, view: &mut SuspendChainView) {
    let mut in_section = false;
    let mut rows: Vec<WakelockRow> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("DUMP OF SERVICE ") {
            if in_section {
                break;
            }
            if rest.trim_start().starts_with("suspend_control_internal:") {
                in_section = true;
            }
            continue;
        }
        if !in_section {
            continue;
        }
        let trimmed = line.trim();
        // wakelock 表行：以 '|' 分隔且列数足够。
        if trimmed.starts_with('|') {
            let parts: Vec<&str> = trimmed.split('|').collect();
            if parts.len() >= 13 {
                let name = parts[1].trim();
                if !name.is_empty() && name != "NAME" {
                    rows.push(WakelockRow {
                        name: name.to_string(),
                        pid: parts[2].trim().to_string(),
                        kind: parts[3].trim().to_string(),
                        status: parts[4].trim().to_string(),
                        active_count: parse_count_field(parts[5]),
                        total_time_ms: parse_ms_field(parts[6]),
                        max_time_ms: parse_ms_field(parts[7]),
                        event_count: parse_count_field(parts[8]),
                        wakeup_count: parse_count_field(parts[9]),
                        expire_count: parse_count_field(parts[10]),
                        prevent_suspend_ms: parse_ms_field(parts[11]),
                    });
                }
            }
            continue;
        }
        // 计数块：`success: N` / `fail: N` / `suspend attempts: N` 等。
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            let num = val
                .strip_suffix("ms")
                .unwrap_or(val)
                .trim()
                .parse::<i64>()
                .ok();
            match key {
                "success" => view.stats.success = num,
                "fail" => view.stats.fail = num,
                "suspend attempts" => view.stats.attempts = num,
                "failed suspends" => view.stats.failed_suspends = num,
                "total suspend time" => view.stats.total_suspend_time_ms = num,
                _ => {}
            }
        }
    }
    view.wakelock_total = rows.len() as u64;
    rows.sort_by(|a, b| {
        b.total_time_ms
            .unwrap_or(0)
            .cmp(&a.total_time_ms.unwrap_or(0))
            .then_with(|| a.name.cmp(&b.name))
    });
    rows.truncate(MAX_WAKELOCKS);
    view.wakelocks = rows;
}

const MONTH_DAYS: [i64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const DAY_MS: i64 = 86_400_000;

/// threadtime `MM-DD HH:MM:SS.mmm` → 年内相对 ms（非闰年口径；仅用于序列间隔）。
fn threadtime_to_ms(line: &str) -> Option<i64> {
    let b = line.as_bytes();
    if b.len() < 18 {
        return None;
    }
    // 形如 `01-01 13:32:23.696`。
    if b[2] != b'-' || b[5] != b' ' || b[8] != b':' || b[11] != b':' || b[14] != b'.' {
        return None;
    }
    let month: i64 = line.get(0..2)?.parse().ok()?;
    let day: i64 = line.get(3..5)?.parse().ok()?;
    let hour: i64 = line.get(6..8)?.parse().ok()?;
    let min: i64 = line.get(9..11)?.parse().ok()?;
    let sec: i64 = line.get(12..14)?.parse().ok()?;
    let msec: i64 = line.get(15..18)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut doy: i64 = day - 1;
    for &m in MONTH_DAYS.iter().take((month - 1) as usize) {
        doy += m;
    }
    Some(((doy * 24 + hour) * 3600 + min * 60 + sec) * 1000 + msec)
}

/// 从 threadtime 行提取 PM suspend entry/exit（与 dmesg 面独立的解析器）。
fn parse_pm_line(line: &str) -> Option<SuspendEvent> {
    let pm_pos = line.find(" I PM")?;
    let after = &line[pm_pos..];
    let colon = after.find(':')?;
    let msg = after[colon + 1..].trim();
    let time_ms = threadtime_to_ms(line)?;
    if let Some(rest) = msg.strip_prefix("suspend entry") {
        let mode = rest
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim()
            .to_string();
        Some(SuspendEvent {
            time_ms,
            kind: "entry".to_string(),
            mode,
        })
    } else if msg.starts_with("suspend exit") {
        Some(SuspendEvent {
            time_ms,
            kind: "exit".to_string(),
            mode: String::new(),
        })
    } else {
        None
    }
}

/// 扫描 KERNEL LOG threadtime 的 PM suspend 序列并配对统计。
fn parse_suspend_sequence(text: &str, seq: &mut SuspendSequence) {
    let mut raw: Vec<SuspendEvent> = Vec::new();
    for line in text.lines() {
        if !line.contains(" I PM") || !line.contains("suspend ") {
            continue;
        }
        if let Some(ev) = parse_pm_line(line) {
            if ev.kind == "entry" {
                seq.entry_count += 1;
            } else {
                seq.exit_count += 1;
            }
            raw.push(ev);
        }
    }
    // 年内相对 ms 的跨年回绕修正（Dec→Jan）：保持序列单调。
    let year_ms = 365 * DAY_MS;
    let mut offset: i64 = 0;
    let mut prev: Option<i64> = None;
    let mut entry_times: Vec<i64> = Vec::new();
    let mut pending_entry: Option<i64> = None;
    let mut durations: Vec<i64> = Vec::new();
    for ev in &raw {
        let mut t = ev.time_ms;
        if let Some(p) = prev {
            if t + offset < p - 300 * DAY_MS {
                offset += year_ms;
            }
        }
        t += offset;
        prev = Some(t);
        if ev.kind == "entry" {
            if pending_entry.is_some() {
                seq.abort_count += 1;
            }
            pending_entry = Some(t);
            entry_times.push(t);
        } else if let Some(start) = pending_entry.take() {
            seq.paired_count += 1;
            durations.push((t - start).max(0));
        }
        if seq.events.len() < MAX_EVENTS {
            seq.events.push(SuspendEvent {
                time_ms: t,
                kind: ev.kind.clone(),
                mode: ev.mode.clone(),
            });
        } else {
            seq.events_truncated = true;
        }
    }
    if pending_entry.is_some() {
        seq.abort_count += 1;
    }
    if entry_times.len() >= 2 {
        let sum: i64 = entry_times
            .windows(2)
            .map(|w| (w[1] - w[0]).max(0))
            .sum();
        seq.avg_interval_ms = Some(sum / (entry_times.len() as i64 - 1));
    }
    if !durations.is_empty() {
        let sum: i64 = durations.iter().sum();
        seq.avg_duration_ms = Some(sum / durations.len() as i64);
    }
}

/// 由主 bugreport 原始文本构建 suspend_chain 视图（source_id 由调用方按同源门给出）。
pub fn build_view(text: &str, source_id: &str) -> SuspendChainView {
    let mut view = SuspendChainView {
        source_id: source_id.to_string(),
        window_caliber: "since_boot".to_string(),
        notes: vec![
            SINCE_BOOT_NOTE_ZH.to_string(),
            WINDOW_CALIBER_NOTE_ZH.to_string(),
        ],
        ..Default::default()
    };
    parse_suspend_control(text, &mut view);
    parse_suspend_sequence(text, &mut view.sequence);
    view
}

/// 视图是否含可展示事实（wakelock 表或 suspend 序列任一非空）。
pub fn has_facts(v: &SuspendChainView) -> bool {
    v.wakelock_total > 0 || v.sequence.entry_count > 0 || v.stats.success.is_some()
}

/// ai-context 有界摘要（top N wakelock＋计数；不嵌逐次事件序列）。
pub fn ai_summary(v: &SuspendChainView, top_n: usize) -> serde_json::Value {
    serde_json::json!({
        "face": "suspend-chain/v1",
        "source_mode": "read-time",
        "source_id": v.source_id,
        "window_caliber": v.window_caliber,
        "wakelock_total": v.wakelock_total,
        "wakelock_top": v.wakelocks.iter().take(top_n).collect::<Vec<_>>(),
        "stats": v.stats,
        "sequence": {
            "entry_count": v.sequence.entry_count,
            "exit_count": v.sequence.exit_count,
            "paired_count": v.sequence.paired_count,
            "abort_count": v.sequence.abort_count,
            "avg_interval_ms": v.sequence.avg_interval_ms,
            "avg_duration_ms": v.sequence.avg_duration_ms,
        },
        "notes": v.notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNTH: &str = "\
DUMP OF SERVICE suspend_control_internal:
Service host process PID: 826
  -------------------------------------------------------------
 | NAME                           | PID    | TYPE   | STATUS   | ACTIVE COUNT | TOTAL TIME   | MAX TIME     | EVENT COUNT  | WAKEUP COUNT | EXPIRE COUNT | PREVENT SUSPEND TIME | LAST CHANGE      |
  -------------------------------------------------------------
 | PowerManagerService.Display    |   3125 | Native | Active   |         1027 |   12533474ms |    2667199ms |          --- |          --- |          --- |                  --- |       26233054ms |
 | a600000.ssusb                  |    --- | Kernel | Inactive |           10 |   17554628ms |   14231730ms |           10 |            0 |            0 |                  0ms |       18751072ms |
 | userspace-abort                |    --- | Kernel | Inactive |        15910 |      36924ms |        141ms |        16053 |           18 |            0 |                  0ms |       26229063ms |

----- Suspend Stats -----
success: 2028
fail: 421
failed_freeze: 159

Suspend Info:
suspend attempts: 2449
failed suspends: 421
total suspend time: 46117072095450 ms
--------- 0.051s was the duration of dumpsys suspend_control_internal, ending at: 2027-01-02 11:21:26
DUMP OF SERVICE system_config:
------ KERNEL LOG (logcat -b kernel -v threadtime -v printable -v uid -d *:v) ------
01-01 13:32:23.696  1000 12148 12148 I PM      : suspend entry (s2idle)
01-01 13:32:23.794  1000 12148 12148 I PM      : suspend exit
01-01 13:32:23.996  1000 12148 12148 I PM      : suspend entry (s2idle)
01-01 13:37:23.576  1000 12148 12148 I PM      : suspend exit
01-01 13:37:23.836  1000 12148 12148 I PM      : suspend entry (s2idle)
------ 0.1s was the duration of KERNEL LOG ------
";

    #[test]
    fn parses_wakelock_table_and_stats_since_boot() {
        let v = build_view(SYNTH, "src");
        assert_eq!(v.source_id, "src");
        assert_eq!(v.window_caliber, "since_boot");
        assert_eq!(v.wakelock_total, 3);
        // 按 total_time 降序：a600000.ssusb 最大。
        assert_eq!(v.wakelocks[0].name, "a600000.ssusb");
        assert_eq!(v.wakelocks[0].total_time_ms, Some(17554628));
        assert_eq!(v.wakelocks[0].max_time_ms, Some(14231730));
        assert_eq!(v.wakelocks[0].kind, "Kernel");
        assert_eq!(v.wakelocks[0].prevent_suspend_ms, Some(0));
        let display = v
            .wakelocks
            .iter()
            .find(|r| r.name == "PowerManagerService.Display")
            .unwrap();
        assert_eq!(display.active_count, Some(1027));
        assert_eq!(display.event_count, None); // --- → null
        assert_eq!(v.stats.success, Some(2028));
        assert_eq!(v.stats.fail, Some(421));
        assert_eq!(v.stats.attempts, Some(2449));
        assert_eq!(v.stats.failed_suspends, Some(421));
        assert_eq!(v.stats.total_suspend_time_ms, Some(46117072095450));
        assert!(has_facts(&v));
    }

    #[test]
    fn pairs_threadtime_suspend_sequence() {
        let v = build_view(SYNTH, "src");
        let s = &v.sequence;
        assert_eq!(s.entry_count, 3);
        assert_eq!(s.exit_count, 2);
        assert_eq!(s.paired_count, 2);
        assert_eq!(s.abort_count, 1); // 末尾未配对 entry
        assert_eq!(s.events.len(), 5);
        assert_eq!(s.events[0].kind, "entry");
        assert_eq!(s.events[0].mode, "s2idle");
        // 首对时长 98ms；第二对 299580ms。
        assert_eq!(s.avg_duration_ms, Some((98 + 299580) / 2));
        // entry 间隔：300ms 与 299840ms。
        assert_eq!(s.avg_interval_ms, Some((300 + 299840) / 2));
    }

    #[test]
    fn empty_input_has_no_facts_and_is_safe() {
        let v = build_view("", "src");
        assert_eq!(v.wakelock_total, 0);
        assert_eq!(v.sequence.entry_count, 0);
        assert!(!has_facts(&v));
        assert!(v.notes.len() >= 2);
    }

    #[test]
    fn ai_summary_is_bounded_and_drops_event_list() {
        let v = build_view(SYNTH, "src");
        let j = ai_summary(&v, 2);
        assert_eq!(j["face"], "suspend-chain/v1");
        assert_eq!(j["source_mode"], "read-time");
        assert_eq!(j["wakelock_total"], 3);
        assert_eq!(j["wakelock_top"].as_array().unwrap().len(), 2);
        assert_eq!(j["sequence"]["entry_count"], 3);
        assert!(j["sequence"].get("events").is_none());
        assert_eq!(j["stats"]["success"], 2028);
    }

    #[test]
    fn ignores_dmesg_boot_timestamp_format() {
        // 原始 dmesg boot 时间戳格式不应被本面 threadtime 解析器命中。
        let dmesg = "<6>[  123.456789] PM: suspend entry (s2idle) 2027-01-01 13:32:23.696 UTC\n";
        let v = build_view(dmesg, "src");
        assert_eq!(v.sequence.entry_count, 0);
    }

    #[test]
    fn year_rollover_keeps_sequence_monotonic() {
        let text = "\
12-31 23:59:59.000  1000 1 1 I PM      : suspend entry (s2idle)
01-01 00:00:01.000  1000 1 1 I PM      : suspend exit
";
        let v = build_view(text, "src");
        assert_eq!(v.sequence.paired_count, 1);
        assert_eq!(v.sequence.avg_duration_ms, Some(2000));
    }
}
