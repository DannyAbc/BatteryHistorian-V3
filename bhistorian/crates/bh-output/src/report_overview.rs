use std::collections::BTreeMap;

use bh_record::{RecordValue, StandardRecord};

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn rv_str<'a>(rec: &'a StandardRecord, key: &str) -> Option<&'a str> {
    match rec.values.get(key) {
        Some(RecordValue::Str(s)) if !s.is_empty() => Some(s.as_str()),
        _ => None,
    }
}

fn rv_u64(rec: &StandardRecord, key: &str) -> Option<u64> {
    match rec.values.get(key) {
        Some(RecordValue::Int(i)) if *i >= 0 => Some(*i as u64),
        Some(RecordValue::Float(f)) if f.is_finite() && *f >= 0.0 => Some(*f as u64),
        _ => None,
    }
}

fn rv_f64(rec: &StandardRecord, key: &str) -> Option<f64> {
    match rec.values.get(key) {
        Some(RecordValue::Int(i)) => Some(*i as f64),
        Some(RecordValue::Float(f)) if f.is_finite() => Some(*f),
        _ => None,
    }
}

fn fmt_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn fmt_gib(kib: u64) -> String {
    format!("{:.2} GiB", kib as f64 / 1_048_576.0)
}

fn fmt_kib_cell(kib: u64) -> String {
    format!("{}（{} kB）", fmt_gib(kib), fmt_commas(kib))
}

fn quoted_parts(s: &str) -> Vec<&str> {
    s.split('"')
        .skip(1)
        .step_by(2)
        .filter(|x| !x.is_empty())
        .collect()
}

fn parse_kib_prefix(line: &str, prefix: &str) -> Option<u64> {
    let rest = line.strip_prefix(prefix)?.trim_start();
    let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    num.parse::<u64>().ok()
}

fn parse_comma_kib_after_colon(line: &str) -> Option<u64> {
    let after = line.split_once(':')?.1.trim_start();
    let digits: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u64>().ok()
    }
}

#[derive(Default)]
struct RawOverviewFields {
    dumpstate_ts: Option<String>,
    build_id_hdr: Option<String>,
    fp_hdr: Option<String>,
    bootloader_hdr: Option<String>,
    radio_hdr: Option<String>,
    sdk_hdr: Option<u64>,
    kernel_rel: Option<String>,
    ddr_desc: Option<String>,
    ufs_desc: Option<String>,
    mem_total_kib: Option<u64>,
    mem_avail_kib: Option<u64>,
    mem_free_kib: Option<u64>,
    swap_total_kib: Option<u64>,
    sum_used_ram_kib: Option<u64>,
    sum_free_ram_kib: Option<u64>,
    batt_health: Option<u64>,
    batt_level: Option<u64>,
    batt_scale: Option<u64>,
    batt_mv: Option<u64>,
    batt_temp10: Option<i64>,
    batt_tech: Option<String>,
    batt_status: Option<u64>,
    batt_usb: bool,
    batt_ac: bool,
    batt_wless: bool,
    batt_charge_uah: Option<u64>,
    batt_cycle: Option<u64>,
    data_total_kib: Option<u64>,
    data_used_kib: Option<u64>,
    data_avail_kib: Option<u64>,
    data_use_pct: Option<u64>,
}

fn trim_nonempty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn trim_quotes(s: &str) -> Option<String> {
    let t = s.trim().trim_matches('\'');
    trim_nonempty(t)
}

fn kernel_token(s: &str) -> Option<String> {
    let p = s.find("Linux version ")?;
    let after = &s[p + "Linux version ".len()..];
    after.split_whitespace().next().and_then(trim_nonempty)
}

fn scan_raw(text: &str) -> (RawOverviewFields, BTreeMap<String, String>) {
    let mut out = RawOverviewFields::default();
    let mut props: BTreeMap<String, String> = BTreeMap::new();
    let mut in_batt_svc = false;
    let mut in_df = false;

    for (idx, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        let trimmed = line.trim();

        if idx < 300 {
            if out.dumpstate_ts.is_none() {
                if let Some(v) = line.strip_prefix("== dumpstate:") {
                    out.dumpstate_ts = trim_nonempty(v);
                }
            }
            if out.build_id_hdr.is_none() {
                if let Some(v) = line.strip_prefix("Build: ") {
                    out.build_id_hdr = trim_nonempty(v);
                }
            }
            if out.fp_hdr.is_none() {
                if let Some(v) = line.strip_prefix("Build fingerprint:") {
                    out.fp_hdr = trim_quotes(v);
                }
            }
            if out.bootloader_hdr.is_none() {
                if let Some(v) = line.strip_prefix("Bootloader: ") {
                    out.bootloader_hdr = trim_nonempty(v);
                }
            }
            if out.radio_hdr.is_none() {
                if let Some(v) = line.strip_prefix("Radio: ") {
                    let t = v.trim().trim_matches(',').trim();
                    if !t.is_empty() {
                        out.radio_hdr = Some(t.to_string());
                    }
                }
            }
            if out.sdk_hdr.is_none() {
                if let Some(v) = line.strip_prefix("Android SDK version:") {
                    out.sdk_hdr = v.trim().parse::<u64>().ok().filter(|n| *n > 0);
                }
            }
            if out.kernel_rel.is_none() && line.starts_with("Kernel: ") {
                out.kernel_rel = kernel_token(line);
            }
        }
        if out.kernel_rel.is_none() && line.starts_with("Linux version ") {
            out.kernel_rel = kernel_token(line);
        }

        if let Some(body) = line.strip_prefix('[') {
            if let Some(cb) = body.find(']') {
                let key = &body[..cb];
                let after = &body[cb + 1..];
                if after.starts_with(": [") && after.ends_with(']') {
                    let val = &after[3..after.len() - 1];
                    if !val.is_empty()
                        && matches!(
                            key,
                            "ro.product.model"
                                | "ro.product.brand"
                                | "ro.product.name"
                                | "ro.product.device"
                                | "ro.build.version.release"
                                | "ro.build.version.sdk"
                                | "ro.build.version.incremental"
                                | "ro.build.version.security_patch"
                                | "ro.build.display.id"
                                | "ro.build.type"
                                | "ro.build.tags"
                                | "ro.build.fingerprint"
                                | "ro.bootloader"
                                | "ro.product.cpu.abi"
                                | "persist.sys.timezone"
                                | "persist.sys.locale"
                                | "vendor.smc.sohUxTitle"
                        )
                    {
                        props.insert(key.to_string(), val.to_string());
                    }
                }
            }
        }

        if out.ddr_desc.is_none() && line.starts_with("androidboot.hardware.ddr") {
            if let Some(eq) = line.find('=') {
                let parts = quoted_parts(&line[eq + 1..]);
                if !parts.is_empty() {
                    let mut v = parts[0].to_string();
                    if parts.len() > 2 {
                        v.push_str(" · ");
                        v.push_str(parts[2]);
                    }
                    if parts.len() > 1 {
                        v.push('（');
                        v.push_str(parts[1]);
                        v.push('）');
                    }
                    out.ddr_desc = Some(v);
                }
            }
        }
        if out.ufs_desc.is_none() && line.starts_with("androidboot.hardware.ufs") {
            if let Some(eq) = line.find('=') {
                let parts = quoted_parts(&line[eq + 1..]);
                if !parts.is_empty() {
                    let mut v = parts[0].to_string();
                    if parts.len() > 1 {
                        v.push('（');
                        v.push_str(parts[1]);
                        v.push('）');
                    }
                    out.ufs_desc = Some(v);
                }
            }
        }

        if out.mem_total_kib.is_none() {
            out.mem_total_kib = parse_kib_prefix(trimmed, "MemTotal:");
        }
        if out.mem_avail_kib.is_none() {
            out.mem_avail_kib = parse_kib_prefix(trimmed, "MemAvailable:");
        }
        if out.mem_free_kib.is_none() {
            out.mem_free_kib = parse_kib_prefix(trimmed, "MemFree:");
        }
        if out.swap_total_kib.is_none() {
            out.swap_total_kib = parse_kib_prefix(trimmed, "SwapTotal:");
        }
        if trimmed.starts_with("Used RAM:") {
            if let Some(v) = parse_comma_kib_after_colon(trimmed) {
                out.sum_used_ram_kib = Some(v);
            }
        }
        if trimmed.starts_with("Free RAM:") {
            if let Some(v) = parse_comma_kib_after_colon(trimmed) {
                out.sum_free_ram_kib = Some(v);
            }
        }

        if line.starts_with("DUMP OF SERVICE battery:") {
            in_batt_svc = true;
            continue;
        }
        if in_batt_svc
            && ((trimmed.starts_with("DUMP OF SERVICE ") && trimmed != "DUMP OF SERVICE battery:")
                || trimmed.starts_with("--------- "))
        {
            in_batt_svc = false;
        }
        if in_batt_svc {
            if let Some((k, v)) = trimmed.split_once(':') {
                let vt = v.trim();
                match k.trim() {
                    "health" if out.batt_health.is_none() => {
                        out.batt_health = vt.parse::<u64>().ok()
                    }
                    "level" if out.batt_level.is_none() => out.batt_level = vt.parse::<u64>().ok(),
                    "scale" if out.batt_scale.is_none() => out.batt_scale = vt.parse::<u64>().ok(),
                    "voltage" if out.batt_mv.is_none() => out.batt_mv = vt.parse::<u64>().ok(),
                    "temperature" if out.batt_temp10.is_none() => {
                        out.batt_temp10 = vt.parse::<i64>().ok()
                    }
                    "technology" if out.batt_tech.is_none() => out.batt_tech = trim_nonempty(vt),
                    "status" if out.batt_status.is_none() => {
                        out.batt_status = vt.parse::<u64>().ok()
                    }
                    "Charge counter" if out.batt_charge_uah.is_none() => {
                        out.batt_charge_uah = vt.parse::<u64>().ok()
                    }
                    "USB powered" => out.batt_usb = vt == "true",
                    "AC powered" => out.batt_ac = vt == "true",
                    "Wireless powered" => out.batt_wless = vt == "true",
                    _ => {}
                }
            }
        }

        if let Some(pos) = line.find("BatteryCycleCount") {
            let tail = &line[pos + "BatteryCycleCount".len()..];
            if let Some(colon) = tail.find([':', '=']) {
                let digits: String = tail[colon + 1..]
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<u64>() {
                    out.batt_cycle = Some(n);
                }
            }
        }

        if trimmed.contains("FILESYSTEMS & FREE SPACE")
            || (trimmed.starts_with("Filesystem") && trimmed.contains("Mounted on"))
        {
            in_df = true;
            continue;
        }
        if in_df && (trimmed.starts_with("------ ") || trimmed.starts_with("--------- ")) {
            in_df = false;
        }
        if in_df && out.data_total_kib.is_none() {
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            if parts.len() >= 6 && parts[parts.len() - 1] == "/data" {
                if let (Ok(tot), Ok(used), Ok(av)) = (
                    parts[1].parse::<u64>(),
                    parts[2].parse::<u64>(),
                    parts[3].parse::<u64>(),
                ) {
                    out.data_total_kib = Some(tot);
                    out.data_used_kib = Some(used);
                    out.data_avail_kib = Some(av);
                    out.data_use_pct = parts[4].trim_end_matches('%').parse::<u64>().ok();
                }
            }
        }
    }

    (out, props)
}

fn cycle_value_after_key<'a>(line: &'a str, key: &str) -> Option<u64> {
    let tail = line.split_once(key)?.1.trim_start();
    let tail = tail
        .strip_prefix(':')
        .or_else(|| tail.strip_prefix('='))?
        .trim_start();
    let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

fn scan_v2_battery_cycle(text: Option<&str>) -> Option<u64> {
    let text = text?;
    let mut android_info = None;
    let mut battery_service = None;
    let mut miui_current = None;
    let mut miui_stats = None;
    let mut in_battery_service = false;

    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let trimmed = line.trim();
        if line.starts_with("DUMP OF SERVICE battery:") {
            in_battery_service = true;
            continue;
        }
        if in_battery_service
            && ((trimmed.starts_with("DUMP OF SERVICE ") && trimmed != "DUMP OF SERVICE battery:")
                || trimmed.starts_with("--------- "))
        {
            in_battery_service = false;
        }

        if trimmed
            .strip_prefix("BatteryCycleCount")
            .is_some_and(|tail| tail.trim_start().starts_with([':', '=']))
        {
            if let Some(value) = cycle_value_after_key(trimmed, "BatteryCycleCount") {
                android_info = Some(value);
            }
        }
        if in_battery_service {
            if let Some(separator) = trimmed.find([':', '=']) {
                let normalized: String = trimmed[..separator]
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                if matches!(
                    normalized.as_str(),
                    "batterycyclecount" | "mcyclecount" | "cyclecount"
                ) {
                    if let Some(value) = cycle_value_after_key(trimmed, &trimmed[..separator]) {
                        battery_service = Some(value);
                    }
                }
            }
        }
        if line.contains("MiuiBroadcastSend: battery current data:") {
            if let Some(value) = cycle_value_after_key(line, "batteryCycleCount") {
                miui_current = Some(value);
            }
        }
        if line.contains("MiuiBatteryStatsService:") {
            if let Some(value) = cycle_value_after_key(line, "currentCycleCount")
                .or_else(|| cycle_value_after_key(line, "mLastBatteryCycleCount"))
            {
                miui_stats = Some(value);
            }
        }
    }

    android_info
        .or(battery_service)
        .or(miui_current)
        .or(miui_stats)
}

/// 从完整 bugreport 主文本中抽取总览所需片段（头部前 300 行、getprop 键、
/// bootconfig DDR/UFS、meminfo、dumpsys battery 段、循环次数行、df 段）。
/// 结果供 `scan_raw`/`scan_v2_battery_cycle` 扫描，避免只拿到 CHECKIN 片段时
/// 设备/ROM/配置/内存/存储/循环信息全部缺失；确定性、保持原始行序。
pub fn build_overview_excerpt(text: &str) -> String {
    let mut out = String::with_capacity(64 * 1024);
    let mut in_battery_service = false;
    let mut in_df = false;
    for (idx, line) in text.lines().enumerate() {
        let raw = line.trim_end_matches('\r');
        if raw.len() > 1_000_000 {
            // CHECKIN 巨行不含总览所需字段，避免误拷贝整行。
            in_battery_service = false;
            in_df = false;
            continue;
        }
        let trimmed = raw.trim();
        let mut keep = idx < 300;

        if !keep {
            if trimmed.starts_with("[ro.")
                || trimmed.starts_with("[persist.")
                || trimmed.starts_with("[vendor.smc.soh")
            {
                if let Some(cb) = trimmed.find("]: [") {
                    keep = trimmed.ends_with(']') && cb > 1;
                }
            }
        }
        if !keep {
            keep = trimmed.starts_with("Linux version ")
                || trimmed.starts_with("Kernel: ")
                || trimmed.starts_with("androidboot.hardware.ddr")
                || trimmed.starts_with("androidboot.hardware.ufs")
                || trimmed.starts_with("MemTotal:")
                || trimmed.starts_with("MemAvailable:")
                || trimmed.starts_with("MemFree:")
                || trimmed.starts_with("SwapTotal:")
                || trimmed.starts_with("Used RAM:")
                || trimmed.starts_with("Free RAM:");
        }
        if !keep && raw.contains("BatteryCycleCount") {
            keep = true;
        }
        if !keep && raw.contains("batteryCycleCount") {
            keep = true;
        }
        if !keep && (raw.contains("currentCycleCount") || raw.contains("mLastBatteryCycleCount")) {
            keep = true;
        }

        if trimmed.starts_with("DUMP OF SERVICE battery:") {
            in_battery_service = true;
        } else if in_battery_service
            && ((trimmed.starts_with("DUMP OF SERVICE ")
                && !trimmed.starts_with("DUMP OF SERVICE battery:"))
                || trimmed.starts_with("--------- "))
        {
            in_battery_service = false;
        }
        if in_battery_service {
            keep = true;
        }

        if trimmed.contains("FILESYSTEMS & FREE SPACE")
            || (trimmed.starts_with("Filesystem") && trimmed.contains("Mounted on"))
        {
            in_df = true;
            keep = true;
        } else if in_df && (trimmed.starts_with("------ ") || trimmed.starts_with("--------- ")) {
            keep = true;
            in_df = false;
        } else if in_df {
            keep = true;
        }

        if keep {
            out.push_str(raw);
            out.push('\n');
        }
    }
    out
}

/// 从完整 bugreport 主文本中抽取 `Estimated power use (mAh):` 文本段（含 Global 与 UID
/// 子块），追加到 CHECKIN 片段后供 power_insights 解析；保留原始缩进/行序。
/// 段界：下一行非空且缩进 ≤ 标题缩进且不是 `UID ...` 行（例如 `All kernel wake locks:`）。
pub fn extract_estimated_power_sections(text: &str) -> String {
    const HEADER: &str = "Estimated power use (mAh):";
    let mut out = String::new();
    let mut capturing = false;
    let mut header_indent = 0usize;
    let mut captured_lines = 0usize;
    for line in text.lines() {
        let raw = line.trim_end_matches('\r');
        if !capturing {
            if raw.trim() == HEADER {
                capturing = true;
                header_indent = raw.len() - raw.trim_start().len();
                captured_lines = 0;
                out.push_str(raw);
                out.push('\n');
            }
            continue;
        }
        let trimmed = raw.trim();
        let indent = raw.len() - raw.trim_start().len();
        if !trimmed.is_empty()
            && indent <= header_indent
            && !trimmed.starts_with("UID ")
        {
            capturing = false;
            if raw.trim() == HEADER {
                capturing = true;
                header_indent = indent;
                captured_lines = 0;
                out.push_str(raw);
                out.push('\n');
            }
            continue;
        }
        out.push_str(raw);
        out.push('\n');
        captured_lines += 1;
        if captured_lines > 4000 {
            capturing = false;
        }
    }
    out
}

fn health_text(code: u64) -> String {
    let (cn, en) = match code {
        1 => ("未知", "Unknown"),
        2 => ("良好", "Good"),
        3 => ("过热", "Overheat"),
        4 => ("损坏", "Dead"),
        5 => ("过压", "Over voltage"),
        6 => ("故障", "Unspecified failure"),
        7 => ("过冷", "Cold"),
        _ => return format!("未定义（health={code}）"),
    };
    format!("{cn}（{en}，health={code}）")
}

fn batt_status_text(code: u64) -> &'static str {
    match code {
        1 => "未知",
        2 => "充电中",
        3 => "放电中",
        4 => "未充电",
        5 => "已充满",
        _ => "未提供状态码",
    }
}

fn render_card(title: &str, rows: Vec<(String, Option<String>)>) -> Option<String> {
    let present: Vec<(String, String)> = rows
        .into_iter()
        .filter_map(|(k, v)| v.filter(|s| !s.is_empty()).map(|s| (k, s)))
        .collect();
    if present.is_empty() {
        return None;
    }
    let mut s = String::new();
    s.push_str("<div class=\"ov-card\"><h3>");
    s.push_str(&escape_html(title));
    s.push_str("</h3><table>");
    for (k, v) in present {
        s.push_str("<tr><th>");
        s.push_str(&escape_html(&k));
        s.push_str("</th><td>");
        s.push_str(&escape_html(&v));
        s.push_str("</td></tr>");
    }
    s.push_str("</table></div>");
    Some(s)
}

fn top_items(items: Vec<(&str, Option<String>)>, class: &str) -> String {
    let mut out = String::new();
    for (k, v) in items {
        if let Some(v) = v.filter(|s| !s.is_empty()) {
            out.push_str("<span class=\"");
            out.push_str(class);
            out.push_str("\"><span class=\"k\">");
            out.push_str(&escape_html(k));
            out.push_str("：</span>");
            out.push_str(&escape_html(&v));
            out.push_str("</span>");
        }
    }
    out
}

pub fn render_top_bugreport_header(
    records: &[StandardRecord],
    raw_text: Option<&str>,
    report_tz: Option<&str>,
) -> String {
    let mut model = None;
    let mut build_fp = None;
    let mut sdk_rec = None;
    let mut main_entry = None;
    let mut container_kind = None;
    let mut entry_count = None;
    let mut report_ver = None;
    let mut agg_type = None;
    for rec in records {
        match rec.order_key.metric_name.as_str() {
            "device.metadata" => {
                model = model.or_else(|| rv_str(rec, "model_name").map(str::to_string));
                build_fp =
                    build_fp.or_else(|| rv_str(rec, "build_fingerprint").map(str::to_string));
                if sdk_rec.is_none() {
                    sdk_rec = rv_u64(rec, "sdk_version").filter(|v| *v > 0);
                }
            }
            "container.metadata" => {
                main_entry = main_entry.or_else(|| rv_str(rec, "main_entry").map(str::to_string));
                container_kind =
                    container_kind.or_else(|| rv_str(rec, "container_kind").map(str::to_string));
                entry_count = entry_count.or_else(|| rv_u64(rec, "entry_count"));
            }
            "checkin.meta" => {
                report_ver = report_ver.or_else(|| rv_u64(rec, "report_version"));
                agg_type = agg_type.or_else(|| rv_str(rec, "aggregation_type").map(str::to_string));
                build_fp =
                    build_fp.or_else(|| rv_str(rec, "build_fingerprint").map(str::to_string));
            }
            _ => {}
        }
    }
    let (raw, props) = raw_text.map(scan_raw).unwrap_or_default();
    let prop = |k: &str| props.get(k).cloned();
    let tz_s = report_tz
        .map(str::to_string)
        .or_else(|| prop("persist.sys.timezone"));
    let container_s = match (&container_kind, entry_count) {
        (Some(k), Some(n)) => Some(format!("{k}（{n} 个条目）")),
        (Some(k), None) => Some(k.clone()),
        _ => None,
    };
    let sdk_s = prop("ro.build.version.sdk")
        .and_then(|s| s.parse::<u64>().ok())
        .or(raw.sdk_hdr)
        .or(sdk_rec);
    let android_s = match (prop("ro.build.version.release"), sdk_s) {
        (Some(r), Some(s)) => Some(format!("Android {r}（SDK {s}）")),
        (None, Some(s)) => Some(format!("SDK {s}")),
        (Some(r), None) => Some(format!("Android {r}")),
        (None, None) => None,
    };
    let model_s = prop("ro.product.model").or(model);
    let brand_prod = match (prop("ro.product.brand"), prop("ro.product.name")) {
        (Some(b), Some(p)) => Some(format!("{b}/{p}")),
        (None, Some(p)) => Some(p),
        _ => None,
    };
    let btype_s = match (prop("ro.build.type"), prop("ro.build.tags")) {
        (Some(t), Some(tag)) => Some(format!("{t}/{tag}")),
        (Some(t), None) => Some(t),
        _ => None,
    };
    let build_short = prop("ro.build.display.id")
        .or_else(|| raw.build_id_hdr.clone())
        .or_else(|| {
            fp_short(
                prop("ro.build.fingerprint")
                    .as_deref()
                    .or(build_fp.as_deref()),
            )
        });
    let dev_str = match (model_s, brand_prod) {
        (Some(m), Some(bp)) => Some(format!("{m}（{bp}）")),
        (Some(m), None) => Some(m),
        (None, Some(bp)) => Some(bp),
        _ => None,
    };

    let row1 = top_items(
        vec![
            ("主条目", main_entry),
            ("抓取时间", raw.dumpstate_ts),
            ("报告时区", tz_s),
            ("容器", container_s),
            ("BatteryStats 格式", report_ver.map(|v| v.to_string())),
            ("统计口径", agg_type),
        ],
        "ov-top-item",
    );
    let row2 = top_items(
        vec![
            ("设备", dev_str),
            ("系统", android_s),
            ("Build", build_short),
            ("类型", btype_s),
            ("安全补丁", prop("ro.build.version.security_patch")),
        ],
        "ov-top-item ov-top-strong",
    );
    format!(
        "<header class=\"ov-top\"><div class=\"ov-top-row\">{row1}</div><div class=\"ov-top-row ov-top-id\">{row2}</div></header>"
    )
}

fn fp_short(fp: Option<&str>) -> Option<String> {
    let f = fp?;
    Some(f.to_string())
}

/// v2 顶部报告头（仅由 `report_v2::assemble_v2_html` 替换 v1 `<header class="ov-top">` 使用）。
/// 按 owner 2026-12-27 反馈：去掉「抓取时间」「容器」「主条目」等杂项，改为标题 + 等宽网格关键身份信息；
/// v1 `render_top_bugreport_header` 保持不变以守整页 SHA 冻结。
pub fn render_v2_top_header(
    records: &[StandardRecord],
    raw_text: Option<&str>,
    report_tz: Option<&str>,
) -> String {
    let mut model = None;
    let mut build_fp = None;
    let mut sdk_rec = None;
    let mut report_ver = None;
    for rec in records {
        match rec.order_key.metric_name.as_str() {
            "device.metadata" => {
                model = model.or_else(|| rv_str(rec, "model_name").map(str::to_string));
                build_fp =
                    build_fp.or_else(|| rv_str(rec, "build_fingerprint").map(str::to_string));
                if sdk_rec.is_none() {
                    sdk_rec = rv_u64(rec, "sdk_version").filter(|v| *v > 0);
                }
            }
            "checkin.meta" => {
                report_ver = report_ver.or_else(|| rv_u64(rec, "report_version"));
                build_fp =
                    build_fp.or_else(|| rv_str(rec, "build_fingerprint").map(str::to_string));
            }
            _ => {}
        }
    }
    let (raw, props) = raw_text.map(scan_raw).unwrap_or_default();
    let prop = |k: &str| props.get(k).cloned();
    let tz_s = prop("persist.sys.timezone").or_else(|| report_tz.map(str::to_string));
    let sdk_s = prop("ro.build.version.sdk")
        .and_then(|s| s.parse::<u64>().ok())
        .or(raw.sdk_hdr)
        .or(sdk_rec);
    let android_s = match (prop("ro.build.version.release"), sdk_s) {
        (Some(r), Some(s)) => Some(format!("Android {r}（SDK {s}）")),
        (None, Some(s)) => Some(format!("SDK {s}")),
        (Some(r), None) => Some(format!("Android {r}")),
        (None, None) => None,
    };
    let model_s = prop("ro.product.model").or(model);
    let brand_prod = match (prop("ro.product.brand"), prop("ro.product.name")) {
        (Some(b), Some(p)) => Some(format!("{b} / {p}")),
        (None, Some(p)) => Some(p),
        _ => None,
    };
    let dev_str = match (model_s, brand_prod) {
        (Some(m), Some(bp)) => Some(format!("{m}（{bp}）")),
        (Some(m), None) => Some(m),
        (None, Some(bp)) => Some(bp),
        _ => None,
    };
    let fp_full = prop("ro.build.fingerprint").or(raw.fp_hdr).or(build_fp);
    let build_short = prop("ro.build.display.id")
        .or(raw.build_id_hdr)
        .or_else(|| fp_short(fp_full.as_deref()));

    let cell = |k: &str, v: Option<String>, title: Option<String>| {
        let val = v.unwrap_or_else(|| "—".to_string());
        let tip = title.unwrap_or_else(|| val.clone());
        format!(
            "<div class=\"pv2-top-cell\" title=\"{tip}\"><div class=\"pv2-top-k\">{k}</div><div class=\"pv2-top-v\">{val}</div></div>",
            tip = escape_html(&tip),
            k = escape_html(k),
            val = escape_html(&val),
        )
    };
    let cells = [
        cell("设备", dev_str, None),
        cell("系统", android_s, None),
        cell("Build", build_short, fp_full),
        cell("报告时区", tz_s, None),
        cell(
            "BatteryStats 格式",
            report_ver.map(|v| format!("v{v}")),
            None,
        ),
    ]
    .join("");
    format!(
        "<header class=\"ov-top pv2-top-header\"><div class=\"pv2-top-bar\"><div class=\"pv2-top-title-wrap\"><span class=\"pv2-top-title\">耗电分析报告</span><span class=\"pv2-top-subtitle\">基于 Android Bugreport 的耗电与后台行为分析</span></div></div><div class=\"pv2-top-grid\">{cells}</div></header>"
    )
}

pub fn render_summary_overview_cards(records: &[StandardRecord], raw_text: Option<&str>) -> String {
    let mut model = None;
    let mut build_fp = None;
    let mut sdk_rec = None;
    let mut est_cap_mah = None;
    let mut min_learn_uah = None;
    let mut max_learn_uah = None;
    let mut cap_mah_float = None;
    let mut report_ver = None;
    for rec in records {
        match rec.order_key.metric_name.as_str() {
            "device.metadata" => {
                model = model.or_else(|| rv_str(rec, "model_name").map(str::to_string));
                build_fp =
                    build_fp.or_else(|| rv_str(rec, "build_fingerprint").map(str::to_string));
                if sdk_rec.is_none() {
                    sdk_rec = rv_u64(rec, "sdk_version").filter(|v| *v > 0);
                }
            }
            "battery.time" => {
                est_cap_mah = est_cap_mah.or_else(|| rv_u64(rec, "estimated_battery_capacity_mah"));
                min_learn_uah =
                    min_learn_uah.or_else(|| rv_u64(rec, "min_learned_battery_capacity_uah"));
                max_learn_uah =
                    max_learn_uah.or_else(|| rv_u64(rec, "max_learned_battery_capacity_uah"));
            }
            "power.summary" => {
                cap_mah_float = cap_mah_float.or_else(|| rv_f64(rec, "battery_capacity_mah"));
            }
            "checkin.meta" => {
                report_ver = report_ver.or_else(|| rv_u64(rec, "report_version"));
                build_fp =
                    build_fp.or_else(|| rv_str(rec, "build_fingerprint").map(str::to_string));
            }
            _ => {}
        }
    }
    let (raw, props) = raw_text.map(scan_raw).unwrap_or_default();
    let prop = |k: &str| props.get(k).cloned();

    let sdk_s = prop("ro.build.version.sdk")
        .and_then(|s| s.parse::<u64>().ok())
        .or(raw.sdk_hdr)
        .or(sdk_rec);
    let android_s = match (prop("ro.build.version.release"), sdk_s) {
        (Some(r), Some(s)) => Some(format!("Android {r}（SDK {s}）")),
        (None, Some(s)) => Some(format!("SDK {s}")),
        (Some(r), None) => Some(format!("Android {r}")),
        (None, None) => None,
    };
    let brand_prod_s = match (prop("ro.product.brand"), prop("ro.product.name")) {
        (Some(b), Some(p)) => Some(format!("{b} / {p}")),
        (Some(b), None) => Some(b),
        (None, Some(p)) => Some(p),
        _ => None,
    };
    let bp_s = match (prop("ro.build.type"), prop("ro.build.tags")) {
        (Some(t), Some(tag)) => Some(format!("{t} / {tag}")),
        (Some(t), None) => Some(t),
        _ => None,
    };
    let fp_s = prop("ro.build.fingerprint").or(raw.fp_hdr).or(build_fp);
    let plug_s = if raw.batt_usb {
        Some("USB 连接")
    } else if raw.batt_ac {
        Some("AC 供电")
    } else if raw.batt_wless {
        Some("无线充电连接")
    } else {
        None
    };
    let status_s = match (raw.batt_status, plug_s) {
        (Some(c), Some(p)) => Some(format!("{} · {p}", batt_status_text(c))),
        (Some(c), None) => Some(batt_status_text(c).to_string()),
        (None, Some(p)) => Some(format!("连接状态：{p}")),
        (None, None) => None,
    };
    let level_s = match (raw.batt_level, raw.batt_scale) {
        (Some(l), Some(100)) => Some(format!("{l}%")),
        (Some(l), Some(sc)) if sc > 0 => {
            Some(format!("{l}/{sc}（{:.1}%）", l as f64 * 100.0 / sc as f64))
        }
        (Some(l), None) => Some(format!("{l}%")),
        _ => None,
    };
    let volt_temp_s = match (raw.batt_mv, raw.batt_temp10) {
        (Some(mv), Some(t)) => Some(format!(
            "{:.3} V / {:.1} °C",
            mv as f64 / 1000.0,
            t as f64 / 10.0
        )),
        (Some(mv), None) => Some(format!("{:.3} V", mv as f64 / 1000.0)),
        (None, Some(t)) => Some(format!("{:.1} °C", t as f64 / 10.0)),
        _ => None,
    };
    let est_cap_s = match est_cap_mah {
        Some(v) => Some(format!("{v} mAh")),
        None => cap_mah_float.map(|v| format!("{:.0} mAh", v)),
    };
    let learn_cap_s = match (min_learn_uah, max_learn_uah) {
        (Some(lo), Some(hi)) => Some(format!(
            "{:.0}–{:.0} mAh",
            lo as f64 / 1000.0,
            hi as f64 / 1000.0
        )),
        _ => None,
    };
    let used_free_s = match (raw.sum_used_ram_kib, raw.sum_free_ram_kib) {
        (Some(u), Some(f)) => Some(format!("已用 {} / 空闲 {}", fmt_gib(u), fmt_gib(f))),
        (Some(u), None) => Some(format!("已用 {}", fmt_gib(u))),
        (None, Some(f)) => Some(format!("空闲 {}", fmt_gib(f))),
        _ => None,
    };
    let data_used_s = match (raw.data_used_kib, raw.data_use_pct) {
        (Some(u), Some(p)) => Some(format!("{}（{p}%）", fmt_gib(u))),
        (Some(u), None) => Some(fmt_kib_cell(u)),
        _ => None,
    };

    let mut cards = Vec::new();
    let candidates = [
        render_card(
            "设备与 Android",
            vec![
                ("设备型号".into(), prop("ro.product.model").or(model)),
                ("品牌 / 产品".into(), brand_prod_s),
                ("设备代号 (device)".into(), prop("ro.product.device")),
                ("Android 版本".into(), android_s),
                ("构建类型 / 签名".into(), bp_s),
                ("区域 (locale)".into(), prop("persist.sys.locale")),
            ],
        ),
        render_card(
            "ROM 与构建信息",
            vec![
                (
                    "Build ID / Display".into(),
                    prop("ro.build.display.id").or(raw.build_id_hdr),
                ),
                ("Incremental".into(), prop("ro.build.version.incremental")),
                (
                    "安全补丁级别".into(),
                    prop("ro.build.version.security_patch"),
                ),
                ("Build fingerprint".into(), fp_s),
                (
                    "Bootloader".into(),
                    prop("ro.bootloader").or(raw.bootloader_hdr),
                ),
                ("基带 (Radio)".into(), raw.radio_hdr),
                ("Kernel 版本".into(), raw.kernel_rel),
                (
                    "BatteryStats 格式版本".into(),
                    report_ver.map(|v| v.to_string()),
                ),
            ],
        ),
        render_card(
            "电池健康与状态",
            vec![
                ("电池健康".into(), raw.batt_health.map(health_text)),
                (
                    "循环次数 (BatteryCycleCount)".into(),
                    raw.batt_cycle.map(|c| format!("{c} 次")),
                ),
                ("当前电量".into(), level_s),
                ("充电状态".into(), status_s),
                ("电压 / 温度".into(), volt_temp_s),
                ("电池技术".into(), raw.batt_tech),
                ("估算满充容量".into(), est_cap_s),
                ("学习容量范围".into(), learn_cap_s),
                (
                    "当前电荷计数".into(),
                    raw.batt_charge_uah
                        .map(|u| format!("{:.0} mAh（{} µAh）", u as f64 / 1000.0, fmt_commas(u))),
                ),
            ],
        ),
        render_card(
            "内存 (RAM)",
            vec![
                ("硬件标称（bootconfig DDR）".into(), raw.ddr_desc),
                (
                    "内核可见总量 (MemTotal)".into(),
                    raw.mem_total_kib.map(fmt_kib_cell),
                ),
                (
                    "实际可用 (MemAvailable)".into(),
                    raw.mem_avail_kib.map(fmt_kib_cell),
                ),
                ("dumpsys meminfo 用量".into(), used_free_s),
                (
                    "Swap / ZRAM 总量".into(),
                    raw.swap_total_kib.map(fmt_kib_cell),
                ),
            ],
        ),
        render_card(
            "存储",
            vec![
                ("闪存标称（bootconfig UFS）".into(), raw.ufs_desc),
                ("/data 总容量".into(), raw.data_total_kib.map(fmt_kib_cell)),
                (
                    "/data 实际可用 (Available)".into(),
                    raw.data_avail_kib.map(fmt_kib_cell),
                ),
                ("/data 已用".into(), data_used_s),
            ],
        ),
    ];
    for c in candidates.into_iter().flatten() {
        cards.push(c);
    }
    if cards.is_empty() {
        return String::new();
    }
    format!(
        "<div class=\"ov-summary-wrap\"><h2>设备与系统概览</h2><div class=\"ov-grid\">{}</div><div class=\"ov-note\">数据来源：bugreport 头部、getprop、bootconfig、/proc/meminfo、dumpsys meminfo/battery、df 与 canonical records；缺失项不显示、不补 0。括号内原始 kB 与 GiB 均按 1024 进制换算（bootconfig 标称值保留原字符串）。</div></div>",
        cards.join("")
    )
}

/// v2 Summary 顶部固定信息大区：设备信息 → ROM 信息 → 配置信息 → 电池 → 内存 → 存储。
/// 与 v1 `render_summary_overview_cards` 相互独立，不改变非 v2 输出字节。
pub fn render_summary_info_blocks(
    records: &[StandardRecord],
    raw_text: Option<&str>,
    report_tz: Option<&str>,
) -> String {
    let mut model = None;
    let mut build_fp = None;
    let mut sdk_rec = None;
    let mut est_cap_mah = None;
    let mut min_learn_uah = None;
    let mut max_learn_uah = None;
    let mut cap_mah_float = None;
    let mut pws_computed = None;
    let mut measured_discharge_mah = None;
    let mut pws_min_drain = None;
    let mut pws_max_drain = None;
    let mut report_ver = None;
    let mut agg_type = None;
    for rec in records {
        match rec.order_key.metric_name.as_str() {
            "device.metadata" => {
                model = model.or_else(|| rv_str(rec, "model_name").map(str::to_string));
                build_fp =
                    build_fp.or_else(|| rv_str(rec, "build_fingerprint").map(str::to_string));
                if sdk_rec.is_none() {
                    sdk_rec = rv_u64(rec, "sdk_version").filter(|v| *v > 0);
                }
            }
            "battery.time" => {
                est_cap_mah = est_cap_mah.or_else(|| rv_u64(rec, "estimated_battery_capacity_mah"));
                min_learn_uah =
                    min_learn_uah.or_else(|| rv_u64(rec, "min_learned_battery_capacity_uah"));
                max_learn_uah =
                    max_learn_uah.or_else(|| rv_u64(rec, "max_learned_battery_capacity_uah"));
            }
            "battery.discharge" => {
                measured_discharge_mah =
                    measured_discharge_mah.or_else(|| rv_f64(rec, "total_mah"));
            }
            "power.summary" => {
                cap_mah_float = cap_mah_float.or_else(|| rv_f64(rec, "battery_capacity_mah"));
                pws_computed = pws_computed.or_else(|| rv_f64(rec, "computed_power_mah"));
                pws_min_drain = pws_min_drain.or_else(|| rv_f64(rec, "min_drained_power_mah"));
                pws_max_drain = pws_max_drain.or_else(|| rv_f64(rec, "max_drained_power_mah"));
            }
            "checkin.meta" => {
                report_ver = report_ver.or_else(|| rv_u64(rec, "report_version"));
                build_fp =
                    build_fp.or_else(|| rv_str(rec, "build_fingerprint").map(str::to_string));
                agg_type = agg_type.or_else(|| rv_str(rec, "aggregation_type").map(str::to_string));
            }
            _ => {}
        }
    }
    let (raw, props) = raw_text.map(scan_raw).unwrap_or_default();
    let prop = |k: &str| props.get(k).cloned();

    let sdk_s = prop("ro.build.version.sdk")
        .and_then(|s| s.parse::<u64>().ok())
        .or(raw.sdk_hdr)
        .or(sdk_rec);
    let android_s = match (prop("ro.build.version.release"), sdk_s) {
        (Some(r), Some(s)) => Some(format!("Android {r}（SDK {s}）")),
        (None, Some(s)) => Some(format!("SDK {s}")),
        (Some(r), None) => Some(format!("Android {r}")),
        (None, None) => None,
    };
    let brand_prod_s = match (prop("ro.product.brand"), prop("ro.product.name")) {
        (Some(b), Some(p)) => Some(format!("{b} / {p}")),
        (Some(b), None) => Some(b),
        (None, Some(p)) => Some(p),
        _ => None,
    };
    let bp_s = match (prop("ro.build.type"), prop("ro.build.tags")) {
        (Some(t), Some(tag)) => Some(format!("{t} / {tag}")),
        (Some(t), None) => Some(t),
        _ => None,
    };
    let fp_s = prop("ro.build.fingerprint").or(raw.fp_hdr).or(build_fp);
    let tz_s = prop("persist.sys.timezone").or_else(|| report_tz.map(str::to_string));
    let plug_s = if raw.batt_usb {
        Some("USB 连接")
    } else if raw.batt_ac {
        Some("AC 供电")
    } else if raw.batt_wless {
        Some("无线充电连接")
    } else {
        None
    };
    let status_s = match (raw.batt_status, plug_s) {
        (Some(c), Some(p)) => Some(format!("{} · {p}", batt_status_text(c))),
        (Some(c), None) => Some(batt_status_text(c).to_string()),
        (None, Some(p)) => Some(format!("连接状态：{p}")),
        (None, None) => None,
    };
    let level_s = match (raw.batt_level, raw.batt_scale) {
        (Some(l), Some(100)) => Some(format!("{l}%")),
        (Some(l), Some(sc)) if sc > 0 => {
            Some(format!("{l}/{sc}（{:.1}%）", l as f64 * 100.0 / sc as f64))
        }
        (Some(l), None) => Some(format!("{l}%")),
        _ => None,
    };
    let volt_temp_s = match (raw.batt_mv, raw.batt_temp10) {
        (Some(mv), Some(t)) => Some(format!(
            "{:.3} V / {:.1} °C",
            mv as f64 / 1000.0,
            t as f64 / 10.0
        )),
        (Some(mv), None) => Some(format!("{:.3} V", mv as f64 / 1000.0)),
        (None, Some(t)) => Some(format!("{:.1} °C", t as f64 / 10.0)),
        _ => None,
    };
    let nominal_cap_s = cap_mah_float.map(|v| format!("{} mAh", fmt_commas(v.round() as u64)));
    let est_cap_s = est_cap_mah.map(|v| {
        let warn = match cap_mah_float {
            Some(cap) if cap > 0.0 && (v as f64 / cap < 0.6 || v as f64 / cap > 1.2) => {
                "（异常偏低，不建议用于健康度判断）"
            }
            _ => "（BatteryStats 估算参考值）",
        };
        format!("{v} mAh{warn}")
    });
    let learn_cap_s = match (min_learn_uah, max_learn_uah) {
        (Some(lo), Some(hi)) => {
            let lo_m = lo as f64 / 1000.0;
            let hi_m = hi as f64 / 1000.0;
            let mut s = if hi_m < 100.0 {
                format!("{lo_m:.2}–{hi_m:.2} mAh")
            } else {
                format!("{lo_m:.0}–{hi_m:.0} mAh")
            };
            if let Some(cap) = cap_mah_float {
                if hi_m < cap * 0.3 {
                    s.push_str(" · 异常偏低");
                }
            }
            Some(s)
        }
        _ => None,
    };
    let soh_pct_num = props
        .get("vendor.smc.sohUxTitle")
        .and_then(|raw_prop| raw_prop.split(',').next_back().map(str::trim))
        .and_then(|tok| {
            tok.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 100.0)
        });
    let soh_s = soh_pct_num.map(|v| {
        if (v - v.round()).abs() < 1e-9 {
            format!("{:.0}%", v)
        } else {
            format!("{:.1}%", v)
        }
    });
    let soh_s = soh_s.map(|pct| format!("{pct}（厂商智能充电上报属性）"));
    let health_code_s = raw.batt_health.map(|code| {
        let (cn, en) = match code {
            1 => ("未知", "Unknown"),
            2 => ("正常", "Good"),
            3 => ("过热", "Overheat"),
            4 => ("损坏", "Dead"),
            5 => ("过压", "Over voltage"),
            6 => ("故障", "Unspecified failure"),
            7 => ("过冷", "Cold"),
            _ => ("未定义", "Unknown code"),
        };
        format!("{cn}（{en}，health={code}）— 安全状态码，不是容量健康度 SOH")
    });
    let cycle_s = scan_v2_battery_cycle(raw_text).map(|c| format!("{c} 次"));
    let pws_drain_s = if pws_computed.is_some() || pws_min_drain.is_some() {
        let comp = pws_computed
            .map(|v| format!("模型算耗 {} mAh", fmt_commas(v.round() as u64)))
            .unwrap_or_else(|| "模型算耗 —".to_string());
        let bounds = match (pws_min_drain, pws_max_drain) {
            (Some(lo), Some(hi)) => format!(
                "放电 {}–{} mAh",
                fmt_commas(lo.round() as u64),
                fmt_commas(hi.round() as u64)
            ),
            _ => "放电 —".to_string(),
        };
        Some(format!("{comp} · 模型{bounds}"))
    } else {
        None
    };
    let used_free_s = match (raw.sum_used_ram_kib, raw.sum_free_ram_kib) {
        (Some(u), Some(f)) => Some(format!("已用 {} / 空闲 {}", fmt_gib(u), fmt_gib(f))),
        (Some(u), None) => Some(format!("已用 {}", fmt_gib(u))),
        (None, Some(f)) => Some(format!("空闲 {}", fmt_gib(f))),
        _ => None,
    };
    let data_used_s = match (raw.data_used_kib, raw.data_use_pct) {
        (Some(u), Some(p)) => Some(format!("{}（{p}%）", fmt_gib(u))),
        (Some(u), None) => Some(fmt_kib_cell(u)),
        _ => None,
    };

    let cards: Vec<String> = [
        render_card(
            "设备信息",
            vec![
                ("设备型号".into(), prop("ro.product.model").or(model)),
                ("品牌 / 产品".into(), brand_prod_s),
                ("设备代号 (device)".into(), prop("ro.product.device")),
                ("Android 版本".into(), android_s),
                ("区域 (locale)".into(), prop("persist.sys.locale")),
            ],
        ),
        render_card(
            "ROM 信息",
            vec![
                (
                    "Build ID / Display".into(),
                    prop("ro.build.display.id").or(raw.build_id_hdr),
                ),
                ("Incremental".into(), prop("ro.build.version.incremental")),
                (
                    "安全补丁级别".into(),
                    prop("ro.build.version.security_patch"),
                ),
                ("Build fingerprint".into(), fp_s),
                (
                    "Bootloader".into(),
                    prop("ro.bootloader").or(raw.bootloader_hdr),
                ),
                ("基带 (Radio)".into(), raw.radio_hdr),
                ("Kernel 版本".into(), raw.kernel_rel),
                (
                    "BatteryStats 格式版本".into(),
                    report_ver.map(|v| v.to_string()),
                ),
            ],
        ),
        render_card(
            "配置信息",
            vec![
                ("CPU 架构 (ABI)".into(), prop("ro.product.cpu.abi")),
                ("构建类型 / 签名".into(), bp_s),
                ("时区设置".into(), tz_s),
                ("统计口径".into(), agg_type),
                ("抓取时刻 (dumpstate)".into(), raw.dumpstate_ts),
            ],
        ),
        render_card(
            "电池（实时与容量状态）",
            vec![
                ("当前电量".into(), level_s),
                ("充电状态".into(), status_s),
                ("电压 / 温度".into(), volt_temp_s),
                ("标称 / 设计容量".into(), nominal_cap_s),
                ("厂商 SOH 健康度提示".into(), soh_s),
                ("系统健康状态码 (health)".into(), health_code_s),
                ("电池循环次数".into(), cycle_s),
                ("电池技术".into(), raw.batt_tech),
                (
                    "当前电荷计数 (Charge counter)".into(),
                    raw.batt_charge_uah.map(|u| {
                        if u.is_multiple_of(1_000) {
                            format!("{} mAh", fmt_commas(u / 1_000))
                        } else {
                            format!("{:.1} mAh", u as f64 / 1_000.0)
                        }
                    }),
                ),
                ("模型算耗 / 模型放电区间".into(), pws_drain_s),
                (
                    "实测放电（battery.discharge.total_mah）".into(),
                    measured_discharge_mah.map(|v| format!("{} mAh", fmt_commas(v.round() as u64))),
                ),
                ("BatteryStats 估算满充容量（参考）".into(), est_cap_s),
                ("学习容量上下界（learned，非额定）".into(), learn_cap_s),
            ],
        ),
        render_card(
            "内存 (RAM)",
            vec![
                ("硬件标称（bootconfig DDR）".into(), raw.ddr_desc),
                (
                    "内核可见总量 (MemTotal)".into(),
                    raw.mem_total_kib.map(fmt_kib_cell),
                ),
                (
                    "实际可用 (MemAvailable)".into(),
                    raw.mem_avail_kib.map(fmt_kib_cell),
                ),
                ("dumpsys meminfo 用量".into(), used_free_s),
                (
                    "Swap / ZRAM 总量".into(),
                    raw.swap_total_kib.map(fmt_kib_cell),
                ),
            ],
        ),
        render_card(
            "存储",
            vec![
                ("闪存标称（bootconfig UFS）".into(), raw.ufs_desc),
                ("/data 总容量".into(), raw.data_total_kib.map(fmt_kib_cell)),
                (
                    "/data 实际可用 (Available)".into(),
                    raw.data_avail_kib.map(fmt_kib_cell),
                ),
                ("/data 已用".into(), data_used_s),
            ],
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    if cards.is_empty() {
        return String::new();
    }
    let soh_note = match soh_pct_num {
        Some(v) => {
            let ptxt = if (v - v.round()).abs() < 1e-9 {
                format!("{:.0}%", v)
            } else {
                format!("{:.1}%", v)
            };
            format!("当前日志厂商 SOH 提示为 {ptxt}，与 health 安全状态码口径独立（health=2 Good 只表示无过热/过压等硬件安全告警，因此 SOH 非 100% 时仍可显示 Good）。")
        }
        None => "health 码（Good=2）是 Android 电池安全状态码（无过热/过压/硬件故障告警），与容量 SOH 无关；未获取到厂商 SOH 提示时不猜测 SOH 数值。".to_string(),
    };
    let learn_note = match (min_learn_uah, max_learn_uah) {
        (Some(lo), Some(hi)) => {
            let lo_m = lo as f64 / 1000.0;
            let hi_m = hi as f64 / 1000.0;
            let rng_mah = if hi_m < 100.0 {
                format!("{lo_m:.2}–{hi_m:.2} mAh")
            } else {
                format!("{lo_m:.0}–{hi_m:.0} mAh")
            };
            let abnormal = match cap_mah_float {
                Some(cap) if cap > 0.0 => hi_m < cap * 0.3,
                _ => false,
            };
            let tail = if abnormal {
                format!("当前日志该学习容量 {} 相对标称容量 {} mAh 异常偏低（已在行内标明），不代表额定容量，也不建议单独用于健康度判断", rng_mah, cap_mah_float.map(|c| fmt_commas(c.round() as u64)).unwrap_or_default())
            } else {
                format!("当前日志读数折合 {rng_mah}（原始 bt 字段 {lo}–{hi} µAh），不是额定容量；相对标称容量异常偏低时会在行内标明")
            };
            format!("“学习容量上下界”对应 BatteryStats 燃料计学习到的满充容量 min–max learned（bt 字段原始 µAh 换算为 mAh）。{tail}。")
        }
        _ => "“学习容量上下界”对应 BatteryStats 燃料计学习到的满充容量 min–max learned（bt 字段原始 µAh 换算为 mAh），当前日志未提供完整上下界；该字段不是额定容量。".to_string(),
    };
    format!(
        "<div class=\"ov-info-zone\"><div class=\"ov-grid\">{}</div><div class=\"ov-note\">容量与电池字段来源：标称/设计容量取 power_profile（checkin pws battery_capacity_mah）；厂商 SOH 提示取 getprop 的 vendor.smc.sohUxTitle（厂商智能充电上报，未经独立校准）；当前电荷计数取 dumpsys battery 的 Charge counter（原始单位 µAh 换算为 mAh）；模型算耗与放电区间取 checkin pws（computed_power_mah / min_drained_power_mah–max_drained_power_mah）。{} {}其余来源：bootconfig、/proc/meminfo、dumpsys meminfo、df 与 canonical records。</div></div>",
        cards.join(""),
        soh_note,
        learn_note
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::entity::EntityKey;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::scope::AggregationScope;
    use bh_domain::time::{Clock, SegmentId};

    fn rec(metric: &str, kv: &[(&str, RecordValue)]) -> StandardRecord {
        let scope = AggregationScope::since_charged();
        StandardRecord {
            order_key: CanonicalOrderKey {
                clock: Clock::WallClock,
                segment_id: SegmentId(0),
                optional_time: None,
                entity_key: EntityKey(String::new()),
                record_kind: RecordKind::Aggregate,
                metric_name: metric.to_string(),
                scope_key: scope.scope_key(),
                source_id: Id32([1; 32]),
                record_id: Id32([2; 32]),
            },
            id: Id32([2; 32]),
            scope,
            time: None,
            values: kv
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect(),
            quality: bh_domain::quality::Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn overview_extracts_fields_splits_top_and_summary_and_escapes() {
        use RecordValue::{Int, Str};
        let recs = vec![
            rec(
                "device.metadata",
                &[("model_name", Str("<b>Pixel</b>".into()))],
            ),
            rec(
                "container.metadata",
                &[
                    ("main_entry", Str("bugreport-x.txt".into())),
                    ("container_kind", Str("zip".into())),
                    ("entry_count", Int(362)),
                ],
            ),
            rec(
                "checkin.meta",
                &[
                    ("report_version", Int(36)),
                    ("aggregation_type", Str("SINCE_CHARGED".into())),
                ],
            ),
            rec(
                "battery.time",
                &[
                    ("estimated_battery_capacity_mah", Int(4572)),
                    ("min_learned_battery_capacity_uah", Int(4550000)),
                    ("max_learned_battery_capacity_uah", Int(4562000)),
                ],
            ),
        ];
        let raw = r#"== dumpstate: 2026-12-24 22:56:41
Build: DP11.261016.003
Build fingerprint: 'google/cheetah_beta/cheetah:17/DP11.261016.003/16708287:user/release-keys'
Bootloader: cloudripper-17.0-16464989
Radio: g5300q-123
Android SDK version: 37
Kernel: Linux version 6.1.172-android14-11-g3fc92ed (build) clang https://example.invalid/clang
androidboot.hardware.ddr = "12GiB", "Micron", "LPDDR5", "ff07"
androidboot.hardware.ufs = "128GB", "Micron"
[ro.product.brand]: [google]
[ro.product.device]: [cheetah]
[ro.product.name]: [cheetah_beta]
[ro.build.version.release]: [17]
[ro.build.version.security_patch]: [2026-10-05]
[ro.build.type]: [user]
[ro.build.tags]: [release-keys]
MemTotal:       11743444 kB
MemFree:          623736 kB
MemAvailable:    6349640 kB
SwapTotal:       5871716 kB
Total RAM: 11,743,444K (status normal)
 Free RAM: 8,728,820K (1K cached + 2K free)
 Used RAM: 3,941,320K (1K + 2K)
DUMP OF SERVICE battery:
  health: 2
  level: 54
  scale: 100
  voltage: 3916
  temperature: 250
  technology: Li-ion
  status: 4
  USB powered: true
--------- 0.002s was the duration of dumpsys battery
RuntimeInfoBeforeReboot:
BatteryCycleCount: 493
RuntimeInfo:
BatteryCycleCount: 496
------ FILESYSTEMS & FREE SPACE (df) ------
Filesystem        1K-blocks     Used Available Use% Mounted on
/dev/block/dm-60  115249236 13678492 101439672  12% /data
------ 0.1s was the duration of 'df' ------
"#;
        let top = render_top_bugreport_header(&recs, Some(raw), Some("Asia/Shanghai"));
        assert!(top.contains("bugreport-x.txt") && top.contains("2026-12-24 22:56:41"));
        assert!(top.contains("Android 17（SDK 37）") && top.contains("DP11.261016.003"));
        assert!(!top.contains("循环次数") && !top.contains("MemAvailable"));

        let cards = render_summary_overview_cards(&recs, Some(raw));
        assert!(cards.contains("496 次") && !cards.contains("493 次"));
        assert!(cards.contains("良好（Good，health=2）"));
        assert!(cards.contains("12GiB · LPDDR5（Micron）"));
        assert!(cards.contains("11.20 GiB（11,743,444 kB）"));
        assert!(cards.contains("已用 3.76 GiB / 空闲 8.32 GiB"));
        assert!(cards.contains("96.74 GiB"));
        assert!(cards.contains("3.916 V / 25.0 °C"));
        assert!(
            cards.contains("&lt;b&gt;Pixel&lt;/b&gt;") || top.contains("&lt;b&gt;Pixel&lt;/b&gt;")
        );
        assert!(!cards.contains("<b>Pixel</b>") && !top.contains("<b>Pixel</b>"));
        assert!(!cards.contains("example.invalid") && !cards.contains("https://"));

        let base_only = render_summary_overview_cards(&recs, None);
        assert!(base_only.contains("4572 mAh"));
        assert!(!base_only.contains("循环次数"));
        assert!(!base_only.contains("MemAvailable"));
        let base_top = render_top_bugreport_header(&recs, None, None);
        assert!(base_top.contains("bugreport-x.txt") && !base_top.contains("安全补丁："));

        let v2top = render_v2_top_header(&recs, Some(raw), Some("Asia/Shanghai"));
        assert!(
            !v2top.contains("抓取时间") && !v2top.contains("容器") && !v2top.contains("主条目")
        );
        assert!(v2top.contains("耗电分析报告") && v2top.contains("Android 17（SDK 37）"));
        assert!(v2top.contains("Asia/Shanghai"));
    }

    #[test]
    fn info_blocks_follow_fixed_to_variable_order() {
        let raw = r#"[ro.product.model]: [M154FF]
[ro.product.cpu.abi]: [arm64-v8a]
[ro.product.name]: [madrid]
[ro.build.display.id]: [CP2A.260605.016]
[ro.build.type]: [user]
[ro.build.tags]: [release-keys]
[ro.build.version.release]: [17]
[ro.build.version.sdk]: [37]
MemTotal: 16777216 kB
DUMP OF SERVICE battery:
  health: 2
  level: 80
  scale: 100
"#;
        let s = render_summary_info_blocks(&[], Some(raw), Some("Asia/Shanghai"));
        let p_dev = s.find("设备信息").unwrap();
        let p_rom = s.find("ROM 信息").unwrap();
        let p_cfg = s.find("配置信息").unwrap();
        let p_bat = s.find("电池（实时与容量状态）").unwrap();
        let p_mem = s.find("内存 (RAM)").unwrap();
        assert!(p_dev < p_rom && p_rom < p_cfg && p_cfg < p_bat && p_bat < p_mem);
        assert!(s.contains("arm64-v8a"));
    }

    #[test]
    fn battery_card_shows_nominal_soh_health_code_and_omits_missing_cycle() {
        let recs = vec![
            rec(
                "power.summary",
                &[
                    ("battery_capacity_mah", RecordValue::Float(4400.0)),
                    ("computed_power_mah", RecordValue::Float(1699.0)),
                    ("min_drained_power_mah", RecordValue::Float(3520.0)),
                    ("max_drained_power_mah", RecordValue::Float(3608.0)),
                ],
            ),
            rec(
                "battery.time",
                &[
                    ("estimated_battery_capacity_mah", RecordValue::Int(973)),
                    ("min_learned_battery_capacity_uah", RecordValue::Int(3333)),
                    ("max_learned_battery_capacity_uah", RecordValue::Int(3347)),
                ],
            ),
        ];
        let raw = r#"DUMP OF SERVICE battery:
  Charge counter: 1352000
  status: 3
  health: 2
  level: 48
  scale: 100
[vendor.smc.sohUxTitle]: [1798214405,78]
--------- 0.002s was the duration of dumpsys battery
"#;
        let s = render_summary_info_blocks(&recs, Some(raw), Some("Asia/Shanghai"));
        assert!(s.contains("标称 / 设计容量") && s.contains("4,400 mAh"));
        assert!(s.contains("厂商 SOH 健康度提示") && s.contains("78%"));
        assert!(s.contains("系统健康状态码 (health)") && s.contains("正常（Good，health=2）"));
        assert!(s.contains("不是容量健康度 SOH"));
        assert!(!s.contains("电池循环次数"));
        assert!(!s.contains("未提供（日志无循环计数字段）"));
        assert!(s.contains("3.33–3.35 mAh") && !s.contains("3–3 mAh"));
        assert!(s.contains("模型算耗 1,699 mAh"));
        let p_nom = s.find("标称 / 设计容量").unwrap();
        let p_est = s.find("BatteryStats 估算满充容量").unwrap();
        assert!(p_nom < p_est);

        let raw2 = format!("{raw}RuntimeInfo:\nBatteryCycleCount: 789\n");
        let s2 = render_summary_info_blocks(&recs, Some(&raw2), None);
        assert!(s2.contains("<th>电池循环次数</th><td>789 次</td>"));
    }

    #[test]
    fn v2_battery_cycle_supports_miui_and_dumpsys_without_false_zero() {
        let display_only = "Display Power Controller:\n mBatteryLevel=100\n mBatteryCycleCount=0\n";
        assert_eq!(scan_v2_battery_cycle(Some(display_only)), None);
        let absent = render_summary_info_blocks(&[], Some(display_only), None);
        assert!(!absent.contains("电池循环次数"));

        let miui = "12-25 22:16:47.265 1000 3109 6169 D MiuiBroadcastSend: battery current data: voltage:4311 [status:2 batteryCycleCount:16 chargingState:0]\n";
        assert_eq!(scan_v2_battery_cycle(Some(miui)), Some(16));
        let present = render_summary_info_blocks(&[], Some(miui), None);
        assert!(present.contains("<th>电池循环次数</th><td>16 次</td>"));
        assert!(!present.contains("BatteryCycleCount"));

        let zero = miui.replace("batteryCycleCount:16", "batteryCycleCount:0");
        let zero_html = render_summary_info_blocks(&[], Some(&zero), None);
        assert!(zero_html.contains("<th>电池循环次数</th><td>0 次</td>"));

        let dumpsys = "DUMP OF SERVICE battery:\n  mCycleCount: 0\n--------- 0.002s was the duration of dumpsys battery\n";
        assert_eq!(scan_v2_battery_cycle(Some(dumpsys)), Some(0));
        assert_eq!(
            scan_v2_battery_cycle(Some("batteryCycleCount:unknown")),
            None
        );
    }
}
