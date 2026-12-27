//! 时钟锚定：民用时刻 ↔ UTC 微秒；IANA 时区下的本地时间换算。
//!
//! 所有 series 一律锚到 `wall_clock` / `unix_us`（07 §6）。日历换算复用
//! `bh_domain::time`；偏移解析用 chrono-tz。歧义或不存在的本地时间（夏令时切换）
//! 给出确定处理并返回标注，不猜测、不静默。

use bh_domain::time::{civil_from_days, days_from_civil, wall_time_to_unix_us};
use chrono::{Duration, NaiveDate, Offset, TimeZone};
use chrono_tz::Tz;
use std::str::FromStr;

use crate::error::ConvertError;

/// 一个民用时刻（本地或 UTC），毫秒精度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub milli: u32,
}

impl Civil {
    pub fn new(
        year: i64,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        second: u32,
        milli: u32,
    ) -> Self {
        Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            milli,
        }
    }

    /// 按 UTC 解释 → epoch 微秒。
    pub fn to_unix_us_utc(&self) -> Result<i64, ConvertError> {
        wall_time_to_unix_us(
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            self.milli * 1000,
            0,
        )
        .map_err(|_| ConvertError::undecodable(format!("日期超出可表示范围: {self}")))
    }

    /// 同一时刻加减天数（保持时分秒）。
    pub fn plus_days(&self, n: i64) -> Civil {
        let days = days_from_civil(self.year, self.month, self.day) + n;
        let (year, month, day) = civil_from_days(days);
        Civil {
            year,
            month,
            day,
            hour: self.hour,
            minute: self.minute,
            second: self.second,
            milli: self.milli,
        }
    }

    /// 用于排序/回绕检测的「日内秒」。
    pub fn second_of_day(&self) -> i64 {
        i64::from(self.hour) * 3600 + i64::from(self.minute) * 60 + i64::from(self.second)
    }
}

impl std::fmt::Display for Civil {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}",
            self.year, self.month, self.day, self.hour, self.minute, self.second, self.milli
        )
    }
}

/// epoch 微秒 → UTC 民用时刻。
pub fn civil_from_unix_us(us: i64) -> Civil {
    let (year, month, day, hour, minute, second, micro) = bh_domain::time::unix_us_to_wall_time(us);
    Civil {
        year,
        month,
        day,
        hour,
        minute,
        second,
        milli: micro / 1000,
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ`（秒精度）。
pub fn format_utc_seconds(us: i64) -> String {
    let c = civil_from_unix_us(us);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        c.year, c.month, c.day, c.hour, c.minute, c.second
    )
}

/// 夏令时切换处的标注。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TzNote {
    /// 本地时间出现两次（回拨）：取较早的偏移。
    Ambiguous,
    /// 本地时间不存在（前拨）：解释为间隙之后的时刻。
    Nonexistent,
}

impl TzNote {
    pub fn as_str(&self) -> &'static str {
        match self {
            TzNote::Ambiguous => "ambiguous_local_time",
            TzNote::Nonexistent => "nonexistent_local_time",
        }
    }
}

/// 已解析的 IANA 时区。
#[derive(Debug, Clone)]
pub struct Zone {
    pub name: String,
    tz: Tz,
}

impl Zone {
    pub fn parse(name: &str) -> Result<Zone, ConvertError> {
        let tz = Tz::from_str(name).map_err(|_| {
            ConvertError::usage(format!(
                "未知时区 {name:?}：请使用 IANA 名称，如 Asia/Shanghai"
            ))
        })?;
        Ok(Zone {
            name: name.to_string(),
            tz,
        })
    }

    /// 本地民用时刻 → UTC 微秒；返回可能的夏令时标注。
    pub fn local_to_utc_us(&self, c: &Civil) -> Result<(i64, Option<TzNote>), ConvertError> {
        let ndt =
            NaiveDate::from_ymd_opt(i32::try_from(c.year).unwrap_or(i32::MAX), c.month, c.day)
                .and_then(|d| d.and_hms_milli_opt(c.hour, c.minute, c.second, c.milli))
                .ok_or_else(|| ConvertError::undecodable(format!("无效的本地时间: {c}")))?;
        let conv = |offset: i32| -> Result<i64, ConvertError> {
            wall_time_to_unix_us(
                c.year,
                c.month,
                c.day,
                c.hour,
                c.minute,
                c.second,
                c.milli * 1000,
                offset,
            )
            .map_err(|_| ConvertError::undecodable(format!("日期超出可表示范围: {c}")))
        };
        match self.tz.offset_from_local_datetime(&ndt) {
            chrono::LocalResult::Single(off) => Ok((conv(off.fix().local_minus_utc())?, None)),
            chrono::LocalResult::Ambiguous(earlier, _) => Ok((
                conv(earlier.fix().local_minus_utc())?,
                Some(TzNote::Ambiguous),
            )),
            chrono::LocalResult::None => {
                // 间隙中的本地时间（如春拨时的 02:30）不存在：顺延为间隙之后的同一读数
                // （03:30 新偏移），并把标注交给调用方写进报告。
                let later = ndt + Duration::hours(1);
                let us = self
                    .tz
                    .from_local_datetime(&later)
                    .single()
                    .ok_or_else(|| ConvertError::undecodable(format!("无法定位夏令时间隙: {c}")))?
                    .timestamp_micros();
                Ok((us, Some(TzNote::Nonexistent)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shanghai_local_to_utc() {
        let z = Zone::parse("Asia/Shanghai").unwrap();
        let c = Civil::new(2026, 1, 2, 9, 0, 0, 0);
        assert_eq!(
            z.local_to_utc_us(&c).unwrap(),
            (1_767_315_600_000_000, None)
        );
        let c = Civil::new(2026, 1, 2, 9, 0, 5, 7);
        assert_eq!(
            z.local_to_utc_us(&c).unwrap(),
            (1_767_315_605_007_000, None)
        );
    }

    #[test]
    fn utc_round_trip() {
        let c = Civil::new(2026, 1, 2, 1, 0, 5, 0);
        let us = c.to_unix_us_utc().unwrap();
        assert_eq!(us, 1_767_315_605_000_000);
        assert_eq!(civil_from_unix_us(us), c);
        assert_eq!(format_utc_seconds(us), "2026-01-02T01:00:05Z");
    }

    #[test]
    fn plus_days_crosses_month_and_year() {
        let c = Civil::new(2026, 12, 31, 23, 59, 59, 500);
        let n = c.plus_days(1);
        assert_eq!((n.year, n.month, n.day), (2027, 1, 1));
        assert_eq!((n.hour, n.minute, n.second, n.milli), (23, 59, 59, 500));
        let p = c.plus_days(-1);
        assert_eq!((p.year, p.month, p.day), (2026, 12, 30));
    }

    #[test]
    fn dst_ambiguous_uses_earlier_offset_and_flags() {
        let z = Zone::parse("America/New_York").unwrap();
        // 2026-11-01 01:30 出现两次：EDT(-4) 与 EST(-5)。取较早者 = 05:30Z。
        let (us, note) = z
            .local_to_utc_us(&Civil::new(2026, 11, 1, 1, 30, 0, 0))
            .unwrap();
        assert_eq!(note, Some(TzNote::Ambiguous));
        assert_eq!(format_utc_seconds(us), "2026-11-01T05:30:00Z");
    }

    #[test]
    fn dst_nonexistent_shifts_past_gap_and_flags() {
        let z = Zone::parse("America/New_York").unwrap();
        // 2026-03-08 02:30 不存在：解释为 03:30 EDT = 07:30Z。
        let (us, note) = z
            .local_to_utc_us(&Civil::new(2026, 3, 8, 2, 30, 0, 0))
            .unwrap();
        assert_eq!(note, Some(TzNote::Nonexistent));
        assert_eq!(format_utc_seconds(us), "2026-03-08T07:30:00Z");
    }

    #[test]
    fn invalid_zone_name_is_usage_error() {
        let e = Zone::parse("Mars/Olympus").unwrap_err();
        assert_eq!(e.code, crate::exit_code::USAGE);
        assert!(Zone::parse("UTC").is_ok());
    }
}
