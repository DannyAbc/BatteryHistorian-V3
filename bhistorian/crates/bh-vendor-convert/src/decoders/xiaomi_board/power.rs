//! `dumpstate_board.txt` 内 Charger 电源快照段：逐属性「段头 + 下一行裸值」格式
//! （非 AOSP uevent KEY=VALUE）。段头形如
//! `------ Charger Battery current_now (/sys/class/power_supply/battery/current_now) ------`。
//!
//! 单位取证：`/sys/class/power_supply/` 路径即 Linux power_supply 标准 ABI
//! （current_now uA、cycle_count 次）；current_now 符号与 thermal.dump/charge_log
//! 放电为正、充电为负一致；cycle_count 17 ↔ mca_log CC:17 交叉相符。
//! `xm_power/fg_master` 为厂商私有统计：max_dsg_current 量级 6437 ↔ 6.4 A 峰值放电
//! （mA，推断）、min_voltage 2273 mV（推断，历史 UVLO 事件量级）、min_temp 15 °C
//! （推断）；cuv/ocd 系列为计数/循环序号。快照无自身时间戳，锚定同文件
//! THERMAL DUMP LOG 段头时刻（板级 dump 时刻），其次主文本 dumpstate 头行；
//! 两者皆无则记 `time_anchor_unknown` 不投影。

use crate::clock::{Civil, Zone};
use crate::decoders::{numbered_lines, text};
use crate::error::ConvertError;
use crate::input::SourceFile;
use crate::ir::{IrBundle, IrSeries, NotEmitted, SignConvention, UnitStatus};

pub const KIND: &str = "board_power";

const HEADER_PREFIX: &str = "Charger ";

const C: UnitStatus = UnitStatus::Confirmed;
const I: UnitStatus = UnitStatus::Inferred;
const NA: SignConvention = SignConvention::NotApplicable;

struct AttrSpec {
    label: &'static str,
    metric: &'static str,
    unit: &'static str,
    scale: i64,
    status: UnitStatus,
    sign: SignConvention,
    detail: &'static str,
}

const ATTRS: &[AttrSpec] = &[
    AttrSpec {
        label: "Charger Battery current_now",
        metric: "board.power.current_now",
        unit: "uA",
        scale: 1,
        status: C,
        sign: SignConvention::ChargingNegative,
        detail: "power_supply 标准 ABI；抓取时放电为正，与 thermal.dump/charge_log 同号",
    },
    AttrSpec {
        label: "Charger Battery cycle_count",
        metric: "board.power.cycle_count",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "power_supply 标准 ABI；与 mca_log CC 交叉相符",
    },
    AttrSpec {
        label: "Charger fg_master max_dsg_current",
        metric: "board.power.fg_max_dsg_current",
        unit: "mA",
        scale: 1,
        status: I,
        sign: NA,
        detail: "历史最大放电幅值统计；厂商私有符号（负值=放电），单位按量级推断为 mA",
    },
    AttrSpec {
        label: "Charger fg_master min_temp",
        metric: "board.power.fg_min_temp",
        unit: "deci_celsius",
        scale: 10,
        status: I,
        sign: NA,
        detail: "历史最低电池温度；单位按量级推断为 °C",
    },
    AttrSpec {
        label: "Charger fg_master min_voltage",
        metric: "board.power.fg_min_voltage",
        unit: "mV",
        scale: 1,
        status: I,
        sign: NA,
        detail: "历史最低电池电压；单位按量级推断为 mV（UVLO 事件量级）",
    },
    AttrSpec {
        label: "Charger fg_master cuv_count",
        metric: "board.power.fg_cuv_count",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "电芯欠压计数",
    },
    AttrSpec {
        label: "Charger fg_master cuv_last_cycle",
        metric: "board.power.fg_cuv_last_cycle",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "末次电芯欠压循环序号",
    },
    AttrSpec {
        label: "Charger fg_master hcuv_count",
        metric: "board.power.fg_hcuv_count",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "硬件电芯欠压计数",
    },
    AttrSpec {
        label: "Charger fg_master hcuv_last_cycle",
        metric: "board.power.fg_hcuv_last_cycle",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "末次硬件电芯欠压循环序号",
    },
    AttrSpec {
        label: "Charger fg_master ocd_count",
        metric: "board.power.fg_ocd_count",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "过流计数",
    },
    AttrSpec {
        label: "Charger fg_master ocd_last_cycle",
        metric: "board.power.fg_ocd_last_cycle",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "末次过流循环序号",
    },
    AttrSpec {
        label: "Charger fg_master hocd_count",
        metric: "board.power.fg_hocd_count",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "硬件过流计数",
    },
    AttrSpec {
        label: "Charger fg_master hocd_last_cycle",
        metric: "board.power.fg_hocd_last_cycle",
        unit: "count",
        scale: 1,
        status: C,
        sign: NA,
        detail: "末次硬件过流循环序号",
    },
];

/// 段头 → 属性标签（`------ Charger <label> (<path>) ------`，含 Charger 前缀）。
fn header_label(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("------ ")?;
    let inner = rest.strip_suffix(") ------")?;
    let (label, _path) = inner.rsplit_once(" (")?;
    label.starts_with(HEADER_PREFIX).then_some(label)
}

pub fn attr_count(file: &SourceFile) -> usize {
    let t = text(&file.bytes);
    let mut lines = numbered_lines(&t).peekable();
    let mut n = 0;
    while let Some((_, line)) = lines.next() {
        let Some(label) = header_label(line) else {
            continue;
        };
        if ATTRS.iter().any(|a| a.label == label) {
            // 下一非空行是裸值。
            for (_, v) in lines.by_ref() {
                if !v.trim().is_empty() {
                    if v.trim().parse::<i64>().is_ok() {
                        n += 1;
                    }
                    break;
                }
            }
        }
    }
    n
}

pub fn decode(
    file: &SourceFile,
    zone: &Zone,
    anchor: Option<&Civil>,
    out: &mut IrBundle,
) -> Result<(), ConvertError> {
    let t = text(&file.bytes);
    let mut found: Vec<(&AttrSpec, i64)> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    let mut lines = numbered_lines(&t).peekable();
    while let Some((idx, line)) = lines.next() {
        let Some(label) = header_label(line) else {
            continue;
        };
        let mut value: Option<i64> = None;
        for (_, v) in lines.by_ref() {
            if !v.trim().is_empty() {
                value = v.trim().parse::<i64>().ok();
                break;
            }
        }
        let Some(v) = value else {
            out.warnings.push(format!(
                "{}:{} 属性 {label} 裸值缺失或非整数，已跳过",
                file.name,
                idx + 1
            ));
            continue;
        };
        match ATTRS.iter().find(|a| a.label == label) {
            Some(spec) => found.push((spec, v)),
            None => unknown.push(label.to_string()),
        }
    }
    if found.is_empty() && unknown.is_empty() {
        return Ok(());
    }
    let Some(anchor) = anchor else {
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: file.name.clone(),
            reason: "time_anchor_unknown",
            detail: "电源快照无自身时间戳，且无 THERMAL DUMP LOG 段头/dumpstate 头可锚定".into(),
            evidence: format!("{} 个属性", found.len()),
        });
        return Ok(());
    };
    let t_us = zone.local_to_utc_us(anchor)?.0;
    let inferred: Vec<String> = found
        .iter()
        .filter(|(s, _)| s.status == I)
        .map(|(s, _)| format!("{}（{}）", s.metric, s.detail))
        .collect();
    if !inferred.is_empty() {
        out.warnings.push(format!(
            "{}: 推断单位属性（unit_status=inferred）：{}",
            file.name,
            inferred.join("；")
        ));
    }
    let mut series: Vec<IrSeries> = Vec::new();
    for (spec, v) in &found {
        let mut s = IrSeries::new(
            spec.metric,
            "hardware:battery",
            spec.unit,
            spec.scale,
            60,
            KIND,
            spec.status,
            spec.sign,
        );
        s.push(t_us, *v);
        series.push(s);
    }
    if !out.not_emitted.iter().any(|n| n.source == KIND) {
        for label in unknown {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: label,
                reason: "unit_unknown",
                detail: "未登记的 Charger 属性，单位/语义未取证".into(),
                evidence: file.name.clone(),
            });
        }
        out.warnings.push(format!(
            "{}: 电源快照按单采样 series 投影（非时序），锚定板级 dump 时刻 {anchor}（秒级精度）",
            file.name
        ));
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

    const BODY: &str = "------ Charger Battery current_now (/sys/class/power_supply/battery/current_now) ------\n1182000\n\n------ Charger Battery cycle_count (/sys/class/power_supply/battery/cycle_count) ------\n17\n\n------ Charger fg_master max_dsg_current (/sys/class/xm_power/fg_master/max_dsg_current) ------\n-6437\n\n------ Charger fg_master min_temp (/sys/class/xm_power/fg_master/min_temp) ------\n15\n\n------ Charger fg_master cuv_count (/sys/class/xm_power/fg_master/cuv_count) ------\n0\n\n------ Charger Unknown thing (/sys/class/xm_power/unknown/thing) ------\n42\n";

    fn file() -> SourceFile {
        SourceFile {
            name: "dumpstate_board.txt".into(),
            bytes: BODY.as_bytes().to_vec(),
        }
    }

    #[test]
    fn snapshot_attrs_project_at_anchor_with_units() {
        let anchor = Civil::new(2027, 1, 2, 11, 20, 26, 0);
        let mut out = IrBundle::new("xiaomi.board");
        decode(&file(), &zone(), Some(&anchor), &mut out).unwrap();
        assert_eq!(attr_count(&file()), 5);
        let get = |name: &str| out.series.iter().find(|s| s.metric_name == name).unwrap();
        let cur = get("board.power.current_now");
        assert_eq!(cur.unit, "uA");
        assert_eq!(cur.samples.len(), 1);
        assert_eq!(cur.samples[0].v, 1182000);
        assert_eq!(
            cur.samples[0].t_us,
            zone().local_to_utc_us(&anchor).unwrap().0
        );
        assert_eq!(get("board.power.cycle_count").samples[0].v, 17);
        assert_eq!(get("board.power.fg_max_dsg_current").unit, "mA");
        assert_eq!(get("board.power.fg_max_dsg_current").samples[0].v, -6437);
        let min_temp = get("board.power.fg_min_temp");
        assert_eq!(min_temp.unit, "deci_celsius");
        assert_eq!(min_temp.scale, 10);
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.reason == "unit_unknown" && n.field == "Charger Unknown thing"));
    }

    #[test]
    fn missing_anchor_is_not_emitted_not_fake_zero() {
        let mut out = IrBundle::new("xiaomi.board");
        decode(&file(), &zone(), None, &mut out).unwrap();
        assert!(out.series.is_empty());
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.reason == "time_anchor_unknown"));
    }
}
