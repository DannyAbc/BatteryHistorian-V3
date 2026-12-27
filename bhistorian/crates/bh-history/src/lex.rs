//! history 行词法与事件识别（M1-2-a）。
//!
//! `GO` = 冻结树 `parseutils/parseutils.go`。等价正则锚点：
//! - `GenericHistoryLineRE = ^9,h,(\d+).*`（GO:84-86）
//! - `GenericHistoryStringPoolLineRE = ^9,hsp,(\d+),(-?\d+),(.+)`（GO:88-90）
//! - `VersionLineRE = ^9,\d+,i,vers,(\d+),\d+,.*`（GO:92-93）
//! - 事件：`ResetRE`（GO:68-70）、`ShutdownRE`（GO:72-74）、`StartRE`（GO:76-78）、
//!   `TimeRE`（GO:80-82）、`OverflowRE`（GO:98-100）。
//!
//! 口径：正则一律前缀匹配（无 `$` 锚），`\d` 为 ASCII 数字，`\d+` 至少一位。
//! 数值字段按原始词素切片返回（`&str`），整数换算（`strconv.ParseInt` 及其
//! 溢出错误）留给调用方——`fix_timeline` 在时间轴上下文内自行换算。

/// checkin wire 版本前缀（GO:46 `BatteryStatsCheckinVersion`）。
pub const CHECKIN_VERSION: &str = "9";
/// history 数据行标记（GO:48 `HistoryData`）。
pub const HISTORY_DATA: &str = "h";
/// history 字符串池行标记（GO:47 `HistoryStringPool`）。
pub const HISTORY_STRING_POOL: &str = "hsp";

/// `fixTimeline` 保留的行类别（GO:3232-3237）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineClass {
    /// `9,h,<timeDelta>...`（GenericHistoryLineRE）。
    History,
    /// `9,hsp,<index>,<uid>,<service>`（GenericHistoryStringPoolLineRE）。
    StringPool,
    /// `9,<uid>,i,vers,<version>,<...>,...`（VersionLineRE）。
    Version,
    /// 其余行：`fixTimeline` 静默丢弃，`analyzeHistoryLine` 报 unknown（GO:2967）。
    Other,
}

/// `9,hsp,<index>,<uid>,<service>` 的字段切片（uid 可带 `-` 前缀）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StringPoolLine<'a> {
    pub index: &'a str,
    pub uid: &'a str,
    pub service: &'a str,
}

/// `9,<uid>,i,vers,<version>,<...>,...` 的版本词素切片。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionLine<'a> {
    pub version: &'a str,
}

/// history 行事件（与 `analyzeData` 的分派顺序一致，GO:2791-2924）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryEvent<'a> {
    /// `9,h,<delta>:RESET:TIME:<ts>`（GO:68-70）。
    ResetTime { time_stamp: &'a str },
    /// `9,h,<delta>:SHUTDOWN`（GO:72-74）。
    Shutdown,
    /// `9,h,<delta>:START`（GO:76-78）。
    Start,
    /// `9,h,<delta>:TIME:<ts>`（GO:80-82）。
    Time { time_stamp: &'a str },
    /// `9,h,<delta>:*OVERFLOW*`（GO:98-100）。
    Overflow,
    /// 其他 `9,h,<delta>...` 行（GO:2876 起走 token 分派）。
    Other,
}

/// `9,h,<timeDelta>...` 行的 delta 与事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryLine<'a> {
    /// `(\d+)` 原始词素（`strconv.ParseInt` 由调用方执行）。
    pub delta_msec: &'a str,
    pub event: HistoryEvent<'a>,
}

/// 行分类（GO:84-93 三条正则的并集判定）。
pub fn classify_line(line: &str) -> LineClass {
    if history_parts(line).is_some() {
        LineClass::History
    } else if parse_string_pool_line(line).is_some() {
        LineClass::StringPool
    } else if parse_version_line(line).is_some() {
        LineClass::Version
    } else {
        LineClass::Other
    }
}

/// 解析 `9,h,<timeDelta>...`（GenericHistoryLineRE，GO:84-86）。
pub fn parse_history_line(line: &str) -> Option<HistoryLine<'_>> {
    let (delta_msec, rest) = history_parts(line)?;
    Some(HistoryLine {
        delta_msec,
        event: history_event(rest),
    })
}

/// 解析 `9,hsp,<index>,<uid>,<service>`（GO:88-90）。
pub fn parse_string_pool_line(line: &str) -> Option<StringPoolLine<'_>> {
    let rest = line.strip_prefix("9,hsp,")?;
    let (index, rest) = split_digits(rest)?;
    let rest = rest.strip_prefix(',')?;
    let (uid, rest) = split_uid(rest)?;
    let rest = rest.strip_prefix(',')?;
    // `(.+)`：service 至少一个字符。
    if rest.is_empty() {
        return None;
    }
    Some(StringPoolLine {
        index,
        uid,
        service: rest,
    })
}

/// 解析 `9,<uid>,i,vers,<version>,<...>,...`（GO:92-93）。
pub fn parse_version_line(line: &str) -> Option<VersionLine<'_>> {
    let rest = line.strip_prefix("9,")?;
    let (_, rest) = split_digits(rest)?;
    let rest = rest.strip_prefix(",i,vers,")?;
    let (version, rest) = split_digits(rest)?;
    let (_, rest) = split_digits(rest.strip_prefix(',')?)?;
    // `,\d+,.*` 中末尾逗号必需，其后可为空。
    rest.strip_prefix(',')?;
    Some(VersionLine { version })
}

/// 剥离 `9,h,` 前缀与 `(\d+)` delta，返回 (delta, 其后剩余)。
fn history_parts(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("9,h,")?;
    split_digits(rest)
}

/// 事件识别（前缀匹配，与 GO:68-100 的正则锚点等价）。
fn history_event(rest: &str) -> HistoryEvent<'_> {
    if let Some(time_stamp) = rest.strip_prefix(":RESET:TIME:").and_then(leading_digits) {
        return HistoryEvent::ResetTime { time_stamp };
    }
    if rest.starts_with(":SHUTDOWN") {
        return HistoryEvent::Shutdown;
    }
    if rest.starts_with(":START") {
        return HistoryEvent::Start;
    }
    if let Some(time_stamp) = rest.strip_prefix(":TIME:").and_then(leading_digits) {
        return HistoryEvent::Time { time_stamp };
    }
    if rest.starts_with(":*OVERFLOW*") {
        return HistoryEvent::Overflow;
    }
    HistoryEvent::Other
}

/// 连续 ASCII 数字前缀（至少一位），返回切片。
fn leading_digits(s: &str) -> Option<&str> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if end == 0 {
        None
    } else {
        Some(&s[..end])
    }
}

/// 拆出 `(\d+)` 前缀与其后剩余。
fn split_digits(s: &str) -> Option<(&str, &str)> {
    let digits = leading_digits(s)?;
    Some((digits, &s[digits.len()..]))
}

/// 拆出 `(-?\d+)` 前缀与其后剩余（`-` 只允许出现一次）。
fn split_uid(s: &str) -> Option<(&str, &str)> {
    if let Some(after_sign) = s.strip_prefix('-') {
        let (digits, rest) = split_digits(after_sign)?;
        let len = 1 + digits.len();
        Some((&s[..len], rest))
    } else {
        split_digits(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_history_lines() {
        assert_eq!(classify_line("9,h,292:TIME:141688362"), LineClass::History);
        assert_eq!(classify_line("9,h,0,+r,+BP"), LineClass::History);
        assert_eq!(
            classify_line("9,h,0:RESET:TIME:141688070"),
            LineClass::History
        );
        assert_eq!(
            classify_line("9,hsp,0,-1000,com.google.android.youtube"),
            LineClass::StringPool
        );
        assert_eq!(
            classify_line("9,0,i,vers,12,116,LVX72L,LVY29G"),
            LineClass::Version
        );
        // GO:92-93 要求 vers 后第二个数字段后仍有逗号。
        assert_eq!(classify_line("9,0,i,vers,12,116"), LineClass::Other);
        assert_eq!(classify_line("9,0,i,uid,10079,com.x"), LineClass::Other);
        assert_eq!(classify_line("9,0,l,br,326100,171,0,0,1"), LineClass::Other);
        assert_eq!(classify_line("NEXT: 3"), LineClass::Other);
        assert_eq!(classify_line("7,h,1:TIME:100"), LineClass::Other);
        // delta 必须是 ASCII 数字，负 delta 行不是 history 行。
        assert_eq!(classify_line("9,h,-500,+W"), LineClass::Other);
        assert_eq!(classify_line("9,h,:TIME:1"), LineClass::Other);
    }

    #[test]
    fn parses_history_events() {
        let line = parse_history_line("9,h,292:TIME:141688362").expect("time line");
        assert_eq!(line.delta_msec, "292");
        assert_eq!(
            line.event,
            HistoryEvent::Time {
                time_stamp: "141688362"
            }
        );

        let line = parse_history_line("9,h,4051:RESET:TIME:1426513282239").expect("reset line");
        assert_eq!(line.delta_msec, "4051");
        assert_eq!(
            line.event,
            HistoryEvent::ResetTime {
                time_stamp: "1426513282239"
            }
        );

        assert_eq!(
            parse_history_line("9,h,4:START").expect("start").event,
            HistoryEvent::Start
        );
        assert_eq!(
            parse_history_line("9,h,709:SHUTDOWN")
                .expect("shutdown")
                .event,
            HistoryEvent::Shutdown
        );
        assert_eq!(
            parse_history_line("9,h,12:*OVERFLOW*")
                .expect("overflow")
                .event,
            HistoryEvent::Overflow
        );
        assert_eq!(
            parse_history_line("9,h,0,+r,+BP").expect("data").event,
            HistoryEvent::Other
        );
        // GO 正则无尾部锚：`:STARTUP` 仍命中 StartRE。
        assert_eq!(
            parse_history_line("9,h,4:STARTUP")
                .expect("start prefix")
                .event,
            HistoryEvent::Start
        );
        // TimeRE 要求 ts 至少一位；缺 ts 时不算 TIME 事件。
        assert_eq!(
            parse_history_line("9,h,0:TIME:").expect("time no ts").event,
            HistoryEvent::Other
        );
        assert!(parse_history_line("9,hsp,0,1000,com.x").is_none());
    }

    #[test]
    fn parses_string_pool_and_version_lines() {
        let pool = parse_string_pool_line("9,hsp,3,-10079,com.google.android.youtube")
            .expect("string pool line");
        assert_eq!(pool.index, "3");
        assert_eq!(pool.uid, "-10079");
        assert_eq!(pool.service, "com.google.android.youtube");

        assert!(parse_string_pool_line("9,hsp,3,-10079,").is_none());
        assert!(parse_string_pool_line("9,hsp,3,--1,com.x").is_none());

        let vers = parse_version_line("9,0,i,vers,12,116,LVX72L,LVY29G").expect("version line");
        assert_eq!(vers.version, "12");
        assert!(parse_version_line("9,0,i,vers,,116,X").is_none());
        assert!(parse_version_line("9,0,i,vers,12,116").is_none());
    }
}
