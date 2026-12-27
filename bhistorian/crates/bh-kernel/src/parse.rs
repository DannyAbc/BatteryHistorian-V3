//! wakesource activate/deactivate 状态机与 raw 区间（`kernel/kernel.go:86-143` 逐行迁移）。
//!
//! 转换后行按 `kernel.go:42-44` `WakeSourceRE` 语义匹配（整行与捕获先 TrimSpace，
//! `historianutils.go:62-69`）；UTC 秒按 Go `time.ParseInLocation(TimeLayout,…,UTC)`
//! 固定宽度解析，小数补零后取前 3 位十进制（`bugreportutils.go:314-340`），
//! 即截断毫秒不舍入。raw 保留闭合事件序与源行号；多个 EOF 区间按激活行序稳定闭合
//! （Go map 迭代无序的显式安全分歧，legacy ⑥）。

use bh_domain::time::wall_time_to_unix_us;

use crate::KernelError;

/// CSV 表头（`csv/csv.go:28-29` `FileHeader`）。
pub const CSV_HEADER: &str = "metric,type,start_time,end_time,value,opt";

/// CSV 行前缀（`kernel.go:51-58`）。
const KERNEL_WAKE_SOURCE: &str = "Kernel Wakesource";
const SERVICE_TYPE: &str = "service";
const POSITIVE: &str = "wakeup_source_activate";
const NEGATIVE: &str = "wakeup_source_deactivate";

/// raw 区间（wire/闭合序）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelWakeInterval {
    pub wake_source: String,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    /// 激活事件的源行号（1 起始）。
    pub activate_line: usize,
    /// 闭合事件的源行号；EOF 闭合为 None。
    pub close_line: Option<usize>,
}

/// 状态机结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseOutcome {
    /// 区间按闭合先后 append；EOF active 以激活行序稳定闭合。
    pub intervals: Vec<KernelWakeInterval>,
    /// 收集的非致命错误（重复 activate／孤立 deactivate／未知 transition／非法时间）。
    pub errors: Vec<String>,
    /// 是否有任一事件成功解析时间（`kernel.go:96-105` matched）。
    pub matched: bool,
}

/// 活跃源（activeMap entry，`kernel.go:61-65`）。
struct Active {
    start_utc_ms: i64,
    activate_line: usize,
}

/// 转换后事件行 → raw 区间（`kernel.Parse` 状态机）。
pub fn parse_events(events: &[crate::convert::ConvertedEvent]) -> ParseOutcome {
    let mut intervals: Vec<KernelWakeInterval> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut active: Vec<(String, Active)> = Vec::new();
    let mut cur_time: i64 = 0;
    let mut matched = false;

    for ev in events {
        let Some((time_stamp, remainder, transition, value)) = match_wake_source(&ev.text) else {
            continue;
        };
        // :100-104：非法时间报错且该事件不置 matched。
        let Ok(timestamp_ms) = time_stamp_to_ms(&time_stamp, &remainder) else {
            errors.push(format!(
                "line {}: invalid timestamp {:?}",
                ev.line_no, time_stamp
            ));
            continue;
        };
        matched = true;
        // :109：先更新 curTime，再校验 transition。
        cur_time = timestamp_ms;
        let already = active.iter().position(|(k, _)| *k == value);
        match transition.as_str() {
            // :116-124：同名未 active 才开区间；重复 activate 记录并忽略，不重置 start。
            POSITIVE => {
                if already.is_some() {
                    errors.push(format!(
                        "two positive transitions for {KERNEL_WAKE_SOURCE:?}, wakesource {value:?}"
                    ));
                    continue;
                }
                // csv.go:213 GetStartTime()==0 守卫：0 起点不产生区间（此处仍占 active 名额）。
                active.push((
                    value.clone(),
                    Active {
                        start_utc_ms: timestamp_ms,
                        activate_line: ev.line_no,
                    },
                ));
            }
            // :126-132：孤立 deactivate 记录并忽略；正常按当前时间闭合。
            NEGATIVE => {
                let Some(pos) = already else {
                    errors.push(format!(
                        "negative transition without positive transition for {KERNEL_WAKE_SOURCE:?}, wakesource {value:?}"
                    ));
                    continue;
                };
                let (_, act) = active.remove(pos);
                if act.start_utc_ms != 0 {
                    intervals.push(KernelWakeInterval {
                        wake_source: value.clone(),
                        start_utc_ms: act.start_utc_ms,
                        end_utc_ms: cur_time,
                        activate_line: act.activate_line,
                        close_line: Some(ev.line_no),
                    });
                }
            }
            // :134-136：未知 transition 记录并忽略。
            other => {
                errors.push(format!(
                    "unknown transition for {KERNEL_WAKE_SOURCE:?} {other:?}"
                ));
            }
        }
    }
    // :141：EOF 将所有仍 active 的区间闭合到 curTime（以激活行序稳定闭合）。
    let mut pending: Vec<(String, Active)> = active;
    pending.sort_by_key(|(_, a)| a.activate_line);
    for (value, act) in pending {
        if act.start_utc_ms != 0 {
            intervals.push(KernelWakeInterval {
                wake_source: value,
                start_utc_ms: act.start_utc_ms,
                end_utc_ms: cur_time,
                activate_line: act.activate_line,
                close_line: None,
            });
        }
    }
    ParseOutcome {
        intervals,
        errors,
        matched,
    }
}

/// canonical CSV（`kernel_csv_order_key/v1=(start_utc_ms,end_utc_ms,wake_source)` 升序，
/// 6 列固定序列化；header 首行、逐行 LF）。
pub fn render_canonical_csv(intervals: &[KernelWakeInterval]) -> String {
    let mut sorted: Vec<&KernelWakeInterval> = intervals.iter().collect();
    sorted.sort_by(|a, b| {
        (a.start_utc_ms, a.end_utc_ms, &a.wake_source).cmp(&(
            b.start_utc_ms,
            b.end_utc_ms,
            &b.wake_source,
        ))
    });
    let mut out = String::from(CSV_HEADER);
    out.push('\n');
    for iv in sorted {
        out.push_str(&format!(
            "{KERNEL_WAKE_SOURCE},{SERVICE_TYPE},{},{},{},\n",
            iv.start_utc_ms, iv.end_utc_ms, iv.wake_source
        ));
    }
    out
}

/// `WakeSourceRE`（`kernel.go:42-44`）手写等价：前缀＋`"YYYY-MM-DD HH:MM:SS.<digits>"`
/// ＋`<transition>:`＋非空白 wakesource；尾部 `state=...` 不进入值。整行及捕获先 TrimSpace。
fn match_wake_source(line: &str) -> Option<(String, String, String, String)> {
    let line = line.trim();
    // ^ [^"]+ \s+ ["]
    let q = line.find('"')?;
    if q < 2 || !line[..q].ends_with(char::is_whitespace) {
        return None;
    }
    let rest = &line[q + 1..];
    let close = rest.find('"')?;
    let content = &rest[..close];
    // (?P<timeStamp>[^.]+) [.] (?P<remainder>\d+)：贪婪 → 最后一个小数点。
    let dot = content.rfind('.')?;
    if content[..dot].is_empty() {
        return None;
    }
    let remainder = &content[dot + 1..];
    if remainder.is_empty() || !remainder.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // \s+ (?P<transitionType>\S+): \s+ (?P<value>\S+)
    let after = &rest[close + 1..];
    let trimmed = after.trim_start();
    if trimmed.len() == after.len() {
        return None;
    }
    let tok_end = trimmed.find(' ').unwrap_or(trimmed.len());
    let token = &trimmed[..tok_end];
    let transition = token.strip_suffix(':')?;
    if transition.is_empty() {
        return None;
    }
    let value_part = trimmed[tok_end..].trim_start();
    if value_part.len() == trimmed[tok_end..].len() || value_part.is_empty() {
        return None;
    }
    let value_end = value_part.find(' ').unwrap_or(value_part.len());
    Some((
        content[..dot].trim().to_string(),
        remainder.to_string(),
        transition.to_string(),
        value_part[..value_end].trim().to_string(),
    ))
}

/// `TimeStampToMs`（`bugreportutils.go:314-329`）＋ `SecFractionAsMs`（`:331-340`）：
/// Go `time.ParseInLocation("2006-01-02 15:04:05",…,UTC)` 固定宽度；小数补零取前 3 位。
fn time_stamp_to_ms(time_stamp: &str, remainder: &str) -> Result<i64, KernelError> {
    let b = time_stamp.as_bytes();
    // 固定宽度：YYYY-MM-DD HH:MM:SS（Go layout 数字位宽均为定宽）。
    // 6 个数字段（年/月/日/时/分/秒）＋ 5 个分隔符。
    let expect = [4usize, 2, 2, 2, 2, 2];
    let seps = *b"-- ::";
    let mut pos = 0usize;
    let mut nums: Vec<u32> = Vec::with_capacity(6);
    for (i, width) in expect.iter().enumerate() {
        if i > 0 {
            if pos >= b.len() || b[pos] != seps[i - 1] {
                return Err(KernelError::InvalidTime {
                    detail: format!("bad layout {time_stamp:?}"),
                });
            }
            pos += 1;
        }
        if pos + width > b.len() {
            return Err(KernelError::InvalidTime {
                detail: format!("bad layout {time_stamp:?}"),
            });
        }
        let chunk = &time_stamp[pos..pos + width];
        if !chunk.bytes().all(|c| c.is_ascii_digit()) {
            return Err(KernelError::InvalidTime {
                detail: format!("bad layout {time_stamp:?}"),
            });
        }
        nums.push(chunk.parse::<u32>().map_err(|_| KernelError::InvalidTime {
            detail: format!("bad layout {time_stamp:?}"),
        })?);
        pos += width;
    }
    if pos != b.len() {
        return Err(KernelError::InvalidTime {
            detail: format!("bad layout {time_stamp:?}"),
        });
    }
    let secs = wall_time_to_unix_us(
        nums[0] as i64,
        nums[1],
        nums[2],
        nums[3],
        nums[4],
        nums[5],
        0,
        0,
    )
    .map_err(|_| KernelError::InvalidTime {
        detail: format!("bad layout {time_stamp:?}"),
    })?;
    // SecFractionAsMs：fr+"000" 取前 3 位十进制 ParseInt（截断毫秒不舍入）。
    let mut fr: Vec<u8> = remainder.as_bytes().to_vec();
    fr.extend_from_slice(b"000");
    let ms_str = std::str::from_utf8(&fr[..3]).map_err(|_| KernelError::InvalidTime {
        detail: format!("bad remainder {remainder:?}"),
    })?;
    let ms: i64 = ms_str.parse().map_err(|_| KernelError::InvalidTime {
        detail: format!("bad remainder {remainder:?}"),
    })?;
    // `t.Unix()*1000 + ms`：整秒部分取 UTC 微秒 /1000（micro 恒 0，精确）。
    secs.checked_div(1_000)
        .and_then(|v| v.checked_add(ms))
        .ok_or_else(|| KernelError::Overflow {
            detail: format!("timestamp ms overflow {time_stamp:?}"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::ConvertedEvent;

    fn ev(line_no: usize, text: &str) -> ConvertedEvent {
        ConvertedEvent {
            line_no,
            text: text.to_string(),
        }
    }

    fn events(lines: &[&str]) -> Vec<ConvertedEvent> {
        lines
            .iter()
            .enumerate()
            .map(|(i, t)| ev(i + 1, t))
            .collect()
    }

    const ACT_A: &str =
        r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00.100000" wakeup_source_activate: A state=0x1 "#;
    const ACT_B: &str =
        r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00.200000" wakeup_source_activate: B state=0x2 "#;
    const DEACT_B: &str = r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00.300000" wakeup_source_deactivate: B state=0x3 "#;
    const DEACT_A: &str = r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00.400000" wakeup_source_deactivate: A state=0x4 "#;

    #[test]
    fn kernel_parse_two_intervals_and_lines() {
        let out = parse_events(&events(&[
            r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00.100000" wakeup_source_activate: [timerfd] state=0x1 "#,
            r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00.900000" wakeup_source_deactivate: [timerfd] state=0x2 "#,
        ]));
        assert!(out.matched);
        assert!(out.errors.is_empty());
        assert_eq!(out.intervals.len(), 1);
        let iv = &out.intervals[0];
        assert_eq!(iv.wake_source, "[timerfd]");
        assert_eq!(iv.start_utc_ms, 1432842600100);
        assert_eq!(iv.end_utc_ms, 1432842600900);
        assert_eq!(iv.activate_line, 1);
        assert_eq!(iv.close_line, Some(2));
    }

    #[test]
    fn kernel_parse_duplicate_activate_keeps_start() {
        let out = parse_events(&events(&[
            ACT_A,
            r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00.200000" wakeup_source_activate: A state=0x2 "#,
            DEACT_A,
        ]));
        assert_eq!(
            out.errors,
            vec![
                "two positive transitions for \"Kernel Wakesource\", wakesource \"A\"".to_string()
            ]
        );
        assert_eq!(out.intervals.len(), 1);
        // start 不被第二次 activate 重置。
        assert_eq!(out.intervals[0].start_utc_ms, 1432842600100);
        assert_eq!(out.intervals[0].end_utc_ms, 1432842600400);
    }

    #[test]
    fn kernel_parse_deactivate_without_activate_errors() {
        let out = parse_events(&events(&[DEACT_A]));
        assert_eq!(out.errors, vec![
            "negative transition without positive transition for \"Kernel Wakesource\", wakesource \"A\"".to_string()
        ]);
        assert!(out.intervals.is_empty());
        assert!(out.matched);
    }

    #[test]
    fn kernel_parse_unknown_transition_errors() {
        let out = parse_events(&events(&[
            r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00.100000" wakeup_source_foo: A state=0x1 "#,
        ]));
        assert_eq!(
            out.errors,
            vec!["unknown transition for \"Kernel Wakesource\" \"wakeup_source_foo\"".to_string()]
        );
        assert!(out.intervals.is_empty());
    }

    #[test]
    fn kernel_parse_invalid_time_not_matched() {
        let out = parse_events(&events(&[
            r#"<idle>-0 [001] d..2 "2015-99-99 99:99:99.000000" wakeup_source_activate: A state=0x1 "#,
            ACT_B,
            DEACT_B,
        ]));
        assert_eq!(out.errors.len(), 1);
        assert!(out.errors[0].contains("invalid timestamp"));
        assert_eq!(out.intervals.len(), 1);
        assert_eq!(out.intervals[0].wake_source, "B");
    }

    #[test]
    fn kernel_parse_eof_closes_in_activation_order() {
        let out = parse_events(&events(&[ACT_A, ACT_B]));
        assert_eq!(out.intervals.len(), 2);
        assert_eq!(out.intervals[0].wake_source, "A");
        assert_eq!(out.intervals[1].wake_source, "B");
        assert_eq!(out.intervals[0].close_line, None);
        // EOF 闭合到 curTime（最后成功事件的时间）。
        assert_eq!(out.intervals[0].end_utc_ms, 1432842600200);
        assert_eq!(out.intervals[1].end_utc_ms, 1432842600200);
    }

    #[test]
    fn kernel_parse_overlap_raw_close_order_vs_csv_key_order() {
        // A activate→B activate→B deactivate→A deactivate：raw=闭合序 B,A；
        // golden order_key=(start,end,value) 升序 → A,B。
        let out = parse_events(&events(&[ACT_A, ACT_B, DEACT_B, DEACT_A]));
        let raw: Vec<&str> = out
            .intervals
            .iter()
            .map(|i| i.wake_source.as_str())
            .collect();
        assert_eq!(raw, vec!["B", "A"]);
        let csv = render_canonical_csv(&out.intervals);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[1].ends_with(",A,"));
        assert!(lines[2].ends_with(",B,"));
    }

    #[test]
    fn kernel_parse_zero_start_activate_opens_no_interval() {
        // csv.go:213 GetStartTime()==0 守卫：0 起点 activate 不产生区间，
        // 但仍占 active 名额（重复 activate 仍报错）。
        let out = parse_events(&events(&[
            r#"<idle>-0 [001] d..2 "1970-01-01 00:00:00.000000" wakeup_source_activate: A state=0x1 "#,
            r#"<idle>-0 [001] d..2 "1970-01-01 00:00:01.000000" wakeup_source_activate: A state=0x2 "#,
            r#"<idle>-0 [001] d..2 "1970-01-01 00:00:02.000000" wakeup_source_deactivate: A state=0x3 "#,
        ]));
        assert_eq!(
            out.errors,
            vec![
                "two positive transitions for \"Kernel Wakesource\", wakesource \"A\"".to_string()
            ]
        );
        assert!(out.intervals.is_empty());
    }

    #[test]
    fn kernel_parse_zero_microsecond_text_not_recognized() {
        // 0 微秒文本无小数段，不被 WakeSourceRE 识别（不入 golden 的边界）。
        let out = parse_events(&events(&[
            r#"<idle>-0 [001] d..2 "2015-05-28 19:50:00" wakeup_source_activate: A state=0x1 "#,
        ]));
        assert!(!out.matched);
        assert!(out.intervals.is_empty());
        assert!(out.errors.is_empty());
    }

    #[test]
    fn kernel_time_stamp_truncates_ms_without_rounding() {
        // 123456µs → 123ms（SecFractionAsMs 取前 3 位，截断不舍入）。
        assert_eq!(
            time_stamp_to_ms("2015-05-28 19:50:27", "123456").unwrap(),
            1432842627123
        );
        assert_eq!(
            time_stamp_to_ms("2015-05-28 19:50:27", "999999").unwrap(),
            1432842627999
        );
        assert!(time_stamp_to_ms("2015-05-28 19:50:2x", "000000").is_err());
    }
}
