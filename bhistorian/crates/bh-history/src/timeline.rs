//! history 时间轴修正：`fixTimeline` 等价实现（GO:3217-3289）。
//!
//! 语义（逐步对齐冻结树 `parseutils/parseutils.go`）：
//! - 过滤：`strings.Split(history, "\n")` 后 `TrimSpace`，只保留 h／hsp／vers
//!   三类行，其余静默丢弃（GO:3232-3237）。被丢弃的行包括负 delta 行
//!   `9,h,-500,...`、`NEXT: N`、`7,h,...`（其分支在主链不可达，见 P9 矩阵）。
//! - 反向扫描（GO:3245-3286）：以最后一条 TIME／RESET 为最可信锚，向前累减
//!   delta；遇到 START／SHUTDOWN 即放弃当前锚并继续向前找（GO:3248-3254）。
//! - 含 `:TIME:` 的行（`strings.Split` 恰好 2 段）用当前 time 改写并置
//!   changed（GO:3255-3263）；time < 0 → 错误 `negative time calculated`
//!   （GO:3256-3259，整份放弃）。
//! - delta 累减只作用于 h 行（GO:3264-3270），delta 非整数/溢出 → 错误；
//!   取锚 TimeRE 优先于 ResetRE，锚 = timeStamp − timeDelta（GO:3271-3286）。
//!
//! 行序不变：反向扫描只改写 `:TIME:` 值，不调序。

use std::fmt;

use crate::lex::{classify_line, parse_history_line, HistoryEvent, LineClass};

/// `fixTimeline` 错误（对应 Go 的 `errors.New` / `strconv.ParseInt` 返回）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineError {
    /// GO:3257-3259：改写 `:TIME:` 时算出负时刻。
    NegativeTime,
    /// GO:3266-3268 / 3275-3283：delta 或 timeStamp 的 `strconv.ParseInt` 失败。
    /// 数字词素由正则保证，实际只可能溢出 i64。
    ParseInt { value: String },
}

impl fmt::Display for TimelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimelineError::NegativeTime => f.write_str("negative time calculated"),
            TimelineError::ParseInt { value } => {
                write!(
                    f,
                    "strconv.ParseInt: parsing \"{}\": value out of range",
                    value
                )
            }
        }
    }
}

impl std::error::Error for TimelineError {}

/// 等价 `fixTimeline`：返回（修正后的行序列, 时间戳是否被改写）。
///
/// 输入按 `\n` 切行；每行先 `TrimSpace`，只保留 h／hsp／vers 三类行。
/// 出错时整份放弃（不返回部分结果），与 Go 的 `nil, err` 一致。
pub fn fix_timeline(history: &str) -> Result<(Vec<String>, bool), TimelineError> {
    // GO:3232-3237 过滤非 history 行。
    let mut lines: Vec<String> = Vec::new();
    for raw in history.split('\n') {
        let line = raw.trim();
        if matches!(
            classify_line(line),
            LineClass::History | LineClass::StringPool | LineClass::Version
        ) {
            lines.push(line.to_string());
        }
    }

    let mut changed = false;
    // 当前行之前的时刻（delta 尚未累减）。
    let mut time: i64 = 0;
    let mut time_found = false;

    // GO:3245-3286 反向扫描。
    for i in (0..lines.len()).rev() {
        let line = lines[i].clone();
        let parsed = parse_history_line(&line);

        if time_found {
            // GO:3248-3254：START/SHUTDOWN 说明当前 time 对更早的行无效，丢弃锚。
            if let Some(entry) = &parsed {
                if matches!(entry.event, HistoryEvent::Start | HistoryEvent::Shutdown) {
                    time_found = false;
                    continue;
                }
            }

            // GO:3255-3263：`:TIME:` 恰好分成 2 段才改写（RESET 与 TIME 共用）。
            let mut segments = line.split(":TIME:");
            if let (Some(head), Some(_), None) = (segments.next(), segments.next(), segments.next())
            {
                if time < 0 {
                    return Err(TimelineError::NegativeTime);
                }
                lines[i] = format!("{}:TIME:{}", head, time);
                changed = true;
            }

            // GO:3264-3270：仅 GenericHistoryLineRE 命中的行累减 delta
            // （Go 的 int64 减法溢出回绕，这里同）。
            if let Some(entry) = &parsed {
                time = time.wrapping_sub(parse_int(entry.delta_msec)?);
            }
        } else if let Some(entry) = &parsed {
            // GO:3271-3286：TimeRE 优先，其次 ResetRE；锚 = timeStamp − timeDelta。
            let time_stamp = match entry.event {
                HistoryEvent::Time { time_stamp } | HistoryEvent::ResetTime { time_stamp } => {
                    Some(time_stamp)
                }
                _ => None,
            };
            if let Some(time_stamp) = time_stamp {
                time = parse_int(time_stamp)? - parse_int(entry.delta_msec)?;
                time_found = true;
            }
        }
    }

    Ok((lines, changed))
}

/// `strconv.ParseInt(s, 10, 64)` 等价：数字词素 → i64，溢出即错误。
fn parse_int(digits: &str) -> Result<i64, TimelineError> {
    digits.parse::<i64>().map_err(|_| TimelineError::ParseInt {
        value: digits.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GOT:602-`TestFixTimeline` input（含两条应被过滤的非 history 行）。
    const FIX_TIMELINE_INPUT: &[&str] = &[
        "9,0,i,vers,12,116,LVX72L,LVY29G",
        "9,h,0:RESET:TIME:141688070",
        "9,h,0,Bl=46,Bs=d,Bh=g,Bp=u,Bt=326,Bv=3814,+r,+BP",
        "9,h,292:TIME:141688362",
        "9,h,36838,Bt=336",
        "9,h,207,Bp=n,Bt=390,Bv=3815,-BP",
        "9,h,4:START",
        "9,h,0:TIME:507421",
        "9,h,6996,Bl=44,Bs=d,Bh=g,Bp=n,Bt=285,Bv=3703,+r",
        "9,h,85:TIME:514503",
        "9,h,1686,+s,+S",
        "9,h,288,Sb=1",
        "9,h,386,Sb=0,+Eur=2",
        "9,h,309,+a,+Euf=2",
        "9,h,236,Pst=off",
        "9,h,1371,+Psc,Pst=out",
        "9,h,33233,Sb=1",
        "9,h,9286,Bl=43,Bv=3765",
        "9,h,0:TIME:1422918458646",
        "9,h,5571,Bl=58,Bs=d,Bh=g,Bp=n,Bt=227,Bv=3803,+r",
        "9,h,1246,+s,+S,Sb=4",
        "9,h,533,Sb=1,+Wr,+W",
        "9,h,605,-W",
        "9,h,2,+a,+W,Wsp=scan,+Eur=2",
        "9,h,351,-a,",
        "9,h,906,-a",
        "9,h,43,+a",
        "9,h,31,-a",
        "9,h,50,+a",
        "9,h,37,-Psc,-a,Pst=in",
        "9,h,788:TIME:1422918470191",
        "9,h,900,+Wl,+Ws,+Pr,Pcn=lte,Pss=2",
        "9,h,1065,-Ws",
        "9,h,1299,-Wl",
        "9,h,1629,+Wl,+Ws",
        "9,h,897,-Wl,-Ws",
        "9,h,161,+Eur=137",
        "9,h,3628,+Wl",
        "9,h,4429,+Ws,+a",
        "9,h,1185,-Ws",
        "9,h,3593,Pss=3",
        "9,h,6966,-a",
        "9,h,2215,-W",
        "9,h,980,+W",
        "9,h,3043,+S",
        "9,h,0,-S",
        "9,h,1184,+Ws",
        "9,h,193,Bl=57,Bv=3531,-s,-Ws",
        "9,h,5530,Wsp=asced",
        "9,h,771,Wsp=4-way",
        "9,h,21,Wss=4,Wsp=group",
        "9,h,130,+Ws,Wsp=compl",
        "9,h,391,-Ws",
        "9,h,2024,+s",
        "9,h,3067,-s,+a",
        "9,h,5377,-Wl",
        "9,h,3138,+Ws,-Pr,Pcn=none",
        "9,h,593,-Ws",
        "9,h,1032,+S",
        "9,h,1181,+Wl",
        "9,h,213,-Wl",
        "9,h,492,-S",
        "9,h,709:SHUTDOWN",
        "9,h,38:START",
        "9,h,0:TIME:1422979129104",
        "9,h,5902,Bl=56,Bs=d,Bh=g,Bp=a,Bt=143,Bv=3921,+r,+BP",
        "9,h,820,+Euf=2",
        // Random lines that should be filtered out.
        "9,0,i,uid,10079,com.google.android.youtube",
        "9,0,l,br,326100,171,0,0,1",
    ];

    /// GOT:663-`TestFixTimeline` want（逐行逐值）。
    const FIX_TIMELINE_WANT: &[&str] = &[
        "9,0,i,vers,12,116,LVX72L,LVY29G",
        "9,h,0:RESET:TIME:141688070",
        "9,h,0,Bl=46,Bs=d,Bh=g,Bp=u,Bt=326,Bv=3814,+r,+BP",
        "9,h,292:TIME:141688362",
        "9,h,36838,Bt=336",
        "9,h,207,Bp=n,Bt=390,Bv=3815,-BP",
        "9,h,4:START",
        "9,h,0:TIME:1422918406152",
        "9,h,6996,Bl=44,Bs=d,Bh=g,Bp=n,Bt=285,Bv=3703,+r",
        "9,h,85:TIME:1422918413233",
        "9,h,1686,+s,+S",
        "9,h,288,Sb=1",
        "9,h,386,Sb=0,+Eur=2",
        "9,h,309,+a,+Euf=2",
        "9,h,236,Pst=off",
        "9,h,1371,+Psc,Pst=out",
        "9,h,33233,Sb=1",
        "9,h,9286,Bl=43,Bv=3765",
        "9,h,0:TIME:1422918460028",
        "9,h,5571,Bl=58,Bs=d,Bh=g,Bp=n,Bt=227,Bv=3803,+r",
        "9,h,1246,+s,+S,Sb=4",
        "9,h,533,Sb=1,+Wr,+W",
        "9,h,605,-W",
        "9,h,2,+a,+W,Wsp=scan,+Eur=2",
        "9,h,351,-a,",
        "9,h,906,-a",
        "9,h,43,+a",
        "9,h,31,-a",
        "9,h,50,+a",
        "9,h,37,-Psc,-a,Pst=in",
        "9,h,788:TIME:1422918470191",
        "9,h,900,+Wl,+Ws,+Pr,Pcn=lte,Pss=2",
        "9,h,1065,-Ws",
        "9,h,1299,-Wl",
        "9,h,1629,+Wl,+Ws",
        "9,h,897,-Wl,-Ws",
        "9,h,161,+Eur=137",
        "9,h,3628,+Wl",
        "9,h,4429,+Ws,+a",
        "9,h,1185,-Ws",
        "9,h,3593,Pss=3",
        "9,h,6966,-a",
        "9,h,2215,-W",
        "9,h,980,+W",
        "9,h,3043,+S",
        "9,h,0,-S",
        "9,h,1184,+Ws",
        "9,h,193,Bl=57,Bv=3531,-s,-Ws",
        "9,h,5530,Wsp=asced",
        "9,h,771,Wsp=4-way",
        "9,h,21,Wss=4,Wsp=group",
        "9,h,130,+Ws,Wsp=compl",
        "9,h,391,-Ws",
        "9,h,2024,+s",
        "9,h,3067,-s,+a",
        "9,h,5377,-Wl",
        "9,h,3138,+Ws,-Pr,Pcn=none",
        "9,h,593,-Ws",
        "9,h,1032,+S",
        "9,h,1181,+Wl",
        "9,h,213,-Wl",
        "9,h,492,-S",
        "9,h,709:SHUTDOWN",
        "9,h,38:START",
        "9,h,0:TIME:1422979129104",
        "9,h,5902,Bl=56,Bs=d,Bh=g,Bp=a,Bt=143,Bv=3921,+r,+BP",
        "9,h,820,+Euf=2",
    ];

    fn run(lines: &[&str]) -> Result<(Vec<String>, bool), TimelineError> {
        fix_timeline(&lines.join("\n"))
    }

    /// GOT:602 `TestFixTimeline`：完整 input/want 逐行相等 + changed=true。
    #[test]
    fn test_fix_timeline() {
        let (output, changed) = run(FIX_TIMELINE_INPUT).expect("fix_timeline");
        assert!(changed, "Timestamps weren't changed.");
        let want: Vec<String> = FIX_TIMELINE_WANT.iter().map(|s| s.to_string()).collect();
        assert_eq!(want, output);
    }

    #[test]
    fn filters_non_history_lines_and_negative_delta() {
        let (output, changed) = run(&[
            "9,h,-500,+W",
            "NEXT: 3",
            "7,h,1:TIME:100",
            "  \t9,h,0:TIME:100  ",
            "9,0,i,uid,10079,com.google.android.youtube",
        ])
        .expect("fix_timeline");
        assert_eq!(vec!["9,h,0:TIME:100".to_string()], output);
        assert!(!changed);
    }

    #[test]
    fn keeps_hsp_and_version_lines_without_anchor() {
        let input = [
            "9,0,i,vers,12,116,LVX72L,LVY29G",
            "9,hsp,0,1000,com.example.app",
            "9,h,5,+s",
        ];
        let (output, changed) = run(&input).expect("fix_timeline");
        assert!(!changed);
        assert_eq!(
            input.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            output
        );
    }

    #[test]
    fn negative_time_is_an_error() {
        let err = run(&["9,h,0:TIME:100", "9,h,200,+s", "9,h,0:TIME:50"]).unwrap_err();
        assert_eq!(TimelineError::NegativeTime, err);
        assert_eq!("negative time calculated", err.to_string());
    }

    #[test]
    fn delta_overflow_matches_parse_int_error() {
        let err = run(&["9,h,99999999999999999999,+s", "9,h,0:TIME:100"]).unwrap_err();
        assert_eq!(
            TimelineError::ParseInt {
                value: "99999999999999999999".to_string()
            },
            err
        );
    }

    #[test]
    fn empty_history_stays_empty() {
        let (output, changed) = fix_timeline("").expect("fix_timeline");
        assert!(output.is_empty());
        assert!(!changed);
    }

    #[test]
    fn reset_line_is_rewritten_by_anchor() {
        // 先行 TIME 为锚（锚 = timeStamp − timeDelta，GO:3271-3286），
        // 更早的 RESET 行按其 :TIME: 段被改写（GO:3255-3263）。
        let (output, changed) = run(&["9,h,100:+s", "9,h,50:RESET:TIME:1000", "9,h,0:TIME:5000"])
            .expect("fix_timeline");
        assert!(changed);
        assert_eq!(
            vec![
                "9,h,100:+s".to_string(),
                "9,h,50:RESET:TIME:5000".to_string(),
                "9,h,0:TIME:5000".to_string(),
            ],
            output
        );
    }

    #[test]
    fn start_and_shutdown_drop_anchor() {
        // GO:3248-3254：遇 START/SHUTDOWN 丢弃当前锚，向更早处重新取锚；
        // 更早段自己的 TIME 成为新锚，故不产生改写。
        let with_reboot = [
            "9,h,0:TIME:1000",
            "9,h,5:+s",
            "9,h,0:SHUTDOWN",
            "9,h,0:START",
            "9,h,10:+s",
            "9,h,0:TIME:9000",
        ];
        let (output, changed) = run(&with_reboot).expect("fix_timeline");
        assert!(!changed);
        assert_eq!(
            with_reboot
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
            output
        );

        // 去掉 SHUTDOWN/START 后同一段被连续累减：9000 − 10 − 5 = 8985。
        let (output, changed) = run(&[
            "9,h,0:TIME:1000",
            "9,h,5:+s",
            "9,h,10:+s",
            "9,h,0:TIME:9000",
        ])
        .expect("fix_timeline");
        assert!(changed);
        assert_eq!(
            vec![
                "9,h,0:TIME:8985".to_string(),
                "9,h,5:+s".to_string(),
                "9,h,10:+s".to_string(),
                "9,h,0:TIME:9000".to_string(),
            ],
            output
        );
    }
}
