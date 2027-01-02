//! 展示层数值/单位/时间格式化（纯函数·无系统 locale·无本机时区·无当前时间）。
//!
//! 红线：
//! - 所有格式化在 Rust 侧完成（千分位逗号、小数位四舍五入后去尾零、时长、百分比、IANA 时区）；
//!   非有限值（NaN/±Inf）显式 `—`，不输出 `NaN` 或伪造 0（ADR-D7）。
//! - 时间显示只按传入 `report_timezone`（IANA 名）求偏移，缺失使用已识别本机时区；无法识别才回退 UTC 并显式标注
//!   `UTC（默认：未获取报告时区）` / `UTC（时区名未识别回退）`，不冒充本机时区（ADR-D6/诚实口径）。
//! - 不读系统 locale，不依赖 `TZ`/`LC_ALL` 环境变量：同一输入在任何机器/环境下输出逐字节相同。

use chrono::{DateTime, Utc};
use chrono_tz::Tz;

pub fn format_int_grouped(v: i64) -> String {
    let neg = v < 0;
    let digits = (v as i128).unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if neg {
        out.push('-');
    }
    for (i, b) in digits.bytes().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

pub fn format_fixed_trimmed(v: f64, max_dec: usize, min_dec: usize) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    let mut s = format!("{:.*}", max_dec, v);
    if s.starts_with('-') && s[1..].chars().all(|c| c == '0' || c == '.') {
        s.remove(0);
    }
    if max_dec == 0 {
        return s;
    }
    let (int_part, frac_part) = match s.split_once('.') {
        Some(p) => p,
        None => return s,
    };
    let trimmed = frac_part.trim_end_matches('0');
    let keep = trimmed.len().max(min_dec).min(max_dec);
    if keep == 0 {
        int_part.to_string()
    } else {
        format!("{}.{}", int_part, &frac_part[..keep])
    }
}

pub fn format_grouped_dec(v: f64, max_dec: usize, min_dec: usize) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    let s = format_fixed_trimmed(v, max_dec, min_dec);
    let (sign, body) = match s.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", s.as_str()),
    };
    let (int_part, frac_part) = match body.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (body, None),
    };
    let mut grouped = String::new();
    let bytes = int_part.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(*b as char);
    }
    match frac_part {
        Some(f) if !f.is_empty() => format!("{}{}.{}", sign, grouped, f),
        _ => format!("{}{}", sign, grouped),
    }
}

pub fn format_mah(v: f64) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    format!("{} mAh", format_grouped_dec(v, 2, 0))
}

pub fn format_mah_precise(v: f64) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    format!("{} mAh", format_grouped_dec(v, 2, 2))
}

pub fn format_ma(v: f64) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    format!("{} mA", format_grouped_dec(v, 1, 0))
}

pub fn format_percent(v_pct: f64) -> String {
    if !v_pct.is_finite() {
        return "—".to_string();
    }
    format!("{}%", format_grouped_dec(v_pct, 2, 0))
}

pub fn format_ppm(pct_ppm: u64) -> String {
    let v = (pct_ppm as f64) / 10_000.0;
    format!("{}%", format_grouped_dec(v, 2, 0))
}

pub fn format_duration_ms(ms: i64) -> String {
    let neg = ms < 0;
    let abs_ms: i128 = (ms as i128).abs();
    let body = if abs_ms < 1_000 {
        format!("{abs_ms} ms")
    } else if abs_ms < 60_000 {
        let tenths = (abs_ms + 50) / 100;
        if tenths % 10 == 0 {
            format!("{} s", tenths / 10)
        } else {
            format!("{}.{:01} s", tenths / 10, tenths % 10)
        }
    } else if abs_ms < 3_600_000 {
        let total_s = (abs_ms + 500) / 1_000;
        let m = total_s / 60;
        let s = total_s % 60;
        if s == 0 {
            format!("{m}m")
        } else {
            format!("{m}m {s}s")
        }
    } else if abs_ms < 86_400_000 {
        let total_m = (abs_ms + 30_000) / 60_000;
        let h = total_m / 60;
        let m = total_m % 60;
        format!("{h}h {m}m")
    } else {
        let total_m = (abs_ms + 30_000) / 60_000;
        let d = total_m / 1_440;
        let h = (total_m % 1_440) / 60;
        format!("{d}d {h}h")
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

pub fn format_duration_us(us: i64) -> String {
    format_duration_ms(us / 1_000)
}

pub fn format_relative_ms(ms: i64) -> String {
    if ms < 0 {
        format_duration_ms(ms)
    } else {
        format!("+{}", format_duration_ms(ms))
    }
}

pub fn bytes_human(bytes: i64) -> String {
    if bytes < 0 {
        return format!("-{}", bytes_human(-bytes));
    }
    let b = bytes as f64;
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut val = b;
    let mut idx = 0;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{} {}", format_fixed_trimmed(val, 1, 0), UNITS[idx])
    }
}

pub fn unit_zh_name(key: &str) -> &str {
    match key {
        "scrn" | "screen" => "屏幕",
        "cpu" => "CPU",
        "cell" | "mobile_radio" => "蜂窝射频",
        "wifi" => "Wi-Fi",
        "blue" | "bluetooth" => "蓝牙",
        "camera" => "相机",
        "audio" => "音频",
        "video" => "视频",
        "sensors" => "传感器",
        "gnss" | "gps" => "定位 (GNSS)",
        "memory" => "内存",
        "phone" => "通话",
        "ambi" => "环境光/接近",
        "idle" => "底座/空闲",
        "wakelock" => "唤醒锁",
        "flashlight" => "闪光灯",
        "user" => "用户操作",
        "unacc" => "未归因",
        "over" => "超限项",
        "default" => "默认/其他",
        "global" | "Global" => "整机",
        "apps" => "应用侧",
        _ => key,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VendorDisplayValue {
    /// 绘图统一数值（mA / mAh / mV / mΩ / °C / % / 次 / ms）。
    pub value: f64,
    pub number_text: String,
    pub unit_label: String,
    pub text: String,
}

/// 15 项 `VENDOR_UNITS` 统一换算（原始整数单位见 `bh_vendor::VENDOR_UNITS`）。
pub fn convert_vendor_value(unit: &str, raw: i64) -> VendorDisplayValue {
    let (value, number_text, unit_label, text) = match unit {
        "uA" => {
            let v = raw as f64 / 1000.0;
            let n = format_grouped_dec(v, 2, 0);
            (v, n.clone(), "mA".to_string(), format!("{n} mA"))
        }
        "mA" => {
            let v = raw as f64;
            let n = format_grouped_dec(v, 1, 0);
            (v, n.clone(), "mA".to_string(), format!("{n} mA"))
        }
        "mAh" => {
            let v = raw as f64;
            let n = format_grouped_dec(v, 2, 0);
            (v, n.clone(), "mAh".to_string(), format!("{n} mAh"))
        }
        "uAh" => {
            let v = raw as f64 / 1000.0;
            let n = format_grouped_dec(v, 2, 0);
            (v, n.clone(), "mAh".to_string(), format!("{n} mAh"))
        }
        "uV" => {
            let v = raw as f64 / 1000.0;
            let n = format_grouped_dec(v, 2, 0);
            (v, n.clone(), "mV".to_string(), format!("{n} mV"))
        }
        "mV" => {
            let v = raw as f64;
            let n = format_grouped_dec(v, 2, 0);
            (v, n.clone(), "mV".to_string(), format!("{n} mV"))
        }
        "mOhm" => {
            let v = raw as f64;
            let n = format_grouped_dec(v, 1, 0);
            (v, n.clone(), "mΩ".to_string(), format!("{n} mΩ"))
        }
        "deci_celsius" => {
            let v = raw as f64 / 10.0;
            let n = format_grouped_dec(v, 1, 1);
            (v, n.clone(), "°C".to_string(), format!("{n} °C"))
        }
        "percent" => {
            let v = raw as f64;
            let n = format_grouped_dec(v, 2, 0);
            (v, n.clone(), "%".to_string(), format!("{n}%"))
        }
        "deci_percent" => {
            let v = raw as f64 / 10.0;
            let n = format_grouped_dec(v, 2, 1);
            (v, n.clone(), "%".to_string(), format!("{n}%"))
        }
        "centi_percent" => {
            let v = raw as f64 / 100.0;
            let n = format_grouped_dec(v, 2, 0);
            (v, n.clone(), "%".to_string(), format!("{n}%"))
        }
        "count" => {
            let v = raw as f64;
            let n = format_int_grouped(raw);
            (v, n.clone(), "次".to_string(), format!("{n} 次"))
        }
        "us" => {
            let v = raw as f64 / 1000.0;
            let t = format_duration_ms((v + 0.5) as i64);
            (v, t.clone(), String::new(), t)
        }
        "ms" => {
            let v = raw as f64;
            let t = format_duration_ms(raw);
            (v, t.clone(), String::new(), t)
        }
        "s" => {
            let v = raw as f64 * 1000.0;
            let t = format_duration_ms(raw.saturating_mul(1000));
            (v, t.clone(), String::new(), t)
        }
        other => {
            let v = raw as f64;
            let n = format_int_grouped(raw);
            (v, n.clone(), other.to_string(), format!("{n} {other}"))
        }
    };
    VendorDisplayValue {
        value,
        number_text,
        unit_label,
        text,
    }
}

/// 离散状态量（`count` 单位下的枚举含义）→ 中文可读值。
pub fn format_converted_display(unit_label: &str, v: f64) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    match unit_label {
        "%" => format!("{}%", format_grouped_dec(v, 2, 0)),
        "°C" => format!("{} °C", format_grouped_dec(v, 2, 1)),
        "mΩ" => format!("{} mΩ", format_grouped_dec(v, 1, 0)),
        "次" => format!("{} 次", format_grouped_dec(v, 1, 0)),
        "" => format_duration_ms((v + 0.5) as i64),
        other => format!("{} {}", format_grouped_dec(v, 2, 0), other),
    }
}

pub fn vendor_state_text(metric_name: &str, unit: &str, raw: i64) -> Option<String> {
    let m = metric_name.to_ascii_lowercase();
    if unit != "count" {
        return None;
    }
    // 严格匹配状态型 metric：亮度/档位（gpu_level/brightness 等）是数值序列，
    // 不能因 metric 名含 thermal 就误判为“热等级状态”。
    if m == "screen_state" || m.ends_with(".screen_state") || m.ends_with("screen_on") {
        return Some(match raw {
            0 => "灭屏".to_string(),
            1 => "亮屏".to_string(),
            other => format!("状态 {other}"),
        });
    }
    if m.ends_with("thermal_level") || m.ends_with("thermal.level") || m.ends_with("thermal.lvl") {
        return Some(format!("热等级 Lv.{raw}"));
    }
    if m == "plug" || m.ends_with(".plug") || m.ends_with("_plug") || m.ends_with("plug_state")
        || m.ends_with("charge_status")
        || m.ends_with("charging_status")
    {
        return Some(match raw {
            0 => "未插/否".to_string(),
            1 => "插电/是".to_string(),
            other => format!("{other}"),
        });
    }
    None
}

pub fn vendor_metric_zh(metric_name: &str) -> String {
    let m = metric_name.to_ascii_lowercase();
    let known: &[(&str, &str)] = &[
        ("mca.charge_log.rm", "剩余电量 RM（charge_log）"),
        ("mca.charge_log.curr", "电池电流（charge_log）"),
        ("mca.charge_log.volt", "电池电压（charge_log）"),
        ("mca.charge_log.temp", "电池温度（charge_log）"),
        ("mca.charge_log.uisoc", "UI 电量百分比（uisoc）"),
        ("mca.fg.rm", "剩余电量 RM（fg）"),
        ("mca.fg.current", "电池电流（fg）"),
        ("mca.fg.voltage", "电池电压（fg）"),
        ("mca.fg.temp", "电池温度（fg）"),
        ("mca.fg.uSoc", "SOC（fg uSoc）"),
        ("rm", "剩余电量 RM"),
        ("curr", "电池电流"),
        ("volt", "电池电压"),
        ("temp", "电池温度"),
        ("uisoc", "UI 电量"),
        ("capacity", "电量百分比"),
        ("ui_soc", "UI 电量百分比"),
        ("rsoc", "RSOC 相对电量"),
        ("raw_soc", "原始电量 raw_soc"),
        ("mapped_soc", "映射电量 mapped_soc"),
        ("current_now", "瞬时电流 current_now"),
        ("voltage_now", "瞬时电压 voltage_now"),
        ("screen_state", "屏幕状态"),
        ("thermal_level", "热等级"),
        ("fcc", "满充学习容量 FCC"),
        ("qmax", "最大化学容量 Qmax"),
        ("soh", "电池健康度 SOH"),
        ("cycle", "循环次数"),
        ("bms_cycle_count", "循环次数 (BMS)"),
    ];
    for (suffix, label) in known {
        if m == suffix.to_ascii_lowercase() || m.ends_with(&format!(".{suffix}")) {
            return label.to_string();
        }
    }
    metric_name.to_string()
}

#[derive(Clone)]
pub struct TimeFormatter {
    tz: Option<Tz>,
    tz_name: String,
    is_fallback: bool,
}

impl TimeFormatter {
    pub fn new(report_timezone: Option<&str>) -> Self {
        match report_timezone.map(str::trim).filter(|s| !s.is_empty()) {
            Some(name) => match name.parse::<Tz>() {
                Ok(tz) => Self {
                    tz: Some(tz),
                    tz_name: name.to_string(),
                    is_fallback: false,
                },
                Err(_) => Self {
                    tz: None,
                    tz_name: "UTC".to_string(),
                    is_fallback: true,
                },
            },
            None => Self {
                tz: None,
                tz_name: "UTC".to_string(),
                is_fallback: true,
            },
        }
    }

    pub fn tz_name(&self) -> &str {
        &self.tz_name
    }

    pub fn is_utc_fallback(&self) -> bool {
        self.is_fallback
    }

    pub fn tz_note(&self) -> String {
        if self.is_fallback {
            "UTC（默认：未获取报告时区或时区名未识别）".to_string()
        } else {
            format!("IANA {}", self.tz_name)
        }
    }

    pub fn utc_offset_label(&self, ts_us: i64) -> String {
        let dt: DateTime<Utc> =
            DateTime::from_timestamp_micros(ts_us).unwrap_or(DateTime::UNIX_EPOCH);
        use chrono::Offset;
        let offset_secs = match &self.tz {
            Some(tz) => dt.with_timezone(tz).offset().fix().local_minus_utc(),
            None => 0,
        };
        if offset_secs == 0 {
            return "UTC+0".to_string();
        }
        let sign = if offset_secs < 0 { '-' } else { '+' };
        let abs_s = offset_secs.unsigned_abs();
        let h = abs_s / 3600;
        let m = (abs_s % 3600) / 60;
        if m == 0 {
            format!("UTC{sign}{h}")
        } else {
            format!("UTC{sign}{h}:{m:02}")
        }
    }

    fn fmt_with(&self, ts_us: i64, fmt: &str) -> String {
        let dt: DateTime<Utc> = match DateTime::from_timestamp_micros(ts_us) {
            Some(d) => d,
            None => return "—".to_string(),
        };
        match &self.tz {
            Some(tz) => dt.with_timezone(tz).format(fmt).to_string(),
            None => dt.format(fmt).to_string(),
        }
    }

    pub fn format_short(&self, ts_us: i64) -> String {
        self.fmt_with(ts_us, "%m-%d %H:%M")
    }

    pub fn format_hm(&self, ts_us: i64) -> String {
        self.fmt_with(ts_us, "%H:%M")
    }

    pub fn format_full(&self, ts_us: i64) -> String {
        self.fmt_with(ts_us, "%Y-%m-%d %H:%M:%S")
    }

    pub fn format_short_sec(&self, ts_us: i64) -> String {
        self.fmt_with(ts_us, "%m-%d %H:%M:%S")
    }

    pub fn format_range(&self, from_us: i64, to_us: i64) -> String {
        let span = (to_us - from_us).max(0);
        if span < 60_000_000 {
            format!(
                "{} → {}",
                self.format_short_sec(from_us),
                self.format_short_sec(to_us)
            )
        } else if span < 86_400_000_000 {
            format!("{} → {}", self.format_short(from_us), self.format_hm(to_us))
        } else {
            format!(
                "{} → {}",
                self.format_short(from_us),
                self.format_short(to_us)
            )
        }
    }

    pub fn format_axis_tick(&self, ts_us: i64, span_us: i64) -> String {
        if span_us < 86_400_000_000 {
            self.format_hm(ts_us)
        } else {
            self.format_short(ts_us)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_and_trimmed_numbers() {
        assert_eq!(format_int_grouped(7122), "7,122");
        assert_eq!(format_int_grouped(-1234567), "-1,234,567");
        assert_eq!(format_grouped_dec(1747.1836478, 2, 0), "1,747.18");
        assert_eq!(format_grouped_dec(206.0, 2, 0), "206");
        assert_eq!(format_grouped_dec(88.88, 2, 0), "88.88");
        assert_eq!(format_mah(7122.0), "7,122 mAh");
        assert_eq!(format_mah_precise(62.6), "62.60 mAh");
        assert_eq!(format_mah(f64::NAN), "—");
        assert_eq!(format_mah(f64::INFINITY), "—");
        assert_eq!(format_grouped_dec(-0.001, 2, 1), "0.0");
    }

    #[test]
    fn durations_readable() {
        assert_eq!(format_duration_ms(0), "0 ms");
        assert_eq!(format_duration_ms(500), "500 ms");
        assert_eq!(format_duration_ms(12_345), "12.3 s");
        assert_eq!(format_duration_ms(60_000), "1m");
        assert_eq!(format_duration_ms(75_000), "1m 15s");
        assert_eq!(format_duration_ms(3_600_000 + 5 * 60_000), "1h 5m");
        assert_eq!(format_duration_ms(3 * 86_400_000 + 4 * 3_600_000), "3d 4h");
        assert_eq!(format_duration_ms(-120_000), "-2m");
        assert_eq!(format_ppm(450_000), "45%");
        assert_eq!(bytes_human(1_572_864), "1.5 MB");
    }

    #[test]
    fn vendor_units_all_15() {
        let cases = [
            ("uA", -325_000i64, "-325 mA", -325.0),
            ("mA", -450, "-450 mA", -450.0),
            ("mAh", 7122, "7,122 mAh", 7122.0),
            ("uAh", 7_122_000, "7,122 mAh", 7122.0),
            ("uV", 4_305_000, "4,305 mV", 4305.0),
            ("mV", 4305, "4,305 mV", 4305.0),
            ("mOhm", 120, "120 mΩ", 120.0),
            ("deci_celsius", 316, "31.6 °C", 31.6),
            ("percent", 88, "88%", 88.0),
            ("deci_percent", 880, "88.0%", 88.0),
            ("centi_percent", 8888, "88.88%", 88.88),
            ("count", 16, "16 次", 16.0),
            ("us", 2_500_000, "2.5 s", 2500.0),
            ("ms", 12_300, "12.3 s", 12300.0),
            ("s", 90, "1m 30s", 90000.0),
        ];
        for (u, raw, want_text, want_val) in cases {
            let d = convert_vendor_value(u, raw);
            assert_eq!(d.text, want_text, "unit {u}");
            assert!(
                (d.value - want_val).abs() < 1e-6,
                "unit {u} val {}",
                d.value
            );
        }
        assert_eq!(
            vendor_state_text("mca.screen_state", "count", 0).as_deref(),
            Some("灭屏")
        );
        assert_eq!(
            vendor_state_text("mca.screen_state", "count", 1).as_deref(),
            Some("亮屏")
        );
        assert_eq!(
            vendor_state_text("mca.thermal_level", "count", 3).as_deref(),
            Some("热等级 Lv.3")
        );
        assert_eq!(vendor_state_text("fcc", "mAh", 1), None);
    }

    #[test]
    fn timezone_deterministic_and_dst_aware() {
        let tf = TimeFormatter::new(Some("Asia/Shanghai"));
        assert_eq!(tf.tz_name(), "Asia/Shanghai");
        assert!(!tf.is_utc_fallback());
        // 2026-12-25 14:21:46 UTC → 22:21:46 Asia/Shanghai
        let ts_us = 1_798_208_506_000_000i64;
        let utc = TimeFormatter::new(None);
        assert_eq!(utc.format_full(ts_us), "2026-12-25 14:21:46");
        assert_eq!(utc.utc_offset_label(ts_us), "UTC+0");
        assert_eq!(tf.format_full(ts_us), "2026-12-25 22:21:46");
        assert_eq!(tf.utc_offset_label(ts_us), "UTC+8");
        assert_eq!(utc.format_short(ts_us), "12-25 14:21");
        let half = TimeFormatter::new(Some("Asia/Kolkata"));
        assert_eq!(half.utc_offset_label(ts_us), "UTC+5:30");
        // US DST: 2026-07-01 vs 2026-01-01 offset differs.
        let ny = TimeFormatter::new(Some("America/New_York"));
        assert_eq!(ny.utc_offset_label(1_782_345_600_000_000), "UTC-4");
        assert_eq!(ny.utc_offset_label(1_767_225_600_000_000), "UTC-5");
        let fb = TimeFormatter::new(None);
        assert!(fb.is_utc_fallback());
        assert!(fb.tz_note().contains("UTC（默认"));
        let bad = TimeFormatter::new(Some("Not/A_Zone"));
        assert!(bad.is_utc_fallback());
        assert_eq!(bad.format_full(ts_us), "2026-12-25 14:21:46");
    }
}
