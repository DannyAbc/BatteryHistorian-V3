//! 比较闭包模型：模式/角色/槽位分类/结构化警告/同起点锚点。
//!
//! 槽位分类按冻结 proto 槽位类型（float32/float64 统一 f64 计算；int32/int64
//! 向零截断；BatteryStatsIDMap 字段原样保留）。`field_slot` 覆盖 fixture 向量域
//! （bt/dc/ua/pwi/csd/dsd）；其余家族按 raw 值类型回退（Int→Int、Float→Float）。

use bh_record::RecordValue;

/// 比较模式（checkin-comparison/v1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComparisonMode {
    /// 同设备＋同起点（含同起点锚点与 step 后缀）。
    Delta,
    /// 同设备＋不同起点（两侧各自归一化后并列）。
    NormalizedPair,
    /// 不同设备或设备身份不可验证（两侧原始并列）。
    IndependentPair,
}

impl ComparisonMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ComparisonMode::Delta => "delta",
            ComparisonMode::NormalizedPair => "normalized_pair",
            ComparisonMode::IndependentPair => "independent_pair",
        }
    }
}

/// 结果角色（outer results 固定 delta 或 later,early）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Delta,
    Later,
    Early,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Delta => "delta",
            Role::Later => "later",
            Role::Early => "early",
        }
    }
}

/// 数值槽位分类（冻结 proto 槽位类型）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// float32/float64 槽位：以 f64 计算并 roundToTwoDecimal（delta 未舍入差）。
    Float,
    /// int32/int64 槽位：直接有符号差；归一化向零截断。
    Int,
    /// BatteryStatsIDMap 标识字段：原样保留（取 first 非零/非空值，否则 second）。
    Id,
}

/// 同起点锚点（`ComputeDeltaFromSameDevice` 的四写；仅 Delta 模式）。
///
/// 四写从 later/earlier 原始数据计算（checkin_delta.go:87-95）并应用到输出：
/// start_clock/start_time_usec 来自 earlier 的 bt（second），end=later.end、
/// capacity=later 自身 PowerUseSummary.battery_capacity_mah。
#[derive(Debug, Clone, PartialEq)]
pub struct SameStartAnchors {
    /// `earlier.start_clock_time_msec + int64(earlier.total_realtime_msec)`。
    pub start_clock_msec: i64,
    /// `start_clock_msec * 1000`（与投影 time_us 同源）。
    pub start_time_usec: i64,
    /// later 自身的 end（raw meta 载体 `end_time_usec`，缺省 0 = 冻结本地 lane 值）。
    pub end_time_usec: i64,
    /// later 自身的 PowerUseSummary.battery_capacity_mah（无 pws 载体取冻结零值）。
    pub battery_capacity_mah: f64,
}

/// 结构化比较警告（outer warnings；golden 不含此项，回退警告由 Rust 聚焦测试验收）。
#[derive(Debug, Clone, PartialEq)]
pub enum ComparisonWarning {
    /// 计数器回退：两侧同字段均存在且 later<earlier（保留负值，不钳零）。
    CounterRegression {
        path: String,
        entity: String,
        later: f64,
        earlier: f64,
    },
    /// raw Missing/Unknown/Unavailable/Str 不参与数值运算（不得借 getter 变 0）。
    NonNumericOrMissing {
        path: String,
        entity: String,
        field: String,
    },
}

impl ComparisonWarning {
    /// 稳定警告码。
    pub fn code(&self) -> &'static str {
        match self {
            ComparisonWarning::CounterRegression { .. } => "COUNTER_REGRESSION",
            ComparisonWarning::NonNumericOrMissing { .. } => "NON_NUMERIC_OR_MISSING",
        }
    }
}

/// 家族字段槽位（fixture 向量域；None = 按 raw 值类型回退）。
///
/// 锚点：batterystats.proto（bt/dc/ua/pwi 槽位类型）、BatteryStatsIDMap
/// （checkin_parse.go:328-396）、projection.rs STEP_SLOTS 注释。
pub fn field_slot(family: &str, field: &str) -> Option<Slot> {
    match family {
        "bt" => Some(match field {
            "start_clock_time_msec" => Slot::Id,
            "start_count"
            | "battery_realtime_msec"
            | "battery_uptime_msec"
            | "total_realtime_msec"
            | "total_uptime_msec"
            | "screen_off_realtime_msec"
            | "screen_off_uptime_msec"
            | "screen_doze_time_msec" => Slot::Float,
            "estimated_battery_capacity_mah"
            | "min_learned_battery_capacity_uah"
            | "max_learned_battery_capacity_uah" => Slot::Int,
            _ => return None,
        }),
        "dc" => Some(match field {
            "lower_bound" | "upper_bound" | "screen_on" | "screen_off" | "screen_doze" => {
                Slot::Float
            }
            "total_mah"
            | "total_mah_screen_off"
            | "total_mah_screen_doze"
            | "total_mah_light_doze"
            | "total_mah_deep_doze" => Slot::Int,
            _ => return None,
        }),
        "ua" => Some(match field {
            "uid" => Slot::Id,
            // ua 逐位计数键（other/button/touch/…）均对应 count float32 槽位。
            _ => Slot::Float,
        }),
        "pwi" => Some(match field {
            "name" => Slot::Id,
            "computed_power_mah" => Slot::Float,
            _ => return None,
        }),
        "csd" | "dsd" => Some(match field {
            "time_msec" | "level" => Slot::Float,
            _ => return None,
        }),
        // System.Misc（proto 24-28 为 int64、25/27 为 int32，其余 float32）。
        "m" => Some(match field {
            "device_light_idle_mode_enabled_time_msec"
            | "max_device_light_idle_mode_enabled_time_msec"
            | "max_device_idle_mode_enabled_time_msec"
            | "device_light_idle_mode_enabled_count"
            | "device_light_idling_count" => Slot::Int,
            _ => Slot::Float,
        }),
        // System.PowerUseSummary（battery_capacity_mah 为 BatteryStatsIDMap 标识）。
        "pws" => Some(match field {
            "battery_capacity_mah" => Slot::Id,
            _ => Slot::Float,
        }),
        // System.ScreenBrightness（name 为标识；time_msec float32）。
        "br" => Some(match field {
            "name" => Slot::Id,
            _ => Slot::Float,
        }),
        // System.SignalScanningTime（time_msec float32）。
        "sst" => Some(match field {
            "time_msec" => Slot::Float,
            _ => return None,
        }),
        // System.BatteryLevel（start/current_level float32；normalize 原样保留）。
        "lv" => Some(match field {
            "start_level" | "current_level" => Slot::Float,
            _ => return None,
        }),
        // App.Apk（name 标识；wakeups/service 槽位 float32）。
        "apk" => Some(match field {
            "name" | "service_name" => Slot::Id,
            _ => Slot::Float,
        }),
        // App.Process（name 标识；其余 float32）。
        "pr" => Some(match field {
            "name" => Slot::Id,
            _ => Slot::Float,
        }),
        // App.Sensor（number 标识；background_count int32、actual_time 两槽 int64）。
        "sr" => Some(match field {
            "number" => Slot::Id,
            "background_count" | "actual_time_msec" | "background_actual_time_msec" => Slot::Int,
            _ => Slot::Float,
        }),
        // App.Wifi（scan_count_bg int32、scan_actual_time 两槽 int64，其余 float32）。
        "wfl" => Some(match field {
            "scan_count_bg" | "scan_actual_time_msec" | "scan_actual_time_msec_bg" => Slot::Int,
            _ => Slot::Float,
        }),
        // system time/count 对（raw 键=等级名；proto time/count float32 槽位）。
        "bst" | "bsc" | "dct" | "dcc" | "sgt" | "sgc" | "wst" | "wsc" | "wsst" | "wssc"
        | "wsgt" | "wsgc" => Some(Slot::Float),
        // KernelWakelock（name 标识；current/max_duration_msec int64，其余 float32）。
        "kwl" => Some(match field {
            "name" => Slot::Id,
            "current_duration_msec" | "max_duration_msec" => Slot::Int,
            _ => Slot::Float,
        }),
        // WakeupReason（name 标识；time/count float32）。
        "wr" => Some(match field {
            "name" => Slot::Id,
            _ => Slot::Float,
        }),
        // GlobalNetwork（bt_bytes_rx/tx int64，其余 float32）。
        "gn" => Some(match field {
            "bt_bytes_rx" | "bt_bytes_tx" => Slot::Int,
            _ => Slot::Float,
        }),
        // App.Wakelock（name 标识；*_duration_msec int64，其余 float32）。
        "wl" => Some(match field {
            "name" => Slot::Id,
            "full_current_duration_msec"
            | "full_max_duration_msec"
            | "full_total_duration_msec"
            | "partial_current_duration_msec"
            | "partial_max_duration_msec"
            | "partial_total_duration_msec"
            | "window_current_duration_msec"
            | "window_max_duration_msec"
            | "window_total_duration_msec" => Slot::Int,
            _ => Slot::Float,
        }),
        // App.WakeupAlarm（name 标识；count int32）。
        "wua" => Some(match field {
            "name" => Slot::Id,
            "count" => Slot::Int,
            _ => Slot::Float,
        }),
        // App.Sync / App.ScheduledJob（name 标识；background_time_msec int64、
        // background_count int32，其余 float32）。
        "sy" | "jb" => Some(match field {
            "name" => Slot::Id,
            "background_time_msec" | "background_count" => Slot::Int,
            _ => Slot::Float,
        }),
        // App.Network（bt_bytes/wakeup_count/*_bg 槽位 int，其余 float32）。
        "nt" => Some(match field {
            "bt_bytes_rx"
            | "bt_bytes_tx"
            | "mobile_wakeup_count"
            | "wifi_wakeup_count"
            | "mobile_bytes_bg_rx"
            | "mobile_bytes_bg_tx"
            | "wifi_bytes_bg_rx"
            | "wifi_bytes_bg_tx"
            | "mobile_packets_bg_rx"
            | "mobile_packets_bg_tx"
            | "wifi_packets_bg_rx"
            | "wifi_packets_bg_tx" => Slot::Int,
            _ => Slot::Float,
        }),
        // App.StateTime（top/foreground_service/top_sleeping/background int64，
        // 其余 float32）。
        "st" => Some(match field {
            "top_time_msec"
            | "foreground_service_time_msec"
            | "top_sleeping_time_msec"
            | "background_time_msec" => Slot::Int,
            _ => Slot::Float,
        }),
        // App.Foreground/Vibrator/Flashlight/Camera/Video/Audio（float32 槽位）。
        "fg" | "vib" | "fla" | "cam" | "vid" | "aud" => Some(Slot::Float),
        // ControllerActivity（idle/rx/power/monitored_rail_charge_consumed_mah
        // 与 TxLevel.time_msec 均 int64；rail 为 C1 扩展键，同标量差；
        // subtractController :511-533 直接有符号整数差）。
        "ble" | "mcd" | "wfcd" | "gmcd" | "gwfcd" | "gble" => Some(Slot::Int),
        _ => None,
    }
}

/// BatteryStatsIDMap 标识字段判定（家族字段级；其余家族的 name/number 首字段）。
pub fn is_id_field(family: &str, field: &str) -> bool {
    matches!(field_slot(family, field), Some(Slot::Id))
        || matches!(
            (family, field),
            (
                "kwl" | "wr" | "wua" | "sy" | "jb" | "pr" | "br" | "apk",
                "name"
            ) | ("sr", "number")
        )
}

/// 数值槽位回退：tabulated 槽位优先，否则按 raw 值类型（Int→Int、Float→Float）。
pub(crate) fn slot_or_variant(family: &str, field: &str, v: &RecordValue) -> Slot {
    if let Some(s) = field_slot(family, field) {
        return s;
    }
    if is_id_field(family, field) {
        return Slot::Id;
    }
    match v {
        RecordValue::Float(_) => Slot::Float,
        _ => Slot::Int,
    }
}

/// roundToTwoDecimal（frozen checkin_normalize.go:28-36，half-away-from-zero；
/// Go math.Floor/Ceil 语义，不用 half-even/银行家舍入）。
pub fn round_to_two_decimal(val: f64) -> f64 {
    let rounded = if val > 0.0 {
        (val * 100.0 + 0.5).floor()
    } else {
        (val * 100.0 - 0.5).ceil()
    };
    rounded / 100.0
}
