//! `charge_logger_a*.csv`：17 列表，本地时间带年份（06 §2.1）。

use crate::clock::{Civil, Zone};
use crate::decoders::numbered_lines;
use crate::decoders::text;
use crate::error::ConvertError;
use crate::input::SourceFile;
use crate::ir::{IrBundle, IrSeries, NotEmitted, SignConvention, SkippedLines, UnitStatus};
use crate::probe::SourceEvidence;

pub const KIND: &str = "csv";

/// 表头逐字匹配；不符即视为不支持的格式版本。
pub const HEADER: [&str; 17] = [
    "date",
    "time",
    "capacity",
    "status",
    "temp",
    "voltage_now",
    "current_now",
    "typec_mode",
    "usb_real_type",
    "bms_chg_full",
    "bms_chg_full_design",
    "bms_resistance",
    "bms_cycle_count",
    "battery_soh",
    "screen_state",
    "thermal_level",
    "pd_verified",
];

/// 缺口阈值（秒）：事件驱动采样，充电时 5–15 s 一行。
const GAP_THRESHOLD_S: u64 = 600;

struct Spec {
    metric: &'static str,
    unit: &'static str,
    scale: i64,
    status: UnitStatus,
    sign: SignConvention,
}

const fn spec(
    metric: &'static str,
    unit: &'static str,
    scale: i64,
    status: UnitStatus,
    sign: SignConvention,
) -> Option<Spec> {
    Some(Spec {
        metric,
        unit,
        scale,
        status,
        sign,
    })
}

const C: UnitStatus = UnitStatus::Confirmed;
const I: UnitStatus = UnitStatus::Inferred;
const NA: SignConvention = SignConvention::NotApplicable;

/// 发射列（列序号 → 规格）；`None` 表示不发射。
const EMIT: [Option<Spec>; 17] = [
    None,
    None,
    spec("capacity", "percent", 1, C, NA),
    None,
    // CSV 的 temp 是整数 °C（05 A.2），×10 进 deci_celsius。
    spec("temp", "deci_celsius", 10, C, NA),
    spec("voltage_now", "mV", 1, C, NA),
    spec("current_now", "mA", 1, C, SignConvention::ChargingNegative),
    None,
    None,
    spec("bms_chg_full", "mAh", 1, C, NA),
    None,
    spec("bms_resistance", "mOhm", 1, I, NA),
    spec("bms_cycle_count", "count", 1, C, NA),
    spec("battery_soh", "percent", 1, C, NA),
    spec("screen_state", "count", 1, C, NA),
    spec("thermal_level", "count", 1, C, NA),
    None,
];

/// 不发射列：（列序号，理由码，说明）。
const SKIP: &[(usize, &str, &str)] = &[
    (
        3,
        "string_value",
        "状态字符串（Charging / Discharging / Full）",
    ),
    (7, "code_table_unknown", "整数码，码表未取证"),
    (8, "string_value", "字符串"),
    (10, "constant", "设计容量，常量"),
    (16, "constant", "常量标志"),
];

fn is_csv_name(name: &str) -> bool {
    name.rsplit('/')
        .next()
        .is_some_and(|b| b.starts_with("charge_logger_a") && b.ends_with(".csv"))
}

pub fn find(bundle: &crate::input::InputBundle) -> Option<&SourceFile> {
    bundle.files.iter().find(|f| is_csv_name(&f.name))
}

pub fn find_all(bundle: &crate::input::InputBundle) -> Vec<&SourceFile> {
    bundle
        .files
        .iter()
        .filter(|f| is_csv_name(&f.name))
        .collect()
}

pub fn check_header(line: &str) -> bool {
    let line = line.strip_prefix('\u{feff}').unwrap_or(line);
    let got: Vec<&str> = line.split(',').map(str::trim).collect();
    got == HEADER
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

fn parse_time(date: &str, time: &str) -> Option<Civil> {
    let d: Vec<&str> = date.split('/').collect();
    let t: Vec<&str> = time.split(':').collect();
    if d.len() != 3 || t.len() != 3 {
        return None;
    }
    Some(Civil::new(
        d[0].parse().ok()?,
        d[1].parse().ok()?,
        d[2].parse().ok()?,
        t[0].parse().ok()?,
        t[1].parse().ok()?,
        t[2].parse().ok()?,
        0,
    ))
}

pub fn decode(file: &SourceFile, zone: &Zone, out: &mut IrBundle) -> Result<(), ConvertError> {
    let text = text(&file.bytes);
    let mut lines = numbered_lines(&text);
    let Some((_, head)) = lines.next() else {
        return Ok(());
    };
    if !check_header(head) {
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: "(file)".into(),
            reason: "header_mismatch",
            detail: "表头与已知 17 列不符（不支持的格式版本）".into(),
            evidence: format!(
                "{}:1 {}",
                file.name,
                head.chars().take(200).collect::<String>()
            ),
        });
        out.warnings
            .push(format!("{}: CSV 表头不匹配，已跳过该文件", file.name));
        return Ok(());
    }
    let mut series: Vec<Option<IrSeries>> = EMIT
        .iter()
        .map(|s| {
            s.as_ref().map(|sp| {
                IrSeries::new(
                    &format!("mca.csv.{}", sp.metric),
                    "hardware:battery",
                    sp.unit,
                    sp.scale,
                    GAP_THRESHOLD_S,
                    KIND,
                    sp.status,
                    sp.sign,
                )
            })
        })
        .collect();
    let mut skipped = SkippedLines::new(&file.name);
    let mut invalid_fields = std::collections::BTreeMap::<usize, usize>::new();
    let mut dst_notes = 0usize;
    for (idx, line) in lines {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        if fields.len() != 17 {
            skipped.add(line_no);
            continue;
        }
        let Some(civil) = parse_time(fields[0], fields[1]) else {
            skipped.add(line_no);
            continue;
        };
        let mut values = [0i64; 17];
        let mut valid = [false; 17];
        for (i, sp) in EMIT.iter().enumerate() {
            if sp.is_some() {
                match fields[i].parse::<i64>() {
                    Ok(v) => {
                        values[i] = v;
                        valid[i] = true;
                    }
                    Err(_) => *invalid_fields.entry(i).or_default() += 1,
                }
            }
        }
        let t = match zone.local_to_utc_us(&civil) {
            Ok((t, note)) => {
                if note.is_some() {
                    dst_notes += 1;
                }
                t
            }
            Err(_) => {
                skipped.add(line_no);
                continue;
            }
        };
        for (i, s) in series.iter_mut().enumerate() {
            if valid[i] {
                if let Some(s) = s {
                    s.push(t, values[i]);
                }
            }
        }
    }
    if skipped.count > 0 {
        out.skipped.push(skipped);
    }
    for (index, count) in invalid_fields {
        out.warnings.push(format!(
            "{}: {} 列 {} 行含非法数值，仅丢弃对应字段采样，其他有效列保留",
            file.name, HEADER[index], count
        ));
    }
    if dst_notes > 0 {
        out.warnings.push(format!(
            "{}: {dst_notes} 行落在夏令时切换处（按 07 §6 规则处理）",
            file.name
        ));
    }
    // 静态「不发射字段」清单每个来源只记一次（同源多文件时后续文件不重复登记）。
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
    let mut decoded: Vec<IrSeries> = series.into_iter().flatten().collect();
    if let Some(current) = decoded
        .iter()
        .find(|s| s.metric_name == "mca.csv.current_now")
    {
        let mut normalized = current.clone();
        normalized.metric_name = bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC.to_string();
        decoded.push(normalized);
    }
    out.merge_series(decoded);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> Zone {
        Zone::parse("Asia/Shanghai").unwrap()
    }

    fn file(bytes: &[u8]) -> SourceFile {
        SourceFile {
            name: "charge_logger_a.csv".into(),
            bytes: bytes.to_vec(),
        }
    }

    #[test]
    fn header_mismatch_is_reported_not_decoded() {
        let mut text = format!("{}\n", HEADER.join(",")).into_bytes();
        text[0] = b'D';
        let f = file(&text);
        assert!(!evidence(&f).header_ok);
        let mut out = IrBundle::new("xiaomi.mca");
        decode(&f, &zone(), &mut out).unwrap();
        assert!(out.series.is_empty());
        assert_eq!(out.not_emitted.len(), 1);
        assert_eq!(out.not_emitted[0].reason, "header_mismatch");
        assert_eq!(out.warnings.len(), 1);
    }

    #[test]
    fn crlf_and_skipped_rows() {
        let body = format!(
            "{}\r\n2026/01/02,09:00:00,50,Charging,25,4100,-500,1,USB,4400,5000,100,7,100,0,0,0\r\nbad,row\r\n2026/13/40,09:00:10,50,Charging,25,4110,-480,1,USB,4400,5000,100,7,100,0,0,0\r\n",
            HEADER.join(",")
        );
        let f = file(body.as_bytes());
        assert!(evidence(&f).header_ok);
        assert_eq!(evidence(&f).rows, 3);
        let mut out = IrBundle::new("xiaomi.mca");
        decode(&f, &zone(), &mut out).unwrap();
        assert_eq!(out.series.len(), 11);
        assert_eq!(out.skipped.len(), 1);
        assert_eq!(
            (out.skipped[0].count, out.skipped[0].first.as_deref()),
            (2, Some("charge_logger_a.csv:3"))
        );
        let temp = out
            .series
            .iter()
            .find(|s| s.metric_name == "mca.csv.temp")
            .unwrap();
        assert_eq!(temp.samples.len(), 1);
        assert_eq!(
            (temp.samples[0].t_us, temp.samples[0].v),
            (1_767_315_600_000_000, 25)
        );
        assert_eq!(temp.unit, "deci_celsius");
        assert_eq!(temp.scale, 10);
        let normalized = out
            .series
            .iter()
            .find(|s| s.metric_name == bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC)
            .unwrap();
        assert_eq!(normalized.samples[0].v, -500);
        assert_eq!(normalized.sign_convention, SignConvention::ChargingNegative);
    }

    #[test]
    fn invalid_numeric_cell_drops_only_that_field() {
        let body = format!(
            "{}\n2026/01/02,09:00:00,50,Charging,25,4100,-500,1,USB,4400,5000,100,7,100,0,0,0\n2026/01/02,09:00:10,51,Charging,26,4110,-480,1,USB,4400,5000,100,7,99,ERROR,0,0\n",
            HEADER.join(",")
        );
        let mut out = IrBundle::new("xiaomi.mca");
        decode(&file(body.as_bytes()), &zone(), &mut out).unwrap();
        assert!(out.skipped.is_empty());
        let capacity = out
            .series
            .iter()
            .find(|s| s.metric_name == "mca.csv.capacity")
            .unwrap();
        assert_eq!(capacity.samples.len(), 2);
        assert_eq!(capacity.samples[1].v, 51);
        let screen = out
            .series
            .iter()
            .find(|s| s.metric_name == "mca.csv.screen_state")
            .unwrap();
        assert_eq!(screen.samples.len(), 1);
        assert!(out
            .warnings
            .iter()
            .any(|w| w.contains("screen_state") && w.contains("1 行")));
    }

    #[test]
    fn utf8_bom_header_accepted_and_matches_plain_decode() {
        let body = format!(
            "{}\r\n2026/01/02,09:00:00,50,Charging,25,4100,-500,1,USB,4400,5000,100,7,100,0,0,0\r\n",
            HEADER.join(",")
        );
        let plain = file(body.as_bytes());
        let mut bom_bytes = b"\xef\xbb\xbf".to_vec();
        bom_bytes.extend_from_slice(body.as_bytes());
        let bom = file(&bom_bytes);

        assert!(!plain.bytes.starts_with(b"\xef\xbb\xbf"));
        assert!(check_header(&format!("\u{feff}{}", HEADER.join(","))));
        assert!(evidence(&plain).header_ok);
        assert!(evidence(&bom).header_ok);

        let mut out_plain = IrBundle::new("xiaomi.mca");
        let mut out_bom = IrBundle::new("xiaomi.mca");
        decode(&plain, &zone(), &mut out_plain).unwrap();
        decode(&bom, &zone(), &mut out_bom).unwrap();
        let rows_of = |b: &IrBundle| -> Vec<(String, Vec<(i64, i64)>)> {
            b.series
                .iter()
                .map(|s| {
                    (
                        s.metric_name.clone(),
                        s.samples.iter().map(|p| (p.t_us, p.v)).collect(),
                    )
                })
                .collect()
        };
        assert_eq!(rows_of(&out_bom), rows_of(&out_plain));
        assert_eq!(out_bom.series.len(), 11);

        let bad_bom = file(format!("\u{feff}bad,{}\n", HEADER.join(",")).as_bytes());
        assert!(!evidence(&bad_bom).header_ok);
    }
}
