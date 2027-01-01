//! history 行解析（M1-2-b）。
//!
//! 锚点：`analyzeData`（GO:2791-2924）、`analyzeHistoryLine`（GO:2927-2971）、
//! `DataRE`（GO:96）。hsp 行的 PII 清洗（GO:2934-2936）、`matchServiceWithPackageInfo`
//! （GO:2941-2943）与 h 行的 `deltaMapping`（GO:2946-2957）为 M1-2-c 补齐。
//! 驱动与溢出重放见 `report`。

use std::collections::HashMap;

use crate::csv_sink::CsvSink;
use crate::delta::DeltaMapping;
use crate::lex::{parse_history_line, parse_string_pool_line, parse_version_line, HistoryEvent};
use crate::scrub::scrub_pii;
use crate::state::{summarize_active_state, ActivitySummary, DeviceState};
use crate::types::ServiceUID;
use crate::uidmap::{match_service_with_package_info, PackageUIDMapping};
use crate::update::update_state;

/// `cutTime = time.Date(2005, time.August, 17, 12, 0, 0, 0, time.UTC)` 的毫秒值
/// （GO:2863）。2005-08-17T12:00:00Z = 1124280000 s = 1_124_280_000_000 ms。
pub const CUT_TIME_MS: i64 = 1_124_280_000_000;

/// `analyzeData`（GO:2791-2924）。
pub fn analyze_data(
    sink: &mut dyn CsvSink,
    state: &mut DeviceState,
    summary: &mut ActivitySummary,
    summaries: &mut Vec<ActivitySummary>,
    idx_map: &HashMap<String, ServiceUID>,
    pum: &PackageUIDMapping,
    line: &str,
) -> Result<(), String> {
    // 事件判定顺序与 GO:2801-2877 一致（RESET → SHUTDOWN → START → TIME → OVERFLOW）。
    let parsed_line = parse_history_line(line);
    let event = match &parsed_line {
        Some(parsed) => parsed.event,
        None => HistoryEvent::Other,
    };

    match event {
        HistoryEvent::ResetTime { time_stamp } => {
            let parsed: i64 = time_stamp
                .parse()
                .map_err(|_| format!("int parsing error for TIME in line:{}", line))?;
            sink.print_all_reset(state.current_time);
            // History string pool 仍有效，其余状态与汇总从头开始。
            if summary.start_time_ms > 0 {
                summarize_active_state(state, summary, summaries, true, "RESET");
            }
            summary.start_time_ms = parsed;
            summary.end_time_ms = parsed;
            state.current_time = parsed;
            return Ok(());
        }
        HistoryEvent::Shutdown => {
            let delta: i64 = parsed_line
                .as_ref()
                .and_then(|p| p.delta_msec.parse::<i64>().ok())
                .ok_or_else(|| format!("int parsing error for timestamp in line:{}", line))?;
            state.current_time = state.current_time.wrapping_add(delta);
            summary.end_time_ms = state.current_time;
            sink.add_reboot_event(state.current_time);
            return Ok(());
        }
        HistoryEvent::Start => {
            sink.print_all_reset(state.current_time);
            if !sink.has_reboot_event() {
                sink.add_reboot_event(state.current_time);
            }
            summarize_active_state(state, summary, summaries, true, "START");
            return Ok(());
        }
        HistoryEvent::Time { time_stamp } => {
            let parsed: i64 = time_stamp
                .parse()
                .map_err(|_| format!("int parsing error for TIME in line:{}", line))?;
            // 周期报告不重置汇总起点。
            if summary.start_time_ms < CUT_TIME_MS && parsed > CUT_TIME_MS {
                summary.start_time_ms = parsed;
                summary.end_time_ms = parsed;
            }
            state.current_time = parsed;
            // SHUTDOWN → START → TIME，故 reboot 事件在此打印。
            sink.print_reboot_event(state.current_time);
            return Ok(());
        }
        HistoryEvent::Overflow => {
            // 历史不再可用（GO:2877-2881；debug 行按 PLAN 省略）。
            return Ok(());
        }
        HistoryEvent::Other => {}
    }

    let parts: Vec<&str> = line.split(',').collect();
    if parts.len() < 3 {
        return Err(format!("unknown format: {}", line));
    }

    let delta: i64 = parts[2]
        .parse()
        .map_err(|_| format!("int parsing error for timestamp in line:{}", line))?;
    state.current_time = state.current_time.wrapping_add(delta);
    summary.end_time_ms = state.current_time;

    if parts.len() >= 4 {
        let mut success = true;
        let mut error_buffer = String::new();
        for part in &parts[3..] {
            if let Some((transition, key, value)) = parse_data_token(part) {
                // `state_1` 的 value 取整段 part（DataRE 不跨空格）。
                let value = if key == "state_1" { *part } else { value };
                if let Err(e) = update_state(
                    sink, state, summary, summaries, idx_map, pum, transition, key, value,
                ) {
                    success = false;
                    error_buffer.push_str(&format!("** Error in {} with {} : {}\n", line, part, e));
                }
            }
        }
        if success {
            return Ok(());
        }
        return Err(error_buffer.trim().to_string());
    } else if parts.len() == 3 {
        return Ok(());
    }
    Err(format!("unknown format: {}", line))
}

/// `analyzeHistoryLine`（GO:2927-2971）。
///
/// hsp 行：`scrubPII` 时先清洗 service（GO:2934-2936），随后 `matchServiceWithPackageInfo`
/// 回填 `Pkg`，错误随行返回但 idxMap 无条件写入（GO:2941-2943）。
/// h 行：先 `analyzeData`，再按行内 timeDelta 记 `deltaMapping`（GO:2946-2957）；
/// timeDelta 解析失败只跳过映射、不改变返回的 err，映射失败仅省略 log。
#[allow(clippy::too_many_arguments)]
pub fn analyze_history_line(
    sink: &mut dyn CsvSink,
    state: &mut DeviceState,
    summary: &mut ActivitySummary,
    summaries: &mut Vec<ActivitySummary>,
    idx_map: &mut HashMap<String, ServiceUID>,
    pum: &PackageUIDMapping,
    delta: &mut DeltaMapping,
    line: &str,
    scrub_pii_requested: bool,
) -> Result<(), String> {
    if let Some(pool) = parse_string_pool_line(line) {
        // P2-5b：Job/WorkManager/ComponentName 形态（含 @ 的 tag/命名空间组件）
        // 复用 bh-domain 唯一判定予以保留，避免 email 正则误脱敏；其余仍 ScrubPII。
        let service = if scrub_pii_requested && !bh_domain::is_job_component_or_tag(pool.service) {
            scrub_pii(pool.service)
        } else {
            pool.service.to_string()
        };
        let mut suid = ServiceUID::new(0, service, pool.uid);
        let ret = match_service_with_package_info(pum, &mut suid);
        idx_map.insert(pool.index.to_string(), suid);
        return ret;
    }
    if parse_history_line(line).is_some() {
        let ret = analyze_data(sink, state, summary, summaries, idx_map, pum, line);
        let time_delta = parse_history_line(line)
            .map(|p| p.delta_msec)
            .unwrap_or_default();
        if let Ok(parsed) = time_delta.parse::<i64>() {
            // addMapping 失败仅记 log（GO:2954-2956），控制流不变。
            let _ = delta.add_mapping(state.current_time, parsed);
        }
        return ret;
    }
    if is_next_line(line) {
        // GO:2958-2963：清空 idxMap（主链不可达，保持等价）。
        idx_map.clear();
        return Ok(());
    }
    if line.starts_with("7,h") {
        // GO:2964-2966：忽略旧版 history。
        return Ok(());
    }
    if parse_version_line(line).is_none() {
        return Err(format!("unknown line format: {}", line));
    }
    Ok(())
}

/// `^NEXT: (\d+)`（GO:2958）。
fn is_next_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("NEXT: ") else {
        return false;
    };
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0
}

/// `DataRE`（GO:96）：`([+-]?)(\w+)(,?(=?(value=\S+))?)` 的最左匹配。
///
/// 返回 `(transition, key, value)`；不匹配的 part 静默跳过（GO:2902-2914）。
pub fn parse_data_token(part: &str) -> Option<(&str, &str, &str)> {
    let bytes = part.as_bytes();
    for start in 0..bytes.len() {
        let (transition, key_start) = if (bytes[start] == b'+' || bytes[start] == b'-')
            && start + 1 < bytes.len()
            && is_word_byte(bytes[start + 1])
        {
            (&part[start..start + 1], start + 1)
        } else if is_word_byte(bytes[start]) {
            ("", start)
        } else {
            continue;
        };

        let mut i = key_start;
        while i < bytes.len() && is_word_byte(bytes[i]) {
            i += 1;
        }
        let key = &part[key_start..i];

        if i < bytes.len() && bytes[i] == b',' {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
        }
        let value_start = i;
        while i < bytes.len() && !is_space_byte(bytes[i]) {
            i += 1;
        }
        let value = &part[value_start..i];
        return Some((transition, key, value));
    }
    None
}

/// Go regexp `\w` 的 ASCII 定义。
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Go regexp `\s` 的 ASCII 定义（`[\t\n\f\r ]`）。
fn is_space_byte(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_token_matches_go_regex_behaviour() {
        assert_eq!(parse_data_token("Bl=46"), Some(("", "Bl", "46")));
        assert_eq!(parse_data_token("+Epr=4"), Some(("+", "Epr", "4")));
        assert_eq!(parse_data_token("-a"), Some(("-", "a", "")));
        assert_eq!(parse_data_token("Bl"), Some(("", "Bl", "")));
        assert_eq!(
            parse_data_token("state_1 name=XO time=0"),
            Some(("", "state_1", ""))
        );
        assert_eq!(parse_data_token(""), None);
        assert_eq!(parse_data_token("-"), None);
        assert_eq!(parse_data_token("\"x\""), Some(("", "x", "\"")));
        assert_eq!(parse_data_token("Wsp=4-way"), Some(("", "Wsp", "4-way")));
    }

    #[test]
    fn next_line_prefix_requires_digits() {
        assert!(is_next_line("NEXT: 3"));
        assert!(is_next_line("NEXT: 12abc"));
        assert!(!is_next_line("NEXT: "));
        assert!(!is_next_line("NEXT:abc"));
    }
}
