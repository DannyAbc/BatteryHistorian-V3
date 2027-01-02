//! `dumpstate_board.txt` 内 `THERMAL DUMP LOG` 段：事件触发式热/电流/亮度时序。
//!
//! 行格式（madrid OS4.0.261215 取证）：
//! - `MM-DD HH:MM:SS[COMMON][current 3105000][brigntness 1314]…[battery 34300]…`
//!   本地时间、无年份；年份由段头 `(/data/vendor/thermal/thermal.dump: YYYY-MM-DD HH:MM:SS)`
//!   锚定（段头时刻 = 末行时刻，真机逐字相符）。电流单位 uA、符号与 charge_log Curr
//!   同秒交叉验证（26 对同秒样本中位差 0，充电同负）；温度 m°C（battery 32900 ↔
//!   dumpsys battery 332 deci°C，抓取时刻相差 0.3 °C）；brightness 为原始亮度码。
//! - `[TAG][COND] {[key value]…}` 监视器行：无自身时间戳，锚定到紧邻的前一条
//!   COMMON 行时刻（事件触发 dump 的成对写法）。仅投影无场景前缀的基础监视器；
//!   CAMERA-/CLASS0-/VIDEO-/IPA-/PER-NORMAL- 前缀变体语义未取证，不投影。
//! - CPU/DDR 频限值为 kHz（与主日志 KERNEL CPUFREQ 频点表同值），契约单位词表
//!   无频率单位，记 `unit_not_registered` 不投影。
//! - `LAST THERMAL DUMP LOG` 为上次开机，记 `out_of_scope` 不投影。

use crate::clock::{Civil, Zone};
use crate::decoders::{numbered_lines, text};
use crate::error::ConvertError;
use crate::input::SourceFile;
use crate::ir::{IrBundle, IrSeries, NotEmitted, SignConvention, SkippedLines, UnitStatus};

pub const KIND: &str = "board_thermal";

/// 缺口阈值（秒）：事件触发采样，灭屏期间可数小时无事件。
const GAP_THRESHOLD_S: u64 = 600;

const SECTION_HEADER: &str = "------ THERMAL DUMP LOG (";
const LAST_SECTION_HEADER: &str = "------ LAST THERMAL DUMP LOG (";

const C: UnitStatus = UnitStatus::Confirmed;
const I: UnitStatus = UnitStatus::Inferred;
const NA: SignConvention = SignConvention::NotApplicable;
const BAT: SignConvention = SignConvention::ChargingNegative;

/// COMMON 温度列（m°C → deci_celsius）；battery 归 hardware:battery，其余热区。
const TEMP_ZONES: &[&str] = &[
    "pa_therm1",
    "pa_therm2",
    "quiet_therm",
    "conn_therm",
    "conn_therm2",
    "wireless_therm",
    "flash_therm",
    "charger_therm",
    "wifi_therm",
    "battery",
    "cpu_therm",
    "display_therm",
];

/// 样本中恒为 0 的温度列：全 0 时记 constant，否则照常投影。
const ZERO_TEMP_KEYS: &[&str] = &[
    "charger_temp",
    "board_sensor_temp_comp",
    "cpu_nolimit_temp",
];

/// 场景前缀（语义未取证的监视器变体）。
const SCENARIO_PREFIXES: &[&str] = &["CAMERA-", "CLASS0-", "VIDEO-", "IPA-", "PER-NORMAL-"];

/// 段头时刻：`------ THERMAL DUMP LOG (<path>: YYYY-MM-DD HH:MM:SS) ------`。
pub fn header_ts(file: &SourceFile) -> Option<Civil> {
    let t = text(&file.bytes);
    for (_, line) in numbered_lines(&t) {
        if let Some(rest) = line.strip_prefix(SECTION_HEADER) {
            let inner = rest.strip_suffix(") ------")?;
            let (_, ts) = inner.rsplit_once(": ")?;
            return parse_full_ts(ts);
        }
    }
    None
}

/// `YYYY-MM-DD HH:MM:SS` → Civil。
pub fn parse_full_ts(ts: &str) -> Option<Civil> {
    let (date, hms) = ts.split_once(' ')?;
    let d: Vec<&str> = date.split('-').collect();
    let t: Vec<&str> = hms.split(':').collect();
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

/// `[key value]` 对序列。
fn bracket_pairs(s: &str) -> Vec<(&str, i64)> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find('[') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find(']') else { break };
        let pair = &rest[..end];
        rest = &rest[end + 1..];
        if let Some((k, v)) = pair.split_once(' ') {
            if let Ok(v) = v.trim().parse::<i64>() {
                out.push((k, v));
            }
        }
    }
    out
}

/// m°C → deci_celsius（四舍五入，0.1 °C 精度）。
fn mc_to_deci(v: i64) -> i64 {
    if v >= 0 {
        (v + 50) / 100
    } else {
        (v - 50) / 100
    }
}

/// COMMON 行：`MM-DD HH:MM:SS[COMMON]…` →（月, 日, 时, 分, 秒, 键值对）。
fn split_common(line: &str) -> Option<(u32, u32, u32, u32, u32, Vec<(&str, i64)>)> {
    let b = line.as_bytes();
    if b.len() < 14 || b[2] != b'-' || b[5] != b' ' || b[8] != b':' || b[11] != b':' {
        return None;
    }
    let rest = line.get(14..)?;
    if !rest.starts_with("[COMMON]") {
        return None;
    }
    let num = |s: &str| s.parse::<u32>().ok();
    Some((
        num(line.get(0..2)?)?,
        num(line.get(3..5)?)?,
        num(line.get(6..8)?)?,
        num(line.get(9..11)?)?,
        num(line.get(12..14)?)?,
        bracket_pairs(rest.get(8..)?),
    ))
}

/// 监视器行：`[TAG][COND] {[key value]…}`。
fn split_monitor(line: &str) -> Option<(&str, &str, Vec<(&str, i64)>)> {
    let rest = line.strip_prefix('[')?;
    let end = rest.find(']')?;
    let tag = &rest[..end];
    let rest = rest.get(end + 1..)?.strip_prefix('[')?;
    let end = rest.find(']')?;
    let cond = &rest[..end];
    let rest = rest.get(end + 1..)?.trim_start();
    let body = rest.strip_prefix('{')?.strip_suffix('}')?;
    Some((tag, cond, bracket_pairs(body)))
}

pub fn common_rows(file: &SourceFile) -> usize {
    let t = text(&file.bytes);
    let mut in_section = false;
    let mut n = 0;
    for (_, line) in numbered_lines(&t) {
        if line.starts_with(SECTION_HEADER) {
            in_section = true;
            continue;
        }
        if in_section && line.starts_with("------ ") {
            in_section = false;
        }
        if in_section && split_common(line).is_some() {
            n += 1;
        }
    }
    n
}

pub fn decode(
    file: &SourceFile,
    zone: &Zone,
    out: &mut IrBundle,
) -> Result<(), ConvertError> {
    let t = text(&file.bytes);
    let anchor = header_ts(file);
    let mut series: Vec<IrSeries> = Vec::new();
    let mut mk = |name: &str,
                  entity: &'static str,
                  unit: &'static str,
                  status: UnitStatus,
                  sign: SignConvention|
     -> usize {
        series.push(IrSeries::new(
            &format!("board.thermal.{name}"),
            entity,
            unit,
            1,
            GAP_THRESHOLD_S,
            KIND,
            status,
            sign,
        ));
        series.len() - 1
    };
    let i_current = mk("current", "hardware:battery", "uA", C, BAT);
    let i_brightness = mk("brightness", "hardware:display", "count", I, NA);
    let i_dbv = mk("dbv_brightness", "hardware:display", "count", I, NA);
    let i_temp: Vec<(&str, usize)> = TEMP_ZONES
        .iter()
        .map(|z| {
            let entity = if *z == "battery" {
                "hardware:battery"
            } else {
                "hardware:thermal"
            };
            (*z, mk(&format!("temp.{z}"), entity, "deci_celsius", C, NA))
        })
        .collect();
    let i_zero: Vec<(&str, usize)> = ZERO_TEMP_KEYS
        .iter()
        .map(|z| (*z, mk(&format!("temp.{z}"), "hardware:thermal", "deci_celsius", I, NA)))
        .collect();
    let i_bcl_soc = mk("bcl_bat_soc", "hardware:battery", "percent", C, NA);
    let i_ttj = mk("dynamic_ttj", "hardware:thermal", "deci_celsius", I, NA);
    let i_lmh = mk("lmh_cpu6_level", "hardware:thermal", "count", I, NA);
    let i_gpu = mk("gpu_level", "hardware:thermal", "count", I, NA);
    let i_npu = mk("npu_level", "hardware:thermal", "count", I, NA);

    let mut skipped = SkippedLines::new(&file.name);
    let mut in_section = false;
    let mut in_last = false;
    let mut last_t: Option<i64> = None;
    let mut year;
    let anchor_month = anchor.as_ref().map(|a| a.month).unwrap_or(1);
    let mut freq_keys: std::collections::BTreeMap<&str, (i64, i64, usize)> =
        std::collections::BTreeMap::new();
    let mut monitor_skip: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut prefixed_rows = 0usize;
    let mut ipa_rows = 0usize;
    let mut ambient_seen = false;
    let mut dst_notes = 0usize;
    let mut saw_last = false;

    for (idx, line) in numbered_lines(&t) {
        let line_no = idx + 1;
        if line.starts_with(SECTION_HEADER) {
            in_section = true;
            in_last = false;
            continue;
        }
        if line.starts_with(LAST_SECTION_HEADER) {
            in_section = false;
            in_last = true;
            saw_last = true;
            continue;
        }
        if line.starts_with("------ ") {
            in_section = false;
            in_last = false;
            continue;
        }
        if in_last || !in_section || line.trim().is_empty() {
            continue;
        }
        if let Some((mo, d, h, mi, s, pairs)) = split_common(line) {
            let Some(anchor) = anchor.as_ref() else {
                skipped.add(line_no);
                continue;
            };
            // 年份锚定：行月相对段头月回退超过 6 个月视为上一年（本次开机跨年）。
            year = if (mo + 12 - anchor_month) % 12 > 6 {
                anchor.year - 1
            } else {
                anchor.year
            };
            let civil = Civil::new(year, mo, d, h, mi, s, 0);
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
            last_t = Some(t);
            for (k, v) in pairs {
                match k {
                    "current" => series[i_current].push(t, v),
                    "brigntness" => series[i_brightness].push(t, v),
                    "dbv_brigntness" => series[i_dbv].push(t, v),
                    "ambient_temp" => ambient_seen = true,
                    "cpu0" | "cpu3" | "cpu6" => {
                        let e = freq_keys.entry(k).or_insert((v, v, 0));
                        e.0 = e.0.min(v);
                        e.1 = e.1.max(v);
                        e.2 += 1;
                    }
                    _ => {
                        if let Some((_, i)) = i_temp.iter().find(|(z, _)| *z == k) {
                            series[*i].push(t, mc_to_deci(v));
                        } else if let Some((_, i)) = i_zero.iter().find(|(z, _)| *z == k) {
                            series[*i].push(t, mc_to_deci(v));
                        }
                    }
                }
            }
            continue;
        }
        if line.get(14..).is_some_and(|r| r.starts_with("[IPA_CDEV_INFO_CYCLE]")) {
            ipa_rows += 1;
            continue;
        }
        if let Some((tag, cond, pairs)) = split_monitor(line) {
            let Some(t) = last_t else {
                skipped.add(line_no);
                continue;
            };
            let prefixed = SCENARIO_PREFIXES.iter().any(|p| tag.starts_with(p));
            // BCL 触发时的电池 SOC 是同一物理量，场景前缀变体一并并入。
            if tag.ends_with("MONITOR-BCL") {
                if let Some(v) = cond.strip_prefix("BAT_SOC ").and_then(|v| v.parse().ok()) {
                    series[i_bcl_soc].push(t, v);
                }
            }
            if prefixed {
                prefixed_rows += 1;
                continue;
            }
            match tag {
                "MONITOR-DYNAMIC-TTJ" => {
                    for (k, v) in pairs {
                        if k == "dynamic_ttj" {
                            series[i_ttj].push(t, mc_to_deci(v));
                        }
                    }
                }
                "SS-LMH_CPU6" => {
                    for (k, v) in pairs {
                        if k == "cpu-cluster2" {
                            series[i_lmh].push(t, v);
                        }
                    }
                }
                "MONITOR-GPU" => {
                    for (k, v) in pairs {
                        if k == "gpu" {
                            series[i_gpu].push(t, v);
                        }
                    }
                }
                "MONITOR-NPU" => {
                    for (k, v) in pairs {
                        if k == "cdsp" {
                            series[i_npu].push(t, v);
                        }
                    }
                }
                _ => {
                    for (k, _) in pairs {
                        monitor_skip.insert(format!("{tag}.{k}"));
                    }
                    if !cond.is_empty() {
                        monitor_skip.insert(format!("{tag}[{cond}]"));
                    }
                }
            }
            continue;
        }
        skipped.add(line_no);
    }

    // 全 0 温度列：不投影，记 constant；有非零值则保留。
    let mut zero_dropped: Vec<&str> = Vec::new();
    for (z, i) in &i_zero {
        let s = &series[*i];
        if !s.samples.is_empty() && s.samples.iter().all(|p| p.v == 0) {
            zero_dropped.push(z);
        }
    }
    series.retain(|s| {
        !zero_dropped
            .iter()
            .any(|z| s.metric_name == format!("board.thermal.temp.{z}"))
    });

    if skipped.count > 0 {
        out.skipped.push(skipped);
    }
    if dst_notes > 0 {
        out.warnings.push(format!(
            "{}: {dst_notes} 行落在夏令时切换处（按 07 §6 规则处理）",
            file.name
        ));
    }
    if !out.not_emitted.iter().any(|n| n.source == KIND) {
        for (k, (mn, mx, n)) in &freq_keys {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: format!("COMMON {k}"),
                reason: "unit_not_registered",
                detail: "CPU 频限 kHz（与 KERNEL CPUFREQ 频点表同值）；契约单位词表无频率单位".into(),
                evidence: format!("{}: n={n} min={mn} max={mx}", file.name),
            });
        }
        if ambient_seen {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: "COMMON ambient_temp".into(),
                reason: "unit_unknown",
                detail: "量级 1264..6306 与 m°C 皮温不符，单位未取证".into(),
                evidence: format!("{}", file.name),
            });
        }
        for z in zero_dropped {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: format!("COMMON {z}"),
                reason: "constant",
                detail: "本样本恒为 0（未启用传感器）".into(),
                evidence: format!("{}", file.name),
            });
        }
        if !monitor_skip.is_empty() {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: monitor_skip.iter().cloned().collect::<Vec<_>>().join("、"),
                reason: "code_table_unknown",
                detail: "监视器状态码/辅助测量值，语义或单位未取证（sic_output、频限 kHz、hotplug 标志等）".into(),
                evidence: format!("{}", file.name),
            });
        }
        if prefixed_rows > 0 {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: "场景前缀监视器变体（CAMERA/CLASS0/VIDEO/IPA/PER-NORMAL）".into(),
                reason: "code_table_unknown",
                detail: format!("{prefixed_rows} 行；前缀语义未取证，仅并入 BCL BAT_SOC"),
                evidence: format!("{}", file.name),
            });
        }
        if ipa_rows > 0 {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: "IPA_CDEV_INFO_CYCLE".into(),
                reason: "code_table_unknown",
                detail: format!("{ipa_rows} 行；IPA 冷却设备循环计数嵌套结构，码表未取证"),
                evidence: format!("{}", file.name),
            });
        }
        if saw_last {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: "LAST THERMAL DUMP LOG".into(),
                reason: "out_of_scope",
                detail: "上次开机的热_dump，不属于本次开机窗口".into(),
                evidence: format!("{}", file.name),
            });
        }
    }
    out.merge_series(series);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> Zone {
        Zone::parse("Asia/Shanghai").unwrap()
    }

    fn file(body: &str) -> SourceFile {
        SourceFile {
            name: "dumpstate_board.txt".into(),
            bytes: body.as_bytes().to_vec(),
        }
    }

    const HEADER: &str = "------ THERMAL DUMP LOG (/data/vendor/thermal/thermal.dump: 2027-01-02 11:20:26) ------\n";

    #[test]
    fn header_timestamp_parses() {
        let f = file(HEADER);
        let c = header_ts(&f).unwrap();
        assert_eq!(c.to_string(), "2027-01-02T11:20:26.000");
        assert!(header_ts(&file("nothing")).is_none());
    }

    #[test]
    fn common_rows_decode_with_year_rollover_and_units() {
        let body = format!(
            "{HEADER}12-30 17:12:40[COMMON][current 3105000][brigntness 1314][dbv_brigntness 0][ambient_temp 2250][pa_therm1 45875][battery 34300][charger_temp 0][board_sensor_temp_comp 0][cpu_nolimit_temp 0][cpu6 5011200][cpu3 4032000][cpu0 3744000]\n\
             [MONITOR-BCL][BAT_SOC 94] {{[cpu0 3744000][hotplug_cpu7 0][sic_output 0]}}\n\
             01-02 11:20:26[COMMON][current 608000][brigntness 1435][dbv_brigntness 1292][battery 32900][charger_temp 0][board_sensor_temp_comp 0][cpu_nolimit_temp 0]\n\
             [MONITOR-DYNAMIC-TTJ][VIRTUAL-SENSOR-FORMULA 36155] {{[dynamic_ttj 95000][sic_output 0]}}\n\
             ------ LAST THERMAL DUMP LOG (/data/vendor/thermal/last_thermal.dump: 2026-12-30 17:10:23) ------\n\
             12-30 17:09:00[COMMON][current 1][brigntness 1][battery 1]\n"
        );
        let mut out = IrBundle::new("xiaomi.board");
        decode(&file(&body), &zone(), &mut out).unwrap();
        let get = |name: &str| out.series.iter().find(|s| s.metric_name == name).unwrap();
        let cur = get("board.thermal.current");
        assert_eq!(cur.unit, "uA");
        assert_eq!(cur.sign_convention, SignConvention::ChargingNegative);
        // 12-30 行锚到 2026（段头 2027-01），01-02 行锚到 2027。
        let base = Civil::new(2026, 12, 30, 17, 12, 40, 0);
        let t0 = zone().local_to_utc_us(&base).unwrap().0;
        assert_eq!(cur.samples[0].t_us, t0);
        assert_eq!(cur.samples[0].v, 3105000);
        let t1 = Civil::new(2027, 1, 2, 11, 20, 26, 0)
            .to_unix_us_utc()
            .unwrap()
            - 8 * 3600 * 1_000_000;
        assert_eq!(cur.samples[1].t_us, t1);
        let bat = get("board.thermal.temp.battery");
        assert_eq!(bat.unit, "deci_celsius");
        assert_eq!(bat.samples[0].v, 343);
        assert_eq!(bat.samples[1].v, 329);
        assert_eq!(bat.entity_ref, "hardware:battery");
        assert_eq!(get("board.thermal.brightness").samples[1].v, 1435);
        assert_eq!(get("board.thermal.bcl_bat_soc").samples[0].v, 94);
        assert_eq!(get("board.thermal.bcl_bat_soc").unit, "percent");
        assert_eq!(get("board.thermal.dynamic_ttj").samples[0].v, 950);
        // 频限/ambient/恒 0 列/LAST 段不投影。
        assert!(out.series.iter().all(|s| !s.metric_name.contains("cpu0")));
        assert!(out.series.iter().all(|s| s.metric_name != "board.thermal.temp.charger_temp"));
        let reasons: Vec<&str> = out.not_emitted.iter().map(|n| n.reason).collect();
        assert!(reasons.contains(&"unit_not_registered"));
        assert!(reasons.contains(&"unit_unknown"));
        assert!(reasons.contains(&"constant"));
        assert!(reasons.contains(&"out_of_scope"));
        assert!(reasons.contains(&"code_table_unknown"));
    }

    #[test]
    fn monitor_before_any_common_is_skipped_and_prefixed_variants_counted() {
        let body = format!(
            "{HEADER}[MONITOR-GPU][VIRTUAL-SENSOR-FORMULA 36155] {{[gpu 8][sic_output 0]}}\n\
             01-02 11:20:26[COMMON][current 608000][brigntness 1435][battery 32900]\n\
             [VIDEO-MONITOR-BCL][BAT_SOC 89] {{[cpu0 3744000]}}\n\
             [MONITOR-GPU][VIRTUAL-SENSOR-FORMULA 36155] {{[gpu 8][sic_output 0]}}\n\
             12-30 17:48:41[IPA_CDEV_INFO_CYCLE]{{[cpu6 cpu3 cpu0:12-30 17:36:32{{0:9 13 11}}]}}\n"
        );
        let mut out = IrBundle::new("xiaomi.board");
        decode(&file(&body), &zone(), &mut out).unwrap();
        assert_eq!(out.skipped[0].count, 1, "无锚点的监视器行计入跳过");
        let soc = out
            .series
            .iter()
            .find(|s| s.metric_name == "board.thermal.bcl_bat_soc")
            .unwrap();
        assert_eq!(soc.samples.len(), 1, "场景前缀 BCL SOC 并入");
        assert_eq!(soc.samples[0].v, 89);
        let gpu = out
            .series
            .iter()
            .find(|s| s.metric_name == "board.thermal.gpu_level")
            .unwrap();
        assert_eq!(gpu.samples.len(), 1);
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.field.contains("场景前缀") && n.detail.contains("1 行")));
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.field == "IPA_CDEV_INFO_CYCLE"));
    }

    #[test]
    fn nonzero_comp_temp_is_emitted() {
        let body = format!(
            "{HEADER}01-02 11:20:26[COMMON][current 1][brigntness 1][battery 32900][charger_temp 25000][board_sensor_temp_comp 0][cpu_nolimit_temp 0]\n"
        );
        let mut out = IrBundle::new("xiaomi.board");
        decode(&file(&body), &zone(), &mut out).unwrap();
        let s = out
            .series
            .iter()
            .find(|s| s.metric_name == "board.thermal.temp.charger_temp")
            .unwrap();
        assert_eq!(s.samples[0].v, 250);
    }
}
