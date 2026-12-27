//! suspend 锚点提取与 jiffy 秒→UTC 微秒转换。
//!
//! `scripts/kernel_trace.py:34-140,175-229` 逐行迁移（read_dmesg／main 配对／
//! convert_timestamps）。语义要点：
//! - jiffy 为十进制秒（float），不是毫秒；
//! - UTC 文本去末尾 3 位纳秒后按 `%Y-%m-%d %H:%M:%S.%f` 解析（strptime 宽度语义）；
//! - 仅首个 suspend entry 提供 first_jiffy/first_utc（`:37,56-63`）；
//! - 有效锚点 UTC(enter)=UTC(exit)−(exit_jiffy−enter_jiffy) 秒（`:211-215`）；
//! - `timedelta` 微秒化半值远离零进位（±0.5→±1、±1.5→±2、±2.5→±3）；
//! - 整数溢出、非法日期、非有限浮点均报错，不饱和为 0。

use bh_domain::time::{unix_us_to_wall_time, wall_time_to_unix_us};

use crate::KernelError;

/// 有效锚点：enter jiffy 秒 → enter UTC 微秒（`time_dict`，`:205-216`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SuspendAnchor {
    pub jiffy: f64,
    pub utc_us: i64,
}

/// 校准表（read_dmesg ＋ main 配对结果）。
#[derive(Debug, Clone, PartialEq)]
pub struct TraceCalibration {
    /// `sorted(time_dict)`，按 jiffy 升序；至少 2 项（`:85-86`）。
    pub anchors: Vec<SuspendAnchor>,
    /// 首个 suspend entry 的 jiffy；0.0 沿用原脚本的「无 first」哨兵语义。
    pub first_jiffy: f64,
    /// 首个 suspend entry 的 UTC 微秒。
    pub first_utc_us: i64,
}

/// 转换后的 trace 事件行（带 UTC quoted timestamp 的整行文本）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertedEvent {
    /// trace 源文件 1 起始行号。
    pub line_no: usize,
    /// 与冻结脚本 stdout 逐列 + " " 拼接一致的整行文本。
    pub text: String,
}

/// read_dmesg ＋ main 配对（`:34-68,196-216`）：bugreport → 锚点表。
pub fn calibrate(bugreport: &str, device: &str) -> Result<TraceCalibration, KernelError> {
    let marker = device_marker(device)?;
    let scan = read_dmesg(bugreport, marker)?;
    let (enter, mut exits, mut first_jiffy, first_utc_us) =
        (scan.enter, scan.exits, scan.first_jiffy, scan.first_utc_us);
    // main:200-201：原脚本静默 return（legacy ⑤），Rust 确定性报错。
    if enter.is_empty() || exits.is_empty() {
        return Err(KernelError::NoSuspendData);
    }
    // main:202-203：first_jiffy 晚于首个设备标记时置 0（放弃 first 换算）。
    if first_jiffy > enter[0] {
        first_jiffy = 0.0;
    }
    // main:205-216：exit 按 jiffy 排序，与 enter 顺序配对；exit_jiffy < 当前 enter 跳过。
    exits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    // dict 语义：同一 jiffy 后写覆盖。
    let mut merged: Vec<(f64, i64)> = Vec::new();
    for &(j, u) in &exits {
        match merged.iter_mut().find(|(mj, _)| *mj == j) {
            Some(slot) => slot.1 = u,
            None => merged.push((j, u)),
        }
    }
    let mut pairs: Vec<SuspendAnchor> = Vec::new();
    let mut index = 0usize;
    for (exit_jiffy, exit_utc_us) in merged {
        if index >= enter.len() || exit_jiffy < enter[index] {
            continue;
        }
        let diff = exit_jiffy - enter[index];
        let utc_us = exit_utc_us
            .checked_sub(timedelta_us(diff)?)
            .ok_or_else(|| KernelError::Overflow {
                detail: "anchor utc underflow".to_string(),
            })?;
        let enter_jiffy = enter[index];
        match pairs.iter_mut().find(|a| a.jiffy == enter_jiffy) {
            Some(slot) => slot.utc_us = utc_us,
            None => pairs.push(SuspendAnchor {
                jiffy: enter_jiffy,
                utc_us,
            }),
        }
        index += 1;
    }
    // main:85-86 直接取 keys[0]/keys[1]，不足 2 个有效锚点即 IndexError（legacy ⑤）。
    if pairs.len() < 2 {
        return Err(KernelError::InsufficientAnchors);
    }
    pairs.sort_by(|a, b| {
        a.jiffy
            .partial_cmp(&b.jiffy)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(TraceCalibration {
        anchors: pairs,
        first_jiffy,
        first_utc_us,
    })
}

/// convert_timestamps（`:71-140`）：trace → 带 quoted UTC 的事件行。
pub fn convert_trace(
    trace: &str,
    cal: &TraceCalibration,
) -> Result<Vec<ConvertedEvent>, KernelError> {
    // :85-86 直接取 keys[0]/keys[1]：不足 2 个锚点即 IndexError（legacy ⑤），
    // 此处显式报错，避免索引 panic。
    if cal.anchors.len() < 2 {
        return Err(KernelError::InsufficientAnchors);
    }
    let rows: Vec<Vec<String>> = trace.lines().map(split_trace_row).collect();
    // :78-81：数据起点 = 最后一个 row[3] 含 "buffer" 且 row[4] 含 "started" 的行。
    let mut trace_start = 0usize;
    for (i, row) in rows.iter().enumerate() {
        if row.len() > 4 && row[3].contains("buffer") && row[4].contains("started") {
            trace_start = i;
        }
    }
    // :85-86（锚点不足已在 calibrate 报错）。
    let keys: Vec<f64> = cal.anchors.iter().map(|a| a.jiffy).collect();
    let mut curr_jiffy = keys[0];
    let mut next_jiffy = keys[1];
    let mut index = 1usize;
    let mut out: Vec<ConvertedEvent> = Vec::new();

    for (i, row) in rows.iter().enumerate() {
        // :90-92：起点前的行跳过。
        if i < trace_start {
            continue;
        }
        // :95-96：注释行不转换。空行在原脚本为 row[0] IndexError 崩溃（legacy ⑤类）。
        if row.is_empty() {
            return Err(KernelError::MalformedLine {
                line_no: i + 1,
                detail: "empty trace row".to_string(),
            });
        }
        if row[0].contains('#') {
            continue;
        }
        // :94-102：第 3 列起首个含 ':' 的列是 jiffy 秒。
        let mut row_no = 3usize;
        let mut hit = false;
        while row_no < row.len() {
            if row[row_no].contains(':') {
                hit = true;
                break;
            }
            row_no += 1;
        }
        if !hit {
            if row.len() <= 3 {
                // 原脚本 row[3] IndexError 崩溃 → 确定性报错。
                return Err(KernelError::MalformedLine {
                    line_no: i + 1,
                    detail: "row has no jiffy column".to_string(),
                });
            }
            // 原脚本 for 循环自然结束时 row_no 停在末列（:97-101）。
            row_no = row.len() - 1;
        }
        // :103：去掉末尾冒号（python [:-1] 按字节）后的浮点秒。
        let jiffy_text =
            strip_last_bytes(&row[row_no], 1).ok_or_else(|| KernelError::MalformedLine {
                line_no: i + 1,
                detail: "empty jiffy field".to_string(),
            })?;
        let jiffy = parse_finite_f64(jiffy_text).ok_or_else(|| KernelError::MalformedLine {
            line_no: i + 1,
            detail: format!("bad jiffy {jiffy_text:?}"),
        })?;
        // :105-107：首 anchor 前事件跳过。
        if (cal.first_jiffy != 0.0 && jiffy < cal.first_jiffy)
            || (cal.first_jiffy == 0.0 && jiffy < keys[0])
        {
            continue;
        }
        // :108-113 为被统一转换覆盖的不可达分支（legacy ④）：其赋值不生效，
        // 不赋予新语义；条件仅保留为 else 键推进（:120-122）的否定条件。
        let branch2 = cal.first_jiffy != 0.0 && jiffy < keys[0];
        let branch3 = jiffy > curr_jiffy && jiffy < next_jiffy;
        if !(branch2 || branch3) {
            index += 1;
            curr_jiffy = next_jiffy;
        }
        // :123-126
        if index < keys.len() {
            next_jiffy = keys[index];
        } else {
            next_jiffy = f64::INFINITY;
        }
        // :128-131
        while next_jiffy < jiffy && index < keys.len() {
            curr_jiffy = next_jiffy;
            next_jiffy = keys[index];
            index += 1;
        }
        // :133-137：统一转换（覆盖分支 2/3 的赋值），quoted 时间戳入列。
        let base = cal
            .anchors
            .iter()
            .find(|a| a.jiffy == curr_jiffy)
            .map(|a| a.utc_us)
            .ok_or_else(|| KernelError::MalformedLine {
                line_no: i + 1,
                detail: format!("anchor key {curr_jiffy} missing"),
            })?;
        let diff = jiffy - curr_jiffy;
        let utc_us =
            base.checked_add(timedelta_us(diff)?)
                .ok_or_else(|| KernelError::Overflow {
                    detail: "converted utc overflow".to_string(),
                })?;
        let mut fields = row.clone();
        fields[row_no] = format_quoted_utc(utc_us);
        // :138-140：逐列 + " " 拼接（行尾留一个空格）。
        let mut text = String::new();
        for col in &fields {
            text.push_str(col);
            text.push(' ');
        }
        out.push(ConvertedEvent {
            line_no: i + 1,
            text,
        });
    }
    if out.is_empty() {
        return Err(KernelError::NoConvertedEvents);
    }
    Ok(out)
}

/// 设备标记（`:40-45`）。
fn device_marker(device: &str) -> Result<&'static str, KernelError> {
    match device {
        "flounder" | "flounder_lte" => Ok("tegra124-pinctrl tegra124-pinctrl:"),
        "shamu" | "hammerhead" => Ok("Suspending console"),
        other => Err(KernelError::UnsupportedDevice {
            device: other.to_string(),
        }),
    }
}

/// read_dmesg 结果（enter jiffy 序列、exit (jiffy, utc_us)、首个 suspend entry 锚点）。
struct DmesgScan {
    enter: Vec<f64>,
    exits: Vec<(f64, i64)>,
    first_jiffy: f64,
    first_utc_us: i64,
}

/// read_dmesg（`:34-68`）。
/// 原脚本 float/strptime 失败即未捕获异常崩溃 → Rust 确定性报错（legacy ⑤类）。
fn read_dmesg(bugreport: &str, marker: &str) -> Result<DmesgScan, KernelError> {
    let mut enter: Vec<f64> = Vec::new();
    let mut exits: Vec<(f64, i64)> = Vec::new();
    let mut read_first_suspend_entry = true;
    let mut first_jiffy = 0.0f64;
    let mut first_utc_us = 0i64;

    for (i, line) in bugreport.lines().enumerate() {
        let line_no = i + 1;
        if let Some((bracket, word, utc_text)) = match_pm_suspend(line) {
            if word.contains("exit") {
                // :50-55
                let jiffy =
                    parse_finite_f64(bracket.trim()).ok_or_else(|| KernelError::MalformedLine {
                        line_no,
                        detail: format!("bad exit jiffy {bracket:?}"),
                    })?;
                let chopped = strip_last_bytes(utc_text.trim(), 3).ok_or_else(|| {
                    KernelError::InvalidTime {
                        detail: format!("short exit utc {utc_text:?}"),
                    }
                })?;
                let utc =
                    parse_strptime_utc(Some(chopped)).ok_or_else(|| KernelError::InvalidTime {
                        detail: format!("bad exit utc {utc_text:?}"),
                    })?;
                exits.push((jiffy, utc));
            } else if read_first_suspend_entry && word.contains("entry") {
                // :56-63：另用两个独立 search 正则（贪婪 UTC 组取最后一个 " UTC"）。
                let jiffy = search_bracket_float(line)
                    .and_then(|s| parse_finite_f64(s.trim()))
                    .ok_or_else(|| KernelError::MalformedLine {
                        line_no,
                        detail: "bad first entry jiffy".to_string(),
                    })?;
                let utc_text =
                    search_entry_utc(line).ok_or_else(|| KernelError::MalformedLine {
                        line_no,
                        detail: "first entry utc search failed".to_string(),
                    })?;
                let chopped = strip_last_bytes(utc_text.trim(), 3).ok_or_else(|| {
                    KernelError::InvalidTime {
                        detail: format!("short entry utc {utc_text:?}"),
                    }
                })?;
                let utc =
                    parse_strptime_utc(Some(chopped)).ok_or_else(|| KernelError::InvalidTime {
                        detail: format!("bad entry utc {utc_text:?}"),
                    })?;
                first_jiffy = jiffy;
                first_utc_us = utc;
                read_first_suspend_entry = false;
            }
        } else if line.contains(marker) {
            // :65-67
            let jiffy = search_bracket_float(line)
                .and_then(|s| parse_finite_f64(s.trim()))
                .ok_or_else(|| KernelError::MalformedLine {
                    line_no,
                    detail: "bad marker jiffy".to_string(),
                })?;
            enter.push(jiffy);
        }
    }
    Ok(DmesgScan {
        enter,
        exits,
        first_jiffy,
        first_utc_us,
    })
}

/// 端口 `(.*)\[(.*)\] PM: suspend ([a-z]+) (.*?) UTC`（re.match，贪婪序）。
/// 返回 (括号内 jiffy 文本, transition word, UTC 文本)。
fn match_pm_suspend(line: &str) -> Option<(String, String, String)> {
    const TAIL: &str = "] PM: suspend ";
    // A/B 贪婪 → 从最右的 `] PM: suspend ` 往回试；续段失败回退更早尾。
    let mut tail_at: Option<usize> = None;
    let mut i = 0usize;
    while let Some(p) = line[i..].find(TAIL) {
        tail_at = Some(i + p);
        i += p + TAIL.len();
    }
    while let Some(close) = tail_at {
        if let Some(open) = line[..close].rfind('[') {
            let bracket = line[open + 1..close].to_string();
            let rest = &line[close + TAIL.len()..];
            let word_len = rest.bytes().take_while(|c| c.is_ascii_lowercase()).count();
            if word_len > 0 {
                let word = rest[..word_len].to_string();
                if let Some(after) = rest[word_len..].strip_prefix(' ') {
                    if let Some(utc_end) = after.find(" UTC") {
                        return Some((bracket, word, after[..utc_end].to_string()));
                    }
                }
            }
        }
        tail_at = if close == 0 {
            None
        } else {
            line[..close].rfind(TAIL)
        };
    }
    None
}

/// `re.search(r"\[([ 0-9.]+)\]", line)`：左起第一个括号浮点。
fn search_bracket_float(line: &str) -> Option<String> {
    let b = line.as_bytes();
    for i in 0..b.len() {
        if b[i] != b'[' {
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && (b[j] == b' ' || b[j].is_ascii_digit() || b[j] == b'.') {
            j += 1;
        }
        if j > i + 1 && j < b.len() && b[j] == b']' {
            return Some(line[i + 1..j].to_string());
        }
    }
    None
}

/// `re.search("PM: suspend entry (.*) UTC", line)`：贪婪组 → 最后一个 " UTC"。
fn search_entry_utc(line: &str) -> Option<String> {
    const PREFIX: &str = "PM: suspend entry ";
    let start = line.find(PREFIX)? + PREFIX.len();
    let rest = &line[start..];
    let end = rest.rfind(" UTC")?;
    Some(rest[..end].to_string())
}

/// python `s[:-n]`（py2 按字节）；不足 n 字节返回 None。
fn strip_last_bytes(s: &str, n: usize) -> Option<&str> {
    let b = s.as_bytes();
    if b.len() < n {
        return None;
    }
    std::str::from_utf8(&b[..b.len() - n]).ok()
}

/// float() 等价：去空白、解析 f64、拒绝非有限（非有限报错，不饱和为 0）。
fn parse_finite_f64(s: &str) -> Option<f64> {
    let v: f64 = s.trim().parse().ok()?;
    if v.is_finite() {
        Some(v)
    } else {
        None
    }
}

/// `%Y-%m-%d %H:%M:%S.%f`（Python 2.7 strptime 宽度：月/日/时/分/秒 1..2 位，
/// `%f` 1..6 位右补零；整串必须消费完）。
fn parse_strptime_utc(text: Option<&str>) -> Option<i64> {
    let s = text?;
    let b = s.as_bytes();
    let mut p = 0usize;
    let take_digits = |p: &mut usize, min: usize, max: usize| -> Option<u32> {
        let start = *p;
        while *p < b.len() && b[*p].is_ascii_digit() && *p - start < max {
            *p += 1;
        }
        if *p - start < min {
            return None;
        }
        s[start..*p].parse::<u32>().ok()
    };
    let take_lit = |p: &mut usize, lit: u8| -> Option<()> {
        if *p < b.len() && b[*p] == lit {
            *p += 1;
            Some(())
        } else {
            None
        }
    };
    let year = take_digits(&mut p, 4, 4)?;
    take_lit(&mut p, b'-')?;
    let month = take_digits(&mut p, 1, 2)?;
    take_lit(&mut p, b'-')?;
    let day = take_digits(&mut p, 1, 2)?;
    take_lit(&mut p, b' ')?;
    let hour = take_digits(&mut p, 1, 2)?;
    take_lit(&mut p, b':')?;
    let minute = take_digits(&mut p, 1, 2)?;
    take_lit(&mut p, b':')?;
    let second = take_digits(&mut p, 1, 2)?;
    take_lit(&mut p, b'.')?;
    let frac_start = p;
    let frac_len = {
        let mut n = 0usize;
        while p < b.len() && b[p].is_ascii_digit() && n < 6 {
            p += 1;
            n += 1;
        }
        n
    };
    if frac_len == 0 || p != b.len() {
        return None;
    }
    // %f 右补零：`.5` → 500000µs。
    let mut micro: u32 = s[frac_start..p].parse().ok()?;
    for _ in frac_len..6 {
        micro = micro.checked_mul(10)?;
    }
    wall_time_to_unix_us(year as i64, month, day, hour, minute, second, micro, 0).ok()
}

/// `datetime.timedelta(seconds=int(diff), microseconds=us)` 微秒化：
/// `int(diff)` 向零截断，`us=(diff-int(diff))*1e6` 半值远离零进位
/// （Python 2.7.18 oracle 特征：±0.5→±1、±1.5→±2、±2.5→±3）。
pub(crate) fn timedelta_us(diff: f64) -> Result<i64, KernelError> {
    let int_diff = diff.trunc();
    if !int_diff.is_finite() || int_diff.abs() > 9.0e15 {
        return Err(KernelError::Overflow {
            detail: format!("timedelta seconds {diff} out of range"),
        });
    }
    let us = (diff - int_diff) * 1_000_000.0;
    let us_i = round_half_away_from_zero(us);
    (int_diff as i64)
        .checked_mul(1_000_000)
        .and_then(|s| s.checked_add(us_i))
        .ok_or_else(|| KernelError::Overflow {
            detail: format!("timedelta us overflow for {diff}"),
        })
}

/// 半微秒远离零方向进位（Python 2 `round`/timedelta 特征）。
pub(crate) fn round_half_away_from_zero(x: f64) -> i64 {
    if x >= 0.0 {
        (x + 0.5).floor() as i64
    } else {
        (x - 0.5).ceil() as i64
    }
}

/// `str(datetime)` 语义 ＋ 冻结格式的引号包裹：微秒为 0 时不输出小数段
/// （该文本不会被 `WakeSourceRE` 识别，0 微秒边界不入 golden）。
pub(crate) fn format_quoted_utc(utc_us: i64) -> String {
    let (y, mo, d, h, mi, s, micro) = unix_us_to_wall_time(utc_us);
    if micro == 0 {
        format!("\"{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}\"")
    } else {
        format!("\"{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{micro:06}\"")
    }
}

/// `csv.reader(delimiter=' ', skipinitialspace=True)` 对无引号 ftrace 行的等价切分
/// （空格串折叠；引号字段按 csv 语义剥壳）。ftrace 行不含引号，域内等价。
fn split_trace_row(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix('"') {
            // 引号字段：至闭合引号（"" 为转义）。
            let mut value = String::new();
            let mut r = stripped;
            loop {
                match r.find('"') {
                    Some(q) => {
                        value.push_str(&r[..q]);
                        let after = &r[q + 1..];
                        if let Some(cont) = after.strip_prefix('"') {
                            value.push('"');
                            r = cont;
                        } else {
                            rest = after.trim_start_matches(' ');
                            break;
                        }
                    }
                    None => {
                        // 无闭合引号：按字面吞到行尾。
                        value.push_str(r);
                        rest = "";
                        break;
                    }
                }
            }
            fields.push(value);
        } else {
            let end = rest.find(' ').unwrap_or(rest.len());
            fields.push(rest[..end].to_string());
            rest = rest[end..].trim_start_matches(' ');
        }
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUGREPORT: &str = "\
== dumpstate: 2015-05-28 19:50:27
Build fingerprint: 'google/hammerhead/hammerhead:5.1/LMY47D/123456:user/release-keys'
------ SECTION DUMPSYS (dmesg) ------
[  10.000000] PM: suspend entry 2015-05-28 19:50:00.000000000 UTC
[  10.000000] Suspending console (enabled)
[  12.000000] PM: suspend exit 2015-05-28 19:50:02.000000000 UTC
[  20.000000] PM: suspend entry 2015-05-28 19:50:10.000000000 UTC
[  20.000000] Suspending console (enabled)
[  22.000000] PM: suspend exit 2015-05-28 19:50:12.000000000 UTC
";

    const TRACE: &str = "\
# tracer: nop
# buffer stats: buffer started
# TASK-PID CPU# |||| TIMESTAMP FUNCTION
<idle>-0 [001] d..2 10.100000: wakeup_source_activate: [timerfd] state=0x1
<idle>-0 [001] d..2 10.900000: wakeup_source_deactivate: [timerfd] state=0x2
<idle>-0 [001] d..2 20.100000: wakeup_source_activate: eventpoll state=0x3
<idle>-0 [001] d..2 20.900000: wakeup_source_deactivate: eventpoll state=0x4
";

    fn anchor_us(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> i64 {
        wall_time_to_unix_us(y, mo, d, h, mi, s, 0, 0).unwrap()
    }

    #[test]
    fn kernel_calibrate_two_anchors_from_fixture() {
        let cal = calibrate(BUGREPORT, "hammerhead").unwrap();
        assert_eq!(cal.anchors.len(), 2);
        assert_eq!(cal.anchors[0].jiffy, 10.0);
        assert_eq!(cal.anchors[0].utc_us, anchor_us(2015, 5, 28, 19, 50, 0));
        assert_eq!(cal.anchors[1].jiffy, 20.0);
        assert_eq!(cal.anchors[1].utc_us, anchor_us(2015, 5, 28, 19, 50, 10));
        assert_eq!(cal.first_jiffy, 10.0);
        assert_eq!(cal.first_utc_us, anchor_us(2015, 5, 28, 19, 50, 0));
    }

    #[test]
    fn kernel_calibrate_flounder_marker_matches() {
        let br = BUGREPORT.replace(
            "Suspending console (enabled)",
            "tegra124-pinctrl tegra124-pinctrl: suspend",
        );
        for dev in ["flounder", "flounder_lte"] {
            let cal = calibrate(&br, dev).unwrap();
            assert_eq!(cal.anchors.len(), 2);
        }
    }

    #[test]
    fn kernel_calibrate_unknown_device_errors() {
        let err = calibrate(BUGREPORT, "unknown").unwrap_err();
        assert_eq!(
            err,
            KernelError::UnsupportedDevice {
                device: "unknown".to_string()
            }
        );
    }

    #[test]
    fn kernel_calibrate_missing_enter_or_exit_errors() {
        // 只有 entry+marker、无 exit：原脚本静默 return（legacy ⑤）→ 确定性报错。
        let br = "\
[  10.000000] PM: suspend entry 2015-05-28 19:50:00.000000000 UTC
[  10.000000] Suspending console (enabled)
";
        assert_eq!(
            calibrate(br, "hammerhead").unwrap_err(),
            KernelError::NoSuspendData
        );
    }

    #[test]
    fn kernel_calibrate_single_anchor_errors() {
        let br = "\
[  10.000000] PM: suspend entry 2015-05-28 19:50:00.000000000 UTC
[  10.000000] Suspending console (enabled)
[  12.000000] PM: suspend exit 2015-05-28 19:50:02.000000000 UTC
";
        // keys[0]/keys[1] 取不到第二锚点（kernel_trace.py:85-86 IndexError）→ 确定性报错。
        assert_eq!(
            calibrate(br, "hammerhead").unwrap_err(),
            KernelError::InsufficientAnchors
        );
    }

    #[test]
    fn kernel_calibrate_skips_exit_before_enter() {
        // exit(5.0) < enter[0](10.0) 跳过；与第二个 exit 配对仍只剩 1 锚点。
        let br = "\
[  10.000000] PM: suspend entry 2015-05-28 19:50:00.000000000 UTC
[  10.000000] Suspending console (enabled)
[   5.000000] PM: suspend exit 2015-05-28 19:50:02.000000000 UTC
[  12.000000] PM: suspend exit 2015-05-28 19:50:02.000000000 UTC
";
        assert_eq!(
            calibrate(br, "hammerhead").unwrap_err(),
            KernelError::InsufficientAnchors
        );
    }

    #[test]
    fn kernel_convert_fixture_timestamps() {
        let cal = calibrate(BUGREPORT, "hammerhead").unwrap();
        let events = convert_trace(TRACE, &cal).unwrap();
        assert_eq!(events.len(), 4);
        assert_eq!(
            events[0].text,
            "<idle>-0 [001] d..2 \"2015-05-28 19:50:00.100000\" wakeup_source_activate: [timerfd] state=0x1 "
        );
        assert_eq!(
            events[1].text,
            "<idle>-0 [001] d..2 \"2015-05-28 19:50:00.900000\" wakeup_source_deactivate: [timerfd] state=0x2 "
        );
        assert_eq!(
            events[2].text,
            "<idle>-0 [001] d..2 \"2015-05-28 19:50:10.100000\" wakeup_source_activate: eventpoll state=0x3 "
        );
        assert_eq!(
            events[3].text,
            "<idle>-0 [001] d..2 \"2015-05-28 19:50:10.900000\" wakeup_source_deactivate: eventpoll state=0x4 "
        );
        assert_eq!(events[0].line_no, 4);
    }

    #[test]
    fn kernel_convert_skips_events_before_first_anchor() {
        let cal = calibrate(BUGREPORT, "hammerhead").unwrap();
        let trace = "\
# tracer: nop
# buffer stats: buffer started
# TASK-PID CPU# |||| TIMESTAMP FUNCTION
<idle>-0 [001] d..2 9.000000: wakeup_source_activate: early state=0x1
<idle>-0 [001] d..2 10.100000: wakeup_source_activate: [timerfd] state=0x1
<idle>-0 [001] d..2 10.900000: wakeup_source_deactivate: [timerfd] state=0x2
<idle>-0 [001] d..2 20.100000: wakeup_source_activate: eventpoll state=0x3
<idle>-0 [001] d..2 20.900000: wakeup_source_deactivate: eventpoll state=0x4
";
        let events = convert_trace(trace, &cal).unwrap();
        assert_eq!(events.len(), 4);
        assert!(events.iter().all(|e| !e.text.contains("early")));
    }

    #[test]
    fn kernel_convert_uses_adjacent_anchor_offsets() {
        let cal = calibrate(BUGREPORT, "hammerhead").unwrap();
        let trace = "\
# tracer: nop
# buffer stats: buffer started
# TASK-PID CPU# |||| TIMESTAMP FUNCTION
<idle>-0 [001] d..2 15.500000: wakeup_source_activate: mid state=0x1
";
        let events = convert_trace(trace, &cal).unwrap();
        // curr_jiffy=10.0（分支 3 命中，不推进）：19:50:00 + 5.5s。
        assert_eq!(
            events[0].text,
            "<idle>-0 [001] d..2 \"2015-05-28 19:50:05.500000\" wakeup_source_activate: mid state=0x1 "
        );
    }

    #[test]
    fn kernel_half_microsecond_rounds_away_from_zero() {
        // Python 2.7.18 oracle 特征化向量（含 diff/int/microseconds 组合）。
        assert_eq!(round_half_away_from_zero(0.5), 1);
        assert_eq!(round_half_away_from_zero(1.5), 2);
        assert_eq!(round_half_away_from_zero(2.5), 3);
        assert_eq!(round_half_away_from_zero(-0.5), -1);
        assert_eq!(round_half_away_from_zero(-1.5), -2);
        assert_eq!(round_half_away_from_zero(-2.5), -3);
        assert_eq!(timedelta_us(1.5).unwrap(), 1_500_000);
        assert_eq!(timedelta_us(-0.25).unwrap(), -250_000);
        assert_eq!(timedelta_us(2.0).unwrap(), 2_000_000);
    }

    #[test]
    fn kernel_convert_zero_microsecond_text_has_no_fraction() {
        // 事件恰在锚点 + 整秒：str(datetime) 不输出小数段（0 微秒边界，不入 golden）。
        let cal = calibrate(BUGREPORT, "hammerhead").unwrap();
        let trace = "\
# tracer: nop
# buffer stats: buffer started
# TASK-PID CPU# |||| TIMESTAMP FUNCTION
<idle>-0 [001] d..2 15.000000: wakeup_source_activate: exact state=0x1
";
        let events = convert_trace(trace, &cal).unwrap();
        assert_eq!(
            events[0].text,
            "<idle>-0 [001] d..2 \"2015-05-28 19:50:05\" wakeup_source_activate: exact state=0x1 "
        );
    }

    #[test]
    fn kernel_convert_rejects_nonfinite_jiffy() {
        let cal = calibrate(BUGREPORT, "hammerhead").unwrap();
        let trace = "\
# tracer: nop
# buffer stats: buffer started
# TASK-PID CPU# |||| TIMESTAMP FUNCTION
<idle>-0 [001] d..2 nan: wakeup_source_activate: bad state=0x1
";
        assert!(matches!(
            convert_trace(trace, &cal).unwrap_err(),
            KernelError::MalformedLine { line_no: 4, .. }
        ));
    }

    #[test]
    fn kernel_convert_rejects_overflow() {
        let cal = calibrate(BUGREPORT, "hammerhead").unwrap();
        let trace = "\
# tracer: nop
# buffer stats: buffer started
# TASK-PID CPU# |||| TIMESTAMP FUNCTION
<idle>-0 [001] d..2 1e30: wakeup_source_activate: huge state=0x1
";
        assert!(matches!(
            convert_trace(trace, &cal).unwrap_err(),
            KernelError::Overflow { .. }
        ));
    }

    #[test]
    fn kernel_strptime_rejects_invalid_date() {
        assert!(parse_strptime_utc(Some("2015-13-40 99:99:99.000000")).is_none());
        assert!(parse_strptime_utc(Some("2015-02-29 10:00:00.000000")).is_none());
        assert_eq!(
            parse_strptime_utc(Some("2015-05-28 19:50:00.000000")).unwrap(),
            anchor_us(2015, 5, 28, 19, 50, 0)
        );
    }
}
