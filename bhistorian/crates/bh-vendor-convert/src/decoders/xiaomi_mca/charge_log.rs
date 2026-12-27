//! `charge_log/charge_log_YYMMDD_HHMMSS.log`：40 列定宽表（按空白分词）；行内时间是
//! UTC、无年份；文件名是一次开机的本地时刻，用来定年份并校验首行（05 A.3、06 §2.2）。

use crate::clock::{Civil, Zone};
use crate::decoders::numbered_lines;
use crate::decoders::text;
use crate::error::ConvertError;
use crate::input::{InputBundle, SourceFile};
use crate::ir::{IrBundle, IrSeries, NotEmitted, SignConvention, SkippedLines, UnitStatus};
use crate::probe::SourceEvidence;

pub const KIND: &str = "charge_log";

/// 表头 token 序列逐字匹配；不符即视为不支持的格式版本。
pub const HEADER: [&str; 40] = [
    "time",
    "Online",
    "ChargeType",
    "ChargeEnable",
    "ChargeMode",
    "Vbus",
    "Ibus",
    "BTB_Status",
    "Batt_Auth",
    "W_TL",
    "W_SIC",
    "WL_TL",
    "WL_STL",
    "WL_SIC",
    "ChargeStatus",
    "uiSoc",
    "uiSoh",
    "F_Volt",
    "F_Curr",
    "F_temp",
    "fg_type",
    "Cell",
    "RSoc",
    "Soh",
    "Volt",
    "Curr",
    "RM",
    "FCC",
    "Qmax",
    "Temp",
    "SOA",
    "cp_vusb",
    "cp_vbus",
    "cp_ibus",
    "cp_ibat",
    "cp_vbat",
    "cp_vout",
    "port_temp",
    "port_temp1",
    "shell_temp",
];

/// 缺口阈值（秒）：清醒且充电时 5 s 一行。
const GAP_THRESHOLD_S: u64 = 60;
/// 数据行 token 数：`time` 占两个（`MM-DD` 与 `HH:MM:SS`）。
const ROW_TOKENS: usize = HEADER.len() + 1;
/// 首行相对开机时刻的预期偏移与容差（06 §7 X7）。
const FIRST_ROW_OFFSET_MS: i64 = 5_000;
const FIRST_ROW_TOLERANCE_MS: i64 = 3_000;

const BATTERY: &str = "hardware:battery";
const CHARGER: &str = "hardware:charger";
const C: UnitStatus = UnitStatus::Confirmed;
const I: UnitStatus = UnitStatus::Inferred;
const NA: SignConvention = SignConvention::NotApplicable;
const BAT: SignConvention = SignConvention::ChargingNegative;
const IN: SignConvention = SignConvention::InputPositive;

/// 发射列：字段名用厂商原名的小写。
const EMIT: [(&str, &str, &str, UnitStatus, SignConvention, usize); 16] = [
    ("vbus", CHARGER, "mV", I, NA, 5),
    ("ibus", CHARGER, "mA", I, IN, 6),
    ("uisoc", BATTERY, "percent", C, NA, 15),
    ("volt", BATTERY, "mV", C, NA, 24),
    // 电池电流：与 fg CURRENT / CSV current_now 同号（P109 真机验收：195 对同秒样本 191 对同号，
    // 中位差 8 mA）。R1 文档曾误判为「充电为正」，起因是把开机瞬间的放电行读成了充电行。
    ("curr", BATTERY, "mA", C, BAT, 25),
    ("rm", BATTERY, "mAh", C, NA, 26),
    ("fcc", BATTERY, "mAh", C, NA, 27),
    ("qmax", BATTERY, "mAh", C, NA, 28),
    ("temp", BATTERY, "deci_celsius", C, NA, 29),
    ("rsoc", BATTERY, "percent", C, NA, 22),
    ("soh", BATTERY, "percent", C, NA, 23),
    ("cp_vusb", CHARGER, "mV", I, NA, 31),
    ("cp_vbus", CHARGER, "mV", I, NA, 32),
    ("cp_ibus", CHARGER, "mA", I, IN, 33),
    ("cp_vbat", CHARGER, "mV", I, NA, 35),
    ("cp_vout", CHARGER, "mV", I, NA, 36),
];

/// 不发射列：（列序号，理由码，说明）。
const SKIP: &[(usize, &str, &str)] = &[
    (1, "code_table_unknown", "状态码，码表未取证"),
    (2, "code_table_unknown", "状态码，码表未取证"),
    (3, "code_table_unknown", "位掩码，位定义未取证"),
    (4, "code_table_unknown", "状态码，码表未取证"),
    (7, "code_table_unknown", "状态码，码表未取证"),
    (8, "code_table_unknown", "0/1 标志，语义未确认"),
    (9, "code_table_unknown", "热限等级/限流，语义未确认"),
    (10, "code_table_unknown", "热限等级/限流，语义未确认"),
    (11, "code_table_unknown", "热限等级/限流，语义未确认"),
    (12, "code_table_unknown", "热限等级/限流，语义未确认"),
    (13, "code_table_unknown", "热限等级/限流，语义未确认"),
    (14, "code_table_unknown", "状态码，码表未取证"),
    (16, "code_table_unknown", "语义未确认（样本中恒为 0）"),
    (17, "duplicate_column", "燃料计副本，与 Volt 同值"),
    (18, "duplicate_column", "燃料计副本，与 Curr 同值"),
    (19, "duplicate_column", "燃料计副本，与 Temp 同值"),
    (20, "code_table_unknown", "状态码，码表未取证"),
    (21, "string_value", "电芯厂商字符串"),
    (30, "code_table_unknown", "语义未确认"),
    (
        34,
        "invalid_sensor",
        "恒为 8188（ADC 饱和值 ffff），不是电流",
    ),
    (37, "unit_unknown", "量级约 31508，疑似原始 ADC"),
    (38, "unit_unknown", "量级约 31296，疑似原始 ADC"),
    (39, "unit_unknown", "单位推断为 °C，样本不足"),
];

pub fn find(bundle: &InputBundle) -> Vec<&SourceFile> {
    bundle
        .files_under("charge_log")
        .filter(|f| {
            let b = f.basename();
            b.starts_with("charge_log_") && b.ends_with(".log")
        })
        .collect()
}

pub fn check_header(line: &str) -> bool {
    line.split_whitespace().collect::<Vec<&str>>() == HEADER
}

/// 文件名 → 本地开机时刻（`charge_log_YYMMDD_HHMMSS.log`）。
pub fn boot_time(name: &str) -> Option<Civil> {
    let base = name.rsplit('/').next()?;
    let stem = base.strip_prefix("charge_log_")?.strip_suffix(".log")?;
    let b = stem.as_bytes();
    if b.len() != 13 || b[6] != b'_' || !b.iter().all(|c| c.is_ascii_digit() || *c == b'_') {
        return None;
    }
    let num = |s: &str| s.parse::<u32>().ok();
    Some(Civil::new(
        2000 + i64::from(num(&stem[0..2])?),
        num(&stem[2..4])?,
        num(&stem[4..6])?,
        num(&stem[7..9])?,
        num(&stem[9..11])?,
        num(&stem[11..13])?,
        0,
    ))
}

/// 行时间（UTC，无年份）→ 带年份的 UTC 时刻。年份取文件名；行日期早于开机日期
/// 6 个月以上视为跨年（+1 年）。
pub fn row_time(md: &str, hms: &str, boot: &Civil) -> Option<Civil> {
    let d: Vec<&str> = md.split('-').collect();
    let t: Vec<&str> = hms.split(':').collect();
    if d.len() != 2 || t.len() != 3 {
        return None;
    }
    let month: u32 = d[0].parse().ok()?;
    let day: u32 = d[1].parse().ok()?;
    let mut year = boot.year;
    let boot_month = i32::try_from(boot.month).unwrap_or(i32::MAX);
    let row_month = i32::try_from(month).unwrap_or(i32::MAX);
    if (boot_month - row_month + 12) % 12 > 6 {
        year += 1;
    }
    Some(Civil::new(
        year,
        month,
        day,
        t[0].parse().ok()?,
        t[1].parse().ok()?,
        t[2].parse().ok()?,
        0,
    ))
}

pub fn evidence(file: &SourceFile) -> SourceEvidence {
    let text = text(&file.bytes);
    let mut lines = numbered_lines(&text);
    let header_ok = lines.next().is_some_and(|(_, l)| check_header(l));
    let rows = lines.filter(|(_, l)| !l.trim().is_empty()).count();
    SourceEvidence {
        name: file.name.clone(),
        kind: KIND,
        bytes: file.bytes.len(),
        rows,
        sha256_16: bh_vendor::sha256_hex(&file.bytes)[..16].to_string(),
        header_ok,
    }
}

pub fn decode(
    file: &SourceFile,
    zone: Option<&Zone>,
    out: &mut IrBundle,
) -> Result<(), ConvertError> {
    let text = text(&file.bytes);
    let mut lines = numbered_lines(&text);
    let Some((_, head)) = lines.next() else {
        return Ok(());
    };
    if !check_header(head) {
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: file.name.clone(),
            reason: "header_mismatch",
            detail: "表头 token 序列与已知 40 列不符（不支持的格式版本）".into(),
            evidence: format!(
                "{}:1 {}",
                file.name,
                head.chars().take(200).collect::<String>()
            ),
        });
        out.warnings.push(format!(
            "{}: charge_log 表头不匹配，已跳过该文件",
            file.name
        ));
        return Ok(());
    }
    let Some(boot) = boot_time(&file.name) else {
        out.warnings.push(format!(
            "{}: 文件名无法解析出开机时刻，已跳过该文件",
            file.name
        ));
        return Ok(());
    };
    let mut series: Vec<IrSeries> = EMIT
        .iter()
        .map(|&(metric, entity, unit, status, sign, _)| {
            IrSeries::new(
                &format!("mca.charge_log.{metric}"),
                entity,
                unit,
                1,
                GAP_THRESHOLD_S,
                KIND,
                status,
                sign,
            )
        })
        .collect();
    let mut skipped = SkippedLines::new(&file.name);
    let mut first_t: Option<i64> = None;
    for (idx, line) in lines {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() != ROW_TOKENS {
            skipped.add(line_no);
            continue;
        }
        let Some(civil) = row_time(tokens[0], tokens[1], &boot) else {
            skipped.add(line_no);
            continue;
        };
        let Ok(t) = civil.to_unix_us_utc() else {
            skipped.add(line_no);
            continue;
        };
        let mut values = [0i64; EMIT.len()];
        let mut parsed = true;
        for (i, &(_, _, _, _, _, col)) in EMIT.iter().enumerate() {
            match tokens[col + 1].parse::<i64>() {
                Ok(v) => values[i] = v,
                Err(_) => {
                    parsed = false;
                    break;
                }
            }
        }
        if !parsed {
            skipped.add(line_no);
            continue;
        }
        first_t.get_or_insert(t);
        for (s, v) in series.iter_mut().zip(values) {
            s.push(t, v);
        }
    }
    if skipped.count > 0 {
        out.skipped.push(skipped);
    }
    // 首行校验（06 §7 X7）：首行 = 开机时刻（本地→UTC）+ 5 s。行时间是 UTC、文件名是本地，
    // 所以只有提供时区时才能做。
    if let (Some(first), Some(zone)) = (first_t, zone) {
        if let Ok((boot_utc, _)) = zone.local_to_utc_us(&boot) {
            let delta_ms = (first - boot_utc - FIRST_ROW_OFFSET_MS * 1000) / 1000;
            if delta_ms.abs() > FIRST_ROW_TOLERANCE_MS {
                out.warnings.push(format!(
                    "{}: 首行与文件名开机时刻相差 {delta_ms} ms（预期 {} ms）",
                    file.name, FIRST_ROW_OFFSET_MS
                ));
            }
        }
    }
    // 同源多文件（一次开机一个文件）：同名 metric 拼接采样点，由组装器统一按时排序去重；
    // 静态「不发射字段」清单只记一次。
    if !out.series.iter().any(|s| s.source == KIND) {
        for &(i, reason, detail) in SKIP {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: HEADER[i].into(),
                reason,
                detail: detail.into(),
                evidence: format!("表头第 {} 列", i + 1),
            });
        }
    }
    out.merge_series(series);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_time_from_file_name() {
        let c = boot_time("charge_log/charge_log_261225_151503.log").unwrap();
        assert_eq!(c.to_string(), "2026-12-25T15:15:03.000");
        assert!(boot_time("charge_log/charge_log_x.log").is_none());
        assert!(boot_time("charge_log/charge_log_261225_15150.txt").is_none());
    }

    #[test]
    fn row_year_follows_boot_and_rolls_over_new_year() {
        let boot = boot_time("charge_log_261225_151503.log").unwrap();
        let same = row_time("12-25", "07:15:08", &boot).unwrap();
        assert_eq!(same.to_string(), "2026-12-25T07:15:08.000");
        let nye = boot_time("charge_log_261231_235959.log").unwrap();
        let next = row_time("01-01", "00:00:05", &nye).unwrap();
        assert_eq!(next.to_string(), "2027-01-01T00:00:05.000");
        let feb = boot_time("charge_log_260301_080000.log").unwrap();
        let prev = row_time("02-28", "23:00:00", &feb).unwrap();
        assert_eq!(prev.to_string(), "2026-02-28T23:00:00.000");
        assert!(row_time("13-01", "00:00:00", &boot)
            .unwrap()
            .to_unix_us_utc()
            .is_err());
    }

    #[test]
    fn header_check_is_whitespace_insensitive() {
        assert!(check_header(&HEADER.join(" ")));
        assert!(check_header("time           Online ChargeType ChargeEnable ChargeMode Vbus   Ibus   BTB_Status Batt_Auth W_TL W_SIC   WL_TL WL_STL WL_SIC   ChargeStatus uiSoc uiSoh F_Volt F_Curr  F_temp fg_type Cell      RSoc Soh Volt Curr    RM    FCC   Qmax Temp SOA cp_vusb cp_vbus cp_ibus cp_ibat cp_vbat cp_vout port_temp port_temp1 shell_temp"));
        assert!(!check_header(&HEADER[..39].join(" ")));
    }
}
