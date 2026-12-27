//! 由 tools/oracle/generate-layout-registry.py 生成 —— 禁止手改。
//! 事实源：bhistorian/contracts/source-registry.yaml `layouts:` 段（layout-registry/v1）。
//! layouts-section-sha256: 220657f41af34780cffad4513008fe9bf88cd5687fed51956e5176be1ccda708
//! 防漂移：tools/oracle/test_layout_registry.py 重生成逐字节比对。

use std::collections::BTreeSet;

/// bt 定长布局窗口（列数＋列序）。
#[derive(Debug)]
pub struct BtLayout {
    pub expected_columns: usize,
    pub columns: &'static [&'static str],
}

static BT_COLUMNS_0: &[&str] = &[
    "start_count",
    "battery_realtime_msec",
    "battery_uptime_msec",
    "total_realtime_msec",
    "total_uptime_msec",
    "start_clock_time_msec",
    "screen_off_realtime_msec",
    "screen_off_uptime_msec",
];
static BT_COLUMNS_1: &[&str] = &[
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
static BT_COLUMNS_2: &[&str] = &[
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
static BT_COLUMNS_3: &[&str] = &[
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

static BT_WINDOWS: &[(i64, i64, BtLayout)] = &[
    (
        11,
        17,
        BtLayout {
            expected_columns: 8,
            columns: BT_COLUMNS_0,
        },
    ),
    (
        18,
        19,
        BtLayout {
            expected_columns: 9,
            columns: BT_COLUMNS_1,
        },
    ),
    (
        20,
        26,
        BtLayout {
            expected_columns: 11,
            columns: BT_COLUMNS_2,
        },
    ),
    (
        27,
        36,
        BtLayout {
            expected_columns: 12,
            columns: BT_COLUMNS_3,
        },
    ),
];

/// bt 版本→登记布局；未登记版本（含 None/<11/>36）返回 None（restricted 域）。
pub fn bt_layout(report_version: Option<i64>) -> Option<&'static BtLayout> {
    let v = report_version?;
    for (lo, hi, layout) in BT_WINDOWS {
        if (*lo..=*hi).contains(&v) {
            return Some(layout);
        }
    }
    None
}

static ST_FIELDS_0: &[&str] = &[
    "foreground_time_msec",
    "active_time_msec",
    "cached_time_msec",
];
static ST_FIELDS_1: &[&str] = &[
    "top_time_msec",
    "foreground_service_time_msec",
    "top_sleeping_time_msec",
    "foreground_time_msec",
    "background_time_msec",
    "cached_time_msec",
];
static ST_FIELDS_2: &[&str] = &[
    "top_time_msec",
    "foreground_service_time_msec",
    "foreground_time_msec",
    "background_time_msec",
    "top_sleeping_time_msec",
    "heavy_weight_time_msec",
    "cached_time_msec",
];

static ST_WINDOWS: &[(i64, i64, &[&str])] = &[
    (11, 16, ST_FIELDS_0),
    (17, 28, ST_FIELDS_1),
    (29, 36, ST_FIELDS_2),
];

/// st 版本→登记字段列序；未登记版本返回 None（restricted 域）。
pub fn st_layout_gen(report_version: Option<i64>) -> Option<&'static [&'static str]> {
    let v = report_version?;
    for (lo, hi, fields) in ST_WINDOWS {
        if (*lo..=*hi).contains(&v) {
            return Some(fields);
        }
    }
    None
}

/// wl 布局窗口（期望列数＋值字段列位＋必需标记列位）。
#[derive(Debug)]
pub struct WlLayout {
    pub expected_columns: usize,
    pub fields: &'static [(usize, &'static str)],
    pub markers: &'static [(usize, &'static str)],
}

static WL_FIELDS_0: &[(usize, &str)] = &[
    (0, "name"),
    (1, "full_time_msec"),
    (3, "full_count"),
    (4, "partial_time_msec"),
    (6, "partial_count"),
    (7, "window_time_msec"),
    (9, "window_count"),
];
static WL_MARKERS_0: &[(usize, &str)] = &[(2, "f"), (5, "p"), (8, "w")];
static WL_LAYOUT_0: WlLayout = WlLayout {
    expected_columns: 10,
    fields: WL_FIELDS_0,
    markers: WL_MARKERS_0,
};
static WL_FIELDS_1: &[(usize, &str)] = &[
    (0, "name"),
    (1, "full_time_msec"),
    (3, "full_count"),
    (4, "full_current_duration_msec"),
    (5, "full_max_duration_msec"),
    (6, "partial_time_msec"),
    (8, "partial_count"),
    (9, "partial_current_duration_msec"),
    (10, "partial_max_duration_msec"),
    (11, "window_time_msec"),
    (13, "window_count"),
    (14, "window_current_duration_msec"),
    (15, "window_max_duration_msec"),
];
static WL_MARKERS_1: &[(usize, &str)] = &[(2, "f"), (7, "p"), (12, "w")];
static WL_LAYOUT_1: WlLayout = WlLayout {
    expected_columns: 16,
    fields: WL_FIELDS_1,
    markers: WL_MARKERS_1,
};
static WL_FIELDS_2: &[(usize, &str)] = &[
    (0, "name"),
    (1, "full_time_msec"),
    (3, "full_count"),
    (4, "full_current_duration_msec"),
    (5, "full_max_duration_msec"),
    (6, "full_total_duration_msec"),
    (7, "partial_time_msec"),
    (9, "partial_count"),
    (10, "partial_current_duration_msec"),
    (11, "partial_max_duration_msec"),
    (12, "partial_total_duration_msec"),
    (13, "window_time_msec"),
    (15, "window_count"),
    (16, "window_current_duration_msec"),
    (17, "window_max_duration_msec"),
    (18, "window_total_duration_msec"),
];
static WL_MARKERS_2: &[(usize, &str)] = &[(2, "f"), (8, "p"), (14, "w")];
static WL_LAYOUT_2: WlLayout = WlLayout {
    expected_columns: 19,
    fields: WL_FIELDS_2,
    markers: WL_MARKERS_2,
};
static WL_FIELDS_3: &[(usize, &str)] = &[
    (0, "name"),
    (1, "full_time_msec"),
    (3, "full_count"),
    (4, "full_current_duration_msec"),
    (5, "full_max_duration_msec"),
    (6, "full_total_duration_msec"),
    (7, "partial_time_msec"),
    (9, "partial_count"),
    (10, "partial_current_duration_msec"),
    (11, "partial_max_duration_msec"),
    (12, "partial_total_duration_msec"),
    (13, "background_partial_time_msec"),
    (15, "background_partial_count"),
    (16, "background_partial_current_duration_msec"),
    (17, "background_partial_max_duration_msec"),
    (18, "background_partial_total_duration_msec"),
    (19, "window_time_msec"),
    (21, "window_count"),
    (22, "window_current_duration_msec"),
    (23, "window_max_duration_msec"),
    (24, "window_total_duration_msec"),
];
static WL_MARKERS_3: &[(usize, &str)] = &[(2, "f"), (8, "p"), (14, "bp"), (20, "w")];
static WL_LAYOUT_3: WlLayout = WlLayout {
    expected_columns: 25,
    fields: WL_FIELDS_3,
    markers: WL_MARKERS_3,
};

static WL_WINDOWS: &[(i64, i64, &WlLayout)] = &[
    (11, 18, &WL_LAYOUT_0),
    (19, 20, &WL_LAYOUT_1),
    (21, 22, &WL_LAYOUT_2),
    (23, 36, &WL_LAYOUT_3),
];

/// wl 版本→登记布局；未登记版本返回 None（restricted 域）。
pub fn wl_layout_gen(report_version: Option<i64>) -> Option<&'static WlLayout> {
    let v = report_version?;
    for (lo, hi, layout) in WL_WINDOWS {
        if (*lo..=*hi).contains(&v) {
            return Some(layout);
        }
    }
    None
}

static WL_VALUE_FIELDS_0: &[&str] = &[
    "full_time_msec",
    "full_count",
    "partial_time_msec",
    "partial_count",
    "window_time_msec",
    "window_count",
];
static WL_VALUE_FIELDS_1: &[&str] = &[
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
static WL_VALUE_FIELDS_2: &[&str] = &[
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
static WL_VALUE_FIELDS_3: &[&str] = &[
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

static WL_REGISTER_WINDOWS: &[(i64, i64, &[&str])] = &[
    (11, 18, WL_VALUE_FIELDS_0),
    (19, 20, WL_VALUE_FIELDS_1),
    (21, 22, WL_VALUE_FIELDS_2),
    (23, 36, WL_VALUE_FIELDS_3),
];

/// wl 投影版本登记字段集（窗口值列派生）。未登记版本回退首窗口字段集
/// （与旧 match 的 Sum 集全域等价；wl 投影本身仅 11..21 门内运行）。
pub fn wl_registered_fields_gen(report_version: i64) -> BTreeSet<&'static str> {
    for (lo, hi, fields) in WL_REGISTER_WINDOWS {
        if (*lo..=*hi).contains(&report_version) {
            return fields.iter().copied().collect();
        }
    }
    WL_REGISTER_WINDOWS[0].2.iter().copied().collect()
}

/// gble 列序形态：Fixed4= idle,rx,tx_0,power（v11..16）；
/// PrefixTx= idle,rx,power,tx…（v17..21，tx_i=列位 tx_index_base+i）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GbleOrder {
    Fixed4,
    PrefixTx,
}

/// gble 布局窗口。
#[derive(Debug)]
pub struct GbleLayout {
    pub order: GbleOrder,
    pub columns: &'static [&'static str],
    pub min_columns: usize,
    pub tx_index_base: usize,
}

static GBLE_LAYOUT_0: GbleLayout = GbleLayout {
    order: GbleOrder::Fixed4,
    columns: &[
        "idle_time_msec",
        "rx_time_msec",
        "tx_0_time_msec",
        "power_mah",
    ],
    min_columns: 4,
    tx_index_base: 0,
};
static GBLE_LAYOUT_1: GbleLayout = GbleLayout {
    order: GbleOrder::PrefixTx,
    columns: &["idle_time_msec", "rx_time_msec", "power_mah"],
    min_columns: 4,
    tx_index_base: 3,
};

static GBLE_WINDOWS: &[(i64, i64, &GbleLayout)] =
    &[(11, 16, &GBLE_LAYOUT_0), (17, 21, &GBLE_LAYOUT_1)];

/// gble 版本→登记布局；未登记版本返回 None（restricted 域）。
pub fn gble_layout(report_version: Option<i64>) -> Option<&'static GbleLayout> {
    let v = report_version?;
    for (lo, hi, layout) in GBLE_WINDOWS {
        if (*lo..=*hi).contains(&v) {
            return Some(layout);
        }
    }
    None
}

/// 控制器布局（ble/mcd/wfcd/gmcd/gwfcd 五类共用，layouts 登记形状一致）。
/// 共享 raw 查表范围取五类登记并集（C0=11..33、C1=34..36）；gwfcd 登记自 17
/// （record_layouts.gwfcd），v11..16 raw 经 C0 解析但未登记支持、不投影。
#[derive(Debug)]
pub struct ControllerLayout {
    pub kind: &'static str,
    pub fixed: &'static [&'static str],
    pub min_columns: usize,
    pub tx_index_base: usize,
}

static CTL_C0: ControllerLayout = ControllerLayout {
    kind: "C0",
    fixed: &["idle_time_msec", "rx_time_msec", "power_mah"],
    min_columns: 4,
    tx_index_base: 3,
};
static CTL_C1: ControllerLayout = ControllerLayout {
    kind: "C1",
    fixed: &[
        "idle_time_msec",
        "rx_time_msec",
        "power_mah",
        "monitored_rail_charge_consumed_mah",
    ],
    min_columns: 5,
    tx_index_base: 4,
};

static CTL_WINDOWS: &[(i64, i64, &ControllerLayout)] = &[(11, 33, &CTL_C0), (34, 36, &CTL_C1)];

/// 控制器版本→布局。未登记版本（含 None/<11/>36）显式回退 C0
/// （layouts unregistered_fallback 登记；兼容现状，不登记支持、不投影、
/// 不发 RestrictedVersion）——与旧 matches!(prescanned_vers, Some(34..=36)) 全域等价。
pub fn controller_layout(report_version: Option<i64>) -> &'static ControllerLayout {
    if let Some(v) = report_version {
        for (lo, hi, layout) in CTL_WINDOWS {
            if (*lo..=*hi).contains(&v) {
                return layout;
            }
        }
    }
    &CTL_C0
}
