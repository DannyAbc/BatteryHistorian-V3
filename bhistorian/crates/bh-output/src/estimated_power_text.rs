//! Read-time 直读解析 `Estimated power use (mAh):` 段与 checkin `pwi` C1 附加列。
//!
//! 纯函数零 IO；不触碰 `bh-checkin` `parse.rs`（raw golden 零漂移）。
//! 语义红线：
//! - 分量 `key` 含 `:`（如 `cpu:fg`）是父分量子集，绝不计入主分量堆叠与累加；
//! - `UID` 行的 `fg/bg/fgs/cached` 是状态时长分桶，只进 `buckets` 详情，不与硬件分量相加；
//! - UID 行后的子块行形态为 `(<title>) key=val ...`（与 Global 独占一行 `(<title>)` 不同），先剥离括号标题；
//! - 段缺失/畸形显式 `found=false` + 登记原因码 `INSUFFICIENT_SAMPLES`，不 panic、不补 0；
//! - 多段时取最后一段完整解析并记录 `section_count`。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::format_value::unit_zh_name;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PowerComponentMah {
    pub key: String,
    pub label_zh: String,
    pub mah: f64,
    pub apps_mah: Option<f64>,
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PowerModeBlock {
    pub title: String,
    pub components: Vec<PowerComponentMah>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PowerUidPowerRow {
    pub uid: i64,
    pub uid_raw: String,
    /// P2-2：UID 行首估算总 mAh（原文直读）；行首无数值 → None（前端 N/A，
    /// 绝不填假 0；分量/桶仍按原文保真）。
    pub total_mah: Option<f64>,
    pub buckets: Vec<(String, f64)>,
    pub components: Vec<PowerComponentMah>,
    pub by_mode: Vec<PowerModeBlock>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EstimatedPowerSection {
    pub capacity_mah: Option<f64>,
    pub computed_drain_mah: Option<f64>,
    pub actual_drain_mah: Option<f64>,
    pub raw_capacity_line: Option<String>,
    pub global_components: Vec<PowerComponentMah>,
    pub global_by_mode: Vec<PowerModeBlock>,
    pub uid_rows: Vec<PowerUidPowerRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EstimatedPowerParseResult {
    pub found: bool,
    pub section_count: usize,
    pub section: Option<EstimatedPowerSection>,
    pub skipped_uid_rows: usize,
    pub reason_code: Option<String>,
    pub note: String,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct PwiExtraScan {
    /// uid → (screen_mah 累加, smear_mah 累加, 有效 C1 行数)。
    pub by_uid: BTreeMap<u32, (f64, f64, u64)>,
    pub c1_rows: usize,
    pub short_rows: usize,
}

fn parse_num(tok: &str) -> Option<f64> {
    tok.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// 解析形如 `19m 45s 437ms` / `777ms` / `1h 2m` / `2m 1s` 的时长文本为毫秒。
pub fn parse_duration_text_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut total: i64 = 0;
    let mut any = false;
    for tok in s.split_whitespace() {
        let (num_str, mult) = if let Some(p) = tok.strip_suffix("ms") {
            (p, 1i64)
        } else if let Some(p) = tok.strip_suffix('h') {
            (p, 3_600_000)
        } else if let Some(p) = tok.strip_suffix('m') {
            (p, 60_000)
        } else {
            let p = tok.strip_suffix('s')?;
            (p, 1_000)
        };
        if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        let v: f64 = num_str.parse().ok()?;
        if !v.is_finite() || v < 0.0 {
            return None;
        }
        let ms = (v * mult as f64).round() as i128;
        total = i128::from(total).checked_add(ms)?.try_into().ok()?;
        any = true;
    }
    if any {
        Some(total)
    } else {
        None
    }
}

/// `u0a147` → 10147；`u10a25` → 1010025；`1000` → 1000；保留 user 位（与 `pool_uid`/`pwi uid` 对齐）。
pub fn parse_full_uid(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        return s.parse::<i64>().ok().filter(|v| *v >= 0);
    }
    let rest = s.strip_prefix('u')?;
    let digits_end = rest.find(|c: char| !c.is_ascii_digit())?;
    if digits_end == 0 {
        return None;
    }
    let user: i64 = rest[..digits_end].parse().ok()?;
    let after_user = &rest[digits_end..];
    let mut chars = after_user.chars();
    let kind = chars.next()?;
    let num_str = chars.as_str();
    if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num: i64 = num_str.parse().ok()?;
    let base: i64 = match kind {
        'a' => num.checked_add(10_000)?,
        'i' => num.checked_add(99_000)?,
        's' => num,
        _ => return None,
    };
    user.checked_mul(100_000)?.checked_add(base)
}

pub fn scan_pwi_c1_extras(text: &str) -> PwiExtraScan {
    let mut out = PwiExtraScan::default();
    for line in text.lines() {
        if !line.contains(",pwi,") {
            continue;
        }
        let cols: Vec<&str> = line.splitn(10, ',').collect();
        if cols.len() < 6
            || cols.get(3).copied() != Some("pwi")
            || cols.get(4).copied() != Some("uid")
        {
            continue;
        }
        let uid: u32 = match cols[1].trim().parse() {
            Ok(u) => u,
            Err(_) => continue,
        };
        let consumed_ok = parse_num(cols[5]).is_some();
        if !consumed_ok {
            continue;
        }
        let screen = cols.get(7).and_then(|s| parse_num(s));
        let smear = cols.get(8).and_then(|s| parse_num(s));
        match (screen, smear) {
            (Some(sc), Some(sm)) => {
                out.c1_rows += 1;
                let e = out.by_uid.entry(uid).or_insert((0.0, 0.0, 0));
                e.0 += sc;
                e.1 += sm;
                e.2 += 1;
            }
            _ => {
                out.short_rows += 1;
            }
        }
    }
    out
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn push_or_accum_component(list: &mut Vec<PowerComponentMah>, comp: PowerComponentMah) {
    if let Some(existing) = list.iter_mut().find(|c| c.key == comp.key) {
        existing.mah += comp.mah;
        if existing.apps_mah.is_some() && comp.apps_mah.is_some() {
            existing.apps_mah =
                Some(existing.apps_mah.unwrap_or(0.0) + comp.apps_mah.unwrap_or(0.0));
        }
        if let (Some(d0), Some(d1)) = (existing.duration_ms, comp.duration_ms) {
            existing.duration_ms = d0.checked_add(d1);
        } else if existing.duration_ms.is_none() {
            existing.duration_ms = comp.duration_ms;
        }
        return;
    }
    list.push(comp);
}

fn push_or_accum_mode_block(
    list: &mut Vec<PowerModeBlock>,
    title: &str,
    comps: Vec<PowerComponentMah>,
) {
    if comps.is_empty() {
        return;
    }
    if let Some(existing) = list.iter_mut().find(|b| b.title == title) {
        for c in comps {
            push_or_accum_component(&mut existing.components, c);
        }
    } else {
        list.push(PowerModeBlock {
            title: title.to_string(),
            components: comps,
        });
    }
}

fn parse_global_colon_line(trimmed: &str) -> Option<PowerComponentMah> {
    let (key, rest) = trimmed.split_once(':')?;
    let key = key.trim();
    if key.is_empty()
        || key.contains('=')
        || key.contains(' ')
        || key == "Capacity"
        || key == "apps"
    {
        return None;
    }
    let mut tokens = rest.split_whitespace();
    let mah = parse_num(tokens.next()?)?;
    let mut apps_mah: Option<f64> = None;
    let mut duration_ms: Option<i64> = None;
    if let Some(a_idx) = rest.find("apps:") {
        let after_apps = rest[a_idx + 5..].trim_start();
        if let Some(t) = after_apps.split_whitespace().next() {
            apps_mah = parse_num(t);
        }
    }
    if let Some(d_idx) = rest.find("duration:") {
        duration_ms = parse_duration_text_ms(rest[d_idx + 9..].trim());
    }
    Some(PowerComponentMah {
        label_zh: unit_zh_name(key).to_string(),
        key: key.to_string(),
        mah,
        apps_mah,
        duration_ms,
    })
}

/// 解析 `key=val [(dur)]` 序列：只收不含 `:` 的主分量；遇到 `(` 在分量后时消费至多 6 个括号 token 提取时长。
fn parse_kv_components(s: &str) -> Vec<PowerComponentMah> {
    let words: Vec<&str> = s.split_whitespace().collect();
    let mut out: Vec<PowerComponentMah> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if w.starts_with('(') {
            // 无前置分量的孤立括号段：跳到 `)`（防把括号内数字误判）。
            while i < words.len() && !words[i].ends_with(')') {
                i += 1;
            }
            i += 1;
            continue;
        }
        let Some((key, val_str)) = w.split_once('=') else {
            i += 1;
            continue;
        };
        let val = parse_num(val_str);
        i += 1;
        let mut dur: Option<i64> = None;
        if i < words.len() && words[i].starts_with('(') {
            let start = i;
            let mut end = None;
            for (j, w) in words.iter().enumerate().skip(start).take(7) {
                if j > start && (w.contains('=') || w.starts_with('(')) {
                    break;
                }
                if w.ends_with(')') {
                    end = Some(j);
                    break;
                }
            }
            if let Some(e) = end {
                let joined = words[start..=e].join(" ");
                if let Some(inner) = joined.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
                    if let Some(d) = parse_duration_text_ms(inner) {
                        dur = Some(d);
                    }
                    i = e + 1;
                } else {
                    // 不是时长括号：回退只消费原词，不吞后续 token。
                    i = start;
                }
            }
        }
        if key.is_empty() || key.contains(':') {
            continue;
        }
        if let Some(mah) = val {
            push_or_accum_component(
                &mut out,
                PowerComponentMah {
                    label_zh: unit_zh_name(key).to_string(),
                    key: key.to_string(),
                    mah,
                    apps_mah: None,
                    duration_ms: dur,
                },
            );
        }
    }
    out
}

fn flush_pending_uid_mode(
    sec: &mut EstimatedPowerSection,
    title: &str,
    comps: &mut Vec<PowerComponentMah>,
) {
    if comps.is_empty() {
        return;
    }
    if let Some(u) = sec.uid_rows.last_mut() {
        push_or_accum_mode_block(&mut u.by_mode, title, std::mem::take(comps));
    } else {
        comps.clear();
    }
}

fn parse_one_section(
    text_from_header_line: &str,
    header_indent: usize,
) -> (EstimatedPowerSection, usize, usize) {
    let mut sec = EstimatedPowerSection {
        capacity_mah: None,
        computed_drain_mah: None,
        actual_drain_mah: None,
        raw_capacity_line: None,
        global_components: Vec::new(),
        global_by_mode: Vec::new(),
        uid_rows: Vec::new(),
    };
    let mut skipped_uids = 0usize;
    let mut consumed_lines = 0usize;
    let mut in_global = false;
    let mut global_mode: Option<String> = None;
    let mut current_uid_valid = false;
    let mut current_uid_inline = false;
    let mut current_uid_mode: Option<String> = None;
    let mut pending_uid_mode_comps: Vec<PowerComponentMah> = Vec::new();
    let mut pending_uid_mode_title: String = String::new();

    for line in text_from_header_line.lines().skip(1) {
        if consumed_lines > 50_000 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            consumed_lines += 1;
            continue;
        }
        let indent = indent_of(line);
        if trimmed.starts_with("---------") || trimmed.starts_with("DUMP OF SERVICE") {
            break;
        }
        // 同级或更浅非 UID 标题 → 段结束。
        if indent <= header_indent && !trimmed.starts_with("UID ") && !trimmed.starts_with('(') {
            break;
        }
        if trimmed.starts_with("Capacity:") {
            sec.raw_capacity_line = Some(trimmed.to_string());
            for part in trimmed.split(',') {
                let part = part.trim();
                if let Some(rest) = part.strip_prefix("Capacity:") {
                    sec.capacity_mah = parse_num(rest.trim());
                } else if let Some(rest) = part.strip_prefix("Computed drain:") {
                    sec.computed_drain_mah = parse_num(rest.trim());
                } else if let Some(rest) = part.strip_prefix("actual drain:") {
                    sec.actual_drain_mah = parse_num(rest.trim());
                }
            }
            consumed_lines += 1;
            continue;
        }
        if trimmed == "Global" {
            flush_pending_uid_mode(
                &mut sec,
                pending_uid_mode_title.as_str(),
                &mut pending_uid_mode_comps,
            );
            in_global = true;
            global_mode = None;
            current_uid_valid = false;
            consumed_lines += 1;
            continue;
        }
        if let Some(uid_rest) = trimmed.strip_prefix("UID ") {
            flush_pending_uid_mode(
                &mut sec,
                pending_uid_mode_title.as_str(),
                &mut pending_uid_mode_comps,
            );
            in_global = false;
            global_mode = None;
            current_uid_mode = None;
            current_uid_inline = false;
            let Some((uid_raw, after_colon)) = uid_rest.split_once(':') else {
                skipped_uids += 1;
                current_uid_valid = false;
                consumed_lines += 1;
                continue;
            };
            let uid_raw = uid_raw.trim();
            let Some(uid) = parse_full_uid(uid_raw) else {
                skipped_uids += 1;
                current_uid_valid = false;
                consumed_lines += 1;
                continue;
            };
            let after_trim = after_colon.trim_start();
            let mut tokens = after_trim.split_whitespace();
            let first_tok = tokens.next();
            let total_mah = first_tok.and_then(parse_num);
            let after_total_str = first_tok.map_or("", |ft| after_trim[ft.len()..].trim_start());
            let mut buckets: Vec<(String, f64)> = Vec::new();
            let rem_tokens: Vec<&str> = tokens.collect();
            for (bi, t) in rem_tokens.iter().enumerate() {
                if let Some(bname) = t.strip_suffix(':') {
                    if matches!(bname, "fg" | "bg" | "fgs" | "cached") {
                        if let Some(val) = rem_tokens.get(bi + 1).and_then(|v| parse_num(v)) {
                            buckets.push((bname.to_string(), val));
                        }
                    }
                }
            }
            let mut inline_comps: Vec<PowerComponentMah> = Vec::new();
            if let (Some(p0), Some(p1)) = (after_total_str.find('('), after_total_str.rfind(')')) {
                if p1 > p0 {
                    let inner = &after_total_str[p0 + 1..p1];
                    if inner.contains('=') {
                        inline_comps = parse_kv_components(inner);
                    }
                }
            }
            current_uid_inline = !inline_comps.is_empty();
            sec.uid_rows.push(PowerUidPowerRow {
                uid,
                uid_raw: uid_raw.to_string(),
                total_mah,
                buckets,
                components: inline_comps,
                by_mode: Vec::new(),
            });
            current_uid_valid = true;
            consumed_lines += 1;
            continue;
        }

        if in_global {
            if trimmed.starts_with('(') && trimmed.ends_with(')') && !trimmed.contains('=') {
                global_mode = Some(trimmed[1..trimmed.len() - 1].trim().to_string());
                consumed_lines += 1;
                continue;
            }
            if let Some(comp) = parse_global_colon_line(trimmed) {
                if let Some(mode) = &global_mode {
                    if let Some(b) = sec.global_by_mode.iter_mut().find(|b| &b.title == mode) {
                        push_or_accum_component(&mut b.components, comp);
                    } else {
                        sec.global_by_mode.push(PowerModeBlock {
                            title: mode.clone(),
                            components: vec![comp],
                        });
                    }
                } else {
                    push_or_accum_component(&mut sec.global_components, comp);
                }
            }
            consumed_lines += 1;
            continue;
        }

        if current_uid_valid && !sec.uid_rows.is_empty() {
            if trimmed.starts_with('(') {
                flush_pending_uid_mode(
                    &mut sec,
                    pending_uid_mode_title.as_str(),
                    &mut pending_uid_mode_comps,
                );
                if let Some(close_p) = trimmed.find(')') {
                    let title = trimmed[1..close_p].trim().to_string();
                    pending_uid_mode_title = title.clone();
                    current_uid_mode = Some(title);
                    let rest = trimmed[close_p + 1..].trim();
                    let comps = parse_kv_components(rest);
                    pending_uid_mode_comps.extend(comps);
                }
            } else {
                let comps = parse_kv_components(trimmed);
                if current_uid_mode.is_some() {
                    pending_uid_mode_comps.extend(comps);
                } else if !current_uid_inline && !comps.is_empty() {
                    if let Some(u) = sec.uid_rows.last_mut() {
                        for c in comps {
                            push_or_accum_component(&mut u.components, c);
                        }
                    }
                }
            }
        }
        consumed_lines += 1;
    }
    flush_pending_uid_mode(
        &mut sec,
        pending_uid_mode_title.as_str(),
        &mut pending_uid_mode_comps,
    );
    (sec, consumed_lines, skipped_uids)
}

pub fn parse_estimated_power_use(text: &str) -> EstimatedPowerParseResult {
    const HEADER: &str = "Estimated power use (mAh):";
    let mut positions: Vec<usize> = Vec::new();
    for (idx, _) in text.match_indices(HEADER) {
        // 必须整行匹配（trim 后恰为标题），防引用文字误命中。
        let ls = text[..idx].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line_end = text[idx..]
            .find('\n')
            .map(|p| idx + p)
            .unwrap_or(text.len());
        if text[ls..line_end].trim() == HEADER {
            positions.push(ls);
        }
    }
    if positions.is_empty() {
        return EstimatedPowerParseResult {
            found: false,
            section_count: 0,
            section: None,
            skipped_uid_rows: 0,
            reason_code: Some("INSUFFICIENT_SAMPLES".to_string()),
            note: "主报告文本中未找到完整的 `Estimated power use (mAh):` 段（非 batterystats 文本输入或格式差异）".to_string(),
        };
    }
    let section_count = positions.len();
    let mut last_good: Option<(EstimatedPowerSection, usize)> = None;
    for ls in &positions {
        let header_indent = indent_of(
            &text[*ls..text[*ls..]
                .find('\n')
                .map(|p| *ls + p)
                .unwrap_or(text.len())],
        );
        let (sec, _consumed, skipped) = parse_one_section(&text[*ls..], header_indent);
        if !sec.global_components.is_empty() || !sec.uid_rows.is_empty() {
            last_good = Some((sec, skipped));
        }
    }
    match last_good {
        Some((sec, skipped)) => {
            let note = if section_count > 1 {
                format!("解析自 `Estimated power use (mAh):` 文本段（全文共 {section_count} 段，取最后一段完整解析）；Estimated 设备端模型口径，不与 measured 库仑计求和")
            } else {
                "解析自 `Estimated power use (mAh):` 文本段；Estimated 设备端模型口径，不与 measured 库仑计求和".to_string()
            };
            EstimatedPowerParseResult {
                found: true,
                section_count,
                section: Some(sec),
                skipped_uid_rows: skipped,
                reason_code: None,
                note,
            }
        }
        None => EstimatedPowerParseResult {
            found: false,
            section_count,
            section: None,
            skipped_uid_rows: 0,
            reason_code: Some("INSUFFICIENT_SAMPLES".to_string()),
            note: "找到 `Estimated power use (mAh):` 标题但段体为空或全部畸形，未产出估算值"
                .to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"  DUMP OF SERVICE batterystats:
  Estimated power use (mAh):
    Capacity: 8442, Computed drain: 82.7, actual drain: 82.7
    Global
    screen: 5.19 apps: 5.19
    cpu: 64.9 apps: 64.8 duration: 19m 45s 437ms 
    camera: 33.2 apps: 33.0 duration: 2m 1s 755ms 
    mobile_radio: 206 apps: 0
      (on battery, screen on)
      screen: 2.60 apps: 2.60
      cpu: 31.2 apps: 31.3 duration: 4m 57s 187ms 
      mobile_radio: 5.39 apps: 0
      (on battery, screen off/doze)
      cpu: 15.1 apps: 14.9 duration: 3m 46s 582ms 
      mobile_radio: 198 apps: 0
  UID u0a147: 35.7 fg: 30.0 (2m 1s 14ms) bg: 3.66 (1m 38s 989ms)
      cpu=2.63 cpu:fg=1.58 cpu:bg=0.703 camera=33.0 (2m 1s 750ms) camera:fg=28.4 (1m 44s 777ms) screen=0.5
      (on battery, screen on) cpu=2.51 cpu:fg=1.58 camera=33.0 (2m 1s 750ms)
      (on battery, screen off/doze) cpu=0.0773 cpu:bg=0.0773 sensors=0.00001
  UID 1000: 23.3 bg: 22.9
      screen=0.467 cpu=22.6 cpu:bg=22.6 wakelock=0.1 (1m 5s)
  UID u10a25: 4.5
      cpu=4.5
  UID bogusId: 99.0
      cpu=99.0
  High precision voltage:
      something: 1.0
  Estimated power use (mAh):
  -------- end --------
"#;

    #[test]
    fn full_uid_and_duration_parse() {
        assert_eq!(parse_full_uid("u0a147"), Some(10147));
        assert_eq!(parse_full_uid("u10a25"), Some(10 * 100_000 + 10025));
        assert_eq!(parse_full_uid("1000"), Some(1000));
        assert_eq!(parse_full_uid("u0i5"), Some(99_005));
        assert_eq!(parse_full_uid("u0s500"), Some(500));
        assert_eq!(parse_full_uid("bogus"), None);
        assert_eq!(
            parse_duration_text_ms("19m 45s 437ms"),
            Some(19 * 60_000 + 45_000 + 437)
        );
        assert_eq!(parse_duration_text_ms("777ms"), Some(777));
        assert_eq!(parse_duration_text_ms("2m 1s 750ms"), Some(121_750));
        assert_eq!(parse_duration_text_ms("on battery, screen on"), None);
    }

    #[test]
    fn parses_global_uid_components_and_modes_without_subkey_double_count() {
        let r = parse_estimated_power_use(SAMPLE);
        assert!(r.found, "{}", r.note);
        assert_eq!(r.section_count, 2);
        let s = r.section.unwrap();
        assert_eq!(s.capacity_mah, Some(8442.0));
        assert_eq!(s.actual_drain_mah, Some(82.7));
        // 全局主分量 4 项，子块数值没有混入主分量
        assert_eq!(s.global_components.len(), 4);
        let radio = s
            .global_components
            .iter()
            .find(|c| c.key == "mobile_radio")
            .unwrap();
        assert!((radio.mah - 206.0).abs() < 1e-9);
        assert_eq!(radio.apps_mah, Some(0.0));
        let cpu = s.global_components.iter().find(|c| c.key == "cpu").unwrap();
        assert_eq!(cpu.duration_ms, Some(19 * 60_000 + 45 * 1000 + 437));
        assert_eq!(s.global_by_mode.len(), 2);
        let doze = s
            .global_by_mode
            .iter()
            .find(|b| b.title == "on battery, screen off/doze")
            .unwrap();
        assert!(
            (doze
                .components
                .iter()
                .find(|c| c.key == "mobile_radio")
                .unwrap()
                .mah
                - 198.0)
                .abs()
                < 1e-9
        );

        // 3 个合法 UID（bogusId 跳过且不污染上一个 UID）
        assert_eq!(s.uid_rows.len(), 3);
        assert_eq!(r.skipped_uid_rows, 1);
        let u0 = &s.uid_rows[0];
        assert_eq!(u0.uid, 10147);
        assert!((u0.total_mah.unwrap() - 35.7).abs() < 1e-9);
        let u0_cpu = u0.components.iter().find(|c| c.key == "cpu").unwrap();
        assert!(
            (u0_cpu.mah - 2.63).abs() < 1e-9,
            "cpu:fg 子键不得累加进 cpu，不得混入 mode 子行: {}",
            u0_cpu.mah
        );
        assert!(u0.components.iter().all(|c| !c.key.contains(':')));
        let cam = u0.components.iter().find(|c| c.key == "camera").unwrap();
        assert!((cam.mah - 33.0).abs() < 1e-9);
        assert_eq!(cam.duration_ms, Some(121_750));
        assert_eq!(u0.by_mode.len(), 2, "两个 UID 子块应归入 by_mode");
        assert_eq!(u0.by_mode[1].title, "on battery, screen off/doze");
        // 1000 行没有被子键/后续畸形行污染
        let u1000 = &s.uid_rows[1];
        assert_eq!(u1000.uid, 1000);
        assert_eq!(u1000.components.len(), 3);
        let u1000_cpu = u1000.components.iter().find(|c| c.key == "cpu").unwrap();
        assert!((u1000_cpu.mah - 22.6).abs() < 1e-9);
        // u10a25 保留 user 位
        assert_eq!(s.uid_rows[2].uid, 1010025);
    }

    #[test]
    fn inline_uid_parens_components_parsed() {
        let text = "  Estimated power use (mAh):\n    Capacity: 3.00, Computed drain: 2.00, actual drain: 2.40-2.46\n    Global\n      screen: 380 apps: 380 duration: 4h 41m 6s 307ms \n      wifi: 1208 apps: 1208\n    UID u0a411: 929 ( screen=236 cpu=0.279 sensors=0.370 wifi=693 wakelock=0.00471 ) \n    UID u0a235: 354 ( screen=63.4 cpu=0.152 wifi=290 ) \n  All partial wake locks:\n";
        let r = parse_estimated_power_use(text);
        assert!(r.found);
        let s = r.section.unwrap();
        assert_eq!(
            s.raw_capacity_line.as_deref(),
            Some("Capacity: 3.00, Computed drain: 2.00, actual drain: 2.40-2.46")
        );
        assert_eq!(s.uid_rows.len(), 2);
        let u0 = &s.uid_rows[0];
        assert_eq!(u0.uid, 10411);
        assert!((u0.total_mah.unwrap() - 929.0).abs() < 1e-9);
        assert_eq!(u0.components.len(), 5);
        let scr = u0.components.iter().find(|c| c.key == "screen").unwrap();
        assert!((scr.mah - 236.0).abs() < 1e-9);
        let wf = u0.components.iter().find(|c| c.key == "wifi").unwrap();
        assert!((wf.mah - 693.0).abs() < 1e-9);
        assert_eq!(u0.by_mode.len(), 0);
    }

    #[test]
    fn missing_or_malformed_does_not_panic() {
        let r = parse_estimated_power_use("random text\nnothing here\n");
        assert!(!r.found);
        assert_eq!(r.reason_code.as_deref(), Some("INSUFFICIENT_SAMPLES"));
        let r2 = parse_estimated_power_use(
            "Estimated power use (mAh):\nUID ???: bad\n  next section:\n",
        );
        assert!(!r2.found);
    }

    #[test]
    fn scans_pwi_c1_extras() {
        let text = "9,0,l,pwi,scrn,5.19,1,0,0\n9,10147,l,pwi,uid,35.7,0,5.19,2.1\n9,10147,l,pwi,uid,2.0,0,0.5,0.1\n9,10148,l,pwi,uid,10.0\n9,0,l,pwi,cpu,62.6,0,0,0\n";
        let s = scan_pwi_c1_extras(text);
        assert_eq!(s.c1_rows, 2);
        assert_eq!(s.short_rows, 1);
        let e = s.by_uid.get(&10147).unwrap();
        assert!((e.0 - 5.69).abs() < 1e-9);
        assert!((e.1 - 2.2).abs() < 1e-9);
        assert_eq!(e.2, 2);
    }

    /// P2-2：UID 行首无数值 → total_mah=None（N/A，绝不假 0）；有数值 → 真实值。
    #[test]
    fn uid_total_mah_missing_is_none_not_zero() {
        let text = "  DUMP OF SERVICE batterystats:\n  Estimated power use (mAh):\n    Capacity: 4000, Computed drain: 10.0, actual drain: 10.0\n  UID u0a147: n/a\n      cpu=2.63 screen=0.5\n  UID u0a148: 4.42 fg: 4.0\n";
        let r = parse_estimated_power_use(text);
        assert!(r.found, "{}", r.note);
        let s = r.section.unwrap();
        let no_total = s.uid_rows.iter().find(|u| u.uid_raw == "u0a147").unwrap();
        assert_eq!(no_total.total_mah, None, "无法拆分不输出假 0");
        assert!(!no_total.components.is_empty(), "分量仍保真");
        let with_total = s.uid_rows.iter().find(|u| u.uid_raw == "u0a148").unwrap();
        assert_eq!(with_total.total_mah, Some(4.42));
    }
}
