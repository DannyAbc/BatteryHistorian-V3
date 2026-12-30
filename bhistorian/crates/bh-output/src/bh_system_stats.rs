//! System Stats DTO builder.
//!
//! Projects the official `checkinparse` semantic model (`BhCheckinModel`) into
//! the `aggregated.ParseCheckinData` + `templates/checkin.html` view:
//! Aggregated Checkin Stats plus every conditional System Stats section, in
//! template order. All formulas are direct translations of
//! `aggregated/aggregated_stats.go` using the proto-typed model fields.

use crate::bh_checkin_model::{BhCheckinModel, ControllerActivity, SystemPowerUseItem};
use crate::bh_report_model::{
    f32_fixed0, f32_fixed2, go_duration_string_ms, go_f32_default_str, BhRow, BhSection,
    BhSectionKind, BhSidebarItem, BhSystemData, BhTable,
};

const GPS_SENSOR_NUMBER: i32 = -10000;
const POWER_USE_ITEM_APP: i32 = 6;

#[derive(Debug, Clone, Default)]
struct Wl {
    name: String,
    uid: i32,
    duration_ms: i64,
    max_ms: i64,
    total_ms: i64,
    count: f32,
}

#[derive(Debug, Clone, Default)]
struct PowerEntry {
    name: String,
    uid: i32,
    percent: f32,
}

#[derive(Debug, Clone, Default)]
struct NetTraffic {
    name: String,
    uid: i32,
    wifi_mb: f32,
    mobile_mb: f32,
}

#[derive(Debug, Clone, Default)]
struct RateEntry {
    name: String,
    uid: i32,
    count: f32,
    count_per_hr: f32,
}

#[derive(Debug, Clone, Default)]
struct AnrEntry {
    name: String,
    anrs: i32,
    crashes: i32,
}

#[derive(Debug, Clone, Default)]
struct CpuEntry {
    name: String,
    uid: i32,
    user_ms: i64,
    system_ms: i64,
    power_pct: Option<f32>,
}

#[derive(Debug, Clone, Default)]
struct StateEntry {
    name: String,
    uid: i32,
    top_ms: i64,
    fgs_ms: i64,
    top_sleep_ms: i64,
    fg_ms: i64,
    bg_ms: i64,
    cached_ms: i64,
}

#[derive(Debug, Clone, Default)]
struct WrEntry {
    wl: Wl,
    display_name: String,
    title: String,
}

fn f32_ms(v: f32) -> i64 {
    v as i64
}

fn dur(ms: i64) -> String {
    go_duration_string_ms(ms)
}

fn sum_wl(items: &[Wl]) -> (i64, f32) {
    let mut ms = 0i64;
    let mut count = 0.0f32;
    for w in items {
        ms += w.duration_ms;
        count += w.count;
    }
    (ms, count)
}

// ---------------------------------------------------------------------------
// Go 1.20 `sort.Sort` (pdqsort) port.
//
// The official `aggregated.ParseCheckinData` sorts its sections with Go's
// unstable `sort.Sort`. For rows that tie under the comparator the resulting
// order is whatever pdqsort does, so mirroring the algorithm keeps our
// deterministic output aligned with the reference implementation.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortedHint {
    Unknown,
    Increasing,
    Decreasing,
}

fn go_sort_by<T, F: Fn(&T, &T) -> bool>(v: &mut [T], less: &F) {
    let n = v.len();
    if n <= 1 {
        return;
    }
    let limit = usize::BITS as usize - n.leading_zeros() as usize;
    pdqsort(v, 0, n, limit, less);
}

fn insertion_sort<T, F: Fn(&T, &T) -> bool>(v: &mut [T], a: usize, b: usize, less: &F) {
    for i in (a + 1)..b {
        let mut j = i;
        while j > a && less(&v[j], &v[j - 1]) {
            v.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn sift_down<T, F: Fn(&T, &T) -> bool>(v: &mut [T], lo: usize, hi: usize, first: usize, less: &F) {
    let mut root = lo;
    loop {
        let child = 2 * root + 1;
        if child >= hi {
            break;
        }
        let mut child = child;
        if child + 1 < hi && less(&v[first + child], &v[first + child + 1]) {
            child += 1;
        }
        if !less(&v[first + root], &v[first + child]) {
            return;
        }
        v.swap(first + root, first + child);
        root = child;
    }
}

fn heap_sort<T, F: Fn(&T, &T) -> bool>(v: &mut [T], a: usize, b: usize, less: &F) {
    let first = a;
    let hi = b - a;
    if hi == 0 {
        return;
    }
    let mut i = (hi - 1) / 2;
    loop {
        sift_down(v, i, hi, first, less);
        if i == 0 {
            break;
        }
        i -= 1;
    }
    let mut i = hi - 1;
    loop {
        v.swap(first, first + i);
        sift_down(v, 0, i, first, less);
        if i == 0 {
            break;
        }
        i -= 1;
    }
}

fn pdqsort<T, F: Fn(&T, &T) -> bool>(
    v: &mut [T],
    mut a: usize,
    mut b: usize,
    mut limit: usize,
    less: &F,
) {
    const MAX_INSERTION: usize = 12;
    let mut was_balanced = true;
    let mut was_partitioned = true;
    loop {
        let length = b - a;
        if length <= MAX_INSERTION {
            insertion_sort(v, a, b, less);
            return;
        }
        if limit == 0 {
            heap_sort(v, a, b, less);
            return;
        }
        if !was_balanced {
            break_patterns(v, a, b);
            limit -= 1;
        }
        let (pivot, hint) = choose_pivot(v, a, b, less);
        let mut pivot = pivot;
        let mut hint = hint;
        if hint == SortedHint::Decreasing {
            reverse_range(v, a, b);
            pivot = (b - 1) - (pivot - a);
            hint = SortedHint::Increasing;
        }
        if was_balanced
            && was_partitioned
            && hint == SortedHint::Increasing
            && partial_insertion_sort(v, a, b, less)
        {
            return;
        }
        if a > 0 && !less(&v[a - 1], &v[pivot]) {
            let mid = partition_equal(v, a, b, pivot, less);
            a = mid;
            continue;
        }
        let (mid, already_partitioned) = partition(v, a, b, pivot, less);
        was_partitioned = already_partitioned;
        let left_len = mid - a;
        let right_len = b - mid;
        let balance_threshold = length / 8;
        if left_len < right_len {
            was_balanced = left_len >= balance_threshold;
            pdqsort(v, a, mid, limit, less);
            a = mid + 1;
        } else {
            was_balanced = right_len >= balance_threshold;
            pdqsort(v, mid + 1, b, limit, less);
            b = mid;
        }
    }
}

fn partition<T, F: Fn(&T, &T) -> bool>(
    v: &mut [T],
    a: usize,
    b: usize,
    pivot: usize,
    less: &F,
) -> (usize, bool) {
    v.swap(a, pivot);
    let mut i = a + 1;
    let mut j = b - 1;
    while i <= j && less(&v[i], &v[a]) {
        i += 1;
    }
    while i <= j && !less(&v[j], &v[a]) {
        j -= 1;
    }
    if i > j {
        v.swap(j, a);
        return (j, true);
    }
    v.swap(i, j);
    i += 1;
    j -= 1;
    loop {
        while i <= j && less(&v[i], &v[a]) {
            i += 1;
        }
        while i <= j && !less(&v[j], &v[a]) {
            j -= 1;
        }
        if i > j {
            break;
        }
        v.swap(i, j);
        i += 1;
        j -= 1;
    }
    v.swap(j, a);
    (j, false)
}

fn partition_equal<T, F: Fn(&T, &T) -> bool>(
    v: &mut [T],
    a: usize,
    b: usize,
    pivot: usize,
    less: &F,
) -> usize {
    v.swap(a, pivot);
    let mut i = a + 1;
    let mut j = b - 1;
    loop {
        while i <= j && !less(&v[a], &v[i]) {
            i += 1;
        }
        while i <= j && less(&v[a], &v[j]) {
            j -= 1;
        }
        if i > j {
            break;
        }
        v.swap(i, j);
        i += 1;
        j -= 1;
    }
    i
}

fn partial_insertion_sort<T, F: Fn(&T, &T) -> bool>(
    v: &mut [T],
    a: usize,
    b: usize,
    less: &F,
) -> bool {
    const MAX_STEPS: usize = 5;
    const SHORTEST_SHIFTING: usize = 50;
    let mut i = a + 1;
    for _ in 0..MAX_STEPS {
        while i < b && !less(&v[i], &v[i - 1]) {
            i += 1;
        }
        if i == b {
            return true;
        }
        if b - a < SHORTEST_SHIFTING {
            return false;
        }
        v.swap(i, i - 1);
        if i - a >= 2 {
            let mut j = i - 1;
            while j >= 1 {
                if !less(&v[j], &v[j - 1]) {
                    break;
                }
                v.swap(j, j - 1);
                j -= 1;
            }
        }
        if b - i >= 2 {
            let mut j = i + 1;
            while j < b {
                if !less(&v[j], &v[j - 1]) {
                    break;
                }
                v.swap(j, j - 1);
                j += 1;
            }
        }
    }
    false
}

fn break_patterns<T>(v: &mut [T], a: usize, b: usize) {
    let length = b - a;
    if length >= 8 {
        let mut random = length as u64;
        let modulus = next_power_of_two(length);
        let center = a + (length / 4) * 2;
        for idx in (center - 1)..=(center + 1) {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            let mut other = (random as usize) & (modulus - 1);
            if other >= length {
                other -= length;
            }
            v.swap(idx, a + other);
        }
    }
}

fn next_power_of_two(length: usize) -> usize {
    let shift = usize::BITS as usize - length.leading_zeros() as usize;
    1usize << shift
}

fn choose_pivot<T, F: Fn(&T, &T) -> bool>(
    v: &mut [T],
    a: usize,
    b: usize,
    less: &F,
) -> (usize, SortedHint) {
    const SHORTEST_NINTHER: usize = 50;
    const MAX_SWAPS: i32 = 4 * 3;
    let l = b - a;
    let mut swaps = 0i32;
    let mut i = a + l / 4;
    let mut j = a + l / 4 * 2;
    let mut k = a + l / 4 * 3;
    if l >= 8 {
        if l >= SHORTEST_NINTHER {
            i = median_adjacent(v, i, &mut swaps, less);
            j = median_adjacent(v, j, &mut swaps, less);
            k = median_adjacent(v, k, &mut swaps, less);
        }
        j = median(v, i, j, k, &mut swaps, less);
    }
    let hint = if swaps == 0 {
        SortedHint::Increasing
    } else if swaps == MAX_SWAPS {
        SortedHint::Decreasing
    } else {
        SortedHint::Unknown
    };
    (j, hint)
}

fn order2<T, F: Fn(&T, &T) -> bool>(
    v: &mut [T],
    a: usize,
    b: usize,
    swaps: &mut i32,
    less: &F,
) -> (usize, usize) {
    if less(&v[b], &v[a]) {
        *swaps += 1;
        (b, a)
    } else {
        (a, b)
    }
}

fn median<T, F: Fn(&T, &T) -> bool>(
    v: &mut [T],
    a: usize,
    b: usize,
    c: usize,
    swaps: &mut i32,
    less: &F,
) -> usize {
    let (a, b) = order2(v, a, b, swaps, less);
    let (b, _c) = order2(v, b, c, swaps, less);
    let (_a, b) = order2(v, a, b, swaps, less);
    b
}

fn median_adjacent<T, F: Fn(&T, &T) -> bool>(
    v: &mut [T],
    a: usize,
    swaps: &mut i32,
    less: &F,
) -> usize {
    median(v, a - 1, a, a + 1, swaps, less)
}

fn reverse_range<T>(v: &mut [T], a: usize, b: usize) {
    let mut i = a;
    let mut j = b - 1;
    while i < j {
        v.swap(i, j);
        i += 1;
        j -= 1;
    }
}

fn wl_less_time(a: &Wl, b: &Wl) -> bool {
    if a.total_ms != b.total_ms {
        return a.total_ms > b.total_ms;
    }
    if a.duration_ms != b.duration_ms {
        return a.duration_ms > b.duration_ms;
    }
    a.name < b.name
}

fn power_use_item_name(item: &SystemPowerUseItem) -> String {
    if let Some(modern) = &item.modern_name {
        return modern.clone();
    }
    match item.name {
        0 => "IDLE".to_string(),
        1 => "CELL".to_string(),
        2 => "PHONE".to_string(),
        3 => "WIFI".to_string(),
        4 => "BLUETOOTH".to_string(),
        5 => "SCREEN".to_string(),
        6 => "APP".to_string(),
        7 => "USER".to_string(),
        8 => "UNACCOUNTED".to_string(),
        9 => "OVERCOUNTED".to_string(),
        10 => "DEFAULT".to_string(),
        11 => "FLASHLIGHT".to_string(),
        other => other.to_string(),
    }
}

fn controller_transfer_ms(c: &Option<ControllerActivity>) -> i64 {
    match c {
        None => 0,
        Some(c) => {
            let mut sum = c.rx_time_msec;
            for tx in &c.tx {
                sum += tx.time_msec;
            }
            sum
        }
    }
}

fn controller_idle_ms(c: &Option<ControllerActivity>) -> i64 {
    c.as_ref().map(|x| x.idle_time_msec).unwrap_or(0)
}

fn controller_power_mah(c: &Option<ControllerActivity>) -> f32 {
    c.as_ref().map(|x| x.power_mah as f32).unwrap_or(0.0)
}

fn agg_row(label: &str, value: String, jump: Option<&str>) -> BhRow {
    let mut row = BhRow::new(vec![label.to_string(), value]);
    if let Some(j) = jump {
        row.row_class = "row-clickable table-jump".to_string();
        row.data_jump = j.to_string();
    }
    row
}

fn make_table(classes: &[&str], headers: &[&str], cw: &[&str], nk: &[u8]) -> BhTable {
    BhTable {
        classes: classes.iter().map(|s| s.to_string()).collect(),
        headers: headers.iter().map(|s| s.to_string()).collect(),
        col_widths: cw.iter().map(|s| s.to_string()).collect(),
        norm_kinds: nk.to_vec(),
        page_size: 5,
        ..BhTable::default()
    }
}

fn set_header_meta(table: &mut BhTable, header_classes: &[&str], header_titles: &[String]) {
    let n = table.headers.len();
    table.header_tags = vec!["th".to_string(); n];
    table.header_classes = (0..n)
        .map(|i| header_classes.get(i).copied().unwrap_or("").to_string())
        .collect();
    table.header_titles = (0..n)
        .map(|i| header_titles.get(i).cloned().unwrap_or_default())
        .collect();
}

fn empty_titles(n: usize) -> Vec<String> {
    vec![String::new(); n]
}

fn inline_section(id: &str, title: &str, table: BhTable) -> BhSection {
    BhSection {
        id: id.to_string(),
        official_id: id.to_string(),
        title: title.to_string(),
        kind: BhSectionKind::Inline,
        tables: vec![table],
        ..BhSection::default()
    }
}

#[derive(Clone, Copy)]
struct RateContext {
    hours: Option<f64>,
    corrected: bool,
}

impl RateContext {
    fn duration(self, ms: i64) -> String {
        if !self.corrected {
            return dur(ms);
        }
        self.hours
            .map(|hours| dur((ms as f64 / hours) as i64))
            .unwrap_or_else(|| "N/A".to_string())
    }

    fn count(self, count: f32) -> String {
        if !self.corrected {
            return go_f32_default_str(count);
        }
        self.hours
            .map(|hours| go_f32_default_str((count as f64 / hours) as f32))
            .unwrap_or_else(|| "N/A".to_string())
    }

    fn fixed2(self, value: f32) -> String {
        if !self.corrected {
            return f32_fixed2(value);
        }
        self.hours
            .map(|hours| format!("{:.2}", value as f64 / hours))
            .unwrap_or_else(|| "N/A".to_string())
    }
}

fn wl_activity_rows(items: &[Wl], rates: RateContext) -> Vec<BhRow> {
    items
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let d = rates.duration(w.duration_ms);
            let c = rates.count(w.count);
            BhRow::new(vec![
                i.to_string(),
                w.name.clone(),
                w.uid.to_string(),
                d,
                c,
                dur(w.duration_ms),
                go_f32_default_str(w.count),
            ])
        })
        .collect()
}

fn wl_no_uid_rows(items: &[Wl], rates: RateContext) -> Vec<BhRow> {
    items
        .iter()
        .enumerate()
        .map(|(i, w)| {
            BhRow::new(vec![
                i.to_string(),
                w.name.clone(),
                rates.duration(w.duration_ms),
                rates.count(w.count),
                dur(w.duration_ms),
                go_f32_default_str(w.count),
            ])
        })
        .collect()
}

fn traffic_rows(items: &[NetTraffic], mobile: bool, rates: RateContext) -> Vec<BhRow> {
    items
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mb = if mobile { t.mobile_mb } else { t.wifi_mb };
            BhRow::new(vec![
                i.to_string(),
                t.name.clone(),
                t.uid.to_string(),
                rates.fixed2(mb),
                f32_fixed2(mb),
            ])
        })
        .collect()
}

fn rate_rows(items: &[RateEntry], rates: RateContext) -> Vec<BhRow> {
    items
        .iter()
        .enumerate()
        .map(|(i, r)| {
            BhRow::new(vec![
                i.to_string(),
                r.name.clone(),
                r.uid.to_string(),
                if rates.corrected {
                    rates
                        .hours
                        .map(|hours| format!("{:.2}", r.count as f64 / hours))
                        .unwrap_or_else(|| "N/A".to_string())
                } else {
                    f32_fixed2(r.count_per_hr)
                },
                go_f32_default_str(r.count),
            ])
        })
        .collect()
}

const TABLE_CLASSES: &[&str] = &["to-datatable"];

/// Build the full System Stats view for the parsed checkin model.
pub fn build_system_data(model: &BhCheckinModel, has_battery_stats_history: bool) -> BhSystemData {
    build_system_data_impl(model, has_battery_stats_history, false)
}

pub fn build_system_data_corrected(
    model: &BhCheckinModel,
    has_battery_stats_history: bool,
) -> BhSystemData {
    build_system_data_impl(model, has_battery_stats_history, true)
}

fn build_system_data_impl(
    model: &BhCheckinModel,
    has_battery_stats_history: bool,
    corrected_rates: bool,
) -> BhSystemData {
    let rv = model.report_version;
    let sys = &model.system;

    let battery = sys.battery.clone().unwrap_or_default();
    let dc = sys.battery_discharge.clone().unwrap_or_default();
    let misc = sys.misc.clone().unwrap_or_default();
    let gn = sys.global_network.clone().unwrap_or_default();
    let gwifi = sys.global_wifi.clone().unwrap_or_default();
    let gbt = sys.global_bluetooth.clone().unwrap_or_default();
    let sst = sys.signal_scanning_time.clone().unwrap_or_default();

    let realtime_ms = f32_ms(battery.battery_realtime_msec);
    let realtime_pos = realtime_ms > 0;
    let hours_f32 = (realtime_ms as f64 / 3_600_000.0) as f32;
    let rates = RateContext {
        hours: realtime_pos.then_some(realtime_ms as f64 / 3_600_000.0),
        corrected: corrected_rates,
    };
    let realtime_text = dur(realtime_ms);
    let b_cap = model.power_use_summary.battery_capacity_mah;

    let screen_off_points = dc.screen_off;
    let screen_on_points = dc.screen_on;

    let screen_on_time_ms = f32_ms(misc.screen_on_time_msec);
    let screen_off_uptime_ms = f32_ms(battery.screen_off_uptime_msec);
    let partial_wakelock_ms = f32_ms(misc.partial_wakelock_time_msec);
    let kernel_overhead_ms =
        f32_ms(battery.screen_off_uptime_msec - misc.partial_wakelock_time_msec);
    let signal_scanning_ms = f32_ms(sst.time_msec);
    let mobile_active_ms = f32_ms(misc.mobile_active_time_msec);
    let phone_call_ms = f32_ms(misc.phone_on_time_msec);
    let device_idle_enabled_ms = f32_ms(misc.device_idle_mode_enabled_time_msec);
    let device_idling_ms = f32_ms(misc.device_idling_time_msec);
    let full_wakelock_ms = f32_ms(misc.full_wakelock_time_msec);
    let interactive_ms = f32_ms(misc.interactive_time_msec);

    let mut wifi_discharge_points = 0.0f32;
    let mut wifi_discharge_rate = 0.0f32;
    let mut wifi_transfer_ms: i64 = 0;
    let mut wifi_idle_ms: i64 = 0;
    let mut bt_discharge_points = 0.0f32;
    let mut bt_discharge_rate = 0.0f32;
    let mut bt_transfer_ms: i64 = 0;
    let mut bt_idle_ms: i64 = 0;
    let mut modem_discharge_points = 0.0f32;
    let mut modem_discharge_rate = 0.0f32;
    let mut modem_transfer_ms: i64 = 0;
    let mut modem_idle_ms: i64 = 0;

    if rv >= 14 {
        wifi_idle_ms = f32_ms(gwifi.wifi_idle_time_msec);
        wifi_transfer_ms = f32_ms(gwifi.wifi_rx_time_msec + gwifi.wifi_tx_time_msec);
        if b_cap > 0.0 {
            wifi_discharge_points = 100.0 * gwifi.wifi_power_mah / b_cap;
            if realtime_pos {
                wifi_discharge_rate = wifi_discharge_points / hours_f32;
            }
        }
        bt_idle_ms = f32_ms(gbt.bluetooth_idle_time_msec);
        bt_transfer_ms = f32_ms(gbt.bluetooth_rx_time_msec + gbt.bluetooth_tx_time_msec);
        if b_cap > 0.0 {
            bt_discharge_points = 100.0 * gbt.bluetooth_power_mah / b_cap;
            if realtime_pos {
                bt_discharge_rate = bt_discharge_points / hours_f32;
            }
        }
    }

    if rv >= 17 {
        let gwc = &sys.global_wifi_controller;
        let gmc = &sys.global_modem_controller;
        let gbc = &sys.global_bluetooth_controller;

        bt_idle_ms = controller_idle_ms(gbc);
        modem_idle_ms = controller_idle_ms(gmc);
        wifi_idle_ms = controller_idle_ms(gwc);

        bt_transfer_ms = controller_transfer_ms(gbc);
        modem_transfer_ms = controller_transfer_ms(gmc);
        wifi_transfer_ms = controller_transfer_ms(gwc);

        if b_cap > 0.0 {
            bt_discharge_points = 100.0 * controller_power_mah(gbc) / b_cap;
            modem_discharge_points = 100.0 * controller_power_mah(gmc) / b_cap;
            wifi_discharge_points = 100.0 * controller_power_mah(gwc) / b_cap;
            if realtime_pos {
                bt_discharge_rate = bt_discharge_points / hours_f32;
                modem_discharge_rate = modem_discharge_points / hours_f32;
                wifi_discharge_rate = wifi_discharge_points / hours_f32;
            }
        }
    }

    let screen_off_rate = if battery.screen_off_realtime_msec > 0.0 {
        3_600_000.0f32 * screen_off_points / battery.screen_off_realtime_msec
    } else {
        0.0
    };
    let screen_on_rate = if misc.screen_on_time_msec > 0.0 {
        3_600_000.0f32 * screen_on_points / misc.screen_on_time_msec
    } else {
        0.0
    };

    let (mobile_kb_hr, wifi_kb_hr) = if realtime_pos {
        let denom = 1024.0f32 * hours_f32;
        (
            (gn.mobile_bytes_rx + gn.mobile_bytes_tx) / denom,
            (gn.wifi_bytes_rx + gn.wifi_bytes_tx) / denom,
        )
    } else {
        (0.0f32, 0.0f32)
    };

    // Per-app aggregation (mirrors the single `for _, app := range c.App` loop).
    let mut power_entries: Vec<PowerEntry> = Vec::new();
    let mut mobile_active: Vec<Wl> = Vec::new();
    let mut traffic: Vec<NetTraffic> = Vec::new();
    let mut app_wakeups: Vec<RateEntry> = Vec::new();
    let mut app_wakeups_by_name: Vec<RateEntry> = Vec::new();
    let mut anr_crash: Vec<AnrEntry> = Vec::new();
    let mut cpu_usage: Vec<CpuEntry> = Vec::new();
    let mut wifi_scan: Vec<Wl> = Vec::new();
    let mut wifi_full: Vec<Wl> = Vec::new();
    let mut scheduled_jobs: Vec<Wl> = Vec::new();
    let mut sync_tasks: Vec<Wl> = Vec::new();
    let mut userspace_wakelocks: Vec<Wl> = Vec::new();
    let mut gps_use: Vec<Wl> = Vec::new();
    let mut camera: Vec<Wl> = Vec::new();
    let mut flashlight: Vec<Wl> = Vec::new();
    let mut app_states: Vec<StateEntry> = Vec::new();

    let mut agg_cpu_user_ms = 0i64;
    let mut agg_cpu_system_ms = 0i64;

    for app in &model.apps {
        let name = app.display_name.clone();
        let uid = app.uid;

        let app_power = app
            .power_use_item
            .as_ref()
            .map(|p| p.computed_power_mah)
            .unwrap_or(0.0);
        let pct = 100.0f32 * app_power / b_cap;
        if pct >= 0.01 {
            power_entries.push(PowerEntry {
                name: name.clone(),
                uid,
                percent: pct,
            });
        }

        if let Some(n) = &app.network {
            let mat = n.mobile_active_time_msec;
            let mac = n.mobile_active_count;
            if mat >= 0.01 || mac > 0.0 {
                mobile_active.push(Wl {
                    name: name.clone(),
                    uid,
                    duration_ms: f32_ms(mat),
                    count: mac,
                    ..Wl::default()
                });
            }
            let wr = n.wifi_bytes_rx;
            let wt = n.wifi_bytes_tx;
            let mt = n.mobile_bytes_tx;
            let mr = n.mobile_bytes_rx;
            if wr + wt + mt + mr >= 0.01 {
                traffic.push(NetTraffic {
                    name: name.clone(),
                    uid,
                    wifi_mb: (wr + wt) / 1_048_576.0f32,
                    mobile_mb: (mr + mt) / 1_048_576.0f32,
                });
            }
        }

        let w = app.apk.as_ref().map(|a| a.wakeups).unwrap_or(0.0);
        if w > 0.0 {
            app_wakeups.push(RateEntry {
                name: name.clone(),
                uid,
                count: w,
                count_per_hr: if realtime_pos { w / hours_f32 } else { 0.0 },
            });
        }
        for wa in &app.wakeup_alarm {
            if wa.count > 0 {
                let c = wa.count as f32;
                app_wakeups_by_name.push(RateEntry {
                    name: format!("{} : {}", name, wa.name),
                    uid,
                    count: c,
                    count_per_hr: if realtime_pos { c / hours_f32 } else { 0.0 },
                });
            }
        }

        for p in &app.process {
            let an = p.anrs;
            let cr = p.crashes;
            if an > 0.0 || cr > 0.0 {
                anr_crash.push(AnrEntry {
                    name: format!("{} : {}", name, p.name),
                    anrs: an as i32,
                    crashes: cr as i32,
                });
            }
        }

        if let Some(c) = &app.cpu {
            let ut = c.user_time_ms;
            let st = c.system_time_ms;
            if ut > 0.0 || st > 0.0 {
                let user_ms = f32_ms(ut);
                let system_ms = f32_ms(st);
                let power_present = c.power_ma_ms_present || c.power_ma_ms != 0.0;
                let power_pct = (b_cap > 0.0 && power_present)
                    .then_some(100.0f32 * (c.power_ma_ms / 3_600_000.0f32) / b_cap);
                cpu_usage.push(CpuEntry {
                    name: name.clone(),
                    uid,
                    user_ms,
                    system_ms,
                    power_pct,
                });
                agg_cpu_user_ms += user_ms;
                agg_cpu_system_ms += system_ms;
            }
        }

        if let Some(wf) = &app.wifi {
            let wfl = wf.full_wifi_lock_time_msec;
            if wfl > 0.0 {
                wifi_full.push(Wl {
                    name: name.clone(),
                    uid,
                    duration_ms: f32_ms(wfl),
                    ..Wl::default()
                });
            }
            let wst = wf.scan_time_msec;
            let wsc = wf.scan_count;
            if wst > 0.0 || wsc > 0.0 {
                wifi_scan.push(Wl {
                    name: name.clone(),
                    uid,
                    duration_ms: f32_ms(wst),
                    count: wsc,
                    ..Wl::default()
                });
            }
        }

        for j in &app.scheduled_job {
            scheduled_jobs.push(Wl {
                name: format!("{} : {}", name, j.name),
                uid,
                duration_ms: f32_ms(j.total_time_msec),
                count: j.count,
                ..Wl::default()
            });
        }

        for s in &app.sync {
            sync_tasks.push(Wl {
                name: format!("{} : {}", name, s.name),
                uid,
                duration_ms: f32_ms(s.total_time_msec),
                count: s.count,
                ..Wl::default()
            });
        }

        for pw in &app.wakelock {
            let max_ms = if rv >= 20 {
                pw.partial_max_duration_msec
            } else {
                0
            };
            let total_ms = if rv >= 21 {
                pw.partial_total_duration_msec
            } else {
                0
            };
            userspace_wakelocks.push(Wl {
                name: format!("{} : {}", name, pw.name),
                uid,
                duration_ms: f32_ms(pw.partial_time_msec),
                max_ms,
                total_ms,
                count: pw.partial_count,
            });
        }

        for s in &app.sensor {
            if s.number == GPS_SENSOR_NUMBER {
                gps_use.push(Wl {
                    name: name.clone(),
                    uid,
                    duration_ms: f32_ms(s.total_time_msec),
                    count: s.count,
                    ..Wl::default()
                });
            }
        }

        if let Some(c) = &app.camera {
            if c.total_time_msec > 0.0 || c.count > 0.0 {
                camera.push(Wl {
                    name: name.clone(),
                    uid,
                    duration_ms: f32_ms(c.total_time_msec),
                    count: c.count,
                    ..Wl::default()
                });
            }
        }
        if let Some(f) = &app.flashlight {
            if f.total_time_msec > 0.0 || f.count > 0.0 {
                flashlight.push(Wl {
                    name: name.clone(),
                    uid,
                    duration_ms: f32_ms(f.total_time_msec),
                    count: f.count,
                    ..Wl::default()
                });
            }
        }

        if rv >= 17 {
            if let Some(st) = &app.state_time {
                let bkg = st.background_time_msec;
                let cch = st.cached_time_msec;
                let fre = st.foreground_time_msec;
                let frs = st.foreground_service_time_msec;
                let top = st.top_time_msec;
                let tps = st.top_sleeping_time_msec;
                if bkg > 0 || cch > 0.0 || fre > 0.0 || frs > 0 || top > 0 || tps > 0 {
                    app_states.push(StateEntry {
                        name: name.clone(),
                        uid,
                        top_ms: top,
                        fgs_ms: frs,
                        top_sleep_ms: tps,
                        fg_ms: f32_ms(fre),
                        bg_ms: bkg,
                        cached_ms: f32_ms(cch),
                    });
                }
            }
        }
    }

    let mut power_anomalies = Vec::new();
    let mut power_occurrences = std::collections::BTreeMap::<String, u64>::new();
    for pwi in &sys.power_use_item {
        if pwi.name == POWER_USE_ITEM_APP {
            continue;
        }
        let name = power_use_item_name(pwi);
        let occurrence = power_occurrences.entry(name.clone()).or_default();
        let current_occurrence = *occurrence;
        *occurrence += 1;
        let issues = bh_checkin::power::audit_component_value(
            &name,
            current_occurrence,
            pwi.computed_power_mah as f64,
            (model.power_use_summary.computed_power_mah > 0.0)
                .then_some(model.power_use_summary.computed_power_mah as f64),
            (b_cap > 0.0).then_some(b_cap as f64),
        );
        if !issues.is_empty() {
            power_anomalies.extend(issues);
            continue;
        }
        let pct = 100.0f32 * pwi.computed_power_mah / b_cap;
        if pct >= 0.01 {
            power_entries.push(PowerEntry {
                name,
                uid: 0,
                percent: pct,
            });
        }
    }

    // Device power estimates: OVERCOUNTED/UNACCOUNTED first, then percent
    // descending, then name ascending (exact `byPercent` comparator).
    go_sort_by(&mut power_entries, &|a: &PowerEntry, b: &PowerEntry| {
        if a.name == "OVERCOUNTED" || a.name == "UNACCOUNTED" {
            return true;
        }
        if b.name == "OVERCOUNTED" || b.name == "UNACCOUNTED" {
            return false;
        }
        if a.percent != b.percent {
            return a.percent > b.percent;
        }
        a.name < b.name
    });

    go_sort_by(&mut mobile_active, &wl_less_time);

    let mut top_mobile: Vec<NetTraffic> = traffic
        .iter()
        .filter(|t| t.mobile_mb >= 0.01)
        .cloned()
        .collect();
    go_sort_by(&mut top_mobile, &|a: &NetTraffic, b: &NetTraffic| {
        a.mobile_mb > b.mobile_mb
    });
    let mut top_wifi: Vec<NetTraffic> = traffic
        .iter()
        .filter(|t| t.wifi_mb >= 0.01)
        .cloned()
        .collect();
    go_sort_by(&mut top_wifi, &|a: &NetTraffic, b: &NetTraffic| {
        a.wifi_mb > b.wifi_mb
    });

    go_sort_by(&mut app_wakeups, &|a: &RateEntry, b: &RateEntry| {
        b.count < a.count
    });
    go_sort_by(&mut app_wakeups_by_name, &|a: &RateEntry, b: &RateEntry| {
        b.count < a.count
    });
    go_sort_by(&mut anr_crash, &|a: &AnrEntry, b: &AnrEntry| {
        if a.crashes == b.crashes {
            a.anrs > b.anrs
        } else {
            a.crashes > b.crashes
        }
    });
    go_sort_by(&mut cpu_usage, &|a: &CpuEntry, b: &CpuEntry| {
        let a_secs = (a.user_ms as f64 * 1_000_000.0) / 1_000_000_000.0
            + (a.system_ms as f64 * 1_000_000.0) / 1_000_000_000.0;
        let b_secs = (b.user_ms as f64 * 1_000_000.0) / 1_000_000_000.0
            + (b.system_ms as f64 * 1_000_000.0) / 1_000_000_000.0;
        let a_power = a.power_pct.unwrap_or(0.0);
        let b_power = b.power_pct.unwrap_or(0.0);
        if (b_power - a_power).abs() < 0.01f32 {
            b_secs < a_secs
        } else {
            b_power < a_power
        }
    });

    go_sort_by(&mut wifi_scan, &wl_less_time);
    go_sort_by(&mut wifi_full, &wl_less_time);
    go_sort_by(&mut scheduled_jobs, &wl_less_time);
    go_sort_by(&mut sync_tasks, &wl_less_time);
    go_sort_by(&mut userspace_wakelocks, &wl_less_time);
    go_sort_by(&mut gps_use, &wl_less_time);
    go_sort_by(&mut camera, &wl_less_time);
    go_sort_by(&mut flashlight, &wl_less_time);

    go_sort_by(&mut app_states, &|a: &StateEntry, b: &StateEntry| {
        if a.top_ms != b.top_ms {
            return a.top_ms > b.top_ms;
        }
        if a.fgs_ms != b.fgs_ms {
            return a.fgs_ms > b.fgs_ms;
        }
        if a.top_sleep_ms != b.top_sleep_ms {
            return a.top_sleep_ms > b.top_sleep_ms;
        }
        if a.fg_ms != b.fg_ms {
            return a.fg_ms > b.fg_ms;
        }
        if a.bg_ms != b.bg_ms {
            return a.bg_ms > b.bg_ms;
        }
        a.cached_ms > b.cached_ms
    });

    // Kernel wakelocks.
    let mut kwl: Vec<Wl> = sys
        .kernel_wakelock
        .iter()
        .filter(|kw| kw.name != "PowerManagerService.WakeLocks" && kw.time_msec >= 0.01)
        .map(|kw| Wl {
            name: kw.name.clone(),
            uid: 0,
            duration_ms: f32_ms(kw.time_msec),
            count: kw.count,
            ..Wl::default()
        })
        .collect();
    let (agg_kwl_ms, agg_kwl_count) = sum_wl(&kwl);
    go_sort_by(&mut kwl, &wl_less_time);

    // Wakeup reasons (not merged by name; sorted by count, then raw name).
    let views = model.wakeup_reason_views();
    let mut wr_items: Vec<WrEntry> = Vec::new();
    let mut agg_wr_ms = 0i64;
    let mut agg_wr_count = 0.0f32;
    for (i, wr) in sys.wakeup_reason.iter().enumerate() {
        if wr.time_msec >= 0.01 {
            let ms = f32_ms(wr.time_msec);
            agg_wr_ms += ms;
            agg_wr_count += wr.count;
            let view = views.get(i);
            wr_items.push(WrEntry {
                wl: Wl {
                    name: wr.name.clone(),
                    uid: 0,
                    duration_ms: ms,
                    count: wr.count,
                    ..Wl::default()
                },
                display_name: view
                    .map(|v| v.display_name.clone())
                    .unwrap_or_else(|| wr.name.clone()),
                title: view.map(|v| v.title.clone()).unwrap_or_default(),
            });
        }
    }
    go_sort_by(&mut wr_items, &|a: &WrEntry, b: &WrEntry| {
        if a.wl.count != b.wl.count {
            return a.wl.count > b.wl.count;
        }
        a.wl.name < b.wl.name
    });

    // Aggregate sums are taken over the sorted slices, as in ParseCheckinData.
    let (agg_sync_ms, agg_sync_count) = sum_wl(&sync_tasks);
    let (agg_jobs_ms, agg_jobs_count) = sum_wl(&scheduled_jobs);
    let (agg_scan_ms, agg_scan_count) = sum_wl(&wifi_scan);
    let (agg_full_ms, _) = sum_wl(&wifi_full);
    let (agg_gps_ms, agg_gps_count) = sum_wl(&gps_use);
    let (agg_camera_ms, agg_camera_count) = sum_wl(&camera);
    let (agg_flashlight_ms, agg_flashlight_count) = sum_wl(&flashlight);
    let mut agg_wakeups_count = 0.0f32;
    for r in &app_wakeups {
        agg_wakeups_count += r.count;
    }

    // ---- Aggregated Checkin Stats ----
    let mut agg_rows: Vec<BhRow> = Vec::new();
    agg_rows.push(agg_row(
        "Screen Off Discharge Rate (%/hr)",
        format!(
            "{}  (Discharged: {}%)",
            f32_fixed2(screen_off_rate),
            f32_fixed0(screen_off_points)
        ),
        None,
    ));
    agg_rows.push(agg_row(
        "Screen On Discharge Rate (%/hr)",
        format!(
            "{}  (Discharged: {}%)",
            f32_fixed2(screen_on_rate),
            f32_fixed0(screen_on_points)
        ),
        None,
    ));
    agg_rows.push(agg_row("Screen On Time", dur(screen_on_time_ms), None));
    agg_rows.push(agg_row(
        "Screen Off Uptime",
        dur(screen_off_uptime_ms),
        None,
    ));
    agg_rows.push(agg_row(
        "Userspace Wakelock Time",
        dur(partial_wakelock_ms),
        Some("#userspace-wakelocks"),
    ));
    agg_rows.push(agg_row(
        "Sync Activity",
        format!(
            "{} ({} times)",
            dur(agg_sync_ms),
            go_f32_default_str(agg_sync_count)
        ),
        Some("#syncmanager-syncs"),
    ));
    agg_rows.push(agg_row(
        "JobScheduler Activity",
        format!(
            "{} ({} times)",
            dur(agg_jobs_ms),
            go_f32_default_str(agg_jobs_count)
        ),
        Some("#jobscheduler-jobs"),
    ));
    agg_rows.push(agg_row(
        "App Wakeup Alarms",
        format!("{} times", go_f32_default_str(agg_wakeups_count)),
        Some("#wakeups"),
    ));
    agg_rows.push(agg_row(
        "CPU Usage",
        format!(
            "{} user time, {} system time",
            dur(agg_cpu_user_ms),
            dur(agg_cpu_system_ms)
        ),
        Some("#cpu-use"),
    ));
    agg_rows.push(agg_row(
        "Kernel Overhead Time",
        dur(kernel_overhead_ms),
        Some("#kernel-wakesources"),
    ));
    agg_rows.push(agg_row(
        "Kernel Wakelocks",
        format!(
            "{} ({} times)",
            dur(agg_kwl_ms),
            go_f32_default_str(agg_kwl_count)
        ),
        Some("#kernel-wakesources"),
    ));
    agg_rows.push(agg_row(
        "Wakeup Reasons",
        format!(
            "{} ({} times)",
            dur(agg_wr_ms),
            go_f32_default_str(agg_wr_count)
        ),
        Some("#kernel-reasons"),
    ));
    agg_rows.push(agg_row(
        "Mobile KBs/hr",
        f32_fixed2(mobile_kb_hr),
        Some("#mobile-traffic"),
    ));
    agg_rows.push(agg_row(
        "WiFi KBs/hr",
        f32_fixed2(wifi_kb_hr),
        Some("#wifi-traffic"),
    ));
    agg_rows.push(agg_row(
        "Total WiFi Scan Activity",
        format!(
            "{} ({} times)",
            dur(agg_scan_ms),
            go_f32_default_str(agg_scan_count)
        ),
        Some("#wifi-scan-activity"),
    ));
    agg_rows.push(agg_row(
        "Total WiFi Full Lock Activity",
        dur(agg_full_ms),
        Some("#wifi-full-activity"),
    ));
    agg_rows.push(agg_row(
        "Mobile Active Time",
        dur(mobile_active_ms),
        Some("#mobile-active"),
    ));
    agg_rows.push(agg_row(
        "Signal Scanning Time",
        dur(signal_scanning_ms),
        None,
    ));
    agg_rows.push(agg_row("Full Wakelock Time", dur(full_wakelock_ms), None));
    agg_rows.push(agg_row("Interactive Time", dur(interactive_ms), None));
    agg_rows.push(agg_row("Phone Call Time", dur(phone_call_ms), None));
    agg_rows.push(agg_row(
        "Device Idle Mode Enabled Time",
        dur(device_idle_enabled_ms),
        None,
    ));
    agg_rows.push(agg_row("Device Idling Time", dur(device_idling_ms), None));
    agg_rows.push(agg_row(
        "Total GPS Use",
        format!(
            "{} ({} times)",
            dur(agg_gps_ms),
            go_f32_default_str(agg_gps_count)
        ),
        Some("#gps-use"),
    ));

    if rv >= 14 {
        agg_rows.push(agg_row(
            "Wifi Power Usage",
            format!(
                "{}%/hr, {}% total",
                f32_fixed2(wifi_discharge_rate),
                f32_fixed2(wifi_discharge_points)
            ),
            None,
        ));
        agg_rows.push(agg_row("Wifi Transfer Time", dur(wifi_transfer_ms), None));
        agg_rows.push(agg_row("Wifi Idle Time", dur(wifi_idle_ms), None));
        agg_rows.push(agg_row(
            "Bluetooth Power Usage",
            format!(
                "{}%/hr, {}% total",
                f32_fixed2(bt_discharge_rate),
                f32_fixed2(bt_discharge_points)
            ),
            None,
        ));
        agg_rows.push(agg_row(
            "Bluetooth Transfer Time",
            dur(bt_transfer_ms),
            None,
        ));
        agg_rows.push(agg_row("Bluetooth Idle Time", dur(bt_idle_ms), None));
        agg_rows.push(agg_row(
            "Camera Use",
            format!(
                "{} ({} times)",
                dur(agg_camera_ms),
                go_f32_default_str(agg_camera_count)
            ),
            Some("#camera-use"),
        ));
        agg_rows.push(agg_row(
            "Flashlight Time",
            format!(
                "{} ({} times)",
                dur(agg_flashlight_ms),
                go_f32_default_str(agg_flashlight_count)
            ),
            Some("#flashlight-use"),
        ));
    }
    if rv >= 17 {
        if modem_discharge_points != 0.0 {
            agg_rows.push(agg_row(
                "Modem Power Usage",
                format!(
                    "{}%/hr, {}% total",
                    f32_fixed2(modem_discharge_rate),
                    f32_fixed2(modem_discharge_points)
                ),
                None,
            ));
        }
        agg_rows.push(agg_row("Modem Transfer Time", dur(modem_transfer_ms), None));
        agg_rows.push(agg_row("Modem Idle Time", dur(modem_idle_ms), None));
    }

    let mut agg_table = BhTable {
        id: "checkin".to_string(),
        classes: vec![
            "summary-content".to_string(),
            "to-datatable".to_string(),
            "no-paging".to_string(),
            "no-ordering".to_string(),
            "no-searching".to_string(),
            "no-info".to_string(),
            "hidable-metrics".to_string(),
        ],
        headers: vec!["Metric".to_string(), "Value".to_string()],
        header_tags: vec!["th".to_string(), "th".to_string()],
        header_classes: vec![String::new(), String::new()],
        header_titles: vec![String::new(), String::new()],
        col_widths: Vec::new(),
        norm_kinds: Vec::new(),
        rows: agg_rows,
        no_paging: true,
        no_ordering: true,
        no_searching: true,
        no_info: true,
        hide_zero_col1: true,
        page_size: 5,
        ..BhTable::default()
    };
    let _ = &mut agg_table;

    let mut sections: Vec<BhSection> = Vec::new();
    sections.push(BhSection {
        id: "aggregated-checkin".to_string(),
        official_id: "aggregated-checkin".to_string(),
        title: "Aggregated Checkin Stats:".to_string(),
        kind: BhSectionKind::Summary,
        tables: vec![agg_table],
        ..BhSection::default()
    });
    sections.push(BhSection {
        id: "sorted-apps-section".to_string(),
        official_id: "sorted-apps-section".to_string(),
        title: String::new(),
        kind: BhSectionKind::SortedApps,
        tables: Vec::new(),
        initially_hidden: true,
        ..BhSection::default()
    });

    // Device's Power Estimates (unconditional).
    {
        let mut t = make_table(
            TABLE_CLASSES,
            &["Ranking", "Name", "Uid", "Battery Percentage Consumed"],
            &["5%", "45%", "10%", "40%"],
            &[0, 0, 0, 0],
        );
        set_header_meta(&mut t, &["", "", "", ""], &empty_titles(4));
        t.rows = power_entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                BhRow::new(vec![
                    i.to_string(),
                    e.name.clone(),
                    e.uid.to_string(),
                    format!("{}%", f32_fixed2(e.percent)),
                ])
            })
            .collect();
        sections.push(inline_section(
            "device-power-estimates",
            "Device's Power Estimates:",
            t,
        ));
    }

    if !power_anomalies.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Name",
                "Source Value (mAh)",
                "Reference",
                "Reference (mAh)",
                "Reason",
            ],
            &["20%", "20%", "20%", "20%", "20%"],
            &[0, 0, 0, 0, 0],
        );
        set_header_meta(&mut t, &["", "", "", "", ""], &empty_titles(5));
        t.rows = power_anomalies
            .iter()
            .map(|issue| {
                BhRow::new(vec![
                    issue.raw_name.clone(),
                    f32_fixed2(issue.value_mah as f32),
                    issue.reference_kind.clone(),
                    f32_fixed2(issue.reference_mah as f32),
                    format!("{}：源数据单位/数值异常，未进入正常占比排名", issue.code),
                ])
            })
            .collect();
        sections.push(inline_section(
            "device-power-estimate-anomalies",
            "Device Power Source Anomalies (excluded from normal percentage ranking):",
            t,
        ));
    }

    // Userspace Wakelocks.
    if !userspace_wakelocks.is_empty() {
        let total_header = if rv >= 21 {
            "Total Duration"
        } else {
            "Minimum Total Duration"
        };
        let total_title = if rv >= 21 {
            "The total time this wake lock was held by the app.".to_string()
        } else {
            "When wakelocks are held at the same time, the time is split evenly between them, so the time shown here is a lower bound of the total duration the named wakelock was held for.".to_string()
        };
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                total_header,
                "Total Count",
            ],
            &["5%", "45%", "10%", "10%", "10%", "10%", "10%"],
            &[0, 0, 0, 1, 2, 0, 0],
        );
        let mut hti = empty_titles(7);
        hti[5] = total_title;
        set_header_meta(&mut t, &["", "", "", "duration", "", "duration", ""], &hti);
        t.rows = userspace_wakelocks
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let total_duration = if rv >= 21 {
                    w.total_ms
                } else if rv >= 20 && w.max_ms > w.duration_ms {
                    w.max_ms
                } else {
                    w.duration_ms
                };
                let mut row = BhRow::new(vec![
                    i.to_string(),
                    w.name.clone(),
                    w.uid.to_string(),
                    rates.duration(if rates.corrected {
                        total_duration
                    } else {
                        w.duration_ms
                    }),
                    rates.count(w.count),
                    dur(total_duration),
                    go_f32_default_str(w.count),
                ]);
                if rv >= 20 {
                    let mut titles = empty_titles(7);
                    titles[5] = format!("Longest individual wakelock duration: {}", dur(w.max_ms));
                    row.titles = titles;
                }
                row
            })
            .collect();
        sections.push(inline_section(
            "userspace-wakelocks",
            "Userspace Wakelocks:",
            t,
        ));
    }

    // SyncManager Syncs.
    if !sync_tasks.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                "Total Duration",
                "Total Count",
            ],
            &["5%", "45%", "10%", "10%", "10%", "10%", "10%"],
            &[0, 0, 0, 1, 2, 0, 0],
        );
        set_header_meta(
            &mut t,
            &["", "", "", "duration", "", "duration", ""],
            &empty_titles(7),
        );
        t.rows = wl_activity_rows(&sync_tasks, rates);
        sections.push(inline_section("syncmanager-syncs", "SyncManager Syncs:", t));
    }

    // JobScheduler Jobs.
    if !scheduled_jobs.is_empty() {
        let mut t = make_table(
            &["to-datatable", "to-highlight", "to-highlight-cell-only"],
            &[
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                "Total Duration",
                "Total Count",
            ],
            &["5%", "45%", "10%", "10%", "10%", "10%", "10%"],
            &[0, 0, 0, 1, 2, 0, 0],
        );
        set_header_meta(
            &mut t,
            &["", "", "", "duration", "", "duration", ""],
            &empty_titles(7),
        );
        t.rows = wl_activity_rows(&scheduled_jobs, rates);
        sections.push(inline_section("jobscheduler-jobs", "JobScheduler Jobs:", t));
    }

    // CPU Usage By App.
    if !cpu_usage.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name",
                "Uid",
                "User Time / Hr",
                "System Time / Hr",
                "Battery Use / Hr",
                "User Time",
                "System Time",
                "Battery Use",
            ],
            &["3%", "36%", "7%", "10%", "10%", "8%", "9%", "9%", "8%"],
            &[0, 0, 0, 1, 1, 3, 0, 0, 0],
        );
        let mut hti = empty_titles(9);
        hti[8] = "Device estimated battery use due to CPU usage".to_string();
        set_header_meta(
            &mut t,
            &[
                "", "", "", "duration", "duration", "", "duration", "duration", "",
            ],
            &hti,
        );
        t.rows = cpu_usage
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let p = match c.power_pct {
                    Some(power) if rates.corrected => rates
                        .hours
                        .map(|hours| format!("{:.2}%", power as f64 / hours))
                        .unwrap_or_else(|| "N/A".to_string()),
                    Some(power) => format!("{}%", f32_fixed2(power)),
                    None if rates.corrected => "N/A".to_string(),
                    None => "0.00%".to_string(),
                };
                let total_power = match c.power_pct {
                    Some(power) => format!("{}%", f32_fixed2(power)),
                    None if rates.corrected => "N/A".to_string(),
                    None => "0.00%".to_string(),
                };
                BhRow::new(vec![
                    i.to_string(),
                    c.name.clone(),
                    c.uid.to_string(),
                    rates.duration(c.user_ms),
                    rates.duration(c.system_ms),
                    p,
                    dur(c.user_ms),
                    dur(c.system_ms),
                    total_power,
                ])
            })
            .collect();
        sections.push(inline_section("cpu-use", "CPU Usage By App:", t));
    }

    // Mobile Radio Activity Per App.
    if !mobile_active.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                "Total Duration",
                "Count",
            ],
            &["5%", "45%", "10%", "10%", "10%", "10%", "10%"],
            &[0, 0, 0, 1, 2, 0, 0],
        );
        set_header_meta(
            &mut t,
            &["", "", "", "duration", "", "duration", ""],
            &empty_titles(7),
        );
        t.rows = wl_activity_rows(&mobile_active, rates);
        sections.push(inline_section(
            "mobile-active",
            "Mobile Radio Activity Per App:",
            t,
        ));
    }

    // Mobile Traffic Per App.
    if !top_mobile.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &["Ranking", "Name", "Uid", "MB / Hr", "Total MB"],
            &["5%", "45%", "8%", "21%", "21%"],
            &[0, 0, 0, 2, 0],
        );
        set_header_meta(&mut t, &["", "", "", "", ""], &empty_titles(5));
        t.rows = traffic_rows(&top_mobile, true, rates);
        sections.push(inline_section(
            "mobile-traffic",
            "Mobile Traffic Per App:",
            t,
        ));
    }

    // WiFi Scan Activity Per App.
    if !wifi_scan.is_empty() {
        if rv >= 12 {
            let mut t = make_table(
                TABLE_CLASSES,
                &[
                    "Ranking",
                    "Name",
                    "Uid",
                    "Duration / Hr",
                    "Count / Hr",
                    "Duration",
                    "Count",
                ],
                &["3%", "50%", "7%", "10%", "10%", "10%", "10%"],
                &[0, 0, 0, 1, 2, 0, 0],
            );
            set_header_meta(
                &mut t,
                &["", "", "", "duration", "", "duration", ""],
                &empty_titles(7),
            );
            t.rows = wl_activity_rows(&wifi_scan, rates);
            sections.push(inline_section(
                "wifi-scan-activity",
                "WiFi Scan Activity Per App:",
                t,
            ));
        } else {
            let mut t = make_table(
                TABLE_CLASSES,
                &["Ranking", "Name", "Uid", "Duration / Hr", "Duration"],
                &["3%", "50%", "7%", "20%", "20%"],
                &[0, 0, 0, 1, 0],
            );
            set_header_meta(
                &mut t,
                &["", "", "", "duration", "duration"],
                &empty_titles(5),
            );
            t.rows = wifi_scan
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    BhRow::new(vec![
                        i.to_string(),
                        w.name.clone(),
                        w.uid.to_string(),
                        rates.duration(w.duration_ms),
                        dur(w.duration_ms),
                    ])
                })
                .collect();
            sections.push(inline_section(
                "wifi-scan-activity",
                "WiFi Scan Activity Per App:",
                t,
            ));
        }
    }

    // WiFi Full Lock Activity Per App (colgroup has 6 cols, 5 headers).
    if !wifi_full.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &["Ranking", "Name", "Uid", "Duration / Hr", "Duration"],
            &["5%", "45%", "10%", "10%", "10%", "10%"],
            &[0, 0, 0, 1, 0],
        );
        set_header_meta(
            &mut t,
            &["", "", "", "duration", "duration"],
            &empty_titles(5),
        );
        t.rows = wifi_full
            .iter()
            .enumerate()
            .map(|(i, w)| {
                BhRow::new(vec![
                    i.to_string(),
                    w.name.clone(),
                    w.uid.to_string(),
                    rates.duration(w.duration_ms),
                    dur(w.duration_ms),
                ])
            })
            .collect();
        sections.push(inline_section(
            "wifi-full-activity",
            "WiFi Full Lock Activity Per App:",
            t,
        ));
    }

    // WiFi Traffic Per App.
    if !top_wifi.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &["Ranking", "Name", "Uid", "MB / Hr", "MB"],
            &["5%", "65%", "10%", "10%", "10%"],
            &[0, 0, 0, 2, 0],
        );
        set_header_meta(&mut t, &["", "", "", "", ""], &empty_titles(5));
        t.rows = traffic_rows(&top_wifi, false, rates);
        sections.push(inline_section("wifi-traffic", "WiFi Traffic Per App:", t));
    }

    // Kernel Wakesources.
    if !kwl.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name",
                "Duration / Hr",
                "Count / Hr",
                "Total Duration",
                "Total Count",
            ],
            &["5%", "45%", "12.5%", "12.5%", "12.5%", "12.5%"],
            &[0, 0, 1, 2, 0, 0],
        );
        set_header_meta(
            &mut t,
            &["", "", "duration", "", "duration", ""],
            &empty_titles(6),
        );
        t.rows = wl_no_uid_rows(&kwl, rates);
        sections.push(inline_section(
            "kernel-wakesources",
            "Kernel Wakesources:",
            t,
        ));
    }

    // Kernel Wakeup Reasons.
    if !wr_items.is_empty() {
        let mut headers: Vec<&str> = vec![
            "Ranking",
            "Name",
            "Duration / Hr",
            "Count / Hr",
            "Total Duration",
            "Total Count",
        ];
        if has_battery_stats_history {
            headers.push("Show Count vs Time");
        }
        let n = headers.len();
        let cw: &[&str] = if has_battery_stats_history {
            &["5%", "45%", "10%", "10%", "10%", "10%", "10%"]
        } else {
            &["5%", "45%", "12.5%", "12.5%", "12.5%", "12.5%"]
        };
        let mut nk: Vec<u8> = vec![0, 0, 1, 2, 0, 0];
        let mut hc: Vec<&str> = vec!["", "", "duration", "", "duration", ""];
        let mut hti = empty_titles(6);
        if has_battery_stats_history {
            nk.push(0);
            hc.push("");
            hti.push("Opens histogram of count vs time for the wakeup reason".to_string());
        }
        let mut t = make_table(TABLE_CLASSES, &headers, cw, &nk);
        t.id = "kernel-wakeup-reasons".to_string();
        set_header_meta(&mut t, &hc, &hti);
        t.rows = wr_items
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let mut cells = vec![
                    i.to_string(),
                    e.display_name.clone(),
                    rates.duration(e.wl.duration_ms),
                    rates.count(e.wl.count),
                    dur(e.wl.duration_ms),
                    go_f32_default_str(e.wl.count),
                ];
                let mut titles = empty_titles(n);
                titles[1] = e.title.clone();
                if has_battery_stats_history {
                    cells.push(String::new());
                    let mut row = BhRow::new(cells);
                    row.title_or(titles);
                    row.hist_cols = vec![n - 1];
                    row
                } else {
                    let mut row = BhRow::new(cells);
                    row.title_or(titles);
                    row
                }
            })
            .collect();
        sections.push(inline_section(
            "kernel-reasons",
            "Kernel Wakeup Reasons:",
            t,
        ));
    }

    // App Wakeup Alarms (two tables sharing one section).
    if !app_wakeups.is_empty() {
        let mut wakeup_tables: Vec<BhTable> = Vec::new();
        if !app_wakeups_by_name.is_empty() {
            let mut t = make_table(
                TABLE_CLASSES,
                &["Ranking", "Name", "Uid", "Frequency (count/hr)", "Count"],
                &["7%", "60%", "8%", "15%", "10%"],
                &[0, 0, 0, 0, 0],
            );
            set_header_meta(&mut t, &["", "", "", "", ""], &empty_titles(5));
            t.header_tags[2] = "td".to_string();
            t.rows = rate_rows(&app_wakeups_by_name, rates);
            t.container_id = "wakeup-breakdown".to_string();
            t.initially_hidden = true;
            wakeup_tables.push(t);
        }
        {
            let mut t = make_table(
                TABLE_CLASSES,
                &["Ranking", "Name", "Uid", "Frequency (count/hr)", "Count"],
                &["7%", "55%", "8%", "20%", "10%"],
                &[0, 0, 0, 0, 0],
            );
            set_header_meta(&mut t, &["", "", "", "", ""], &empty_titles(5));
            t.header_tags[2] = "td".to_string();
            t.rows = rate_rows(&app_wakeups, rates);
            t.container_id = "wakeup-no-breakdown".to_string();
            wakeup_tables.push(t);
        }
        sections.push(BhSection {
            id: "wakeups".to_string(),
            official_id: "wakeups".to_string(),
            title: "App Wakeup Alarms:".to_string(),
            kind: BhSectionKind::Inline,
            tables: wakeup_tables,
            mode: "wakeup-toggle".to_string(),
            ..BhSection::default()
        });
    }

    // App ANRs and Crashes.
    if !anr_crash.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name (App Name : Process Name)",
                "ANRs",
                "Crashes",
            ],
            &["5%", "65%", "15%", "15%"],
            &[0, 0, 0, 0],
        );
        set_header_meta(&mut t, &["", "", "", ""], &empty_titles(4));
        t.rows = anr_crash
            .iter()
            .enumerate()
            .map(|(i, e)| {
                BhRow::new(vec![
                    i.to_string(),
                    e.name.clone(),
                    e.anrs.to_string(),
                    e.crashes.to_string(),
                ])
            })
            .collect();
        sections.push(inline_section("anr-crash", "App ANRs and Crashes:", t));
    }

    // GPS Use By App.
    if !gps_use.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                "Duration",
                "Count",
            ],
            &["5%", "45%", "10%", "10%", "10%", "10%", "10%"],
            &[0, 0, 0, 1, 2, 0, 0],
        );
        set_header_meta(
            &mut t,
            &["", "", "", "duration", "", "duration", ""],
            &empty_titles(7),
        );
        t.rows = wl_activity_rows(&gps_use, rates);
        sections.push(inline_section("gps-use", "GPS Use By App:", t));
    }

    // Camera Use By App.
    if !camera.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                "Duration",
                "Count",
            ],
            &["5%", "45%", "10%", "10%", "10%", "10%", "10%"],
            &[0, 0, 0, 1, 2, 0, 0],
        );
        set_header_meta(
            &mut t,
            &["", "", "", "duration", "", "duration", ""],
            &empty_titles(7),
        );
        t.rows = wl_activity_rows(&camera, rates);
        sections.push(inline_section("camera-use", "Camera Use By App:", t));
    }

    // Flashlight Use By App.
    if !flashlight.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                "Duration",
                "Count",
            ],
            &["5%", "45%", "10%", "10%", "10%", "10%", "10%"],
            &[0, 0, 0, 1, 2, 0, 0],
        );
        set_header_meta(
            &mut t,
            &["", "", "", "duration", "", "duration", ""],
            &empty_titles(7),
        );
        t.rows = wl_activity_rows(&flashlight, rates);
        sections.push(inline_section(
            "flashlight-use",
            "Flashlight Use By App:",
            t,
        ));
    }

    // Time Spent In Each App State.
    if !app_states.is_empty() {
        let mut t = make_table(
            TABLE_CLASSES,
            &[
                "Name",
                "Uid",
                "Top / Hr",
                "Foreground Service / Hr",
                "Top Sleeping / Hr",
                "Foreground / Hr",
                "Background / Hr",
                "Cached / Hr",
            ],
            &["35%", "5%", "10%", "10%", "10%", "10%", "10%", "10%"],
            &[0, 0, 1, 1, 1, 1, 1, 1],
        );
        set_header_meta(
            &mut t,
            &[
                "", "", "duration", "duration", "duration", "duration", "duration", "duration",
            ],
            &empty_titles(8),
        );
        t.rows = app_states
            .iter()
            .map(|s| {
                let mut cells = vec![s.name.clone(), s.uid.to_string()];
                let mut titles = empty_titles(2);
                for ms in [
                    s.top_ms,
                    s.fgs_ms,
                    s.top_sleep_ms,
                    s.fg_ms,
                    s.bg_ms,
                    s.cached_ms,
                ] {
                    let total = dur(ms);
                    cells.push(rates.duration(ms));
                    titles.push(format!("{} total", total));
                }
                let mut row = BhRow::new(cells);
                row.titles = titles;
                row
            })
            .collect();
        sections.push(inline_section(
            "app-states",
            "Time Spent In Each App State:",
            t,
        ));
    }

    let sidebar: Vec<BhSidebarItem> = sections
        .iter()
        .map(|s| {
            if s.id == "sorted-apps-section" {
                BhSidebarItem {
                    section_id: s.id.clone(),
                    text: String::new(),
                    visible: false,
                }
            } else {
                let text = s.title.strip_suffix(':').unwrap_or(&s.title).to_string();
                BhSidebarItem {
                    section_id: s.id.clone(),
                    text,
                    visible: true,
                }
            }
        })
        .collect();

    BhSystemData {
        realtime_text,
        sections,
        sidebar,
    }
}

trait RowTitleExt {
    fn title_or(&mut self, titles: Vec<String>);
}

impl RowTitleExt for BhRow {
    fn title_or(&mut self, titles: Vec<String>) {
        if titles.iter().any(|t| !t.is_empty()) {
            self.titles = titles;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::field_reassign_with_default)]
    use super::*;
    use crate::bh_checkin_model::{
        AppApk, AppCamera, AppCpu, AppFlashlight, AppForeground, AppNetwork, AppPowerUseItem,
        AppProcess, AppScheduledJob, AppSensor, AppStateTime, AppSync, AppVibrator, AppWakelock,
        AppWakeupAlarm, AppWifi, Battery, BatteryDischarge, BhApp, BhSystem, ControllerActivity,
        GlobalBluetooth, GlobalNetwork, GlobalWifi, KernelWakelock, Misc, PowerUseSummary,
        SignalScanningTime, SystemPowerUseItem, TxLevel, WakeupReason,
    };
    use crate::bh_report_model::{BhRow, BhSection, BhSystemData, BhTable};

    const INLINE_IDS: [&str; 18] = [
        "device-power-estimates",
        "userspace-wakelocks",
        "syncmanager-syncs",
        "jobscheduler-jobs",
        "cpu-use",
        "mobile-active",
        "mobile-traffic",
        "wifi-scan-activity",
        "wifi-full-activity",
        "wifi-traffic",
        "kernel-wakesources",
        "kernel-reasons",
        "wakeups",
        "anr-crash",
        "gps-use",
        "camera-use",
        "flashlight-use",
        "app-states",
    ];

    const ALL_SECTION_IDS: [&str; 20] = [
        "aggregated-checkin",
        "sorted-apps-section",
        "device-power-estimates",
        "userspace-wakelocks",
        "syncmanager-syncs",
        "jobscheduler-jobs",
        "cpu-use",
        "mobile-active",
        "mobile-traffic",
        "wifi-scan-activity",
        "wifi-full-activity",
        "wifi-traffic",
        "kernel-wakesources",
        "kernel-reasons",
        "wakeups",
        "anr-crash",
        "gps-use",
        "camera-use",
        "flashlight-use",
        "app-states",
    ];

    fn app1() -> BhApp {
        let mut a = BhApp::default();
        a.uid = 10001;
        a.name = "com.example.app".into();
        a.display_name = "com.example.app".into();
        a.power_use_item = Some(AppPowerUseItem {
            computed_power_mah: 200.0,
        });
        a.apk = Some(AppApk {
            wakeups: 7.0,
            service: Vec::new(),
        });
        a.cpu = Some(AppCpu {
            user_time_ms: 1500.0,
            system_time_ms: 2500.0,
            power_ma_ms: 360_000.0,
            ..AppCpu::default()
        });
        a.network = Some(AppNetwork {
            mobile_bytes_rx: 2.0 * 1_048_576.0,
            mobile_bytes_tx: 1.0 * 1_048_576.0,
            wifi_bytes_rx: 1.0 * 1_048_576.0,
            wifi_bytes_tx: 1.0 * 1_048_576.0,
            mobile_active_time_msec: 5_000.0,
            mobile_active_count: 3.0,
            ..AppNetwork::default()
        });
        a.wifi = Some(AppWifi {
            full_wifi_lock_time_msec: 4_000.0,
            scan_time_msec: 1_500.0,
            scan_count: 2.0,
            ..AppWifi::default()
        });
        a.wakeup_alarm = vec![AppWakeupAlarm {
            name: "*walarm*:AlarmA".into(),
            count: 5,
        }];
        a.process = vec![AppProcess {
            name: "proc1".into(),
            anrs: 2.0,
            crashes: 1.0,
            ..AppProcess::default()
        }];
        a.wakelock = vec![AppWakelock {
            name: "wl1".into(),
            partial_time_msec: 60_000.0,
            partial_count: 3.0,
            partial_max_duration_msec: 30_000,
            partial_total_duration_msec: 70_000,
            ..AppWakelock::default()
        }];
        a.scheduled_job = vec![AppScheduledJob {
            name: "job1".into(),
            total_time_msec: 120_000.0,
            count: 4.0,
            ..AppScheduledJob::default()
        }];
        a.sync = vec![AppSync {
            name: "sync1".into(),
            total_time_msec: 30_000.0,
            count: 2.0,
            ..AppSync::default()
        }];
        a.sensor = vec![
            AppSensor {
                number: -10000,
                total_time_msec: 8_000.0,
                count: 3.0,
                ..AppSensor::default()
            },
            AppSensor {
                number: 42,
                total_time_msec: 9_000.0,
                count: 9.0,
                ..AppSensor::default()
            },
        ];
        a.camera = Some(AppCamera {
            total_time_msec: 6_000.0,
            count: 2.0,
        });
        a.flashlight = Some(AppFlashlight {
            total_time_msec: 1_000.0,
            count: 1.0,
        });
        a.vibrator = Some(AppVibrator {
            total_time_msec: 500.0,
            count: 2.0,
        });
        a.foreground = Some(AppForeground {
            total_time_msec: 700.0,
            count: 1.0,
        });
        a.state_time = Some(AppStateTime {
            foreground_time_msec: 10_000.0,
            active_time_msec: 0.0,
            cached_time_msec: 5_000.0,
            top_time_msec: 100_000,
            foreground_service_time_msec: 50_000,
            top_sleeping_time_msec: 25_000,
            background_time_msec: 20_000,
        });
        a
    }

    fn app2_zeroish() -> BhApp {
        let mut a = BhApp::default();
        a.uid = 10002;
        a.display_name = "com.example.zero".into();
        a.network = Some(AppNetwork {
            mobile_bytes_rx: 0.001,
            mobile_active_time_msec: 0.001,
            mobile_active_count: 0.0,
            ..AppNetwork::default()
        });
        a.process = vec![AppProcess {
            name: "proc-zero".into(),
            anrs: 0.0,
            crashes: 0.0,
            ..AppProcess::default()
        }];
        a.wifi = Some(AppWifi {
            full_wifi_lock_time_msec: 0.0,
            scan_time_msec: 0.0,
            scan_count: 0.0,
            ..AppWifi::default()
        });
        a.camera = Some(AppCamera {
            total_time_msec: 0.0,
            count: 0.0,
        });
        a.flashlight = Some(AppFlashlight {
            total_time_msec: 0.0,
            count: 0.0,
        });
        a.sensor = vec![AppSensor {
            number: 42,
            total_time_msec: 500.0,
            count: 1.0,
            ..AppSensor::default()
        }];
        a.state_time = Some(AppStateTime::default());
        a.wakeup_alarm = vec![AppWakeupAlarm {
            name: "*walarm*:Zero".into(),
            count: 0,
        }];
        a
    }

    fn app3() -> BhApp {
        let mut a = BhApp::default();
        a.uid = 10003;
        a.display_name = "com.example.other".into();
        a.power_use_item = Some(AppPowerUseItem {
            computed_power_mah: 40.0,
        });
        a.apk = Some(AppApk {
            wakeups: 2.5,
            service: Vec::new(),
        });
        a
    }

    fn base_model() -> BhCheckinModel {
        let mut m = BhCheckinModel::default();
        m.report_version = 36;
        m.device = "cheetah".into();
        m.power_use_summary = PowerUseSummary {
            battery_capacity_mah: 1000.0,
            computed_power_mah: 1000.0,
            min_drained_power_mah: 90.0,
            max_drained_power_mah: 110.0,
        };
        let mut sys = BhSystem::default();
        sys.battery = Some(Battery {
            battery_realtime_msec: 3_600_000.0,
            battery_uptime_msec: 3_000_000.0,
            screen_off_realtime_msec: 3_000_000.0,
            screen_off_uptime_msec: 1_800_000.0,
            ..Battery::default()
        });
        sys.battery_discharge = Some(BatteryDischarge {
            screen_on: 4.0,
            screen_off: 20.0,
            ..BatteryDischarge::default()
        });
        sys.misc = Some(Misc {
            screen_on_time_msec: 600_000.0,
            partial_wakelock_time_msec: 300_000.0,
            full_wakelock_time_msec: 60_000.0,
            mobile_active_time_msec: 120_000.0,
            phone_on_time_msec: 30_000.0,
            interactive_time_msec: 90_000.0,
            device_idle_mode_enabled_time_msec: 1_000_000.0,
            device_idling_time_msec: 1_200_000.0,
            wifi_on_time_msec: 2_000_000.0,
            bluetooth_on_time_msec: 10_000.0,
            low_power_mode_enabled_time_msec: 20_000.0,
            connectivity_changes: 5.0,
            ..Misc::default()
        });
        sys.signal_scanning_time = Some(SignalScanningTime { time_msec: 5_000.0 });
        sys.global_network = Some(GlobalNetwork {
            mobile_bytes_rx: 1_048_576.0,
            mobile_bytes_tx: 1_048_576.0,
            wifi_bytes_rx: 2.0 * 1_048_576.0,
            wifi_bytes_tx: 1.0 * 1_048_576.0,
            ..GlobalNetwork::default()
        });
        sys.global_wifi = Some(GlobalWifi {
            wifi_idle_time_msec: 1_000.0,
            wifi_rx_time_msec: 200.0,
            wifi_tx_time_msec: 300.0,
            wifi_power_mah: 40.0,
            ..GlobalWifi::default()
        });
        sys.global_bluetooth = Some(GlobalBluetooth {
            bluetooth_idle_time_msec: 500.0,
            bluetooth_rx_time_msec: 100.0,
            bluetooth_tx_time_msec: 50.0,
            bluetooth_power_mah: 30.0,
        });
        sys.global_wifi_controller = Some(ControllerActivity {
            idle_time_msec: 2_000,
            rx_time_msec: 500,
            power_mah: 40,
            tx: vec![
                TxLevel {
                    level: 0,
                    time_msec: 200,
                },
                TxLevel {
                    level: 1,
                    time_msec: 100,
                },
            ],
        });
        sys.global_modem_controller = Some(ControllerActivity {
            idle_time_msec: 3_000,
            rx_time_msec: 4_000,
            power_mah: 200,
            tx: vec![TxLevel {
                level: 0,
                time_msec: 1_000,
            }],
        });
        sys.global_bluetooth_controller = Some(ControllerActivity {
            idle_time_msec: 400,
            rx_time_msec: 100,
            power_mah: 10,
            tx: vec![TxLevel {
                level: 0,
                time_msec: 50,
            }],
        });
        sys.kernel_wakelock = vec![
            KernelWakelock {
                name: "PowerManagerService.WakeLocks".into(),
                time_msec: 9_999.0,
                count: 99.0,
                ..KernelWakelock::default()
            },
            KernelWakelock {
                name: "wake_a".into(),
                time_msec: 12_000.0,
                count: 4.0,
                ..KernelWakelock::default()
            },
            KernelWakelock {
                name: "wake_b".into(),
                time_msec: 3_000.0,
                count: 2.0,
                ..KernelWakelock::default()
            },
            KernelWakelock {
                name: "tiny".into(),
                time_msec: 0.005,
                count: 1.0,
                ..KernelWakelock::default()
            },
        ];
        sys.wakeup_reason = vec![
            WakeupReason {
                name: "wr_b".into(),
                time_msec: 2_000.0,
                count: 2.0,
            },
            WakeupReason {
                name: "wr_a".into(),
                time_msec: 4_000.0,
                count: 2.0,
            },
        ];
        sys.power_use_item = vec![
            SystemPowerUseItem {
                name: 5,
                computed_power_mah: 400.0,
                modern_name: None,
            },
            SystemPowerUseItem {
                name: 6,
                computed_power_mah: 260.0,
                modern_name: None,
            },
            SystemPowerUseItem {
                name: 9,
                computed_power_mah: 0.2,
                modern_name: None,
            },
            SystemPowerUseItem {
                name: 8,
                computed_power_mah: 0.2,
                modern_name: None,
            },
        ];
        m.system = sys;
        m.apps = vec![app1(), app2_zeroish(), app3()];
        m
    }

    fn section<'a>(d: &'a BhSystemData, id: &str) -> &'a BhSection {
        d.sections
            .iter()
            .find(|s| s.id == id)
            .unwrap_or_else(|| panic!("missing section {id}"))
    }

    fn table<'a>(d: &'a BhSystemData, id: &str, ti: usize) -> &'a BhTable {
        &section(d, id).tables[ti]
    }

    fn agg_pairs(d: &BhSystemData) -> Vec<(String, String)> {
        table(d, "aggregated-checkin", 0)
            .rows
            .iter()
            .map(|r: &BhRow| (r.cells[0].clone(), r.cells[1].clone()))
            .collect()
    }

    fn agg_value<'a>(pairs: &'a [(String, String)], label: &str) -> &'a str {
        pairs
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, v)| v.as_str())
            .unwrap_or_else(|| panic!("missing agg row {label}"))
    }

    #[test]
    fn all_twenty_sections_and_aggregated_rows() {
        let m = base_model();
        let d = build_system_data(&m, true);

        assert_eq!(d.realtime_text, "1h0m0s");
        assert_eq!(d.sections.len(), 20);
        let ids: Vec<&str> = d.sections.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ALL_SECTION_IDS);
        assert_eq!(d.sidebar.len(), 20);
        for (item, sec) in d.sidebar.iter().zip(d.sections.iter()) {
            assert_eq!(item.section_id, sec.id);
        }
        assert_eq!(d.sidebar[1].text, "");
        assert!(!d.sidebar[1].visible);
        assert_eq!(d.sidebar[2].text, "Device's Power Estimates");
        assert!(d.sidebar[2].visible);

        let inline_ids: Vec<&str> = d
            .sections
            .iter()
            .filter(|s| s.kind == BhSectionKind::Inline)
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(inline_ids, INLINE_IDS);

        let pairs = agg_pairs(&d);
        assert_eq!(pairs.len(), 35);
        assert_eq!(
            agg_value(&pairs, "Screen Off Discharge Rate (%/hr)"),
            "24.00  (Discharged: 20%)"
        );
        assert_eq!(
            agg_value(&pairs, "Screen On Discharge Rate (%/hr)"),
            "24.00  (Discharged: 4%)"
        );
        assert_eq!(agg_value(&pairs, "Screen On Time"), "10m0s");
        assert_eq!(agg_value(&pairs, "Screen Off Uptime"), "30m0s");
        assert_eq!(agg_value(&pairs, "Userspace Wakelock Time"), "5m0s");
        assert_eq!(agg_value(&pairs, "Sync Activity"), "30s (2 times)");
        assert_eq!(agg_value(&pairs, "JobScheduler Activity"), "2m0s (4 times)");
        assert_eq!(agg_value(&pairs, "App Wakeup Alarms"), "9.5 times");
        assert_eq!(
            agg_value(&pairs, "CPU Usage"),
            "1.5s user time, 2.5s system time"
        );
        assert_eq!(agg_value(&pairs, "Kernel Overhead Time"), "25m0s");
        assert_eq!(agg_value(&pairs, "Kernel Wakelocks"), "15s (6 times)");
        assert_eq!(agg_value(&pairs, "Wakeup Reasons"), "6s (4 times)");
        assert_eq!(agg_value(&pairs, "Mobile KBs/hr"), "2048.00");
        assert_eq!(agg_value(&pairs, "WiFi KBs/hr"), "3072.00");
        assert_eq!(
            agg_value(&pairs, "Total WiFi Scan Activity"),
            "1.5s (2 times)"
        );
        assert_eq!(agg_value(&pairs, "Total WiFi Full Lock Activity"), "4s");
        assert_eq!(agg_value(&pairs, "Mobile Active Time"), "2m0s");
        assert_eq!(agg_value(&pairs, "Signal Scanning Time"), "5s");
        assert_eq!(agg_value(&pairs, "Full Wakelock Time"), "1m0s");
        assert_eq!(agg_value(&pairs, "Interactive Time"), "1m30s");
        assert_eq!(agg_value(&pairs, "Phone Call Time"), "30s");
        assert_eq!(agg_value(&pairs, "Device Idle Mode Enabled Time"), "16m40s");
        assert_eq!(agg_value(&pairs, "Device Idling Time"), "20m0s");
        assert_eq!(agg_value(&pairs, "Total GPS Use"), "8s (3 times)");
        assert_eq!(
            agg_value(&pairs, "Wifi Power Usage"),
            "4.00%/hr, 4.00% total"
        );
        assert_eq!(agg_value(&pairs, "Wifi Transfer Time"), "800ms");
        assert_eq!(agg_value(&pairs, "Wifi Idle Time"), "2s");
        assert_eq!(
            agg_value(&pairs, "Bluetooth Power Usage"),
            "1.00%/hr, 1.00% total"
        );
        assert_eq!(agg_value(&pairs, "Bluetooth Transfer Time"), "150ms");
        assert_eq!(agg_value(&pairs, "Bluetooth Idle Time"), "400ms");
        assert_eq!(agg_value(&pairs, "Camera Use"), "6s (2 times)");
        assert_eq!(agg_value(&pairs, "Flashlight Time"), "1s (1 times)");
        assert_eq!(
            agg_value(&pairs, "Modem Power Usage"),
            "20.00%/hr, 20.00% total"
        );
        assert_eq!(agg_value(&pairs, "Modem Transfer Time"), "5s");
        assert_eq!(agg_value(&pairs, "Modem Idle Time"), "3s");

        let agg_t = table(&d, "aggregated-checkin", 0);
        assert!(agg_t.no_paging && agg_t.no_ordering && agg_t.no_searching && agg_t.no_info);
        assert!(agg_t.hide_zero_col1);
        assert_eq!(agg_t.id, "checkin");
        let jump = &agg_t.rows[4];
        assert_eq!(jump.row_class, "row-clickable table-jump");
        assert_eq!(jump.data_jump, "#userspace-wakelocks");
        assert_eq!(agg_t.rows[0].row_class, "");
    }

    #[test]
    fn optional_sections_tables_and_filters() {
        let m = base_model();
        let d = build_system_data(&m, true);

        // device-power-estimates: OVERCOUNTED/UNACCOUNTED forced first.
        let dp = table(&d, "device-power-estimates", 0);
        let dp_names: Vec<&str> = dp.rows.iter().map(|r| r.cells[1].as_str()).collect();
        assert_eq!(dp_names.len(), 5);
        assert!(dp_names[..2].contains(&"OVERCOUNTED"));
        assert!(dp_names[..2].contains(&"UNACCOUNTED"));
        assert_eq!(dp_names[2], "SCREEN");
        assert_eq!(dp_names[3], "com.example.app");
        assert_eq!(dp_names[4], "com.example.other");
        assert_eq!(dp.rows[2].cells[3], "40.00%");
        assert_eq!(dp.rows[3].cells[3], "20.00%");
        assert_eq!(dp.headers.len(), 4);
        assert_eq!(dp.col_widths, vec!["5%", "45%", "10%", "40%"]);

        // userspace-wakelocks
        let uw = table(&d, "userspace-wakelocks", 0);
        assert_eq!(uw.headers[5], "Total Duration");
        assert_eq!(uw.rows.len(), 1);
        assert_eq!(
            uw.rows[0].cells,
            vec![
                "0",
                "com.example.app : wl1",
                "10001",
                "1m0s",
                "3",
                "1m10s",
                "3"
            ]
        );
        assert_eq!(
            uw.rows[0].titles[5],
            "Longest individual wakelock duration: 30s"
        );
        assert_eq!(uw.norm_kinds, vec![0, 0, 0, 1, 2, 0, 0]);

        // syncmanager-syncs
        let sy = table(&d, "syncmanager-syncs", 0);
        assert_eq!(
            sy.headers,
            vec![
                "Ranking",
                "Name",
                "Uid",
                "Duration / Hr",
                "Count / Hr",
                "Total Duration",
                "Total Count"
            ]
        );
        assert_eq!(
            sy.col_widths,
            vec!["5%", "45%", "10%", "10%", "10%", "10%", "10%"]
        );
        assert_eq!(sy.norm_kinds, vec![0, 0, 0, 1, 2, 0, 0]);
        assert_eq!(sy.rows.len(), 1);
        assert_eq!(
            sy.rows[0].cells,
            vec![
                "0",
                "com.example.app : sync1",
                "10001",
                "30s",
                "2",
                "30s",
                "2"
            ]
        );

        // jobscheduler-jobs
        let jb = table(&d, "jobscheduler-jobs", 0);
        assert_eq!(
            jb.classes,
            vec!["to-datatable", "to-highlight", "to-highlight-cell-only"]
        );
        assert_eq!(
            jb.rows[0].cells,
            vec![
                "0",
                "com.example.app : job1",
                "10001",
                "2m0s",
                "4",
                "2m0s",
                "4"
            ]
        );

        // cpu-use
        let cpu = table(&d, "cpu-use", 0);
        assert_eq!(
            cpu.rows[0].cells,
            vec![
                "0",
                "com.example.app",
                "10001",
                "1.5s",
                "2.5s",
                "0.01%",
                "1.5s",
                "2.5s",
                "0.01%"
            ]
        );
        assert_eq!(cpu.headers[8], "Battery Use");
        assert_eq!(
            cpu.header_titles[8],
            "Device estimated battery use due to CPU usage"
        );
        assert_eq!(cpu.norm_kinds, vec![0, 0, 0, 1, 1, 3, 0, 0, 0]);

        // mobile-active (tiny 0.001ms row from app2 filtered out)
        let ma = table(&d, "mobile-active", 0);
        assert_eq!(ma.rows.len(), 1);
        assert_eq!(
            ma.rows[0].cells,
            vec!["0", "com.example.app", "10001", "5s", "3", "5s", "3"]
        );
        assert_eq!(ma.headers[5], "Total Duration");
        assert_eq!(ma.headers[6], "Count");

        // mobile-traffic
        let mt = table(&d, "mobile-traffic", 0);
        assert_eq!(
            mt.headers,
            vec!["Ranking", "Name", "Uid", "MB / Hr", "Total MB"]
        );
        assert_eq!(mt.col_widths, vec!["5%", "45%", "8%", "21%", "21%"]);
        assert_eq!(mt.norm_kinds, vec![0, 0, 0, 2, 0]);
        assert_eq!(mt.rows.len(), 1);
        assert_eq!(
            mt.rows[0].cells,
            vec!["0", "com.example.app", "10001", "3.00", "3.00"]
        );

        // wifi-scan-activity
        let ws = table(&d, "wifi-scan-activity", 0);
        assert_eq!(ws.rows.len(), 1);
        assert_eq!(
            ws.rows[0].cells,
            vec!["0", "com.example.app", "10001", "1.5s", "2", "1.5s", "2"]
        );

        // wifi-full-activity: 5 headers, 6 col widths (official quirk)
        let wf = table(&d, "wifi-full-activity", 0);
        assert_eq!(
            wf.headers,
            vec!["Ranking", "Name", "Uid", "Duration / Hr", "Duration"]
        );
        assert_eq!(wf.col_widths, vec!["5%", "45%", "10%", "10%", "10%", "10%"]);
        assert_eq!(wf.norm_kinds, vec![0, 0, 0, 1, 0]);
        assert_eq!(wf.rows.len(), 1);
        assert_eq!(
            wf.rows[0].cells,
            vec!["0", "com.example.app", "10001", "4s", "4s"]
        );

        // wifi-traffic
        let wt = table(&d, "wifi-traffic", 0);
        assert_eq!(wt.rows.len(), 1);
        assert_eq!(
            wt.rows[0].cells,
            vec!["0", "com.example.app", "10001", "2.00", "2.00"]
        );

        // kernel-wakesources
        let kw = table(&d, "kernel-wakesources", 0);
        assert_eq!(kw.rows.len(), 2);
        assert_eq!(
            kw.rows[0].cells,
            vec!["0", "wake_a", "12s", "4", "12s", "4"]
        );
        assert_eq!(kw.rows[1].cells, vec!["1", "wake_b", "3s", "2", "3s", "2"]);
        assert_eq!(kw.headers.len(), 6);

        // kernel-reasons (with history)
        let kr = table(&d, "kernel-reasons", 0);
        assert_eq!(kr.id, "kernel-wakeup-reasons");
        assert_eq!(kr.headers.len(), 7);
        assert_eq!(kr.rows.len(), 2);
        assert_eq!(
            kr.rows[0].cells,
            vec!["0", "wr_a", "4s", "2", "4s", "2", ""]
        );
        assert_eq!(
            kr.rows[1].cells,
            vec!["1", "wr_b", "2s", "2", "2s", "2", ""]
        );
        assert_eq!(kr.rows[0].hist_cols, vec![6]);

        // wakeups: breakdown + default
        let wu0 = table(&d, "wakeups", 0);
        let wu1 = table(&d, "wakeups", 1);
        assert_eq!(wu0.container_id, "wakeup-breakdown");
        assert!(wu0.initially_hidden);
        assert_eq!(wu0.header_tags, vec!["th", "th", "td", "th", "th"]);
        assert_eq!(
            wu0.rows[0].cells,
            vec![
                "0",
                "com.example.app : *walarm*:AlarmA",
                "10001",
                "5.00",
                "5"
            ]
        );
        assert_eq!(wu1.container_id, "wakeup-no-breakdown");
        assert!(!wu1.initially_hidden);
        assert_eq!(wu1.rows.len(), 2);
        assert_eq!(
            wu1.rows[0].cells,
            vec!["0", "com.example.app", "10001", "7.00", "7"]
        );
        assert_eq!(
            wu1.rows[1].cells,
            vec!["1", "com.example.other", "10003", "2.50", "2.5"]
        );
        assert_eq!(section(&d, "wakeups").mode, "wakeup-toggle");

        // anr-crash (no uid column)
        let anr = table(&d, "anr-crash", 0);
        assert_eq!(
            anr.headers,
            vec![
                "Ranking",
                "Name (App Name : Process Name)",
                "ANRs",
                "Crashes"
            ]
        );
        assert_eq!(anr.rows.len(), 1);
        assert_eq!(
            anr.rows[0].cells,
            vec!["0", "com.example.app : proc1", "2", "1"]
        );

        // gps-use
        let gps = table(&d, "gps-use", 0);
        assert_eq!(gps.rows.len(), 1);
        assert_eq!(
            gps.rows[0].cells,
            vec!["0", "com.example.app", "10001", "8s", "3", "8s", "3"]
        );
        assert_eq!(gps.headers[5], "Duration");
        assert_eq!(gps.headers[6], "Count");

        // camera-use / flashlight-use
        let cam = table(&d, "camera-use", 0);
        assert_eq!(cam.rows.len(), 1);
        assert_eq!(
            cam.rows[0].cells,
            vec!["0", "com.example.app", "10001", "6s", "2", "6s", "2"]
        );
        let fla = table(&d, "flashlight-use", 0);
        assert_eq!(fla.rows.len(), 1);
        assert_eq!(
            fla.rows[0].cells,
            vec!["0", "com.example.app", "10001", "1s", "1", "1s", "1"]
        );

        // app-states
        let st = table(&d, "app-states", 0);
        assert_eq!(st.rows.len(), 1);
        assert_eq!(
            st.rows[0].cells,
            vec![
                "com.example.app",
                "10001",
                "1m40s",
                "50s",
                "25s",
                "10s",
                "20s",
                "5s"
            ]
        );
        assert_eq!(
            st.rows[0].titles,
            vec![
                "",
                "",
                "1m40s total",
                "50s total",
                "25s total",
                "10s total",
                "20s total",
                "5s total"
            ]
        );
        assert_eq!(st.norm_kinds, vec![0, 0, 1, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn report_version_11_branch() {
        let mut m = base_model();
        m.report_version = 11;
        let d = build_system_data(&m, false);
        let pairs = agg_pairs(&d);
        assert_eq!(pairs.len(), 24);
        assert!(pairs.iter().all(|(l, _)| !l.starts_with("Wifi Power")
            && !l.starts_with("Bluetooth Power")
            && !l.starts_with("Modem")));

        // wifi-scan-activity rv<12: no Count columns, 5 headers, 20%/20% widths.
        let ws = table(&d, "wifi-scan-activity", 0);
        assert_eq!(
            ws.headers,
            vec!["Ranking", "Name", "Uid", "Duration / Hr", "Duration"]
        );
        assert_eq!(ws.col_widths, vec!["3%", "50%", "7%", "20%", "20%"]);
        assert_eq!(ws.norm_kinds, vec![0, 0, 0, 1, 0]);
        assert_eq!(
            ws.rows[0].cells,
            vec!["0", "com.example.app", "10001", "1.5s", "1.5s"]
        );
        assert_eq!(ws.header_classes, vec!["", "", "", "duration", "duration"]);

        // app-states is only populated for rv>=17.
        assert!(!d.sections.iter().any(|s| s.id == "app-states"));
    }

    #[test]
    fn report_version_15_uses_global_fields_and_no_modem() {
        let mut m = base_model();
        m.report_version = 15;
        let d = build_system_data(&m, false);
        let pairs = agg_pairs(&d);
        assert_eq!(pairs.len(), 32);
        assert!(pairs.iter().all(|(l, _)| !l.starts_with("Modem")));
        // rv<17 uses GlobalWifi/GlobalBluetooth, not the controllers.
        assert_eq!(
            agg_value(&pairs, "Wifi Power Usage"),
            "4.00%/hr, 4.00% total"
        );
        assert_eq!(agg_value(&pairs, "Wifi Transfer Time"), "500ms");
        assert_eq!(agg_value(&pairs, "Wifi Idle Time"), "1s");
        assert_eq!(
            agg_value(&pairs, "Bluetooth Power Usage"),
            "3.00%/hr, 3.00% total"
        );
        assert_eq!(agg_value(&pairs, "Bluetooth Transfer Time"), "150ms");
        assert_eq!(agg_value(&pairs, "Bluetooth Idle Time"), "500ms");
        // app-states exists only for rv>=17
        assert!(!d.sections.iter().any(|s| s.id == "app-states"));
    }

    #[test]
    fn userspace_rv20_vs_rv21_titles_and_values() {
        let mut m = base_model();
        m.report_version = 20;
        m.apps[0].wakelock[0].partial_time_msec = 20_000.0;
        let d20 = build_system_data(&m, true);
        let t20 = table(&d20, "userspace-wakelocks", 0);
        assert_eq!(t20.headers[5], "Minimum Total Duration");
        assert_eq!(
            t20.header_titles[5],
            "When wakelocks are held at the same time, the time is split evenly between them, so the time shown here is a lower bound of the total duration the named wakelock was held for."
        );
        assert_eq!(t20.rows[0].cells[5], "30s");
        assert_eq!(
            t20.rows[0].titles[5],
            "Longest individual wakelock duration: 30s"
        );

        m.report_version = 21;
        let d21 = build_system_data(&m, true);
        let t21 = table(&d21, "userspace-wakelocks", 0);
        assert_eq!(t21.headers[5], "Total Duration");
        assert_eq!(
            t21.header_titles[5],
            "The total time this wake lock was held by the app."
        );
        assert_eq!(t21.rows[0].cells[5], "1m10s");
        assert_eq!(
            t21.rows[0].titles[5],
            "Longest individual wakelock duration: 30s"
        );

        // rv19: no cell title, minimum-duration fallback (max is not populated).
        m.report_version = 19;
        let d19 = build_system_data(&m, true);
        let t19 = table(&d19, "userspace-wakelocks", 0);
        assert_eq!(t19.headers[5], "Minimum Total Duration");
        assert_eq!(t19.rows[0].cells[5], "20s");
        assert!(t19.rows[0].titles.is_empty());
    }

    #[test]
    fn modem_power_row_requires_nonzero_points() {
        let mut m = base_model();
        m.report_version = 36;
        if let Some(c) = m.system.global_modem_controller.as_mut() {
            c.power_mah = 0;
        }
        let d = build_system_data(&m, true);
        let pairs = agg_pairs(&d);
        assert_eq!(pairs.len(), 34);
        assert!(!pairs.iter().any(|(l, _)| l == "Modem Power Usage"));
        assert_eq!(agg_value(&pairs, "Modem Transfer Time"), "5s");
        assert_eq!(agg_value(&pairs, "Modem Idle Time"), "3s");
    }

    #[test]
    fn kernel_reasons_history_branch() {
        let m = base_model();
        let d = build_system_data(&m, false);
        let t = table(&d, "kernel-reasons", 0);
        assert_eq!(t.headers.len(), 6);
        assert_eq!(
            t.col_widths,
            vec!["5%", "45%", "12.5%", "12.5%", "12.5%", "12.5%"]
        );
        assert!(t.header_titles.iter().all(|x| x.is_empty()));
        assert_eq!(t.rows[0].cells.len(), 6);
        assert!(t.rows[0].hist_cols.is_empty());

        let d = build_system_data(&m, true);
        let t = table(&d, "kernel-reasons", 0);
        assert_eq!(t.headers.len(), 7);
        assert_eq!(t.headers[6], "Show Count vs Time");
        assert_eq!(
            t.header_titles[6],
            "Opens histogram of count vs time for the wakeup reason"
        );
        assert_eq!(
            t.col_widths,
            vec!["5%", "45%", "10%", "10%", "10%", "10%", "10%"]
        );
        assert_eq!(t.rows[0].hist_cols, vec![6]);
    }

    #[test]
    fn wakeups_breakdown_condition() {
        let mut m = base_model();
        for app in &mut m.apps {
            app.wakeup_alarm.clear();
        }
        let d = build_system_data(&m, true);
        let sec = section(&d, "wakeups");
        assert_eq!(sec.tables.len(), 1);
        assert_eq!(sec.tables[0].container_id, "wakeup-no-breakdown");
        assert!(!sec.tables[0].initially_hidden);
        assert_eq!(sec.tables[0].rows.len(), 2);

        // wua present but apk.wakeups empty -> section absent.
        let mut m = base_model();
        for app in &mut m.apps {
            app.apk = None;
        }
        let d = build_system_data(&m, true);
        assert!(!d.sections.iter().any(|s| s.id == "wakeups"));
    }

    #[test]
    fn deterministic_output_on_repeated_calls() {
        let m = base_model();
        let a = build_system_data(&m, true);
        let b = build_system_data(&m, true);
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
    }

    #[test]
    fn corrected_rate_columns_use_the_common_realtime_denominator() {
        let mut m = base_model();
        m.system.battery.as_mut().unwrap().battery_realtime_msec = 7_200_000.0;
        let legacy = build_system_data(&m, true);
        let corrected = build_system_data_corrected(&m, true);
        assert_eq!(
            table(&legacy, "userspace-wakelocks", 0).rows[0].cells[3],
            "1m0s"
        );
        let uw = &table(&corrected, "userspace-wakelocks", 0).rows[0].cells;
        assert_eq!(&uw[3..], ["35s", "1.5", "1m10s", "3"]);
        assert_eq!(
            table(&corrected, "jobscheduler-jobs", 0).rows[0].cells[3],
            "1m0s"
        );
        assert_eq!(
            table(&corrected, "kernel-wakesources", 0).rows[0].cells[2],
            "6s"
        );
        assert_eq!(
            table(&corrected, "kernel-reasons", 0).rows[0].cells[2],
            "2s"
        );
        assert_eq!(
            table(&corrected, "mobile-traffic", 0).rows[0].cells[3],
            "1.50"
        );
        assert_eq!(
            table(&corrected, "mobile-traffic", 0).rows[0].cells[4],
            "3.00"
        );
        assert_eq!(
            table(&corrected, "app-states", 0).rows[0].titles[2],
            "1m40s total"
        );
    }

    #[test]
    fn corrected_rate_columns_mark_missing_denominator_and_cpu_power_unavailable() {
        let mut m = base_model();
        m.system.battery.as_mut().unwrap().battery_realtime_msec = 0.0;
        m.apps[0].cpu.as_mut().unwrap().power_ma_ms = 0.0;
        m.apps[0].cpu.as_mut().unwrap().power_ma_ms_present = false;
        let corrected = build_system_data_corrected(&m, true);
        let uw = &table(&corrected, "userspace-wakelocks", 0).rows[0].cells;
        assert_eq!(&uw[3..], ["N/A", "N/A", "1m10s", "3"]);
        let cpu = &table(&corrected, "cpu-use", 0).rows[0].cells;
        assert_eq!(&cpu[3..], ["N/A", "N/A", "N/A", "1.5s", "2.5s", "N/A"]);
    }

    #[test]
    fn modern_components_enter_and_outliers_leave_normal_percentage_ranking() {
        let mut m = base_model();
        m.system.power_use_item.push(SystemPowerUseItem {
            name: -1,
            computed_power_mah: 10.0,
            modern_name: Some("CPU".to_string()),
        });
        m.system.power_use_item.push(SystemPowerUseItem {
            name: 1,
            computed_power_mah: 369_517_575.0,
            modern_name: None,
        });
        let d = build_system_data(&m, true);
        let normal = table(&d, "device-power-estimates", 0);
        assert!(normal.rows.iter().any(|r| r.cells[1] == "CPU"));
        assert!(!normal.rows.iter().any(|r| r.cells[3].contains("4363178")));
        let anomalies = table(&d, "device-power-estimate-anomalies", 0);
        assert!(anomalies.rows.iter().any(|r| {
            r.cells[0] == "CELL" && r.cells[4].contains("源数据单位/数值异常")
        }));
    }
}
