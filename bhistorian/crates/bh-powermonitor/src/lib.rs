//! bh-powermonitor（设计 7.2 / 实施文档 §2）
//!
//! M1-6：power monitor（冻结 `powermonitor/power_monitor.go:30-273` 语义迁移，
//! SRC-008/009/010）。两种秒/毫秒格式词法、首行格式/电压状态、可选电压列、
//! raw 区间记录与 canonical CSV（power-monitor-csv/v1）。
//!
//! 受控 API：`parse`（对应冻结 Parse）、`is_valid`/`valid_lines`
//! （对应 IsValid/ValidLines）、`Provenance`/`ParseResult`。
//! 显式安全分歧：固定 UTC 时间窗判定整数时间戳（歧义确定性报错），
//! 不移植冻结 `time.Now()` 猜测，数值不映射为 0。

mod csv;
mod parse;

use bh_domain::ids::SourceId;
use bh_record::StandardRecord;

pub use parse::{is_valid, valid_lines};

/// raw 记录身份来源（PLAN：entry=规范化文件名、line_no=原 1 起始行号）。
pub struct Provenance<'a> {
    pub source_id: &'a SourceId,
    pub entry_name: &'a str,
}

/// 对应冻结 `Parse(f)` 的结果：matched + records/CSV/errors。
pub struct ParseResult {
    /// 至少一行完整解析成功（格式被识别）。
    pub matched: bool,
    /// canonical CSV（LF；header 恒首行；power_monitor_csv_order_key/v1 升序）。
    pub csv: String,
    /// 冻结原文错误（wire 顺序累积）。
    pub errors: Vec<String>,
    /// raw 区间记录（wire 顺序，每行 current 在 power 前）。
    pub records: Vec<StandardRecord>,
}

/// 对应冻结 `Parse(f string)`：识别、逐行解析、区间展开、raw 记录与 CSV。
///
/// - 无有效识别行：matched=false、无错误（冻结早退 `false, "", nil` 语义）。
/// - 检测期歧义整数时间戳/非法分数时间戳：确定性报错（matched=true、无 CSV），
///   不静默成功、数值不映射为 0。
/// - 逐行错误照常累积（wire 顺序），CSV/records 仍按有效行产出（冻结语义），
///   由 engine/CLI 决定丢弃。
/// - 受控输入兼容：仅切掉文件末尾空白行（与 `is_valid` 跳过空白行结论一致），
///   内部空行仍按原 Parse 策略报错；切尾部后保留原有 1 起始行号。
pub fn parse(input: &[u8], provenance: &Provenance<'_>) -> ParseResult {
    let mut lines: Vec<&[u8]> = input.split(|&b| b == b'\n').collect();
    while lines
        .last()
        .is_some_and(|l| parse::trim_space_go(l).is_empty())
    {
        lines.pop();
    }
    let detection = match parse::detect(&lines) {
        Ok(None) => {
            return ParseResult {
                matched: false,
                csv: String::new(),
                errors: Vec::new(),
                records: Vec::new(),
            };
        }
        Err(errors) => {
            return ParseResult {
                matched: true,
                csv: String::new(),
                errors,
                records: Vec::new(),
            };
        }
        Ok(Some(d)) => d,
    };
    let (matched, events, mut errors) = parse::parse_lines(
        &lines,
        detection.mode,
        detection.fractional,
        detection.expect_volts,
    );
    let (intervals, expand_errors) =
        csv::expand_intervals(&events, detection.mode, detection.fractional);
    errors.extend(expand_errors);
    let records = match parse::build_records(&intervals, provenance) {
        Ok(records) => records,
        Err(e) => {
            errors.push(e);
            Vec::new()
        }
    };
    let csv = csv::render_csv(&intervals);
    ParseResult {
        matched,
        csv,
        errors,
        records,
    }
}
