//! `deltaMapping`：时间戳 → 人类可读累计增量（M1-2-c）。
//!
//! 锚点：`parseutils/human_readable.go`：`deltaMapping` HR:24-35、`addMapping` HR:37-51、
//! `formatDelta` HR:53-97。时间戳与增量均为毫秒 `i64`。

use std::collections::HashMap;

/// `deltaMapping`（HR:24-29）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeltaMapping {
    /// 已读增量累加值（Go 的 `int64` 溢出为回绕）。
    pub cumulative_delta: i64,
    /// key 为 Unix 毫秒时间戳，value 为人类可读增量。
    pub time_to_delta: HashMap<String, String>,
}

impl DeltaMapping {
    /// `newDeltaMapping`（HR:31-35）。
    pub fn new() -> Self {
        Self::default()
    }

    /// `addMapping`（HR:37-51）：`timestamp == 0` 只累加不入 map。
    pub fn add_mapping(&mut self, timestamp: i64, delta: i64) -> Result<(), String> {
        self.cumulative_delta = self.cumulative_delta.wrapping_add(delta);
        if timestamp != 0 {
            let formatted = format_delta(self.cumulative_delta)?;
            self.time_to_delta.insert(timestamp.to_string(), formatted);
        }
        Ok(())
    }
}

/// `formatDelta`（HR:53-97）：非负增量的人类可读格式，首单位不补零。
///
/// 形如 `+1d01h33m33s000ms`；0 特例为 `"0"`。
pub fn format_delta(delta: i64) -> Result<String, String> {
    if delta < 0 {
        // Go 侧为 `fmt.Errorf("negative delta %q not allowed", delta)`；
        // `%q` 对整数输出字符字面量，Rust 采用十进制（登记偏差）。
        return Err(format!("negative delta {} not allowed", delta));
    }
    if delta == 0 {
        return Ok("0".to_string());
    }

    let mut rest = delta;
    let ms = rest % 1000;
    rest /= 1000;
    if rest == 0 {
        return Ok(format!("+{}ms", ms));
    }
    let mut result = format!("{:03}ms", ms);

    let s = rest % 60;
    rest /= 60;
    if rest == 0 {
        return Ok(format!("+{}s{}", s, result));
    }
    result = format!("{:02}s{}", s, result);

    let m = rest % 60;
    rest /= 60;
    if rest == 0 {
        return Ok(format!("+{}m{}", m, result));
    }
    result = format!("{:02}m{}", m, result);

    let h = rest % 24;
    rest /= 24;
    if rest == 0 {
        return Ok(format!("+{}h{}", h, result));
    }
    result = format!("{:02}h{}", h, result);

    Ok(format!("+{}d{}", rest, result))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 逐级换算依据 HR:65-96：首单位不补零，后续单位固定宽度，天无上限。
    #[test]
    fn format_delta_units() {
        assert_eq!(format_delta(0), Ok("0".to_string()));
        assert_eq!(format_delta(5), Ok("+5ms".to_string()));
        assert_eq!(format_delta(1000), Ok("+1s000ms".to_string()));
        assert_eq!(format_delta(61_001), Ok("+1m01s001ms".to_string()));
        assert_eq!(format_delta(3_661_001), Ok("+1h01m01s001ms".to_string()));
        assert_eq!(
            format_delta(90_061_001),
            Ok("+1d01h01m01s001ms".to_string())
        );
        // 天不补零、无上限（HR:95-96）。
        assert_eq!(
            format_delta(100 * 86_400_000 + 1),
            Ok("+100d00h00m00s001ms".to_string())
        );
        // 零填充只作用于非首单位（HR:71-79）。
        assert_eq!(format_delta(1_000 + 5), Ok("+1s005ms".to_string()));
    }

    #[test]
    fn format_delta_rejects_negative() {
        assert!(format_delta(-1).is_err());
        assert_eq!(
            format_delta(-5),
            Err("negative delta -5 not allowed".to_string())
        );
    }

    /// HR:37-49：timestamp==0 只累加；否则记录格式化值。
    #[test]
    fn add_mapping_accumulates_and_skips_zero_timestamp() {
        let mut d = DeltaMapping::new();
        d.add_mapping(0, 1000).expect("add");
        assert!(d.time_to_delta.is_empty());
        assert_eq!(d.cumulative_delta, 1000);
        d.add_mapping(1_400_000_000_000, 61_001).expect("add");
        assert_eq!(
            d.time_to_delta.get("1400000000000").map(String::as_str),
            Some("+1m02s001ms")
        );
    }
}
