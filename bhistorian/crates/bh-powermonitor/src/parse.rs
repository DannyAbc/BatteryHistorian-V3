//! M1-6 解析侧：冻结 `powermonitor/power_monitor.go:30-273` 词法/状态/raw 语义迁移。
//!
//! 词法忠实口径（regexp/syntax/doc.go:116-118）：`\d=[0-9]`、`\s=[\t\n\f\r ]`；
//! 行匹配 `^(?P<timeStamp>\d+)(?P<fractional>([.]\d+)?)\s+(?P<current>-?(\d*[.])?\d+)\s*
//! (?P<voltage>-?(\d*[.])?\d+)?\s*$` 按 Go/Perl leftmost-first（贪心优先回溯）语义
//! 手写移植，不引入第三方正则依赖。时间戳解析为 Go `time.ParseDuration`
//! （format.go:1556-1731）单段等价移植，`durToMs` 向零截断。
//!
//! 显式安全分歧（PLAN 语义契约）：不移植冻结 `:80-86` 的 `time.Now()` 猜测；
//! 整数时间戳以固定窗 `[2000-01-01,2100-01-01)` UTC 判定，恰好一个候选才选格式，
//! 否则确定性报 `ambiguous integer timestamp`，数值不映射为 0。

use std::collections::BTreeMap;

use bh_domain::entity::EntityKey;
use bh_domain::ids::RecordKind;
use bh_domain::order::CanonicalOrderKey;
use bh_domain::quality::Quality;
use bh_domain::scope::AggregationScope;
use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};
use bh_provenance::derive::{record_id_v1, RecordIdInputs};
use bh_record::{RecordValue, StandardRecord};

use crate::csv::Interval;
use crate::Provenance;

/// 时间戳格式（冻结 secondFmt / millisecondFmt）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Seconds,
    Millis,
}

/// 整数时间戳固定窗（UTC [2000-01-01,2100-01-01)）：秒窗与毫秒窗互不相交。
pub(crate) const SECS_WINDOW: (i64, i64) = (946_684_800, 4_102_444_800);
pub(crate) const MILLIS_WINDOW: (i64, i64) = (946_684_800_000, 4_102_444_800_000);
/// 分数秒窗（纳秒）：分数秒也须在秒窗。
const SECS_WINDOW_NS: (i64, i64) = (946_684_800_000_000_000, 4_102_444_800_000_000_000);

const NANOS_PER_SECOND: u64 = 1_000_000_000;
const NANOS_PER_MILLI: u64 = 1_000_000;

/// 一条有效 wire 行的解析结果（raw 区间记录的输入）。
pub(crate) struct WireEvent {
    /// 冻结 ParseDuration 结果（epoch 起纳秒，非负）。
    pub(crate) ts_ns: i64,
    /// 原 1 起始行号（不得用数组下标代替来源行号）。
    pub(crate) line_no: u64,
    pub(crate) current_ma: f64,
    pub(crate) voltage_v: Option<f64>,
    pub(crate) power_mw: Option<f64>,
}

// ---------------------------------------------------------------------------
// 词法：powerMonitorRE 的 leftmost-first 回溯移植
// ---------------------------------------------------------------------------

/// `\d` = [0-9]（regexp/syntax/doc.go:116）。
fn is_digit(b: u8) -> bool {
    b.is_ascii_digit()
}

/// `\s` = [\t\n\f\r ]（regexp/syntax/doc.go:118，注意不含 \v）。
fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

/// 正则捕获组（Go SubexpNames 同义）。
pub(crate) struct Caps<'a> {
    pub(crate) time_stamp: &'a [u8],
    pub(crate) fractional: &'a [u8],
    pub(crate) current: &'a [u8],
    /// 空切片 = 电压列未出现。
    pub(crate) voltage: &'a [u8],
}

/// `-?(\d*[.])?\d+` 的候选匹配（leftmost-first 贪心优先顺序）。
/// `start` 为捕获起点（含负号），`pos` 为数字段起点。
fn num_options(l: &[u8], pos: usize) -> Vec<(usize, &[u8])> {
    let mut out = Vec::new();
    // `-?` 贪心：先带负号。
    if pos < l.len() && l[pos] == b'-' {
        num_body_options(l, pos, pos + 1, &mut out);
    }
    num_body_options(l, pos, pos, &mut out);
    out
}

fn num_body_options<'a>(l: &'a [u8], start: usize, pos: usize, out: &mut Vec<(usize, &'a [u8])>) {
    let run = |p: usize| {
        let mut e = p;
        while e < l.len() && is_digit(l[e]) {
            e += 1;
        }
        e
    };
    // `(\d*[.])?` 贪心：先带小数点，`\d*` 最长优先。
    let dot_run = run(pos);
    for m in (0..=dot_run - pos).rev() {
        let at = pos + m;
        if at < l.len() && l[at] == b'.' {
            let frac_run = run(at + 1);
            for f in (1..=frac_run - (at + 1)).rev() {
                out.push((at + 1 + f, &l[start..at + 1 + f]));
            }
        }
    }
    // 不带小数点。
    let int_run = run(pos);
    for f in (1..=int_run - pos).rev() {
        out.push((pos + f, &l[start..pos + f]));
    }
}

/// 行匹配（PowerMonitorRE 等价）；成功返回四捕获。
pub(crate) fn match_line(l: &[u8]) -> Option<Caps<'_>> {
    let n = l.len();
    let run = |p: usize| {
        let mut e = p;
        while e < n && is_digit(l[e]) {
            e += 1;
        }
        e
    };
    let ws_run = |p: usize| {
        let mut e = p;
        while e < n && is_space(l[e]) {
            e += 1;
        }
        e
    };
    // `\d+`（最长优先）
    let a_end_max = run(0);
    for a_len in (1..=a_end_max).rev() {
        // `([.]\d+)?`（带点优先，`\d+` 最长优先；后必接 `\s+`）
        let mut b_opts: Vec<usize> = Vec::new();
        if a_len < n && l[a_len] == b'.' {
            let frac_end = run(a_len + 1);
            for f in (1..=frac_end - (a_len + 1)).rev() {
                b_opts.push(a_len + 1 + f);
            }
        }
        b_opts.push(a_len); // 不带小数
        for b_end in b_opts {
            // `\s+`（最长优先，至少 1）
            let s_max = ws_run(b_end);
            for c_len in (1..=s_max - b_end).rev() {
                let cur_start = b_end + c_len;
                for (cur_end, cur) in num_options(l, cur_start) {
                    // `\s*`（最长优先）
                    let g_max = ws_run(cur_end);
                    for g_len in (0..=g_max - cur_end).rev() {
                        let v_start = cur_end + g_len;
                        // voltage 可选（贪心先尝试）
                        let mut v_opts: Vec<(usize, &[u8])> = num_options(l, v_start);
                        v_opts.push((v_start, &l[v_start..v_start]));
                        for (v_end, volt) in v_opts {
                            // `\s*$`
                            let i_max = ws_run(v_end);
                            for i_len in (0..=i_max - v_end).rev() {
                                if v_end + i_len == n {
                                    return Some(Caps {
                                        time_stamp: &l[..a_len],
                                        fractional: &l[a_len..b_end],
                                        current: cur,
                                        voltage: volt,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Go strconv/regexp 辅助移植
// ---------------------------------------------------------------------------

/// Go `%q`（strconv.Quote）逐字节移植：ASCII 精确，非 ASCII 尽力保留可打印字面。
pub(crate) fn go_quote(s: &[u8]) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x07 => out.push_str("\\a"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x0b => out.push_str("\\v"),
            0x20..=0x7e => out.push(b as char),
            _ if b < 0x20 || b == 0x7f => out.push_str(&format!("\\x{b:02x}")),
            _ => {
                match std::str::from_utf8(&s[i..])
                    .ok()
                    .and_then(|t| t.chars().next().map(|c| (c, c.len_utf8())))
                {
                    Some((c, len)) if !c.is_control() => {
                        out.push(c);
                        i += len - 1;
                    }
                    Some((c, len)) if (c as u32) < 0x10000 => {
                        out.push_str(&format!("\\u{:04x}", c as u32));
                        i += len - 1;
                    }
                    Some((c, len)) => {
                        out.push_str(&format!("\\U{:08x}", c as u32));
                        i += len - 1;
                    }
                    None => out.push_str(&format!("\\x{b:02x}")),
                }
            }
        }
        i += 1;
    }
    out.push('"');
    out
}

/// Go `leadingInt`（format.go:1556-1575）移植。
fn leading_int(s: &[u8]) -> Result<u64, ()> {
    let mut x: u64 = 0;
    for &c in s {
        if !is_digit(c) {
            break;
        }
        if x > (1u64 << 63) / 10 {
            return Err(());
        }
        x = x * 10 + u64::from(c - b'0');
        if x > 1u64 << 63 {
            return Err(());
        }
    }
    Ok(x)
}

/// Go `leadingFraction`（format.go:1577-1606）移植：溢出后停止累积精度。
fn leading_fraction(s: &[u8]) -> (u64, f64) {
    let mut x: u64 = 0;
    let mut scale: f64 = 1.0;
    let mut overflow = false;
    for &c in s {
        if !is_digit(c) {
            break;
        }
        if overflow {
            continue;
        }
        if x > ((1u64 << 63) - 1) / 10 {
            overflow = true;
            continue;
        }
        let y = x * 10 + u64::from(c - b'0');
        if y > 1u64 << 63 {
            overflow = true;
            continue;
        }
        x = y;
        scale *= 10.0;
    }
    (x, scale)
}

/// Go `time.ParseDuration`（format.go:1634-1731）单段等价移植：
/// `<int 段><可选 .frac 段><unit>`，unit 仅 "s"/"ms"。返回纳秒（≤ i64::MAX）。
pub(crate) fn duration_ns(int_digits: &[u8], frac: &[u8], unit: u64) -> Result<i64, ()> {
    let frac_digits: &[u8] = if frac.is_empty() { &[] } else { &frac[1..] };
    let mut v = leading_int(int_digits)?;
    if v > (1u64 << 63) / unit {
        return Err(());
    }
    v *= unit;
    let (f, scale) = leading_fraction(frac_digits);
    if f > 0 {
        // Go：v += uint64(float64(f) * (float64(unit) / scale))（u64 回绕 + 上限检查）
        let prod = f as f64 * (unit as f64 / scale);
        if !prod.is_finite() || prod < 0.0 || prod > u64::MAX as f64 {
            return Err(());
        }
        v = v.wrapping_add(prod as u64);
        if v > 1u64 << 63 {
            return Err(());
        }
    }
    if v > (1u64 << 63) - 1 {
        return Err(());
    }
    Ok(v as i64)
}

/// Go `strconv.ParseFloat(s, 64)` 对正则词法子集的移植：语法恒有效（正则已限），
/// 越界（溢出/下溢为零）按 ErrRange 处理——失败即错误，不映射为 0。
pub(crate) fn parse_float(s: &[u8]) -> Option<f64> {
    let text = std::str::from_utf8(s).ok()?;
    let v: f64 = text.parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    if v == 0.0 && text.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
        // 下溢到 0：Go ParseFloat 报 ErrRange，保持失败语义。
        return None;
    }
    Some(v)
}

/// Go `strconv.ParseInt(s, 10, 64)` 对纯数字段的移植。
pub(crate) fn parse_int64(s: &[u8]) -> Result<i64, ()> {
    if s.is_empty() || !s.iter().all(|&b| is_digit(b)) {
        return Err(());
    }
    let text = std::str::from_utf8(s).map_err(|_| ())?;
    text.parse::<i64>().map_err(|_| ())
}

// ---------------------------------------------------------------------------
// 固定窗判定（PLAN 显式安全分歧）
// ---------------------------------------------------------------------------

/// 整数时间戳单位判定：恰好一个候选才选该格式，否则 None（歧义报错）。
pub(crate) fn window_unit(v: i64) -> Option<Mode> {
    let in_secs = v >= SECS_WINDOW.0 && v < SECS_WINDOW.1;
    let in_millis = v >= MILLIS_WINDOW.0 && v < MILLIS_WINDOW.1;
    match (in_secs, in_millis) {
        (true, false) => Some(Mode::Seconds),
        (false, true) => Some(Mode::Millis),
        _ => None,
    }
}

fn in_secs_window_ns(ns: i64) -> bool {
    ns >= SECS_WINDOW_NS.0 && ns < SECS_WINDOW_NS.1
}

// ---------------------------------------------------------------------------
// 状态机（冻结 Parse/parseFile）
// ---------------------------------------------------------------------------

/// 冻结 `durToMs`：向零截断到毫秒。
pub(crate) fn dur_to_ms(ns: i64) -> i64 {
    ns / 1_000_000
}

/// 单行解析结果。
enum LineOutcome {
    Event(WireEvent),
    Error(String),
}

/// 对单行执行冻结 parseFile 循环体的逐行语义。
fn parse_line(
    l: &[u8],
    line_no: u64,
    mode: Mode,
    fractional: bool,
    expect_volts: bool,
) -> LineOutcome {
    let Some(caps) = match_line(l) else {
        return LineOutcome::Error(format!(
            "line did not match format: unix_timestamp current optional_voltage : {}",
            go_quote(l)
        ));
    };
    let has_fractional = !caps.fractional.is_empty();
    if fractional != has_fractional {
        return LineOutcome::Error(format!(
            "timestamp {} does not match fractional mode {}",
            go_quote(l),
            fractional
        ));
    }
    // 时间戳：分数行须在秒窗；整数行逐行做固定窗单位判定。
    let ts_ns = if has_fractional {
        match duration_ns(caps.time_stamp, caps.fractional, NANOS_PER_SECOND) {
            Ok(ns) if in_secs_window_ns(ns) => ns,
            _ => {
                return LineOutcome::Error(format!("could not parse timestamp {}", go_quote(l)));
            }
        }
    } else {
        let ts = match parse_int64(caps.time_stamp) {
            Ok(v) => v,
            Err(()) => {
                return LineOutcome::Error(format!("could not parse timestamp {}", go_quote(l)));
            }
        };
        match window_unit(ts) {
            Some(u) if u == mode => match duration_ns(caps.time_stamp, &[], unit_ns(mode)) {
                Ok(ns) => ns,
                Err(()) => {
                    return LineOutcome::Error(format!(
                        "could not parse timestamp {}",
                        go_quote(l)
                    ));
                }
            },
            Some(_) => {
                return LineOutcome::Error(format!(
                    "timestamp {} mixes second and millisecond formats",
                    go_quote(l)
                ));
            }
            None => {
                return LineOutcome::Error(format!(
                    "ambiguous integer timestamp {}: cannot determine seconds or milliseconds",
                    go_quote(caps.time_stamp)
                ));
            }
        }
    };
    let current = match parse_float(caps.current) {
        Some(v) => v,
        None => {
            return LineOutcome::Error(format!("could not parse current {}", go_quote(l)));
        }
    };
    let volts = if !caps.voltage.is_empty() {
        if !expect_volts {
            return LineOutcome::Error("found unexpected voltage column".to_string());
        }
        match parse_float(caps.voltage) {
            Some(v) => Some(v),
            None => {
                return LineOutcome::Error(format!(
                    "could not parse voltage {}, got err: strconv.ParseFloat: parsing {}: value out of range",
                    go_quote(caps.voltage),
                    go_quote(caps.voltage)
                ));
            }
        }
    } else if expect_volts {
        return LineOutcome::Error("expected voltage column but was missing".to_string());
    } else {
        None
    };
    // 单位换算（冻结 :140-152）：秒格式 A→mA ×1000；毫秒格式 mV→V ÷1000。
    // 换算/乘积检查非有限：失败即错误，不饱和、不置 0。
    let (ma, volts_v) = match mode {
        Mode::Seconds => {
            let ma = current * 1000.0;
            if !ma.is_finite() {
                return LineOutcome::Error(format!("could not parse current {}", go_quote(l)));
            }
            (ma, volts)
        }
        Mode::Millis => {
            let vv = volts.map(|v| v / 1000.0);
            if let Some(v) = vv {
                if !v.is_finite() {
                    return LineOutcome::Error(format!(
                        "could not parse voltage {}, got err: strconv.ParseFloat: parsing {}: value out of range",
                        go_quote(caps.voltage),
                        go_quote(caps.voltage)
                    ));
                }
            }
            (current, vv)
        }
    };
    let power_mw = match volts_v {
        Some(v) => {
            let p = ma * v;
            if !p.is_finite() {
                return LineOutcome::Error(format!("could not parse current {}", go_quote(l)));
            }
            Some(p)
        }
        None => None,
    };
    LineOutcome::Event(WireEvent {
        ts_ns,
        line_no,
        current_ma: ma,
        voltage_v: volts_v,
        power_mw,
    })
}

fn unit_ns(mode: Mode) -> u64 {
    match mode {
        Mode::Seconds => NANOS_PER_SECOND,
        Mode::Millis => NANOS_PER_MILLI,
    }
}

/// 检测结果（首行格式与电压状态）。
pub(crate) struct Detection {
    pub(crate) mode: Mode,
    pub(crate) fractional: bool,
    pub(crate) expect_volts: bool,
}

/// 冻结 Parse 首个有效行识别（:57-93）＋固定窗安全分歧。
/// 返回 `Err(errors)` 表示检测期歧义/非法时间戳已确定性报错（不静默成功）。
pub(crate) fn detect(lines: &[&[u8]]) -> Result<Option<Detection>, Vec<String>> {
    for l in lines {
        let Some(caps) = match_line(l) else {
            continue;
        };
        // 首个正则匹配且整数部分可转 int64 的行确定格式与 expectVolts。
        let Ok(ts) = parse_int64(caps.time_stamp) else {
            continue;
        };
        let expect_volts = !caps.voltage.is_empty();
        if !caps.fractional.is_empty() {
            // 有分数必为秒；分数秒也须在秒窗。
            return match duration_ns(caps.time_stamp, caps.fractional, NANOS_PER_SECOND) {
                Ok(ns) if in_secs_window_ns(ns) => Ok(Some(Detection {
                    mode: Mode::Seconds,
                    fractional: true,
                    expect_volts,
                })),
                _ => Err(vec![format!("could not parse timestamp {}", go_quote(l))]),
            };
        }
        // 整数时间戳以固定窗判定：恰好一个候选才选该格式。
        return match window_unit(ts) {
            Some(mode) => Ok(Some(Detection {
                mode,
                fractional: false,
                expect_volts,
            })),
            None => Err(vec![format!(
                "ambiguous integer timestamp {}: cannot determine seconds or milliseconds",
                go_quote(caps.time_stamp)
            )]),
        };
    }
    Ok(None)
}

/// 逐行解析（冻结 parseFile 主循环），wire 顺序累积事件与错误。
pub(crate) fn parse_lines(
    lines: &[&[u8]],
    mode: Mode,
    fractional: bool,
    expect_volts: bool,
) -> (bool, Vec<WireEvent>, Vec<String>) {
    let mut matched = false;
    let mut events = Vec::new();
    let mut errors = Vec::new();
    for (idx, l) in lines.iter().enumerate() {
        match parse_line(l, idx as u64 + 1, mode, fractional, expect_volts) {
            LineOutcome::Event(ev) => {
                matched = true;
                events.push(ev);
            }
            LineOutcome::Error(e) => errors.push(e),
        }
    }
    (matched, events, errors)
}

// ---------------------------------------------------------------------------
// raw 区间记录（PLAN：record_id_v1 + entry/line_no + start/end/value 语义字段）
// ---------------------------------------------------------------------------

/// 从区间行构造 raw StandardRecord（每区间 current 一条、有电压再 power 一条）。
pub(crate) fn build_records(
    intervals: &[Interval],
    provenance: &Provenance<'_>,
) -> Result<Vec<StandardRecord>, String> {
    let scope = AggregationScope::since_charged();
    let scope_key = scope.scope_key();
    let mut out = Vec::new();
    for iv in intervals {
        let start_us = iv
            .start_ms
            .checked_mul(1000)
            .ok_or_else(|| format!("could not parse timestamp \"line {}\"", iv.line_no))?;
        let mut current_values = BTreeMap::new();
        current_values.insert("end_time_ms".to_string(), RecordValue::Int(iv.end_ms));
        current_values.insert("current_ma".to_string(), RecordValue::Float(iv.current_ma));
        if let Some(v) = iv.voltage_v {
            current_values.insert("voltage_v".to_string(), RecordValue::Float(v));
        }
        out.push(build_record(
            &scope,
            &scope_key,
            provenance,
            iv.line_no,
            start_us,
            "powermonitor.current",
            current_values,
            iv.current_ma,
        )?);
        if let Some(power_mw) = iv.power_mw {
            let mut power_values = BTreeMap::new();
            power_values.insert("end_time_ms".to_string(), RecordValue::Int(iv.end_ms));
            power_values.insert("power_mw".to_string(), RecordValue::Float(power_mw));
            out.push(build_record(
                &scope,
                &scope_key,
                provenance,
                iv.line_no,
                start_us,
                "powermonitor.power",
                power_values,
                power_mw,
            )?);
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn build_record(
    scope: &AggregationScope,
    scope_key: &str,
    provenance: &Provenance<'_>,
    line_no: u64,
    start_us: i64,
    metric_name: &str,
    values: BTreeMap<String, RecordValue>,
    value: f64,
) -> Result<StandardRecord, String> {
    let end_ms = match values.get("end_time_ms") {
        Some(RecordValue::Int(v)) => *v,
        _ => return Err(format!("could not parse timestamp \"line {line_no}\"")),
    };
    let start_us_s = start_us.to_string();
    let end_ms_s = end_ms.to_string();
    let value_s = value.to_string();
    let semantic: Vec<(&str, &str)> = vec![
        ("start_us", start_us_s.as_str()),
        ("end_ms", end_ms_s.as_str()),
        ("value", value_s.as_str()),
    ];
    let record_id = record_id_v1(&RecordIdInputs {
        source_id: provenance.source_id,
        entry_name: Some(provenance.entry_name),
        byte_offset: None,
        line_no: Some(line_no),
        record_kind: RecordKind::Interval,
        entity_key: "",
        metric_name,
        scope_key,
        semantic: &semantic,
    });
    Ok(StandardRecord {
        id: record_id,
        order_key: CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: Some(start_us),
            entity_key: EntityKey(String::new()),
            record_kind: RecordKind::Interval,
            metric_name: metric_name.to_string(),
            scope_key: scope_key.to_string(),
            source_id: *provenance.source_id,
            record_id,
        },
        scope: scope.clone(),
        time: Some(TimePoint::new(
            Clock::WallClock,
            start_us,
            SegmentId(1),
            TimeQuality::Exact,
        )),
        values,
        quality: Quality::measured(),
        warnings: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// IsValid / ValidLines（:243-273）：TrimSpace 后跳空，与 Parse 的无 trim 行为不同
// ---------------------------------------------------------------------------

/// Go `strings.TrimSpace`（unicode.IsSpace）近似：ASCII 空白 + Unicode White_Space。
pub(crate) fn trim_space_go(l: &[u8]) -> &[u8] {
    let is_ws = |c: char| c.is_whitespace();
    if let Ok(text) = std::str::from_utf8(l) {
        let trimmed = text.trim_matches(is_ws);
        let start = trimmed.as_ptr() as usize - text.as_ptr() as usize;
        return &l[start..start + trimmed.len()];
    }
    // 非法 UTF-8：退到 ASCII 空白集（非法字节不修剪）。
    let mut begin = 0;
    let mut end = l.len();
    let ascii_ws = |b: u8| matches!(b, b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b' ');
    while begin < end && ascii_ws(l[begin]) {
        begin += 1;
    }
    while end > begin && ascii_ws(l[end - 1]) {
        end -= 1;
    }
    &l[begin..end]
}

/// 对应冻结 `IsValid`：TrimSpace 后跳过空行，至少一匹配且所有非空行匹配。
pub fn is_valid(input: &[u8]) -> bool {
    let mut m = false;
    for l in input.split(|&b| b == b'\n') {
        let t = trim_space_go(l);
        if t.is_empty() {
            continue;
        }
        if match_line(t).is_none() {
            return false;
        }
        m = true;
    }
    m
}

/// 对应冻结 `ValidLines`：返回匹配行的 trim 文本。
pub fn valid_lines(input: &[u8]) -> Vec<String> {
    let mut valid = Vec::new();
    for l in input.split(|&b| b == b'\n') {
        let t = trim_space_go(l);
        if t.is_empty() {
            continue;
        }
        if match_line(t).is_some() {
            valid.push(String::from_utf8_lossy(t).into_owned());
        }
    }
    valid
}
