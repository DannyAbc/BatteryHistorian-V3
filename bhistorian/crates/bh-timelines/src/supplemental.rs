//! 补充诊断纯解析器：文本 tombstone 头部（显式 `±HHMM` 偏移转真实 UTC epoch ms、
//! pid/线程名/进程名、signal、Abort message 首行有界截断）、`dumpstate_board.txt`
//! 中 `/sys/class/power_supply/` uevent 瞬时快照（保留内核原始单位，明确非 PM 时间序列）、
//! ZIP 条目组分类。不伪造未解析字段；二进制 `.pb` 由入口过滤。

use std::collections::BTreeMap;

use crate::btime::time_stamp_to_ms_in;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TombstoneRecord {
    pub entry_name: String,
    pub timestamp_text: String,
    pub timestamp_ms: Option<i64>,
    pub pid: Option<i64>,
    pub name: String,
    pub process: String,
    pub signal: String,
    pub abort_message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerSupplyProperty {
    pub supply: String,
    pub key: String,
    pub value: String,
    pub unit: String,
}

fn bounded(s: &str, max_chars: usize) -> String {
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() && c != ' ' { ' ' } else { c })
        .collect();
    clean.trim().chars().take(max_chars).collect()
}

/// 解析带显式偏移（如 `2026-11-22 01:11:48.175332754+0800` 或 `+08:00`）的时间为 UTC epoch ms。
pub fn timestamp_with_offset_to_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let base = s.get(..19)?;
    let rest = s.get(19..)?;
    let (frac_raw, off_str) = if let Some(idx) = rest.find(['+', '-']) {
        (&rest[..idx], &rest[idx..])
    } else {
        let frac = rest.strip_suffix('Z')?;
        (frac, "+0000")
    };
    let frac = frac_raw.strip_prefix('.').unwrap_or("");
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let naive_utc_ms = time_stamp_to_ms_in(base, frac, "UTC").ok()?;
    let sign = off_str.as_bytes().first().copied()?;
    let digits: String = off_str[1..].chars().filter(|c| *c != ':').collect();
    if !digits.bytes().all(|b| b.is_ascii_digit()) || digits.len() < 2 || digits.len() > 4 {
        return None;
    }
    let hh: i64 = digits.get(..2)?.parse().ok()?;
    let mm: i64 = if digits.len() >= 4 {
        digits.get(2..4)?.parse().ok()?
    } else {
        0
    };
    if hh > 23 || mm > 59 {
        return None;
    }
    let off_min = hh * 60 + mm;
    let signed_off_min = if sign == b'-' { -off_min } else { off_min };
    Some(naive_utc_ms - signed_off_min * 60_000)
}

pub fn is_text_tombstone_entry(entry_name: &str) -> bool {
    let base = entry_name.rsplit('/').next().unwrap_or(entry_name);
    entry_name.contains("tombstones/") && base.starts_with("tombstone_") && !base.ends_with(".pb")
}

pub fn parse_tombstone_text(entry_name: &str, content: &str) -> Option<TombstoneRecord> {
    if content.as_bytes().iter().take(512).any(|b| *b == 0) {
        return None;
    }
    let mut rec = TombstoneRecord {
        entry_name: entry_name.to_string(),
        ..Default::default()
    };
    for line in content.lines().take(120) {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("Timestamp:") {
            if rec.timestamp_text.is_empty() {
                rec.timestamp_text = bounded(v, 64);
                rec.timestamp_ms = timestamp_with_offset_to_ms(v);
            }
        } else if t.starts_with("pid:") && rec.pid.is_none() {
            if let Some(rest) = t.strip_prefix("pid:") {
                let digits: String = rest
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                rec.pid = digits.parse::<i64>().ok();
            }
            if let Some(nidx) = t.find("name:") {
                let after = t[nidx + 5..].trim();
                let name_part = after
                    .split(">>>")
                    .next()
                    .unwrap_or(after)
                    .split(',')
                    .next()
                    .unwrap_or(after)
                    .trim();
                rec.name = bounded(name_part, 120);
            }
            if let (Some(a), Some(b)) = (t.find(">>>"), t.find("<<<")) {
                if b > a + 3 {
                    rec.process = bounded(&t[a + 3..b], 160);
                }
            }
        } else if t.starts_with("signal ") && rec.signal.is_empty() {
            rec.signal = bounded(t, 160);
        } else if let Some(ab) = t.strip_prefix("Abort message:") {
            if rec.abort_message.is_empty() {
                let ab = ab.trim();
                let inner = if ab.len() >= 2 && ab.starts_with('\'') && ab.ends_with('\'') {
                    &ab[1..ab.len() - 1]
                } else {
                    ab
                };
                rec.abort_message = bounded(inner, 300);
            }
        }
    }
    if rec.process.is_empty() {
        rec.process = rec.name.clone();
    }
    if rec.pid.is_none() && rec.timestamp_text.is_empty() && rec.signal.is_empty() {
        return None;
    }
    Some(rec)
}

fn power_unit(key: &str) -> Option<&'static str> {
    Some(match key {
        "POWER_SUPPLY_CAPACITY" => "%",
        "POWER_SUPPLY_CURRENT_NOW" | "POWER_SUPPLY_CURRENT_AVG" => "uA",
        "POWER_SUPPLY_VOLTAGE_NOW" => "uV",
        "POWER_SUPPLY_CHARGE_COUNTER"
        | "POWER_SUPPLY_CHARGE_FULL"
        | "POWER_SUPPLY_CHARGE_FULL_DESIGN" => "uAh",
        "POWER_SUPPLY_CYCLE_COUNT" => "cycles",
        "POWER_SUPPLY_TEMP" => "0.1°C",
        "POWER_SUPPLY_HEALTH"
        | "POWER_SUPPLY_STATUS"
        | "POWER_SUPPLY_TECHNOLOGY"
        | "POWER_SUPPLY_TYPE" => "",
        _ => return None,
    })
}

fn supply_from_path_line(line: &str) -> Option<String> {
    let marker = "/sys/class/power_supply/";
    let idx = line.find(marker)?;
    let rest = &line[idx + marker.len()..];
    let end = rest.find(['/', ')', ' ', '\t']).unwrap_or(rest.len());
    let name = rest[..end].trim();
    if name.is_empty() {
        None
    } else {
        Some(bounded(name, 64))
    }
}

/// 从 `dumpstate_board.txt` 提取 `/sys/class/power_supply/` uevent 快照属性（按 supply/key 去重，确定序）。
pub fn parse_power_supply_board(board_text: &str) -> Vec<PowerSupplyProperty> {
    let mut current_supply = String::new();
    let mut out: BTreeMap<(String, String), PowerSupplyProperty> = BTreeMap::new();
    for raw in board_text.lines() {
        let line = raw.trim_end_matches('\r').trim();
        if line.starts_with("------") || line.starts_with("***") || line.starts_with("==") {
            current_supply = supply_from_path_line(line).unwrap_or_default();
            continue;
        }
        if line.contains("/sys/class/power_supply/") {
            if let Some(s) = supply_from_path_line(line) {
                current_supply = s;
            }
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key == "POWER_SUPPLY_NAME" && current_supply.is_empty() {
            current_supply = bounded(val, 64);
            continue;
        }
        let Some(unit) = power_unit(key) else {
            continue;
        };
        if current_supply.is_empty() {
            continue;
        }
        let supply = current_supply.clone();
        out.insert(
            (supply.clone(), key.to_string()),
            PowerSupplyProperty {
                supply,
                key: key.to_string(),
                value: bounded(val, 120),
                unit: unit.to_string(),
            },
        );
        if out.len() >= 300 {
            break;
        }
    }
    out.into_values().collect()
}

/// ZIP 组分类：main / proto / lshal-debug / tombstones / FS / other（互斥且覆盖全部条目）。
pub fn archive_group_for_entry(entry_name: &str, main_entry_name: &str) -> &'static str {
    if entry_name == main_entry_name {
        return "main";
    }
    if entry_name.starts_with("proto/") {
        return "proto";
    }
    if entry_name.starts_with("lshal-debug/") {
        return "lshal-debug";
    }
    if entry_name.starts_with("FS/data/tombstones/") || entry_name.starts_with("tombstones/") {
        return "tombstones";
    }
    if entry_name.starts_with("FS/") {
        return "FS";
    }
    "other"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tombstone_offset_and_fields_exact() {
        // 2026-11-22 01:11:48.175 +0800 = 2026-11-21 17:11:48.175 UTC。
        let txt = "*** *** *** ***\nTimestamp: 2026-11-22 01:11:48.175332754+0800\nProcess uptime: 0s\npid: 2314, ppid: 931, tid: 2739, name: gd_stack_thread  >>> com.google.android.bluetooth <<<\nuid: 1002\nsignal 6 (SIGABRT), code -1 (SI_QUEUE), fault addr --------\nAbort message: 'first line abort detail'\nsecond line must not be included\n";
        let r = parse_tombstone_text("FS/data/tombstones/tombstone_04", txt).unwrap();
        assert_eq!(
            r.timestamp_ms,
            Some(time_stamp_to_ms_in("2026-11-21 17:11:48", "175", "UTC").unwrap())
        );
        assert_eq!(r.pid, Some(2314));
        assert_eq!(r.name, "gd_stack_thread");
        assert_eq!(r.process, "com.google.android.bluetooth");
        assert!(r.signal.starts_with("signal 6 (SIGABRT)"));
        assert_eq!(r.abort_message, "first line abort detail");
        assert!(!r.abort_message.contains("second line"));
        assert_eq!(
            timestamp_with_offset_to_ms("2026-11-22 01:11:48.175+0800"),
            timestamp_with_offset_to_ms("2026-11-21 22:11:48.175+0500")
        );
    }

    #[test]
    fn tombstone_binary_and_pb_filtered() {
        assert!(parse_tombstone_text("FS/data/tombstones/tombstone_00", "abc\0def").is_none());
        assert!(!is_text_tombstone_entry(
            "FS/data/tombstones/tombstone_00.pb"
        ));
        assert!(is_text_tombstone_entry("FS/data/tombstones/tombstone_00"));
    }

    #[test]
    fn board_power_snapshot_units_and_dedup() {
        let board = "------ Power supply property battery (/sys/class/power_supply/battery/uevent) ------\nPOWER_SUPPLY_NAME=battery\nPOWER_SUPPLY_CAPACITY=47\nPOWER_SUPPLY_CURRENT_NOW=164062\nPOWER_SUPPLY_VOLTAGE_NOW=3854687\nPOWER_SUPPLY_CHARGE_COUNTER=1966000\nPOWER_SUPPLY_CYCLE_COUNT=496\nPOWER_SUPPLY_HEALTH=Good\nPOWER_SUPPLY_STATUS=Charging\nPOWER_SUPPLY_TEMP=238\n\n------ Power supply property dc (/sys/class/power_supply/dc/uevent) ------\nPOWER_SUPPLY_NAME=dc\nPOWER_SUPPLY_VOLTAGE_NOW=0\nPOWER_SUPPLY_CURRENT_NOW=0\n";
        let rows = parse_power_supply_board(board);
        let get = |s: &str, k: &str| rows.iter().find(|r| r.supply == s && r.key == k).unwrap();
        assert_eq!(get("battery", "POWER_SUPPLY_CAPACITY").unit, "%");
        assert_eq!(get("battery", "POWER_SUPPLY_CURRENT_NOW").value, "164062");
        assert_eq!(get("battery", "POWER_SUPPLY_CURRENT_NOW").unit, "uA");
        assert_eq!(get("battery", "POWER_SUPPLY_TEMP").unit, "0.1°C");
        assert_eq!(get("dc", "POWER_SUPPLY_VOLTAGE_NOW").value, "0");
        assert_eq!(
            rows.iter()
                .filter(|r| r.key == "POWER_SUPPLY_CAPACITY")
                .count(),
            1
        );
    }

    #[test]
    fn archive_groups_partition() {
        let main = "bugreport-x.txt";
        assert_eq!(archive_group_for_entry(main, main), "main");
        assert_eq!(archive_group_for_entry("proto/x.pb", main), "proto");
        assert_eq!(
            archive_group_for_entry("lshal-debug/a", main),
            "lshal-debug"
        );
        assert_eq!(
            archive_group_for_entry("FS/data/tombstones/tombstone_00.pb", main),
            "tombstones"
        );
        assert_eq!(archive_group_for_entry("FS/data/misc/a", main), "FS");
        assert_eq!(
            archive_group_for_entry("dumpstate_board.txt", main),
            "other"
        );
    }
}
