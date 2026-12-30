//! bh_app_stats — 官方 `js/app_stats.js` 与 `templates/tablesidebar.html` 的 App Stats 投影。
//! 仅由 `BhCheckinModel` 计算，输出共享 DTO `BhAppData` / `BhAppProfile`。

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::bh_checkin_model::{AppStateTime, BhApp, BhCheckinModel, ControllerActivity};
use crate::bh_report_model::{
    bh_js_format_duration, go_f32_js_number, BhAppData, BhAppEntry, BhAppProfile, BhRow, BhSection,
    BhSectionKind, BhSidebarItem, BhSortOption, BhSubBlock, BhTable,
};

fn js_num_str(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 9e15 {
        format!("{}", v as i64)
    } else {
        format!("{}", v)
    }
}

fn fnum(v: f32) -> f64 {
    go_f32_js_number(v)
}

fn truthy(v: f64) -> bool {
    v != 0.0 && !v.is_nan()
}

/// ECMAScript `Number.prototype.toFixed(2)`（精确二进制的十进制舍入，平局远离零）。
fn js_to_fixed2(v: f64) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let neg = v.is_sign_negative();
    let a = v.abs();
    if a >= 1e21 {
        return format!("{}{}", if neg { "-" } else { "" }, a);
    }
    let s = format!("{:.30}", a);
    let (int_part, frac_part) = s.split_once('.').unwrap_or((s.as_str(), ""));
    let keep: String = frac_part.chars().take(2).collect();
    let rest: String = frac_part.chars().skip(2).collect();
    let round_up = rest.starts_with(|c: char| c >= '5');
    let mut scaled: u128 = format!("{}{}", int_part, keep).parse().unwrap_or(0);
    if round_up {
        scaled += 1;
    }
    let mut digits = scaled.to_string();
    while digits.len() < 3 {
        digits.insert(0, '0');
    }
    let split = digits.len() - 2;
    format!(
        "{}{}.{}",
        if neg { "-" } else { "" },
        &digits[..split],
        &digits[split..]
    )
}

fn describe_bytes(bytes: f64) -> String {
    if bytes < 1024.0 / 2.0 {
        format!("{} bytes", js_to_fixed2(bytes))
    } else if bytes < (1024.0 * 1024.0) / 2.0 {
        format!("{} KB", js_to_fixed2(bytes / 1024.0))
    } else if bytes < (1024.0 * 1024.0 * 1024.0) / 2.0 {
        format!("{} MB", js_to_fixed2(bytes / (1024.0 * 1024.0)))
    } else {
        format!("{} GB", js_to_fixed2(bytes / (1024.0 * 1024.0 * 1024.0)))
    }
}

fn cmp_f32_desc(a: f32, b: f32) -> Ordering {
    b.partial_cmp(&a).unwrap_or(Ordering::Equal)
}

fn row(cells: Vec<String>) -> BhRow {
    BhRow::new(cells)
}

fn row_titled(cells: Vec<String>, titles: Vec<String>) -> BhRow {
    BhRow {
        cells,
        titles,
        ..BhRow::default()
    }
}

fn kv_table(rows: Vec<BhRow>, no_searching: bool) -> BhTable {
    let mut classes = vec![
        "no-paging".to_string(),
        "no-ordering".to_string(),
        "no-info".to_string(),
    ];
    if no_searching {
        classes.push("no-searching".to_string());
    }
    classes.push("no-header".to_string());
    BhTable {
        classes,
        rows,
        no_paging: true,
        no_ordering: true,
        no_searching,
        no_info: true,
        no_header: true,
        ..BhTable::default()
    }
}

struct Col {
    text: String,
    title: String,
    class: String,
}

impl Col {
    fn plain(s: &str) -> Self {
        Self {
            text: s.to_string(),
            title: String::new(),
            class: String::new(),
        }
    }
    fn full(text: &str, title: &str, class: &str) -> Self {
        Self {
            text: text.to_string(),
            title: title.to_string(),
            class: class.to_string(),
        }
    }
}

fn data_table(cols: Vec<Col>, rows: Vec<BhRow>) -> BhTable {
    let n = cols.len();
    BhTable {
        headers: cols.iter().map(|c| c.text.clone()).collect(),
        header_tags: vec!["td".to_string(); n],
        header_classes: cols.iter().map(|c| c.class.clone()).collect(),
        header_titles: cols.iter().map(|c| c.title.clone()).collect(),
        rows,
        ..BhTable::default()
    }
}

fn inline_section(id: &str, title: &str, tables: Vec<BhTable>) -> BhSection {
    BhSection {
        id: id.to_string(),
        title: title.to_string(),
        kind: BhSectionKind::Inline,
        tables,
        ..BhSection::default()
    }
}

fn sidebar_item(id: &str, text: &str) -> BhSidebarItem {
    BhSidebarItem {
        section_id: id.to_string(),
        text: text.to_string(),
        visible: true,
    }
}

/// controller-only `wifi`（由 `wfcd` 合成）在 JSON 中只有 idle/rx/tx；
/// 只有存在过 `wfl` 解析字段时才输出 full_lock / scan_count 等键。
fn wifi_has_wfl_fields(w: &crate::bh_checkin_model::AppWifi) -> bool {
    w.full_wifi_lock_time_msec != 0.0
        || w.scan_time_msec != 0.0
        || w.running_time_msec != 0.0
        || w.scan_count != 0.0
}

fn controller_detail_rows(
    name: &str,
    controller: Option<&ControllerActivity>,
    device_capacity: f64,
) -> Vec<BhRow> {
    let Some(c) = controller else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    let idle = c.idle_time_msec as f64;
    rows.push(row(vec![
        format!("{name} idle time"),
        if truthy(idle) {
            bh_js_format_duration(idle)
        } else {
            "0s".to_string()
        },
    ]));
    let rx = c.rx_time_msec as f64;
    let mut tx = 0.0f64;
    for t in &c.tx {
        tx += t.time_msec as f64;
    }
    rows.push(row(vec![
        format!("{name} transfer time"),
        format!(
            "{} total ({} receiving, {} transmitting)",
            bh_js_format_duration(rx + tx),
            bh_js_format_duration(rx),
            bh_js_format_duration(tx)
        ),
    ]));
    if c.power_mah != 0 {
        let val = if device_capacity > 0.0 {
            format!(
                "{}%",
                js_to_fixed2(100.0 * c.power_mah as f64 / device_capacity)
            )
        } else {
            format!("{} mAh", c.power_mah)
        };
        rows.push(row(vec![
            format!("Power used by {}", name.to_lowercase()),
            val,
        ]));
    }
    rows
}

fn build_misc_summary(model: &BhCheckinModel, app: &BhApp) -> BhTable {
    let mut rows = Vec::new();
    rows.push(row(vec!["Application".into(), app.display_name.clone()]));
    if let Some(vn) = app.version_name.as_deref().filter(|s| !s.is_empty()) {
        rows.push(row(vec!["Version Name".into(), vn.to_string()]));
    }
    rows.push(row(vec![
        "Version Code".into(),
        app.version_code.map(|v| v.to_string()).unwrap_or_default(),
    ]));
    rows.push(row(vec!["UID".into(), app.uid.to_string()]));

    let dev_pwr = model.device_power_prediction(app);
    if truthy(dev_pwr as f64) {
        rows.push(row(vec![
            "Device estimated power use".into(),
            format!("{}%", js_to_fixed2(fnum(dev_pwr))),
        ]));
    }
    if let Some(fg) = &app.foreground {
        rows.push(row(vec![
            "Foreground".into(),
            format!(
                "{} times over {}",
                js_num_str(fnum(fg.count)),
                bh_js_format_duration(fnum(fg.total_time_msec))
            ),
        ]));
    }
    if let Some(vib) = &app.vibrator {
        rows.push(row(vec![
            "Vibrator use".into(),
            format!(
                "{} times over {}",
                js_num_str(fnum(vib.count)),
                bh_js_format_duration(fnum(vib.total_time_msec))
            ),
        ]));
    }
    if let Some(cpu) = &app.cpu {
        rows.push(row(vec![
            "CPU user time".into(),
            bh_js_format_duration(fnum(cpu.user_time_ms)),
        ]));
        rows.push(row(vec![
            "CPU system time".into(),
            bh_js_format_duration(fnum(cpu.system_time_ms)),
        ]));
        rows.push(row(vec![
            "Device estimated power use due to CPU usage".into(),
            format!("{}%", js_to_fixed2(fnum(model.cpu_power_prediction(app)))),
        ]));
    }
    if let Some(apk) = &app.apk {
        rows.push(row(vec![
            "Total number of wakeup alarms".into(),
            js_num_str(fnum(apk.wakeups)),
        ]));
    }
    for (label, pair) in [
        (
            "Audio",
            app.audio.as_ref().map(|a| (a.count, a.total_time_msec)),
        ),
        (
            "Camera",
            app.camera.as_ref().map(|c| (c.count, c.total_time_msec)),
        ),
        (
            "Flashlight",
            app.flashlight
                .as_ref()
                .map(|f| (f.count, f.total_time_msec)),
        ),
        (
            "Video",
            app.video.as_ref().map(|v| (v.count, v.total_time_msec)),
        ),
    ] {
        if let Some((count, time_ms)) = pair {
            rows.push(row(vec![
                label.to_string(),
                format!(
                    "{} times for a total duration of {}",
                    js_num_str(fnum(count)),
                    bh_js_format_duration(fnum(time_ms))
                ),
            ]));
        }
    }
    kv_table(rows, true)
}

fn build_child_section(app: &BhApp) -> Option<BhSection> {
    let children = &app.child;
    if !(children.len() > 1 || (children.len() == 1 && children[0].name != app.display_name)) {
        return None;
    }
    let mut sorted: Vec<_> = children.iter().collect();
    sorted.sort_by(|a, b| {
        let la = a.name.to_lowercase();
        let lb = b.name.to_lowercase();
        la.cmp(&lb).then_with(|| a.name.cmp(&b.name))
    });
    let rows = sorted
        .iter()
        .map(|c| {
            row(vec![
                c.name.clone(),
                c.version_code.map(|v| v.to_string()).unwrap_or_default(),
                c.version_name.clone().unwrap_or_default(),
            ])
        })
        .collect();
    let table = data_table(
        vec![
            Col::plain("Package Name"),
            Col::plain("Version Code"),
            Col::plain("Version Name"),
        ],
        rows,
    );
    Some(inline_section(
        "appChildSection",
        "Contained Apps:",
        vec![table],
    ))
}

fn network_pair_str(label: &str, rx: f64, tx: f64) -> BhRow {
    row(vec![
        label.to_string(),
        format!(
            "{} total ({} received, {} transmitted)",
            describe_bytes(rx + tx),
            describe_bytes(rx),
            describe_bytes(tx)
        ),
    ])
}

fn packet_pair_str(label: &str, rx: f64, tx: f64) -> BhRow {
    row(vec![
        label.to_string(),
        format!(
            "{} total ({} received, {} transmitted)",
            js_num_str(rx + tx),
            js_num_str(rx),
            js_num_str(tx)
        ),
    ])
}

fn build_network_section(model: &BhCheckinModel, app: &BhApp, dev_cap: f64) -> Option<BhSection> {
    let has_any = app.network.is_some()
        || app.wifi.is_some()
        || app.wifi_controller.is_some()
        || app.modem_controller.is_some()
        || app.bluetooth_controller.is_some()
        || app.bluetooth_misc.is_some();
    if !has_any {
        return None;
    }
    let rv = model.report_version;
    let mut rows = Vec::new();
    if let Some(n) = &app.network {
        let m_rx = fnum(n.mobile_bytes_rx);
        let m_tx = fnum(n.mobile_bytes_tx);
        rows.push(network_pair_str("Mobile data transferred", m_rx, m_tx));
        let m_bg_rx = n.mobile_bytes_bg_rx as f64;
        let m_bg_tx = n.mobile_bytes_bg_tx as f64;
        rows.push(network_pair_str(
            "Mobile data transferred in the background",
            m_bg_rx,
            m_bg_tx,
        ));
        let w_rx = fnum(n.wifi_bytes_rx);
        let w_tx = fnum(n.wifi_bytes_tx);
        rows.push(network_pair_str("Wifi data transferred", w_rx, w_tx));
        let w_bg_rx = n.wifi_bytes_bg_rx as f64;
        let w_bg_tx = n.wifi_bytes_bg_tx as f64;
        rows.push(network_pair_str(
            "Wifi data transferred in the background",
            w_bg_rx,
            w_bg_tx,
        ));
        rows.push(packet_pair_str(
            "Mobile packets transferred",
            fnum(n.mobile_packets_rx),
            fnum(n.mobile_packets_tx),
        ));
        rows.push(packet_pair_str(
            "Mobile packets transferred in the background",
            n.mobile_packets_bg_rx as f64,
            n.mobile_packets_bg_tx as f64,
        ));
        rows.push(packet_pair_str(
            "Wifi packets transferred",
            fnum(n.wifi_packets_rx),
            fnum(n.wifi_packets_tx),
        ));
        rows.push(packet_pair_str(
            "Wifi packets transferred in the background",
            n.wifi_packets_bg_rx as f64,
            n.wifi_packets_bg_tx as f64,
        ));
        let m_at = fnum(n.mobile_active_time_msec);
        rows.push(row(vec![
            "Mobile active time".into(),
            if truthy(m_at) {
                bh_js_format_duration(m_at)
            } else {
                String::new()
            },
        ]));
        rows.push(row(vec![
            "Mobile active count".into(),
            js_num_str(fnum(n.mobile_active_count)),
        ]));
        let bt_rx = n.bt_bytes_rx as f64;
        let bt_tx = n.bt_bytes_tx as f64;
        if bt_rx != 0.0 || bt_tx != 0.0 {
            rows.push(network_pair_str("Bluetooth data transferred", bt_rx, bt_tx));
        }
        if n.mobile_wakeup_count != 0 {
            rows.push(row(vec![
                "Number of mobile radio wakeups".into(),
                n.mobile_wakeup_count.to_string(),
            ]));
        }
        if n.wifi_wakeup_count != 0 {
            rows.push(row(vec![
                "Number of wifi radio wakeups".into(),
                n.wifi_wakeup_count.to_string(),
            ]));
        }
    }
    if let Some(w) = &app.wifi {
        let wfl_present = wifi_has_wfl_fields(w);
        rows.push(row(vec![
            "Full wifi lock time".into(),
            if truthy(fnum(w.full_wifi_lock_time_msec)) {
                bh_js_format_duration(fnum(w.full_wifi_lock_time_msec))
            } else {
                String::new()
            },
        ]));
        if rv >= 12 {
            rows.push(row(vec![
                "Wifi scan count".into(),
                if wfl_present {
                    js_num_str(fnum(w.scan_count))
                } else {
                    String::new()
                },
            ]));
        }
        if rv >= 21 {
            rows.push(row(vec![
                "Wifi background scan count".into(),
                if wfl_present {
                    w.scan_count_bg.to_string()
                } else {
                    String::new()
                },
            ]));
            rows.push(row(vec![
                "Wifi scan time".into(),
                if w.scan_actual_time_msec != 0 {
                    bh_js_format_duration(w.scan_actual_time_msec as f64)
                } else {
                    String::new()
                },
            ]));
        } else {
            let val = if truthy(fnum(w.scan_time_msec)) {
                bh_js_format_duration(fnum(w.scan_time_msec))
            } else {
                String::new()
            };
            rows.push(row_titled(
                vec!["Wifi scan time".into(), val],
                vec![
                    "Scan time split among apps performing wifi scans at the same time.".into(),
                    String::new(),
                ],
            ));
        }
        if (14..17).contains(&rv) {
            let idle = fnum(w.idle_time_msec);
            let rx = fnum(w.rx_time_msec);
            let tx = fnum(w.tx_time_msec);
            rows.push(row(vec![
                "Wifi idle time".into(),
                if truthy(idle) {
                    bh_js_format_duration(idle)
                } else {
                    String::new()
                },
            ]));
            let mut tt = 0.0f64;
            if truthy(rx) {
                tt += rx;
            }
            if truthy(tx) {
                tt += tx;
            }
            rows.push(row(vec![
                "Wifi transfer time".into(),
                format!(
                    "{} total ({} receiving, {} transmitting)",
                    bh_js_format_duration(tt),
                    if truthy(rx) {
                        bh_js_format_duration(rx)
                    } else {
                        String::new()
                    },
                    if truthy(tx) {
                        bh_js_format_duration(tx)
                    } else {
                        String::new()
                    }
                ),
            ]));
        }
    }
    rows.extend(controller_detail_rows(
        "Wifi",
        app.wifi_controller.as_ref(),
        dev_cap,
    ));
    rows.extend(controller_detail_rows(
        "Modem",
        app.modem_controller.as_ref(),
        dev_cap,
    ));
    rows.extend(controller_detail_rows(
        "Bluetooth",
        app.bluetooth_controller.as_ref(),
        dev_cap,
    ));
    if let Some(bt) = &app.bluetooth_misc {
        let bt_time = if bt.ble_scan_time_msec != 0 {
            bh_js_format_duration(bt.ble_scan_time_msec as f64)
        } else {
            "0s".to_string()
        };
        rows.push(row(vec![
            "Bluetooth scanning".into(),
            format!("{} times for {} total", bt.ble_scan_count, bt_time),
        ]));
    }
    Some(inline_section(
        "appNetworkInfoSection",
        "Network Information:",
        vec![kv_table(rows, false)],
    ))
}

fn build_sync_section(app: &BhApp) -> Option<BhSection> {
    if app.sync.is_empty() {
        return None;
    }
    let mut syncs: Vec<_> = app.sync.iter().collect();
    syncs.sort_by(|a, b| {
        cmp_f32_desc(a.total_time_msec, b.total_time_msec)
            .then_with(|| cmp_f32_desc(a.count, b.count))
    });
    let rows = syncs
        .iter()
        .map(|s| {
            let t = fnum(s.total_time_msec);
            row(vec![
                s.name.clone(),
                if truthy(t) {
                    bh_js_format_duration(t)
                } else {
                    String::new()
                },
                js_num_str(fnum(s.count)),
            ])
        })
        .collect();
    let table = data_table(
        vec![
            Col::plain("Sync Name"),
            Col::full("Total Time", "", "duration"),
            Col::plain("Count"),
        ],
        rows,
    );
    Some(inline_section("appSyncSection", "Syncs:", vec![table]))
}

fn build_wakelock_section(app: &BhApp, rv: i32) -> Option<BhSection> {
    if app.wakelock.is_empty() {
        return None;
    }
    let mut wls: Vec<_> = app.wakelock.iter().collect();
    wls.sort_by(|a, b| {
        cmp_f32_desc(a.full_time_msec, b.full_time_msec)
            .then_with(|| (b.partial_total_duration_msec).cmp(&a.partial_total_duration_msec))
            .then_with(|| cmp_f32_desc(a.partial_time_msec, b.partial_time_msec))
            .then_with(|| cmp_f32_desc(a.window_time_msec, b.window_time_msec))
            .then_with(|| cmp_f32_desc(a.full_count, b.full_count))
            .then_with(|| cmp_f32_desc(a.partial_count, b.partial_count))
            .then_with(|| cmp_f32_desc(a.window_count, b.window_count))
    });
    let (pt_header, pt_title) = if rv >= 21 {
        (
            "Total Partial Time",
            "Total time held holding the partial wake lock",
        )
    } else {
        (
            "Minimum total partial Time",
            "Lower bound of the total time held holding a partial wake lock",
        )
    };
    let cols = vec![
        Col::plain("Wakelock Name"),
        Col::full(
            "Full Time",
            "Time held holding a full wake lock",
            "duration",
        ),
        Col::full("Full Count", "Number of full wake locks held", ""),
        Col::full(pt_header, pt_title, "duration"),
        Col::full("Partial Count", "Number of partial wake locks held", ""),
        Col::full(
            "Window Time",
            "Time held holding a window wake lock",
            "duration",
        ),
        Col::full("Window Count", "Number of window wake locks held", ""),
    ];
    let mut rows = Vec::new();
    for w in wls {
        let ptime = fnum(w.partial_time_msec);
        let pt_plain = if truthy(ptime) {
            bh_js_format_duration(ptime)
        } else {
            String::new()
        };
        let mut titles = Vec::new();
        let pt_cell = if rv >= 20 {
            let cur = if w.partial_current_duration_msec != 0 {
                format!(
                    "\nDuration of wakelock held when the report was taken: {}",
                    bh_js_format_duration(w.partial_current_duration_msec as f64)
                )
            } else {
                String::new()
            };
            let max_format = if w.partial_max_duration_msec != 0 {
                bh_js_format_duration(w.partial_max_duration_msec as f64)
            } else {
                String::new()
            };
            let mut pt_val = if (w.partial_max_duration_msec as f64) > ptime {
                max_format.clone()
            } else {
                pt_plain
            };
            if rv >= 21 {
                pt_val = bh_js_format_duration(w.partial_total_duration_msec as f64);
            }
            let title = format!("Longest individual wakelock duration: {max_format}{cur}");
            titles = vec![
                String::new(),
                String::new(),
                String::new(),
                title,
                String::new(),
                String::new(),
                String::new(),
            ];
            pt_val
        } else {
            pt_plain
        };
        let full_t = fnum(w.full_time_msec);
        let win_t = fnum(w.window_time_msec);
        let cells = vec![
            w.name.clone(),
            if truthy(full_t) {
                bh_js_format_duration(full_t)
            } else {
                String::new()
            },
            js_num_str(fnum(w.full_count)),
            pt_cell,
            js_num_str(fnum(w.partial_count)),
            if truthy(win_t) {
                bh_js_format_duration(win_t)
            } else {
                String::new()
            },
            js_num_str(fnum(w.window_count)),
        ];
        rows.push(if titles.is_empty() {
            row(cells)
        } else {
            row_titled(cells, titles)
        });
    }
    Some(inline_section(
        "appWakelockSection",
        "Wakelocks:",
        vec![data_table(cols, rows)],
    ))
}

fn build_wakeup_alarm_section(app: &BhApp) -> Option<BhSection> {
    if app.wakeup_alarm.is_empty() {
        return None;
    }
    let mut alarms: Vec<_> = app.wakeup_alarm.iter().collect();
    alarms.sort_by_key(|a| std::cmp::Reverse(a.count));
    let rows = alarms
        .iter()
        .map(|a| row(vec![a.name.clone(), a.count.to_string()]))
        .collect();
    let table = data_table(
        vec![
            Col::plain("Wakeup Alarm Name"),
            Col::full("Count", "Number of times the wakeup alarm fired", ""),
        ],
        rows,
    );
    Some(inline_section(
        "appWakeupAlarmSection",
        "Wakeup alarm info:",
        vec![table],
    ))
}

fn build_apk_section(app: &BhApp) -> Option<BhSection> {
    let apk = app.apk.as_ref()?;
    let mut tables = Vec::new();
    if !apk.service.is_empty() {
        let mut services: Vec<_> = apk.service.iter().collect();
        services.sort_by(|a, b| {
            cmp_f32_desc(a.start_time_msec, b.start_time_msec)
                .then_with(|| cmp_f32_desc(a.launches, b.launches))
                .then_with(|| cmp_f32_desc(a.starts, b.starts))
        });
        let rows = services
            .iter()
            .map(|s| {
                let t = fnum(s.start_time_msec);
                row(vec![
                    s.name.clone(),
                    if truthy(t) {
                        bh_js_format_duration(t)
                    } else {
                        String::new()
                    },
                    js_num_str(fnum(s.starts)),
                    js_num_str(fnum(s.launches)),
                ])
            })
            .collect();
        tables.push(data_table(
            vec![
                Col::plain("Service Name"),
                Col::full("Time spent started", "", "duration"),
                Col::full(
                    "# starts",
                    "Total number of times startService() was called",
                    "",
                ),
                Col::full(
                    "# launches",
                    "Total number of times the service was launched",
                    "",
                ),
            ],
            rows,
        ));
    }
    Some(inline_section("appApkSection", "Services:", tables))
}

fn state_time_table(states: &AppStateTime) -> BhTable {
    let mut rows = Vec::new();
    if states.top_time_msec != 0 {
        rows.push(row_titled(
            vec![
                "Time spent on top".into(),
                bh_js_format_duration(states.top_time_msec as f64),
            ],
            vec!["The app would be visible to the user".into(), String::new()],
        ));
    }
    if states.foreground_service_time_msec != 0 {
        rows.push(row(vec![
            "Time spent with a service running in the foreground".into(),
            bh_js_format_duration(states.foreground_service_time_msec as f64),
        ]));
    }
    if states.top_sleeping_time_msec != 0 {
        rows.push(row_titled(
            vec![
                "Time spent on top while the device was sleeping".into(),
                bh_js_format_duration(states.top_sleeping_time_msec as f64),
            ],
            vec![
                "Sleeping is mostly screen off, but also includes the the time when the screen is on but the device has not yet been unlocked.".into(),
                String::new(),
            ],
        ));
    }
    let fg = fnum(states.foreground_time_msec);
    if truthy(fg) {
        rows.push(row_titled(
            vec![
                "Time spent running actively in the foreground".into(),
                bh_js_format_duration(fg),
            ],
            vec![
                "This does not include time running as top, top sleeping, or with a service in the foreground".into(),
                String::new(),
            ],
        ));
    }
    if states.background_time_msec != 0 {
        rows.push(row(vec![
            "Time spent running actively in the background".into(),
            bh_js_format_duration(states.background_time_msec as f64),
        ]));
    }
    let cached = fnum(states.cached_time_msec);
    if truthy(cached) {
        rows.push(row_titled(
            vec!["Time spent cached".into(), bh_js_format_duration(cached)],
            vec!["There was some process running".into(), String::new()],
        ));
    }
    kv_table(rows, true)
}

fn build_process_section(app: &BhApp, rv: i32) -> Option<BhSection> {
    let show_states = app.state_time.is_some() && rv >= 17;
    if app.process.is_empty() && !show_states {
        return None;
    }
    let state_table = if show_states {
        app.state_time.as_ref().map(state_time_table)
    } else {
        None
    };
    let process_table = if !app.process.is_empty() {
        let mut procs: Vec<_> = app.process.iter().collect();
        procs.sort_by(|a, b| {
            cmp_f32_desc(a.user_time_msec, b.user_time_msec)
                .then_with(|| cmp_f32_desc(a.system_time_msec, b.system_time_msec))
                .then_with(|| cmp_f32_desc(a.starts, b.starts))
        });
        let rows = procs
            .iter()
            .map(|p| {
                let ut = fnum(p.user_time_msec);
                let st = fnum(p.system_time_msec);
                let ft = fnum(p.foreground_time_msec);
                row(vec![
                    p.name.clone(),
                    if truthy(ut) {
                        bh_js_format_duration(ut)
                    } else {
                        String::new()
                    },
                    if truthy(st) {
                        bh_js_format_duration(st)
                    } else {
                        String::new()
                    },
                    if truthy(ft) {
                        bh_js_format_duration(ft)
                    } else {
                        String::new()
                    },
                    js_num_str(fnum(p.starts)),
                    js_num_str(fnum(p.anrs)),
                    js_num_str(fnum(p.crashes)),
                ])
            })
            .collect();
        Some(data_table(
            vec![
                Col::plain("Process Name"),
                Col::full(
                    "User Time",
                    "Total time spent executing in user code",
                    "duration",
                ),
                Col::full(
                    "System Time",
                    "Total time spent executing in system code",
                    "duration",
                ),
                Col::full(
                    "Foreground Time",
                    "CPU time spent while the process was in the foreground",
                    "duration",
                ),
                Col::full("# Starts", "# times the process has been started", ""),
                Col::plain("# ANRs"),
                Col::plain("# Crashes"),
            ],
            rows,
        ))
    } else {
        None
    };

    let mut sec = inline_section("appProcessSection", "Process info:", Vec::new());
    match (state_table, process_table) {
        (Some(st), Some(pt)) => {
            sec.blocks = vec![
                BhSubBlock {
                    heading: String::new(),
                    table: Some(st),
                    text: String::new(),
                },
                BhSubBlock {
                    heading: "Processes:".to_string(),
                    table: Some(pt),
                    text: String::new(),
                },
            ];
        }
        (Some(st), None) => sec.tables = vec![st],
        (None, Some(pt)) => sec.tables = vec![pt],
        (None, None) => {}
    }
    Some(sec)
}

fn build_scheduled_job_section(app: &BhApp) -> Option<BhSection> {
    if app.scheduled_job.is_empty() {
        return None;
    }
    let mut jobs: Vec<_> = app.scheduled_job.iter().collect();
    jobs.sort_by(|a, b| {
        cmp_f32_desc(a.total_time_msec, b.total_time_msec)
            .then_with(|| cmp_f32_desc(a.count, b.count))
    });
    let rows = jobs
        .iter()
        .map(|j| {
            let t = fnum(j.total_time_msec);
            row(vec![
                j.name.clone(),
                if truthy(t) {
                    bh_js_format_duration(t)
                } else {
                    String::new()
                },
                js_num_str(fnum(j.count)),
            ])
        })
        .collect();
    let table = data_table(
        vec![
            Col::plain("Job Name"),
            Col::full("Total Time", "", "duration"),
            Col::plain("Count"),
        ],
        rows,
    );
    Some(inline_section(
        "appScheduledJobSection",
        "Scheduled Job:",
        vec![table],
    ))
}

fn build_sensor_section(model: &BhCheckinModel, app: &BhApp) -> Option<BhSection> {
    let mut sensors = app.sensor_views(&model.sensors);
    if sensors.is_empty() {
        return None;
    }
    sensors.sort_by(|a, b| {
        b.total_time_ms
            .cmp(&a.total_time_ms)
            .then_with(|| cmp_f32_desc(a.count, b.count))
    });
    let rows = sensors
        .iter()
        .map(|s| {
            let name = if s.sensor_type.is_empty() {
                s.name.clone()
            } else {
                format!("{} ({})", s.name, s.sensor_type)
            };
            row(vec![
                name,
                if s.total_time_ms != 0 {
                    bh_js_format_duration(s.total_time_ms as f64)
                } else {
                    String::new()
                },
                js_num_str(fnum(s.count)),
            ])
        })
        .collect();
    let table = data_table(
        vec![
            Col::plain("Sensor"),
            Col::full("Total Time", "", "duration"),
            Col::plain("Count"),
        ],
        rows,
    );
    Some(inline_section(
        "appSensorSection",
        "Sensor Use:",
        vec![table],
    ))
}

fn build_user_activity_section(app: &BhApp) -> Option<BhSection> {
    let mut ua = app.user_activity_views();
    if ua.is_empty() {
        return None;
    }
    ua.sort_by(|a, b| cmp_f32_desc(a.count, b.count));
    let rows = ua
        .iter()
        .map(|u| row(vec![u.type_name.clone(), js_num_str(fnum(u.count))]))
        .collect();
    let table = data_table(vec![Col::plain("Name"), Col::plain("Count")], rows);
    Some(inline_section(
        "appUserActivitySection",
        "User Activity:",
        vec![table],
    ))
}

fn build_profile(model: &BhCheckinModel, app: &BhApp, dev_cap: f64) -> BhAppProfile {
    let misc_table = build_misc_summary(model, app);
    let mut sections = vec![BhSection {
        id: "miscSummary".to_string(),
        title: String::new(),
        kind: BhSectionKind::Summary,
        tables: vec![misc_table],
        ..BhSection::default()
    }];
    let mut sidebar = vec![sidebar_item("miscSummary", "Misc Summary")];
    let rv = model.report_version;

    let candidates = [
        build_child_section(app),
        build_network_section(model, app, dev_cap),
        build_sync_section(app),
        build_wakelock_section(app, rv),
        build_wakeup_alarm_section(app),
        build_apk_section(app),
        build_process_section(app, rv),
        build_scheduled_job_section(app),
        build_sensor_section(model, app),
        build_user_activity_section(app),
    ];
    for sec in candidates.into_iter().flatten() {
        let text = sec.title.trim_end_matches(':').to_string();
        sidebar.push(sidebar_item(&sec.id, &text));
        sections.push(sec);
    }
    BhAppProfile {
        uid: app.uid as i64,
        sections,
        sidebar,
    }
}

fn sort_options_for(model: &BhCheckinModel) -> Vec<BhSortOption> {
    let rv = model.report_version;
    let mut out = Vec::new();
    let mut push = |value: &str, label: &str, dt: &str| {
        out.push(BhSortOption {
            value: value.to_string(),
            label: label.to_string(),
            data_type: dt.to_string(),
        });
    };
    push("name", "Name", "");
    push(
        ".DevicePowerPrediction",
        "Device estimated power use",
        "percentage",
    );
    if rv >= 14 {
        push("audio.total_time_msec", "Audio time", "duration");
        push("audio.count", "Audio count", "");
        push("camera.total_time_msec", "Camera time", "duration");
        push("camera.count", "Camera count", "");
        push("cpu.user_time_ms", "CPU user time", "duration");
        push("cpu.system_time_ms", "CPU system time", "duration");
        push("flashlight.total_time_msec", "Flashlight time", "duration");
        push("flashlight.count", "Flashlight count", "");
    }
    if rv >= 17 {
        push(
            "state_time.background_time_msec",
            "Background time",
            "duration",
        );
        push(
            "bluetooth_misc.ble_scan_time_msec",
            "BLE scan time",
            "duration",
        );
        push("bluetooth_misc.ble_scan_count", "BLE scan count", "");
        push(
            "state_time.foreground_time_msec",
            "Foreground time",
            "duration",
        );
        push(
            "state_time.foreground_service_time_msec",
            "Foreground service time",
            "duration",
        );
        push("state_time.top_time_msec", "Top time", "duration");
    }
    push(
        "scheduled_job.total_time_msec",
        "Total scheduled job time",
        "duration",
    );
    push("scheduled_job.count", "Total scheduled job count", "");
    push("sync.total_time_msec", "Total sync time", "duration");
    push("sync.count", "Total sync count", "");
    push("vibrator.total_time_msec", "Vibrator time", "duration");
    push("vibrator.count", "Vibrator count", "");
    if rv >= 14 {
        push("video.total_time_msec", "Video time", "duration");
        push("video.count", "Video count", "");
    }
    push(
        "wakelock.partial_time_msec",
        "Total userspace wakelock time",
        "duration",
    );
    push(
        "wakelock.partial_count",
        "Total userspace wakelock count",
        "",
    );
    if model.apps.iter().any(|a| !a.wakeup_alarm.is_empty()) {
        push("wakeup_alarm.count", "Total number of wakeup alarms", "");
    } else {
        push("apk.wakeups", "Total number of wakeup alarms", "");
    }
    push(
        "wifi.full_wifi_lock_time_msec",
        "Full wifi lock time",
        "duration",
    );
    push("wifi.scan_time_msec", "Wifi scan time", "duration");
    if rv >= 12 {
        push("wifi.scan_count", "Wifi scan count", "");
    }
    out
}

fn sort_vals_for(model: &BhCheckinModel, app: &BhApp) -> BTreeMap<String, f64> {
    let mut m = BTreeMap::new();
    m.insert(
        ".DevicePowerPrediction".to_string(),
        fnum(model.device_power_prediction(app)),
    );
    if let Some(a) = &app.audio {
        m.insert("audio.total_time_msec".into(), fnum(a.total_time_msec));
        m.insert("audio.count".into(), fnum(a.count));
    }
    if let Some(c) = &app.camera {
        m.insert("camera.total_time_msec".into(), fnum(c.total_time_msec));
        m.insert("camera.count".into(), fnum(c.count));
    }
    if let Some(c) = &app.cpu {
        m.insert("cpu.user_time_ms".into(), fnum(c.user_time_ms));
        m.insert("cpu.system_time_ms".into(), fnum(c.system_time_ms));
    }
    if let Some(f) = &app.flashlight {
        m.insert("flashlight.total_time_msec".into(), fnum(f.total_time_msec));
        m.insert("flashlight.count".into(), fnum(f.count));
    }
    if let Some(st) = &app.state_time {
        m.insert(
            "state_time.background_time_msec".into(),
            st.background_time_msec as f64,
        );
        m.insert(
            "state_time.foreground_time_msec".into(),
            fnum(st.foreground_time_msec),
        );
        m.insert(
            "state_time.foreground_service_time_msec".into(),
            st.foreground_service_time_msec as f64,
        );
        m.insert("state_time.top_time_msec".into(), st.top_time_msec as f64);
    }
    if let Some(bt) = &app.bluetooth_misc {
        m.insert(
            "bluetooth_misc.ble_scan_time_msec".into(),
            bt.ble_scan_time_msec as f64,
        );
        m.insert(
            "bluetooth_misc.ble_scan_count".into(),
            bt.ble_scan_count as f64,
        );
    }
    if !app.scheduled_job.is_empty() {
        m.insert(
            "scheduled_job.total_time_msec".into(),
            app.scheduled_job
                .iter()
                .map(|j| fnum(j.total_time_msec))
                .sum(),
        );
        m.insert(
            "scheduled_job.count".into(),
            app.scheduled_job.iter().map(|j| fnum(j.count)).sum(),
        );
    }
    if !app.sync.is_empty() {
        m.insert(
            "sync.total_time_msec".into(),
            app.sync.iter().map(|s| fnum(s.total_time_msec)).sum(),
        );
        m.insert(
            "sync.count".into(),
            app.sync.iter().map(|s| fnum(s.count)).sum(),
        );
    }
    if let Some(v) = &app.vibrator {
        m.insert("vibrator.total_time_msec".into(), fnum(v.total_time_msec));
        m.insert("vibrator.count".into(), fnum(v.count));
    }
    if let Some(v) = &app.video {
        m.insert("video.total_time_msec".into(), fnum(v.total_time_msec));
        m.insert("video.count".into(), fnum(v.count));
    }
    if !app.wakelock.is_empty() {
        m.insert(
            "wakelock.partial_time_msec".into(),
            app.wakelock.iter().map(|w| fnum(w.partial_time_msec)).sum(),
        );
        m.insert(
            "wakelock.partial_count".into(),
            app.wakelock.iter().map(|w| fnum(w.partial_count)).sum(),
        );
    }
    if !app.wakeup_alarm.is_empty() {
        m.insert(
            "wakeup_alarm.count".into(),
            app.wakeup_alarm.iter().map(|w| w.count as f64).sum(),
        );
    }
    if let Some(apk) = &app.apk {
        m.insert("apk.wakeups".into(), fnum(apk.wakeups));
    }
    if let Some(w) = &app.wifi {
        if wifi_has_wfl_fields(w) {
            m.insert(
                "wifi.full_wifi_lock_time_msec".into(),
                fnum(w.full_wifi_lock_time_msec),
            );
            m.insert("wifi.scan_time_msec".into(), fnum(w.scan_time_msec));
            m.insert("wifi.scan_count".into(), fnum(w.scan_count));
        }
    }
    m
}

pub fn build_app_data(model: &BhCheckinModel) -> BhAppData {
    let dev_cap = model.power_use_summary.battery_capacity_mah as f64;
    let apps_sorted = model.apps_by_name();
    let mut apps = Vec::with_capacity(apps_sorted.len());
    let mut profiles = Vec::with_capacity(apps_sorted.len());
    for app in apps_sorted {
        apps.push(BhAppEntry {
            uid: app.uid as i64,
            name: app.display_name.clone(),
            option_label: format!("{} (Uid: {})", app.display_name, app.uid),
            sort_vals: sort_vals_for(model, app),
        });
        profiles.push(build_profile(model, app, dev_cap));
    }
    BhAppData {
        apps,
        sort_options: sort_options_for(model),
        profiles,
        device_capacity_mah: dev_cap,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::field_reassign_with_default)]
    use super::*;
    use crate::bh_checkin_model::{
        AppApk, AppCpu, AppForeground, AppProcess, AppScheduledJob, AppStateTime, AppSync,
        AppUserActivity, AppWakelock, AppWakeupAlarm, BhApp,
    };

    fn make_model(rv: i32, apps: Vec<BhApp>) -> BhCheckinModel {
        BhCheckinModel {
            report_version: rv,
            apps,
            ..Default::default()
        }
    }

    fn base_app(uid: i32, name: &str) -> BhApp {
        BhApp {
            uid,
            name: name.to_string(),
            display_name: name.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn empty_app_has_only_misc_summary_and_matching_sidebar() {
        let m = make_model(36, vec![base_app(10001, "a.b")]);
        let data = build_app_data(&m);
        assert_eq!(data.profiles.len(), 1);
        let p = &data.profiles[0];
        assert_eq!(p.sections.len(), 1);
        assert_eq!(p.sections[0].id, "miscSummary");
        assert_eq!(p.sections[0].title, "");
        assert_eq!(p.sections[0].kind, BhSectionKind::Summary);
        assert_eq!(p.sidebar.len(), 1);
        assert_eq!(p.sidebar[0].text, "Misc Summary");
        assert!(p.sections[0].tables[0].no_paging);
        assert!(p.sections[0].tables[0].no_searching);
    }

    #[test]
    fn apk_present_with_empty_service_still_shows_services_section() {
        let mut app = base_app(10001, "a.b");
        app.apk = Some(AppApk {
            wakeups: 4.0,
            service: vec![],
        });
        let m = make_model(36, vec![app]);
        let data = build_app_data(&m);
        let p = &data.profiles[0];
        let sec = p.sections.iter().find(|s| s.id == "appApkSection").unwrap();
        assert_eq!(sec.title, "Services:");
        assert!(sec.tables.is_empty());
        assert!(sec.blocks.is_empty());
        assert!(p
            .sidebar
            .iter()
            .any(|s| s.section_id == "appApkSection" && s.text == "Services"));
        let misc_rows = &p.sections[0].tables[0].rows;
        assert!(misc_rows
            .iter()
            .any(|r| r.cells == vec!["Total number of wakeup alarms", "4"]));
    }

    #[test]
    fn process_section_three_combinations_and_zero_states() {
        let mut st = AppStateTime::default();
        st.top_time_msec = 1000;
        let mut only_state = base_app(1, "only.state");
        only_state.state_time = Some(st.clone());
        only_state.process = vec![];

        let mut only_proc = base_app(2, "only.proc");
        only_proc.process = vec![AppProcess {
            name: "p".into(),
            user_time_msec: 10.0,
            ..Default::default()
        }];

        let mut both = base_app(3, "both");
        both.state_time = Some(AppStateTime::default());
        both.process = vec![AppProcess {
            name: "q".into(),
            user_time_msec: 0.0,
            ..Default::default()
        }];

        let mut rv16_state = base_app(4, "rv16");
        rv16_state.state_time = Some(st);

        let m = make_model(36, vec![only_state, only_proc, both]);
        let data = build_app_data(&m);
        fn sec_of(data: &BhAppData, uid: i64) -> &BhSection {
            data.profiles
                .iter()
                .find(|p| p.uid == uid)
                .unwrap()
                .sections
                .iter()
                .find(|s| s.id == "appProcessSection")
                .unwrap()
        }
        let s1 = sec_of(&data, 1);
        assert_eq!(s1.tables.len(), 1);
        assert!(s1.blocks.is_empty());
        assert_eq!(s1.tables[0].rows.len(), 1);

        let s2 = sec_of(&data, 2);
        assert_eq!(s2.tables.len(), 1);
        assert!(s2.blocks.is_empty());
        assert_eq!(s2.tables[0].headers[0], "Process Name");

        let s3 = sec_of(&data, 3);
        assert!(s3.tables.is_empty());
        assert_eq!(s3.blocks.len(), 2);
        assert_eq!(s3.blocks[0].heading, "");
        assert!(s3.blocks[0].table.as_ref().unwrap().rows.is_empty());
        assert_eq!(s3.blocks[1].heading, "Processes:");
        assert!(s3.blocks[1].table.is_some());

        let m16 = make_model(16, vec![rv16_state]);
        let d16 = build_app_data(&m16);
        assert!(d16.profiles[0]
            .sections
            .iter()
            .all(|s| s.id != "appProcessSection"));
    }

    #[test]
    fn misc_summary_conditional_rows_and_zero_cpu_percent() {
        let mut app = base_app(2000, "com.x");
        app.version_code = None;
        app.foreground = Some(AppForeground {
            total_time_msec: 0.0,
            count: 0.0,
        });
        app.cpu = Some(AppCpu {
            user_time_ms: 0.0,
            system_time_ms: 0.0,
            power_ma_ms: 0.0,
            ..AppCpu::default()
        });
        app.device_power_prediction = 0.0;
        app.cpu_power_prediction = 0.0;
        let m = make_model(36, vec![app]);
        let data = build_app_data(&m);
        let rows = &data.profiles[0].sections[0].tables[0].rows;
        let labels: Vec<&str> = rows.iter().map(|r| r.cells[0].as_str()).collect();
        assert!(!labels.contains(&"Version Name"));
        assert!(labels.contains(&"Version Code"));
        assert!(rows.iter().any(|r| r.cells == vec!["Version Code", ""]));
        assert!(rows
            .iter()
            .any(|r| r.cells == vec!["Foreground", "0 times over 0ms"]));
        assert!(rows
            .iter()
            .any(|r| r.cells == vec!["Device estimated power use due to CPU usage", "0.00%"]));
        assert!(!labels.contains(&"Device estimated power use"));
        assert!(rows.iter().any(|r| r.cells == vec!["CPU user time", "0ms"]));
    }

    #[test]
    fn user_activity_names_and_zero_counts_preserved() {
        let mut app = base_app(1, "ua");
        app.user_activity = vec![
            AppUserActivity {
                name: 1,
                count: 0.0,
            },
            AppUserActivity {
                name: 2,
                count: 5.0,
            },
            AppUserActivity {
                name: 0,
                count: 5.0,
            },
            AppUserActivity {
                name: 3,
                count: 2.0,
            },
            AppUserActivity {
                name: 9,
                count: 0.0,
            },
        ];
        let m = make_model(36, vec![app]);
        let data = build_app_data(&m);
        let sec = data.profiles[0]
            .sections
            .iter()
            .find(|s| s.id == "appUserActivitySection")
            .unwrap();
        let pairs: Vec<(&str, &str)> = sec.tables[0]
            .rows
            .iter()
            .map(|r| (r.cells[0].as_str(), r.cells[1].as_str()))
            .collect();
        assert_eq!(pairs[0].0, "TOUCH");
        assert_eq!(pairs[1].0, "OTHER");
        assert_eq!(pairs[2].0, "ACCESSIBILITY");
        assert_eq!(pairs.len(), 5);
        assert!(pairs.contains(&("BUTTON", "0")));
        assert!(pairs.contains(&("9", "0")));
    }

    #[test]
    fn old_report_version_sort_options_and_alarm_fallback() {
        let mut app = base_app(1, "old");
        app.apk = Some(AppApk {
            wakeups: 7.0,
            service: vec![],
        });
        let m = make_model(11, vec![app]);
        let data = build_app_data(&m);
        assert_eq!(data.sort_options.len(), 13);
        assert!(!data
            .sort_options
            .iter()
            .any(|o| o.value == "wakeup_alarm.count"));
        assert!(data.sort_options.iter().any(|o| o.value == "apk.wakeups"));
        assert!(!data
            .sort_options
            .iter()
            .any(|o| o.value == "wifi.scan_count"));
        assert_eq!(
            data.apps[0].sort_vals.get("apk.wakeups").copied(),
            Some(7.0)
        );
        assert!(!data.apps[0].sort_vals.contains_key("wakeup_alarm.count"));

        let mut app2 = base_app(2, "wua");
        app2.wakeup_alarm = vec![AppWakeupAlarm {
            name: "a".into(),
            count: 3,
        }];
        let m2 = make_model(11, vec![app2]);
        let d2 = build_app_data(&m2);
        assert!(d2
            .sort_options
            .iter()
            .any(|o| o.value == "wakeup_alarm.count"));
    }

    #[test]
    fn sort_vals_repeated_sums_and_presence() {
        let mut app = base_app(1, "sums");
        app.wakelock = vec![
            AppWakelock {
                partial_time_msec: 100.0,
                partial_count: 2.0,
                ..Default::default()
            },
            AppWakelock {
                partial_time_msec: 250.0,
                partial_count: 3.0,
                ..Default::default()
            },
        ];
        app.sync = vec![
            AppSync {
                name: "s1".into(),
                total_time_msec: 10.0,
                count: 1.0,
                ..Default::default()
            },
            AppSync {
                name: "s2".into(),
                total_time_msec: 20.0,
                count: 2.0,
                ..Default::default()
            },
        ];
        app.scheduled_job = vec![AppScheduledJob {
            name: "j1".into(),
            total_time_msec: 50.0,
            count: 4.0,
            ..Default::default()
        }];
        let m = make_model(36, vec![app, base_app(2, "empty")]);
        let data = build_app_data(&m);
        let sv = data.apps.iter().find(|a| a.uid == 1).unwrap();
        let sv = &sv.sort_vals;
        assert_eq!(sv.get("wakelock.partial_time_msec"), Some(&350.0));
        assert_eq!(sv.get("wakelock.partial_count"), Some(&5.0));
        assert_eq!(sv.get("sync.total_time_msec"), Some(&30.0));
        assert_eq!(sv.get("sync.count"), Some(&3.0));
        assert_eq!(sv.get("scheduled_job.total_time_msec"), Some(&50.0));
        let sv_empty = &data.apps.iter().find(|a| a.uid == 2).unwrap().sort_vals;
        assert!(!sv_empty.contains_key("wakelock.partial_time_msec"));
        assert!(!sv_empty.contains_key("sync.count"));
        assert!(!sv_empty.contains_key("scheduled_job.count"));
        assert!(!sv_empty.contains_key("name"));
    }
}
