//! 官方 History Stats（`presenter.Data` / `templates/history.html`）的纯函数投影。
//!
//! 输入为 `bh_history::analyze_history(..., FORMAT_TOTAL_TIME, &upm, false)` 的
//! `summaries`（scrub=false）与 epoch ms -> Go `time.Time.String()` 的格式化闭包。

use bh_history::{ActivitySummary, Dist};
use std::collections::HashMap;

use crate::bh_report_model::{
    go_duration_string_ms, BhHistoryData, BhHistoryOverview, BhHistorySummary, BhRow, BhSection,
    BhSectionKind, BhSidebarItem, BhSubBlock, BhTable,
};

const DEVICE_STATE_NAMES: [&str; 19] = [
    "ScreenOn",
    "CPURunning",
    "TotalSync",
    "RadioOn",
    "PhoneCall",
    "GpsOn",
    "WifiFullLock",
    "WifiScan",
    "WifiMulticastOn",
    "WifiOn",
    "WifiRunning",
    "WifiRadio",
    "PhoneScan",
    "SensorOn",
    "PluggedIn",
    "FlashlightOn",
    "PowerSaveModeOn",
    "AudioOn ",
    "VideoOn",
];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const DEVICE_STATE_HEADER_TITLES: [&str; 7] = [
    "",
    "name of device state",
    "average frequency",
    "average duration",
    "total count for each state",
    "total duration for each state",
    "max duration for each state",
];

const STANDARD_HEADERS: [&str; 7] = [
    "ID",
    "Name",
    "Count / Hr",
    "Seconds / Hr",
    "Total Num",
    "Total Duration",
    "Max Duration",
];

const STANDARD_HEADER_CLASSES: [&str; 7] = ["", "", "", "", "", "duration", "duration"];

const STANDARD_HEADER_TITLES: [&str; 7] = [
    "",
    "Name of each entry in the summary",
    "Average frequency",
    "Average duration",
    "Total count for each entry",
    "Total duration for each entry",
    "Max duration for each entry",
];

const SHORT_HEADERS: [&str; 4] = ["ID", "Name", "Count / Hr", "Total Num"];

const SHORT_HEADER_TITLES: [&str; 4] = [
    "",
    "Name of each entry in the summary",
    "Average frequency",
    "Total count for each entry",
];

const WAKEUP_HIST_HEADER: &str = "Show Count vs Time";
const WAKEUP_HIST_TITLE: &str = "Opens histogram of count vs time for the wakeup reason";

fn go_duration_hours(ms: i64) -> f64 {
    // Go: time.Duration(ms) * time.Millisecond -> ns; Duration.Hours() = float64(ns)/3_600_000_000_000
    let ns = (ms as f64) * 1_000_000.0;
    ns / 3_600_000_000_000.0
}

fn go_duration_seconds(ms: i64) -> f64 {
    // Go: Duration.Seconds() = float64(ns)/1_000_000_000
    let ns = (ms as f64) * 1_000_000.0;
    ns / 1_000_000_000.0
}

fn fixed2(v: f64) -> String {
    format!("{v:.2}")
}

fn num_rate(num: i32, hours: f64) -> String {
    fixed2(num as f64 / hours)
}

fn sec_rate(ms: i64, hours: f64) -> String {
    fixed2(go_duration_seconds(ms) / hours)
}

fn month_name(month: u32) -> &'static str {
    MONTHS
        .get((month as usize).wrapping_sub(1))
        .copied()
        .unwrap_or("Jan")
}

fn option_text(index: usize, start_text: &str, end_text: &str) -> String {
    let start_hm = start_text.get(11..16).unwrap_or("00:00");
    let end_hm = end_text.get(11..16).unwrap_or("00:00");
    let month: u32 = end_text.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(1);
    let day: u32 = end_text
        .get(8..10)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    format!(
        "Summary {index}, {start_hm}-{end_hm}, {} {day}",
        month_name(month)
    )
}

fn dist_row(id: usize, name: &str, d: &Dist, hours: f64, with_durations: bool) -> Vec<String> {
    let mut cells = vec![id.to_string(), name.to_string(), num_rate(d.num, hours)];
    if with_durations {
        cells.push(sec_rate(d.total_duration, hours));
    }
    cells.push(d.num.to_string());
    if with_durations {
        cells.push(go_duration_string_ms(d.total_duration));
        cells.push(go_duration_string_ms(d.max_duration));
    }
    cells
}

fn device_state_table(s: &ActivitySummary, hours: f64) -> BhTable {
    let dists: [&Dist; 19] = [
        &s.screen_on_summary,
        &s.cpu_running_summary,
        &s.total_sync_summary,
        &s.mobile_radio_on_summary,
        &s.phone_call_summary,
        &s.gps_on_summary,
        &s.wifi_full_lock_summary,
        &s.wifi_scan_summary,
        &s.wifi_multicast_on_summary,
        &s.wifi_on_summary,
        &s.wifi_running_summary,
        &s.wifi_radio_summary,
        &s.phone_scan_summary,
        &s.sensor_on_summary,
        &s.plugged_in_summary,
        &s.flashlight_on_summary,
        &s.low_power_mode_on_summary,
        &s.audio_on_summary,
        &s.video_on_summary,
    ];
    let rows = dists
        .iter()
        .enumerate()
        .map(|(i, d)| BhRow::new(dist_row(i, DEVICE_STATE_NAMES[i], d, hours, true)))
        .collect();
    BhTable {
        id: "nocheckin".to_string(),
        classes: vec!["summary-content".to_string(), "to-datatable".to_string()],
        headers: STANDARD_HEADERS.iter().map(|s| s.to_string()).collect(),
        header_classes: STANDARD_HEADER_CLASSES
            .iter()
            .map(|s| s.to_string())
            .collect(),
        header_titles: DEVICE_STATE_HEADER_TITLES
            .iter()
            .map(|s| s.to_string())
            .collect(),
        rows,
        page_size: 5,
        ..BhTable::default()
    }
}

fn power_states_section(idx: usize, s: &ActivitySummary) -> Option<BhSection> {
    if s.power_state_overall_summary.is_empty() {
        return None;
    }
    let mut entries: Vec<(&String, &bh_history::PowerState)> =
        s.power_state_overall_summary.iter().collect();
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let blocks = entries
        .into_iter()
        .map(|(_, ps)| {
            let heading = format!(
                "Level {}: {} -- {} times, {} total",
                ps.level,
                ps.name,
                ps.count,
                go_duration_string_ms(ps.time)
            );
            if ps.voters.is_empty() {
                BhSubBlock {
                    heading,
                    table: None,
                    text: "No voters".to_string(),
                }
            } else {
                let rows = ps
                    .voters
                    .iter()
                    .map(|v| {
                        BhRow::new(vec![
                            v.name.clone(),
                            v.count.to_string(),
                            go_duration_string_ms(v.time),
                        ])
                    })
                    .collect();
                let table = BhTable {
                    classes: vec!["to-datatable".to_string()],
                    headers: vec![
                        "Voter name".to_string(),
                        "Total Count".to_string(),
                        "Total Duration".to_string(),
                    ],
                    rows,
                    page_size: 5,
                    ..BhTable::default()
                };
                BhSubBlock {
                    heading,
                    table: Some(table),
                    text: String::new(),
                }
            }
        })
        .collect();
    Some(BhSection {
        id: format!("bh-h{idx}-power-states"),
        official_id: format!("power-states-{idx}"),
        title: "Low Power States:".to_string(),
        kind: BhSectionKind::PowerStates,
        blocks,
        ..BhSection::default()
    })
}

fn sorted_stats(map: &HashMap<String, Dist>) -> Vec<(&String, &Dist)> {
    let mut items: Vec<(&String, &Dist)> =
        map.iter().filter(|(_, d)| d.total_duration > 0).collect();
    items.sort_by(|a, b| {
        b.1.total_duration
            .cmp(&a.1.total_duration)
            .then_with(|| b.1.num.cmp(&a.1.num))
            .then_with(|| a.0.as_bytes().cmp(b.0.as_bytes()))
    });
    items
}

fn breakdown_section(
    idx: usize,
    metric: &str,
    map: &HashMap<String, Dist>,
    hours: f64,
) -> Option<BhSection> {
    let stats = sorted_stats(map);
    if stats.is_empty() {
        return None;
    }
    let short = metric == "FirstWakelockAfterSuspend" || metric == "DetailedWakelockSummary";
    let wakeup = metric == "WakeupReasonSummary";

    let mut headers: Vec<String> = if short {
        SHORT_HEADERS.iter().map(|s| s.to_string()).collect()
    } else {
        STANDARD_HEADERS.iter().map(|s| s.to_string()).collect()
    };
    let mut header_classes: Vec<String> = if short {
        vec![String::new(); SHORT_HEADERS.len()]
    } else {
        STANDARD_HEADER_CLASSES
            .iter()
            .map(|s| s.to_string())
            .collect()
    };
    let mut header_titles: Vec<String> = if short {
        SHORT_HEADER_TITLES.iter().map(|s| s.to_string()).collect()
    } else {
        STANDARD_HEADER_TITLES
            .iter()
            .map(|s| s.to_string())
            .collect()
    };
    if wakeup {
        headers.push(WAKEUP_HIST_HEADER.to_string());
        header_classes.push(String::new());
        header_titles.push(WAKEUP_HIST_TITLE.to_string());
    }

    let rows = stats
        .iter()
        .enumerate()
        .map(|(i, (name, d))| {
            let mut cells = dist_row(i, name, d, hours, !short);
            let mut row = BhRow::new(Vec::new());
            if wakeup {
                cells.push(String::new());
                row.hist_cols = vec![7];
            }
            row.cells = cells;
            row
        })
        .collect();

    let table = BhTable {
        id: "nocheckin".to_string(),
        classes: vec!["summary-content".to_string(), "to-datatable".to_string()],
        headers,
        header_classes,
        header_titles,
        rows,
        page_size: 5,
        ..BhTable::default()
    };
    Some(BhSection {
        id: format!("bh-h{idx}-bd-{metric}"),
        official_id: metric.to_string(),
        title: format!("{metric}:"),
        kind: BhSectionKind::Inline,
        tables: vec![table],
        ..BhSection::default()
    })
}

fn breakdown_sections(idx: usize, s: &ActivitySummary, hours: f64) -> Vec<BhSection> {
    let specs: [(&str, &HashMap<String, Dist>); 14] = [
        ("DataConnectionSummary", &s.data_connection_summary),
        ("ConnectivitySummary", &s.connectivity_summary),
        ("PerAppSyncSummary", &s.per_app_sync_summary),
        ("WakeupReasonSummary", &s.wakeup_reason_summary),
        ("FirstWakelockAfterSuspend", &s.wake_lock_summary),
        ("DetailedWakelockSummary", &s.wake_lock_detailed_summary),
        ("ForegroundProcessSummary", &s.foreground_process_summary),
        ("PhoneStateSummary", &s.phone_state_summary),
        ("ScheduledJobSummary", &s.scheduled_job_summary),
        ("WifiSupplicantSummary", &s.wifi_suppl_summary),
        (
            "PhoneSignalStrengthSummary",
            &s.phone_signal_strength_summary,
        ),
        ("WifiSignalStrengthSummary", &s.wifi_signal_strength_summary),
        ("TopApplicationSummary", &s.top_application_summary),
        ("DozeModeSummary", &s.idle_mode_summary),
    ];
    specs
        .iter()
        .filter_map(|(metric, map)| breakdown_section(idx, metric, map, hours))
        .collect()
}

fn sidebar_text(title: &str) -> String {
    title.strip_suffix(':').unwrap_or(title).to_string()
}

/// 将 `bh_history::analyze_history(..., FORMAT_TOTAL_TIME, &upm, false)` 的 summaries
/// 按官方 `presenter.Data` / `history.html` 投影为 BH History Stats 数据。
pub fn build_history_data<F: Fn(i64) -> String>(
    summaries: &[ActivitySummary],
    go_time_fmt: F,
) -> BhHistoryData {
    let mut out = Vec::new();
    for s in summaries {
        if s.initial_battery_level == s.final_battery_level {
            continue;
        }
        let dur_ms = s.end_time_ms - s.start_time_ms;
        if dur_ms == 0 {
            continue;
        }
        let idx = out.len();
        let hours = go_duration_hours(dur_ms);
        let level_drop = s.initial_battery_level - s.final_battery_level;
        let start_text = go_time_fmt(s.start_time_ms);
        let end_text = go_time_fmt(s.end_time_ms);
        let overview = BhHistoryOverview {
            index: idx,
            level_drop,
            rate_text: fixed2(level_drop as f64 / hours),
            duration_text: go_duration_string_ms(dur_ms),
            option_text: option_text(idx, &start_text, &end_text),
            start_text,
            end_text,
        };

        let mut sections = Vec::new();
        sections.push(BhSection {
            id: format!("bh-h{idx}-device-state"),
            official_id: "DeviceStateSummary".to_string(),
            title: "Device State Summary:".to_string(),
            kind: BhSectionKind::Summary,
            tables: vec![device_state_table(s, hours)],
            ..BhSection::default()
        });
        if let Some(ps) = power_states_section(idx, s) {
            sections.push(ps);
        }
        sections.extend(breakdown_sections(idx, s, hours));

        let sidebar = sections
            .iter()
            .map(|sec| BhSidebarItem {
                section_id: sec.id.clone(),
                text: sidebar_text(&sec.title),
                visible: true,
            })
            .collect();

        out.push(BhHistorySummary {
            index: idx,
            overview,
            sections,
            sidebar,
        });
    }
    BhHistoryData {
        count: out.len(),
        summaries: out,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::field_reassign_with_default)]
    use super::*;
    use bh_history::{ActivitySummary, Dist, PowerState, Voter, FORMAT_TOTAL_TIME};

    fn fmt_stub(ms: i64) -> String {
        // 固定 UTC+8 的最小 Go time 字符串（仅本单测输入）。
        let secs = ms.div_euclid(1000) + 8 * 3600;
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        let (y, mo, d) = civil_from_days(days);
        format!(
            "{y:04}-{mo:02}-{d:02} {:02}:{:02}:{:02} +0800 CST",
            rem / 3600,
            (rem % 3600) / 60,
            rem % 60
        )
    }

    fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (if m <= 2 { y + 1 } else { y }, m, d)
    }

    fn summary(start_ms: i64, end_ms: i64, init: i64, fin: i64) -> ActivitySummary {
        let mut s = ActivitySummary::new(FORMAT_TOTAL_TIME);
        s.start_time_ms = start_ms;
        s.end_time_ms = end_ms;
        s.initial_battery_level = init;
        s.final_battery_level = fin;
        s
    }

    fn ms_of(y: i64, mo: u32, d: u32, h: i64, mi: i64, sec: i64) -> i64 {
        let days = days_from_civil(y, mo, d);
        ((days * 86_400 + h * 3600 + mi * 60 + sec) - 8 * 3600) * 1000
    }

    fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = (y - era * 400) as u64;
        let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
        let doy = (153 * mp + 2) / 5 + d as u64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe as i64 - 719_468
    }

    #[test]
    fn filters_equal_levels_and_zero_duration() {
        let mut same = summary(0, 3_600_000, 80, 80);
        same.screen_on_summary = Dist {
            num: 1,
            total_duration: 1000,
            max_duration: 1000,
        };
        let mut zero = summary(0, 0, 80, 70);
        zero.screen_on_summary = Dist {
            num: 1,
            total_duration: 1000,
            max_duration: 1000,
        };
        let kept = summary(0, 3_600_000, 80, 79);
        let data = build_history_data(&[same, zero, kept], fmt_stub);
        assert_eq!(data.count, 1);
        assert_eq!(data.summaries.len(), 1);
        assert_eq!(data.summaries[0].index, 0);
        assert_eq!(data.summaries[0].overview.index, 0);
    }

    #[test]
    fn negative_drop_overview_and_option_text() {
        let s = summary(
            ms_of(2026, 12, 22, 10, 57, 42),
            ms_of(2026, 12, 22, 10, 58, 12),
            50,
            51,
        );
        let data = build_history_data(&[s], fmt_stub);
        let o = &data.summaries[0].overview;
        assert_eq!(o.level_drop, -1);
        assert_eq!(o.duration_text, "30s");
        assert_eq!(o.rate_text, "-120.00");
        assert_eq!(o.start_text, "2026-12-22 10:57:42 +0800 CST");
        assert_eq!(o.end_text, "2026-12-22 10:58:12 +0800 CST");
        assert_eq!(o.option_text, "Summary 0, 10:57-10:58, Dec 22");
    }

    #[test]
    fn device_state_has_audio_trailing_space_and_19_rows() {
        let s = summary(0, 3_600_000, 80, 79);
        let data = build_history_data(&[s], fmt_stub);
        let sec = &data.summaries[0].sections[0];
        assert_eq!(sec.official_id, "DeviceStateSummary");
        assert_eq!(sec.kind, BhSectionKind::Summary);
        let t = &sec.tables[0];
        assert_eq!(t.classes, vec!["summary-content", "to-datatable"]);
        assert_eq!(t.rows.len(), 19);
        assert_eq!(t.rows[17].cells[1], "AudioOn ");
        assert_eq!(t.rows[16].cells[1], "PowerSaveModeOn");
        assert_eq!(t.headers.len(), 7);
        assert_eq!(t.header_titles[1], "name of device state");
        assert_eq!(t.header_titles[5], "total duration for each state");
        assert_eq!(t.header_classes[5], "duration");
        assert_eq!(t.header_classes[6], "duration");
    }

    #[test]
    fn breakdown_trims_columns_sorts_and_wakeup_hist_col() {
        let mut s = summary(0, 3_600_000, 80, 79);
        // total_duration > 0 only; tie on duration -> num desc -> name asc.
        s.wake_lock_summary.insert(
            "z".to_string(),
            Dist {
                num: 2,
                total_duration: 5000,
                max_duration: 3000,
            },
        );
        s.wake_lock_summary.insert(
            "a".to_string(),
            Dist {
                num: 2,
                total_duration: 5000,
                max_duration: 2000,
            },
        );
        s.wake_lock_summary.insert(
            "b".to_string(),
            Dist {
                num: 5,
                total_duration: 5000,
                max_duration: 1000,
            },
        );
        s.wake_lock_summary.insert(
            "zero".to_string(),
            Dist {
                num: 0,
                total_duration: 0,
                max_duration: 0,
            },
        );
        s.wakeup_reason_summary.insert(
            "reason".to_string(),
            Dist {
                num: 10,
                total_duration: 3_600_000,
                max_duration: 1000,
            },
        );
        let data = build_history_data(&[s], fmt_stub);
        let secs = &data.summaries[0].sections;
        let fwa = secs
            .iter()
            .find(|x| x.official_id == "FirstWakelockAfterSuspend")
            .unwrap();
        let t = &fwa.tables[0];
        assert_eq!(t.headers, vec!["ID", "Name", "Count / Hr", "Total Num"]);
        assert_eq!(t.rows.len(), 3);
        assert_eq!(
            t.rows
                .iter()
                .map(|r| r.cells[1].as_str())
                .collect::<Vec<_>>(),
            vec!["b", "a", "z"]
        );
        assert_eq!(t.rows[0].cells, vec!["0", "b", "5.00", "5"]);

        let wr = secs
            .iter()
            .find(|x| x.official_id == "WakeupReasonSummary")
            .unwrap();
        let tw = &wr.tables[0];
        assert_eq!(tw.headers.len(), 8);
        assert_eq!(tw.headers[7], "Show Count vs Time");
        assert_eq!(tw.header_titles[7], WAKEUP_HIST_TITLE);
        assert_eq!(tw.rows[0].cells.len(), 8);
        assert_eq!(tw.rows[0].cells[7], "");
        assert_eq!(tw.rows[0].hist_cols, vec![7]);
        assert_eq!(tw.rows[0].cells[2], "10.00");
    }

    #[test]
    fn power_states_sorted_and_no_voters_branch() {
        let mut s = summary(0, 3_600_000, 80, 79);
        let mut a = PowerState::default();
        a.level = 1;
        a.name = "alpha".to_string();
        a.count = 2;
        a.time = 60_000;
        a.voters = vec![Voter {
            name: "v1".to_string(),
            time: 1000,
            count: 3,
        }];
        let mut b = PowerState::default();
        b.level = 2;
        b.name = "beta".to_string();
        b.count = 1;
        b.time = 0;
        s.power_state_overall_summary.insert("beta".to_string(), b);
        s.power_state_overall_summary.insert("alpha".to_string(), a);
        let data = build_history_data(&[s], fmt_stub);
        let secs = &data.summaries[0].sections;
        assert_eq!(secs[1].kind, BhSectionKind::PowerStates);
        assert_eq!(secs[1].title, "Low Power States:");
        assert_eq!(secs[1].official_id, "power-states-0");
        let blocks = &secs[1].blocks;
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].heading, "Level 1: alpha -- 2 times, 1m0s total");
        let vt = blocks[0].table.as_ref().unwrap();
        assert_eq!(vt.classes, vec!["to-datatable"]);
        assert_eq!(
            vt.headers,
            vec!["Voter name", "Total Count", "Total Duration"]
        );
        assert_eq!(vt.rows[0].cells, vec!["v1", "3", "1s"]);
        assert_eq!(blocks[1].heading, "Level 2: beta -- 1 times, 0s total");
        assert!(blocks[1].table.is_none());
        assert_eq!(blocks[1].text, "No voters");
    }

    #[test]
    fn empty_power_states_and_empty_breakdowns_are_omitted() {
        let s = summary(0, 3_600_000, 80, 79);
        let data = build_history_data(&[s], fmt_stub);
        let secs = &data.summaries[0].sections;
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].official_id, "DeviceStateSummary");
    }

    #[test]
    fn sidebar_strips_one_trailing_colon_and_matches_sections() {
        let mut s = summary(0, 3_600_000, 80, 79);
        s.data_connection_summary.insert(
            "default".to_string(),
            Dist {
                num: 1,
                total_duration: 3_600_000,
                max_duration: 3_600_000,
            },
        );
        let data = build_history_data(&[s], fmt_stub);
        let sm = &data.summaries[0];
        assert_eq!(sm.sidebar.len(), sm.sections.len());
        for (item, sec) in sm.sidebar.iter().zip(sm.sections.iter()) {
            assert_eq!(item.section_id, sec.id);
            assert_eq!(item.text, sec.title.trim_end_matches(':'));
            assert!(item.visible);
        }
        assert_eq!(sm.sidebar[0].text, "Device State Summary");
        assert_eq!(sm.sidebar[1].text, "DataConnectionSummary");
    }
}
