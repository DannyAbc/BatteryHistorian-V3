//! 时间与时间段（设计 4.1）。
//!
//! 规则：
//! - 时间值使用有符号整数微秒，必须同时标明时间域；
//! - 墙上时间规范为 UTC 微秒，展示时区单独保存；
//! - `elapsedRealtime`、uptime 和 kernel 时间不得互相替代；
//! - 每次启动、RESET 或无法连续衔接的区间使用不同 segment；
//! - 绝对时间不可确定时保持缺失，不填 0、文件时间或当前时间；
//! - 区间两端必须属于相同时间域和 segment。

/// 时间域。不同时间域的值不得互相替代。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Clock {
    /// 墙上时间，规范存储为 UTC 微秒。
    WallClock,
    /// Android elapsedRealtime（含深度睡眠）。
    ElapsedRealtime,
    /// Android uptime（不含深度睡眠）。
    Uptime,
    /// 内核单调时钟（kernel trace）。
    KernelMonotonic,
}

/// 连续时间 segment。每次启动、RESET 或无法连续衔接的区间使用不同 segment。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SegmentId(pub u32);

/// 时间质量（设计 4.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum TimeQuality {
    /// 直接观测，无推导。
    Exact,
    /// 经时钟锚点换算。
    Anchored,
    /// 估算。
    Estimated,
    /// 无法确定。
    #[default]
    Unresolved,
}

/// 带时间域与 segment 的时间点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimePoint {
    pub clock: Clock,
    /// 微秒。墙上时间为 UTC 微秒。
    pub value_us: i64,
    pub segment_id: SegmentId,
    pub quality: TimeQuality,
}

impl TimePoint {
    pub fn new(clock: Clock, value_us: i64, segment_id: SegmentId, quality: TimeQuality) -> Self {
        Self {
            clock,
            value_us,
            segment_id,
            quality,
        }
    }
}

/// 时间段。两端必须属于相同时间域和 segment，且 start <= end。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeSpan {
    pub start: TimePoint,
    pub end: TimePoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSpanError {
    /// 两端时间域不同。
    ClockMismatch { start: Clock, end: Clock },
    /// 两端 segment 不同。
    SegmentMismatch { start: SegmentId, end: SegmentId },
    /// start > end。
    Reversed { start_us: i64, end_us: i64 },
}

impl core::fmt::Display for TimeSpanError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            TimeSpanError::ClockMismatch { start, end } => {
                write!(f, "time span clock mismatch: {start:?} vs {end:?}")
            }
            TimeSpanError::SegmentMismatch { start, end } => {
                write!(f, "time span segment mismatch: {start:?} vs {end:?}")
            }
            TimeSpanError::Reversed { start_us, end_us } => {
                write!(f, "time span reversed: start {start_us}us > end {end_us}us")
            }
        }
    }
}

impl std::error::Error for TimeSpanError {}

impl TimeSpan {
    pub fn new(start: TimePoint, end: TimePoint) -> Result<Self, TimeSpanError> {
        if start.clock != end.clock {
            return Err(TimeSpanError::ClockMismatch {
                start: start.clock,
                end: end.clock,
            });
        }
        if start.segment_id != end.segment_id {
            return Err(TimeSpanError::SegmentMismatch {
                start: start.segment_id,
                end: end.segment_id,
            });
        }
        if start.value_us > end.value_us {
            return Err(TimeSpanError::Reversed {
                start_us: start.value_us,
                end_us: end.value_us,
            });
        }
        Ok(Self { start, end })
    }

    /// 时长（微秒）。返回 i128 防止 i64 溢出（MAX - MIN 超出 i64 范围）。
    pub fn duration_us(&self) -> i128 {
        self.end.value_us as i128 - self.start.value_us as i128
    }

    /// 检查型时长。结果超出 i64 范围返回 None。
    pub fn checked_duration_us(&self) -> Option<i64> {
        i64::try_from(self.duration_us()).ok()
    }
}

/// 时钟锚点：两个时间域的对应关系、来源和误差（设计 4.1）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockAnchor {
    pub from: TimePoint,
    pub to: TimePoint,
    /// 锚点误差上界（微秒）。未知时为 None（不得默认 0）。
    pub error_bound_us: Option<u64>,
}

impl ClockAnchor {
    pub fn new(from: TimePoint, to: TimePoint, error_bound_us: Option<u64>) -> Self {
        Self {
            from,
            to,
            error_bound_us,
        }
    }
}

// ---------------------------------------------------------------------------
// 墙上时间 <-> UTC 微秒（纯函数，不依赖 OS/时区库；时区解析在 bh-source）
// ---------------------------------------------------------------------------

/// days_from_civil（Howard Hinnant 算法）。year 可为任意年份。
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64; // [0, 11]
    let doy = (153 * mp + 2) / 5 + d as i64 - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146097 + doe - 719468
}

/// days_from_civil 的逆函数。
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallTimeError {
    /// 字段超出合法范围。
    OutOfRange,
}

impl core::fmt::Display for WallTimeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            WallTimeError::OutOfRange => write!(f, "wall time field out of range"),
        }
    }
}

impl std::error::Error for WallTimeError {}

/// 判断闰年（格里高利历）。
fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// 某月实际天数（1-12）。
fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// 墙上时间（民用历法）转 UTC 微秒。
/// `offset_secs` 为该地点相对 UTC 的偏移（东为正）。闰秒不处理（与旧 BH 一致）。
#[allow(clippy::too_many_arguments)] // 历法字段固定，引入结构体反而削弱纯函数性
pub fn wall_time_to_unix_us(
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    micro: u32,
    offset_secs: i32,
) -> Result<i64, WallTimeError> {
    if !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
        || micro > 999_999
    {
        return Err(WallTimeError::OutOfRange);
    }
    let days = days_from_civil(year, month, day);
    let secs = days
        .checked_mul(86400)
        .and_then(|s| s.checked_add(hour as i64 * 3600 + minute as i64 * 60 + second as i64))
        .and_then(|s| s.checked_sub(offset_secs as i64))
        .ok_or(WallTimeError::OutOfRange)?;
    secs.checked_mul(1_000_000)
        .and_then(|us| us.checked_add(micro as i64))
        .ok_or(WallTimeError::OutOfRange)
}

/// UTC 微秒转墙上时间（民用历法，UTC 偏移 0）。
pub fn unix_us_to_wall_time(us: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let mut secs = us.div_euclid(1_000_000);
    let micro = us.rem_euclid(1_000_000) as u32;
    let days = secs.div_euclid(86400);
    secs = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let hour = (secs / 3600) as u32;
    let minute = ((secs % 3600) / 60) as u32;
    let second = (secs % 60) as u32;
    (y, m, d, hour, minute, second, micro)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEG: SegmentId = SegmentId(1);

    #[test]
    fn time_span_requires_same_clock_and_segment() {
        let a = TimePoint::new(Clock::WallClock, 100, SEG, TimeQuality::Exact);
        let b = TimePoint::new(Clock::ElapsedRealtime, 200, SEG, TimeQuality::Exact);
        assert!(matches!(
            TimeSpan::new(a, b),
            Err(TimeSpanError::ClockMismatch { .. })
        ));

        let c = TimePoint::new(Clock::WallClock, 200, SegmentId(2), TimeQuality::Exact);
        assert!(matches!(
            TimeSpan::new(a, c),
            Err(TimeSpanError::SegmentMismatch { .. })
        ));

        let d = TimePoint::new(Clock::WallClock, 50, SEG, TimeQuality::Exact);
        assert!(matches!(
            TimeSpan::new(a, d),
            Err(TimeSpanError::Reversed { .. })
        ));

        let span = TimeSpan::new(
            a,
            TimePoint::new(Clock::WallClock, 250, SEG, TimeQuality::Exact),
        )
        .unwrap();
        assert_eq!(span.duration_us(), 150);
    }

    #[test]
    fn civil_roundtrip_epoch() {
        // 1970-01-01 00:00:00 UTC
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2000-02-29（闰年）
        assert_eq!(civil_from_days(days_from_civil(2000, 2, 29)), (2000, 2, 29));
        // 2015-05-28（旧 BH 测试样本日期）
        let us = wall_time_to_unix_us(2015, 5, 28, 19, 50, 27, 123_456, 0).unwrap();
        assert_eq!(us, 1_432_842_627_123_456);
        assert_eq!(unix_us_to_wall_time(us), (2015, 5, 28, 19, 50, 27, 123_456));
    }

    #[test]
    fn wall_time_applies_offset() {
        // UTC+8 的 2015-05-28 19:50:27 对应 UTC 11:50:27
        let us = wall_time_to_unix_us(2015, 5, 28, 19, 50, 27, 0, 8 * 3600).unwrap();
        assert_eq!(us, 1_432_813_827_000_000);
    }

    #[test]
    fn wall_time_rejects_out_of_range() {
        assert!(wall_time_to_unix_us(2015, 13, 1, 0, 0, 0, 0, 0).is_err());
        assert!(wall_time_to_unix_us(2015, 1, 1, 24, 0, 0, 0, 0).is_err());
        assert!(wall_time_to_unix_us(2015, 1, 1, 0, 0, 0, 1_000_000, 0).is_err());
    }

    #[test]
    fn negative_time_roundtrip() {
        // 1969-12-31 23:59:59.999999 UTC -> -1 us
        let us = wall_time_to_unix_us(1969, 12, 31, 23, 59, 59, 999_999, 0).unwrap();
        assert_eq!(us, -1);
        assert_eq!(
            unix_us_to_wall_time(-1),
            (1969, 12, 31, 23, 59, 59, 999_999)
        );
    }

    // R-05: 日期按月天数+闰年校验

    #[test]
    fn feb_29_leap_year_valid() {
        assert!(wall_time_to_unix_us(2016, 2, 29, 0, 0, 0, 0, 0).is_ok());
        assert!(wall_time_to_unix_us(2000, 2, 29, 0, 0, 0, 0, 0).is_ok()); // 400 年闰
    }

    #[test]
    fn feb_29_non_leap_year_invalid() {
        assert!(wall_time_to_unix_us(2015, 2, 29, 0, 0, 0, 0, 0).is_err());
        assert!(wall_time_to_unix_us(1900, 2, 29, 0, 0, 0, 0, 0).is_err()); // 100 年不闰
    }

    #[test]
    fn feb_30_31_invalid() {
        assert!(wall_time_to_unix_us(2015, 2, 30, 0, 0, 0, 0, 0).is_err());
        assert!(wall_time_to_unix_us(2015, 2, 31, 0, 0, 0, 0, 0).is_err());
    }

    #[test]
    fn apr_31_invalid() {
        assert!(wall_time_to_unix_us(2015, 4, 31, 0, 0, 0, 0, 0).is_err());
        assert!(wall_time_to_unix_us(2015, 6, 31, 0, 0, 0, 0, 0).is_err());
        assert!(wall_time_to_unix_us(2015, 9, 31, 0, 0, 0, 0, 0).is_err());
        assert!(wall_time_to_unix_us(2015, 11, 31, 0, 0, 0, 0, 0).is_err());
    }

    #[test]
    fn month_boundaries_valid() {
        assert!(wall_time_to_unix_us(2015, 1, 31, 0, 0, 0, 0, 0).is_ok());
        assert!(wall_time_to_unix_us(2015, 4, 30, 0, 0, 0, 0, 0).is_ok());
        assert!(wall_time_to_unix_us(2015, 12, 31, 0, 0, 0, 0, 0).is_ok());
    }

    // R-05: TimeSpan 溢出

    #[test]
    fn timespan_overflow_safe() {
        use crate::TimeQuality;
        // i64::MAX - i64::MIN 超出 i64，但 i128 可容纳
        let start = TimePoint {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            value_us: i64::MIN,
            quality: TimeQuality::Exact,
        };
        let end = TimePoint {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            value_us: i64::MAX,
            quality: TimeQuality::Exact,
        };
        let span = TimeSpan::new(start, end).unwrap();
        let dur = span.duration_us();
        assert_eq!(dur, i64::MAX as i128 - i64::MIN as i128);
        assert!(span.checked_duration_us().is_none()); // 溢出
    }

    #[test]
    fn timespan_normal_duration() {
        use crate::TimeQuality;
        let start = TimePoint {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            value_us: 100,
            quality: TimeQuality::Exact,
        };
        let end = TimePoint {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            value_us: 200,
            quality: TimeQuality::Exact,
        };
        let span = TimeSpan::new(start, end).unwrap();
        assert_eq!(span.duration_us(), 100);
        assert_eq!(span.checked_duration_us(), Some(100));
    }
}
