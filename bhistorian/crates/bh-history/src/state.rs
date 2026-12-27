//! 设备状态与汇总（M1-2-b）。
//!
//! 锚点：`DeviceState`（GO:715-818）、`initStartTimeForAllStates`（GO:826-904）、
//! `topApp`（GO:907-921）、`newDeviceState`（GO:923-940）、`ActivitySummary`（GO:942-1024）、
//! `appendPowerState`（GO:1026-1069）、`newActivitySummary`（GO:1071-1111）、
//! `calTotalSync`（GO:357-377）、`concludeActiveFromState`（GO:1132-1324）、
//! `summarizeActiveState`（GO:1326-1351）。

use std::collections::HashMap;

use crate::types::{
    Dcpu, Dist, Dpst, PowerState, ServiceUID, TsBool, TsInt, TsString, UNKNOWN_SCREEN_ON_REASON,
};

/// `FormatBatteryLevel`（GO:43）。
pub const FORMAT_BATTERY_LEVEL: &str = "batteryLevel";
/// `FormatTotalTime`（GO:44）。
pub const FORMAT_TOTAL_TIME: &str = "totalTime";

/// 瞬时状态机（GO:715-818）。
#[derive(Debug, Clone)]
pub struct DeviceState {
    pub current_time: i64,
    /// 应对 wake reason 异步到达。
    pub last_wakeup_time: i64,
    pub last_wakeup_duration: i64,
    /// 判断 key 是否属于 Dpst 的值。
    pub is_dpst_event: bool,
    pub dpst_token_index: i32,
    /// 处理电池等级变化后才打印的汇总数据。
    pub last_battery_level: TsInt,
    pub cummulative_power_state: HashMap<String, PowerState>,
    pub initial_power_state: HashMap<String, PowerState>,

    pub temperature: TsInt,
    pub voltage: TsInt,
    pub battery_level: TsInt,
    pub brightness: TsInt,
    pub coulomb_charge: TsInt,

    pub phone_state: TsString,
    pub data_connection: TsString,
    pub plug_type: TsString,
    pub charging_status: TsString,
    pub health: TsString,
    pub wifi_suppl: TsString,
    pub phone_signal_strength: TsString,
    pub wifi_signal_strength: TsString,
    pub user_running: TsString,
    pub user_foreground: TsString,
    pub idle_mode: TsString,

    pub cpu_running: TsBool,
    pub sensor_on: TsBool,
    pub gps_on: TsBool,
    pub wifi_full_lock: TsBool,
    pub wifi_scan: TsBool,
    pub wifi_multicast_on: TsBool,
    pub mobile_radio_on: TsBool,
    pub wifi_on: TsBool,
    pub wifi_radio: TsBool,
    pub wifi_running: TsBool,
    pub phone_scanning: TsBool,
    pub ble_scanning: TsBool,
    pub screen_on: TsBool,
    pub plugged: TsBool,
    pub phone_in_call: TsBool,
    pub wake_lock_held: TsBool,
    pub flashlight_on: TsBool,
    pub charging_on: TsBool,
    pub camera_on: TsBool,
    pub video_on: TsBool,
    pub audio_on: TsBool,
    pub low_power_mode_on: TsBool,

    pub wake_lock_holder: ServiceUID,
    pub wakeup_reason: ServiceUID,

    pub sync_intervals: Vec<(i64, i64)>,

    pub active_process_map: HashMap<String, ServiceUID>,
    pub app_syncing_map: HashMap<String, ServiceUID>,
    pub foreground_process_map: HashMap<String, ServiceUID>,
    /// 只可能有一个 top app。
    pub top_application_map: HashMap<String, ServiceUID>,
    pub connectivity_map: HashMap<String, ServiceUID>,
    pub long_wakelock_map: HashMap<String, ServiceUID>,
    pub scheduled_job_map: HashMap<String, ServiceUID>,
    pub tmp_whitelist_map: HashMap<String, ServiceUID>,
    pub wake_lock_map: HashMap<String, ServiceUID>,
    pub alarm_map: HashMap<String, ServiceUID>,

    pub dpst_stats: Dpst,
    pub dcpu_stats: Dcpu,

    /// 尚未实现（GO:816-817）。
    pub bluetooth_on: TsBool,
}

impl Default for DeviceState {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceState {
    /// `newDeviceState`（GO:923-940）：ScreenOn 的 data 为 `unknownScreenOnReason`。
    pub fn new() -> Self {
        Self {
            current_time: 0,
            last_wakeup_time: 0,
            last_wakeup_duration: 0,
            is_dpst_event: false,
            dpst_token_index: 0,
            last_battery_level: TsInt::default(),
            cummulative_power_state: HashMap::new(),
            initial_power_state: HashMap::new(),
            temperature: TsInt::default(),
            voltage: TsInt::default(),
            battery_level: TsInt::default(),
            brightness: TsInt::default(),
            coulomb_charge: TsInt::default(),
            phone_state: TsString::default(),
            data_connection: TsString::default(),
            plug_type: TsString::default(),
            charging_status: TsString::default(),
            health: TsString::default(),
            wifi_suppl: TsString::default(),
            phone_signal_strength: TsString::default(),
            wifi_signal_strength: TsString::default(),
            user_running: TsString::default(),
            user_foreground: TsString::default(),
            idle_mode: TsString::default(),
            cpu_running: TsBool::default(),
            sensor_on: TsBool::default(),
            gps_on: TsBool::default(),
            wifi_full_lock: TsBool::default(),
            wifi_scan: TsBool::default(),
            wifi_multicast_on: TsBool::default(),
            mobile_radio_on: TsBool::default(),
            wifi_on: TsBool::default(),
            wifi_radio: TsBool::default(),
            wifi_running: TsBool::default(),
            phone_scanning: TsBool::default(),
            ble_scanning: TsBool::default(),
            screen_on: TsBool {
                start: 0,
                value: false,
                data: UNKNOWN_SCREEN_ON_REASON.to_string(),
            },
            plugged: TsBool::default(),
            phone_in_call: TsBool::default(),
            wake_lock_held: TsBool::default(),
            flashlight_on: TsBool::default(),
            charging_on: TsBool::default(),
            camera_on: TsBool::default(),
            video_on: TsBool::default(),
            audio_on: TsBool::default(),
            low_power_mode_on: TsBool::default(),
            wake_lock_holder: ServiceUID::default(),
            wakeup_reason: ServiceUID::default(),
            sync_intervals: Vec::new(),
            active_process_map: HashMap::new(),
            app_syncing_map: HashMap::new(),
            foreground_process_map: HashMap::new(),
            top_application_map: HashMap::new(),
            connectivity_map: HashMap::new(),
            long_wakelock_map: HashMap::new(),
            scheduled_job_map: HashMap::new(),
            tmp_whitelist_map: HashMap::new(),
            wake_lock_map: HashMap::new(),
            alarm_map: HashMap::new(),
            dpst_stats: Dpst::default(),
            dcpu_stats: Dcpu::default(),
            bluetooth_on: TsBool::default(),
        }
    }

    /// `initStartTimeForAllStates`（GO:826-904）：从充电切回放电时只重设记账起点。
    pub fn init_start_time_for_all_states(&mut self) {
        let t = self.current_time;
        self.temperature.init_start(t);
        self.voltage.init_start(t);
        self.battery_level.init_start(t);
        self.brightness.init_start(t);
        self.coulomb_charge.init_start(t);
        self.phone_signal_strength.init_start(t);
        self.phone_state.init_start(t);
        self.data_connection.init_start(t);
        self.plug_type.init_start(t);
        self.charging_status.init_start(t);
        self.health.init_start(t);
        self.cpu_running.init_start(t);
        self.sensor_on.init_start(t);
        self.gps_on.init_start(t);
        self.wifi_full_lock.init_start(t);
        self.wifi_scan.init_start(t);
        self.wifi_multicast_on.init_start(t);
        self.mobile_radio_on.init_start(t);
        self.wifi_on.init_start(t);
        self.wifi_radio.init_start(t);
        self.wifi_running.init_start(t);
        self.phone_scanning.init_start(t);
        self.ble_scanning.init_start(t);
        self.screen_on.init_start(t);
        self.plugged.init_start(t);
        self.phone_in_call.init_start(t);
        self.wake_lock_held.init_start(t);
        self.wake_lock_holder.init_start(t);
        self.wakeup_reason.init_start(t);
        self.bluetooth_on.init_start(t);
        self.video_on.init_start(t);
        self.audio_on.init_start(t);
        self.camera_on.init_start(t);
        self.low_power_mode_on.init_start(t);
        self.idle_mode.init_start(t);
        self.flashlight_on.init_start(t);
        self.charging_on.init_start(t);
        self.wifi_suppl.init_start(t);
        self.wifi_signal_strength.init_start(t);
        self.dcpu_stats.init_start(t);
        self.dpst_stats.init_start(t);

        for s in self.active_process_map.values_mut() {
            s.init_start(t);
        }
        for s in self.app_syncing_map.values_mut() {
            s.init_start(t);
        }
        for s in self.foreground_process_map.values_mut() {
            s.init_start(t);
        }
        for s in self.top_application_map.values_mut() {
            s.init_start(t);
        }
        for s in self.connectivity_map.values_mut() {
            s.init_start(t);
        }
        for s in self.long_wakelock_map.values_mut() {
            s.init_start(t);
        }
        for s in self.wake_lock_map.values_mut() {
            s.init_start(t);
        }
        for s in self.scheduled_job_map.values_mut() {
            s.init_start(t);
        }
        for s in self.tmp_whitelist_map.values_mut() {
            s.init_start(t);
        }
        for s in self.alarm_map.values_mut() {
            s.init_start(t);
        }
    }

    /// `topApp`（GO:907-921）：返回 top app 的 map key。
    pub fn top_app(&self) -> Result<Option<String>, String> {
        match self.top_application_map.len() {
            0 => Ok(None),
            1 => Ok(self.top_application_map.keys().next().cloned()),
            n => Err(format!(
                "too many apps simultaneously on top: (|TopApplicationMap| = {})",
                n
            )),
        }
    }
}

/// 聚合区间（GO:942-1024）。
#[derive(Debug, Clone)]
pub struct ActivitySummary {
    pub reason: String,
    pub active: bool,
    pub start_time_ms: i64,
    pub end_time_ms: i64,
    pub initial_battery_level: i64,
    pub final_battery_level: i64,
    pub summary_format: String,

    pub plugged_in_summary: Dist,
    pub screen_on_summary: Dist,
    pub mobile_radio_on_summary: Dist,
    pub wifi_on_summary: Dist,
    pub cpu_running_summary: Dist,

    pub gps_on_summary: Dist,
    pub sensor_on_summary: Dist,
    pub wifi_scan_summary: Dist,
    pub wifi_full_lock_summary: Dist,
    pub wifi_radio_summary: Dist,
    pub wifi_running_summary: Dist,
    pub wifi_multicast_on_summary: Dist,

    pub audio_on_summary: Dist,
    pub camera_on_summary: Dist,
    pub video_on_summary: Dist,
    pub low_power_mode_on_summary: Dist,
    pub flashlight_on_summary: Dist,
    pub charging_on_summary: Dist,

    pub phone_call_summary: Dist,
    pub phone_scan_summary: Dist,

    pub ble_scan_summary: Dist,

    pub total_sync_summary: Dist,

    pub data_connection_summary: HashMap<String, Dist>,
    pub connectivity_summary: HashMap<String, Dist>,
    pub foreground_process_summary: HashMap<String, Dist>,
    pub active_process_summary: HashMap<String, Dist>,
    pub long_wakelock_summary: HashMap<String, Dist>,
    pub top_application_summary: HashMap<String, Dist>,
    pub per_app_sync_summary: HashMap<String, Dist>,
    pub wakeup_reason_summary: HashMap<String, Dist>,
    pub scheduled_job_summary: HashMap<String, Dist>,
    pub tmp_whitelist_summary: HashMap<String, Dist>,
    pub idle_mode_summary: HashMap<String, Dist>,

    pub health_summary: HashMap<String, Dist>,
    pub plug_type_summary: HashMap<String, Dist>,
    pub charging_status_summary: HashMap<String, Dist>,
    pub phone_state_summary: HashMap<String, Dist>,
    pub wake_lock_summary: HashMap<String, Dist>,
    pub wake_lock_detailed_summary: HashMap<String, Dist>,
    pub wifi_suppl_summary: HashMap<String, Dist>,
    pub phone_signal_strength_summary: HashMap<String, Dist>,
    pub wifi_signal_strength_summary: HashMap<String, Dist>,
    pub user_running_summary: HashMap<String, Dist>,
    pub user_foreground_summary: HashMap<String, Dist>,

    pub dpst_stats_summary: Vec<Dpst>,
    pub dcpu_stats_summary: Vec<Dcpu>,
    pub power_state_summary: Vec<PowerState>,

    pub dpst_overall_summary: HashMap<String, i64>,
    pub dcpu_overall_summary: HashMap<String, i64>,

    pub power_state_overall_summary: HashMap<String, PowerState>,

    pub alarm_summary: HashMap<String, Dist>,

    pub date: String,
}

impl ActivitySummary {
    /// `newActivitySummary`（GO:1071-1111）。
    pub fn new(summary_format: &str) -> Self {
        let mut dpst_overall_summary = HashMap::new();
        for key in ["usr", "sys", "io", "irq", "sirq", "idle"] {
            dpst_overall_summary.insert(key.to_string(), 0);
        }
        Self {
            reason: String::new(),
            active: true,
            start_time_ms: 0,
            end_time_ms: 0,
            initial_battery_level: -1,
            final_battery_level: 0,
            summary_format: summary_format.to_string(),
            plugged_in_summary: Dist::default(),
            screen_on_summary: Dist::default(),
            mobile_radio_on_summary: Dist::default(),
            wifi_on_summary: Dist::default(),
            cpu_running_summary: Dist::default(),
            gps_on_summary: Dist::default(),
            sensor_on_summary: Dist::default(),
            wifi_scan_summary: Dist::default(),
            wifi_full_lock_summary: Dist::default(),
            wifi_radio_summary: Dist::default(),
            wifi_running_summary: Dist::default(),
            wifi_multicast_on_summary: Dist::default(),
            audio_on_summary: Dist::default(),
            camera_on_summary: Dist::default(),
            video_on_summary: Dist::default(),
            low_power_mode_on_summary: Dist::default(),
            flashlight_on_summary: Dist::default(),
            charging_on_summary: Dist::default(),
            phone_call_summary: Dist::default(),
            phone_scan_summary: Dist::default(),
            ble_scan_summary: Dist::default(),
            total_sync_summary: Dist::default(),
            data_connection_summary: HashMap::new(),
            connectivity_summary: HashMap::new(),
            foreground_process_summary: HashMap::new(),
            active_process_summary: HashMap::new(),
            long_wakelock_summary: HashMap::new(),
            top_application_summary: HashMap::new(),
            per_app_sync_summary: HashMap::new(),
            wakeup_reason_summary: HashMap::new(),
            scheduled_job_summary: HashMap::new(),
            tmp_whitelist_summary: HashMap::new(),
            idle_mode_summary: HashMap::new(),
            health_summary: HashMap::new(),
            plug_type_summary: HashMap::new(),
            charging_status_summary: HashMap::new(),
            phone_state_summary: HashMap::new(),
            wake_lock_summary: HashMap::new(),
            wake_lock_detailed_summary: HashMap::new(),
            wifi_suppl_summary: HashMap::new(),
            phone_signal_strength_summary: HashMap::new(),
            wifi_signal_strength_summary: HashMap::new(),
            user_running_summary: HashMap::new(),
            user_foreground_summary: HashMap::new(),
            dpst_stats_summary: Vec::new(),
            dcpu_stats_summary: Vec::new(),
            power_state_summary: Vec::new(),
            dpst_overall_summary,
            dcpu_overall_summary: HashMap::new(),
            power_state_overall_summary: HashMap::new(),
            alarm_summary: HashMap::new(),
            date: String::new(),
        }
    }

    /// `appendPowerState`（GO:1026-1069）。
    pub fn append_power_state(&mut self, ps: &mut PowerState) -> Result<(), String> {
        self.power_state_summary.push(ps.clone());

        let name = ps.name.clone();
        if let Some(po) = self.power_state_overall_summary.get(&name) {
            let mut po = po.clone();
            if ps.level != po.level {
                return Err(format!(
                    "power state levels are different. ps = {}, po = {}",
                    ps.level, po.level
                ));
            }
            if ps.name != po.name {
                return Err(format!(
                    "power state names are different. ps = \"{}\", po = \"{}\"",
                    ps.name, po.name
                ));
            }
            let svl = ps.voters.len();
            if svl != po.voters.len() {
                return Err(format!(
                    "power states have different number of voters. ps has {}, po has {}",
                    svl,
                    po.voters.len()
                ));
            }
            let mut combined = PowerState {
                level: po.level,
                name: po.name.clone(),
                time: po.time + ps.time,
                count: po.count + ps.count,
                ..PowerState::default()
            };
            po.voters.sort_by(|a, b| a.name.cmp(&b.name));
            ps.voters.sort_by(|a, b| a.name.cmp(&b.name));
            for i in 0..svl {
                let m = &po.voters[i];
                let s = &ps.voters[i];
                if m.name != s.name {
                    return Err(format!(
                        "power state voter #{} names are different. ps.V = \"{}\", po.V = \"{}\"",
                        i, s.name, m.name
                    ));
                }
                combined.voters.push(crate::types::Voter {
                    name: m.name.clone(),
                    time: m.time + s.time,
                    count: m.count + s.count,
                });
            }
            self.power_state_overall_summary.insert(name, combined);
        } else {
            self.power_state_overall_summary.insert(name, ps.clone());
        }
        Ok(())
    }
}

/// `calTotalSync`（GO:357-377）：合并 sync 区间后求总/最大时长。
pub fn cal_total_sync(state: &DeviceState) -> Dist {
    let mut d = Dist {
        num: state.sync_intervals.len() as i32,
        ..Dist::default()
    };
    let intervals = merge_events(&state.sync_intervals);
    for (start, end) in intervals {
        let duration = end - start;
        d.total_duration = d.total_duration.wrapping_add(duration);
        if duration > d.max_duration {
            d.max_duration = duration;
        }
    }
    d
}

/// `csv.MergeEvents`（冻结树 `csv/events.go:109-129`）：按 start 排序后合并重叠区间。
fn merge_events(events: &[(i64, i64)]) -> Vec<(i64, i64)> {
    if events.is_empty() {
        return Vec::new();
    }
    let mut sorted = events.to_vec();
    sorted.sort_by_key(|e| e.0);
    let mut res = Vec::new();
    let mut prev = sorted[0];
    for cur in &sorted[1..] {
        if prev.1 < cur.0 {
            res.push(prev);
            prev = *cur;
        } else {
            prev = (prev.0, prev.1.max(cur.1));
        }
    }
    res.push(prev);
    res
}

/// `concludeActiveFromState`（GO:1132-1324）。
pub fn conclude_active_from_state(state: &mut DeviceState, summary: &mut ActivitySummary) {
    if state.battery_level.value != summary.final_battery_level {
        state.battery_level.start = state.current_time;
    }

    let cur = state.current_time;
    let active = summary.active;
    let start_ms = summary.start_time_ms;

    // 布尔状态（GO:1142-1203）。
    state
        .cpu_running
        .update_summary(cur, active, start_ms, &mut summary.cpu_running_summary);
    state
        .screen_on
        .update_summary(cur, active, start_ms, &mut summary.screen_on_summary);
    state
        .phone_in_call
        .update_summary(cur, active, start_ms, &mut summary.phone_call_summary);
    state.mobile_radio_on.update_summary(
        cur,
        active,
        start_ms,
        &mut summary.mobile_radio_on_summary,
    );
    state
        .phone_scanning
        .update_summary(cur, active, start_ms, &mut summary.phone_scan_summary);
    state
        .ble_scanning
        .update_summary(cur, active, start_ms, &mut summary.ble_scan_summary);
    state
        .wifi_on
        .update_summary(cur, active, start_ms, &mut summary.wifi_on_summary);
    state
        .wifi_full_lock
        .update_summary(cur, active, start_ms, &mut summary.wifi_full_lock_summary);
    state
        .wifi_radio
        .update_summary(cur, active, start_ms, &mut summary.wifi_radio_summary);
    state
        .wifi_running
        .update_summary(cur, active, start_ms, &mut summary.wifi_running_summary);
    state
        .plugged
        .update_summary(cur, active, start_ms, &mut summary.plugged_in_summary);
    state
        .gps_on
        .update_summary(cur, active, start_ms, &mut summary.gps_on_summary);
    state
        .sensor_on
        .update_summary(cur, active, start_ms, &mut summary.sensor_on_summary);
    state
        .wifi_scan
        .update_summary(cur, active, start_ms, &mut summary.wifi_scan_summary);
    state.wifi_multicast_on.update_summary(
        cur,
        active,
        start_ms,
        &mut summary.wifi_multicast_on_summary,
    );
    state
        .idle_mode
        .update_summary(cur, active, start_ms, &mut summary.idle_mode_summary);
    state
        .audio_on
        .update_summary(cur, active, start_ms, &mut summary.audio_on_summary);
    state
        .camera_on
        .update_summary(cur, active, start_ms, &mut summary.camera_on_summary);
    state
        .flashlight_on
        .update_summary(cur, active, start_ms, &mut summary.flashlight_on_summary);
    state
        .video_on
        .update_summary(cur, active, start_ms, &mut summary.video_on_summary);
    state
        .charging_on
        .update_summary(cur, active, start_ms, &mut summary.charging_on_summary);

    // 字符串状态（GO:1205-1229）。
    state
        .phone_state
        .update_summary(cur, active, start_ms, &mut summary.phone_state_summary);
    state.data_connection.update_summary(
        cur,
        active,
        start_ms,
        &mut summary.data_connection_summary,
    );
    state
        .plug_type
        .update_summary(cur, active, start_ms, &mut summary.plug_type_summary);
    state.charging_status.update_summary(
        cur,
        active,
        start_ms,
        &mut summary.charging_status_summary,
    );
    state
        .health
        .update_summary(cur, active, start_ms, &mut summary.health_summary);
    state
        .wifi_suppl
        .update_summary(cur, active, start_ms, &mut summary.wifi_suppl_summary);
    state.phone_signal_strength.update_summary(
        cur,
        active,
        start_ms,
        &mut summary.phone_signal_strength_summary,
    );
    state.wifi_signal_strength.update_summary(
        cur,
        active,
        start_ms,
        &mut summary.wifi_signal_strength_summary,
    );

    // wake_reason / wake_lock（GO:1232-1240）。
    if !state.wakeup_reason.service.is_empty() {
        state.wakeup_reason.update_summary(
            cur,
            active,
            start_ms,
            &mut summary.wakeup_reason_summary,
        );
    }
    if state.wake_lock_held.value {
        state.wake_lock_holder.update_summary(
            cur,
            active,
            start_ms,
            &mut summary.wake_lock_summary,
        );
    }

    // 进程 / sync / 长 wakelock / wakelock_in / alarm（GO:1244-1290）。
    for suid in state.active_process_map.values_mut() {
        suid.update_summary(cur, active, start_ms, &mut summary.active_process_summary);
    }
    for suid in state.foreground_process_map.values_mut() {
        suid.update_summary(
            cur,
            active,
            start_ms,
            &mut summary.foreground_process_summary,
        );
    }
    // Top application：仅 Start < CurrentTime 才结算（GO:1255-1259）。
    for suid in state.top_application_map.values_mut() {
        if suid.start < cur {
            suid.update_summary(cur, active, start_ms, &mut summary.top_application_summary);
        }
    }
    // Sync application：先追加区间，再结算（GO:1262-1275）。
    let mut intervals = Vec::new();
    for suid in state.app_syncing_map.values() {
        let start = if suid.start == 0 {
            start_ms
        } else {
            suid.start
        };
        if active {
            intervals.push((start, cur));
        }
    }
    state.sync_intervals.extend(intervals);
    for suid in state.app_syncing_map.values_mut() {
        suid.update_summary(cur, active, start_ms, &mut summary.per_app_sync_summary);
    }
    for suid in state.long_wakelock_map.values_mut() {
        suid.update_summary(cur, active, start_ms, &mut summary.long_wakelock_summary);
    }
    for suid in state.wake_lock_map.values_mut() {
        suid.update_summary(
            cur,
            active,
            start_ms,
            &mut summary.wake_lock_detailed_summary,
        );
    }
    for suid in state.alarm_map.values_mut() {
        suid.update_summary(cur, active, start_ms, &mut summary.alarm_summary);
    }

    // Connectivity changes（GO:1292-1305）。
    for (t, suid) in state.connectivity_map.iter_mut() {
        if suid.start == 0 {
            suid.start = start_ms;
        }
        if active {
            let duration = cur - suid.start;
            summary
                .connectivity_summary
                .entry(t.clone())
                .or_default()
                .add_duration(duration);
        }
        suid.start = cur;
    }

    // Date：UTC 格式化（GO:1307-1308）。
    summary.date = format_utc_date(summary.start_time_ms);

    for suid in state.scheduled_job_map.values_mut() {
        suid.update_summary(cur, active, start_ms, &mut summary.scheduled_job_summary);
    }
    for suid in state.tmp_whitelist_map.values_mut() {
        suid.update_summary(cur, active, start_ms, &mut summary.tmp_whitelist_summary);
    }
}

/// `summarizeActiveState`（GO:1326-1351）。
pub fn summarize_active_state(
    state: &mut DeviceState,
    summary: &mut ActivitySummary,
    summaries: &mut Vec<ActivitySummary>,
    reset: bool,
    reason: &str,
) {
    if summary.start_time_ms != summary.end_time_ms {
        summary.reason = reason.to_string();
        conclude_active_from_state(state, summary);
        summary.total_sync_summary = cal_total_sync(state);
        summaries.push(summary.clone());
    }

    let format = summary.summary_format.clone();
    *summary = ActivitySummary::new(&format);
    state.sync_intervals.clear();

    if !reset {
        summary.start_time_ms = state.current_time;
        summary.end_time_ms = state.current_time;
        summary.initial_battery_level = state.battery_level.value;
        summary.final_battery_level = state.battery_level.value;
    } else {
        *state = DeviceState::new();
    }
}

/// `time.Unix(0, ms*1e6)` 的 UTC `YYYY-MM-DD`（GO:1307-1308）。
fn format_utc_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    format!("{}-{:02}-{:02}", y, m, d)
}

/// Howard Hinnant `civil_from_days`：日内天数 → (year, month, day)。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_date_matches_go_time_format() {
        assert_eq!(format_utc_date(1_422_620_451_417), "2015-01-30");
        assert_eq!(format_utc_date(0), "1970-01-01");
    }

    #[test]
    fn merge_events_merges_overlaps() {
        let merged = merge_events(&[(10, 20), (15, 25), (30, 40), (35, 35)]);
        assert_eq!(merged, vec![(10, 25), (30, 40)]);
    }
}
