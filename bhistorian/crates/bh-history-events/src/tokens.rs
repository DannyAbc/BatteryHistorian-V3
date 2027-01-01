//! history token 表（P61/B2，表驱动；设计 `docs/b2-history-projection-design-2026-11-22.md`）。
//!
//! 源锚点（全部主源实证，不猜语义）：
//! - state/state2 位与掩码值名：AOSP `BatteryStats.java` HISTORY_STATE_DESCRIPTIONS /
//!   HISTORY_STATE2_DESCRIPTIONS（android-13.0.0_r1 tag :2649-2700 段；master P12 件
//!   :3017-3080；Sd :2649、Ud :2677、Chtp :2690）。
//! - 事件名：HISTORY_EVENT_CHECKIN_NAMES（android-13 :2922；master :3089-3094），
//!   checkin 事件值一律 poolIdx（android-13 :6987）。
//! - wr=wake_reason poolIdx（android-13 :6958-6959）；w flag 可带 =poolIdx
//!   （printBitDescriptions android-13 :6691-6701）。
//! - Bl/Bt/Bv/Bcc 整数（android-13 :6926-6941；Bcc=batteryChargeUah/1000 mAh）；
//!   Mrc/Wrc=DecimalFormat("#.##") 十进制词素（android-13 :6944-6950，P61 V2 核验）。
//! - Dcpu=user:system[/uid:u:s]*（master :7279-7294＋:7336-7344）；
//!   Dpst=6 int 逗号续值＋可选 subsystem 尾串（master :7297-7314）。
//! - Empty=subsystem 空态哨兵（P61 V1：BatteryStatsService.java:151/:267-283，
//!   android-13.0.0_r1，HAL 缺/实体空/查询异常/结果空四返回路径）。
//! - Esm=significant motion（冻结 update.rs:1113 GO:2488 遗留事件，无值）。
//! - null/state_1：冻结 update.rs:1198/:1201（GO:2615/:2617）。
//!
//! 覆盖：Mi10 82 token 普查（P60）全 key＋AOSP 表已知未现于普查的 key
//! （Wm/Ww/fl/ca/b/ps/lp/Enl/Epr/Ewl/Eal/Epu/Esc/Eds/Gss/nrs/null/state_1/Esm）。
//! 未登记 key→UNKNOWN_TOKEN notice＋skip（不猜语义）。

/// token 类别（face 自描述；语义解码属 P62 投影批）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TokenCat {
    /// state 位（+/- 迁移；w 可带池索引值）。
    StateFlag,
    /// state2 位（+/- 迁移）。
    State2Flag,
    /// state 掩码值（=短名/数字）。
    StateValue,
    /// state2 掩码值（=短名/数字）。
    State2Value,
    /// 电池枚举（Bs/Bh/Bp 短名）。
    BatteryEnum,
    /// 整数详情（附 num:i64）。
    IntDetail,
    /// 十进制详情（Mrc/Wrc；raw 词素保真，不做 float 往返）。
    DecimalDetail,
    /// 事件（值=字符串池索引）。
    PoolEvent,
    /// 唤醒原因（值=字符串池索引）。
    WakeReason,
    /// CPU 步详情（user:system[/uid:u:s]*）。
    StepCpu,
    /// 功耗步详情（6 int 逗号续值＋subsystem 尾串）。
    StepPower,
    /// subsystem 空态哨兵（Empty）。
    SubsystemEmpty,
    /// 空事件（null）。
    NullEvent,
    /// 遗留事件（Esm，无值）。
    LegacyEvent,
    /// 低功耗状态串片段（state_1；值取整 part，冻结口径）。
    PowerStateFragment,
}

/// token 登记项。
pub struct TokenSpec {
    pub key: &'static str,
    /// AOSP 长名（主源锚点见模块头注）。
    pub name: &'static str,
    pub cat: TokenCat,
}

/// 按 key ASCII 升序（二分查找；单元测试守卫排序）。
static TABLE: &[TokenSpec] = &[
    t("BP", "plugged", TokenCat::StateFlag),
    t("Bcc", "battery_charge_mah", TokenCat::IntDetail),
    t("Bh", "battery_health", TokenCat::BatteryEnum),
    t("Bl", "battery_level", TokenCat::IntDetail),
    t("Bp", "battery_plugged", TokenCat::BatteryEnum),
    t("Bs", "battery_status", TokenCat::BatteryEnum),
    t("Bt", "battery_temperature", TokenCat::IntDetail),
    t("Bv", "battery_voltage", TokenCat::IntDetail),
    t("Chtp", "cellular_high_tx_power", TokenCat::State2Flag),
    t("Dcpu", "step_cpu", TokenCat::StepCpu),
    t("Dpst", "step_power", TokenCat::StepPower),
    t("Eaa", "pkgactive", TokenCat::PoolEvent),
    t("Eac", "active", TokenCat::PoolEvent),
    t("Eai", "pkginactive", TokenCat::PoolEvent),
    t("Eal", "alarm", TokenCat::PoolEvent),
    t("Ecn", "conn", TokenCat::PoolEvent),
    t("Eds", "display_state_changed", TokenCat::PoolEvent),
    t("Efg", "fg", TokenCat::PoolEvent),
    t("Ejb", "job", TokenCat::PoolEvent),
    t("Elw", "longwake", TokenCat::PoolEvent),
    t("Empty", "subsystem_empty", TokenCat::SubsystemEmpty),
    t("Enl", "null", TokenCat::PoolEvent),
    t("Epi", "pkginst", TokenCat::PoolEvent),
    t("Epr", "proc", TokenCat::PoolEvent),
    t("Epu", "pkgunin", TokenCat::PoolEvent),
    t("Esc", "state", TokenCat::PoolEvent),
    t("Esm", "significant_motion", TokenCat::LegacyEvent),
    t("Est", "stats", TokenCat::PoolEvent),
    t("Esw", "screenwake", TokenCat::PoolEvent),
    t("Esy", "sync", TokenCat::PoolEvent),
    t("Etp", "top", TokenCat::PoolEvent),
    t("Etw", "tmpwhitelist", TokenCat::PoolEvent),
    t("Euf", "userfg", TokenCat::PoolEvent),
    t("Eur", "user", TokenCat::PoolEvent),
    t("Ewa", "wakeupap", TokenCat::PoolEvent),
    t("Ewl", "wake_lock_in", TokenCat::PoolEvent),
    t("Gss", "gps_signal_quality", TokenCat::State2Value),
    t("Mrc", "modem_rail_charge_mah", TokenCat::DecimalDetail),
    t("Pcl", "phone_in_call", TokenCat::State2Flag),
    t("Pcn", "data_connection", TokenCat::StateValue),
    t("Pr", "mobile_radio", TokenCat::StateFlag),
    t("Psc", "phone_scanning", TokenCat::StateFlag),
    t("Pss", "phone_signal_strength", TokenCat::StateValue),
    t("Pst", "phone_state", TokenCat::StateValue),
    t("S", "screen", TokenCat::StateFlag),
    t("Sb", "brightness", TokenCat::StateValue),
    t("Sd", "screen_doze", TokenCat::StateFlag),
    t("Ud", "usb_data", TokenCat::State2Flag),
    t("W", "wifi", TokenCat::State2Flag),
    t("Wl", "wifi_full_lock", TokenCat::StateFlag),
    t("Wm", "wifi_multicast", TokenCat::StateFlag),
    t("Wr", "wifi_radio", TokenCat::StateFlag),
    t("Wrc", "wifi_rail_charge_mah", TokenCat::DecimalDetail),
    t("Ws", "wifi_scan", TokenCat::StateFlag),
    t("Wsp", "wifi_suppl", TokenCat::State2Value),
    t("Wss", "wifi_signal_strength", TokenCat::State2Value),
    t("Ww", "wifi_running", TokenCat::State2Flag),
    t("a", "audio", TokenCat::StateFlag),
    t("b", "bluetooth", TokenCat::State2Flag),
    t("bles", "ble_scan", TokenCat::State2Flag),
    t("ca", "camera", TokenCat::State2Flag),
    t("ch", "charging", TokenCat::State2Flag),
    t("di", "device_idle", TokenCat::State2Value),
    t("fl", "flashlight", TokenCat::State2Flag),
    t("g", "gps", TokenCat::StateFlag),
    t("lp", "low_power_mode", TokenCat::State2Flag),
    t("nrs", "nr_state", TokenCat::State2Value),
    t("null", "null_event", TokenCat::NullEvent),
    t("ps", "power_save", TokenCat::State2Flag),
    t("r", "running", TokenCat::StateFlag),
    t("s", "sensor", TokenCat::StateFlag),
    t("state_1", "power_state", TokenCat::PowerStateFragment),
    t("v", "video", TokenCat::State2Flag),
    t("w", "wake_lock", TokenCat::StateFlag),
    t("wr", "wake_reason", TokenCat::WakeReason),
];

const fn t(key: &'static str, name: &'static str, cat: TokenCat) -> TokenSpec {
    TokenSpec { key, name, cat }
}

/// 查表（未登记→None；调用方 notice＋skip）。
pub fn lookup(key: &str) -> Option<&'static TokenSpec> {
    TABLE
        .binary_search_by_key(&key, |s| s.key)
        .ok()
        .map(|i| &TABLE[i])
}

/// P2-1：v36 token 注册表统一判定（SSOT）。解析投影与「未识别 token」警告校验
/// 共用本函数，消除两套 match 表（原则1）。
pub fn is_known_token(key: &str) -> bool {
    lookup(key).is_some()
}

/// P2-1：判断一条 history 解析错误是否**纯**为「unknown key X」且 X 全部已在
/// v36 注册表登记（冻结 GO 解析器无语义分支但投影面已识别的 token，如 Sd/Ud/
/// Mrc/Wrc 等）。此类警告应豁免；真正未登记 token 或其他错误仍保留告警。
/// 错误串格式＝analyze.rs error_buffer：`** Error in {line} with {part} : unknown key {key}`。
pub fn is_known_token_only_error(err: &str) -> bool {
    let mut any = false;
    for seg in err.split("** Error in ").skip(1) {
        let Some(tail) = seg.rsplit("unknown key ").next() else {
            return false;
        };
        let key = tail.trim();
        if key.is_empty() || !is_known_token(key) {
            return false;
        }
        any = true;
    }
    any
}

/// 登记 key 数（测试/探针用）。
pub fn registered_count() -> usize {
    TABLE.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_unique() {
        for w in TABLE.windows(2) {
            assert!(
                w[0].key < w[1].key,
                "table not sorted: {} vs {}",
                w[0].key,
                w[1].key
            );
        }
    }

    /// P60 Mi10 82 token 普查的全部 distinct key 必须登记（含 Empty）。
    #[test]
    fn covers_p60_census_keys() {
        let census = [
            "wr", "r", "w", "Bv", "Bcc", "Est", "Pr", "Ewa", "Etw", "Ejb", "Ecn", "Ws", "Eaa",
            "Eai", "Chtp", "Bl", "Dcpu", "Dpst", "Empty", "Pcn", "di", "Sd", "Pss", "Bt", "Sb",
            "a", "Efg", "bles", "S", "Esw", "Etp", "Pst", "Wsp", "g", "Wr", "Eac", "Esy", "W",
            "Psc", "Bs", "Bh", "Bp", "Mrc", "Wrc", "s", "Wss", "Elw", "Pcl", "Epi", "Eur", "Euf",
            "v", "BP", "ch", "Ud", "Wl",
        ];
        for key in census {
            assert!(lookup(key).is_some(), "census key unregistered: {key}");
        }
    }

    #[test]
    fn six_new_tokens_have_aosp_names() {
        assert_eq!(lookup("Sd").unwrap().name, "screen_doze");
        assert_eq!(lookup("Chtp").unwrap().name, "cellular_high_tx_power");
        assert_eq!(lookup("Ud").unwrap().name, "usb_data");
        assert_eq!(lookup("Mrc").unwrap().name, "modem_rail_charge_mah");
        assert_eq!(lookup("Wrc").unwrap().name, "wifi_rail_charge_mah");
        assert_eq!(lookup("Empty").unwrap().name, "subsystem_empty");
        assert_eq!(lookup("Mrc").unwrap().cat, TokenCat::DecimalDetail);
        assert_eq!(lookup("Wrc").unwrap().cat, TokenCat::DecimalDetail);
    }

    #[test]
    fn unknown_key_is_none() {
        assert!(lookup("Ev99").is_none());
        assert!(lookup("ZZZ").is_none());
        assert!(lookup("").is_none());
    }

    /// P2-1 反例：冻结 GO 解析器报 unknown key、但 v36 注册表已登记的 token
    /// 逐个判定为已知，且其纯 unknown-key 警告可豁免。
    #[test]
    fn frozen_parser_unknown_keys_are_v36_known() {
        for key in [
            "Chtp", "Eds", "Empty", "Esc", "Gss", "Mrc", "Sd", "Ud", "Wrc", "nrs",
        ] {
            assert!(is_known_token(key), "{key} 应为 v36 已知 token");
            let err = format!("** Error in h line with {key}=1 : unknown key {key}");
            assert!(is_known_token_only_error(&err), "{key} 警告应豁免");
        }
        // 多段纯已知 token 错误 likewise 豁免。
        let multi = "** Error in h1 with Sd=1 : unknown key Sd\n** Error in h2 with Mrc=0.5 : unknown key Mrc";
        assert!(is_known_token_only_error(multi));
    }

    /// P2-1 正例：真正未登记 token 仍告警（防全豁免装死）；混合/其他错误不豁免。
    #[test]
    fn truly_unknown_token_warning_kept() {
        assert!(!is_known_token("Zzz9"));
        assert!(!is_known_token(""));
        let err = "** Error in h line with Zzz9=1 : unknown key Zzz9";
        assert!(!is_known_token_only_error(err));
        let mixed = "** Error in h1 with Sd=1 : unknown key Sd\n** Error in h2 with Zzz9=1 : unknown key Zzz9";
        assert!(!is_known_token_only_error(mixed));
        let other = "** Error in h line with Bs=x : unknown status = \"x\"";
        assert!(!is_known_token_only_error(other));
        assert!(!is_known_token_only_error("unknown format: garbage"));
        assert!(!is_known_token_only_error(""));
    }
}
