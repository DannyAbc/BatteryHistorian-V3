//! 归一化（`NormalizeStats` 语义迁移，SRC-013）：同设备不同起点并列的分母换算。
//!
//! 分母 `hours=roundToTwoDecimal(battery_realtime_msec/3_600_000)` 先舍入再除；
//! float32/float64 槽位以 f64 计算并 `roundToTwoDecimal(value/hours)`，
//! int32/int64 槽位 `(value/hours)` 向零截断；BatteryStatsIDMap 字段原样保留；
//! string ID 保留，非 ID string 只警告不换算；`hours==0` 报稳定
//! `NORMALIZATION_ZERO_DURATION`。只处理 NormalizeStats 枚举的 System/App 字段：
//! System 未枚举字段不保留、BatteryLevel 原样；App 从 clone 开始、未枚举字段
//! 保持原值；charge/discharge step 不进入 normalized 输出。

use std::collections::BTreeMap;

use bh_record::{RecordValue, StandardRecord};

use crate::delta::encode_projected;
use crate::model::{round_to_two_decimal, slot_or_variant, ComparisonWarning, Slot};

/// 归一化失败（稳定错误码 `NORMALIZATION_ZERO_DURATION`，CLI rc=2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NormalizeError {
    /// 归一化分母为 0。
    ZeroDuration,
}

impl NormalizeError {
    pub fn code(&self) -> &'static str {
        match self {
            NormalizeError::ZeroDuration => "NORMALIZATION_ZERO_DURATION",
        }
    }
}

/// 归一化分母：`roundToTwoDecimal(battery_realtime_msec / 3_600_000)`；0 报错。
pub fn battery_hours(battery_realtime_msec: f64) -> Result<f64, NormalizeError> {
    let hours = round_to_two_decimal(battery_realtime_msec / 3_600_000.0);
    if hours == 0.0 {
        Err(NormalizeError::ZeroDuration)
    } else {
        Ok(hours)
    }
}

/// 单值归一化（normalizeValue 语义）。
pub fn normalize_value(
    family: &str,
    field: &str,
    v: &RecordValue,
    hours: f64,
) -> (RecordValue, bool) {
    let slot = slot_or_variant(family, field, v);
    match slot {
        // ID 字段原样保留。
        Slot::Id => (v.clone(), false),
        Slot::Float => match v {
            RecordValue::Int(i) => (
                encode_projected(
                    family,
                    RecordValue::Float(round_to_two_decimal(*i as f64 / hours)),
                ),
                false,
            ),
            RecordValue::Float(f) => (
                encode_projected(family, RecordValue::Float(round_to_two_decimal(*f / hours))),
                false,
            ),
            RecordValue::Str(_) => (v.clone(), true),
            _ => (v.clone(), false),
        },
        Slot::Int => match v {
            RecordValue::Int(i) => (
                encode_projected(family, RecordValue::Int((*i as f64 / hours) as i64)),
                false,
            ),
            RecordValue::Float(f) => (
                encode_projected(family, RecordValue::Int((*f / hours) as i64)),
                false,
            ),
            RecordValue::Str(_) => (v.clone(), true),
            _ => (v.clone(), false),
        },
    }
}

/// NormalizeStats 枚举分类（checkin_normalize.go:58-108 System / :114-160 App）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NormClass {
    /// 枚举字段：换算（未登记槽位按 raw 值类型回退）。
    Enumerated,
    /// 原样保留（BatteryLevel 直接赋值；App 未枚举字段 clone 保持原值；
    /// meta/身份载体）。
    Kept,
    /// System 未枚举字段（step/controller/GlobalWifi/GlobalBluetooth/
    /// WifiSignalStrength…）：新对象语义不保留。
    Dropped,
}

fn norm_class(family: &str) -> NormClass {
    match family {
        // System 枚举（checkin_normalize.go:62-107）：Battery/BatteryDischarge/
        // BluetoothState/DataConnection/GlobalNetwork/KernelWakelock/Misc/
        // PowerUseItem/PowerUseSummary/ScreenBrightness/SignalScanningTime/
        // SignalStrength/WakeupReason/WifiState/WifiSupplicantState。
        "bt" | "dc" | "bst" | "bsc" | "dct" | "dcc" | "gn" | "kwl" | "m" | "pwi" | "pws" | "br"
        | "sst" | "sgt" | "sgc" | "wr" | "wst" | "wsc" | "wsst" | "wssc" => NormClass::Enumerated,
        // BatteryLevel 原样（`s.BatteryLevel = s1.GetBatteryLevel()`）。
        "lv" => NormClass::Kept,
        // App 枚举（checkin_normalize.go:120-159）：Foreground/Apk/Network/
        // PowerUseItem/Process/Sensor/StateTime/Vibrator/Wakelock/WakeupAlarm/
        // Wifi/UserActivity/ScheduledJob。
        "fg" | "apk" | "nt" | "pr" | "sr" | "st" | "vib" | "wl" | "wua" | "wfl" | "ua" | "jb" => {
            NormClass::Enumerated
        }
        // App 未枚举（normalizeApp clone 保持原值）：Cpu/BluetoothMisc/app
        // controller/Sync/Flashlight/Camera/Video/Audio。
        "cpu" | "blem" | "ble" | "mcd" | "wfcd" | "sy" | "fla" | "cam" | "vid" | "aud" => {
            NormClass::Kept
        }
        // meta/身份载体原样保留（vers/uid；child/head 身份不换算）。
        "vers" | "uid" => NormClass::Kept,
        // System 未枚举（csd/dsd step、gble/gmcd/gwfcd controller、gwfl/
        // wsgt/wsgc…）：新对象语义不保留（step 不进入 normalized 输出）。
        _ => NormClass::Dropped,
    }
}

/// 归一化一组 raw 记录（变换后仍为 raw 记录，经既有 project_records 回 records/v1）。
pub fn normalize_records(
    records: &[StandardRecord],
    hours: f64,
    warnings: &mut Vec<ComparisonWarning>,
) -> Vec<StandardRecord> {
    let mut out = Vec::new();
    for rec in records {
        let family = rec
            .order_key
            .metric_name
            .strip_prefix("checkin.")
            .unwrap_or(&rec.order_key.metric_name);
        match norm_class(family) {
            NormClass::Dropped => continue,
            NormClass::Kept => out.push(rec.clone()),
            NormClass::Enumerated => {
                let mut values = BTreeMap::new();
                for (k, v) in &rec.values {
                    let (nv, warn_str) = normalize_value(family, k, v, hours);
                    if warn_str {
                        warnings.push(ComparisonWarning::NonNumericOrMissing {
                            path: format!("checkin.{family}.{k}"),
                            entity: rec.order_key.entity_key.0.clone(),
                            field: k.clone(),
                        });
                    }
                    values.insert(k.clone(), nv);
                }
                out.push(crate::delta::build_raw_record(
                    &rec.order_key.source_id,
                    &rec.order_key.entity_key.0,
                    &rec.order_key.metric_name,
                    values,
                ));
            }
        }
    }
    out
}
