//! read-time 射频/网络/后台事实面（connectivity_facts）。
//!
//! 解析主 bugreport 原始文本（read-time 投影，不进 bh-checkin canonical）：
//! - SIM／注册／搜网：`DUMP OF SERVICE isub`（mSimState）、`DUMP OF SERVICE telephony.registry`
//!   （mVoiceRegState/mDataRegState/mIsEmergencyOnly/NOT_REG_SEARCHING）、SYSTEM PROPERTIES
//!   `[gsm.sim.state]`／`[persist.radio.multisim.config]`。
//! - phone_scanning 区间：由调用方复用 bh-history-events 派生后传入（本 crate 不依赖该层）。
//! - bluetooth_manager／battery 的 `Bluetooth Battery drain` 控制器口径，与 checkin
//!   `Estimated power use` 的 bluetooth 估算并列（口径注记：设备上报 vs 模型估算，不可混加）。
//! - CHECKIN NETSTATS／USAGESTATS／PROCSTATS 的 UID 流量／前后台时长／进程运行时长 top N。
//!
//! 纯字符串解析；视图可序列化供 v2 面板与 ai-context 有界摘要复用。

use serde::Serialize;

/// 控制器口径 vs 模型估算口径注记。
pub const BT_CALIBER_NOTE_ZH: &str =
    "Bluetooth Battery drain 为设备控制器上报口径（含蓝牙控制器全时段耗电）；checkin Estimated power use \
     的 bluetooth 为模型估算（pwi 口径，按窗口分摊）。二者口径不同，不可相加或互相替代。";

/// read-time 投影口径注记（不进 canonical）。
pub const READTIME_NOTE_ZH: &str =
    "NETSTATS/USAGESTATS/PROCSTATS 为 read-time 投影（直接解析 CHECKIN 段，不进 canonical 投影，v1 冻结不受影响）；\
     流量/时长口径以各自 dumpsys 段为准，与电池统计窗口可能不同。";

/// SIM 状态事实。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SimFacts {
    /// 每槽 SIM 状态（ABSENT/READY/…；isub mSimState 优先，回退 gsm.sim.state）。
    pub slot_states: Vec<String>,
    /// 多卡配置（dsds/…；persist.radio.multisim.config）。
    pub multisim_config: Option<String>,
    /// 状态来源段名。
    pub source: String,
}

/// 单 Phone Id 的注册事实。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RegistrationFacts {
    pub phone_id: String,
    pub voice_reg_state: Option<String>,
    pub data_reg_state: Option<String>,
    pub emergency_only: Option<bool>,
    /// 注册信息含 NOT_REG_SEARCHING（搜网中）。
    pub searching: bool,
}

/// phone_scanning 区间（bh-history-events 派生；ms 为 Unix 毫秒）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScanningInterval {
    pub start_ms: i64,
    pub end_ms: i64,
}

/// scanning 区间汇总。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ScanningSummary {
    pub interval_count: u64,
    pub total_ms: i64,
    /// 占观测窗口比例（window_span_ms 缺失→null）。
    pub ratio: Option<f64>,
    pub intervals: Vec<ScanningInterval>,
    pub intervals_truncated: bool,
}

/// 蓝牙控制器 drain 与 checkin 估算并列。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BluetoothFacts {
    /// 控制器口径 drain mAh（Bluetooth Battery drain）。
    pub controller_drain_mah: Option<f64>,
    pub idle_time_text: Option<String>,
    pub rx_time_text: Option<String>,
    pub tx_time_text: Option<String>,
    /// checkin 模型估算 bluetooth mAh（Estimated power use）。
    pub checkin_estimate_mah: Option<f64>,
}

/// NETSTATS 单上下文（iface/uid/tag）流量汇总。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct NetstatsRow {
    pub iface: String,
    /// uid（-1＝all 聚合）。
    pub uid: i64,
    pub tag: String,
    pub rx_bytes: i64,
    pub tx_bytes: i64,
    pub rx_packets: i64,
    pub tx_packets: i64,
}

/// USAGESTATS 单包前后台时长（In-memory daily stats）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UsageRow {
    pub package: String,
    /// 前台使用时长 ms（totalTimeUsed）。
    pub foreground_ms: i64,
    /// 可见时长 ms（totalTimeVisible）。
    pub visible_ms: i64,
    /// 前台服务时长 ms（totalTimeFS；后台口径）。
    pub foreground_service_ms: i64,
    pub app_launch_count: i64,
}

/// PROCSTATS 单进程运行时长（pkgrun）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProcRow {
    pub package: String,
    pub uid: i64,
    pub process: String,
    pub runtime_ms: i64,
}

/// connectivity_facts read-time 视图。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ConnectivityFactsView {
    pub source_id: String,
    pub sim: SimFacts,
    pub registration: Vec<RegistrationFacts>,
    pub scanning: ScanningSummary,
    pub bluetooth: BluetoothFacts,
    pub netstats: Vec<NetstatsRow>,
    pub netstats_total: u64,
    pub usage: Vec<UsageRow>,
    pub usage_total: u64,
    pub procstats: Vec<ProcRow>,
    pub procstats_total: u64,
    pub notes: Vec<String>,
}

const MAX_SCAN_INTERVALS: usize = 500;
const MAX_USAGE: usize = 200;
const MAX_PROC: usize = 200;

/// 提取 `------ CHECKIN <NAME> (...) ------` 到对应 duration _footer 之间的行。
fn checkin_section<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let header_needle = format!("CHECKIN {name} ");
    let footer_needle = format!("was the duration of 'CHECKIN {name}'");
    let mut out = Vec::new();
    let mut in_sec = false;
    for line in text.lines() {
        if !in_sec {
            if line.starts_with("------") && line.contains(&header_needle) {
                in_sec = true;
            }
            continue;
        }
        if line.starts_with("------") && line.contains(&footer_needle) {
            break;
        }
        out.push(line);
    }
    out
}

/// 提取 `DUMP OF SERVICE <name>:` 到下一个 `DUMP OF SERVICE` 之间的行。
fn dump_section<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let needle = format!("DUMP OF SERVICE {name}:");
    let mut out = Vec::new();
    let mut in_sec = false;
    for line in text.lines() {
        if line.starts_with("DUMP OF SERVICE ") {
            if in_sec {
                break;
            }
            if line.trim_start().starts_with(&needle) {
                in_sec = true;
            }
            continue;
        }
        if in_sec {
            out.push(line);
        }
    }
    out
}

fn extract_prop(text: &str, key: &str) -> Option<String> {
    let needle = format!("[{key}]:");
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix(&needle) {
            let rest = rest.trim();
            if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                return Some(inner.to_string());
            }
        }
    }
    None
}

fn parse_sim(text: &str, sim: &mut SimFacts) {
    let isub = dump_section(text, "isub");
    let mut slots: Vec<(usize, String)> = Vec::new();
    for line in &isub {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("mSimState[") {
            if let Some((idx, val)) = rest.split_once("]=") {
                if let Ok(i) = idx.parse::<usize>() {
                    slots.push((i, val.trim().to_string()));
                }
            }
        }
    }
    if !slots.is_empty() {
        slots.sort_by_key(|(i, _)| *i);
        sim.slot_states = slots.into_iter().map(|(_, s)| s).collect();
        sim.source = "isub mSimState".to_string();
    } else if let Some(v) = extract_prop(text, "gsm.sim.state") {
        sim.slot_states = v.split(',').map(|s| s.trim().to_string()).collect();
        sim.source = "SYSTEM PROPERTIES gsm.sim.state".to_string();
    }
    sim.multisim_config = extract_prop(text, "persist.radio.multisim.config");
}

/// 从 `key=value` 串提取值（到 ',' / '}' / 空白止）。
fn field_value(line: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let pos = line.find(&needle)? + needle.len();
    let rest = &line[pos..];
    let end = rest
        .find([',', '}', ' '])
        .unwrap_or(rest.len());
    Some(rest[..end].trim().to_string())
}

fn parse_registration(text: &str, reg: &mut Vec<RegistrationFacts>) {
    let section = dump_section(text, "telephony.registry");
    let mut cur: Option<RegistrationFacts> = None;
    for line in &section {
        let t = line.trim();
        if let Some(id) = t.strip_prefix("Phone Id=") {
            if let Some(prev) = cur.take() {
                reg.push(prev);
            }
            cur = Some(RegistrationFacts {
                phone_id: id.trim().to_string(),
                ..Default::default()
            });
            continue;
        }
        let Some(c) = cur.as_mut() else { continue };
        if t.contains("mVoiceRegState=") {
            c.voice_reg_state = field_value(t, "mVoiceRegState");
        }
        if t.contains("mDataRegState=") {
            c.data_reg_state = field_value(t, "mDataRegState");
        }
        if t.contains("mIsEmergencyOnly=") {
            c.emergency_only = field_value(t, "mIsEmergencyOnly").map(|v| v == "true");
        }
        if t.contains("NOT_REG_SEARCHING") {
            c.searching = true;
        }
    }
    if let Some(prev) = cur.take() {
        reg.push(prev);
    }
}

fn parse_bluetooth(text: &str, bt: &mut BluetoothFacts) {
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Bluetooth Battery drain:") {
            let num = rest
                .trim()
                .strip_suffix("mAh")
                .unwrap_or(rest.trim())
                .trim()
                .parse::<f64>()
                .ok();
            if num.is_some() {
                bt.controller_drain_mah = num;
            }
        } else if let Some(rest) = t.strip_prefix("Bluetooth Idle time:") {
            bt.idle_time_text = Some(rest.trim().to_string());
        } else if let Some(rest) = t.strip_prefix("Bluetooth Rx time:") {
            bt.rx_time_text = Some(rest.trim().to_string());
        } else if let Some(rest) = t.strip_prefix("Bluetooth Tx time:") {
            bt.tx_time_text = Some(rest.trim().to_string());
        } else if let Some(rest) = t.strip_prefix("bluetooth:") {
            // checkin Estimated power use 的 bluetooth 估算行（`bluetooth: 25.7 apps: …`）。
            if bt.checkin_estimate_mah.is_none() {
                bt.checkin_estimate_mah = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<f64>().ok());
            }
        }
    }
}

fn parse_netstats(text: &str, rows: &mut Vec<NetstatsRow>, total: &mut u64) {
    let section = checkin_section(text, "NETSTATS");
    let mut cur: Option<NetstatsRow> = None;
    for line in section {
        let t = line.trim();
        let parts: Vec<&str> = t.split(',').collect();
        match parts.first().copied() {
            Some("c") if parts.len() >= 4 => {
                if let Some(prev) = cur.take() {
                    rows.push(prev);
                }
                cur = Some(NetstatsRow {
                    iface: parts[1].trim().to_string(),
                    uid: parts[2].trim().parse().unwrap_or(-1),
                    tag: parts[3].trim().to_string(),
                    ..Default::default()
                });
            }
            Some("b") if parts.len() >= 6 => {
                if let Some(c) = cur.as_mut() {
                    c.rx_bytes += parts[2].trim().parse::<i64>().unwrap_or(0);
                    c.rx_packets += parts[3].trim().parse::<i64>().unwrap_or(0);
                    c.tx_bytes += parts[4].trim().parse::<i64>().unwrap_or(0);
                    c.tx_packets += parts[5].trim().parse::<i64>().unwrap_or(0);
                }
            }
            _ => {}
        }
    }
    if let Some(prev) = cur.take() {
        rows.push(prev);
    }
    *total = rows.len() as u64;
    rows.sort_by(|a, b| {
        (b.rx_bytes + b.tx_bytes)
            .cmp(&(a.rx_bytes + a.tx_bytes))
            .then_with(|| a.iface.cmp(&b.iface))
            .then_with(|| a.uid.cmp(&b.uid))
    });
}

fn parse_usage(text: &str, rows: &mut Vec<UsageRow>, total: &mut u64) {
    let section = checkin_section(text, "USAGESTATS");
    for line in section {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("package=") else {
            continue;
        };
        let mut toks = rest.split_whitespace();
        let Some(pkg) = toks.next() else { continue };
        let mut row = UsageRow {
            package: pkg.to_string(),
            ..Default::default()
        };
        for tok in toks {
            if let Some((k, v)) = tok.split_once('=') {
                let n = v.parse::<i64>().unwrap_or(0);
                match k {
                    "totalTimeUsed" => row.foreground_ms = n,
                    "totalTimeVisible" => row.visible_ms = n,
                    "totalTimeFS" => row.foreground_service_ms = n,
                    "appLaunchCount" => row.app_launch_count = n,
                    _ => {}
                }
            }
        }
        rows.push(row);
    }
    *total = rows.len() as u64;
    rows.sort_by(|a, b| {
        b.foreground_ms
            .cmp(&a.foreground_ms)
            .then_with(|| b.foreground_service_ms.cmp(&a.foreground_service_ms))
            .then_with(|| a.package.cmp(&b.package))
    });
    rows.truncate(MAX_USAGE);
}

fn parse_procstats(text: &str, rows: &mut Vec<ProcRow>, total: &mut u64) {
    let section = checkin_section(text, "PROCSTATS");
    for line in section {
        let t = line.trim();
        let parts: Vec<&str> = t.split(',').collect();
        if parts.first().copied() != Some("pkgrun") || parts.len() < 6 {
            continue;
        }
        let pkg = parts[1].trim().to_string();
        let uid = parts[2].trim().parse().unwrap_or(0);
        let proc = parts[4].trim();
        let runtime_ms = parts[5].trim().parse().unwrap_or(0);
        rows.push(ProcRow {
            process: if proc.is_empty() { pkg.clone() } else { proc.to_string() },
            package: pkg,
            uid,
            runtime_ms,
        });
    }
    *total = rows.len() as u64;
    rows.sort_by(|a, b| {
        b.runtime_ms
            .cmp(&a.runtime_ms)
            .then_with(|| a.package.cmp(&b.package))
            .then_with(|| a.process.cmp(&b.process))
    });
    rows.truncate(MAX_PROC);
}

/// 由主 bugreport 原始文本构建 connectivity_facts 视图。
/// `scanning`／`window_span_ms` 由调用方复用 bh-history-events 派生后传入。
pub fn build_view(
    text: &str,
    source_id: &str,
    scanning: Vec<ScanningInterval>,
    window_span_ms: Option<i64>,
) -> ConnectivityFactsView {
    let mut view = ConnectivityFactsView {
        source_id: source_id.to_string(),
        notes: vec![BT_CALIBER_NOTE_ZH.to_string(), READTIME_NOTE_ZH.to_string()],
        ..Default::default()
    };
    parse_sim(text, &mut view.sim);
    parse_registration(text, &mut view.registration);
    parse_bluetooth(text, &mut view.bluetooth);
    parse_netstats(text, &mut view.netstats, &mut view.netstats_total);
    parse_usage(text, &mut view.usage, &mut view.usage_total);
    parse_procstats(text, &mut view.procstats, &mut view.procstats_total);

    let interval_count = scanning.len() as u64;
    let total_ms: i64 = scanning.iter().map(|s| (s.end_ms - s.start_ms).max(0)).sum();
    let ratio = window_span_ms
        .filter(|w| *w > 0)
        .map(|w| total_ms as f64 / w as f64);
    let mut intervals = scanning;
    let truncated = intervals.len() > MAX_SCAN_INTERVALS;
    intervals.truncate(MAX_SCAN_INTERVALS);
    view.scanning = ScanningSummary {
        interval_count,
        total_ms,
        ratio,
        intervals,
        intervals_truncated: truncated,
    };
    view
}

/// 视图是否含可展示事实。
pub fn has_facts(v: &ConnectivityFactsView) -> bool {
    !v.sim.slot_states.is_empty()
        || !v.registration.is_empty()
        || v.scanning.interval_count > 0
        || v.bluetooth.controller_drain_mah.is_some()
        || v.netstats_total > 0
        || v.usage_total > 0
        || v.procstats_total > 0
}

/// ai-context 有界摘要（各表 top N；scanning 仅汇总不嵌逐段区间）。
pub fn ai_summary(v: &ConnectivityFactsView, top_n: usize) -> serde_json::Value {
    serde_json::json!({
        "face": "connectivity-facts/v1",
        "source_mode": "read-time",
        "source_id": v.source_id,
        "sim": v.sim,
        "registration": v.registration,
        "scanning": {
            "interval_count": v.scanning.interval_count,
            "total_ms": v.scanning.total_ms,
            "ratio": v.scanning.ratio,
        },
        "bluetooth": {
            "controller_drain_mah": v.bluetooth.controller_drain_mah,
            "checkin_estimate_mah": v.bluetooth.checkin_estimate_mah,
        },
        "netstats_total": v.netstats_total,
        "netstats_top": v.netstats.iter().take(top_n).collect::<Vec<_>>(),
        "usage_total": v.usage_total,
        "usage_top": v.usage.iter().take(top_n).collect::<Vec<_>>(),
        "procstats_total": v.procstats_total,
        "procstats_top": v.procstats.iter().take(top_n).collect::<Vec<_>>(),
        "notes": v.notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNTH: &str = "\
DUMP OF SERVICE isub:
mSimState[0]=ABSENT
mSimState[1]=READY
DUMP OF SERVICE telephony.registry:
last known state:
  Phone Id=0
    mServiceState={mVoiceRegState=1(OUT_OF_SERVICE), mDataRegState=1(OUT_OF_SERVICE), mIsEmergencyOnly=true, mNetworkRegistrationInfos=[NetworkRegistrationInfo{ registrationState=NOT_REG_SEARCHING }]}
  Phone Id=1
    mServiceState={mVoiceRegState=0(IN_SERVICE), mDataRegState=0(IN_SERVICE), mIsEmergencyOnly=false, mNetworkRegistrationInfos=[NetworkRegistrationInfo{ registrationState=REG_HOME }]}
DUMP OF SERVICE bluetooth_manager:
  Bluetooth Idle time:   1d 0h 8m 29s 638ms (55.4%)
  Bluetooth Rx time:     32s 757ms (0.0%)
  Bluetooth Tx time:     14s 695ms (0.0%)
  Bluetooth Battery drain: 163mAh
    bluetooth: 25.7 apps: 0.169
SYSTEM PROPERTIES
[gsm.sim.state]: [ABSENT,READY]
[persist.radio.multisim.config]: [dsds]
------ CHECKIN NETSTATS (/system/bin/dumpsys -T 30000 netstats --checkin) ------
v1,1798773630,1798860030
xt
c,wifi,-1,all,0
d,3600
b,1798808400,19376673,17618,1948764,11210,0
b,1798812000,115696,438,444687,613,0
c,rmnet0,10123,all,0
b,1798808400,5000,10,2000,5,0
------ 0.021s was the duration of 'CHECKIN NETSTATS' ------
------ CHECKIN USAGESTATS (/system/bin/dumpsys -T 30000 usagestats -c) ------
user=0
  In-memory daily stats
      package=com.milink.service totalTimeUsed=3119 lastTimeUsed=1 totalTimeVisible=3532 lastTimeVisible=1 totalTimeFS=37502 lastTimeFS=1 appLaunchCount=1
      package=com.xiaomi.account totalTimeUsed=3204 lastTimeUsed=1 totalTimeVisible=4327 lastTimeVisible=1 totalTimeFS=0 lastTimeFS=0 appLaunchCount=2
      package=com.zero totalTimeUsed=0 lastTimeUsed=0 totalTimeVisible=0 lastTimeVisible=0 totalTimeFS=0 lastTimeFS=0 appLaunchCount=0
------ 0.026s was the duration of 'CHECKIN USAGESTATS' ------
------ CHECKIN PROCSTATS (/system/bin/dumpsys -T 30000 procstats -c) ------
vers,5
pkgrun,com.xiaomi.cameramind,6120,1,,26150642,47:0:15045
pkgrun,com.android.providers.telephony,1001,37,com.android.phone,26155462,14:0:16447
pkgproc,com.xiaomi.cameramind,6120,1,,1np:925923
------ 0.053s was the duration of 'CHECKIN PROCSTATS' ------
";

    #[test]
    fn parses_sim_absent_and_registration_searching() {
        let v = build_view(SYNTH, "src", vec![], None);
        assert_eq!(v.sim.slot_states, vec!["ABSENT", "READY"]);
        assert_eq!(v.sim.multisim_config.as_deref(), Some("dsds"));
        assert_eq!(v.sim.source, "isub mSimState");
        assert_eq!(v.registration.len(), 2);
        assert_eq!(v.registration[0].phone_id, "0");
        assert_eq!(
            v.registration[0].voice_reg_state.as_deref(),
            Some("1(OUT_OF_SERVICE)")
        );
        assert_eq!(v.registration[0].emergency_only, Some(true));
        assert!(v.registration[0].searching);
        assert!(!v.registration[1].searching);
        assert_eq!(v.registration[1].emergency_only, Some(false));
    }

    #[test]
    fn sim_fallback_to_gsm_prop_when_no_isub() {
        let text = "[gsm.sim.state]: [ABSENT,ABSENT]\n[persist.radio.multisim.config]: [dsds]\n";
        let v = build_view(text, "src", vec![], None);
        assert_eq!(v.sim.slot_states, vec!["ABSENT", "ABSENT"]);
        assert_eq!(v.sim.source, "SYSTEM PROPERTIES gsm.sim.state");
    }

    #[test]
    fn bluetooth_controller_and_checkin_estimate_side_by_side() {
        let v = build_view(SYNTH, "src", vec![], None);
        assert_eq!(v.bluetooth.controller_drain_mah, Some(163.0));
        assert_eq!(v.bluetooth.checkin_estimate_mah, Some(25.7));
        assert!(v.bluetooth.idle_time_text.is_some());
    }

    #[test]
    fn netstats_aggregates_per_context() {
        let v = build_view(SYNTH, "src", vec![], None);
        assert_eq!(v.netstats_total, 2);
        // wifi 聚合最大（rx+tx）。
        assert_eq!(v.netstats[0].iface, "wifi");
        assert_eq!(v.netstats[0].uid, -1);
        assert_eq!(v.netstats[0].rx_bytes, 19376673 + 115696);
        assert_eq!(v.netstats[0].tx_bytes, 1948764 + 444687);
        let rmnet = v.netstats.iter().find(|r| r.iface == "rmnet0").unwrap();
        assert_eq!(rmnet.uid, 10123);
        assert_eq!(rmnet.rx_bytes, 5000);
        assert_eq!(rmnet.tx_bytes, 2000);
    }

    #[test]
    fn usage_top_n_by_foreground_time() {
        let v = build_view(SYNTH, "src", vec![], None);
        assert_eq!(v.usage_total, 3);
        assert_eq!(v.usage[0].package, "com.xiaomi.account");
        assert_eq!(v.usage[0].foreground_ms, 3204);
        assert_eq!(v.usage[1].package, "com.milink.service");
        assert_eq!(v.usage[1].foreground_service_ms, 37502);
        assert_eq!(v.usage[1].app_launch_count, 1);
    }

    #[test]
    fn procstats_top_n_by_runtime() {
        let v = build_view(SYNTH, "src", vec![], None);
        assert_eq!(v.procstats_total, 2);
        assert_eq!(v.procstats[0].package, "com.android.providers.telephony");
        assert_eq!(v.procstats[0].runtime_ms, 26155462);
        assert_eq!(v.procstats[0].process, "com.android.phone");
        assert_eq!(v.procstats[1].process, "com.xiaomi.cameramind");
    }

    #[test]
    fn scanning_ratio_uses_window_span() {
        let intervals = vec![
            ScanningInterval { start_ms: 0, end_ms: 1000 },
            ScanningInterval { start_ms: 2000, end_ms: 4000 },
        ];
        let v = build_view(SYNTH, "src", intervals, Some(10000));
        assert_eq!(v.scanning.interval_count, 2);
        assert_eq!(v.scanning.total_ms, 3000);
        assert_eq!(v.scanning.ratio, Some(0.3));
        let no_win = build_view(SYNTH, "src", vec![], None);
        assert_eq!(no_win.scanning.ratio, None);
    }

    #[test]
    fn empty_input_safe_and_has_facts_gate() {
        let v = build_view("", "src", vec![], None);
        assert!(!has_facts(&v));
        assert!(has_facts(&build_view(SYNTH, "src", vec![], None)));
    }

    #[test]
    fn ai_summary_is_bounded() {
        let v = build_view(SYNTH, "src", vec![], Some(10000));
        let j = ai_summary(&v, 1);
        assert_eq!(j["face"], "connectivity-facts/v1");
        assert_eq!(j["netstats_total"], 2);
        assert_eq!(j["netstats_top"].as_array().unwrap().len(), 1);
        assert_eq!(j["usage_top"].as_array().unwrap().len(), 1);
        assert_eq!(j["procstats_top"].as_array().unwrap().len(), 1);
        assert!(j["scanning"].get("intervals").is_none());
        assert_eq!(j["bluetooth"]["controller_drain_mah"], 163.0);
    }
}
