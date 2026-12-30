//! BH 对齐表格面板的序列化 DTO（独立于 `#timeline-data`，供离线原生 JS 渲染 `#tl-bottom`）。
//! 仅用于 `--history-input` 的 read-time 报告呈现，不改变 canonical `records/v1`。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const CELL_PLAIN: u8 = 0;
pub const CELL_NORM_TIME: u8 = 1;
pub const CELL_NORM_VAL: u8 = 2;
pub const CELL_NORM_PCT: u8 = 3;

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhRow {
    #[serde(rename = "c")]
    pub cells: Vec<String>,
    #[serde(default, rename = "t", skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<String>,
    #[serde(default, rename = "cls", skip_serializing_if = "String::is_empty")]
    pub row_class: String,
    #[serde(default, rename = "j", skip_serializing_if = "String::is_empty")]
    pub data_jump: String,
    #[serde(default, rename = "hb", skip_serializing_if = "Vec::is_empty")]
    pub hist_cols: Vec<usize>,
}

impl BhRow {
    pub fn new(cells: Vec<String>) -> Self {
        Self {
            cells,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BhTable {
    #[serde(default, rename = "id", skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub classes: Vec<String>,
    pub headers: Vec<String>,
    #[serde(default, rename = "ht", skip_serializing_if = "Vec::is_empty")]
    pub header_tags: Vec<String>,
    #[serde(default, rename = "hc", skip_serializing_if = "Vec::is_empty")]
    pub header_classes: Vec<String>,
    #[serde(default, rename = "hti", skip_serializing_if = "Vec::is_empty")]
    pub header_titles: Vec<String>,
    #[serde(default, rename = "cw", skip_serializing_if = "Vec::is_empty")]
    pub col_widths: Vec<String>,
    #[serde(default, rename = "nk", skip_serializing_if = "Vec::is_empty")]
    pub norm_kinds: Vec<u8>,
    pub rows: Vec<BhRow>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_paging: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_ordering: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_searching: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_info: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_zero_col1: bool,
    #[serde(
        default = "default_page_size",
        skip_serializing_if = "is_default_page_size"
    )]
    pub page_size: usize,
    #[serde(default, rename = "cid", skip_serializing_if = "String::is_empty")]
    pub container_id: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub initially_hidden: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_header: bool,
}

fn default_page_size() -> usize {
    5
}
fn is_default_page_size(v: &usize) -> bool {
    *v == 5
}

impl Default for BhTable {
    fn default() -> Self {
        Self {
            id: String::new(),
            classes: Vec::new(),
            headers: Vec::new(),
            header_tags: Vec::new(),
            header_classes: Vec::new(),
            header_titles: Vec::new(),
            col_widths: Vec::new(),
            norm_kinds: Vec::new(),
            rows: Vec::new(),
            no_paging: false,
            no_ordering: false,
            no_searching: false,
            no_info: false,
            hide_zero_col1: false,
            page_size: 5,
            container_id: String::new(),
            initially_hidden: false,
            no_header: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhSubBlock {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub heading: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<BhTable>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BhSectionKind {
    #[default]
    Summary,
    Inline,
    SortedApps,
    PowerStates,
}

impl BhSectionKind {
    pub fn collapsible(self) -> bool {
        matches!(self, Self::Inline | Self::PowerStates)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BhSection {
    pub id: String,
    #[serde(default, rename = "oid", skip_serializing_if = "String::is_empty")]
    pub official_id: String,
    pub title: String,
    pub kind: BhSectionKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<BhTable>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<BhSubBlock>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub default_expanded: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub initially_hidden: bool,
}

impl Default for BhSection {
    fn default() -> Self {
        Self {
            id: String::new(),
            official_id: String::new(),
            title: String::new(),
            kind: BhSectionKind::Summary,
            tables: Vec::new(),
            blocks: Vec::new(),
            mode: String::new(),
            default_expanded: false,
            initially_hidden: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhSidebarItem {
    pub section_id: String,
    pub text: String,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub visible: bool,
}

fn default_true() -> bool {
    true
}
fn is_true(v: &bool) -> bool {
    *v
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhSystemData {
    pub realtime_text: String,
    pub sections: Vec<BhSection>,
    pub sidebar: Vec<BhSidebarItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BhHistoryOverview {
    pub index: usize,
    pub level_drop: i64,
    pub rate_text: String,
    pub duration_text: String,
    pub start_text: String,
    pub end_text: String,
    pub option_text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhHistorySummary {
    pub index: usize,
    pub overview: BhHistoryOverview,
    pub sections: Vec<BhSection>,
    pub sidebar: Vec<BhSidebarItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhHistoryData {
    pub count: usize,
    pub summaries: Vec<BhHistorySummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhAppEntry {
    pub uid: i64,
    pub name: String,
    pub option_label: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sort_vals: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhSortOption {
    pub value: String,
    pub label: String,
    #[serde(default, rename = "type", skip_serializing_if = "String::is_empty")]
    pub data_type: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhAppProfile {
    pub uid: i64,
    pub sections: Vec<BhSection>,
    pub sidebar: Vec<BhSidebarItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhAppData {
    #[serde(default)]
    pub apps: Vec<BhAppEntry>,
    #[serde(default)]
    pub sort_options: Vec<BhSortOption>,
    #[serde(default)]
    pub profiles: Vec<BhAppProfile>,
    #[serde(default)]
    pub device_capacity_mah: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BhReportData {
    pub system: BhSystemData,
    #[serde(default)]
    pub history: BhHistoryData,
    #[serde(default)]
    pub app: BhAppData,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn fmt_frac_u64(v: u64, prec: u32) -> (String, u64) {
    let mut digs = Vec::with_capacity(prec as usize);
    let mut x = v;
    for _ in 0..prec {
        digs.push(b'0' + (x % 10) as u8);
        x /= 10;
    }
    digs.reverse();
    while digs.last() == Some(&b'0') {
        digs.pop();
    }
    let frac = if digs.is_empty() {
        String::new()
    } else {
        format!(".{}", String::from_utf8(digs).unwrap_or_default())
    };
    (frac, x)
}

/// Go `time.Duration.String()`（输入为整数毫秒）。
pub fn go_duration_string_ms(ms: i64) -> String {
    if ms == 0 {
        return "0s".to_string();
    }
    let neg = ms < 0;
    let u = ms.unsigned_abs() * 1_000_000u64;
    let mut s = if u < 1_000_000_000 {
        let (prec, unit) = if u < 1_000 {
            (0u32, "ns")
        } else if u < 1_000_000 {
            (3u32, "µs")
        } else {
            (6u32, "ms")
        };
        let (frac, int_part) = fmt_frac_u64(u, prec);
        format!("{int_part}{frac}{unit}")
    } else {
        let (frac, mut v) = fmt_frac_u64(u, 9);
        let secs = v % 60;
        v /= 60;
        let mut head = String::new();
        if v > 0 {
            let mins = v % 60;
            v /= 60;
            if v > 0 {
                head.push_str(&v.to_string());
                head.push('h');
            }
            head.push_str(&mins.to_string());
            head.push('m');
        }
        head.push_str(&secs.to_string());
        head.push_str(&frac);
        head.push('s');
        head
    };
    if neg {
        s.insert(0, '-');
    }
    s
}

/// 官方 `js/time.js` `formatDuration`（保留空格版本，App Stats 使用）。
pub fn bh_js_format_duration(duration: f64) -> String {
    if !duration.is_finite() {
        return "0ms".to_string();
    }
    let ms = duration % 1000.0;
    let s = ((duration / 1000.0) % 60.0).floor() as i64;
    let m = ((duration / 60000.0) % 60.0).floor() as i64;
    let h = (duration / 3600000.0).floor() as i64;
    let mut formatted = String::new();
    if h > 0 {
        formatted.push_str(&format!("{h}h "));
    }
    if m > 0 || h > 0 {
        formatted.push_str(&format!("{m}m "));
    }
    if s > 0 || m > 0 || h > 0 {
        formatted.push_str(&format!("{s}s "));
    }
    if ms > 0.0 || formatted.is_empty() {
        if (ms.round() - ms).abs() > f64::EPSILON {
            formatted.push_str(&format!("{ms:.2}"));
        } else {
            formatted.push_str((ms as i64).to_string().as_str());
        }
        formatted.push_str("ms");
    }
    formatted.trim().to_string()
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        *i += 1;
    }
}
fn parse_time_group(b: &[u8], pos: usize, group: usize) -> Option<f64> {
    if group == 4 {
        let mut i = pos;
        skip_ws(b, &mut i);
        return if i == b.len() { Some(0.0) } else { None };
    }
    let units = [3_600_000.0_f64, 60_000.0, 1_000.0, 1.0];
    for present in [true, false] {
        if !present {
            let mut next = pos;
            skip_ws(b, &mut next);
            if let Some(rest) = parse_time_group(b, next, group + 1) {
                return Some(rest);
            }
            continue;
        }
        let mut i = pos;
        let digits_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits_start {
            continue;
        }
        let mut num_end = i;
        if (group == 2 || group == 3) && i < b.len() && b[i] == b'.' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 {
                num_end = j;
            }
        }
        let suffix_ok = match group {
            0 => num_end < b.len() && b[num_end] == b'h',
            1 => num_end < b.len() && b[num_end] == b'm',
            2 => num_end < b.len() && b[num_end] == b's',
            3 => num_end + 1 < b.len() && b[num_end] == b'm' && b[num_end + 1] == b's',
            _ => false,
        };
        if !suffix_ok {
            continue;
        }
        let val: f64 = match std::str::from_utf8(&b[digits_start..num_end])
            .ok()
            .and_then(|x| x.parse::<f64>().ok())
        {
            Some(v) => v,
            None => continue,
        };
        let mut next = num_end + if group == 3 { 2 } else { 1 };
        skip_ws(b, &mut next);
        if let Some(rest) = parse_time_group(b, next, group + 1) {
            return Some(val * units[group] + rest);
        }
    }
    None
}

/// 官方 `js/time.js` `parseTimeString`（返回 ms；不匹配正则返回 0）。
pub fn bh_js_parse_time_ms(s: &str) -> f64 {
    let b = s.trim().as_bytes();
    let mut i = 0usize;
    skip_ws(b, &mut i);
    parse_time_group(b, i, 0).unwrap_or(0.0)
}

/// 官方 proto float32 经 Go encoding/json 序列化再被浏览器 JSON.parse 后的 JS Number 值。
/// Rust f32 Display 与 Go FormatFloat('g', -1, 32) 同为最短 round-trip 十进制。
pub fn go_f32_js_number(v: f32) -> f64 {
    v.to_string().parse::<f64>().unwrap_or(0.0)
}

/// Go 模板/JS 输出 float32 整数样式（无 `.0`、无千分位）。
pub fn go_f32_default_str(v: f32) -> String {
    v.to_string()
}

pub fn f32_fixed2(v: f32) -> String {
    format!("{:.2}", v as f64)
}

pub fn f32_fixed0(v: f32) -> String {
    format!("{:.0}", v as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_duration_strings_match_go() {
        assert_eq!(go_duration_string_ms(0), "0s");
        assert_eq!(go_duration_string_ms(169_954_432), "47h12m34.432s");
        assert_eq!(go_duration_string_ms(80_957), "1m20.957s");
        assert_eq!(go_duration_string_ms(30_110), "30.11s");
        assert_eq!(go_duration_string_ms(3_058_900), "50m58.9s");
        assert_eq!(go_duration_string_ms(13_058_900), "3h37m38.9s");
        assert_eq!(go_duration_string_ms(305_890), "5m5.89s");
    }

    #[test]
    fn js_time_helpers_match_time_js() {
        assert_eq!(bh_js_parse_time_ms("47h12m34.432s"), 169_954_432.0);
        assert_eq!(bh_js_parse_time_ms("1m20.957s"), 80_957.0);
        assert_eq!(bh_js_parse_time_ms("765ms"), 765.0);
        assert_eq!(bh_js_parse_time_ms("abc"), 0.0);
        assert_eq!(bh_js_format_duration(0.0), "0ms");
        assert_eq!(bh_js_format_duration(169_954_430.0), "47h 12m 34s 430ms");
        let product: f64 = 80_957.0 * (3_600_000.0 / 169_954_432.0);
        let compact = bh_js_format_duration(product.trunc()).replace(' ', "");
        assert_eq!(compact, "1s714ms");
    }
}
