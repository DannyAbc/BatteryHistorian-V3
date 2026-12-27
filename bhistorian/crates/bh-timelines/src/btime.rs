//! 时间链（bugreportutils.go:39,315-353、historianutils.go:110-133 + Go stdlib
//! time/format.go:1580-1731、strconv/number.go:112-165 手工复刻）。
//! 时区经 chrono-tz 内嵌 IANA 数据库解析：`time_zone` 验证并返回报告时区名
//! （无 tz 行回退 UTC；非法 IANA 名明确报错），`time_stamp_to_ms_in` 按 location
//! 将墙上时间换算为真实 UTC epoch ms；无 tz 歧义回退以外的 `missing time zone`
//! stdout 杂讯不移植。`time_stamp_to_ms` 保留 UTC 入口。`SecFractionAsMs` 右补零
//! 截前 3 位（不四舍五入）；`ParseDurationWithDays` 只接受 `数字d…Go duration…`
//! 形态，结果纳秒÷1e6 向零截断为 ms。

use std::str::FromStr;
use std::sync::LazyLock;

use chrono::offset::LocalResult;
use chrono::{NaiveDate, NaiveDateTime, Offset, TimeZone};
use chrono_tz::Tz;

use crate::subexp::{subexp_names, Regex};

pub const TIME_LAYOUT: &str = "2006-01-02 15:04:05";

static TIME_ZONE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^\[persist.sys.timezone\]:",
        r"\s+\[(?P<timezone>\S+)\]"
    ))
});

pub fn sec_fraction_as_ms(fr: &str) -> Result<i64, String> {
    let padded = format!("{fr}000");
    let ms: String = padded.chars().take(3).collect();
    parse_int(&ms)
}

pub fn time_stamp_to_ms(timestamp: &str, remainder: &str) -> Result<i64, String> {
    let unix = parse_time_layout(timestamp)?;
    let ms = sec_fraction_as_ms(remainder)?;
    Ok(unix.wrapping_mul(1000).wrapping_add(ms))
}

/// 校验并解析 IANA 时区名（如 `UTC`、`Asia/Shanghai`、`America/Los_Angeles`）。
pub fn parse_tz_location(loc: &str) -> Result<Tz, String> {
    if loc.is_empty() {
        return Err("timezone name is empty".to_string());
    }
    Tz::from_str(loc).map_err(|_| format!("timezone {loc:?} is not a valid IANA timezone"))
}

/// 按 location 解析 `YYYY-MM-DD HH:MM:SS` 墙上时间与小数秒 remainder 到真实 UTC epoch ms。
/// 使用 `tz.offset_from_local_datetime`：`Single` 取该 offset；`Ambiguous`（DST 回拨）
/// 确定选择较早的 UTC instant；`None`（DST 跳过的不存在墙上时间）明确报错。
pub fn time_stamp_to_ms_in(timestamp: &str, remainder: &str, loc: &str) -> Result<i64, String> {
    let tz = parse_tz_location(loc)?;
    let (ndt, leap_second) = parse_naive_datetime(timestamp)?;
    let ms = sec_fraction_as_ms(remainder)?;
    let naive_utc_ms = ndt.and_utc().timestamp_millis() + if leap_second { 1000 } else { 0 };
    match tz.offset_from_local_datetime(&ndt) {
        LocalResult::Single(off) => {
            let base = naive_utc_ms.saturating_sub(i64::from(off.fix().local_minus_utc()) * 1000);
            Ok(base.wrapping_add(ms))
        }
        LocalResult::Ambiguous(a, b) => {
            // 确定性选择：两个候选中取 UTC instant 较早者（DST 回拨第一次出现）。
            let ta = naive_utc_ms.saturating_sub(i64::from(a.fix().local_minus_utc()) * 1000);
            let tb = naive_utc_ms.saturating_sub(i64::from(b.fix().local_minus_utc()) * 1000);
            Ok(ta.min(tb).wrapping_add(ms))
        }
        LocalResult::None => Err(format!(
            "nonexistent local time {timestamp:?} in timezone {loc:?} (DST transition)"
        )),
    }
}

fn parse_naive_datetime(v: &str) -> Result<(NaiveDateTime, bool), String> {
    let err = |msg: &str| format!("parsing time {v:?} as {TIME_LAYOUT:?}: {msg}");
    let chars: Vec<char> = v.chars().collect();
    let mut i = 0usize;
    let num = |i: &mut usize, n: usize, name: &str| -> Result<u32, String> {
        let mut x: u32 = 0;
        for _ in 0..n {
            let c = chars
                .get(*i)
                .copied()
                .ok_or_else(|| err(&format!("cannot parse as {name}")))?;
            if !c.is_ascii_digit() {
                return Err(err(&format!("cannot parse as {name}")));
            }
            x = x * 10 + (c as u32 - '0' as u32);
            *i += 1;
        }
        Ok(x)
    };
    let lit = |i: &mut usize, c: char| -> Result<(), String> {
        if chars.get(*i).copied() == Some(c) {
            *i += 1;
            Ok(())
        } else {
            Err(err(&format!("cannot parse as {c}")))
        }
    };
    let year = num(&mut i, 4, "2006")? as i32;
    lit(&mut i, '-')?;
    let month = num(&mut i, 2, "01")?;
    lit(&mut i, '-')?;
    let day = num(&mut i, 2, "02")?;
    lit(&mut i, ' ')?;
    let hour = num(&mut i, 2, "15")?;
    lit(&mut i, ':')?;
    let min = num(&mut i, 2, "04")?;
    lit(&mut i, ':')?;
    let sec = num(&mut i, 2, "05")?;
    if i != chars.len() {
        return Err(err("extra text"));
    }
    if !(1..=12).contains(&month) {
        return Err(err("month out of range"));
    }
    if !(1..=31).contains(&day) {
        return Err(err("day out of range"));
    }
    if !(0..=23).contains(&hour) {
        return Err(err("hour out of range"));
    }
    if !(0..=59).contains(&min) {
        return Err(err("minute out of range"));
    }
    if !(0..=60).contains(&sec) {
        return Err(err("second out of range"));
    }
    let leap_second = sec == 60;
    NaiveDate::from_ymd_opt(year, month, day)
        .and_then(|d| d.and_hms_opt(hour, min, if leap_second { 59 } else { sec }))
        .map(|dt| (dt, leap_second))
        .ok_or_else(|| err("day out of range"))
}

/// 返回报告时区名（冻结链 `TimeZone`→`loc.String()`）：命中 tz 行须为合法 IANA
/// 时区名（返回报告原名，缺省或无 tz 行回退 `UTC`），非法名称确定性报错。
pub fn time_zone(contents: &str) -> Result<String, String> {
    for line in contents.split('\n') {
        if !line.contains("[persist.sys.timezone]:") {
            continue;
        }
        if let Some(caps) = subexp_names(&TIME_ZONE_RE, line) {
            let name = caps.get("timezone");
            parse_tz_location(name)?;
            return Ok(name.to_string());
        }
    }
    Ok("UTC".to_string())
}

/// `strconv.Atoi`（int 位数随平台，本移植按 i64）。
fn atoi(s: &str) -> Result<i64, String> {
    parse_signed(s).map_err(|e| format!("strconv.Atoi: parsing {s:?}: {e}"))
}

/// `strconv.ParseInt(s, 10, 64)` 语义（sign + 纯数字，NumError 全格式）。
pub(crate) fn parse_int(s: &str) -> Result<i64, String> {
    parse_signed(s).map_err(|e| format!("strconv.ParseInt: parsing {s:?}: {e}"))
}

fn parse_signed(s: &str) -> Result<i64, String> {
    let max_pos: u64 = i64::MAX as u64;
    let (neg, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid syntax".to_string());
    }
    let mut acc: u64 = 0;
    for b in digits.bytes() {
        acc = acc
            .checked_mul(10)
            .and_then(|a| a.checked_add((b - b'0') as u64))
            .ok_or_else(|| "value out of range".to_string())?;
    }
    let limit = if neg { max_pos + 1 } else { max_pos };
    if acc > limit {
        return Err("value out of range".to_string());
    }
    if neg {
        Ok((acc as i64).wrapping_neg())
    } else {
        Ok(acc as i64)
    }
}

fn parse_time_layout(v: &str) -> Result<i64, String> {
    let err = |msg: String| format!("parsing time {v:?} as {TIME_LAYOUT:?}: {msg}");
    let chars: Vec<char> = v.chars().collect();
    let mut i = 0usize;
    let num = |i: &mut usize, n: usize, name: &str| -> Result<i64, String> {
        let mut x: i64 = 0;
        for _ in 0..n {
            let c = chars
                .get(*i)
                .copied()
                .ok_or_else(|| err(format!("cannot parse as {name}")))?;
            if !c.is_ascii_digit() {
                return Err(err(format!("cannot parse as {name}")));
            }
            x = x * 10 + (c as i64 - '0' as i64);
            *i += 1;
        }
        Ok(x)
    };
    let lit = |i: &mut usize, c: char| -> Result<(), String> {
        if chars.get(*i).copied() == Some(c) {
            *i += 1;
            Ok(())
        } else {
            Err(err(format!("cannot parse as {c}")))
        }
    };
    let year = num(&mut i, 4, "2006")?;
    lit(&mut i, '-')?;
    let month = num(&mut i, 2, "01")?;
    lit(&mut i, '-')?;
    let day = num(&mut i, 2, "02")?;
    lit(&mut i, ' ')?;
    let hour = num(&mut i, 2, "15")?;
    lit(&mut i, ':')?;
    let min = num(&mut i, 2, "04")?;
    lit(&mut i, ':')?;
    let sec = num(&mut i, 2, "05")?;
    if i != chars.len() {
        return Err(err(format!(
            "extra text: {:?}",
            chars[i..].iter().collect::<String>()
        )));
    }
    if !(1..=12).contains(&month) {
        return Err(err("month out of range".to_string()));
    }
    if !(1..=31).contains(&day) {
        return Err(err("day out of range".to_string()));
    }
    if !(0..=23).contains(&hour) {
        return Err(err("hour out of range".to_string()));
    }
    if !(0..=59).contains(&min) {
        return Err(err("minute out of range".to_string()));
    }
    if !(0..=60).contains(&sec) {
        return Err(err("second out of range".to_string()));
    }
    Ok(days_from_civil(year, month, day) * 86400 + hour * 3600 + min * 60 + sec)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn parse_duration_with_days(input: &str) -> Result<i64, String> {
    if input.is_empty() {
        return Err("cannot parse duration from empty string".to_string());
    }
    let mut dur: i64 = 0;
    let mut rest = input;
    if let Some(day_idx) = input.find('d') {
        let days = atoi(&input[..day_idx])?;
        dur = dur.wrapping_add(86_400_000_000_000i64.wrapping_mul(days));
        rest = &input[day_idx + 1..];
    }
    if !rest.is_empty() {
        dur = dur.wrapping_add(parse_duration(rest)?);
    }
    Ok(dur / 1_000_000)
}

/// `time.ParseDuration`（time/format.go:1634-1731）：返回纳秒。
pub fn parse_duration(s: &str) -> Result<i64, String> {
    let orig = s;
    let err = |msg: &str| format!("time: {msg} {orig:?}");
    let mut d: u64 = 0;
    let mut neg = false;
    let mut s = s;
    if !s.is_empty() {
        let c = s.as_bytes()[0];
        if c == b'-' || c == b'+' {
            neg = c == b'-';
            s = &s[1..];
        }
    }
    if s == "0" {
        return Ok(0);
    }
    if s.is_empty() {
        return Err(err("invalid duration"));
    }
    while !s.is_empty() {
        let b0 = s.as_bytes()[0];
        if !(b0 == b'.' || b0.is_ascii_digit()) {
            return Err(err("invalid duration"));
        }
        let (v, rem) = leading_int(s).ok_or_else(|| err("invalid duration"))?;
        let pre = rem.len() != s.len();
        s = rem;
        let mut f: u64 = 0;
        let mut scale: f64 = 1.0;
        let mut post = false;
        if s.starts_with('.') {
            s = &s[1..];
            let before = s.len();
            let (ff, ss, rem) = leading_fraction(s);
            f = ff;
            scale = ss;
            post = rem.len() != before;
            s = rem;
        }
        if !pre && !post {
            return Err(err("invalid duration"));
        }
        let mut i = 0;
        let sb = s.as_bytes();
        while i < sb.len() {
            let c = sb[i];
            if c == b'.' || c.is_ascii_digit() {
                break;
            }
            i += 1;
        }
        if i == 0 {
            return Err(err("missing unit in duration"));
        }
        let u = &s[..i];
        s = &s[i..];
        let unit: u64 = match u {
            "ns" => 1,
            "us" | "\u{b5}s" | "\u{3bc}s" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60_000_000_000,
            "h" => 3_600_000_000_000,
            _ => return Err(err(&format!("unknown unit {u:?} in duration"))),
        };
        let mut v = v;
        if v > (1u64 << 63) / unit {
            return Err(err("invalid duration"));
        }
        v *= unit;
        if f > 0 {
            v += (f as f64 * (unit as f64 / scale)) as u64;
            if v > 1u64 << 63 {
                return Err(err("invalid duration"));
            }
        }
        d = d.wrapping_add(v);
        if d > 1u64 << 63 {
            return Err(err("invalid duration"));
        }
    }
    if neg {
        return Ok((d as i64).wrapping_neg());
    }
    if d > (1u64 << 63) - 1 {
        return Err(err("invalid duration"));
    }
    Ok(d as i64)
}

fn leading_int(s: &str) -> Option<(u64, &str)> {
    let mut x: u64 = 0;
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        let c = b[i];
        if !c.is_ascii_digit() {
            break;
        }
        if x > ((1u64 << 63) - 1) / 10 {
            return None;
        }
        x = x * 10 + (c - b'0') as u64;
        if x > 1u64 << 63 {
            return None;
        }
        i += 1;
    }
    Some((x, &s[i..]))
}

fn leading_fraction(s: &str) -> (u64, f64, &str) {
    let mut x: u64 = 0;
    let mut scale: f64 = 1.0;
    let mut overflow = false;
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        let c = b[i];
        if !c.is_ascii_digit() {
            break;
        }
        if overflow {
            i += 1;
            continue;
        }
        if x > ((1u64 << 63) - 1) / 10 {
            overflow = true;
            i += 1;
            continue;
        }
        let y = x * 10 + (c - b'0') as u64;
        if y > 1u64 << 63 {
            overflow = true;
            i += 1;
            continue;
        }
        x = y;
        scale *= 10.0;
        i += 1;
    }
    (x, scale, &s[i..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn btime_sec_fraction_pad_truncate_table() {
        assert_eq!(sec_fraction_as_ms("4").unwrap(), 400);
        assert_eq!(sec_fraction_as_ms("45").unwrap(), 450);
        assert_eq!(sec_fraction_as_ms("408").unwrap(), 408);
        assert_eq!(sec_fraction_as_ms("").unwrap(), 0);
        assert_eq!(sec_fraction_as_ms("123456").unwrap(), 123);
        assert!(sec_fraction_as_ms("12x4").is_err());
    }

    #[test]
    fn btime_time_stamp_utc_layout() {
        assert_eq!(
            time_stamp_to_ms("2015-08-28 01:32:45", "111006517").unwrap(),
            1440725565111
        );
        assert_eq!(
            time_stamp_to_ms("2016-09-27 16:28:54", "").unwrap(),
            1474993734000
        );
        assert!(time_stamp_to_ms("2016-9-27 16:28:54", "").is_err());
        assert!(time_stamp_to_ms("2016-13-27 16:28:54", "").is_err());
        assert!(time_stamp_to_ms("2016-09-27 16:28:54x", "").is_err());
    }

    #[test]
    fn btime_parse_duration_table() {
        assert_eq!(parse_duration("0").unwrap(), 0);
        assert_eq!(parse_duration("300ms").unwrap(), 300_000_000);
        assert_eq!(parse_duration("-1.5h").unwrap(), -5_400_000_000_000);
        assert_eq!(parse_duration("2h45m").unwrap(), 9_900_000_000_000);
        assert_eq!(parse_duration("1s264ms").unwrap(), 1_264_000_000);
        assert!(parse_duration("").is_err());
        assert!(parse_duration("ms").is_err());
        assert!(parse_duration("3d").is_err());
        assert!(parse_duration(".s").is_err());
        assert_eq!(parse_duration(".5s").unwrap(), 500_000_000);
    }

    #[test]
    fn btime_parse_duration_with_days_table() {
        assert_eq!(parse_duration_with_days("0").unwrap(), 0);
        assert_eq!(parse_duration_with_days("379ms").unwrap(), 379);
        assert_eq!(parse_duration_with_days("1s264ms").unwrap(), 1264);
        assert_eq!(parse_duration_with_days("3d").unwrap(), 259_200_000);
        assert_eq!(
            parse_duration_with_days("366d3h19m27s100ms").unwrap(),
            31_634_367_100
        );
        assert_eq!(
            parse_duration_with_days("17060d15h40m33s520ms").unwrap(),
            17060 * 86_400_000 + 15 * 3_600_000 + 40 * 60_000 + 33 * 1000 + 520
        );
        assert!(parse_duration_with_days("").is_err());
        assert!(parse_duration_with_days("d5").is_err());
        assert!(parse_duration_with_days("5d3d").is_err());
    }

    #[test]
    fn btime_time_zone_iana_and_invalid() {
        assert_eq!(time_zone("[persist.sys.timezone]: [UTC]\n").unwrap(), "UTC");
        assert_eq!(
            time_zone("[persist.sys.timezone]: [Asia/Shanghai]\n").unwrap(),
            "Asia/Shanghai"
        );
        assert_eq!(time_zone("no tz line\n").unwrap(), "UTC");
        assert_eq!(
            time_zone("[persist.sys.timezone]: [America/Los_Angeles]\n").unwrap(),
            "America/Los_Angeles"
        );
        assert!(time_zone("[persist.sys.timezone]: [Not/AZone]\n").is_err());
        assert!(time_zone("[persist.sys.timezone]: [Mars/Olympus]\n").is_err());
    }

    #[test]
    fn btime_time_stamp_in_location_and_dst() {
        // Asia/Shanghai 固定 UTC+8：18:46:53.772 墙上时间 -> 10:46:53.772 UTC。
        assert_eq!(
            time_stamp_to_ms_in("2026-12-24 18:46:53", "772", "Asia/Shanghai").unwrap(),
            1_798_109_213_772
        );
        // 与 UTC 入口关系：同一 epoch 用 UTC 墙上时间表示应一致。
        let utc_ms = time_stamp_to_ms_in("2026-12-24 10:46:53", "772", "UTC").unwrap();
        assert_eq!(utc_ms, 1_798_109_213_772);
        // DST 春季跳变（America/Los_Angeles 2026-03-08 02:30 不存在）：明确报错。
        assert!(time_stamp_to_ms_in("2026-03-08 02:30:00", "000", "America/Los_Angeles").is_err());
        // DST 秋季回拨（2026-11-01 01:30 出现两次）：确定选较早 UTC instant（PDT UTC-7）。
        let amb = time_stamp_to_ms_in("2026-11-01 01:30:00", "000", "America/Los_Angeles").unwrap();
        assert_eq!(amb, time_stamp_to_ms("2026-11-01 08:30:00", "000").unwrap());
        assert!(time_stamp_to_ms_in("2026-02-30 10:00:00", "0", "UTC").is_err());
        assert!(time_stamp_to_ms_in("2026-01-01 00:00:00", "0", "Invalid/Zone").is_err());
        assert_eq!(
            time_stamp_to_ms_in("2015-06-30 23:59:60", "000", "UTC").unwrap(),
            time_stamp_to_ms("2015-06-30 23:59:60", "000").unwrap()
        );
    }
}
