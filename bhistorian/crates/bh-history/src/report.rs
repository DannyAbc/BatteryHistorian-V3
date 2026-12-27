//! `AnalyzeHistory` 驱动与电平摘要 CSV（M1-2-c）。
//!
//! 锚点：`GO` = `parseutils/parseutils.go`：`AnalysisReport` GO:2973-2984、
//! `levelSummaryDimensions` GO:2994-3034、`printLevelSummaryValue` GO:3036-3054、
//! `levelSummaryCSVString` GO:3056-3068、`BatteryLevelSummariesToCSV` GO:3070-3089、
//! `AnalyzeHistory` GO:3094-3197、`extractLevel` GO:3199-3220、`Dist.csv` GO:711-713。
//!
//! 偏差：Go 侧 `log.Printf`（GO:3060/3135）省略、控制流保留；`duration == 0` 的
//! `levelSummaryCSVString` 返回空串（GO:3059-3062）；`OutputBuffer` 恒空——Go 的
//! `b` 仅在 `analyzeData` 的 OVERFLOW 调试行（GO:2878）被写，而主循环在进入该分支前
//! 已 break、extractLevel 收到的是 `ioutil.Discard`。

use std::collections::HashMap;

use crate::analyze::analyze_history_line;
use crate::csv_parse::{extract_events, Event};
use crate::csv_sink::CsvSink;
use crate::csv_state::CsvState;
use crate::delta::DeltaMapping;
use crate::lex::{parse_history_line, parse_version_line, HistoryEvent};
use crate::state::{
    summarize_active_state, ActivitySummary, DeviceState, FORMAT_BATTERY_LEVEL, FORMAT_TOTAL_TIME,
};
use crate::timeline::fix_timeline;
use crate::types::{Dist, ServiceUID};
use crate::uidmap::PackageUIDMapping;

/// `batteryLevel`（GO:59）。
pub const BATTERY_LEVEL: &str = "Battery Level";

/// `AnalysisReport`（GO:2973-2984）。
#[derive(Debug, Clone, Default)]
pub struct AnalysisReport {
    pub report_version: i32,
    pub summaries: Vec<ActivitySummary>,
    pub timestamps_altered: bool,
    /// Go 侧 `bytes.Buffer b`；本批恒空（见模块注释）。
    pub output_buffer: String,
    pub idx_map: HashMap<String, ServiceUID>,
    pub errs: Vec<String>,
    pub overflow_ms: i64,
    pub time_to_delta: HashMap<String, String>,
}

/// `AnalyzeHistory`（GO:3094-3197）：`csv_writer` 接收 CSV 文本。
pub fn analyze_history(
    csv_writer: &mut String,
    history: &str,
    format: &str,
    pum: &PackageUIDMapping,
    scrub_pii: bool,
) -> AnalysisReport {
    let mut errs: Vec<String> = Vec::new();
    let (h, timestamps_altered) = match fix_timeline(history) {
        Ok((h, changed)) => (h, changed),
        Err(e) => {
            errs.push(e.to_string());
            (Vec::new(), false)
        }
    };

    let mut state = DeviceState::new();
    let mut summary = ActivitySummary::new(format);
    let mut summaries: Vec<ActivitySummary> = Vec::new();
    let mut idx_map: HashMap<String, ServiceUID> = HashMap::new();

    let mut csv_state = CsvState::new(true);
    let mut version: i32 = 0;
    let mut overflow_idx: i64 = -1;
    let mut overflow_ms: i64 = 0;
    let mut delta = DeltaMapping::new();

    for (i, line) in h.iter().enumerate() {
        if matches!(
            parse_history_line(line).map(|p| p.event),
            Some(HistoryEvent::Overflow)
        ) {
            overflow_idx = i as i64;
            // 多个 OVERFLOW 只关心第一个的绘图时刻（GO:3124-3131）。
            overflow_ms = state.current_time;
            break;
        }
        if let Some(v) = parse_version_line(line) {
            match v.version.parse::<i64>() {
                Ok(p) => version = p as i32,
                Err(_) => continue,
            }
        } else if let Err(e) = analyze_history_line(
            &mut csv_state,
            &mut state,
            &mut summary,
            &mut summaries,
            &mut idx_map,
            pum,
            &mut delta,
            line,
            scrub_pii,
        ) {
            if !line.is_empty() {
                errs.push(e);
            }
        }
    }

    if overflow_idx >= 0 {
        // 溢出后的电池等级事件仍需输出（GO:3147-3174）。
        let (es, level_errs) = extract_level(
            &h[(overflow_idx + 1) as usize..],
            state.current_time,
            &mut delta,
        );
        errs.extend(level_errs);
        // 用溢出后首个 Bl 事件的 start 提前结束旧的等级区间（GO:3167-3169）。
        if !es.is_empty() && csv_state.has_event(BATTERY_LEVEL, "") {
            csv_state.end_event(BATTERY_LEVEL, "", es[0].start);
        }
        for e in &es {
            csv_state.print_event(BATTERY_LEVEL, e);
        }
    }

    csv_state.print_all_reset(state.current_time);
    csv_state.print_reboot_event(state.current_time);
    if summary.active {
        summarize_active_state(&mut state, &mut summary, &mut summaries, true, "END");
    }

    if format == FORMAT_BATTERY_LEVEL {
        battery_level_summaries_to_csv(csv_writer, &summaries, true);
    } else if format == FORMAT_TOTAL_TIME {
        csv_writer.push_str(csv_state.output());
    }

    AnalysisReport {
        report_version: version,
        summaries,
        timestamps_altered,
        output_buffer: String::new(),
        idx_map,
        errs,
        overflow_ms,
        time_to_delta: delta.time_to_delta,
    }
}

/// `extractLevel`（GO:3199-3220）：重放溢出后的行，只保留 Bl 事件。
///
/// `idxMap` 在 Go 侧传 `nil`（hsp 行写入会 panic，但溢出后样本不含 hsp）；本实现用
/// 空 map 占位并登记偏差。`analyzeHistoryLine` 的错误全部忽略（GO:3213-3215）。
pub fn extract_level(
    h: &[String],
    cur_ms: i64,
    delta: &mut DeltaMapping,
) -> (Vec<Event>, Vec<String>) {
    let mut csv_state = CsvState::new(false);

    let mut ds = DeviceState::new();
    ds.current_time = cur_ms;

    let mut dummy_summary = ActivitySummary::new(FORMAT_TOTAL_TIME);
    let mut dummy_summaries: Vec<ActivitySummary> = Vec::new();
    let pum = PackageUIDMapping::default();
    let mut idx_map = HashMap::new();

    for line in h {
        let _ = analyze_history_line(
            &mut csv_state,
            &mut ds,
            &mut dummy_summary,
            &mut dummy_summaries,
            &mut idx_map,
            &pum,
            delta,
            line,
            true,
        );
    }
    csv_state.print_all_reset(ds.current_time);

    let (events, errs) = extract_events(csv_state.output(), Some(&[BATTERY_LEVEL]));
    let es = events.get(BATTERY_LEVEL).cloned().unwrap_or_default();
    (es, errs)
}

/// `levelSummaryDimension`（GO:2986-2992）：`hasNumDur` 展开为 `.num`/`.dur`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DimKind {
    StartTime,
    EndTime,
    Duration,
    Reason,
    InitialBatteryLevel,
    FinalBatteryLevel,
    LevelDropPerHour,
    Dist(DistField),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DistField {
    PluggedIn,
    ScreenOn,
    MobileRadioOn,
    WifiOn,
    CpuRunning,
    GpsOn,
    SensorOn,
    WifiScan,
    WifiFullLock,
    WifiRadio,
    WifiRunning,
    WifiMulticastOn,
    AudioOn,
    CameraOn,
    VideoOn,
    LowPowerModeOn,
    FlashlightOn,
    ChargingOn,
    PhoneCall,
    PhoneScan,
    BleScan,
    TotalSync,
}

struct Dim {
    name: &'static str,
    kind: DimKind,
}

const fn dist(name: &'static str, field: DistField) -> Dim {
    Dim {
        name,
        kind: DimKind::Dist(field),
    }
}

/// `levelSummaryDimensions`（GO:2995-3034）：顺序即列顺序。
const LEVEL_SUMMARY_DIMENSIONS: &[Dim] = &[
    Dim {
        name: "StartTime",
        kind: DimKind::StartTime,
    },
    Dim {
        name: "EndTime",
        kind: DimKind::EndTime,
    },
    Dim {
        name: "Duration",
        kind: DimKind::Duration,
    },
    Dim {
        name: "Reason",
        kind: DimKind::Reason,
    },
    Dim {
        name: "InitialBatteryLevel",
        kind: DimKind::InitialBatteryLevel,
    },
    Dim {
        name: "FinalBatteryLevel",
        kind: DimKind::FinalBatteryLevel,
    },
    Dim {
        name: "LevelDropPerHour",
        kind: DimKind::LevelDropPerHour,
    },
    dist("PluggedIn", DistField::PluggedIn),
    dist("ScreenOn", DistField::ScreenOn),
    dist("MobileRadioOn", DistField::MobileRadioOn),
    dist("WifiOn", DistField::WifiOn),
    dist("CPURunning", DistField::CpuRunning),
    dist("GpsOn", DistField::GpsOn),
    dist("SensorOn", DistField::SensorOn),
    dist("WifiScan", DistField::WifiScan),
    dist("WifiFullLock", DistField::WifiFullLock),
    dist("WifiRadio", DistField::WifiRadio),
    dist("WifiRunning", DistField::WifiRunning),
    dist("WifiMulticastOn", DistField::WifiMulticastOn),
    dist("AudioOn", DistField::AudioOn),
    dist("CameraOn", DistField::CameraOn),
    dist("VideoOn", DistField::VideoOn),
    dist("LowPowerModeOn", DistField::LowPowerModeOn),
    dist("FlashlightOn", DistField::FlashlightOn),
    dist("ChargingOn", DistField::ChargingOn),
    dist("PhoneCall", DistField::PhoneCall),
    dist("PhoneScan", DistField::PhoneScan),
    dist("BLEScan", DistField::BleScan),
    dist("TotalSync", DistField::TotalSync),
];

fn dist_of(s: &ActivitySummary, f: DistField) -> Dist {
    match f {
        DistField::PluggedIn => s.plugged_in_summary,
        DistField::ScreenOn => s.screen_on_summary,
        DistField::MobileRadioOn => s.mobile_radio_on_summary,
        DistField::WifiOn => s.wifi_on_summary,
        DistField::CpuRunning => s.cpu_running_summary,
        DistField::GpsOn => s.gps_on_summary,
        DistField::SensorOn => s.sensor_on_summary,
        DistField::WifiScan => s.wifi_scan_summary,
        DistField::WifiFullLock => s.wifi_full_lock_summary,
        DistField::WifiRadio => s.wifi_radio_summary,
        DistField::WifiRunning => s.wifi_running_summary,
        DistField::WifiMulticastOn => s.wifi_multicast_on_summary,
        DistField::AudioOn => s.audio_on_summary,
        DistField::CameraOn => s.camera_on_summary,
        DistField::VideoOn => s.video_on_summary,
        DistField::LowPowerModeOn => s.low_power_mode_on_summary,
        DistField::FlashlightOn => s.flashlight_on_summary,
        DistField::ChargingOn => s.charging_on_summary,
        DistField::PhoneCall => s.phone_call_summary,
        DistField::PhoneScan => s.phone_scan_summary,
        DistField::BleScan => s.ble_scan_summary,
        DistField::TotalSync => s.total_sync_summary,
    }
}

/// `printLevelSummaryValue`（GO:3036-3054）。
fn print_level_summary_value(s: &ActivitySummary, d: &Dim) -> String {
    let duration = s.end_time_ms - s.start_time_ms;
    let level_drop_per_hour =
        (s.initial_battery_level - s.final_battery_level) as f64 / (duration as f64 / 3_600_000.0);
    match d.kind {
        DimKind::Duration => duration.to_string(),
        DimKind::Reason => s.reason.clone(),
        // Go `%f`：六位小数。
        DimKind::LevelDropPerHour => format!("{:.6}", level_drop_per_hour),
        DimKind::StartTime => s.start_time_ms.to_string(),
        DimKind::EndTime => s.end_time_ms.to_string(),
        DimKind::InitialBatteryLevel => s.initial_battery_level.to_string(),
        DimKind::FinalBatteryLevel => s.final_battery_level.to_string(),
        DimKind::Dist(f) => {
            let dist = dist_of(s, f);
            format!("{},{}", dist.num, dist.total_duration)
        }
    }
}

/// `levelSummaryCSVString`（GO:3056-3068）：duration 为 0 时返回空串（log 省略）。
fn level_summary_csv_string(s: &ActivitySummary) -> String {
    let duration = s.end_time_ms - s.start_time_ms;
    if duration == 0 {
        return String::new();
    }
    LEVEL_SUMMARY_DIMENSIONS
        .iter()
        .map(|d| print_level_summary_value(s, d))
        .collect::<Vec<_>>()
        .join(",")
}

/// `BatteryLevelSummariesToCSV`（GO:3070-3089）。
pub fn battery_level_summaries_to_csv(
    buf: &mut String,
    summaries: &[ActivitySummary],
    print_dimensions: bool,
) {
    if print_dimensions {
        let mut dims: Vec<String> = Vec::new();
        for d in LEVEL_SUMMARY_DIMENSIONS {
            match d.kind {
                DimKind::Dist(_) => {
                    dims.push(format!("{}.num", d.name));
                    dims.push(format!("{}.dur", d.name));
                }
                _ => dims.push(d.name.to_string()),
            }
        }
        buf.push_str(&dims.join(","));
        buf.push('\n');
    }
    for s in summaries {
        if s.initial_battery_level > s.final_battery_level {
            let line = level_summary_csv_string(s);
            buf.push_str(&line);
            buf.push('\n');
        }
    }
}
