//! bh_checkin_model — official Battery Historian checkin semantic model.
//!
//! Read-only replay of the official `checkinparse` rules for the CHECKIN
//! BATTERYSTATS `l`/`i` lines: proto types (float32 rounding, int32/int64),
//! `parseLine` slot semantics, v14+ `m` dummy columns, controller C0 layout,
//! App name resolution (`processAppInfo`), `postProcessSystem` /
//! `postProcessApp`, and the presenter-level App Stats predictions.
//!
//! The proto field-order tables `F_*` below were generated from Battery
//! Historian's `pb/batterystats_proto/batterystats.pb.go`
//! (tuple = json field name, type code,
//! proto field number; codes: f=f32 d=f64 i=i32 q=i64 s=string
//! m=message/repeated/enum-typed field).  They are kept in this file so the
//! module is self-contained.

use std::collections::{BTreeMap, HashSet};

use bh_checkin::scrub_job_name;
use bh_domain::entity::app_id as domain_app_id;
use bh_history::uidmap::{group_name, guess_package, known_uid, package_uid_group_name};
use bh_history::{scrub_pii, PackageInfo};
use serde::Serialize;

// ---------------------------------------------------------------------------
// Generated proto field-order tables (source: batterystats.pb.go)
// ---------------------------------------------------------------------------

const F_BATTERY: &[(&str, char, i32)] = &[
    ("start_count", 'f', 1),
    ("battery_realtime_msec", 'f', 2),
    ("battery_uptime_msec", 'f', 3),
    ("total_realtime_msec", 'f', 4),
    ("total_uptime_msec", 'f', 5),
    ("start_clock_time_msec", 'q', 6),
    ("screen_off_realtime_msec", 'f', 7),
    ("screen_off_uptime_msec", 'f', 8),
    ("estimated_battery_capacity_mah", 'q', 9),
    ("min_learned_battery_capacity_uah", 'q', 10),
    ("max_learned_battery_capacity_uah", 'q', 11),
];
const F_BATTERY_DISCHARGE: &[(&str, char, i32)] = &[
    ("lower_bound", 'f', 1),
    ("upper_bound", 'f', 2),
    ("screen_on", 'f', 3),
    ("screen_off", 'f', 4),
    ("total_mah", 'q', 5),
    ("total_mah_screen_off", 'q', 6),
];
const F_BATTERY_LEVEL: &[(&str, char, i32)] = &[("start_level", 'f', 1), ("current_level", 'f', 2)];
const F_CHARGE_TIME_REMAINING: &[(&str, char, i32)] = &[("usec", 'q', 1)];
const F_DISCHARGE_TIME_REMAINING: &[(&str, char, i32)] = &[("usec", 'q', 1)];
const F_GLOBAL_BLUETOOTH: &[(&str, char, i32)] = &[
    ("bluetooth_idle_time_msec", 'f', 1),
    ("bluetooth_rx_time_msec", 'f', 2),
    ("bluetooth_tx_time_msec", 'f', 3),
    ("bluetooth_power_mah", 'f', 4),
];
const F_GLOBAL_NETWORK: &[(&str, char, i32)] = &[
    ("mobile_bytes_rx", 'f', 1),
    ("mobile_bytes_tx", 'f', 2),
    ("wifi_bytes_rx", 'f', 3),
    ("wifi_bytes_tx", 'f', 4),
    ("mobile_packets_rx", 'f', 5),
    ("mobile_packets_tx", 'f', 6),
    ("wifi_packets_rx", 'f', 7),
    ("wifi_packets_tx", 'f', 8),
    ("bt_bytes_rx", 'q', 9),
    ("bt_bytes_tx", 'q', 10),
];
const F_GLOBAL_WIFI: &[(&str, char, i32)] = &[
    ("wifi_on_time_msec", 'f', 1),
    ("wifi_running_time_msec", 'f', 2),
    ("wifi_idle_time_msec", 'f', 3),
    ("wifi_rx_time_msec", 'f', 4),
    ("wifi_tx_time_msec", 'f', 5),
    ("wifi_power_mah", 'f', 6),
];
const F_KERNEL_WAKELOCK: &[(&str, char, i32)] = &[
    ("name", 's', 1),
    ("time_msec", 'f', 2),
    ("count", 'f', 3),
    ("current_duration_msec", 'q', 4),
    ("max_duration_msec", 'q', 5),
];
const F_MISC: &[(&str, char, i32)] = &[
    ("screen_on_time_msec", 'f', 1),
    ("screen_off_time_msec", 'f', 2),
    ("phone_on_time_msec", 'f', 3),
    ("wifi_on_time_msec", 'f', 4),
    ("wifi_running_time_msec", 'f', 5),
    ("bluetooth_on_time_msec", 'f', 6),
    ("mobile_bytes_rx", 'f', 7),
    ("mobile_bytes_tx", 'f', 8),
    ("wifi_bytes_rx", 'f', 9),
    ("wifi_bytes_tx", 'f', 10),
    ("full_wakelock_time_msec", 'f', 11),
    ("partial_wakelock_time_msec", 'f', 12),
    ("mobile_active_time_msec", 'f', 13),
    ("mobile_active_adjusted_time_msec", 'f', 14),
    ("interactive_time_msec", 'f', 15),
    ("low_power_mode_enabled_time_msec", 'f', 16),
    ("connectivity_changes", 'f', 17),
    ("device_idle_mode_enabled_time_msec", 'f', 18),
    ("device_idle_mode_enabled_count", 'f', 19),
    ("device_idling_time_msec", 'f', 20),
    ("device_idling_count", 'f', 21),
    ("mobile_active_count", 'f', 22),
    ("mobile_active_unknown_time", 'f', 23),
    ("device_light_idle_mode_enabled_time_msec", 'q', 24),
    ("device_light_idle_mode_enabled_count", 'i', 25),
    ("device_light_idling_time_msec", 'q', 26),
    ("device_light_idling_count", 'i', 27),
    ("max_device_light_idle_mode_enabled_time_msec", 'q', 28),
    ("max_device_idle_mode_enabled_time_msec", 'q', 29),
];
const F_POWER_USE_SUMMARY: &[(&str, char, i32)] = &[
    ("battery_capacity_mah", 'f', 1),
    ("computed_power_mah", 'f', 2),
    ("min_drained_power_mah", 'f', 3),
    ("max_drained_power_mah", 'f', 4),
];
const F_SIGNAL_SCANNING_TIME: &[(&str, char, i32)] = &[("time_msec", 'f', 1)];
const F_WAKEUP_REASON: &[(&str, char, i32)] =
    &[("name", 's', 1), ("time_msec", 'f', 2), ("count", 'f', 3)];
const F_APP_APK_SERVICE: &[(&str, char, i32)] = &[
    ("name", 's', 1),
    ("start_time_msec", 'f', 2),
    ("starts", 'f', 3),
    ("launches", 'f', 4),
];
const F_APP_AUDIO: &[(&str, char, i32)] = &[("total_time_msec", 'f', 1), ("count", 'f', 2)];
const F_APP_BLUETOOTH_MISC: &[(&str, char, i32)] = &[
    ("ble_scan_time_msec", 'q', 1),
    ("ble_scan_count", 'i', 2),
    ("ble_scan_count_bg", 'i', 3),
    ("ble_scan_actual_time_msec", 'q', 4),
    ("ble_scan_actual_time_msec_bg", 'q', 5),
    ("ble_scan_result_count", 'i', 6),
];
const F_APP_CAMERA: &[(&str, char, i32)] = &[("total_time_msec", 'f', 1), ("count", 'f', 2)];
const F_APP_CPU: &[(&str, char, i32)] = &[
    ("user_time_ms", 'f', 1),
    ("system_time_ms", 'f', 2),
    ("power_ma_ms", 'f', 3),
];
const F_APP_FLASHLIGHT: &[(&str, char, i32)] = &[("total_time_msec", 'f', 1), ("count", 'f', 2)];
const F_APP_FOREGROUND: &[(&str, char, i32)] = &[("total_time_msec", 'f', 1), ("count", 'f', 2)];
const F_APP_NETWORK: &[(&str, char, i32)] = &[
    ("mobile_bytes_rx", 'f', 1),
    ("mobile_bytes_tx", 'f', 2),
    ("wifi_bytes_rx", 'f', 3),
    ("wifi_bytes_tx", 'f', 4),
    ("mobile_packets_rx", 'f', 5),
    ("mobile_packets_tx", 'f', 6),
    ("wifi_packets_rx", 'f', 7),
    ("wifi_packets_tx", 'f', 8),
    ("mobile_active_time_msec", 'f', 9),
    ("mobile_active_count", 'f', 10),
    ("bt_bytes_rx", 'q', 11),
    ("bt_bytes_tx", 'q', 12),
    ("mobile_wakeup_count", 'i', 13),
    ("wifi_wakeup_count", 'i', 14),
    ("mobile_bytes_bg_rx", 'q', 15),
    ("mobile_bytes_bg_tx", 'q', 16),
    ("wifi_bytes_bg_rx", 'q', 17),
    ("wifi_bytes_bg_tx", 'q', 18),
    ("mobile_packets_bg_rx", 'q', 19),
    ("mobile_packets_bg_tx", 'q', 20),
    ("wifi_packets_bg_rx", 'q', 21),
    ("wifi_packets_bg_tx", 'q', 22),
];
const F_APP_PROCESS: &[(&str, char, i32)] = &[
    ("name", 's', 1),
    ("user_time_msec", 'f', 2),
    ("system_time_msec", 'f', 3),
    ("foreground_time_msec", 'f', 4),
    ("starts", 'f', 5),
    ("anrs", 'f', 6),
    ("crashes", 'f', 7),
];
const F_APP_SCHEDULED_JOB: &[(&str, char, i32)] = &[
    ("name", 's', 1),
    ("total_time_msec", 'f', 2),
    ("count", 'f', 3),
    ("background_time_msec", 'q', 4),
    ("background_count", 'i', 5),
];
const F_APP_SENSOR: &[(&str, char, i32)] = &[
    ("number", 'i', 1),
    ("total_time_msec", 'f', 2),
    ("count", 'f', 3),
    ("background_count", 'i', 4),
    ("actual_time_msec", 'q', 5),
    ("background_actual_time_msec", 'q', 6),
];
const F_APP_STATE_TIME: &[(&str, char, i32)] = &[
    ("foreground_time_msec", 'f', 1),
    ("active_time_msec", 'f', 2),
    ("cached_time_msec", 'f', 3),
    ("top_time_msec", 'q', 4),
    ("foreground_service_time_msec", 'q', 5),
    ("top_sleeping_time_msec", 'q', 6),
    ("background_time_msec", 'q', 7),
];
const F_APP_SYNC: &[(&str, char, i32)] = &[
    ("name", 's', 1),
    ("total_time_msec", 'f', 2),
    ("count", 'f', 3),
    ("background_time_msec", 'q', 4),
    ("background_count", 'i', 5),
];
const F_APP_VIBRATOR: &[(&str, char, i32)] = &[("total_time_msec", 'f', 1), ("count", 'f', 2)];
const F_APP_VIDEO: &[(&str, char, i32)] = &[("total_time_msec", 'f', 1), ("count", 'f', 2)];
const F_APP_WAKEUP_ALARM: &[(&str, char, i32)] = &[("name", 's', 1), ("count", 'i', 2)];
const F_APP_WIFI: &[(&str, char, i32)] = &[
    ("full_wifi_lock_time_msec", 'f', 1),
    ("scan_time_msec", 'f', 2),
    ("running_time_msec", 'f', 3),
    ("scan_count", 'f', 4),
    ("idle_time_msec", 'f', 5),
    ("rx_time_msec", 'f', 6),
    ("tx_time_msec", 'f', 7),
    ("scan_count_bg", 'i', 8),
    ("scan_actual_time_msec", 'q', 9),
    ("scan_actual_time_msec_bg", 'q', 10),
];

// ---------------------------------------------------------------------------
// Public input / output types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct BhSensorInfo {
    pub name: String,
    /// Non-empty only when the sensor has a known type; display appends " ({type})".
    pub sensor_type: String,
}

#[derive(Debug, Clone)]
pub struct BhCheckinModelInput<'a> {
    pub report_text: &'a str,
    pub report_version_hint: i32,
    pub pkgs: &'a [PackageInfo],
    pub sensors: &'a BTreeMap<i32, BhSensorInfo>,
    pub device: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BhCheckinModel {
    pub report_version: i32,
    pub device: String,
    pub build_id: String,
    pub fingerprint: String,
    pub power_use_summary: PowerUseSummary,
    pub system: BhSystem,
    pub apps: Vec<BhApp>,
    #[serde(skip)]
    pub sensors: BTreeMap<i32, BhSensorInfo>,
}

// ---- System proto model (field names match proto JSON names) ----

#[derive(Debug, Clone, Default, Serialize)]
pub struct Battery {
    pub start_count: f32,
    pub battery_realtime_msec: f32,
    pub battery_uptime_msec: f32,
    pub total_realtime_msec: f32,
    pub total_uptime_msec: f32,
    pub start_clock_time_msec: i64,
    pub screen_off_realtime_msec: f32,
    pub screen_off_uptime_msec: f32,
    pub estimated_battery_capacity_mah: i64,
    pub min_learned_battery_capacity_uah: i64,
    pub max_learned_battery_capacity_uah: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BatteryDischarge {
    pub lower_bound: f32,
    pub upper_bound: f32,
    pub screen_on: f32,
    pub screen_off: f32,
    pub total_mah: i64,
    pub total_mah_screen_off: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BatteryLevel {
    pub start_level: f32,
    pub current_level: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Misc {
    pub screen_on_time_msec: f32,
    pub screen_off_time_msec: f32,
    pub phone_on_time_msec: f32,
    pub wifi_on_time_msec: f32,
    pub wifi_running_time_msec: f32,
    pub bluetooth_on_time_msec: f32,
    pub mobile_bytes_rx: f32,
    pub mobile_bytes_tx: f32,
    pub wifi_bytes_rx: f32,
    pub wifi_bytes_tx: f32,
    pub full_wakelock_time_msec: f32,
    pub partial_wakelock_time_msec: f32,
    pub mobile_active_time_msec: f32,
    pub mobile_active_adjusted_time_msec: f32,
    pub interactive_time_msec: f32,
    pub low_power_mode_enabled_time_msec: f32,
    pub connectivity_changes: f32,
    pub device_idle_mode_enabled_time_msec: f32,
    pub device_idle_mode_enabled_count: f32,
    pub device_idling_time_msec: f32,
    pub device_idling_count: f32,
    pub mobile_active_count: f32,
    pub mobile_active_unknown_time: f32,
    pub device_light_idle_mode_enabled_time_msec: i64,
    pub device_light_idle_mode_enabled_count: i32,
    pub device_light_idling_time_msec: i64,
    pub device_light_idling_count: i32,
    pub max_device_light_idle_mode_enabled_time_msec: i64,
    pub max_device_idle_mode_enabled_time_msec: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GlobalNetwork {
    pub mobile_bytes_rx: f32,
    pub mobile_bytes_tx: f32,
    pub wifi_bytes_rx: f32,
    pub wifi_bytes_tx: f32,
    pub mobile_packets_rx: f32,
    pub mobile_packets_tx: f32,
    pub wifi_packets_rx: f32,
    pub wifi_packets_tx: f32,
    pub bt_bytes_rx: i64,
    pub bt_bytes_tx: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GlobalWifi {
    pub wifi_on_time_msec: f32,
    pub wifi_running_time_msec: f32,
    pub wifi_idle_time_msec: f32,
    pub wifi_rx_time_msec: f32,
    pub wifi_tx_time_msec: f32,
    pub wifi_power_mah: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GlobalBluetooth {
    pub bluetooth_idle_time_msec: f32,
    pub bluetooth_rx_time_msec: f32,
    pub bluetooth_tx_time_msec: f32,
    pub bluetooth_power_mah: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SignalScanningTime {
    pub time_msec: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TxLevel {
    pub level: i32,
    pub time_msec: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ControllerActivity {
    pub idle_time_msec: i64,
    pub rx_time_msec: i64,
    pub power_mah: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tx: Vec<TxLevel>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct KernelWakelock {
    pub name: String,
    pub time_msec: f32,
    pub count: f32,
    pub current_duration_msec: i64,
    pub max_duration_msec: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct WakeupReason {
    pub name: String,
    pub time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PowerUseSummary {
    pub battery_capacity_mah: f32,
    pub computed_power_mah: f32,
    pub min_drained_power_mah: f32,
    pub max_drained_power_mah: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SystemPowerUseItem {
    pub name: i32,
    pub computed_power_mah: f32,
    /// 现代组件的内部展示名；旧 proto 数值项保持 None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modern_name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScreenBrightnessEntry {
    pub name: i32,
    pub time_msec: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TimeCountEntry {
    pub name: i32,
    pub time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StepData {
    pub time_msec: f32,
    pub level: f32,
    pub display_state: i32,
    pub power_save_mode: i32,
    pub idle_mode: i32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ChargeTimeRemaining {
    pub usec: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DischargeTimeRemaining {
    pub usec: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BhSystem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<Battery>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_discharge: Option<BatteryDischarge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_level: Option<BatteryLevel>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub charge_step: Vec<StepData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charge_time_remaining: Option<ChargeTimeRemaining>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub data_connection: Vec<TimeCountEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub discharge_step: Vec<StepData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discharge_time_remaining: Option<DischargeTimeRemaining>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_modem_controller: Option<ControllerActivity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_network: Option<GlobalNetwork>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_wifi: Option<GlobalWifi>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_wifi_controller: Option<ControllerActivity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_bluetooth: Option<GlobalBluetooth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_bluetooth_controller: Option<ControllerActivity>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kernel_wakelock: Vec<KernelWakelock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub misc: Option<Misc>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub power_use_item: Vec<SystemPowerUseItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_use_summary: Option<PowerUseSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screen_brightness: Vec<ScreenBrightnessEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal_scanning_time: Option<SignalScanningTime>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub signal_strength: Vec<TimeCountEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wakeup_reason: Vec<WakeupReason>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wifi_signal_strength: Vec<TimeCountEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wifi_supplicant_state: Vec<TimeCountEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wifi_state: Vec<TimeCountEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bluetooth_state: Vec<TimeCountEntry>,
}

// ---- App proto model ----

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppApkService {
    pub name: String,
    pub start_time_msec: f32,
    pub starts: f32,
    pub launches: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppApk {
    pub wakeups: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub service: Vec<AppApkService>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppChild {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apk: Option<AppApk>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppCounterPair {
    pub total_time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppAudio {
    pub total_time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppBluetoothMisc {
    pub ble_scan_time_msec: i64,
    pub ble_scan_count: i32,
    pub ble_scan_count_bg: i32,
    pub ble_scan_actual_time_msec: i64,
    pub ble_scan_actual_time_msec_bg: i64,
    pub ble_scan_result_count: i32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppCamera {
    pub total_time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppCpu {
    pub user_time_ms: f32,
    pub system_time_ms: f32,
    pub power_ma_ms: f32,
    pub power_ma_ms_present: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppFlashlight {
    pub total_time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppForeground {
    pub total_time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppNetwork {
    pub mobile_bytes_rx: f32,
    pub mobile_bytes_tx: f32,
    pub wifi_bytes_rx: f32,
    pub wifi_bytes_tx: f32,
    pub mobile_packets_rx: f32,
    pub mobile_packets_tx: f32,
    pub wifi_packets_rx: f32,
    pub wifi_packets_tx: f32,
    pub mobile_active_time_msec: f32,
    pub mobile_active_count: f32,
    pub bt_bytes_rx: i64,
    pub bt_bytes_tx: i64,
    pub mobile_wakeup_count: i32,
    pub wifi_wakeup_count: i32,
    pub mobile_bytes_bg_rx: i64,
    pub mobile_bytes_bg_tx: i64,
    pub wifi_bytes_bg_rx: i64,
    pub wifi_bytes_bg_tx: i64,
    pub mobile_packets_bg_rx: i64,
    pub mobile_packets_bg_tx: i64,
    pub wifi_packets_bg_rx: i64,
    pub wifi_packets_bg_tx: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppPowerUseItem {
    pub computed_power_mah: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppProcess {
    pub name: String,
    pub user_time_msec: f32,
    pub system_time_msec: f32,
    pub foreground_time_msec: f32,
    pub starts: f32,
    pub anrs: f32,
    pub crashes: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppScheduledJob {
    pub name: String,
    pub total_time_msec: f32,
    pub count: f32,
    pub background_time_msec: i64,
    pub background_count: i32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppSensor {
    pub number: i32,
    pub total_time_msec: f32,
    pub count: f32,
    pub background_count: i32,
    pub actual_time_msec: i64,
    pub background_actual_time_msec: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppStateTime {
    pub foreground_time_msec: f32,
    pub active_time_msec: f32,
    pub cached_time_msec: f32,
    pub top_time_msec: i64,
    pub foreground_service_time_msec: i64,
    pub top_sleeping_time_msec: i64,
    pub background_time_msec: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppSync {
    pub name: String,
    pub total_time_msec: f32,
    pub count: f32,
    pub background_time_msec: i64,
    pub background_count: i32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppUserActivity {
    pub name: i32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppVibrator {
    pub total_time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppVideo {
    pub total_time_msec: f32,
    pub count: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppWakeupAlarm {
    pub name: String,
    pub count: i32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppWifi {
    pub full_wifi_lock_time_msec: f32,
    pub scan_time_msec: f32,
    pub running_time_msec: f32,
    pub scan_count: f32,
    pub idle_time_msec: f32,
    pub rx_time_msec: f32,
    pub tx_time_msec: f32,
    pub scan_count_bg: i32,
    pub scan_actual_time_msec: i64,
    pub scan_actual_time_msec_bg: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppWakelock {
    pub name: String,
    pub full_time_msec: f32,
    pub full_count: f32,
    pub full_current_duration_msec: i64,
    pub full_max_duration_msec: i64,
    pub full_total_duration_msec: i64,
    pub partial_time_msec: f32,
    pub partial_count: f32,
    pub partial_current_duration_msec: i64,
    pub partial_max_duration_msec: i64,
    pub partial_total_duration_msec: i64,
    pub window_time_msec: f32,
    pub window_count: f32,
    pub window_current_duration_msec: i64,
    pub window_max_duration_msec: i64,
    pub window_total_duration_msec: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BhApp {
    pub uid: i32,
    /// `processAppInfo` result before presenter's UNKNOWN fallback (may be empty).
    pub name: String,
    /// Presenter effective name: `name` or `UNKNOWN_<uid>`.
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_name: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub child: Vec<AppChild>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_child: Option<AppChild>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apk: Option<AppApk>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<AppAudio>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bluetooth_controller: Option<ControllerActivity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bluetooth_misc: Option<AppBluetoothMisc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<AppCamera>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<AppCpu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flashlight: Option<AppFlashlight>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<AppForeground>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modem_controller: Option<ControllerActivity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<AppNetwork>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_use_item: Option<AppPowerUseItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub process: Vec<AppProcess>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scheduled_job: Vec<AppScheduledJob>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sensor: Vec<AppSensor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_time: Option<AppStateTime>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sync: Vec<AppSync>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub user_activity: Vec<AppUserActivity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vibrator: Option<AppVibrator>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<AppVideo>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wakelock: Vec<AppWakelock>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wakeup_alarm: Vec<AppWakeupAlarm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wifi: Option<AppWifi>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wifi_controller: Option<ControllerActivity>,
    #[serde(skip)]
    pub device_power_prediction: f32,
    #[serde(skip)]
    pub cpu_power_prediction: f32,
}

// ---- Presenter view helpers ----

#[derive(Debug, Clone, Serialize)]
pub struct BhSensorView {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Type")]
    pub sensor_type: String,
    #[serde(rename = "Version")]
    pub version: i32,
    #[serde(rename = "Number")]
    pub number: i32,
    #[serde(rename = "TotalTimeMs")]
    pub total_time_ms: i64,
    #[serde(rename = "Count")]
    pub count: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct BhUserActivityView {
    #[serde(rename = "Type")]
    pub type_name: String,
    #[serde(rename = "Count")]
    pub count: f32,
}
#[derive(Debug, Clone, Serialize)]
pub struct BhWakeupReasonView {
    pub index: usize,
    pub raw_name: String,
    pub display_name: String,
    pub title: String,
}

impl BhApp {
    pub fn user_activity_type_name(name: i32) -> String {
        match name {
            0 => "OTHER".to_string(),
            1 => "BUTTON".to_string(),
            2 => "TOUCH".to_string(),
            3 => "ACCESSIBILITY".to_string(),
            v => v.to_string(),
        }
    }

    pub fn user_activity_views(&self) -> Vec<BhUserActivityView> {
        self.user_activity
            .iter()
            .map(|u| BhUserActivityView {
                type_name: Self::user_activity_type_name(u.name),
                count: u.count,
            })
            .collect()
    }

    /// Presenter `parseAppStats` sensor decoration (unknown fallback `unknown sensor (#N)`).
    pub fn sensor_views(&self, sensors: &BTreeMap<i32, BhSensorInfo>) -> Vec<BhSensorView> {
        self.sensor
            .iter()
            .map(|s| {
                let (name, sensor_type) = match sensors.get(&s.number) {
                    Some(info) => (info.name.clone(), info.sensor_type.clone()),
                    None => (format!("unknown sensor (#{})", s.number), String::new()),
                };
                BhSensorView {
                    name,
                    sensor_type,
                    version: 0,
                    number: s.number,
                    total_time_ms: s.total_time_msec as i64,
                    count: s.count,
                }
            })
            .collect()
    }
}

impl BhCheckinModel {
    pub fn app_by_uid(&self, uid: i32) -> Option<&BhApp> {
        self.apps.iter().find(|a| a.uid == uid)
    }

    /// Presenter `byName` order: byte-ascending on effective App.Name.
    pub fn apps_by_name(&self) -> Vec<&BhApp> {
        let mut out: Vec<&BhApp> = self.apps.iter().collect();
        out.sort_by(|a, b| a.display_name.as_bytes().cmp(b.display_name.as_bytes()));
        out
    }

    pub fn device_power_prediction(&self, app: &BhApp) -> f32 {
        app.device_power_prediction
    }

    pub fn cpu_power_prediction(&self, app: &BhApp) -> f32 {
        app.cpu_power_prediction
    }

    /// Presenter `decodeWakeupReasons`: `display_name` is `"<decoded> (<raw>)"`
    /// when decoding succeeds, otherwise the raw name; `title` is raw only on
    /// successful decode, otherwise empty. `device` comes from the model.
    pub fn wakeup_reason_views(&self) -> Vec<BhWakeupReasonView> {
        self.system
            .wakeup_reason
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let d = bh_checkin::decode_wakeup_reason(&self.device, &w.name);
                BhWakeupReasonView {
                    index: i,
                    raw_name: w.name.clone(),
                    display_name: d.name,
                    title: d.title,
                }
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Scalar line parsing (Go parseLine / parseValue / sliceparse)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Val {
    F(f32),
    I(i64),
    S(String),
}

struct LineVals {
    spec: &'static [(&'static str, char, i32)],
    vals: Vec<Val>,
}

impl LineVals {
    fn idx(&self, name: &str) -> Option<usize> {
        self.spec.iter().position(|(n, _, _)| *n == name)
    }
    fn get(&self, name: &str) -> Option<&Val> {
        let i = self.idx(name)?;
        self.vals.get(i)
    }
    fn f(&self, name: &str) -> f32 {
        match self.get(name) {
            Some(Val::F(v)) => *v,
            _ => 0.0,
        }
    }
    fn i32(&self, name: &str) -> i32 {
        match self.get(name) {
            Some(Val::I(v)) => *v as i32,
            _ => 0,
        }
    }
    fn i64(&self, name: &str) -> i64 {
        match self.get(name) {
            Some(Val::I(v)) => *v,
            _ => 0,
        }
    }
    fn s(&self, name: &str) -> String {
        match self.get(name) {
            Some(Val::S(v)) => v.clone(),
            _ => String::new(),
        }
    }
}

fn parse_line(spec: &'static [(&'static str, char, i32)], tokens: &[&str]) -> Result<LineVals, ()> {
    let n = tokens.len().min(spec.len());
    let mut vals = Vec::with_capacity(n);
    for i in 0..n {
        let tok = tokens[i];
        let code = spec[i].1;
        let v = match code {
            'f' => Val::F(tok.parse::<f32>().map_err(|_| ())?),
            'd' => Val::F(tok.parse::<f64>().map_err(|_| ())? as f32),
            'i' => Val::I(tok.parse::<i32>().map_err(|_| ())? as i64),
            'q' => Val::I(tok.parse::<i64>().map_err(|_| ())?),
            's' => Val::S(tok.to_string()),
            _ => return Err(()),
        };
        vals.push(v);
    }
    Ok(LineVals { spec, vals })
}

fn parse_line_skip(
    spec: &'static [(&'static str, char, i32)],
    tokens: &[&str],
    skip: &[usize],
) -> Result<LineVals, ()> {
    let kept: Vec<&str> = tokens
        .iter()
        .enumerate()
        .filter(|(i, _)| !skip.contains(i))
        .map(|(_, t)| *t)
        .collect();
    parse_line(spec, &kept)
}

macro_rules! fill {
    ($lv:expr, $ty:ty, { $($meth:ident $field:ident),* $(,)? }) => {{
        let mut out = <$ty>::default();
        $( out.$field = $lv.$meth(stringify!($field)); )*
        out
    }};
}

// ---------------------------------------------------------------------------
// Checkin CSV / section extraction
// ---------------------------------------------------------------------------

fn app_id_of(raw_uid: i32) -> i32 {
    domain_app_id(raw_uid as u32) as i32
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_quotes {
            if c == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    cur.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
                i += 1;
                continue;
            }
            cur.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            fields.push(cur.trim().to_string());
            cur.clear();
            i += 1;
            continue;
        }
        if c == '"' && cur.trim().is_empty() {
            in_quotes = true;
            cur.clear();
            i += 1;
            continue;
        }
        cur.push(c);
        i += 1;
    }
    fields.push(cur.trim().to_string());
    fields
}

fn is_section_header(line: &str) -> bool {
    line.starts_with("------ ") && line.ends_with("------") && line.len() >= 14
}

fn checkin_stat_rows(report_text: &str) -> Vec<Vec<String>> {
    let mut header_seen = false;
    let mut in_section = false;
    let mut lines: Vec<&str> = Vec::new();
    for raw in report_text.split('\n') {
        let line = raw.trim();
        if is_section_header(line) {
            let is_bs = line.contains("CHECKIN BATTERYSTATS");
            if header_seen {
                if in_section && !is_bs {
                    break;
                }
                if is_bs {
                    continue;
                }
                continue;
            }
            if is_bs {
                header_seen = true;
                in_section = true;
                continue;
            }
            continue;
        }
        if in_section {
            lines.push(line);
        }
    }
    let mut rows = Vec::new();
    if header_seen {
        for line in lines {
            if line.is_empty() {
                continue;
            }
            let f = parse_csv_line(line);
            if f.len() >= 4 && (f[2] == "i" || f[2] == "l") && f[1].parse::<i32>().is_ok() {
                rows.push(f);
            }
        }
    } else {
        for raw in report_text.split('\n') {
            let line = raw.trim();
            if !line.contains(',') {
                continue;
            }
            let f = parse_csv_line(line);
            if f.len() >= 4
                && (f[0] == "8" || f[0] == "9")
                && (f[2] == "i" || f[2] == "l")
                && f[1].parse::<i32>().is_ok()
            {
                rows.push(f);
            }
        }
    }
    rows
}

// ---------------------------------------------------------------------------
// Package manager and App naming (parsePackageManager / processAppInfo)
// ---------------------------------------------------------------------------

fn parse_package_manager(rows: &[Vec<String>], pkgs: &[PackageInfo]) -> BTreeMap<i32, BhApp> {
    let mut apps: BTreeMap<String, PackageInfo> = BTreeMap::new();
    let looks_package_dump = |p: &PackageInfo| -> bool {
        p.version_code.is_some()
            || p.version_name.is_some()
            || !p.shared_user_id.is_empty()
            || p.first_install_time.is_some()
            || p.last_update_time.is_some()
            || p.uid == 0
    };
    for p in pkgs {
        match apps.get(&p.pkg_name) {
            None => {
                apps.insert(p.pkg_name.clone(), p.clone());
            }
            Some(existing) => {
                let ex_pd = looks_package_dump(existing);
                let new_pd = looks_package_dump(p);
                if !ex_pd && (new_pd || (existing.uid == 0 && p.uid != 0)) {
                    apps.insert(p.pkg_name.clone(), p.clone());
                }
            }
        }
    }
    for r in rows {
        if r.len() < 6 || r[3] != "uid" {
            continue;
        }
        let raw_uid: i32 = match r[4].parse::<i32>() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let uid = app_id_of(raw_uid);
        let name = r[5].clone();
        match apps.entry(name) {
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(PackageInfo::new(r[5].clone(), uid));
            }
            std::collections::btree_map::Entry::Occupied(mut o) => {
                let existing = o.get_mut();
                if app_id_of(existing.uid) == 0 {
                    existing.uid = uid;
                }
            }
        }
    }
    let mut uids: BTreeMap<i32, BhApp> = BTreeMap::new();
    for (_, p) in apps {
        let uid = app_id_of(p.uid);
        if uid == 0 {
            continue;
        }
        let entry = uids.entry(uid).or_insert_with(|| BhApp {
            uid,
            ..Default::default()
        });
        entry.child.push(AppChild {
            name: p.pkg_name,
            version_code: p.version_code,
            version_name: p.version_name,
            apk: None,
        });
    }
    uids
}

fn process_app_info(apps: &mut BTreeMap<i32, BhApp>, suid_map: &BTreeMap<i32, String>) {
    for (&uid, app) in apps.iter_mut() {
        let mut known = false;
        let suid = suid_map.get(&uid).cloned().unwrap_or_default();
        let g = group_name(&suid);
        if !g.is_empty() {
            app.name = g.to_string();
            known = true;
        }
        let mut child_names: Vec<String> = Vec::new();
        for child in &app.child {
            child_names.push(child.name.clone());
            let val = package_uid_group_name(&child.name);
            if !known && !val.is_empty() {
                app.name = val.to_string();
                known = true;
            }
        }
        app.uid = uid;
        if let Some(name) = known_uid(uid) {
            app.name = name.to_string();
            known = true;
        }
        let head_child = if app.child.len() == 1 {
            Some(app.child[0].clone())
        } else {
            None
        };
        if let Some(h) = &head_child {
            app.version_code = h.version_code;
            app.version_name = h.version_name.clone();
        }
        if !known {
            if !suid.is_empty() && child_names.len() != 1 {
                app.name = format!("SharedUserID({})", suid);
                continue;
            }
            let mut prefix = "";
            if child_names.is_empty() && !app.process.is_empty() {
                for p in &app.process {
                    child_names.push(p.name.clone());
                }
                prefix = "process:";
            }
            child_names.sort();
            app.name = format!("{}{}", prefix, child_names.join("|"));
        }
    }
}

fn aggregate_app_apk(app: &mut BhApp) {
    let mut apk = AppApk::default();
    let mut services: Vec<AppApkService> = Vec::new();
    let mut head_counted = app.head_child.is_none();
    let children = app.child.clone();
    let head_name = app.head_child.as_ref().map(|h| h.name.clone());
    for child in &children {
        if let Some(capk) = &child.apk {
            if head_name.as_deref() == Some(child.name.as_str()) {
                head_counted = true;
            }
            apk.wakeups += capk.wakeups;
            for svc in &capk.service {
                if let Some(existing) = services.iter_mut().find(|s| s.name == svc.name) {
                    existing.start_time_msec += svc.start_time_msec;
                    existing.starts += svc.starts;
                    existing.launches += svc.launches;
                } else {
                    services.push(svc.clone());
                }
            }
        }
    }
    if !head_counted {
        if let Some(h) = &app.head_child {
            if let Some(hapk) = &h.apk {
                apk.wakeups += hapk.wakeups;
                for svc in &hapk.service {
                    if let Some(existing) = services.iter_mut().find(|s| s.name == svc.name) {
                        existing.start_time_msec += svc.start_time_msec;
                        existing.starts += svc.starts;
                        existing.launches += svc.launches;
                    } else {
                        services.push(svc.clone());
                    }
                }
            }
        }
    }
    if services.is_empty() {
        return;
    }
    apk.service = services;
    app.apk = Some(apk);
}

// ---------------------------------------------------------------------------
// System parsers
// ---------------------------------------------------------------------------

fn parse_system_battery(tokens: &[&str], system: &mut BhSystem) {
    if system.battery.is_some() || tokens.is_empty() {
        return;
    }
    if tokens[0] == "N/A" {
        let mut owned: Vec<String> = tokens.iter().map(|s| s.to_string()).collect();
        owned[0] = "0".to_string();
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        if let Ok(lv) = parse_line(F_BATTERY, &refs) {
            system.battery = Some(fill!(lv, Battery, {
                f start_count, f battery_realtime_msec, f battery_uptime_msec,
                f total_realtime_msec, f total_uptime_msec, i64 start_clock_time_msec,
                f screen_off_realtime_msec, f screen_off_uptime_msec,
                i64 estimated_battery_capacity_mah, i64 min_learned_battery_capacity_uah,
                i64 max_learned_battery_capacity_uah,
            }));
        }
        return;
    }
    if let Ok(lv) = parse_line(F_BATTERY, tokens) {
        system.battery = Some(fill!(lv, Battery, {
            f start_count, f battery_realtime_msec, f battery_uptime_msec,
            f total_realtime_msec, f total_uptime_msec, i64 start_clock_time_msec,
            f screen_off_realtime_msec, f screen_off_uptime_msec,
            i64 estimated_battery_capacity_mah, i64 min_learned_battery_capacity_uah,
            i64 max_learned_battery_capacity_uah,
        }));
    }
}

fn parse_system_misc(tokens: &[&str], rv: i32, system: &mut BhSystem) {
    if system.misc.is_some() || tokens.is_empty() {
        return;
    }
    let orig: Vec<String> = tokens.iter().map(|s| s.to_string()).collect();
    let mut step1: Vec<String> = Vec::with_capacity(orig.len() + 1);
    step1.push(orig[0].clone());
    step1.push("0".to_string());
    step1.extend_from_slice(&orig[1..]);
    let vals_result: Result<LineVals, ()> = if rv >= 14 {
        let mut rec: Vec<String> = Vec::with_capacity(step1.len() + 7);
        if step1.len() < 3 {
            return;
        }
        rec.extend_from_slice(&step1[..3]);
        for _ in 0..7 {
            rec.push("0".to_string());
        }
        rec.extend_from_slice(&step1[3..]);
        let refs: Vec<&str> = rec.iter().map(String::as_str).collect();
        parse_line(F_MISC, &refs)
    } else {
        let refs: Vec<&str> = step1.iter().map(String::as_str).collect();
        parse_line_skip(F_MISC, &refs, &[12])
    };
    if let Ok(lv) = vals_result {
        let mut m = fill!(lv, Misc, {
            f screen_on_time_msec, f screen_off_time_msec, f phone_on_time_msec,
            f wifi_on_time_msec, f wifi_running_time_msec, f bluetooth_on_time_msec,
            f mobile_bytes_rx, f mobile_bytes_tx, f wifi_bytes_rx, f wifi_bytes_tx,
            f full_wakelock_time_msec, f partial_wakelock_time_msec,
            f mobile_active_time_msec, f mobile_active_adjusted_time_msec,
            f interactive_time_msec, f low_power_mode_enabled_time_msec,
            f connectivity_changes, f device_idle_mode_enabled_time_msec,
            f device_idle_mode_enabled_count, f device_idling_time_msec,
            f device_idling_count, f mobile_active_count, f mobile_active_unknown_time,
            i64 device_light_idle_mode_enabled_time_msec, i32 device_light_idle_mode_enabled_count,
            i64 device_light_idling_time_msec, i32 device_light_idling_count,
            i64 max_device_light_idle_mode_enabled_time_msec, i64 max_device_idle_mode_enabled_time_msec,
        });
        if rv < 9 {
            m.full_wakelock_time_msec /= 1e3;
            m.partial_wakelock_time_msec /= 1e3;
            m.mobile_active_time_msec /= 1e3;
            m.mobile_active_adjusted_time_msec /= 1e3;
        }
        system.misc = Some(m);
    }
}

fn parse_controller_data(tokens: &[&str]) -> Option<ControllerActivity> {
    if tokens.len() < 4 {
        return None;
    }
    let idle: f64 = tokens[0].parse().ok()?;
    let rx: f64 = tokens[1].parse().ok()?;
    let pwr: f64 = tokens[2].parse().ok()?;
    let mut tx = Vec::new();
    for (i, tok) in tokens[3..].iter().enumerate() {
        let tm: f64 = tok.parse().ok()?;
        tx.push(TxLevel {
            level: i as i32,
            time_msec: tm as i64,
        });
    }
    Some(ControllerActivity {
        idle_time_msec: idle as i64,
        rx_time_msec: rx as i64,
        power_mah: pwr as i64,
        tx,
    })
}

fn merge_controller_activity(existing: &mut ControllerActivity, new: &ControllerActivity) -> bool {
    if existing.tx.len() != new.tx.len() {
        return false;
    }
    existing.idle_time_msec += new.idle_time_msec;
    existing.rx_time_msec += new.rx_time_msec;
    existing.power_mah += new.power_mah;
    for (a, b) in existing.tx.iter_mut().zip(new.tx.iter()) {
        a.time_msec += b.time_msec;
    }
    true
}

fn accumulate_controller_field(target: &mut Option<ControllerActivity>, new: ControllerActivity) {
    match target {
        None => *target = Some(new),
        Some(existing) => {
            merge_controller_activity(existing, &new);
        }
    }
}

fn parse_system_kernel_wakelock(tokens: &[&str], system: &mut BhSystem) {
    let lv = match parse_line(F_KERNEL_WAKELOCK, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let w = fill!(lv, KernelWakelock, {
        s name, f time_msec, f count, i64 current_duration_msec, i64 max_duration_msec,
    });
    if let Some(existing) = system.kernel_wakelock.iter_mut().find(|x| x.name == w.name) {
        existing.time_msec += w.time_msec;
        existing.count += w.count;
        existing.current_duration_msec =
            existing.current_duration_msec.max(w.current_duration_msec);
        existing.max_duration_msec = existing.max_duration_msec.max(w.max_duration_msec);
    } else {
        system.kernel_wakelock.push(w);
    }
}

fn parse_system_wakeup_reason(tokens: &[&str], system: &mut BhSystem) {
    let lv = match parse_line(F_WAKEUP_REASON, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let w = fill!(lv, WakeupReason, { s name, f time_msec, f count });
    system.wakeup_reason.push(w);
}

fn parse_step_data(tokens: &[&str]) -> Option<StepData> {
    let mut tm = 0.0f32;
    let mut level = 0.0f32;
    let mut ds: i32 = 0; // MIXED
    let mut psm: i32 = 0; // MIXED
    let mut im: i32 = 0; // NO_DATA
    if !tokens.is_empty() {
        tm = tokens[0].parse::<f32>().ok()?;
    }
    if tokens.len() > 1 {
        if tokens[1] == "?" {
            return None;
        }
        level = tokens[1].parse::<f32>().ok()?;
    }
    if tokens.len() > 2 {
        ds = match tokens[2] {
            "s+" => 1,
            "s-" => 2,
            "sd" => 3,
            "sds" => 4,
            "" => 0,
            "?" => return None,
            _ => 0,
        };
    }
    if tokens.len() > 3 {
        match tokens[3] {
            "p+" => psm = 1,
            "p-" => psm = 2,
            "" => psm = 0,
            "i+" => im = 2,
            "i-" => im = 3,
            _ => {}
        }
    }
    if tokens.len() > 4 {
        im = match tokens[4] {
            "i+" => 2,
            "i-" => 3,
            "" => 1,
            _ => im,
        };
    }
    Some(StepData {
        time_msec: tm,
        level,
        display_state: ds,
        power_save_mode: psm,
        idle_mode: im,
    })
}

fn parse_system_screen_brightness(tokens: &[&str], system: &mut BhSystem) {
    if !system.screen_brightness.is_empty() || tokens.len() != 5 {
        return;
    }
    for (i, tok) in tokens.iter().enumerate() {
        match tok.parse::<f32>() {
            Ok(v) => system.screen_brightness.push(ScreenBrightnessEntry {
                name: i as i32,
                time_msec: v,
            }),
            Err(_) => return,
        }
    }
}

#[derive(Clone, Copy)]
enum TcKind {
    SignalStrength,
    DataConnection,
    WifiState,
    BluetoothState,
    WifiSuppl,
    WifiSignal,
}

// Parse one of the six time/count pair sections. `is_time` selects the slot.
fn parse_time_count(kind: TcKind, is_time: bool, tokens: &[&str], system: &mut BhSystem) {
    let expected: usize = match kind {
        TcKind::SignalStrength => 5,
        TcKind::DataConnection => 17,
        TcKind::WifiState => 8,
        TcKind::BluetoothState => 4,
        TcKind::WifiSuppl => 13,
        TcKind::WifiSignal => 5,
    };
    if tokens.len() < expected {
        return;
    }
    let data_len = tokens.len();
    let list: &mut Vec<TimeCountEntry> = match kind {
        TcKind::SignalStrength => &mut system.signal_strength,
        TcKind::DataConnection => &mut system.data_connection,
        TcKind::WifiState => &mut system.wifi_state,
        TcKind::BluetoothState => &mut system.bluetooth_state,
        TcKind::WifiSuppl => &mut system.wifi_supplicant_state,
        TcKind::WifiSignal => &mut system.wifi_signal_strength,
    };
    if list.is_empty() {
        for (name, tok) in tokens.iter().enumerate() {
            let val = match tok.parse::<f32>() {
                Ok(v) => v,
                Err(_) => return,
            };
            let mut e = TimeCountEntry {
                name: name as i32,
                time_msec: 0.0,
                count: 0.0,
            };
            if is_time {
                e.time_msec = val;
            } else {
                e.count = val;
            }
            list.push(e);
        }
    } else if list.len() == data_len {
        for (name, tok) in tokens.iter().enumerate() {
            let val = match tok.parse::<f32>() {
                Ok(v) => v,
                Err(_) => return,
            };
            if is_time {
                list[name].time_msec = val;
            } else {
                list[name].count = val;
            }
        }
    }
}

fn parse_system_time_count(section: &str, tokens: &[&str], system: &mut BhSystem) {
    match section {
        "sgt" => parse_time_count(TcKind::SignalStrength, true, tokens, system),
        "sgc" => parse_time_count(TcKind::SignalStrength, false, tokens, system),
        "dct" => parse_time_count(TcKind::DataConnection, true, tokens, system),
        "dcc" => parse_time_count(TcKind::DataConnection, false, tokens, system),
        "wst" => parse_time_count(TcKind::WifiState, true, tokens, system),
        "wsc" => parse_time_count(TcKind::WifiState, false, tokens, system),
        "bst" => parse_time_count(TcKind::BluetoothState, true, tokens, system),
        "bsc" => parse_time_count(TcKind::BluetoothState, false, tokens, system),
        "wsst" => parse_time_count(TcKind::WifiSuppl, true, tokens, system),
        "wssc" => parse_time_count(TcKind::WifiSuppl, false, tokens, system),
        "wsgt" => parse_time_count(TcKind::WifiSignal, true, tokens, system),
        "wsgc" => parse_time_count(TcKind::WifiSignal, false, tokens, system),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// App parsers
// ---------------------------------------------------------------------------

fn parse_counter_tag(
    spec: &'static [(&'static str, char, i32)],
    tokens: &[&str],
) -> Option<AppCounterPair> {
    let lv = parse_line(spec, tokens).ok()?;
    Some(fill!(lv, AppCounterPair, { f total_time_msec, f count }))
}

fn parse_app_process(tokens: &[&str], app: &mut BhApp) {
    let lv = match parse_line(F_APP_PROCESS, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let p = fill!(lv, AppProcess, {
        s name, f user_time_msec, f system_time_msec, f foreground_time_msec,
        f starts, f anrs, f crashes,
    });
    if let Some(x) = app.process.iter_mut().find(|x| x.name == p.name) {
        x.user_time_msec += p.user_time_msec;
        x.system_time_msec += p.system_time_msec;
        x.foreground_time_msec += p.foreground_time_msec;
        x.starts += p.starts;
        x.anrs += p.anrs;
        x.crashes += p.crashes;
    } else {
        app.process.push(p);
    }
}

fn parse_app_scheduled_job(tokens: &[&str], app: &mut BhApp) {
    let lv = match parse_line(F_APP_SCHEDULED_JOB, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let mut j = fill!(lv, AppScheduledJob, {
        s name, f total_time_msec, f count, i64 background_time_msec, i32 background_count,
    });
    j.name = scrub_job_name(&j.name);
    if let Some(x) = app.scheduled_job.iter_mut().find(|x| x.name == j.name) {
        x.total_time_msec += j.total_time_msec;
        x.count += j.count;
        x.background_time_msec += j.background_time_msec;
        x.background_count += j.background_count;
    } else {
        app.scheduled_job.push(j);
    }
}

fn parse_app_sync(tokens: &[&str], app: &mut BhApp) {
    let lv = match parse_line(F_APP_SYNC, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let mut s = fill!(lv, AppSync, {
        s name, f total_time_msec, f count, i64 background_time_msec, i32 background_count,
    });
    s.name = scrub_pii(&s.name);
    if let Some(x) = app.sync.iter_mut().find(|x| x.name == s.name) {
        x.total_time_msec += s.total_time_msec;
        x.count += s.count;
        x.background_time_msec += s.background_time_msec;
        x.background_count += s.background_count;
    } else {
        app.sync.push(s);
    }
}

fn parse_app_wakeup_alarm(tokens: &[&str], app: &mut BhApp) {
    let lv = match parse_line(F_APP_WAKEUP_ALARM, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let mut w = fill!(lv, AppWakeupAlarm, { s name, i32 count });
    w.name = scrub_pii(&w.name);
    if let Some(x) = app.wakeup_alarm.iter_mut().find(|x| x.name == w.name) {
        x.count += w.count;
    } else {
        app.wakeup_alarm.push(w);
    }
}

fn parse_app_sensor(tokens: &[&str], app: &mut BhApp) {
    let lv = match parse_line(F_APP_SENSOR, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let s = fill!(lv, AppSensor, {
        i32 number, f total_time_msec, f count, i32 background_count,
        i64 actual_time_msec, i64 background_actual_time_msec,
    });
    if let Some(x) = app.sensor.iter_mut().find(|x| x.number == s.number) {
        x.total_time_msec += s.total_time_msec;
        x.count += s.count;
        x.background_count += s.background_count;
        x.actual_time_msec += s.actual_time_msec;
        x.background_actual_time_msec += s.background_actual_time_msec;
    } else {
        app.sensor.push(s);
    }
}

fn parse_app_user_activity(tokens: &[&str], app: &mut BhApp) {
    for (i, raw) in tokens.iter().enumerate() {
        let c = match raw.parse::<f32>() {
            Ok(v) => v,
            Err(_) => return,
        };
        if app.user_activity.len() > i {
            app.user_activity[i].count += c;
        } else {
            app.user_activity.push(AppUserActivity {
                name: i as i32,
                count: c,
            });
        }
    }
}

fn parse_app_state_time(tokens: &[&str], rv: i32, app: &mut BhApp) {
    if app.state_time.is_none() {
        app.state_time = Some(AppStateTime::default());
    }
    if rv < 17 {
        if let Ok(lv) = parse_line(F_APP_STATE_TIME, tokens) {
            let s = app.state_time.as_mut().unwrap();
            s.foreground_time_msec += lv.f("foreground_time_msec");
            s.active_time_msec += lv.f("active_time_msec");
            s.cached_time_msec += lv.f("cached_time_msec");
            s.top_time_msec += lv.i64("top_time_msec");
            s.foreground_service_time_msec += lv.i64("foreground_service_time_msec");
            s.top_sleeping_time_msec += lv.i64("top_sleeping_time_msec");
            s.background_time_msec += lv.i64("background_time_msec");
        }
        return;
    }
    if tokens.len() < 6 {
        return;
    }
    let top: i64 = match tokens[0].parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    let fore_serv: i64 = match tokens[1].parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    let top_sleep: i64 = match tokens[2].parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    let fore: f32 = match tokens[3].parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    let back: i64 = match tokens[4].parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    let cached: f32 = match tokens[5].parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    let s = app.state_time.as_mut().unwrap();
    s.top_time_msec += top;
    s.foreground_service_time_msec += fore_serv;
    s.top_sleeping_time_msec += top_sleep;
    s.foreground_time_msec += fore;
    s.background_time_msec += back;
    s.cached_time_msec += cached;
}

fn parse_app_network(tokens: &[&str], app: &mut BhApp) {
    let lv = match parse_line(F_APP_NETWORK, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let n = fill!(lv, AppNetwork, {
        f mobile_bytes_rx, f mobile_bytes_tx, f wifi_bytes_rx, f wifi_bytes_tx,
        f mobile_packets_rx, f mobile_packets_tx, f wifi_packets_rx, f wifi_packets_tx,
        f mobile_active_time_msec, f mobile_active_count, i64 bt_bytes_rx, i64 bt_bytes_tx,
        i32 mobile_wakeup_count, i32 wifi_wakeup_count, i64 mobile_bytes_bg_rx,
        i64 mobile_bytes_bg_tx, i64 wifi_bytes_bg_rx, i64 wifi_bytes_bg_tx,
        i64 mobile_packets_bg_rx, i64 mobile_packets_bg_tx, i64 wifi_packets_bg_rx,
        i64 wifi_packets_bg_tx,
    });
    let mut n = n;
    n.mobile_active_time_msec /= 1e3;
    if let Some(x) = app.network.as_mut() {
        x.mobile_bytes_rx += n.mobile_bytes_rx;
        x.mobile_bytes_tx += n.mobile_bytes_tx;
        x.wifi_bytes_rx += n.wifi_bytes_rx;
        x.wifi_bytes_tx += n.wifi_bytes_tx;
        x.mobile_packets_rx += n.mobile_packets_rx;
        x.mobile_packets_tx += n.mobile_packets_tx;
        x.wifi_packets_rx += n.wifi_packets_rx;
        x.wifi_packets_tx += n.wifi_packets_tx;
        x.mobile_active_time_msec += n.mobile_active_time_msec;
        x.mobile_active_count += n.mobile_active_count;
        x.bt_bytes_rx += n.bt_bytes_rx;
        x.bt_bytes_tx += n.bt_bytes_tx;
        x.mobile_wakeup_count += n.mobile_wakeup_count;
        x.wifi_wakeup_count += n.wifi_wakeup_count;
        x.mobile_bytes_bg_rx += n.mobile_bytes_bg_rx;
        x.mobile_bytes_bg_tx += n.mobile_bytes_bg_tx;
        x.wifi_bytes_bg_rx += n.wifi_bytes_bg_rx;
        x.wifi_bytes_bg_tx += n.wifi_bytes_bg_tx;
        x.mobile_packets_bg_rx += n.mobile_packets_bg_rx;
        x.mobile_packets_bg_tx += n.mobile_packets_bg_tx;
        x.wifi_packets_bg_rx += n.wifi_packets_bg_rx;
        x.wifi_packets_bg_tx += n.wifi_packets_bg_tx;
    } else {
        app.network = Some(n);
    }
}

fn parse_app_wifi(tokens: &[&str], app: &mut BhApp) {
    if tokens.len() < 3 {
        return;
    }
    let lv = match parse_line(F_APP_WIFI, tokens) {
        Ok(v) => v,
        Err(_) => return,
    };
    let mut w = fill!(lv, AppWifi, {
        f full_wifi_lock_time_msec, f scan_time_msec, f running_time_msec, f scan_count,
        f idle_time_msec, f rx_time_msec, f tx_time_msec, i32 scan_count_bg,
        i64 scan_actual_time_msec, i64 scan_actual_time_msec_bg,
    });
    w.full_wifi_lock_time_msec /= 1e3;
    w.scan_time_msec /= 1e3;
    w.running_time_msec /= 1e3;
    if let Some(x) = app.wifi.as_mut() {
        x.full_wifi_lock_time_msec += w.full_wifi_lock_time_msec;
        x.scan_time_msec += w.scan_time_msec;
        x.running_time_msec += w.running_time_msec;
        x.scan_count += w.scan_count;
        x.idle_time_msec += w.idle_time_msec;
        x.rx_time_msec += w.rx_time_msec;
        x.tx_time_msec += w.tx_time_msec;
        x.scan_count_bg += w.scan_count_bg;
        x.scan_actual_time_msec += w.scan_actual_time_msec;
        x.scan_actual_time_msec_bg += w.scan_actual_time_msec_bg;
    } else {
        app.wifi = Some(w);
    }
}

#[allow(unused_assignments)]
fn parse_app_wakelock(rv: i32, tokens: &[&str], app: &mut BhApp) {
    let mut ft = 0f32;
    let mut fc = 0f32;
    let mut pt = 0f32;
    let mut pc = 0f32;
    let mut wt = 0f32;
    let mut wc = 0f32;
    let mut f_max = 0i64;
    let mut f_cur = 0i64;
    let mut f_tot = 0i64;
    let mut p_max = 0i64;
    let mut p_cur = 0i64;
    let mut p_tot = 0i64;
    let mut w_max = 0i64;
    let mut w_cur = 0i64;
    let mut w_tot = 0i64;
    let name: String;
    if rv <= 18 {
        if tokens.len() < 10 {
            return;
        }
        name = tokens[0].to_string();
        ft = match tokens[1].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        fc = match tokens[3].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        pt = match tokens[4].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        pc = match tokens[6].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        wt = match tokens[7].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        wc = match tokens[9].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
    } else if rv <= 20 {
        if tokens.len() < 16 {
            return;
        }
        name = tokens[0].to_string();
        ft = match tokens[1].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        fc = match tokens[3].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        f_cur = match tokens[4].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        f_max = match tokens[5].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        pt = match tokens[6].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        pc = match tokens[8].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        p_cur = match tokens[9].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        p_max = match tokens[10].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        wt = match tokens[11].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        wc = match tokens[13].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        w_cur = match tokens[14].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        w_max = match tokens[15].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
    } else {
        if tokens.len() < 19 {
            return;
        }
        name = tokens[0].to_string();
        ft = match tokens[1].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        fc = match tokens[3].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        f_cur = match tokens[4].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        f_max = match tokens[5].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        f_tot = match tokens[6].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        pt = match tokens[7].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        pc = match tokens[9].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        p_cur = match tokens[10].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        p_max = match tokens[11].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        p_tot = match tokens[12].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        wt = match tokens[13].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        wc = match tokens[15].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        w_cur = match tokens[16].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        w_max = match tokens[17].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        w_tot = match tokens[18].parse() {
            Ok(v) => v,
            Err(_) => return,
        };
    }
    let name = scrub_pii(&name);
    if let Some(w) = app.wakelock.iter_mut().find(|w| w.name == name) {
        w.full_time_msec += ft;
        w.full_count += fc;
        w.full_current_duration_msec = w.full_current_duration_msec.max(f_cur);
        w.full_max_duration_msec = w.full_max_duration_msec.max(f_max);
        if f_tot != -1 {
            w.full_total_duration_msec += f_tot;
        }
        w.partial_time_msec += pt;
        w.partial_count += pc;
        w.partial_current_duration_msec = w.partial_current_duration_msec.max(p_cur);
        w.partial_max_duration_msec = w.partial_max_duration_msec.max(p_max);
        if p_tot != -1 {
            w.partial_total_duration_msec += p_tot;
        }
        w.window_time_msec += wt;
        w.window_count += wc;
        w.window_current_duration_msec = w.window_current_duration_msec.max(w_cur);
        w.window_max_duration_msec = w.window_max_duration_msec.max(w_max);
        if w_tot != -1 {
            w.window_total_duration_msec += w_tot;
        }
        return;
    }
    app.wakelock.push(AppWakelock {
        name,
        full_time_msec: ft,
        full_count: fc,
        full_current_duration_msec: f_cur,
        full_max_duration_msec: f_max,
        full_total_duration_msec: f_tot,
        partial_time_msec: pt,
        partial_count: pc,
        partial_current_duration_msec: p_cur,
        partial_max_duration_msec: p_max,
        partial_total_duration_msec: p_tot,
        window_time_msec: wt,
        window_count: wc,
        window_current_duration_msec: w_cur,
        window_max_duration_msec: w_max,
        window_total_duration_msec: w_tot,
    });
}

fn parse_child_apk(
    tokens: &[&str],
    raw_uid: i32,
    app: &mut BhApp,
    apk_seen: &mut HashSet<(i32, String)>,
) {
    if tokens.len() < 2 {
        return;
    }
    let wakeups: f32 = match tokens[0].parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    let name = tokens[1].to_string();
    let child_idx = if let Some(i) = app.child.iter().position(|c| c.name == name) {
        i
    } else {
        app.child.push(AppChild {
            name: name.clone(),
            ..Default::default()
        });
        app.child.len() - 1
    };
    let id = (raw_uid, name);
    if !apk_seen.contains(&id) {
        let c = &mut app.child[child_idx];
        let apk = c.apk.get_or_insert_with(AppApk::default);
        apk.wakeups += wakeups;
        apk_seen.insert(id);
    }
    let lv = match parse_line(F_APP_APK_SERVICE, &tokens[2..]) {
        Ok(v) => v,
        Err(_) => return,
    };
    let service = fill!(lv, AppApkService, {
        s name, f start_time_msec, f starts, f launches,
    });
    let c = &mut app.child[child_idx];
    let apk = c.apk.get_or_insert_with(AppApk::default);
    if let Some(existing) = apk.service.iter_mut().find(|s| s.name == service.name) {
        existing.start_time_msec += service.start_time_msec;
        existing.starts += service.starts;
        existing.launches += service.launches;
    } else {
        apk.service.push(service);
    }
}

fn parse_app_system_power_use_item(
    tokens: &[&str],
    app: &mut BhApp,
    system: &mut BhSystem,
    all_app_power: &mut f32,
) {
    if tokens.len() < 2 {
        return;
    }
    let raw_name = tokens[0];
    let computed: f32 = match tokens[1].parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    if raw_name == "uid" {
        *all_app_power += computed;
        let pb = app
            .power_use_item
            .get_or_insert_with(AppPowerUseItem::default);
        pb.computed_power_mah += computed;
    } else if let Some((name, modern_name)) = system_power_use_item_name(raw_name) {
        system.power_use_item.push(SystemPowerUseItem {
            name,
            computed_power_mah: computed,
            modern_name,
        });
    }
}

fn system_power_use_item_name(raw: &str) -> Option<(i32, Option<String>)> {
    let legacy = match raw {
        "idle" => Some(0),
        "cell" => Some(1),
        "phone" => Some(2),
        "wifi" => Some(3),
        "blue" => Some(4),
        "scrn" => Some(5),
        "uid" => Some(6),
        "user" => Some(7),
        "unacc" => Some(8),
        "over" => Some(9),
        "???" => Some(10),
        "flashlight" => Some(11),
        _ => None,
    };
    if let Some(name) = legacy {
        return Some((name, None));
    }
    let modern = match raw {
        "cpu" => "CPU",
        "camera" => "CAMERA",
        "audio" => "AUDIO",
        "video" => "VIDEO",
        "sensors" => "SENSORS",
        "gnss" => "GNSS",
        "memory" => "MEMORY",
        "ambi" => "AMBIENT",
        _ => "UNKNOWN",
    };
    Some((-1, Some(modern.to_string())))
}

// ---------------------------------------------------------------------------
// Section dispatch
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn parse_section(
    section: &str,
    raw_uid: i32,
    tokens: &[&str],
    app: &mut BhApp,
    system: &mut BhSystem,
    apk_seen: &mut HashSet<(i32, String)>,
    all_app_power: &mut f32,
    rv: i32,
) {
    match section {
        "apk" => parse_child_apk(tokens, raw_uid, app, apk_seen),
        "aud" => {
            if let Some(n) = parse_counter_tag(F_APP_AUDIO, tokens) {
                let a = app.audio.get_or_insert_with(AppAudio::default);
                a.total_time_msec += n.total_time_msec;
                a.count += n.count;
            }
        }
        "bt" => parse_system_battery(tokens, system),
        "dc" => {
            if system.battery_discharge.is_none() {
                if let Ok(lv) = parse_line(F_BATTERY_DISCHARGE, tokens) {
                    system.battery_discharge = Some(fill!(lv, BatteryDischarge, {
                        f lower_bound, f upper_bound, f screen_on, f screen_off,
                        i64 total_mah, i64 total_mah_screen_off,
                    }));
                }
            }
        }
        "lv" => {
            if system.battery_level.is_none() {
                if let Ok(lv) = parse_line(F_BATTERY_LEVEL, tokens) {
                    system.battery_level = Some(fill!(lv, BatteryLevel, {
                        f start_level, f current_level,
                    }));
                }
            }
        }
        "ble" => {
            if let Some(d) = parse_controller_data(tokens) {
                accumulate_controller_field(&mut app.bluetooth_controller, d);
            }
        }
        "blem" => {
            if let Ok(lv) = parse_line(F_APP_BLUETOOTH_MISC, tokens) {
                let n = fill!(lv, AppBluetoothMisc, {
                    i64 ble_scan_time_msec, i32 ble_scan_count, i32 ble_scan_count_bg,
                    i64 ble_scan_actual_time_msec, i64 ble_scan_actual_time_msec_bg,
                    i32 ble_scan_result_count,
                });
                if let Some(x) = app.bluetooth_misc.as_mut() {
                    x.ble_scan_time_msec += n.ble_scan_time_msec;
                    x.ble_scan_count += n.ble_scan_count;
                    x.ble_scan_count_bg += n.ble_scan_count_bg;
                    x.ble_scan_actual_time_msec += n.ble_scan_actual_time_msec;
                    x.ble_scan_actual_time_msec_bg += n.ble_scan_actual_time_msec_bg;
                    x.ble_scan_result_count += n.ble_scan_result_count;
                } else {
                    app.bluetooth_misc = Some(n);
                }
            }
        }
        "cam" => {
            if let Some(n) = parse_counter_tag(F_APP_CAMERA, tokens) {
                let a = app.camera.get_or_insert_with(AppCamera::default);
                a.total_time_msec += n.total_time_msec;
                a.count += n.count;
            }
        }
        "csd" => {
            if let Some(s) = parse_step_data(tokens) {
                system.charge_step.push(s);
            }
        }
        "ctr" => {
            if system.charge_time_remaining.is_none() {
                if let Ok(lv) = parse_line(F_CHARGE_TIME_REMAINING, tokens) {
                    system.charge_time_remaining = Some(ChargeTimeRemaining {
                        usec: lv.i64("usec"),
                    });
                }
            }
        }
        "cpu" => {
            if let Ok(lv) = parse_line(F_APP_CPU, tokens) {
                let mut n = fill!(lv, AppCpu, { f user_time_ms, f system_time_ms, f power_ma_ms });
                n.power_ma_ms_present = tokens.len() >= 3;
                if let Some(x) = app.cpu.as_mut() {
                    x.user_time_ms += n.user_time_ms;
                    x.system_time_ms += n.system_time_ms;
                    x.power_ma_ms += n.power_ma_ms;
                    x.power_ma_ms_present |= n.power_ma_ms_present;
                } else {
                    app.cpu = Some(n);
                }
            }
        }
        "dsd" => {
            if let Some(s) = parse_step_data(tokens) {
                system.discharge_step.push(s);
            }
        }
        "dtr" => {
            if system.discharge_time_remaining.is_none() {
                if let Ok(lv) = parse_line(F_DISCHARGE_TIME_REMAINING, tokens) {
                    system.discharge_time_remaining = Some(DischargeTimeRemaining {
                        usec: lv.i64("usec"),
                    });
                }
            }
        }
        "fla" => {
            if let Some(n) = parse_counter_tag(F_APP_FLASHLIGHT, tokens) {
                let a = app.flashlight.get_or_insert_with(AppFlashlight::default);
                a.total_time_msec += n.total_time_msec;
                a.count += n.count;
            }
        }
        "fg" => {
            if let Some(n) = parse_counter_tag(F_APP_FOREGROUND, tokens) {
                let a = app.foreground.get_or_insert_with(AppForeground::default);
                a.total_time_msec += n.total_time_msec;
                a.count += n.count;
            }
        }
        "gble" => {
            if rv < 17 {
                if let Ok(lv) = parse_line(F_GLOBAL_BLUETOOTH, tokens) {
                    if system.global_bluetooth.is_none() {
                        system.global_bluetooth = Some(fill!(lv, GlobalBluetooth, {
                            f bluetooth_idle_time_msec, f bluetooth_rx_time_msec,
                            f bluetooth_tx_time_msec, f bluetooth_power_mah,
                        }));
                    }
                }
            } else if let Some(d) = parse_controller_data(tokens) {
                system.global_bluetooth_controller = Some(d);
            }
        }
        "gmcd" => {
            if let Some(d) = parse_controller_data(tokens) {
                system.global_modem_controller = Some(d);
            }
        }
        "gn" => {
            if system.global_network.is_none() {
                if let Ok(lv) = parse_line(F_GLOBAL_NETWORK, tokens) {
                    system.global_network = Some(fill!(lv, GlobalNetwork, {
                        f mobile_bytes_rx, f mobile_bytes_tx, f wifi_bytes_rx, f wifi_bytes_tx,
                        f mobile_packets_rx, f mobile_packets_tx, f wifi_packets_rx,
                        f wifi_packets_tx, i64 bt_bytes_rx, i64 bt_bytes_tx,
                    }));
                }
            }
        }
        "gwfcd" => {
            if let Some(d) = parse_controller_data(tokens) {
                system.global_wifi_controller = Some(d);
            }
        }
        "gwfl" => {
            if system.global_wifi.is_none() {
                if let Ok(lv) = parse_line(F_GLOBAL_WIFI, tokens) {
                    system.global_wifi = Some(fill!(lv, GlobalWifi, {
                        f wifi_on_time_msec, f wifi_running_time_msec, f wifi_idle_time_msec,
                        f wifi_rx_time_msec, f wifi_tx_time_msec, f wifi_power_mah,
                    }));
                }
            }
        }
        "jb" => parse_app_scheduled_job(tokens, app),
        "kwl" => parse_system_kernel_wakelock(tokens, system),
        "m" => parse_system_misc(tokens, rv, system),
        "mcd" => {
            if let Some(d) = parse_controller_data(tokens) {
                accumulate_controller_field(&mut app.modem_controller, d);
            }
        }
        "nt" => parse_app_network(tokens, app),
        "pwi" => parse_app_system_power_use_item(tokens, app, system, all_app_power),
        "pws" => {
            if system.power_use_summary.is_none() {
                if let Ok(lv) = parse_line(F_POWER_USE_SUMMARY, tokens) {
                    system.power_use_summary = Some(fill!(lv, PowerUseSummary, {
                        f battery_capacity_mah, f computed_power_mah,
                        f min_drained_power_mah, f max_drained_power_mah,
                    }));
                }
            }
        }
        "pr" => parse_app_process(tokens, app),
        "br" => parse_system_screen_brightness(tokens, system),
        "sr" => parse_app_sensor(tokens, app),
        "sst" => {
            if system.signal_scanning_time.is_none() {
                if let Ok(lv) = parse_line(F_SIGNAL_SCANNING_TIME, tokens) {
                    system.signal_scanning_time = Some(SignalScanningTime {
                        time_msec: lv.f("time_msec"),
                    });
                }
            }
        }
        "st" => parse_app_state_time(tokens, rv, app),
        "sy" => parse_app_sync(tokens, app),
        "ua" => {
            if app_id_of(raw_uid) != 0 {
                parse_app_user_activity(tokens, app);
            }
        }
        "vib" => {
            if let Some(n) = parse_counter_tag(F_APP_VIBRATOR, tokens) {
                let a = app.vibrator.get_or_insert_with(AppVibrator::default);
                a.total_time_msec += n.total_time_msec;
                a.count += n.count;
            }
        }
        "vid" => {
            if let Some(n) = parse_counter_tag(F_APP_VIDEO, tokens) {
                let a = app.video.get_or_insert_with(AppVideo::default);
                a.total_time_msec += n.total_time_msec;
                a.count += n.count;
            }
        }
        "wl" => parse_app_wakelock(rv, tokens, app),
        "wua" => parse_app_wakeup_alarm(tokens, app),
        "wr" => parse_system_wakeup_reason(tokens, system),
        "wfcd" => {
            if let Some(d) = parse_controller_data(tokens) {
                accumulate_controller_field(&mut app.wifi_controller, d);
            }
        }
        "wfl" => parse_app_wifi(tokens, app),
        "sgt" | "sgc" | "dct" | "dcc" | "wst" | "wsc" | "bst" | "bsc" | "wsst" | "wssc"
        | "wsgt" | "wsgc" => parse_system_time_count(section, tokens, system),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// postProcessSystem / postProcessApp
// ---------------------------------------------------------------------------

fn post_process_system(sys: &mut BhSystem, rv: i32) {
    sys.charge_step.reverse();
    sys.discharge_step.reverse();

    if rv >= 17 {
        if rv >= 18 || sys.global_wifi_controller.is_some() {
            if let Some(gwc) = sys.global_wifi_controller.clone() {
                let gw = sys.global_wifi.get_or_insert_with(GlobalWifi::default);
                gw.wifi_idle_time_msec = gwc.idle_time_msec as f32;
                gw.wifi_rx_time_msec = gwc.rx_time_msec as f32;
                gw.wifi_power_mah = gwc.power_mah as f32;
                let mut t: i64 = 0;
                for tx in &gwc.tx {
                    t += tx.time_msec;
                }
                gw.wifi_tx_time_msec = t as f32;
            }
            make_global_bluetooth(sys);
        } else {
            make_global_wifi_controller(sys);
            if let Some(gbc) = sys.global_bluetooth_controller.as_mut() {
                if gbc.tx.len() == 1 {
                    let pwr = gbc.tx[0].time_msec;
                    let cpwr = gbc.power_mah;
                    gbc.power_mah = pwr;
                    gbc.tx[0].time_msec = cpwr;
                }
            }
            make_global_bluetooth(sys);
        }
    }
    if rv < 17 {
        if let Some(gb) = sys.global_bluetooth.clone() {
            let tx_sum = gb.bluetooth_tx_time_msec;
            sys.global_bluetooth_controller = Some(ControllerActivity {
                idle_time_msec: gb.bluetooth_idle_time_msec as i64,
                rx_time_msec: gb.bluetooth_rx_time_msec as i64,
                power_mah: gb.bluetooth_power_mah as i64,
                tx: vec![TxLevel {
                    level: 0,
                    time_msec: tx_sum as i64,
                }],
            });
        }
        make_global_wifi_controller(sys);
    }
    if sys.misc.is_some() {
        if rv >= 14 {
            let gw_pair = sys
                .global_wifi
                .as_ref()
                .map(|gw| (gw.wifi_on_time_msec, gw.wifi_running_time_msec));
            let gn_vals = sys.global_network.as_ref().map(|gn| {
                (
                    gn.mobile_bytes_rx,
                    gn.mobile_bytes_tx,
                    gn.wifi_bytes_rx,
                    gn.wifi_bytes_tx,
                )
            });
            if let Some(m) = sys.misc.as_mut() {
                if let Some((on, running)) = gw_pair {
                    m.wifi_on_time_msec = on;
                    m.wifi_running_time_msec = running;
                }
                if let Some((mrx, mtx, wrx, wtx)) = gn_vals {
                    m.mobile_bytes_rx = mrx;
                    m.mobile_bytes_tx = mtx;
                    m.wifi_bytes_rx = wrx;
                    m.wifi_bytes_tx = wtx;
                }
            }
        } else {
            let (on, running) = sys
                .misc
                .as_ref()
                .map(|m| (m.wifi_on_time_msec, m.wifi_running_time_msec))
                .unwrap_or_default();
            sys.global_wifi = Some(GlobalWifi {
                wifi_on_time_msec: on,
                wifi_running_time_msec: running,
                ..Default::default()
            });
        }
    }
}

fn make_global_wifi_controller(sys: &mut BhSystem) {
    if let Some(gw) = sys.global_wifi.clone() {
        sys.global_wifi_controller = Some(ControllerActivity {
            idle_time_msec: gw.wifi_idle_time_msec as i64,
            rx_time_msec: gw.wifi_rx_time_msec as i64,
            power_mah: gw.wifi_power_mah as i64,
            tx: vec![TxLevel {
                level: 0,
                time_msec: gw.wifi_tx_time_msec as i64,
            }],
        });
    }
}

fn make_global_bluetooth(sys: &mut BhSystem) {
    if let Some(gbc) = sys.global_bluetooth_controller.clone() {
        let mut t: i64 = 0;
        for tx in &gbc.tx {
            t += tx.time_msec;
        }
        sys.global_bluetooth = Some(GlobalBluetooth {
            bluetooth_idle_time_msec: gbc.idle_time_msec as f32,
            bluetooth_rx_time_msec: gbc.rx_time_msec as f32,
            bluetooth_tx_time_msec: t as f32,
            bluetooth_power_mah: gbc.power_mah as f32,
        });
    }
}

fn post_process_app(app: &mut BhApp) {
    if let Some(wc) = app.wifi_controller.clone() {
        let w = app.wifi.get_or_insert_with(AppWifi::default);
        w.idle_time_msec = wc.idle_time_msec as f32;
        w.rx_time_msec = wc.rx_time_msec as f32;
        let mut t: i64 = 0;
        for tx in &wc.tx {
            t += tx.time_msec;
        }
        w.tx_time_msec = t as f32;
    } else if let Some(w) = app.wifi.as_ref() {
        app.wifi_controller = Some(ControllerActivity {
            idle_time_msec: w.idle_time_msec as i64,
            rx_time_msec: w.rx_time_msec as i64,
            power_mah: 0,
            tx: vec![TxLevel {
                level: 0,
                time_msec: w.tx_time_msec as i64,
            }],
        });
    }
}

// ---------------------------------------------------------------------------
// Duration helper (Go time.Duration.String for millisecond durations)
// ---------------------------------------------------------------------------

/// Go `time.Duration(ms*time.Millisecond).String()` for integer milliseconds.
pub fn format_go_duration_ms(ms: i64) -> String {
    if ms == 0 {
        return "0s".to_string();
    }
    let neg = ms < 0;
    let a = ms.unsigned_abs();
    let sign = if neg { "-" } else { "" };
    if a < 1000 {
        return format!("{}{}ms", sign, a);
    }
    let h = a / 3_600_000;
    let m = (a % 3_600_000) / 60_000;
    let s = (a % 60_000) / 1000;
    let rem = a % 1000;
    let mut out = String::from(sign);
    if h > 0 {
        out.push_str(&format!("{}h", h));
    }
    if h > 0 || m > 0 {
        out.push_str(&format!("{}m", m));
    }
    if rem == 0 {
        out.push_str(&format!("{}s", s));
    } else if h > 0 || m > 0 || s > 0 {
        let frac = format!("{:03}", rem);
        let frac = frac.trim_end_matches('0');
        out.push_str(&format!("{}.{}s", s, frac));
    } else {
        out.push_str(&format!(
            "{}.{}s",
            s,
            format!("{:03}", rem).trim_end_matches('0')
        ));
    }
    out
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

fn parse_build_meta(report_text: &str) -> (String, String, String) {
    let mut fingerprint = String::new();
    let mut build_id = String::new();
    let mut fp_device = String::new();
    for line in report_text.lines().take(2000) {
        let t = line.trim();
        if fingerprint.is_empty() && t.starts_with("Build fingerprint:") {
            let v = t["Build fingerprint:".len()..]
                .trim()
                .trim_matches('\'')
                .trim_matches('"');
            fingerprint = v.to_string();
            let parts: Vec<&str> = v.split(':').collect();
            if parts.len() >= 6 {
                let slash: Vec<&str> = parts[0].split('/').collect();
                if slash.len() >= 3 {
                    fp_device = slash[2].to_string();
                }
                let tail: Vec<&str> = parts[1].split('/').collect();
                if tail.len() >= 2 {
                    build_id = tail[1].to_string();
                }
            }
        } else if build_id.is_empty() && t.starts_with("Build:") {
            build_id = t["Build:".len()..].trim().to_string();
        }
        if !fingerprint.is_empty() && !build_id.is_empty() {
            break;
        }
    }
    (fingerprint, build_id, fp_device)
}

fn parse_model_internal(input: &BhCheckinModelInput<'_>) -> BhCheckinModel {
    let rows = checkin_stat_rows(input.report_text);
    let mut apps = parse_package_manager(&rows, input.pkgs);
    let mut system = BhSystem::default();
    let mut apk_seen: HashSet<(i32, String)> = HashSet::new();
    let mut all_app_power: f32 = 0.0;
    let mut report_version: i32 = -1;

    for r in &rows {
        if r.len() < 4 {
            continue;
        }
        let raw_uid: i32 = match r[1].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let raw_agg = &r[2];
        let section = r[3].as_str();
        if section == "uid" {
            continue;
        }
        if section == "vers" {
            if report_version == -1 {
                if let Some(tok) = r.get(4) {
                    if let Ok(v) = tok.parse::<i32>() {
                        report_version = v;
                    }
                }
            }
            continue;
        }
        if raw_agg != "l" && raw_agg != "i" {
            continue;
        }
        let remaining: Vec<&str> = r[4..].iter().map(String::as_str).collect();
        let mut uid = app_id_of(raw_uid);
        if uid == 0 {
            let ident = remaining.join(",");
            if let Ok(Some(pkg)) = guess_package(&ident, "", input.pkgs) {
                if !pkg.pkg_name.is_empty() && pkg.pkg_name != "android" {
                    uid = app_id_of(pkg.uid);
                }
            }
        }
        if let std::collections::btree_map::Entry::Vacant(vac) = apps.entry(uid) {
            let ident = remaining.join(",");
            let mut created: Option<BhApp> = None;
            if let Ok(Some(pkg)) = guess_package(&ident, "", input.pkgs) {
                if !pkg.pkg_name.is_empty() && pkg.pkg_name != "android" {
                    let mut a = BhApp {
                        uid,
                        name: pkg.pkg_name.clone(),
                        ..Default::default()
                    };
                    a.child.push(AppChild {
                        name: pkg.pkg_name.clone(),
                        version_code: pkg.version_code,
                        version_name: pkg.version_name,
                        apk: None,
                    });
                    created = Some(a);
                }
            }
            if created.is_none() {
                created = Some(BhApp {
                    uid,
                    ..Default::default()
                });
            }
            let _ = vac.insert(created.unwrap());
        }
        let rv_eff = if report_version != -1 {
            report_version
        } else {
            input.report_version_hint
        };
        let app = apps.get_mut(&uid).unwrap();
        parse_section(
            section,
            raw_uid,
            &remaining,
            app,
            &mut system,
            &mut apk_seen,
            &mut all_app_power,
            rv_eff,
        );
    }

    let final_rv = if report_version != -1 {
        report_version
    } else {
        input.report_version_hint
    };

    let mut suid_map: BTreeMap<i32, String> = BTreeMap::new();
    for pkg in input.pkgs {
        if !pkg.shared_user_id.is_empty() {
            suid_map.insert(pkg.uid, pkg.shared_user_id.clone());
        }
    }
    process_app_info(&mut apps, &suid_map);
    let mut app_list: Vec<BhApp> = apps.into_values().collect();
    for app in app_list.iter_mut() {
        aggregate_app_apk(app);
    }
    system.power_use_item.push(SystemPowerUseItem {
        name: 6, // APP
        computed_power_mah: all_app_power,
        modern_name: None,
    });
    if let Some(m) = system.misc.as_mut() {
        let br = system
            .battery
            .as_ref()
            .map(|b| b.battery_realtime_msec)
            .unwrap_or(0.0);
        m.screen_off_time_msec = br - m.screen_on_time_msec;
    }
    post_process_system(&mut system, final_rv);
    for app in app_list.iter_mut() {
        post_process_app(app);
    }
    let b_cap = system
        .power_use_summary
        .as_ref()
        .map(|p| p.battery_capacity_mah)
        .unwrap_or(0.0);
    for app in app_list.iter_mut() {
        if b_cap > 0.0 {
            let comp = app
                .power_use_item
                .as_ref()
                .map(|p| p.computed_power_mah)
                .unwrap_or(0.0);
            app.device_power_prediction = 100.0f32 * comp / b_cap;
        }
        if let Some(cpu) = app.cpu.as_ref().filter(|_| b_cap > 0.0) {
            let x = cpu.power_ma_ms / (1000.0f32 * 60.0f32 * 60.0f32);
            app.cpu_power_prediction = 100.0f32 * x / b_cap;
        }
        app.display_name = if app.name.is_empty() {
            format!("UNKNOWN_{}", app.uid)
        } else {
            app.name.clone()
        };
    }
    app_list.sort_by(|a, b| a.display_name.as_bytes().cmp(b.display_name.as_bytes()));

    let (fingerprint, build_id, fp_device) = parse_build_meta(input.report_text);
    let device = if input.device.is_empty() {
        fp_device
    } else {
        input.device.clone()
    };
    let pws = system.power_use_summary.clone().unwrap_or_default();
    BhCheckinModel {
        report_version: final_rv,
        device,
        build_id,
        fingerprint,
        power_use_summary: pws,
        system,
        apps: app_list,
        sensors: input.sensors.clone(),
    }
}

/// Parse the official BatteryStats checkin model from a full bugreport text.
pub fn parse_checkin_model(input: &BhCheckinModelInput<'_>) -> BhCheckinModel {
    parse_model_internal(input)
}

/// Convenience entry: extracts packages from the report text and uses empty sensors.
pub fn parse_checkin_model_from_text(report_text: &str, device: &str) -> BhCheckinModel {
    let (pkgs, _errs) = bh_history::extract_apps_from_bug_report(report_text);
    let sensors: BTreeMap<i32, BhSensorInfo> = BTreeMap::new();
    let input = BhCheckinModelInput {
        report_text,
        report_version_hint: 0,
        pkgs: &pkgs,
        sensors: &sensors,
        device: device.to_string(),
    };
    parse_checkin_model(&input)
}

// ---------------------------------------------------------------------------
// Tests (self-contained synthetic strings only)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn model_from(lines: &str, hint: i32) -> BhCheckinModel {
        let pkgs: Vec<PackageInfo> = Vec::new();
        let sensors: BTreeMap<i32, BhSensorInfo> = BTreeMap::new();
        let text = format!(
            "------ CHECKIN BATTERYSTATS (synthetic) ------\n{}\n------ END ------\n",
            lines
        );
        let input = BhCheckinModelInput {
            report_text: &text,
            report_version_hint: hint,
            pkgs: &pkgs,
            sensors: &sensors,
            device: "cheetah".to_string(),
        };
        parse_checkin_model(&input)
    }

    #[test]
    fn misc_v14_dummy_indices_and_post_process() {
        let m = model_from(
            "9,0,i,vers,36,216,DP11.261016.003,DP11.261016.003\n\
             9,0,l,bt,0,169954431,5868294,173028932,8942794,1797951188113,169873474,5787336,4572,4550000,4562000,0\n\
             9,0,l,gn,0,0,9194329,2088886,0,0,14967,17060,0,0\n\
             9,0,l,gwfl,169954431,0,0,0,0\n\
             9,0,l,m,80957,0,0,2728436,0,0,62397,0,78,167514825,10,169795848,1,0,0,0,0,0,0,0,21600805\n",
            36,
        );
        let misc = m.system.misc.as_ref().unwrap();
        assert_eq!(misc.screen_on_time_msec, 80957.0);
        assert_eq!(misc.phone_on_time_msec, 0.0);
        assert_eq!(misc.full_wakelock_time_msec, 0.0);
        assert_eq!(misc.partial_wakelock_time_msec, 2728436.0);
        assert_eq!(misc.interactive_time_msec, 62397.0);
        assert_eq!(misc.connectivity_changes, 78.0);
        assert_eq!(misc.device_idle_mode_enabled_time_msec, 167514832.0);
        assert_eq!(misc.max_device_idle_mode_enabled_time_msec, 21600805);
        // final[1] dummy filled from bt realtime - screen_on
        assert_eq!(misc.screen_off_time_msec, 169873472.0);
        // final[3..9] dummies filled from gwfl/gn
        assert_eq!(misc.wifi_on_time_msec, 169954432.0);
        assert_eq!(misc.wifi_bytes_rx, 9194329.0);
        assert_eq!(misc.wifi_bytes_tx, 2088886.0);
    }

    #[test]
    fn gmcd_c0_truncation_and_transfer() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,0,l,gmcd,59466,47657820,2327.6623258333334,1206.5937086111112,0,0,0,0,0\n",
            36,
        );
        let c = m.system.global_modem_controller.as_ref().unwrap();
        assert_eq!(c.idle_time_msec, 59466);
        assert_eq!(c.rx_time_msec, 47657820);
        assert_eq!(c.power_mah, 2327);
        assert_eq!(c.tx[0].time_msec, 1206);
        let transfer = c.rx_time_msec + c.tx.iter().map(|t| t.time_msec).sum::<i64>();
        assert_eq!(transfer, 47659026);
        assert_eq!(format_go_duration_ms(transfer), "13h14m19.026s");
    }

    #[test]
    fn st_six_slots_and_int64_precision() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,1000,l,st,11,22,169954431,44,55,66,77\n",
            36,
        );
        let st = m.app_by_uid(1000).unwrap().state_time.as_ref().unwrap();
        assert_eq!(st.top_time_msec, 11);
        assert_eq!(st.foreground_service_time_msec, 22);
        assert_eq!(st.top_sleeping_time_msec, 169954431);
        assert_eq!(st.foreground_time_msec, 44.0);
        assert_eq!(st.background_time_msec, 55);
        assert_eq!(st.cached_time_msec, 66.0);
        assert_eq!(
            format_go_duration_ms(st.top_sleeping_time_msec),
            "47h12m34.431s"
        );
    }

    #[test]
    fn wakelock_total_minus_one_and_positive_merge() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,1000,l,wl,lockA,0,f,0,-1,-1,-1,10,p,2,3,4,100,20,w,1,0,0,5,0,0,0,0\n\
             9,1000,l,wl,lockA,1,f,2,7,8,200,11,p,3,9,10,300,21,w,4,5,6,400,0,0,0,0\n",
            36,
        );
        let app = m.app_by_uid(1000).unwrap();
        let w = app.wakelock.iter().find(|w| w.name == "lockA").unwrap();
        // first partial_total=100, second 300 => 400; full total: -1 then 200 => -1+200=199
        assert_eq!(w.partial_total_duration_msec, 400);
        assert_eq!(w.full_total_duration_msec, 199);
        assert_eq!(w.partial_time_msec, 21.0);
        assert_eq!(w.partial_count, 5.0);
        assert_eq!(w.partial_current_duration_msec, 9);
        assert_eq!(w.partial_max_duration_msec, 10);
    }

    #[test]
    fn controller_merge_for_app() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,1000,l,wfcd,10,20,30.9,7,5\n\
             9,1000,l,wfcd,1,2,3.1,4,6\n",
            36,
        );
        let app = m.app_by_uid(1000).unwrap();
        let wc = app.wifi_controller.as_ref().unwrap();
        assert_eq!(wc.idle_time_msec, 11);
        assert_eq!(wc.rx_time_msec, 22);
        assert_eq!(wc.power_mah, 33);
        assert_eq!(wc.tx.len(), 2);
        assert_eq!(wc.tx[0].time_msec, 11);
        assert_eq!(wc.tx[1].time_msec, 11);
        // postProcessApp copied wifi controller into wifi
        let wifi = app.wifi.as_ref().unwrap();
        assert_eq!(wifi.idle_time_msec, 11.0);
        assert_eq!(wifi.rx_time_msec, 22.0);
        assert_eq!(wifi.tx_time_msec, 22.0);
    }

    #[test]
    fn apk_seen_dedups_wakeups_and_merges_services() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,1000,l,apk,48,com.android.settings,com.android.settings.SettingsService,0,0,1\n\
             9,1000,l,apk,48,com.android.settings,com.android.settings.SettingsService,0,0,2\n\
             9,1000,l,apk,56,com.android.settings,com.android.settings.Other,10,1,3\n",
            36,
        );
        let app = m.app_by_uid(1000).unwrap();
        let child = app
            .child
            .iter()
            .find(|c| c.name == "com.android.settings")
            .unwrap();
        let capk = child.apk.as_ref().unwrap();
        assert_eq!(capk.wakeups, 48.0);
        let s1 = capk
            .service
            .iter()
            .find(|s| s.name == "com.android.settings.SettingsService")
            .unwrap();
        assert_eq!(s1.launches, 3.0);
        assert_eq!(capk.service.len(), 2);
        // aggregateAppApk: wakeups 48, services merged across children
        let aapk = app.apk.as_ref().unwrap();
        assert_eq!(aapk.wakeups, 48.0);
        assert_eq!(aapk.service.len(), 2);
        let other = aapk
            .service
            .iter()
            .find(|s| s.name == "com.android.settings.Other")
            .unwrap();
        assert_eq!(other.start_time_msec, 10.0);
        assert_eq!(other.starts, 1.0);
        assert_eq!(other.launches, 3.0);
    }

    #[test]
    fn sensor_parse_and_merge() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,1000,l,sr,1,169954431,0,0,169954431,169954431\n\
             9,1000,l,sr,1,0,2,1,20,5\n\
             9,1000,l,sr,16842753,33546,1,1,63413,63413\n",
            36,
        );
        let app = m.app_by_uid(1000).unwrap();
        assert_eq!(app.sensor.len(), 2);
        let s1 = app.sensor.iter().find(|s| s.number == 1).unwrap();
        assert_eq!(s1.total_time_msec, 169954432.0);
        assert_eq!(s1.count, 2.0);
        assert_eq!(s1.background_count, 1);
        assert_eq!(s1.actual_time_msec, 169954451);
        assert_eq!(s1.background_actual_time_msec, 169954436);
        let views = app.sensor_views(&m.sensors);
        assert_eq!(views[0].name, "unknown sensor (#1)");
        assert_eq!(views[0].total_time_ms, 169954432);
    }

    #[test]
    fn process_merge_by_name() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,1000,l,pr,procA,10,20,1,2,1,0\n\
             9,1000,l,pr,procA,5,6,2,3,0,1\n\
             9,1000,l,pr,procB,7,8,0,0,0,0\n",
            36,
        );
        let app = m.app_by_uid(1000).unwrap();
        assert_eq!(app.process.len(), 2);
        let a = app.process.iter().find(|p| p.name == "procA").unwrap();
        assert_eq!(a.user_time_msec, 15.0);
        assert_eq!(a.system_time_msec, 26.0);
        assert_eq!(a.foreground_time_msec, 3.0);
        assert_eq!(a.starts, 5.0);
        assert_eq!(a.anrs, 1.0);
        assert_eq!(a.crashes, 1.0);
    }

    #[test]
    fn app_naming_branches() {
        let mut apps: BTreeMap<i32, BhApp> = BTreeMap::new();
        let mk = |uid: i32, child_names: &[&str], procs: &[&str]| {
            let mut a = BhApp {
                uid,
                ..Default::default()
            };
            for n in child_names {
                a.child.push(AppChild {
                    name: n.to_string(),
                    version_code: Some(7),
                    version_name: Some("1.0".into()),
                    apk: None,
                });
            }
            for p in procs {
                a.process.push(AppProcess {
                    name: p.to_string(),
                    ..Default::default()
                });
            }
            a
        };
        // GroupName(suid) -> MEDIA
        let mut a400 = mk(400, &["x.pkg"], &[]);
        a400.name = "SHOULD_BE_OVERRIDDEN".into();
        apps.insert(400, a400);
        // KnownUIDs -> ANDROID_SYSTEM
        apps.insert(1000, mk(1000, &["a", "b"], &[]));
        // single child -> name + version
        apps.insert(1100, mk(1100, &["com.example.single"], &[]));
        // SharedUserID(suid) with >1 child
        apps.insert(1200, mk(1200, &["p1", "p2"], &[]));
        // process: prefix when no child
        apps.insert(1300, mk(1300, &[], &["zeta", "alpha"]));
        // sorted children join
        apps.insert(1400, mk(1400, &["b.pkg", "a.pkg"], &[]));
        let mut suid: BTreeMap<i32, String> = BTreeMap::new();
        suid.insert(400, "android.media".to_string());
        suid.insert(1200, "com.example.shared".to_string());
        process_app_info(&mut apps, &suid);
        assert_eq!(apps[&400].name, "MEDIA");
        assert_eq!(apps[&1000].name, "ANDROID_SYSTEM");
        assert_eq!(apps[&1100].name, "com.example.single");
        assert_eq!(apps[&1100].version_code, Some(7));
        assert_eq!(apps[&1200].name, "SharedUserID(com.example.shared)");
        assert_eq!(apps[&1300].name, "process:alpha|zeta");
        assert_eq!(apps[&1400].name, "a.pkg|b.pkg");
        // empty name display fallback
        let empty = BhApp {
            uid: 1082,
            name: String::new(),
            ..Default::default()
        };
        let display = if empty.name.is_empty() {
            format!("UNKNOWN_{}", empty.uid)
        } else {
            empty.name.clone()
        };
        assert_eq!(display, "UNKNOWN_1082");
    }

    #[test]
    fn bt_float32_precision_and_duration() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,0,l,bt,0,169954431,5868294,173028932,8942794,1797951188113,169873474,5787336,4572,4550000,4562000,0\n",
            36,
        );
        let b = m.system.battery.as_ref().unwrap();
        assert_eq!(b.battery_realtime_msec, 169954432.0);
        assert_eq!(
            format_go_duration_ms(b.battery_realtime_msec as i64),
            "47h12m34.432s"
        );
        assert_eq!(b.screen_off_realtime_msec, 169873472.0);
        assert_eq!(b.start_clock_time_msec, 1797951188113);
    }

    #[test]
    fn pwi_and_predictions() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x\n\
             9,0,l,pws,4572,2324,2324,2324\n\
             9,10243,l,pwi,uid,14.0,0,0,0\n\
             9,10243,l,cpu,30,0,3600000\n\
             9,0,l,pwi,scrn,4.62,0,0,0\n\
             9,0,l,pwi,unknownname,9.0,0,0,0\n",
            36,
        );
        let app = m.app_by_uid(10243).unwrap();
        assert_eq!(
            app.power_use_item.as_ref().unwrap().computed_power_mah,
            14.0
        );
        assert!((app.device_power_prediction - (100.0 * 14.0 / 4572.0)).abs() < 1e-5);
        assert!(app.cpu_power_prediction > 0.0);
        // system pwi includes scrn + APP + explicitly unknown item
        assert_eq!(m.system.power_use_item.len(), 3);
        assert!(m
            .system
            .power_use_item
            .iter()
            .any(|p| p.modern_name.as_deref() == Some("UNKNOWN")));
        assert!(m.system.power_use_item.iter().any(|p| p.name == 5));
        assert!(m
            .system
            .power_use_item
            .iter()
            .any(|p| p.name == 6 && p.computed_power_mah == 14.0));
    }
    #[test]
    fn wakeup_reason_view_uses_official_decode() {
        let m = model_from(
            "9,0,i,vers,36,0,x,x
             9,0,l,wr,Abort: Pending Wakeup Sources: foo,26830,31
             9,0,l,wr,392 cp2ap_wakeup,100,2
",
            36,
        );
        let views = m.wakeup_reason_views();
        assert_eq!(views.len(), 2);
        for v in &views {
            assert_eq!(v.display_name, v.raw_name);
            assert_eq!(v.title, "");
        }
    }
    #[test]
    fn scheduled_job_scrub_preserves_workmanager_tag_and_redacts_email() {
        let mut app = BhApp::default();
        let tag = "#DailyWorker#@com.android.providers.media.module/com.example.DailyWorker";
        parse_app_scheduled_job(&[tag, "1", "1", "0", "0"], &mut app);
        parse_app_scheduled_job(&["person@example.com", "1", "1", "0", "0"], &mut app);
        assert_eq!(app.scheduled_job[0].name, tag);
        assert_eq!(app.scheduled_job[1].name, "XXX@example.com");
    }
}
