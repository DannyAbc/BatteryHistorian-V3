//! 小米 `thermal_log.tar` 内 `thermal_log_YYYY_MM_DD.csv`：60 列热/电流历史表。
//!
//! 取证（madrid OS4.0.261215，与板级 thermal.dump 同秒交叉验证）：
//! - `current` mA：与 board COMMON current(uA)/1000 多处逐字相符，充电窗口内
//!   1071 行为负 → 充电为负、放电为正；
//! - `battery`/`charger_therm`/`cpu_therm`/`pa_therm*`/`quiet_therm`/`wifi_therm`
//!   deci°C：×100 与 board 同名 zone m°C 相符（截断 + 事件采样秒内抖动）；
//! - `cur-bl` 原始亮度码、`screen` 0/1（夜间灭屏时段全 0）；
//! - `cpu0/cpu3/cpu6` 为 10 MHz 单位频限（×10000 = kHz，与 board 频点交叉相符），
//!   `ddr_min_freq` kHz：契约单位词表无频率单位，记 `unit_not_registered`；
//! - `dynamic_ttj` m°C（95000/100000 ↔ 95/100 °C 目标结温）。
//! 行时间本地带年份；flag 1/2 为配置切换事件、3 为传感器触发、4 为周期快照、
//! 5 为限频状态行，数值列按「非空即采样」并入同名 series。

use crate::clock::{Civil, Zone};
use crate::decoders::{numbered_lines, text};
use crate::error::ConvertError;
use crate::input::{InputBundle, SourceFile};
use crate::ir::{IrBundle, IrSeries, NotEmitted, SignConvention, SkippedLines, UnitStatus};
use crate::probe::{status_from_sources, FamilyHit, FamilyStatus, SourceEvidence};
use crate::registry::Decoder;

pub const FAMILY: &str = "xiaomi.thermal_csv";
pub const VENDOR_ID: &str = "xiaomi";
pub const KIND: &str = "thermal_csv";

/// 表头逐字匹配；不符即视为不支持的格式版本。
pub const HEADER: [&str; 60] = [
    "date",
    "time",
    "flag",
    "cur-file",
    "idx",
    "path",
    "pkg",
    "policy",
    "name",
    "temp",
    "VIRTUAL-SENSOR-FORMULA",
    "cpu0",
    "cpu3",
    "cpu6",
    "core",
    "gpu",
    "apu",
    "boostlimit",
    "boost-cmd",
    "timeout",
    "charge",
    "current",
    "cur-bl",
    "screen",
    "chg-type",
    "temp_state",
    "wireless_charge",
    "modem_limit",
    "ntn_limit",
    "market_download_limit",
    "poor_modem_limit",
    "modem_level",
    "wifi_limit",
    "thermal_max_brightness",
    "power_level",
    "torch_level",
    "voice_limit",
    "cdsp",
    "cdsp_sw_hmx",
    "dynamic_ttj",
    "revchg_bcl",
    "cloud_game",
    "super_hdr",
    "ddr_min_freq",
    "power_telemetry_enable",
    "sustainable_power",
    "ipa_sensor_state",
    "VIRTUAL-SENSOR-FORMULA-FRONT",
    "VIRTUAL-SENSOR-FORMULA-BACK",
    "VIRTUAL-SENSOR-FORMULA-LEFT",
    "VIRTUAL-SENSOR-FORMULA-RIGHT",
    "VIRTUAL-SENSOR-FORMULA-TOP",
    "battery",
    "charger_therm",
    "cpu_therm",
    "pa_therm1",
    "pa_therm2",
    "quiet_therm",
    "wifi_therm",
    "battery",
];

const GAP_THRESHOLD_S: u64 = 600;

const C: UnitStatus = UnitStatus::Confirmed;
const I: UnitStatus = UnitStatus::Inferred;
const NA: SignConvention = SignConvention::NotApplicable;
const BAT: SignConvention = SignConvention::ChargingNegative;
const BATTERY: &str = "hardware:battery";
const THERMAL: &str = "hardware:thermal";
const DISPLAY: &str = "hardware:display";

struct Spec {
    col: usize,
    metric: &'static str,
    entity: &'static str,
    unit: &'static str,
    status: UnitStatus,
    sign: SignConvention,
    /// m°C → deci_celsius（÷100 四舍五入）。
    div100: bool,
}

const fn spec(
    col: usize,
    metric: &'static str,
    entity: &'static str,
    unit: &'static str,
    status: UnitStatus,
    sign: SignConvention,
    div100: bool,
) -> Spec {
    Spec {
        col,
        metric,
        entity,
        unit,
        status,
        sign,
        div100,
    }
}

const EMIT: &[Spec] = &[
    spec(9, "temp", THERMAL, "deci_celsius", I, NA, false),
    spec(10, "vsf_max", THERMAL, "deci_celsius", I, NA, false),
    spec(15, "gpu_level", THERMAL, "count", I, NA, false),
    spec(21, "current", BATTERY, "mA", C, BAT, false),
    spec(22, "brightness", DISPLAY, "count", I, NA, false),
    spec(23, "screen_state", DISPLAY, "count", C, NA, false),
    spec(37, "cdsp_level", THERMAL, "count", I, NA, false),
    spec(38, "cdsp_sw_hmx_level", THERMAL, "count", I, NA, false),
    spec(39, "dynamic_ttj", THERMAL, "deci_celsius", I, NA, true),
    spec(44, "power_telemetry_enable", THERMAL, "count", I, NA, false),
    spec(46, "ipa_sensor_state", THERMAL, "count", I, NA, false),
    spec(47, "vsf_front", THERMAL, "deci_celsius", I, NA, false),
    spec(48, "vsf_back", THERMAL, "deci_celsius", I, NA, false),
    spec(49, "vsf_left", THERMAL, "deci_celsius", I, NA, false),
    spec(50, "vsf_right", THERMAL, "deci_celsius", I, NA, false),
    spec(51, "vsf_top", THERMAL, "deci_celsius", I, NA, false),
    spec(52, "battery", BATTERY, "deci_celsius", C, NA, false),
    spec(53, "charger_therm", THERMAL, "deci_celsius", C, NA, false),
    spec(54, "cpu_therm", THERMAL, "deci_celsius", C, NA, false),
    spec(55, "pa_therm1", THERMAL, "deci_celsius", C, NA, false),
    spec(56, "pa_therm2", THERMAL, "deci_celsius", C, NA, false),
    spec(57, "quiet_therm", THERMAL, "deci_celsius", C, NA, false),
    spec(58, "wifi_therm", THERMAL, "deci_celsius", C, NA, false),
];

/// 不发射列：（列序号，理由码，说明）。
const SKIP: &[(usize, &str, &str)] = &[
    (2, "code_table_unknown", "行类型码 1/2/3/4/5（配置切换/触发/快照/限频状态），分类码不投影"),
    (3, "string_value", "配置文件名"),
    (4, "identifier", "配置序号"),
    (5, "string_value", "配置路径"),
    (6, "identifier", "触发包名（字符串）"),
    (7, "string_value", "策略名列表"),
    (8, "string_value", "触发传感器名"),
    (11, "unit_not_registered", "频限 10 MHz 单位（×10000=kHz，与板级频点交叉相符）；契约词表无频率单位"),
    (12, "unit_not_registered", "频限 10 MHz 单位；契约词表无频率单位"),
    (13, "unit_not_registered", "频限 10 MHz 单位；契约词表无频率单位"),
    (14, "string_value", "FF 十六进制串"),
    (16, "constant", "本样本恒为 0"),
    (17, "constant", "本样本恒为 0"),
    (18, "string_value", "boost 命令串（253/253/380 * 5 形态）"),
    (19, "unit_unknown", "量级 344..21183，疑似 ms 未取证"),
    (20, "constant", "恒为 22000000（SIC 电流限制，单位未取证）"),
    (24, "constant", "本样本恒为 0"),
    (25, "constant", "本样本恒为 0"),
    (26, "unit_unknown", "wireless_charge 量级 0..1414，单位未取证"),
    (27, "constant", "本样本恒为 0"),
    (28, "constant", "本样本恒为 0"),
    (29, "constant", "本样本恒为 0"),
    (30, "constant", "本样本恒为 0"),
    (31, "constant", "本样本恒为 0"),
    (32, "code_table_unknown", "1000030000 编码值，码表未取证"),
    (33, "constant", "本样本恒为 0"),
    (34, "constant", "恒为 100000000"),
    (35, "constant", "本样本恒为 0"),
    (36, "constant", "本样本恒为 0"),
    (40, "constant", "本样本恒为 0"),
    (41, "constant", "本样本恒为 0"),
    (42, "constant", "本样本恒为 0"),
    (43, "unit_not_registered", "DDR 最小频 kHz；契约词表无频率单位"),
    (45, "constant", "恒为 26814，单位未取证（疑似 mW）"),
    (59, "duplicate_column", "与第 52 列 battery 同值"),
];

pub struct XiaomiThermalCsv;

fn is_thermal_csv_name(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.starts_with("thermal_log_") && base.ends_with(".csv")
}

pub fn find(bundle: &InputBundle) -> Vec<&SourceFile> {
    bundle
        .files
        .iter()
        .filter(|f| is_thermal_csv_name(&f.name))
        .collect()
}

pub fn check_header(line: &str) -> bool {
    let line = line.strip_prefix('\u{feff}').unwrap_or(line);
    let got: Vec<&str> = line.split(',').map(str::trim).collect();
    got == HEADER
}

pub fn evidence(file: &SourceFile) -> SourceEvidence {
    let t = text(&file.bytes);
    let mut lines = numbered_lines(&t);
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
    let d: Vec<&str> = date.split('-').collect();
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

fn mc_to_deci(v: i64) -> i64 {
    if v >= 0 {
        (v + 50) / 100
    } else {
        (v - 50) / 100
    }
}

pub fn decode(file: &SourceFile, zone: &Zone, out: &mut IrBundle) -> Result<(), ConvertError> {
    let t = text(&file.bytes);
    let mut lines = numbered_lines(&t);
    let Some((_, head)) = lines.next() else {
        return Ok(());
    };
    if !check_header(head) {
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: file.name.clone(),
            reason: "header_mismatch",
            detail: "表头与已知 60 列不符（不支持的格式版本）".into(),
            evidence: format!(
                "{}:1 {}",
                file.name,
                head.chars().take(200).collect::<String>()
            ),
        });
        out.warnings
            .push(format!("{}: thermal_log CSV 表头不匹配，已跳过该文件", file.name));
        return Ok(());
    }
    let mut series: Vec<IrSeries> = EMIT
        .iter()
        .map(|sp| {
            IrSeries::new(
                &format!("thermal_csv.{}", sp.metric),
                sp.entity,
                sp.unit,
                1,
                GAP_THRESHOLD_S,
                KIND,
                sp.status,
                sp.sign,
            )
        })
        .collect();
    let mut skipped = SkippedLines::new(&file.name);
    let mut invalid_fields = std::collections::BTreeMap::<usize, usize>::new();
    let mut config_event_rows = 0usize;
    let mut dst_notes = 0usize;
    for (idx, line) in lines {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        if fields.len() != HEADER.len() {
            skipped.add(line_no);
            continue;
        }
        let Some(civil) = parse_time(fields[0], fields[1]) else {
            skipped.add(line_no);
            continue;
        };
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
        if matches!(fields[2], "1" | "2") {
            config_event_rows += 1;
        }
        for (i, sp) in EMIT.iter().enumerate() {
            let cell = fields[sp.col];
            if cell.is_empty() {
                continue;
            }
            match cell.parse::<i64>() {
                Ok(v) => series[i].push(t, if sp.div100 { mc_to_deci(v) } else { v }),
                Err(_) => *invalid_fields.entry(sp.col).or_default() += 1,
            }
        }
    }
    if skipped.count > 0 {
        out.skipped.push(skipped);
    }
    for (col, count) in invalid_fields {
        out.warnings.push(format!(
            "{}: {} 列 {} 行含非法数值，仅丢弃对应字段采样，其他有效列保留",
            file.name, HEADER[col], count
        ));
    }
    if dst_notes > 0 {
        out.warnings.push(format!(
            "{}: {dst_notes} 行落在夏令时切换处（按 07 §6 规则处理）",
            file.name
        ));
    }
    if !out.not_emitted.iter().any(|n| n.source == KIND) {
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
    if config_event_rows > 0 {
        out.warnings.push(format!(
            "{}: {config_event_rows} 行 flag=1/2 配置切换事件（cur-file/pkg），契约无事件形态，未投影",
            file.name
        ));
    }
    out.merge_series(series);
    Ok(())
}

impl Decoder for XiaomiThermalCsv {
    fn family(&self) -> &'static str {
        FAMILY
    }

    fn vendor_id(&self) -> &'static str {
        VENDOR_ID
    }

    fn section_name(&self) -> &'static str {
        crate::input::THERMAL_TAR_MEMBER
    }

    fn probe(&self, bundle: &InputBundle) -> FamilyHit {
        let sources: Vec<SourceEvidence> = find(bundle).into_iter().map(evidence).collect();
        let evidence = sources
            .iter()
            .map(|s| {
                format!(
                    "{}: 60 列表头{}，{} 行",
                    s.name,
                    if s.header_ok { "匹配" } else { "不符" },
                    s.rows
                )
            })
            .collect();
        FamilyHit {
            family: FAMILY,
            status: status_from_sources(&sources),
            evidence,
            sources,
        }
    }

    fn decode(&self, bundle: &InputBundle, zone: Option<&Zone>) -> Result<IrBundle, ConvertError> {
        let hit = self.probe(bundle);
        if hit.status == FamilyStatus::Absent {
            return Err(ConvertError::undecodable(format!(
                "未发现 {FAMILY} 的任何内容签名"
            )));
        }
        let zone = zone.ok_or_else(|| {
            ConvertError::usage(
                "输入含本地时间源（thermal_log CSV），必须用 --timezone 指定 IANA 时区，如 Asia/Shanghai",
            )
        })?;
        let mut out = IrBundle::new(FAMILY);
        for s in hit.sources.iter().filter(|s| !s.header_ok) {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: s.name.clone(),
                reason: "header_mismatch",
                detail: "表头与已知版本不符（不支持的格式版本）".into(),
                evidence: format!("{}:1", s.name),
            });
        }
        for f in find(bundle) {
            if hit
                .sources
                .iter()
                .any(|s| s.name == f.name && s.header_ok)
            {
                decode(f, zone, &mut out)?;
            }
        }
        if out.series.iter().all(|s| s.samples.is_empty()) {
            return Err(ConvertError::undecodable(format!(
                "{FAMILY} 命中，但没有可解码的数据（表头不匹配或无采样）"
            )));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{bundle_from_tar, test_support::tar_end, test_support::tar_member, InputKind};

    fn zone() -> Zone {
        Zone::parse("Asia/Shanghai").unwrap()
    }

    fn row(flag: &str, cells: &[(usize, &str)]) -> String {
        let mut f = vec![""; 60];
        f[0] = "2027-01-02";
        f[1] = "11:20:25";
        f[2] = flag;
        for &(i, v) in cells {
            f[i] = v;
        }
        f.join(",")
    }

    fn body() -> String {
        format!(
            "{}\n{}\n{}\n{}\n",
            HEADER.join(","),
            row("4", &[(21, "608"), (22, "1435"), (23, "1"), (52, "329"), (53, "340"), (59, "329"), (39, "95000"), (11, "374")]),
            row("3", &[(9, "301"), (10, "301"), (21, "530"), (15, "8"), (43, "547000")]),
            row("2", &[(3, "thermal-normal.conf"), (6, "com.miui.home")]),
        )
    }

    fn file() -> SourceFile {
        SourceFile {
            name: "thermal_log_2027_01_02.csv".into(),
            bytes: body().into_bytes(),
        }
    }

    #[test]
    fn header_and_units() {
        let f = file();
        let ev = evidence(&f);
        assert!(ev.header_ok);
        assert_eq!(ev.rows, 3);
        let mut out = IrBundle::new(FAMILY);
        decode(&f, &zone(), &mut out).unwrap();
        let get = |name: &str| out.series.iter().find(|s| s.metric_name == name).unwrap();
        let cur = get("thermal_csv.current");
        assert_eq!(cur.unit, "mA");
        assert_eq!(cur.sign_convention, SignConvention::ChargingNegative);
        assert_eq!(cur.samples.len(), 2);
        assert_eq!(cur.samples[0].v, 608);
        let bat = get("thermal_csv.battery");
        assert_eq!(bat.unit, "deci_celsius");
        assert_eq!(bat.samples[0].v, 329);
        assert_eq!(get("thermal_csv.dynamic_ttj").samples[0].v, 950);
        assert_eq!(get("thermal_csv.screen_state").samples[0].v, 1);
        assert_eq!(get("thermal_csv.temp").samples[0].v, 301);
        // 频限列不投影。
        assert!(out.series.iter().all(|s| !s.metric_name.contains("cpu0")));
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.reason == "unit_not_registered" && n.field == "cpu0"));
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.reason == "duplicate_column" && n.field == "battery"));
        assert!(out.warnings.iter().any(|w| w.contains("配置切换事件")));
    }

    #[test]
    fn multi_file_merge_and_header_mismatch() {
        let mut bytes = tar_member("thermal_log_2027_01_02.csv", b'0', body().as_bytes());
        let second = body().replace("2027-01-02", "2027-01-01");
        bytes.extend(tar_member(
            "thermal_log_2027_01_01.csv",
            b'0',
            second.as_bytes(),
        ));
        bytes.extend(tar_end());
        let bundle = bundle_from_tar(&bytes, InputKind::ThermalLogTar, "thermal_log.tar").unwrap();
        let hit = XiaomiThermalCsv.probe(&bundle);
        assert_eq!(hit.status, FamilyStatus::Matched);
        let ir = XiaomiThermalCsv.decode(&bundle, Some(&zone())).unwrap();
        let cur = ir
            .series
            .iter()
            .find(|s| s.metric_name == "thermal_csv.current")
            .unwrap();
        assert_eq!(cur.samples.len(), 4, "两天文件并入同名 series");
        assert_eq!(
            ir.not_emitted
                .iter()
                .filter(|n| n.reason == "duplicate_column")
                .count(),
            1,
            "静态清单只记一次"
        );

        let mut bad = body().into_bytes();
        bad[0] = b'D';
        let mut bytes = tar_member("thermal_log_2027_01_02.csv", b'0', &bad);
        bytes.extend(tar_end());
        let bundle = bundle_from_tar(&bytes, InputKind::ThermalLogTar, "thermal_log.tar").unwrap();
        assert_eq!(
            XiaomiThermalCsv.probe(&bundle).status,
            FamilyStatus::HeaderMismatch
        );
        assert_eq!(
            XiaomiThermalCsv
                .decode(&bundle, Some(&zone()))
                .err()
                .map(|e| e.code),
            Some(3)
        );
    }

    #[test]
    fn missing_timezone_is_usage_error() {
        let mut bytes = tar_member("thermal_log_2027_01_02.csv", b'0', body().as_bytes());
        bytes.extend(tar_end());
        let bundle = bundle_from_tar(&bytes, InputKind::ThermalLogTar, "thermal_log.tar").unwrap();
        let e = XiaomiThermalCsv.decode(&bundle, None).unwrap_err();
        assert_eq!(e.code, crate::exit_code::USAGE);
    }
}
