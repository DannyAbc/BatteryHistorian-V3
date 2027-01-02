//! bh-timelines：M1-7 时间线（broadcasts／dmesg／wearable／activity）冻结语义迁移。
//! 共享件（SubexpNames／csv.State 子集／TimeStampToMs 链）同批打底；时区经
//! chrono/chrono-tz 内嵌 IANA 库解析，运行时不调用 Python/Go。受控导出 `ParseResult`／`ActivityResult` 型。

pub mod activity;
pub mod broadcasts;
pub mod btime;
pub mod connectivity_facts;
pub mod csvline;
pub mod dmesg;
pub mod packages;
pub mod subexp;
pub mod supplemental;
pub mod suspend_chain;
pub mod wearable;

pub use activity::{parse_activity, parse_activity_sections, ActivityLog, ActivityResult};
pub use broadcasts::BroadcastDetailed;

/// 含现代 report summary skipped/valid 计数的 broadcasts 完整结果。
pub fn parse_broadcasts_detailed(f: &str) -> BroadcastDetailed {
    broadcasts::parse_detailed(f)
}

/// 三提取统一结果：CSV（含 header 首行、逐行 LF）、错误（wire 序）、
/// dmesg StartMs、wearable valid（broadcasts/dmesg 恒 true）。
#[derive(Debug)]
pub struct ParseResult {
    pub csv: String,
    pub errors: Vec<String>,
    pub start_ms: i64,
    pub valid: bool,
}

/// broadcasts：任一错误与 CSV 并存收集；无匹配输入也成功输出 header-only。
pub fn parse_broadcasts(f: &str) -> ParseResult {
    let (csv, errors) = broadcasts::parse(f);
    ParseResult {
        csv,
        errors,
        start_ms: 0,
        valid: true,
    }
}

/// dmesg：StartMs＝首个事件的 unix ms（无锚点时为 0）。
pub fn parse_dmesg(f: &str) -> ParseResult {
    let d = dmesg::parse(f);
    ParseResult {
        csv: d.csv,
        errors: d.errors,
        start_ms: d.start_ms,
        valid: true,
    }
}

/// wearable：`loc` 为合法 IANA 时区名（非法名返回 `valid=false` 与明确错误）。
pub fn parse_wearable(f: &str, loc: &str) -> ParseResult {
    let (valid, csv, errors) = wearable::parse(f, loc);
    ParseResult {
        csv,
        errors,
        start_ms: 0,
        valid,
    }
}
