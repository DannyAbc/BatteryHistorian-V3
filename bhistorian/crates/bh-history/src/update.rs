//! `updateState` 全量 token 分派（M1-2-b）。
//!
//! 锚点：GO:1679-2733（逐 case 行号见各分支注释）；瞬时事件入口
//! `addCSVInstantAppEvent`（GO:2736-2766）、`addCSVInstantEvent`（GO:2768-2776）、
//! `calDcpuOverallSummary`（GO:2778-2782）。
//! 已登记偏差：default 未知 key 的 `fmt.Printf` 调试行（GO:2728）省略，错误文本保留。

use std::collections::HashMap;

use crate::appid::app_id_from_string;
use crate::csv_sink::{CsvEvent, CsvSink};
use crate::power::{parse_power_states, subtract_power_states};
use crate::state::{summarize_active_state, ActivitySummary, DeviceState, FORMAT_BATTERY_LEVEL};
use crate::types::{AppCPUUsage, ServiceUID, TsBool, TsString, UNKNOWN_SCREEN_ON_REASON};
use crate::uidmap::PackageUIDMapping;

/// `ecnConnected`（GO:54）。
const ECN_CONNECTED: &str = "\"CONNECTED\"";
/// `ecnDisconnected`（GO:55）。
const ECN_DISCONNECTED: &str = "\"DISCONNECTED\"";
/// `ecnSuspended`（GO:56）。
const ECN_SUSPENDED: &str = "\"SUSPENDED\"";

/// `connConstants`（GO:106-126）。
fn conn_constant(uid: &str) -> Option<&'static str> {
    let name = match uid {
        "-1" => "TYPE_NONE",
        "0" => "TYPE_MOBILE",
        "1" => "TYPE_WIFI",
        "2" => "TYPE_MOBILE_MMS",
        "3" => "TYPE_MOBILE_SUPL",
        "4" => "TYPE_MOBILE_DUN",
        "5" => "TYPE_MOBILE_HIPRI",
        "6" => "TYPE_WIMAX",
        "7" => "TYPE_BLUETOOTH",
        "8" => "TYPE_DUMMY",
        "9" => "TYPE_ETHERNET",
        "10" => "TYPE_MOBILE_FOTA",
        "11" => "TYPE_MOBILE_IMS",
        "12" => "TYPE_MOBILE_CBS",
        "13" => "TYPE_WIFI_P2P",
        "14" => "TYPE_MOBILE_IA",
        "15" => "TYPE_MOBILE_EMERGENCY",
        "16" => "TYPE_PROXY",
        "17" => "TYPE_VPN",
        _ => return None,
    };
    Some(name)
}

/// `signalStrengthConstants`（GO:129-135）。
fn signal_strength_constant(value: &str) -> Option<&'static str> {
    let name = match value {
        "0" => "none",
        "1" => "poor",
        "2" => "moderate",
        "3" => "good",
        "4" => "great",
        _ => return None,
    };
    Some(name)
}

/// `updateState`（GO:1679-2733）。
#[allow(clippy::too_many_arguments)]
pub fn update_state(
    sink: &mut dyn CsvSink,
    state: &mut DeviceState,
    summary: &mut ActivitySummary,
    summaries: &mut Vec<ActivitySummary>,
    idx_map: &HashMap<String, ServiceUID>,
    pum: &PackageUIDMapping,
    tr: &str,
    key: &str,
    value: &str,
) -> Result<(), String> {
    match key {
        // GO:1683
        "Bs" => {
            let i = state.charging_status.clone();
            let active = summary.active;
            let ret = state.charging_status.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.charging_status_summary,
                value,
                "Charging status",
                sink,
            );
            match value {
                "?" => {}
                "c" => {
                    if active && i != state.charging_status {
                        summarize_active_state(state, summary, summaries, false, "CHARGING");
                        summary.active = false;
                    }
                }
                "n" | "d" => {
                    if !active {
                        state.init_start_time_for_all_states();
                        summary.start_time_ms = state.current_time;
                        summary.end_time_ms = state.current_time;
                        summary.active = true;
                    }
                }
                "f" => {}
                _ => return Err(format!("unknown status = \"{}\"", value)),
            }
            ret
        }

        // GO:1712
        "Bh" => {
            match value {
                "?" | "g" | "h" | "d" | "v" | "f" | "c" => {}
                _ => return Err(format!("unknown health = \"{}\"", value)),
            }
            state.health.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.health_summary,
                value,
                "Health",
                sink,
            )
        }

        // GO:1728
        "Bp" => {
            match value {
                "n" | "a" | "u" | "w" => {}
                _ => return Err(format!("unknown plug type = \"{}\"", value)),
            }
            state.plug_type.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.plug_type_summary,
                value,
                "Plug",
                sink,
            )
        }

        // GO:1741
        "Bt" => state.temperature.assign(
            state.current_time,
            value,
            summary.active,
            "Temperature",
            sink,
        ),

        // GO:1744
        "Bv" => state
            .voltage
            .assign(state.current_time, value, summary.active, "Voltage", sink),

        // GO:1747
        "Bl" => {
            let i = state.battery_level.clone();
            let parsed_level: i64 = value
                .parse()
                .map_err(|_| "parsing int error for level".to_string())?;
            state.last_battery_level = i.clone();
            let ret = state.battery_level.assign(
                state.current_time,
                value,
                summary.active,
                "Battery Level",
                sink,
            );

            summary.final_battery_level = parsed_level;

            if !summary.active || summary.initial_battery_level == -1 {
                summary.initial_battery_level = parsed_level;
            } else if summary.summary_format == FORMAT_BATTERY_LEVEL && i != state.battery_level {
                summarize_active_state(state, summary, summaries, false, "LEVEL");
            }
            ret
        }

        // GO:1765
        "BP" => state.plugged.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.plugged_in_summary,
            tr,
            "Plugged",
            sink,
        ),

        // GO:1770
        "Bcc" => state.coulomb_charge.assign(
            state.current_time,
            value,
            summary.active,
            "Coulomb charge",
            sink,
        ),

        // GO:1773
        "r" => {
            match tr {
                "+" => {
                    if state.cpu_running.value {
                        return Err("consecutive +r events".to_string());
                    }
                    state.cpu_running.start = state.current_time;
                    state.cpu_running.value = true;
                    sink.add_entry(
                        "CPU running",
                        &TsString {
                            start: state.cpu_running.start,
                            value: String::new(),
                        },
                        state.current_time,
                    );
                    state.last_wakeup_time = state.current_time;
                }
                "-" => {
                    if !state.cpu_running.value {
                        // 没有对应 +r 的 -r。
                        if state.cpu_running.start != 0
                            && state.cpu_running.start != summary.start_time_ms
                        {
                            return Err("-r received without a corresponding +r".to_string());
                        }
                        state.cpu_running.start = summary.start_time_ms;
                        sink.add_entry(
                            "CPU running",
                            &TsString {
                                start: state.cpu_running.start,
                                value: String::new(),
                            },
                            state.cpu_running.start,
                        );
                    }
                    sink.add_entry(
                        "CPU running",
                        &TsString {
                            start: state.cpu_running.start,
                            value: state.wakeup_reason.service.clone(),
                        },
                        state.current_time,
                    );
                    if summary.active {
                        let duration = state.current_time - state.cpu_running.start;
                        if duration > 0 {
                            summary.cpu_running_summary.add_duration(duration);
                        }
                    }
                    state.last_wakeup_duration = state.current_time - state.last_wakeup_time;
                    // 之后的 wakeup reason 时长为 0。
                    state.last_wakeup_time = state.current_time;
                    state.cpu_running.start = state.current_time;
                    state.cpu_running.value = false;

                    if !state.wakeup_reason.service.is_empty() {
                        sink.end_wakeup_reason(&state.wakeup_reason.service, state.current_time)?;
                        if summary.active {
                            // GO:1820-1824 仅在时长为正时结算。
                            let duration = state.last_wakeup_duration;
                            if duration > 0 {
                                let service = state.wakeup_reason.service.clone();
                                summary
                                    .wakeup_reason_summary
                                    .entry(service)
                                    .or_default()
                                    .add_duration(duration);
                            }
                        }
                        state.wakeup_reason.service.clear();
                    }
                }
                _ => {
                    return Err(format!("unknown transition for cpu running : \"{}\"", tr));
                }
            }
            Ok(())
        }

        // GO:1834
        "wr" => {
            let service_uid = idx_map.get(value).ok_or_else(|| {
                format!("unable to find index \"{}\" in idxMap for wakelock", value)
            })?;
            let mut old = state.wakeup_reason.service.clone();
            state.wakeup_reason.service = service_uid.service.clone();
            let service = state.wakeup_reason.service.clone();

            if state.cpu_running.value
                && state.last_wakeup_time != 0
                && (state.wake_lock_held.value || old.is_empty())
            {
                sink.start_wakeup_reason(&service, state.last_wakeup_time);
                if state.wake_lock_held.value {
                    // GO:1850 未检查返回值。
                    let _ = sink.end_wakeup_reason(&service, state.wake_lock_held.start);
                }
            } else {
                sink.start_wakeup_reason(&service, state.current_time);
            }

            if state.cpu_running.value {
                state.wakeup_reason.start = state.cpu_running.start;
                let mut end_t = state.current_time;
                if old.is_empty() && state.wake_lock_held.value {
                    old = state.wakeup_reason.service.clone();
                    // wakeup reason 时长在取得 userspace wakelock 时结束。
                    end_t = state.wake_lock_holder.start;
                    state.wakeup_reason.service.clear();
                    state.last_wakeup_duration = end_t - state.last_wakeup_time;
                }
                if !old.is_empty() {
                    if summary.active {
                        let duration = end_t - state.last_wakeup_time;
                        summary
                            .wakeup_reason_summary
                            .entry(old.clone())
                            .or_default()
                            .add_duration(duration);
                    }
                    state.last_wakeup_time = state.current_time;
                }
            } else {
                // CPU 未运行时的 wakeup reason，按 lastWakeupTime/LastWakeupDuration 结算。
                if state.last_wakeup_time == 0 {
                    state.last_wakeup_time = state.current_time;
                    return Ok(());
                }
                state.wakeup_reason.start = state.last_wakeup_time;
                if summary.active {
                    // GO:1889 原样：`LastWakeupTime - CurrentTime`（可负）。
                    let duration = state.last_wakeup_time - state.current_time;
                    summary
                        .wakeup_reason_summary
                        .entry(state.wakeup_reason.service.clone())
                        .or_default()
                        .add_duration(duration);
                }
                state.last_wakeup_time = state.current_time;
                if state.cpu_running.start != 0 {
                    // GO:1896 未检查返回值。
                    let _ = sink.end_wakeup_reason(&service, state.current_time);
                    state.wakeup_reason.service.clear();
                }
            }
            Ok(())
        }

        // GO:1901
        "w" => {
            match tr {
                "" | "+" => {
                    if state.wake_lock_held.value {
                        if value.is_empty() {
                            // `+w=123, +w`：汇总开始时已持有 wakelock，忽略 +w。
                            if state.wake_lock_holder.service.is_empty() {
                                return Err("logic error".to_string());
                            }
                            return Ok(());
                        }
                        return Err("two holders of the wakelock?".to_string());
                    }
                    if !state.wakeup_reason.service.is_empty() {
                        sink.end_wakeup_reason(&state.wakeup_reason.service, state.current_time)?;
                        if summary.active {
                            let mut duration = state.last_wakeup_duration;
                            if duration == 0 {
                                duration = state.current_time - state.last_wakeup_time;
                            }
                            summary
                                .wakeup_reason_summary
                                .entry(state.wakeup_reason.service.clone())
                                .or_default()
                                .add_duration(duration);
                        }
                        state.wakeup_reason.service.clear();
                        state.last_wakeup_time = state.current_time;
                    }
                    if value.is_empty() {
                        state.wake_lock_holder.service = "unknown-wakelock-holder".to_string();
                        if state.current_time != summary.start_time_ms {
                            return Err("got w state in the middle of the summary".to_string());
                        }
                    } else {
                        let service_uid = idx_map.get(value).ok_or_else(|| {
                            format!("wakelock held by unknown service : \"{}\"", value)
                        })?;
                        state.wake_lock_holder.service = service_uid.service.clone();
                    }
                    state.wake_lock_holder.start = state.current_time;
                    state.wake_lock_held = TsBool {
                        start: state.current_time,
                        value: true,
                        data: String::new(),
                    };
                }
                "-" => {
                    state.last_wakeup_time = state.current_time;
                    if !state.wake_lock_held.value {
                        // 无 + transition 的 -w：即时错误事件。
                        state.wake_lock_holder.start = state.current_time;
                        state.wake_lock_holder.service = "unknown-wakelock-holder".to_string();
                        add_csv_instant_event(
                            sink,
                            state,
                            "Partial wakelock",
                            "error",
                            "\"missing corresponding +w\"",
                        );
                        return Ok(());
                    }
                    if summary.active {
                        let duration = state.current_time - state.wake_lock_holder.start;
                        if duration > 0 {
                            summary
                                .wake_lock_summary
                                .entry(state.wake_lock_holder.service.clone())
                                .or_default()
                                .add_duration(duration);
                        }
                    }
                    state.wake_lock_held = TsBool {
                        start: state.current_time,
                        value: false,
                        data: String::new(),
                    };
                }
                _ => {
                    return Err(format!("unknown transition for wakelock : \"{}\"", tr));
                }
            }
            sink.add_entry(
                "Partial wakelock",
                &state.wake_lock_holder.clone(),
                state.current_time,
            );
            Ok(())
        }

        // GO:1989
        "g" => state.gps_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.gps_on_summary,
            tr,
            "GPS",
            sink,
        ),

        // GO:1994
        "s" => state.sensor_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.sensor_on_summary,
            tr,
            "Sensor",
            sink,
        ),

        // GO:1999
        "Esw" => {
            if state.screen_on.value
                && state.screen_on.start > 0
                && state.screen_on.data != UNKNOWN_SCREEN_ON_REASON
            {
                return Err(
                    "encountered multiple Esw events between a single pair of +S/-S events"
                        .to_string(),
                );
            }

            let suid = idx_map
                .get(value)
                .ok_or_else(|| format!("screen turned on by unknown process: \"{}\"", value))?;

            if !state.screen_on.value {
                if state.screen_on.data != UNKNOWN_SCREEN_ON_REASON {
                    let err = format!(
                        "encountered multiple Esw events ({} and {}) outside of +S/-S events",
                        state.screen_on.data, suid.service
                    );
                    state.screen_on.data = suid.service.clone();
                    return Err(err);
                }
                state.screen_on.data = suid.service.clone();
                return Ok(());
            }

            state.screen_on.data = suid.service.clone();
            // 覆盖 +S 条目的 opt，保证 CSV 输出正确。
            let screen = state.screen_on.clone();
            sink.add_opt_to_entry("Screen", &screen, &suid.service);
            Ok(())
        }

        // GO:2023
        "S" => {
            let prev_val = state.screen_on.value;
            let err = state.screen_on.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.screen_on_summary,
                tr,
                "Screen",
                sink,
            );

            if tr == "-" {
                // 熄灭后重置原因，避免带到下一次亮屏。
                state.screen_on.data = UNKNOWN_SCREEN_ON_REASON.to_string();
            }
            if err.is_err() || prev_val == state.screen_on.value {
                return err;
            }
            // 更新 top app 状态。
            let Some(top_key) = state.top_app()? else {
                return Ok(());
            };
            let snapshot = state.top_application_map[&top_key].clone();
            let app_id = app_id_from_string(&snapshot.uid)?;
            if !state.screen_on.value && summary.active {
                let entry = state
                    .top_application_map
                    .get_mut(&top_key)
                    .expect("top app entry");
                entry.add_summary_entry(
                    state.current_time,
                    &snapshot,
                    &mut summary.top_application_summary,
                );
            }
            sink.add_entry_with_opt(
                "Top app",
                &snapshot,
                state.current_time,
                &app_id.to_string(),
            );
            if let Some(entry) = state.top_application_map.get_mut(&top_key) {
                entry.start = state.current_time;
            }
            Ok(())
        }

        // GO:2054
        "Sb" => state.brightness.assign(
            state.current_time,
            value,
            summary.active,
            "Brightness",
            sink,
        ),

        // GO:2057
        "Pcl" => state.phone_in_call.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.phone_call_summary,
            tr,
            "Phone call",
            sink,
        ),

        // GO:2062
        "Pcn" => state.data_connection.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.data_connection_summary,
            value,
            "Mobile network type",
            sink,
        ),

        // GO:2067
        "Pr" => state.mobile_radio_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.mobile_radio_on_summary,
            tr,
            "Mobile radio active",
            sink,
        ),

        // GO:2072
        "Psc" => state.phone_scanning.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.phone_scan_summary,
            tr,
            "Phone scanning",
            sink,
        ),

        // GO:2077
        "Pss" => {
            let signal_value = signal_strength_constant(value)
                .ok_or_else(|| format!("unknown phone signal strength = \"{}\"", value))?;
            state.phone_signal_strength.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.phone_signal_strength_summary,
                signal_value,
                "Mobile signal strength",
                sink,
            )
        }

        // GO:2086
        "Pst" => {
            match value {
                "in" | "out" | "em" => {}
                "off" => {
                    // 关机：同步把信号强度置为 none。
                    state.phone_signal_strength.assign(
                        state.current_time,
                        summary.active,
                        summary.start_time_ms,
                        &mut summary.phone_signal_strength_summary,
                        "none",
                        "Mobile signal strength",
                        sink,
                    )?;
                }
                _ => return Err(format!("unknown phone state = \"{}\"", value)),
            }
            state.phone_state.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.phone_state_summary,
                value,
                "Phone state",
                sink,
            )
        }

        // GO:2103
        "bles" => state.ble_scanning.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.ble_scan_summary,
            tr,
            "BLE scanning",
            sink,
        ),

        // GO:2108
        "Enl" => Err(format!("sample: Null Event line = {}{}{}", tr, key, value)),

        // GO:2111
        "Epr" => {
            let service_uid = idx_map.get(value).ok_or_else(|| {
                format!(
                    "unable to find index \"{}\" in idxMap for active process",
                    value
                )
            })?;
            let mut suid = service_uid.clone();
            suid.assign(
                state.current_time,
                summary.active,
                true,
                summary.start_time_ms,
                &mut state.active_process_map,
                &mut summary.active_process_summary,
                tr,
                value,
                "Active process",
                sink,
            )
        }

        // GO:2120
        "Efg" => {
            let service_uid = idx_map.get(value).ok_or_else(|| {
                format!(
                    "unable to find index \"{}\" in idxMap for foreground process",
                    value
                )
            })?;
            let mut suid = service_uid.clone();
            suid.assign(
                state.current_time,
                summary.active,
                true,
                summary.start_time_ms,
                &mut state.foreground_process_map,
                &mut summary.foreground_process_summary,
                tr,
                value,
                "Foreground process",
                sink,
            )
        }

        // GO:2129
        "Etp" => {
            let service_uid = idx_map.get(value).ok_or_else(|| {
                format!("unable to find index \"{}\" in idxMap for top app", value)
            })?;
            let mut suid = service_uid.clone();
            suid.assign(
                state.current_time,
                summary.active,
                state.screen_on.value,
                summary.start_time_ms,
                &mut state.top_application_map,
                &mut summary.top_application_summary,
                tr,
                value,
                "Top app",
                sink,
            )
        }

        // GO:2138
        "Esy" => {
            let service_uid = idx_map
                .get(value)
                .ok_or_else(|| format!("unable to find index \"{}\" in idxMap sync app", value))?;
            let already_active = state.app_syncing_map.contains_key(value);
            if tr == "-" {
                let start = if !already_active {
                    summary.start_time_ms
                } else {
                    state.app_syncing_map[value].start
                };
                if summary.active {
                    state.sync_intervals.push((start, state.current_time));
                }
            }
            let mut suid = service_uid.clone();
            suid.assign(
                state.current_time,
                summary.active,
                true,
                summary.start_time_ms,
                &mut state.app_syncing_map,
                &mut summary.per_app_sync_summary,
                tr,
                value,
                "SyncManager",
                sink,
            )
        }

        // GO:2161
        "W" => {
            if tr == "-" {
                // wifi 关闭：信号强度同步置 none。
                state.wifi_signal_strength.assign(
                    state.current_time,
                    summary.active,
                    summary.start_time_ms,
                    &mut summary.wifi_signal_strength_summary,
                    "none",
                    "Wifi signal strength",
                    sink,
                )?;
            }
            state.wifi_on.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.wifi_on_summary,
                tr,
                "Wifi on",
                sink,
            )
        }

        // GO:2172
        "Wl" => state.wifi_full_lock.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.wifi_full_lock_summary,
            tr,
            "Wifi full lock",
            sink,
        ),

        // GO:2177
        "Ws" => state.wifi_scan.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.wifi_scan_summary,
            tr,
            "Wifi scan",
            sink,
        ),

        // GO:2182
        "Wm" => state.wifi_multicast_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.wifi_multicast_on_summary,
            tr,
            "Wifi multicast",
            sink,
        ),

        // GO:2187：Wr 通过是否有 transition 消歧。
        "Wr" => {
            if tr.is_empty() {
                Ok(())
            } else {
                state.wifi_radio.assign(
                    state.current_time,
                    summary.active,
                    summary.start_time_ms,
                    &mut summary.wifi_radio_summary,
                    tr,
                    "Wifi radio",
                    sink,
                )
            }
        }

        // GO:2196
        "Ww" => state.wifi_running.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.wifi_running_summary,
            tr,
            "Wifi running",
            sink,
        ),

        // GO:2201
        "lp" | "ps" => state.low_power_mode_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.low_power_mode_on_summary,
            tr,
            "Battery Saver",
            sink,
        ),

        // GO:2206
        "a" => state.audio_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.audio_on_summary,
            tr,
            "Audio",
            sink,
        ),

        // GO:2211
        "ca" => state.camera_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.camera_on_summary,
            tr,
            "Camera",
            sink,
        ),

        // GO:2216
        "v" => state.video_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.video_on_summary,
            tr,
            "Video",
            sink,
        ),

        // GO:2221
        "Ecn" => update_connectivity(sink, state, summary, idx_map, value),

        // GO:2358
        "Ewl" => {
            let service_uid = idx_map.get(value).ok_or_else(|| {
                format!(
                    "unable to find index \"{}\" in idxMap for wakelock_in",
                    value
                )
            })?;
            let mut suid = service_uid.clone();
            suid.assign(
                state.current_time,
                summary.active,
                true,
                summary.start_time_ms,
                &mut state.wake_lock_map,
                &mut summary.wake_lock_detailed_summary,
                tr,
                value,
                "Wakelock_in",
                sink,
            )
        }

        // GO:2367
        "di" => {
            let mut value = value.to_string();
            if value.is_empty() {
                // M 设备的裸 +/-di。
                match tr {
                    "+" => value = "full".to_string(),
                    "-" => value = "off".to_string(),
                    _ => return Err(format!("unknown transition for di: \"{}\"", tr)),
                }
                if state.idle_mode.value.is_empty() {
                    match value.as_str() {
                        "off" => state.idle_mode.value = "full".to_string(),
                        "full" => state.idle_mode.value = "off".to_string(),
                        _ => {}
                    }
                    state.idle_mode.start = summary.start_time_ms;
                    let doze = state.idle_mode.clone();
                    sink.add_entry("Doze", &doze, summary.start_time_ms);
                    state.idle_mode.assign(
                        state.current_time,
                        summary.active,
                        summary.start_time_ms,
                        &mut summary.idle_mode_summary,
                        &value,
                        "Doze",
                        sink,
                    )?;
                }
            } else if state.idle_mode.value.is_empty() && value == "off" {
                // N+ 设备；首个转换是 off 时先前状态未知。
                state.idle_mode.value = "unknown".to_string();
                state.idle_mode.start = summary.start_time_ms;
                let doze = state.idle_mode.clone();
                sink.add_entry("Doze", &doze, summary.start_time_ms);
                state.idle_mode.assign(
                    state.current_time,
                    summary.active,
                    summary.start_time_ms,
                    &mut summary.idle_mode_summary,
                    &value,
                    "Doze",
                    sink,
                )?;
            }
            let err = if value == "???" {
                Some("encountered ??? doze mode".to_string())
            } else {
                None
            };
            state.idle_mode.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.idle_mode_summary,
                &value,
                "Doze",
                sink,
            )?;
            match err {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }

        // GO:2415
        "Ejb" => {
            let service_uid = idx_map
                .get(value)
                .ok_or_else(|| format!("unable to find index \"{}\" in idxMap for job", value))?;
            let mut suid = service_uid.clone();
            suid.assign(
                state.current_time,
                summary.active,
                true,
                summary.start_time_ms,
                &mut state.scheduled_job_map,
                &mut summary.scheduled_job_summary,
                tr,
                value,
                "JobScheduler",
                sink,
            )
        }

        // GO:2424
        "Elw" => {
            let service_uid = idx_map.get(value).ok_or_else(|| {
                format!("unable to find index \"{}\" in idxMap for longwake", value)
            })?;
            let mut cur_time = state.current_time;
            if tr == "+" {
                // 把记录前已持续的那一分钟算进来。
                cur_time = state.current_time - 60_000;
            }
            let mut suid = service_uid.clone();
            suid.assign(
                cur_time,
                summary.active,
                true,
                summary.start_time_ms,
                &mut state.long_wakelock_map,
                &mut summary.long_wakelock_summary,
                tr,
                value,
                "Long Wakelocks",
                sink,
            )
        }

        // GO:2438
        "Etw" => {
            let service_uid = idx_map.get(value).ok_or_else(|| {
                format!(
                    "unable to find index \"{}\" in idxMap for tmpwhitelist",
                    value
                )
            })?;
            let mut suid = service_uid.clone();
            suid.assign(
                state.current_time,
                summary.active,
                true,
                summary.start_time_ms,
                &mut state.tmp_whitelist_map,
                &mut summary.tmp_whitelist_summary,
                tr,
                value,
                "Temp White List",
                sink,
            )
        }

        // GO:2448
        "Wsp" => {
            match value {
                "inv" | "dsc" | "dis" | "inact" | "scan" | "auth" | "ascing" | "asced"
                | "4-way" | "group" | "compl" | "dorm" | "uninit" => {}
                _ => return Err(format!("unknown Wifi Supplicant state = \"{}\"", value)),
            }
            state.wifi_suppl.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.wifi_suppl_summary,
                value,
                "Wifi supplicant",
                sink,
            )
        }

        // GO:2460
        "Wss" => {
            let signal_value = signal_strength_constant(value)
                .ok_or_else(|| format!("unknown wifi signal strength = \"{}\"", value))?;
            state.wifi_signal_strength.assign(
                state.current_time,
                summary.active,
                summary.start_time_ms,
                &mut summary.wifi_signal_strength_summary,
                signal_value,
                "Wifi signal strength",
                sink,
            )
        }

        // GO:2469
        "fl" => state.flashlight_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.flashlight_on_summary,
            tr,
            "Flashlight on",
            sink,
        ),

        // GO:2474
        "ch" => state.charging_on.assign(
            state.current_time,
            summary.active,
            summary.start_time_ms,
            &mut summary.charging_on_summary,
            tr,
            "Charging on",
            sink,
        ),

        // GO:2482
        "Epi" => add_csv_instant_app_event(sink, state, idx_map, "Package install", value),

        // GO:2485
        "Epu" => add_csv_instant_app_event(sink, state, idx_map, "Package uninstall", value),

        // GO:2488
        "Esm" => {
            add_csv_instant_event(sink, state, "Significant motion", "bool", "true");
            Ok(())
        }

        // GO:2493
        "Ewa" => {
            let _ = add_csv_instant_app_event(sink, state, idx_map, "App Processor wakeup", value);
            Ok(())
        }

        // GO:2498
        "Eaa" => add_csv_instant_app_event(sink, state, idx_map, "Package active", value),

        // GO:2501
        "Eac" => {
            add_csv_instant_event(sink, state, "Device active", "bool", "true");
            Ok(())
        }

        // GO:2505
        "Eai" => add_csv_instant_app_event(sink, state, idx_map, "Package inactive", value),

        // GO:2508
        "Eal" => {
            let suid = idx_map.get(value).ok_or_else(|| {
                format!(
                    "unable to find index \"{}\" in idxMap for Alarm going off (Eal)",
                    value
                )
            })?;
            let mut suid = suid.clone();
            suid.assign(
                state.current_time,
                summary.active,
                true,
                summary.start_time_ms,
                &mut state.alarm_map,
                &mut summary.alarm_summary,
                tr,
                value,
                "Alarm",
                sink,
            )
        }

        // GO:2518
        "Est" => {
            if !idx_map.contains_key(value) {
                return Err(format!(
                    "unable to find index \"{}\" in idxMap for collect external stats event (Est)",
                    value
                ));
            }
            Ok(())
        }

        // GO:2534
        "b" => Err(format!("sample: bluetooth line = {}{}{}", tr, key, value)),

        // GO:2537
        "Dcpu" => update_dcpu(sink, state, summary, pum, value),

        // GO:2592
        "Dpst" => {
            state.is_dpst_event = true;
            if state.dpst_stats.start == 0 {
                state.dpst_stats.start = summary.start_time_ms;
            }
            state.dpst_stats.battery_level = state.battery_level.value + 1;
            state.dpst_stats.duration = state.current_time - state.dpst_stats.start;

            let v: i64 = value
                .parse()
                .map_err(|_| "parsing int error for Dpst".to_string())?;
            state.dpst_stats.stat_user_time = v;
            *summary
                .dpst_overall_summary
                .entry("usr".to_string())
                .or_default() += v;
            state.dpst_token_index = 1;
            Ok(())
        }

        // GO:2615
        "null" => Ok(()),

        // GO:2617
        "state_1" => update_power_state(sink, state, summary, summaries, value),

        // GO:2689
        "Eur" | "Euf" => Ok(()),

        // GO:2692
        _ => {
            if state.is_dpst_event {
                let d: i64 = key
                    .parse()
                    .map_err(|_| "parsing int error for Dpst".to_string())?;
                match state.dpst_token_index {
                    1 => {
                        state.dpst_stats.stat_system_time = d;
                        *summary
                            .dpst_overall_summary
                            .entry("sys".to_string())
                            .or_default() += d;
                    }
                    2 => {
                        state.dpst_stats.stat_io_wait_time = d;
                        *summary
                            .dpst_overall_summary
                            .entry("io".to_string())
                            .or_default() += d;
                    }
                    3 => {
                        state.dpst_stats.stat_irq_time = d;
                        *summary
                            .dpst_overall_summary
                            .entry("irq".to_string())
                            .or_default() += d;
                    }
                    4 => {
                        state.dpst_stats.stat_soft_irq_time = d;
                        *summary
                            .dpst_overall_summary
                            .entry("sirq".to_string())
                            .or_default() += d;
                    }
                    5 => {
                        state.dpst_stats.stat_idl_time = d;
                        *summary
                            .dpst_overall_summary
                            .entry("idle".to_string())
                            .or_default() += d;
                    }
                    _ => {}
                }
                if state.dpst_token_index == 5 {
                    let stats = state.dpst_stats.clone();
                    summary.dpst_stats_summary.push(stats);
                    state.dpst_stats.start = state.current_time;
                    state.is_dpst_event = false;
                    return Ok(());
                }
                state.dpst_token_index += 1;
                Ok(())
            } else {
                Err(format!("unknown key {}", key))
            }
        }
    }
}

/// `Ecn` 分支（GO:2221-2356）。
fn update_connectivity(
    sink: &mut dyn CsvSink,
    state: &mut DeviceState,
    summary: &mut ActivitySummary,
    idx_map: &HashMap<String, ServiceUID>,
    value: &str,
) -> Result<(), String> {
    let mut suid = idx_map.get(value).cloned().unwrap_or_default();
    let t = conn_constant(&suid.uid).unwrap_or("UNKNOWN");

    let ts = match suid.service.as_str() {
        ECN_CONNECTED => {
            let key = format!("{}:{}", t, ECN_CONNECTED);
            let tmp = format!("{}:{}", t, ECN_SUSPENDED);
            if state.connectivity_map.contains_key(&key) {
                return Ok(());
            } else if let Some(suspended) = state.connectivity_map.get(&tmp) {
                // SUSPENDED → CONNECTED。
                let suspended_start = suspended.start;
                if summary.active {
                    let duration = state.current_time - suspended_start;
                    if duration > 0 {
                        summary
                            .connectivity_summary
                            .entry(tmp.clone())
                            .or_default()
                            .add_duration(duration);
                    }
                }
                state.connectivity_map.remove(&tmp);
                let su = ServiceUID::new(state.current_time, tmp.clone(), suid.uid.clone());
                sink.add_entry("Network connectivity", &su, state.current_time);
            }
            suid.start = state.current_time;
            state.connectivity_map.insert(key.clone(), suid.clone());
            key
        }
        ECN_DISCONNECTED => {
            let mut key = format!("{}:{}", t, ECN_SUSPENDED);
            if !state.connectivity_map.contains_key(&key) {
                key = format!("{}:{}", t, ECN_CONNECTED);
            }
            let already_active = state.connectivity_map.contains_key(&key);
            if !already_active {
                // 没有 CONNECT 也没有先前 DISCONNECT：假定汇总开始时已活跃。
                let num = summary
                    .connectivity_summary
                    .get(&key)
                    .map(|d| d.num)
                    .unwrap_or(0);
                if num != 0 {
                    return Ok(());
                }
                suid.start = summary.start_time_ms;
                state.connectivity_map.insert(key.clone(), suid.clone());
                let su = ServiceUID::new(suid.start, key.clone(), suid.uid.clone());
                sink.add_entry("Network connectivity", &su, suid.start);
            }
            if summary.active {
                let start = state.connectivity_map[&key].start;
                let duration = state.current_time - start;
                if duration > 0 {
                    summary
                        .connectivity_summary
                        .entry(key.clone())
                        .or_default()
                        .add_duration(duration);
                }
            }
            state.connectivity_map.remove(&key);
            key
        }
        ECN_SUSPENDED => {
            let suspended = format!("{}:{}", t, ECN_SUSPENDED);
            if state.connectivity_map.contains_key(&suspended) {
                return Ok(());
            }
            // SUSPENDED 之前的 CONNECTED 状态结束。
            let connected = format!("{}:{}", t, ECN_CONNECTED);
            if !state.connectivity_map.contains_key(&connected) {
                suid.start = summary.start_time_ms;
                state
                    .connectivity_map
                    .insert(connected.clone(), suid.clone());
                let su = ServiceUID::new(suid.start, connected.clone(), suid.uid.clone());
                sink.add_entry("Network connectivity", &su, suid.start);
            }
            if summary.active {
                let start = state.connectivity_map[&connected].start;
                let duration = state.current_time - start;
                if duration > 0 {
                    summary
                        .connectivity_summary
                        .entry(connected.clone())
                        .or_default()
                        .add_duration(duration);
                }
            }
            state.connectivity_map.remove(&connected);
            let su = ServiceUID::new(state.current_time, connected.clone(), suid.uid.clone());
            sink.add_entry("Network connectivity", &su, state.current_time);

            suid.start = state.current_time;
            state
                .connectivity_map
                .insert(suspended.clone(), suid.clone());
            suspended
        }
        _ => {
            return Err(format!("unknown Ecn change string: {}\n", suid.service));
        }
    };

    let su = ServiceUID::new(state.current_time, ts, suid.uid.clone());
    sink.add_entry("Network connectivity", &su, state.current_time);
    Ok(())
}

/// `Dcpu` 分支（GO:2537-2590）：`pkg_name` 由 `PackageUIDMapping.packageName` 回填。
fn update_dcpu(
    sink: &mut dyn CsvSink,
    state: &mut DeviceState,
    summary: &mut ActivitySummary,
    pum: &PackageUIDMapping,
    value: &str,
) -> Result<(), String> {
    let mut dcpu = state.dcpu_stats.clone();
    dcpu.cpu_utilizers = Vec::new();

    if dcpu.start == 0 {
        dcpu.start = summary.start_time_ms;
    }
    dcpu.battery_level = state.last_battery_level.value;
    dcpu.duration = state.current_time - dcpu.start;

    let subs: Vec<&str> = value.split('/').collect();
    for (i, sub) in subs.iter().enumerate() {
        let ss: Vec<&str> = sub.split(':').collect();
        let mut numbers = Vec::new();
        for a in &ss {
            numbers.push(
                a.parse::<i64>()
                    .map_err(|_| "parsing int error for Dcpu".to_string())?,
            );
        }
        match i {
            0 => {
                if numbers.len() < 2 {
                    return Err("parsing int error for Dcpu".to_string());
                }
                dcpu.user_time = numbers[0];
                dcpu.system_time = numbers[1];
            }
            1..=3 => {
                if numbers.len() < 3 {
                    return Err("parsing int error for Dcpu".to_string());
                }
                let app_id = app_id_from_string(ss[0])?;
                let app = AppCPUUsage {
                    start: state.last_battery_level.start,
                    pkg_name: crate::uidmap::package_name(pum, app_id),
                    uid: ss[0].to_string(),
                    user_time: numbers[1],
                    system_time: numbers[2],
                };
                // `AddEntryWithOpt` 需两次调用才输出 CSV 行。
                sink.add_entry_with_opt(
                    "Highest App CPU Usage",
                    &app,
                    app.start,
                    &app_id.to_string(),
                );
                sink.add_entry_with_opt(
                    "Highest App CPU Usage",
                    &app,
                    state.current_time,
                    &app_id.to_string(),
                );
                dcpu.cpu_utilizers.push(app);
                if summary.active {
                    *summary
                        .dcpu_overall_summary
                        .entry(ss[0].to_string())
                        .or_default() += numbers[1] + numbers[2];
                }
            }
            _ => return Err(format!("unknown Dcpu part: \"{}\"", sub)),
        }
    }
    state.dcpu_stats = dcpu.clone();
    summary.dcpu_stats_summary.push(dcpu);
    state.dcpu_stats.start = state.current_time;
    Ok(())
}

/// `state_1` 分支（GO:2617-2686）。
fn update_power_state(
    sink: &mut dyn CsvSink,
    state: &mut DeviceState,
    summary: &mut ActivitySummary,
    summaries: &mut [ActivitySummary],
    value: &str,
) -> Result<(), String> {
    let mut p_states = parse_power_states(value)?;

    if state.cummulative_power_state.is_empty() {
        // 首个低功耗状态日志：不作为上一个放电步的统计。
        for p in p_states.iter_mut() {
            p.start = summary.start_time_ms;
            state
                .cummulative_power_state
                .insert(p.name.clone(), p.clone());
            state.initial_power_state.insert(p.name.clone(), p.clone());
        }
        let mut names = Vec::new();
        let mut start = 0;
        for p in &p_states {
            names.push(p.name.clone());
            for v in &p.voters {
                names.push(format!("{}({})", p.name, v.name));
            }
            start = p.start;
        }
        sink.print_instant_event(CsvEvent {
            desc: "RPM Stats".to_string(),
            key: String::new(),
            event_type: "group".to_string(),
            start,
            value: names.join("|"),
            opt: "minutes".to_string(),
        });
        return Ok(());
    }

    for p in p_states.iter() {
        let pc = state.cummulative_power_state.get(&p.name).ok_or_else(|| {
            format!(
                "device state cummulative power state map doesn't include \"{}\"",
                p.name
            )
        })?;
        let mut pd = subtract_power_states(p, pc)?;

        // 按电池等级汇总时，低功耗信息打在等级变化之后，需回看上一个汇总。
        if summary.active && summary.summary_format == FORMAT_BATTERY_LEVEL && !summaries.is_empty()
        {
            let last = summaries.last_mut().expect("last summary");
            pd.battery_level = state.last_battery_level.value;
            pd.start = state.last_battery_level.start;
            last.append_power_state(&mut pd)?;
        } else {
            pd.battery_level = state.last_battery_level.value;
            pd.start = state.last_battery_level.start;
            summary.append_power_state(&mut pd)?;
        }
        // `AddEntry` 需两次调用才输出 CSV 行。
        sink.add_entry("Low Power State", &pd, state.current_time);
        sink.add_entry("Low Power State", &pd, state.current_time);
    }

    for p in p_states.iter() {
        state
            .cummulative_power_state
            .insert(p.name.clone(), p.clone());
        let initial = state
            .initial_power_state
            .get(&p.name)
            .cloned()
            .unwrap_or_default();
        let mut pt = subtract_power_states(p, &initial)?;
        pt.start = state.current_time;
        for voter in &pt.voters {
            sink.print_instant_event(CsvEvent {
                desc: format!("{}({})", pt.name, voter.name),
                key: String::new(),
                event_type: "float".to_string(),
                start: pt.start,
                value: format!("{:.3}", voter.time as f64 / 60_000.0),
                opt: String::new(),
            });
        }
        let timer = crate::csv_sink::PowerStateTimer(&pt);
        sink.add_entry(&pt.name, &timer, state.current_time);
        sink.add_entry(&pt.name, &timer, state.current_time);
    }

    Ok(())
}

/// `addCSVInstantAppEvent`（GO:2736-2766）：命中 `Pkg` 时用其 pkg_name/uid。
fn add_csv_instant_app_event(
    sink: &mut dyn CsvSink,
    state: &DeviceState,
    idx_map: &HashMap<String, ServiceUID>,
    event_name: &str,
    value: &str,
) -> Result<(), String> {
    let suid = idx_map.get(value).ok_or_else(|| {
        format!(
            "unable to find index \"{}\" in idxMap for \"{}\"",
            value, event_name
        )
    })?;
    let (app_id, service) = match &suid.pkg {
        None => (app_id_from_string(&suid.uid)?, suid.service.clone()),
        Some(pkg) => {
            let s = if suid.service.is_empty() || suid.service == "\"\"" {
                // GO:2751-2755：`fmt.Sprintf("%q", PkgName)` 包裹包名（Go `%q` 转义语义）。
                go_quote(&pkg.pkg_name)
            } else {
                suid.service.clone()
            };
            (pkg.uid, s)
        }
    };
    let e = ServiceUID::new(state.current_time, service, suid.uid.clone());
    // `AddEntryWithOpt` 需两次调用才输出 CSV 行。
    sink.add_entry_with_opt(event_name, &e, state.current_time, &app_id.to_string());
    sink.add_entry_with_opt(event_name, &e, state.current_time, &app_id.to_string());
    Ok(())
}

/// `addCSVInstantEvent`（GO:2768-2776）。
fn add_csv_instant_event(
    sink: &mut dyn CsvSink,
    state: &DeviceState,
    event_name: &str,
    event_type: &str,
    value: &str,
) {
    sink.print_instant_event(CsvEvent {
        desc: event_name.to_string(),
        key: String::new(),
        event_type: event_type.to_string(),
        start: state.current_time,
        value: value.to_string(),
        opt: String::new(),
    });
}

/// Go `fmt.Sprintf("%q", s)` 的字符串形态（stdlib `strconv.Quote` 语义）。
///
/// 可打印字符（Go `unicode.IsPrint`＝L/M/N/P/S＋U+0020）原样输出，CJK 等
/// 非 ASCII 可打印字符不转义（`strconv.Quote("中")`＝`"中"`）；`"`/`\` 反斜杠
/// 转义；`\t\n\r` 专用转义；其余非可打印按 `\xHH`（仅 ASCII 控制/DEL）/
/// `\uXXXX`/`\UXXXXXXXX`（小写十六进制）转义，宽度分档同 Go（NBSP 等
/// U+0080-U+00FF 非可打印为 `\uXXXX` 而非 `\xHH`）。
fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            // 可打印：ASCII graphic/空格。
            c if c.is_ascii_graphic() || c == ' ' => out.push(c),
            // 多字节字符可打印近似：`!is_control()`＋`!is_whitespace()` 对
            // L/M/N/P/S 忠实。已登记偏差（不可修近似）：Cf/Zl/Zp 等极少数
            // 格式类字符与 Go `unicode.IsPrint` 可能不一致（std 无 Unicode
            // 类别表，且不得引外部 crate，无法逐一核对）。
            c if !c.is_control() && !c.is_whitespace() => out.push(c),
            // 非可打印：`\xHH` 仅 ASCII 控制/DEL（Go `r < ' ' || r == 0x7f`）。
            // 已登记偏差（返修口径外）：Go 的 `\a\b\f\v` 专用转义未复刻，维持 `\xHH`。
            c if c < ' ' || c == '\x7f' => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod quote_tests {
    use super::go_quote;

    #[test]
    fn go_quote_matches_strconv_quote() {
        assert_eq!(go_quote("com.example.gamma"), "\"com.example.gamma\"");
        assert_eq!(go_quote("a b"), "\"a b\"");
        assert_eq!(go_quote("a\"b"), "\"a\\\"b\"");
        assert_eq!(go_quote("a\\b"), "\"a\\\\b\"");
        assert_eq!(go_quote("a\tb"), "\"a\\tb\"");
        assert_eq!(go_quote("\x1b"), "\"\\x1b\"");
        // Go `strconv.Quote("中")`＝`"中"`：可打印 Unicode 原样，非 `\u4e2d`。
        assert_eq!(go_quote("中"), "\"中\"");
        // NBSP 属 Zs 非 Go `IsPrint`：转义为 `\u00a0`（`\uXXXX` 而非 `\xHH`）。
        assert_eq!(go_quote("\u{00a0}"), "\"\\u00a0\"");
        assert_eq!(go_quote(""), "\"\"");
    }
}
