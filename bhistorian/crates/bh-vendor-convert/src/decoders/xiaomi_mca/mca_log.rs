//! `mca_log/mca_log_NN_YYMMDD_HHMMSS.log`：行格式
//! `[HH:MM:SS:mmm-L][pid][module]func:line key:value …`，本地时间、无日期；
//! 日期由文件名锚定并按单调推进处理跨午夜（05 A.4、06 §2.3）。
//!
//! 帧行号随固件版本漂移：madrid OS4.0.261215 用 `fg_update_status:3375/3378`
//! 取代早期版本的 `3151/3154`，键集与值语义逐字相同（UISOC/CURRENT/RSOC/
//! VOLTAGE/VCELL/TEMP/PVBAT/PIBAT/PTBAT/HEALTH 与 CC/S/RM/F/RAWSOC/DODCOUNT/
//! TERMV/MVBAT/MIBAT），且 CURRENT 与 charge_log Curr、CSV current_now 同秒
//! 交叉同号同量级；两组行号按同一帧类型解码。`3380`（RSOC_E/RM_E/FCC_E/
//! calculating_vacc/vacc_value）语义未取证，不投影。

use bh_domain::time::days_from_civil;

use crate::clock::{Civil, Zone};
use crate::decoders::numbered_lines;
use crate::decoders::text;
use crate::error::ConvertError;
use crate::input::{InputBundle, SourceFile};
use crate::ir::{IrBundle, IrSeries, NotEmitted, SignConvention, SkippedLines, UnitStatus};
use crate::probe::SourceEvidence;

pub const KIND: &str = "mca_log";

const GAP_THRESHOLD_S: u64 = 60;
const FG_MODULE: &str = "mca_strategy_fg";
const SMOOTH_MODULE: &str = "mca_soc_smooth";
const FG_3151: &str = "fg_update_status:3151";
const FG_3154: &str = "fg_update_status:3154";
/// madrid OS4.0.261215 的等价帧行号（键集与 3151/3154 逐字相同）。
const FG_3375: &str = "fg_update_status:3375";
const FG_3378: &str = "fg_update_status:3378";
const MAPPED: &str = "fg_update_mapped_soc:316";
/// 内容签名行（两个固件版本的帧行号）。
const SIGNATURES: &[&str] = &[
    "[mca_strategy_fg]fg_update_status:3151 UISOC:",
    "[mca_strategy_fg]fg_update_status:3375 UISOC:",
];

// series 下标。
const UI_SOC: usize = 0;
const CURRENT: usize = 1;
const RSOC: usize = 2;
const VOLTAGE: usize = 3;
const TEMP: usize = 4;
const CC: usize = 5;
const RM: usize = 6;
const RAW_SOC: usize = 7;
const MAPPED_SOC: usize = 8;

const C: UnitStatus = UnitStatus::Confirmed;
const I: UnitStatus = UnitStatus::Inferred;
const NA: SignConvention = SignConvention::NotApplicable;

fn new_series() -> Vec<IrSeries> {
    let b = "hardware:battery";
    vec![
        IrSeries::new(
            "mca.fg.ui_soc",
            b,
            "percent",
            1,
            GAP_THRESHOLD_S,
            KIND,
            C,
            NA,
        ),
        IrSeries::new(
            "mca.fg.current",
            b,
            "uA",
            1,
            GAP_THRESHOLD_S,
            KIND,
            C,
            SignConvention::ChargingNegative,
        ),
        IrSeries::new("mca.fg.rsoc", b, "percent", 1, GAP_THRESHOLD_S, KIND, C, NA),
        IrSeries::new("mca.fg.voltage", b, "mV", 1, GAP_THRESHOLD_S, KIND, C, NA),
        IrSeries::new(
            "mca.fg.temp",
            b,
            "deci_celsius",
            1,
            GAP_THRESHOLD_S,
            KIND,
            C,
            NA,
        ),
        IrSeries::new("mca.fg.cc", b, "count", 1, GAP_THRESHOLD_S, KIND, C, NA),
        IrSeries::new("mca.fg.rm", b, "uAh", 1, GAP_THRESHOLD_S, KIND, C, NA),
        // raw_soc / mapped_soc 是 0.01% 精度（RAWSOC:8621 ↔ RSOC:85；mapped_soc=88.98），单位推断。
        IrSeries::new(
            "mca.fg.raw_soc",
            b,
            "centi_percent",
            1,
            GAP_THRESHOLD_S,
            KIND,
            I,
            NA,
        ),
        // mapped_soc 的两位小数在解码时即换算为 0.01% 整数（49.21 → 4921）。
        IrSeries::new(
            "mca.fg.mapped_soc",
            b,
            "centi_percent",
            1,
            GAP_THRESHOLD_S,
            KIND,
            I,
            NA,
        ),
    ]
}

/// 不发射字段：（字段，理由码，说明）。
const SKIP: &[(&str, &str, &str)] = &[
    (
        "fg_update_status:3151 VCELL",
        "duplicate_column",
        "与 VOLTAGE 同值",
    ),
    (
        "fg_update_status:3151 PVBAT/PIBAT/PTBAT",
        "code_table_unknown",
        "辅助测量值，语义未确认",
    ),
    (
        "fg_update_status:3151 HEALTH",
        "code_table_unknown",
        "状态码（样本中恒为 1）",
    ),
    (
        "fg_update_status:3154 S/F/DODCOUNT/TERMV/MVBAT/MIBAT",
        "code_table_unknown",
        "辅助字段，语义未确认",
    ),
    (
        "fg_update_status:3155",
        "code_table_unknown",
        "calculated_vacc / vacc_value，语义未确认",
    ),
    (
        "fg_update_status:3380",
        "code_table_unknown",
        "RSOC_E / RM_E / FCC_E / calculating_vacc / vacc_value，语义未确认",
    ),
    (
        "fg_update_new_soc_smooth:204 raw_soc",
        "duplicate_column",
        "与 3154 的 RAWSOC 同源同值",
    ),
    (
        "fg_update_new_soc_smooth:204/206 其余键",
        "code_table_unknown",
        "平滑标志位，语义未确认",
    ),
    (
        "fg_ui_soc_smooth:451/458/461",
        "string_value",
        "UI 平滑过程记录（ui_soc=88->88.98 形态）",
    ),
    (
        "mca_battery_safe",
        "event",
        "析锂检测等安全事件，契约无事件形态",
    ),
    (
        "mca_connector_antiburn",
        "event",
        "接口防烧事件，契约无事件形态",
    ),
];

pub fn find(bundle: &InputBundle) -> Vec<&SourceFile> {
    bundle
        .files_under("mca_log")
        .filter(|f| {
            let b = f.basename();
            b.starts_with("mca_log_") && b.ends_with(".log")
        })
        .collect()
}

/// 文件名 → 参考时刻（本地，创建/轮转时刻；`mca_log_NN_YYMMDD_HHMMSS.log`）。
pub fn file_time(name: &str) -> Option<Civil> {
    let base = name.rsplit('/').next()?;
    let stem = base.strip_prefix("mca_log_")?.strip_suffix(".log")?;
    let b = stem.as_bytes();
    // `NN_YYMMDD_HHMMSS`
    if b.len() != 16
        || b[2] != b'_'
        || b[9] != b'_'
        || !stem.bytes().all(|c| c.is_ascii_digit() || c == b'_')
    {
        return None;
    }
    let num = |s: &str| s.parse::<u32>().ok();
    Some(Civil::new(
        2000 + i64::from(num(&stem[3..5])?),
        num(&stem[5..7])?,
        num(&stem[7..9])?,
        num(&stem[10..12])?,
        num(&stem[12..14])?,
        num(&stem[14..16])?,
        0,
    ))
}

/// 行首 `[HH:MM:SS:mmm-L][pid][module]func:line payload` →（时, 分, 秒, 毫秒, module, func, payload）。
fn split_head(line: &str) -> Option<(u32, u32, u32, u32, &str, &str, &str)> {
    let mut rest = line.strip_prefix('[')?;
    let end = rest.find(']')?;
    let ts = &rest[..end];
    rest = &rest[end + 1..];
    let end = rest.strip_prefix('[')?.find(']')?;
    rest = &rest[end + 2..];
    let end = rest.strip_prefix('[')?.find(']')?;
    let module = &rest[1..=end];
    rest = &rest[end + 2..];
    let sp = rest.find(' ')?;
    let func = &rest[..sp];
    let payload = rest[sp + 1..].trim_start();
    let (clock, _) = ts.split_once('-')?;
    let p: Vec<&str> = clock.split(':').collect();
    if p.len() != 4 {
        return None;
    }
    Some((
        p[0].parse().ok()?,
        p[1].parse().ok()?,
        p[2].parse().ok()?,
        p[3].parse().ok()?,
        module,
        func,
        payload,
    ))
}

/// `KEY:VALUE` / `KEY=VALUE` 对（以空格或逗号分隔）中取指定键的值。
fn value_of<'a>(payload: &'a str, key: &str) -> Option<&'a str> {
    payload
        .split([' ', ','])
        .filter(|t| !t.is_empty())
        .filter_map(|t| {
            let i = t.find([':', '='])?;
            Some((&t[..i], &t[i + 1..]))
        })
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

/// 两位小数的定点数 → 整数（`49.21` → `4921`）。
fn fixed2(s: &str) -> Option<i64> {
    let (int_part, frac) = s.split_once('.')?;
    if frac.len() != 2 || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let v: i64 = int_part.parse().ok()?;
    let f: i64 = frac.parse().ok()?;
    v.checked_mul(100)?.checked_add(if v < 0 { -f } else { f })
}

/// 日期锚定：首行取与文件名时刻最近的日期（±1 天），其后按日内秒单调推进，
/// 回退超过 12 h 视为跨午夜进入下一天。
struct DayAnchor {
    ref_civil: Civil,
    ref_key: i64,
    offset: Option<i64>,
    last_sod: i64,
}

impl DayAnchor {
    fn new(ref_civil: Civil) -> Self {
        let ref_key = days_from_civil(ref_civil.year, ref_civil.month, ref_civil.day) * 86_400
            + ref_civil.second_of_day();
        Self {
            ref_civil,
            ref_key,
            offset: None,
            last_sod: 0,
        }
    }

    fn resolve(&mut self, sod: i64) -> i64 {
        let base = days_from_civil(
            self.ref_civil.year,
            self.ref_civil.month,
            self.ref_civil.day,
        ) * 86_400;
        let offset = match self.offset {
            None => [-1, 0, 1]
                .into_iter()
                .min_by_key(|o| (base + o * 86_400 + sod - self.ref_key).abs())
                .unwrap_or(0),
            Some(off) if sod < self.last_sod - 43_200 => off + 1,
            Some(off) => off,
        };
        self.offset = Some(offset);
        self.last_sod = sod;
        offset
    }

    fn civil(&self, offset: i64, h: u32, m: u32, s: u32, ms: u32) -> Civil {
        let mut c = self.ref_civil.plus_days(offset);
        c.hour = h;
        c.minute = m;
        c.second = s;
        c.milli = ms;
        c
    }
}

pub fn evidence(file: &SourceFile) -> SourceEvidence {
    let text = text(&file.bytes);
    let rows = text
        .split('\n')
        .filter(|l| SIGNATURES.iter().any(|s| l.contains(s)))
        .count();
    SourceEvidence {
        name: file.name.clone(),
        kind: KIND,
        bytes: file.bytes.len(),
        rows,
        sha256_16: bh_vendor::sha256_hex(&file.bytes)[..16].to_string(),
        header_ok: rows > 0,
    }
}

pub fn decode(file: &SourceFile, zone: &Zone, out: &mut IrBundle) -> Result<(), ConvertError> {
    let Some(ref_time) = file_time(&file.name) else {
        out.warnings.push(format!(
            "{}: 文件名无法解析出参考时刻，已跳过该文件",
            file.name
        ));
        return Ok(());
    };
    let text = text(&file.bytes);
    let mut series = new_series();
    let mut anchor = DayAnchor::new(ref_time);
    let mut skipped = SkippedLines::new(&file.name);
    let mut dst_notes = 0usize;
    for (idx, line) in numbered_lines(&text) {
        let line_no = idx + 1;
        let Some((h, mi, s, ms, module, func, payload)) = split_head(line) else {
            continue;
        };
        // (series 下标, 契约单位下的整数值)；n 为本行类型实际产出的对数。
        let (values, n): ([(usize, Option<i64>); 5], usize) = match (module, func) {
            (FG_MODULE, FG_3151 | FG_3375) => (
                [
                    (UI_SOC, value_of(payload, "UISOC").and_then(parse_i64)),
                    (CURRENT, value_of(payload, "CURRENT").and_then(parse_i64)),
                    (RSOC, value_of(payload, "RSOC").and_then(parse_i64)),
                    (VOLTAGE, value_of(payload, "VOLTAGE").and_then(parse_i64)),
                    (TEMP, value_of(payload, "TEMP").and_then(parse_i64)),
                ],
                5,
            ),
            (FG_MODULE, FG_3154 | FG_3378) => (
                [
                    (CC, value_of(payload, "CC").and_then(parse_i64)),
                    (RM, value_of(payload, "RM").and_then(parse_i64)),
                    (RAW_SOC, value_of(payload, "RAWSOC").and_then(parse_i64)),
                    (0, None),
                    (0, None),
                ],
                3,
            ),
            (SMOOTH_MODULE, MAPPED) => (
                [
                    (MAPPED_SOC, value_of(payload, "mapped_soc").and_then(fixed2)),
                    (0, None),
                    (0, None),
                    (0, None),
                    (0, None),
                ],
                1,
            ),
            _ => continue,
        };
        if values[..n].iter().any(|(_, v)| v.is_none()) {
            skipped.add(line_no);
            continue;
        }
        let sod = i64::from(h) * 3600 + i64::from(mi) * 60 + i64::from(s);
        let offset = anchor.resolve(sod);
        let civil = anchor.civil(offset, h, mi, s, ms);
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
        for &(i, v) in &values[..n] {
            series[i].push(t, v.unwrap_or(0));
        }
    }
    if skipped.count > 0 {
        out.skipped.push(skipped);
    }
    if dst_notes > 0 {
        out.warnings.push(format!(
            "{}: {dst_notes} 行落在夏令时切换处（按 07 §6 规则处理）",
            file.name
        ));
    }
    // 轮转会产生多个 mca_log 文件：同名 metric 拼接采样点；静态清单只记一次。
    if !out.series.iter().any(|s| s.source == KIND) {
        for &(field, reason, detail) in SKIP {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: field.into(),
                reason,
                detail: detail.into(),
                evidence: format!("行类型 {field}"),
            });
        }
    }
    out.merge_series(series);
    Ok(())
}

fn parse_i64(s: &str) -> Option<i64> {
    s.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> Zone {
        Zone::parse("Asia/Shanghai").unwrap()
    }

    #[test]
    fn file_time_from_name() {
        assert_eq!(
            file_time("mca_log/mca_log_04_261225_185456.log")
                .unwrap()
                .to_string(),
            "2026-12-25T18:54:56.000"
        );
        assert!(file_time("mca_log/mca_log_x.log").is_none());
        assert!(file_time("mca_log/mca_log_04_261225_18545.txt").is_none());
    }

    #[test]
    fn head_and_pairs_parse() {
        let line = "[22:27:17:002-I][32760][mca_strategy_fg]fg_update_status:3151 UISOC:88 CURRENT:-254000 RSOC:86 VOLTAGE:4316 VCELL:4316 TEMP:309 PVBAT:4310 PIBAT:252 PTBAT:33 HEALTH:1";
        let (h, m, s, ms, module, func, payload) = split_head(line).unwrap();
        assert_eq!((h, m, s, ms), (22, 27, 17, 2));
        assert_eq!((module, func), (FG_MODULE, FG_3151));
        assert_eq!(value_of(payload, "CURRENT"), Some("-254000"));
        assert_eq!(
            value_of("CC:16 S:100 RAWSOC:8621, DODCOUNT:9, TERMV:2850", "RAWSOC"),
            Some("8621")
        );
        assert_eq!(
            value_of(
                "is_eu_model=0, en_smooth_full=0, mapped_soc=88.98",
                "mapped_soc"
            ),
            Some("88.98")
        );
        assert_eq!(value_of(payload, "NOPE"), None);
        assert!(split_head("garbage").is_none());
    }

    #[test]
    fn fixed_point_two_decimals() {
        assert_eq!(fixed2("49.21"), Some(4921));
        assert_eq!(fixed2("100.00"), Some(10_000));
        assert_eq!(fixed2("88.9"), None);
        assert_eq!(fixed2("abc.00"), None);
    }

    #[test]
    fn first_line_anchors_to_nearest_day_and_wraps_midnight() {
        // 文件名 23:55；首行 00:00:10（比文件名晚 5 分钟，落在次日）。
        let mut a = DayAnchor::new(Civil::new(2026, 12, 31, 23, 55, 0, 0));
        let off = a.resolve(10);
        assert_eq!(off, 1);
        let c = a.civil(off, 0, 0, 10, 0);
        assert_eq!(c.to_string(), "2027-01-01T00:00:10.000");
        // 同日 23:59：日内秒前进，不进天。
        assert_eq!(a.resolve(86_340), 1);
        // 再次 00:00:05：回退超过 12 h → 进入下一天。
        assert_eq!(a.resolve(5), 2);
        // 首行早于文件名 6 s（05 A.4：mca_log_04 首行比文件名早 6 s）→ 同一天。
        let mut b = DayAnchor::new(Civil::new(2026, 12, 25, 18, 54, 56, 0));
        assert_eq!(b.resolve(18 * 3600 + 54 * 60 + 50), 0);
    }

    #[test]
    fn madrid_3375_3378_frames_decode_like_3151_3154() {
        // madrid OS4.0.261215：帧行号漂移，键集相同（真机取证）。
        let text = concat!(
            "[11:07:19:381-I][8408][mca_strategy_fg]fg_update_status:3375 UISOC:84 CURRENT:511000 RSOC:85 VOLTAGE:4239 VCELL:4239 TEMP:322 PVBAT:0 PIBAT:0 PTBAT:0 HEALTH:1\n",
            "[11:07:19:381-I][8408][mca_strategy_fg]fg_update_status:3378 CC:17 S:100 RM:6951000 F:8240000 RAWSOC:8211, DODCOUNT:9, TERMV:2850, MVBAT:4241, MIBAT:370800\n",
            "[11:07:19:381-I][8408][mca_strategy_fg]fg_update_status:3380 RSOC_E:82 RM_E:2508000 FCC_E:3075000 calculating_vacc:0 vacc_value:0\n",
            "[11:07:19:382-I][8408][mca_soc_smooth]fg_update_mapped_soc:316 is_eu_model=0, en_smooth_full=0, mapped_soc=84.80\n",
        );
        let f = SourceFile {
            name: "mca_log/mca_log_08_270102_110729.log".into(),
            bytes: text.as_bytes().to_vec(),
        };
        let ev = evidence(&f);
        assert!(ev.header_ok, "3375 签名必须被识别");
        assert_eq!(ev.rows, 1);
        let mut out = IrBundle::new("xiaomi.mca");
        decode(&f, &zone(), &mut out).unwrap();
        assert!(out.skipped.is_empty(), "3380 行按未知帧类型忽略，不计跳过");
        let get = |name: &str| out.series.iter().find(|s| s.metric_name == name).unwrap();
        assert_eq!(get("mca.fg.current").samples[0].v, 511000);
        assert_eq!(get("mca.fg.ui_soc").samples[0].v, 84);
        assert_eq!(get("mca.fg.cc").samples[0].v, 17);
        assert_eq!(get("mca.fg.rm").samples[0].v, 6951000);
        assert_eq!(get("mca.fg.mapped_soc").samples[0].v, 8480);
        assert!(out.series.iter().all(|s| !s.metric_name.contains("rsoc_e")));
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.field == "fg_update_status:3380"));
    }

    #[test]
    fn decode_line_types_into_series() {
        let text = concat!(
            "[09:00:05:000-I][1000][mca_strategy_fg]fg_update_status:3151 UISOC:50 CURRENT:-500000 RSOC:49 VOLTAGE:4100 VCELL:4100 TEMP:250 PVBAT:4095 PIBAT:500 PTBAT:25 HEALTH:1\n",
            "[09:00:05:000-I][1000][mca_strategy_fg]fg_update_status:3154 CC:7 S:100 RM:2500000 F:4400000 RAWSOC:4921, DODCOUNT:9, TERMV:2850, MVBAT:4100, MIBAT:-500000\n",
            "[09:00:05:000-I][1000][mca_strategy_fg]fg_update_status:3154 CC:7 RM:oops RAWSOC:4921\n",
            "[09:00:05:005-I][1000][mca_soc_smooth]fg_update_mapped_soc:316 is_eu_model=0, en_smooth_full=0, mapped_soc=49.21\n",
            "[09:00:06:000-I][1000][mca_strategy_buckchg]strategy_buckchg_monitor_workfunc:2758 fg1_done:0, fg2_done:0\n",
        );
        let f = SourceFile {
            name: "mca_log/mca_log_00_260102_090000.log".into(),
            bytes: text.as_bytes().to_vec(),
        };
        let ev = evidence(&f);
        assert!(ev.header_ok);
        assert_eq!(ev.rows, 1);
        let mut out = IrBundle::new("xiaomi.mca");
        decode(&f, &zone(), &mut out).unwrap();
        assert_eq!(out.skipped.len(), 1);
        assert_eq!(
            out.skipped[0].first.as_deref(),
            Some("mca_log/mca_log_00_260102_090000.log:3")
        );
        let get = |name: &str| out.series.iter().find(|s| s.metric_name == name).unwrap();
        let mapped = get("mca.fg.mapped_soc");
        assert_eq!(
            (mapped.unit, mapped.scale, mapped.samples.len()),
            ("centi_percent", 1, 1)
        );
        assert_eq!(
            mapped.samples[0],
            crate::ir::IrSample {
                t_us: 1_767_315_605_005_000,
                v: 4921
            }
        );
        assert_eq!(get("mca.fg.rm").samples[0].v, 2_500_000);
        assert_eq!(get("mca.fg.rm").unit, "uAh");
        assert!(out.series.iter().all(|s| s.metric_name != "mca.fg.vcell"));
    }
}
