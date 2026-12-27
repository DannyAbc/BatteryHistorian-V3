//! 由 tools/oracle/generate-capability-detail.py 生成 —— 禁止手改。
//! 事实源：source-registry.yaml layouts 段（P25）＋ record_layouts.dc（既有登记）；
//! dc evidence 为 fields/record_layouts 锚点冻结转录（见生成器 DC_EVIDENCE）。
//! capability-detail-meta-sha256: 0706881c940fc310afbbcad6647e18f7e9a0f624d312f6023761e2d5ee2d5445
//! 防漂移：tools/oracle/test_capability_detail.py 重生成逐字节比对。

/// 布局证据元数据（ADR-D7 决定二）：AOSP 锚点或显式 unverified。
#[derive(Debug, Clone)]
pub enum LayoutEvidence {
    Verified {
        tag: &'static str,
        commit: &'static str,
        anchor: &'static str,
    },
    Unverified,
}

/// 布局窗口元数据（能力声明用；fields 为值列名，含 name、不含标记列）。
pub struct LayoutWindowMeta {
    pub lo: i64,
    pub hi: i64,
    pub fields: &'static [&'static str],
    pub evidence: LayoutEvidence,
}

/// 域内（11..36）无登记窗口时的声明口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InDomainGap {
    /// raw 按窗口跳过 → 逐字段 unsupported（gble 22+）。
    PerFieldUnsupported,
    /// raw 冻结 proto 列位 compat 解析、布局窗口未确认 → 类别级 partial（dc 22..26）。
    PartialCompat,
}

/// 布局相关类别元数据（all_fields=窗口字段并集；tx 尾以 tx_0_time_msec 代表）。
pub struct LayoutCategoryMeta {
    pub category: &'static str,
    pub windows: &'static [LayoutWindowMeta],
    pub all_fields: &'static [&'static str],
    pub in_domain_gap: InDomainGap,
}

static CD_BT_FIELDS_0: &[&str] = &[
    "start_count",
    "battery_realtime_msec",
    "battery_uptime_msec",
    "total_realtime_msec",
    "total_uptime_msec",
    "start_clock_time_msec",
    "screen_off_realtime_msec",
    "screen_off_uptime_msec",
];
static CD_BT_FIELDS_1: &[&str] = &[
    "start_count",
    "battery_realtime_msec",
    "battery_uptime_msec",
    "total_realtime_msec",
    "total_uptime_msec",
    "start_clock_time_msec",
    "screen_off_realtime_msec",
    "screen_off_uptime_msec",
    "estimated_battery_capacity_mah",
];
static CD_BT_FIELDS_2: &[&str] = &[
    "start_count",
    "battery_realtime_msec",
    "battery_uptime_msec",
    "total_realtime_msec",
    "total_uptime_msec",
    "start_clock_time_msec",
    "screen_off_realtime_msec",
    "screen_off_uptime_msec",
    "estimated_battery_capacity_mah",
    "min_learned_battery_capacity_uah",
    "max_learned_battery_capacity_uah",
];
static CD_BT_FIELDS_3: &[&str] = &[
    "start_count",
    "battery_realtime_msec",
    "battery_uptime_msec",
    "total_realtime_msec",
    "total_uptime_msec",
    "start_clock_time_msec",
    "screen_off_realtime_msec",
    "screen_off_uptime_msec",
    "estimated_battery_capacity_mah",
    "min_learned_battery_capacity_uah",
    "max_learned_battery_capacity_uah",
    "screen_doze_time_msec",
];
static CD_BT_ALL: &[&str] = &[
    "start_count",
    "battery_realtime_msec",
    "battery_uptime_msec",
    "total_realtime_msec",
    "total_uptime_msec",
    "start_clock_time_msec",
    "screen_off_realtime_msec",
    "screen_off_uptime_msec",
    "estimated_battery_capacity_mah",
    "min_learned_battery_capacity_uah",
    "max_learned_battery_capacity_uah",
    "screen_doze_time_msec",
];
static CD_BT_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 17, fields: CD_BT_FIELDS_0, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpCheckinLocked() → dumpLine(BATTERY_DATA) 前 8 参（行 2937-2943，列位 0..7 与 v20 基线同位）；列数演进：头部 vers<=15=8 列 AOSP 写出点实证（6.0.1_r81=15 已取证），第 9 列 estimatedBatteryCapacity 自 vers 18 引入（android-7.0.0_r1 @ 241cee55acd17d20246a02ba51ff9bedffb59554 行 2841-2847）" } },
    LayoutWindowMeta { lo: 18, hi: 19, fields: CD_BT_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "android-7.0.0_r1", commit: "241cee55acd17d20246a02ba51ff9bedffb59554", anchor: "dumpCheckinLocked() → dumpLine(BATTERY_DATA) 第 9 参 getEstimatedBatteryCapacity() 首次出现（行 2841-2847，fields estimatedBatteryCapacityMah introduced_in_evidence）" } },
    LayoutWindowMeta { lo: 20, hi: 26, fields: CD_BT_FIELDS_2, evidence: LayoutEvidence::Verified { tag: "android-8.0.0_r1", commit: "2ed758b8c75ee2c502e225b807c5dbe07ef6f5d4", anchor: "dumpCheckinLocked() → dumpLine(BATTERY_DATA) getMinLearnedBatteryCapacity()/getMaxLearnedBatteryCapacity()（行 3088-3095，fields min/maxLearnedBatteryCapacityUah）；最早稳定版证据 vers 23；vers 20..21 列位源自 BH SystemBattery 注释（>=20 为 11 列），2026-11-04 已由 synthetic vers=21 + frozen pb 复核" } },
    LayoutWindowMeta { lo: 27, hi: 36, fields: CD_BT_FIELDS_3, evidence: LayoutEvidence::Verified { tag: "master", commit: "1cdfff555f4a21f71ccc978290e2e212e2f8b168", anchor: "dumpCheckinLocked() → dumpLine(BATTERY_DATA) 第 12 参 screenDozeTime/1000；当前文件行 4483/4519；:3208-3216（12 参写出，已回读核实）；头部 vers 27（android-8.1.0_r1）=12 列；tag commit hash 未联网复核，不写" } },
];
static CD_ST_FIELDS_0: &[&str] = &[
    "foreground_time_msec",
    "active_time_msec",
    "cached_time_msec",
];
static CD_ST_FIELDS_1: &[&str] = &[
    "top_time_msec",
    "foreground_service_time_msec",
    "top_sleeping_time_msec",
    "foreground_time_msec",
    "background_time_msec",
    "cached_time_msec",
];
static CD_ST_FIELDS_2: &[&str] = &[
    "top_time_msec",
    "foreground_service_time_msec",
    "foreground_time_msec",
    "background_time_msec",
    "top_sleeping_time_msec",
    "heavy_weight_time_msec",
    "cached_time_msec",
];
static CD_ST_ALL: &[&str] = &[
    "foreground_time_msec",
    "active_time_msec",
    "cached_time_msec",
    "top_time_msec",
    "foreground_service_time_msec",
    "top_sleeping_time_msec",
    "background_time_msec",
    "heavy_weight_time_msec",
];
static CD_ST_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 16, fields: CD_ST_FIELDS_0, evidence: LayoutEvidence::Unverified },
    LayoutWindowMeta { lo: 17, hi: 28, fields: CD_ST_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpCheckinLocked() → STATE_TIME_DATA 写出 stateTimes[NUM_PROCESS_STATE]；v28 对应源码 :654-683 确认同一六状态枚举序" } },
    LayoutWindowMeta { lo: 29, hi: 36, fields: CD_ST_FIELDS_2, evidence: LayoutEvidence::Verified { tag: "android-10.0.0_r1", commit: "a8943cbae969a75f4aaf3e6f6830475a6a71e84a", anchor: "v29 对应源码 :657-693 定义 TOP/FG_SERVICE/FOREGROUND/BACKGROUND/TOP_SLEEPING/HEAVY_WEIGHT/CACHED；v35 :889-925 保持七状态，:4756-4764 按枚举序写出" } },
];
static CD_WL_FIELDS_0: &[&str] = &[
    "name",
    "full_time_msec",
    "full_count",
    "partial_time_msec",
    "partial_count",
    "window_time_msec",
    "window_count",
];
static CD_WL_FIELDS_1: &[&str] = &[
    "name",
    "full_time_msec",
    "full_count",
    "full_current_duration_msec",
    "full_max_duration_msec",
    "partial_time_msec",
    "partial_count",
    "partial_current_duration_msec",
    "partial_max_duration_msec",
    "window_time_msec",
    "window_count",
    "window_current_duration_msec",
    "window_max_duration_msec",
];
static CD_WL_FIELDS_2: &[&str] = &[
    "name",
    "full_time_msec",
    "full_count",
    "full_current_duration_msec",
    "full_max_duration_msec",
    "full_total_duration_msec",
    "partial_time_msec",
    "partial_count",
    "partial_current_duration_msec",
    "partial_max_duration_msec",
    "partial_total_duration_msec",
    "window_time_msec",
    "window_count",
    "window_current_duration_msec",
    "window_max_duration_msec",
    "window_total_duration_msec",
];
static CD_WL_FIELDS_3: &[&str] = &[
    "name",
    "full_time_msec",
    "full_count",
    "full_current_duration_msec",
    "full_max_duration_msec",
    "full_total_duration_msec",
    "partial_time_msec",
    "partial_count",
    "partial_current_duration_msec",
    "partial_max_duration_msec",
    "partial_total_duration_msec",
    "background_partial_time_msec",
    "background_partial_count",
    "background_partial_current_duration_msec",
    "background_partial_max_duration_msec",
    "background_partial_total_duration_msec",
    "window_time_msec",
    "window_count",
    "window_current_duration_msec",
    "window_max_duration_msec",
    "window_total_duration_msec",
];
static CD_WL_ALL: &[&str] = &[
    "name",
    "full_time_msec",
    "full_count",
    "partial_time_msec",
    "partial_count",
    "window_time_msec",
    "window_count",
    "full_current_duration_msec",
    "full_max_duration_msec",
    "partial_current_duration_msec",
    "partial_max_duration_msec",
    "window_current_duration_msec",
    "window_max_duration_msec",
    "full_total_duration_msec",
    "partial_total_duration_msec",
    "window_total_duration_msec",
    "background_partial_time_msec",
    "background_partial_count",
    "background_partial_current_duration_msec",
    "background_partial_max_duration_msec",
    "background_partial_total_duration_msec",
];
static CD_WL_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 18, fields: CD_WL_FIELDS_0, evidence: LayoutEvidence::Unverified },
    LayoutWindowMeta { lo: 19, hi: 20, fields: CD_WL_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpCheckinLocked() → WAKELOCK_DATA f/p/w 三组写出（行 3258-3279）；组内 time/count/current/max = printWakeLockCheckin（行 2677-2699）；current/max 自 v19 引入（proto 注释 as of v19；v19 写出点未取证，已知限制）" } },
    LayoutWindowMeta { lo: 21, hi: 22, fields: CD_WL_FIELDS_2, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "v21 起 printWakeLockCheckin 增加 getTotalDurationMsLocked；v22 对应源码 :227-233 与 :3496-3514 确认仍为 f/p/w 19 列" } },
    LayoutWindowMeta { lo: 23, hi: 36, fields: CD_WL_FIELDS_3, evidence: LayoutEvidence::Verified { tag: "android-12.0.0_r1", commit: "706703d665e86c1f26ca79883be6966db9b316b1", anchor: "v23 对应源码 :3500-3521 写出 f/p/bp/w；v35 :4617-4644 保持四组，:333-340 登记组内六列" } },
];
static CD_GBLE_FIELDS_0: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "tx_0_time_msec",
    "power_mah",
];
static CD_GBLE_FIELDS_1: &[&str] = &["idle_time_msec", "rx_time_msec", "power_mah"];
static CD_GBLE_ALL: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "tx_0_time_msec",
    "power_mah",
];
static CD_GBLE_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 16, fields: CD_GBLE_FIELDS_0, evidence: LayoutEvidence::Unverified },
    LayoutWindowMeta { lo: 17, hi: 21, fields: CD_GBLE_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpControllerActivityLine 列序 idle,rx,power(mAh),tx…（BatteryStats-v20.java 行 2784-2802，本地 / 已核实）；tx_i = 列位 3+i 全保留；列位证据 = 旧 BH parseControllerData 格式注释（checkin_parse.go:1978-2015）" } },
];
static CD_BLE_FIELDS_0: &[&str] = &["idle_time_msec", "rx_time_msec", "power_mah"];
static CD_BLE_FIELDS_1: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
];
static CD_BLE_ALL: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
    "tx_0_time_msec",
];
static CD_BLE_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 33, fields: CD_BLE_FIELDS_0, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpControllerActivityLine 列序 idle,rx,power(mAh),tx…（BatteryStats-v20.java 行 2784-2802）；列位证据 = 旧 BH parseSection ble 分支（checkin_parse.go:749-763）+ parseControllerData 格式注释（1978-2015）" } },
    LayoutWindowMeta { lo: 34, hi: 36, fields: CD_BLE_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "master", commit: "1cdfff555f4a21f71ccc978290e2e212e2f8b168", anchor: "C1 index3 rail = getMonitoredRailChargeConsumedMaMs().getCountLocked(which)/MILLISECONDS_IN_HOUR（AOSP 源码定位：BatteryStats-v34.java 常量 270／helper 3435-3458、v35 301／3829-3852、v36 312／4108-4131，本地副本已核实）；34 为断点，35/36 保序" } },
];
static CD_MCD_FIELDS_0: &[&str] = &["idle_time_msec", "rx_time_msec", "power_mah"];
static CD_MCD_FIELDS_1: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
];
static CD_MCD_ALL: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
    "tx_0_time_msec",
];
static CD_MCD_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 33, fields: CD_MCD_FIELDS_0, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpControllerActivityLine 列序 idle,rx,power(mAh),tx…（BatteryStats-v20.java 行 2784-2802）；列位证据 = 旧 BH parseSection mcd 分支 + parseControllerData 格式注释（checkin_parse.go:1978-2015）" } },
    LayoutWindowMeta { lo: 34, hi: 36, fields: CD_MCD_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "master", commit: "1cdfff555f4a21f71ccc978290e2e212e2f8b168", anchor: "C1 index3 rail（AOSP 源码定位：BatteryStats-v34.java 3435-3458、v35 3829-3852、v36 4108-4131，本地副本已核实）；34 为断点，35/36 保序" } },
];
static CD_WFCD_FIELDS_0: &[&str] = &["idle_time_msec", "rx_time_msec", "power_mah"];
static CD_WFCD_FIELDS_1: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
];
static CD_WFCD_ALL: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
    "tx_0_time_msec",
];
static CD_WFCD_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 33, fields: CD_WFCD_FIELDS_0, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpControllerActivityLine 列序 idle,rx,power(mAh),tx…（BatteryStats-v20.java 行 2784-2802）；列位证据 = 旧 BH parseSection wfcd 分支 + parseControllerData 格式注释（checkin_parse.go:1978-2015）" } },
    LayoutWindowMeta { lo: 34, hi: 36, fields: CD_WFCD_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "master", commit: "1cdfff555f4a21f71ccc978290e2e212e2f8b168", anchor: "C1 index3 rail（AOSP 源码定位：BatteryStats-v34.java 3435-3458、v35 3829-3852、v36 4108-4131，本地副本已核实）；34 为断点，35/36 保序" } },
];
static CD_GMCD_FIELDS_0: &[&str] = &["idle_time_msec", "rx_time_msec", "power_mah"];
static CD_GMCD_FIELDS_1: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
];
static CD_GMCD_ALL: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
    "tx_0_time_msec",
];
static CD_GMCD_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 33, fields: CD_GMCD_FIELDS_0, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpControllerActivityLine 列序 idle,rx,power(mAh),tx…（BatteryStats-v20.java 行 2784-2802）；系统级（uid=0）写出点 2988-2990（本地 / 已核实）；列位证据 = 旧 BH parseLine gmcd 分派（checkin_parse.go:857-864）" } },
    LayoutWindowMeta { lo: 34, hi: 36, fields: CD_GMCD_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "master", commit: "1cdfff555f4a21f71ccc978290e2e212e2f8b168", anchor: "C1 index3 rail（AOSP 源码定位：BatteryStats-v34.java 3435-3458、v35 3829-3852、v36 4108-4131）；gmcd 写出点 v34 3767-3768、v35 4266-4267、v36 4565-4566（fields gmcd monitoredRailChargeConsumedMah 已登记）" } },
];
static CD_GWFCD_FIELDS_0: &[&str] = &["idle_time_msec", "rx_time_msec", "power_mah"];
static CD_GWFCD_FIELDS_1: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
];
static CD_GWFCD_ALL: &[&str] = &[
    "idle_time_msec",
    "rx_time_msec",
    "power_mah",
    "monitored_rail_charge_consumed_mah",
    "tx_0_time_msec",
];
static CD_GWFCD_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 17, hi: 33, fields: CD_GWFCD_FIELDS_0, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "dumpControllerActivityLine 列序 idle,rx,power(mAh),tx…（BatteryStats-v20.java 行 2784-2802）；列位证据 = 旧 BH parseControllerData 格式注释（checkin_parse.go:1978-2015）；raw 无版本门，投影 17..36（record_layouts.gwfcd）" } },
    LayoutWindowMeta { lo: 34, hi: 36, fields: CD_GWFCD_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "master", commit: "1cdfff555f4a21f71ccc978290e2e212e2f8b168", anchor: "C1 index3 rail（AOSP 源码定位：BatteryStats-v34.java 3435-3458、v35 3829-3852、v36 4108-4131，本地副本已核实）；34 为断点，35/36 保序" } },
];
static CD_DC_FIELDS_0: &[&str] = &[
    "lower_bound",
    "upper_bound",
    "screen_on",
    "screen_off",
    "total_mah",
    "total_mah_screen_off",
];
static CD_DC_FIELDS_1: &[&str] = &[
    "lower_bound",
    "upper_bound",
    "screen_on",
    "screen_off",
    "total_mah",
    "total_mah_screen_off",
    "screen_doze",
    "total_mah_screen_doze",
];
static CD_DC_FIELDS_2: &[&str] = &[
    "lower_bound",
    "upper_bound",
    "screen_on",
    "screen_off",
    "total_mah",
    "total_mah_screen_off",
    "screen_doze",
    "total_mah_screen_doze",
    "total_mah_light_doze",
    "total_mah_deep_doze",
];
static CD_DC_ALL: &[&str] = &[
    "lower_bound",
    "upper_bound",
    "screen_on",
    "screen_off",
    "total_mah",
    "total_mah_screen_off",
    "screen_doze",
    "total_mah_screen_doze",
    "total_mah_light_doze",
    "total_mah_deep_doze",
];
static CD_DC_WINDOWS: &[LayoutWindowMeta] = &[
    LayoutWindowMeta { lo: 11, hi: 21, fields: CD_DC_FIELDS_0, evidence: LayoutEvidence::Verified { tag: "android-7.1.2_r36", commit: "6aea6f075fd9585e55b6f8f0a09930a7d49b3779", anchor: "BatteryStats-v20.java:3097-3101 按 lower/upper/screen_on/screen_off/total_mah/total_mah_screen_off 顺序写出；字段类型/单位由冻结 BH pb/batterystats_proto/batterystats.proto:578-594 证实（fields dc aosp_source 转录）" } },
    LayoutWindowMeta { lo: 27, hi: 31, fields: CD_DC_FIELDS_1, evidence: LayoutEvidence::Verified { tag: "master", commit: "1cdfff555f4a21f71ccc978290e2e212e2f8b168", anchor: "AOSP BatteryStats-v27.java:3363-3376 第 7/8 列（screen_doze 百分点、dischargeScreenDozeCount/1000 mAh）；当前文件行 4670-4675（fields screenDoze/totalMahScreenDoze aosp_source 转录）" } },
    LayoutWindowMeta { lo: 32, hi: 36, fields: CD_DC_FIELDS_2, evidence: LayoutEvidence::Verified { tag: "master", commit: "1cdfff555f4a21f71ccc978290e2e212e2f8b168", anchor: "AOSP BatteryStats-v32.java:3740-3755 追加 dischargeLightDozeCount/1000、dischargeDeepDozeCount/1000（fields totalMahLightDoze/totalMahDeepDoze aosp_source 转录）" } },
];

/// 布局相关 10 类（bt/st/wl/gble/控制器五类/dc）：版本→窗口→字段/evidence。
pub static LAYOUT_CATEGORIES: &[LayoutCategoryMeta] = &[
    LayoutCategoryMeta {
        category: "bt",
        windows: CD_BT_WINDOWS,
        all_fields: CD_BT_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "st",
        windows: CD_ST_WINDOWS,
        all_fields: CD_ST_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "wl",
        windows: CD_WL_WINDOWS,
        all_fields: CD_WL_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "gble",
        windows: CD_GBLE_WINDOWS,
        all_fields: CD_GBLE_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "ble",
        windows: CD_BLE_WINDOWS,
        all_fields: CD_BLE_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "mcd",
        windows: CD_MCD_WINDOWS,
        all_fields: CD_MCD_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "wfcd",
        windows: CD_WFCD_WINDOWS,
        all_fields: CD_WFCD_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "gmcd",
        windows: CD_GMCD_WINDOWS,
        all_fields: CD_GMCD_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "gwfcd",
        windows: CD_GWFCD_WINDOWS,
        all_fields: CD_GWFCD_ALL,
        in_domain_gap: InDomainGap::PerFieldUnsupported,
    },
    LayoutCategoryMeta {
        category: "dc",
        windows: CD_DC_WINDOWS,
        all_fields: CD_DC_ALL,
        in_domain_gap: InDomainGap::PartialCompat,
    },
];

/// 固定布局类别（语法稳定、版本无关；冻结 BH 语义，无 AOSP 布局锚点）。
pub static FIXED_CATEGORIES: &[&str] = &[
    "uid", "vers", "pws", "fg", "vib", "fla", "cam", "vid", "aud", "sgt", "sgc", "wsgt", "wsgc",
    "bst", "bsc", "dct", "dcc", "wst", "wsc", "wsst", "wssc", "csd", "dsd", "kwl", "wr", "wua",
    "sy", "jb", "nt", "gn", "ua",
];
