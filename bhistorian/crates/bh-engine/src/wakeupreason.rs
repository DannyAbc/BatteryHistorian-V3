//! wakeupreason 解码车道（P21c／M1-7）：raw `checkin.wr` → `wakeupreason-csv/v1`。
//!
//! 输入语义复用既有 raw `checkin.wr`（`parse.rs` 的 name 键控类别；每行一条、
//! wire append 序、entity 恒空串）与 `extract_records` 的同一解析路径；
//! 名称解码只调用冻结 `wakeupreason.FindSubsystem` 的 Rust 等价
//! （`bh_checkin::wakeupreason`）。本模块不产生/不修改 records/v1 记录：
//! 输出是独立展示投影（CSV + warnings），不冒充 `StandardRecord`。
//!
//! 顺序契约 `wakeupreason_wire_order/v1`：raw position 升序（wire 行序）；
//! 每项内部 decoded output 按输入 reason 对序，unknown/warnings/errors 按
//! 首次遇到序；不采用冻结 presenter 的 count 排序（登记为显式分歧）。

use std::path::Path;

use bh_checkin::wakeupreason::{decode_wakeup_reason, is_supported_device};
use bh_record::RecordValue;
use bh_source::{
    checkin_byte_range, open_text, read_zip_main_entry, sniff_kind, ContainerKind, SourceBudget,
    SourceError,
};

use crate::extract::extract_records;
use crate::EngineError;

/// `wakeupreason-csv/v1` 固定 header。
pub const WAKEUP_REASON_CSV_HEADER: &str = "position,name,title,time_msec,count";

/// golden/CLI 序列化序。
pub const WAKEUP_REASON_ORDER_KEY: &str = "wakeupreason_wire_order/v1";

/// 单条 wr 解码行（`wakeupreason-csv/v1` 的一条数据记录）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeupReasonRow {
    /// raw 行号（checkin 段 body 内 1-based，wire 序）。
    pub position: u64,
    pub name: String,
    pub title: String,
    pub time_msec: String,
    pub count: String,
}

/// 一次 wakeupreason 解码的结果（CSV 已含 header 首行与 LF）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeupReasonOutcome {
    pub csv: String,
    pub warnings: Vec<String>,
    pub rows: Vec<WakeupReasonRow>,
    pub device: String,
    pub supported: bool,
}

/// raw `checkin.wr` 逐线解码（成功时 warnings 非致命；任一 error → INPUT_CORRUPT）。
pub fn extract_wakeup_reasons(
    input: &Path,
    device: &str,
    budget: &SourceBudget,
) -> Result<WakeupReasonOutcome, EngineError> {
    let extracted = extract_records(input, budget)?;
    let positions = wr_line_positions(input, budget)?;

    let raw_rows: Vec<&bh_record::StandardRecord> = extracted
        .raw
        .records
        .iter()
        .filter(|r| r.order_key.metric_name == "checkin.wr" && r.order_key.entity_key.0.is_empty())
        .collect();

    if positions.len() != raw_rows.len() {
        return Err(EngineError::Source(SourceError::InputCorrupt {
            detail: format!(
                "wakeup reason positions ({}) mismatch raw checkin.wr records ({})",
                positions.len(),
                raw_rows.len()
            ),
        }));
    }

    let supported = is_supported_device(device);
    let mut warnings: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut rows: Vec<WakeupReasonRow> = Vec::with_capacity(raw_rows.len());

    for (position, record) in positions.iter().zip(raw_rows.iter()) {
        let values = &record.values;
        let name_value = values.get("name");
        // 缺失 name 不虚构解码：原样空名、无 warning/error。
        let mut row = WakeupReasonRow {
            position: *position,
            name: String::new(),
            title: String::new(),
            time_msec: cell(values.get("time_msec")),
            count: cell(values.get("count")),
        };
        if let Some(RecordValue::Str(raw_name)) = name_value {
            let decoded = decode_wakeup_reason(device, raw_name);
            warnings.extend(decoded.warnings());
            if let Some(error) = &decoded.error {
                errors.push(error.to_string());
            }
            row.name = decoded.name;
            row.title = decoded.title;
        }
        rows.push(row);
    }

    if !errors.is_empty() {
        return Err(EngineError::Source(SourceError::InputCorrupt {
            detail: format!("wakeup_reason decode failed: {}", errors.join("; ")),
        }));
    }

    let mut csv = String::new();
    csv.push_str(WAKEUP_REASON_CSV_HEADER);
    csv.push('\n');
    for row in &rows {
        let fields = [
            row.position.to_string(),
            row.name.clone(),
            row.title.clone(),
            row.time_msec.clone(),
            row.count.clone(),
        ];
        let line: Vec<String> = fields.iter().map(|f| csv_field(f)).collect();
        csv.push_str(&line.join(","));
        csv.push('\n');
    }

    Ok(WakeupReasonOutcome {
        csv,
        warnings,
        rows,
        device: device.to_string(),
        supported,
    })
}

/// raw 数值/文本单元格输出：Int 十进制、Float shortest（不强制 `.0`）、
/// Str 原样；缺失为空，不补 0、不新增 NonNumeric 错误。
fn cell(value: Option<&RecordValue>) -> String {
    match value {
        Some(RecordValue::Int(i)) => i.to_string(),
        Some(RecordValue::Float(f)) => format!("{f}"),
        Some(RecordValue::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

/// Go `encoding/csv` 的字段转义规则（含首字符空白需加引号；引号双写）。
fn csv_field(field: &str) -> String {
    let needs_quotes = field == "\\."
        || field.contains([',', '"', '\r', '\n'])
        || field.starts_with(char::is_whitespace);
    if !needs_quotes {
        return field.to_string();
    }
    let mut out = String::with_capacity(field.len() + 2);
    out.push('"');
    for c in field.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// 取 checkin 段 body 字节（与 `extract_records` 同口径：ZIP 主条目 / 段定位 /
/// 裸 checkin 整文件）。
fn checkin_body(input: &Path, budget: &SourceBudget) -> Result<Vec<u8>, EngineError> {
    let bytes = std::fs::read(input).map_err(|e| SourceError::Io {
        detail: format!("{}: {e}", input.display()),
    })?;
    checkin_body_bytes(&bytes, &bh_source::source_display_name(input), budget)
}

fn checkin_body_bytes(
    bytes: &[u8],
    display_name: &str,
    budget: &SourceBudget,
) -> Result<Vec<u8>, EngineError> {
    match sniff_kind(&bytes[..4.min(bytes.len())])? {
        ContainerKind::Zip => {
            let main = read_zip_main_entry(std::io::Cursor::new(bytes), display_name, budget)?;
            checkin_body_bytes(&main.bytes, &main.name, budget)
        }
        ContainerKind::Text => match open_text(bytes, display_name, budget) {
            Ok(opened) => {
                let (start, end) = checkin_byte_range(&opened.scan).ok_or_else(|| {
                    SourceError::UnsupportedFormat {
                        detail: "bug report has no CHECKIN BATTERYSTATS section".into(),
                    }
                })?;
                Ok(bytes[start as usize..end as usize].to_vec())
            }
            // 裸 checkin（无 dumpstate 头）：整文件按 checkin 段解析。
            Err(SourceError::UnsupportedFormat { .. }) => Ok(bytes.to_vec()),
            Err(e) => Err(e.into()),
        },
    }
}

/// 结构有效 `wr` 行的行号（1-based，wire 序），与 raw `checkin.wr` 记录一一对应。
fn wr_line_positions(input: &Path, budget: &SourceBudget) -> Result<Vec<u64>, EngineError> {
    let body = checkin_body(input, budget)?;
    let text = String::from_utf8_lossy(&body);
    let mut positions = Vec::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let fields = split_fields(line);
        if fields.len() < 4 || (fields[0] != "9" && fields[0] != "8") {
            continue;
        }
        if fields[2] != "i" && fields[2] != "l" {
            continue;
        }
        if fields[1].parse::<u32>().is_err() {
            continue;
        }
        if fields[3] == "wr" {
            positions.push(idx as u64 + 1);
        }
    }
    Ok(positions)
}

/// checkin 行字段切分（Go 侧 `\\S` 之外的 CSV 引号规则：引号内逗号不切分，
/// 双写引号还原为单个引号）。
fn split_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => fields.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    fields.push(cur);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSITIVE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/wakeupreason/synthetic-wakeupreason.txt"
    );
    const NEGATIVE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/wakeupreason/synthetic-wakeupreason-errors.txt"
    );

    fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bh-engine-wakeupreason-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("input.txt");
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn wakeupreason_csv_positive_fixture() {
        let out =
            extract_wakeup_reasons(Path::new(POSITIVE), "hammerhead", &SourceBudget::default())
                .unwrap();
        assert_eq!(out.rows.len(), 3, "3 条数据记录");
        assert_eq!(
            out.rows.iter().map(|r| r.position).collect::<Vec<_>>(),
            vec![2, 3, 4],
            "position = raw wire 行号"
        );
        assert_eq!(
            out.rows[0].name,
            "Thermal-qpnp_temperature_alarm, random:reason \
             (304:qpnp_adc_tm_interrupt:200:qcom,smd-rpm:random:reason)"
        );
        assert_eq!(
            out.rows[0].title,
            "304:qpnp_adc_tm_interrupt:200:qcom,smd-rpm:random:reason"
        );
        assert_eq!(
            (out.rows[0].time_msec.as_str(), out.rows[0].count.as_str()),
            ("760", "3")
        );
        assert_eq!(out.rows[1].name, "Abort: Pending Wakeup Sources: test");
        assert_eq!(out.rows[1].title, "");
        assert_eq!(
            out.rows[2].name,
            "USB_charger_chip (222:fc4cf000.qcom,spmi:338:bq24192_irq)"
        );
        assert_eq!(out.rows[2].title, "222:fc4cf000.qcom,spmi:338:bq24192_irq");
        assert_eq!(
            out.warnings,
            vec!["Unknown wakeup reason \"random:reason\"".to_string()],
            "unknown warning 恰 1 条（预期非致命）"
        );
        let csv = &out.csv;
        assert_eq!(csv.lines().count(), 4, "3 数据记录 + 1 header = 4 物理行");
        let mut expected = String::from("position,name,title,time_msec,count\n");
        expected.push_str(
            "2,\"Thermal-qpnp_temperature_alarm, random:reason \
             (304:qpnp_adc_tm_interrupt:200:qcom,smd-rpm:random:reason)\",\
             \"304:qpnp_adc_tm_interrupt:200:qcom,smd-rpm:random:reason\",760,3\n",
        );
        expected.push_str("3,Abort: Pending Wakeup Sources: test,,40,2\n");
        expected.push_str(
            "4,\"USB_charger_chip (222:fc4cf000.qcom,spmi:338:bq24192_irq)\",\
             \"222:fc4cf000.qcom,spmi:338:bq24192_irq\",10,1\n",
        );
        assert_eq!(csv, &expected, "CSV 与契约 golden 逐字节一致");
        assert!(out.supported);
    }

    #[test]
    fn wakeupreason_csv_negative_fixture_errors_in_wire_order() {
        let err =
            extract_wakeup_reasons(Path::new(NEGATIVE), "hammerhead", &SourceBudget::default())
                .unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT", "解码错误 → INPUT_CORRUPT");
        let message = err.to_string();
        assert!(
            message.contains("wakeup_reason format error: \"200:qcom,smd-rpm\""),
            "message 必须含首个精确错误: {message}"
        );
        assert!(
            message.contains("missing-spmi-change"),
            "message 必须含第二个精确错误: {message}"
        );
        let first = message.find("wakeup_reason format error").unwrap();
        let second = message.find("missing-spmi-change").unwrap();
        assert!(first < second, "错误必须按 wire 序: {message}");
    }

    #[test]
    fn wakeupreason_unsupported_device_passthrough_rows() {
        let out =
            extract_wakeup_reasons(Path::new(POSITIVE), "mako", &SourceBudget::default()).unwrap();
        assert!(!out.supported);
        assert!(out.warnings.is_empty(), "不支持设备 warnings 空");
        assert_eq!(
            out.rows[0].name,
            "304:qpnp_adc_tm_interrupt:200:qcom,smd-rpm:random:reason"
        );
        assert_eq!(out.rows[0].title, "", "不支持设备 title 空（原样输出）");
    }

    #[test]
    fn wakeupreason_raw_short_line_and_str_numbers() {
        let input = temp_file(
            "short",
            "9,0,l,wr,name_only,760\n9,0,l,wr,oops,notnum,3\n9,0,l,wr\n",
        );
        // 未知设备：只验 raw 槽位形状（不虚构解码）。
        let out = extract_wakeup_reasons(&input, "mako", &SourceBudget::default()).unwrap();
        assert_eq!(out.rows.len(), 3);
        assert_eq!(out.rows[0].time_msec, "760");
        assert_eq!(out.rows[0].count, "", "缺失槽位为空，不补 0");
        assert_eq!(out.rows[1].time_msec, "notnum", "Str 数值原样输出");
        assert_eq!(out.rows[1].count, "3");
        assert_eq!(out.rows[2].name, "", "缺 name 不虚构解码");
        assert_eq!(out.rows[2].title, "");
        let csv = &out.csv;
        assert!(csv.contains("\n1,name_only,,760,\n"), "{csv}");

        // 支持设备：两条单 token 名称按冻结 `%q` 收集错误；缺 name 行不多造错误。
        let err =
            extract_wakeup_reasons(&input, "hammerhead", &SourceBudget::default()).unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("wakeup_reason format error: \"name_only\""),
            "{message}"
        );
        assert!(
            message.contains("wakeup_reason format error: \"oops\""),
            "{message}"
        );
        assert_eq!(
            message.matches("wakeup_reason format error").count(),
            2,
            "{message}"
        );
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn wakeupreason_csv_escapes_quotes_and_commas() {
        let input = temp_file("escape", "9,0,l,wr,\"a\"\"b,c\",1,2\n");
        // 未知设备：原样输出，专门验证 CSV 引号/逗号转义（不做名称解码）。
        let out = extract_wakeup_reasons(&input, "mako", &SourceBudget::default()).unwrap();
        assert_eq!(out.rows[0].name, "a\"b,c");
        assert!(
            out.csv.contains("1,\"a\"\"b,c\",,1,2\n"),
            "RFC4180：逗号加引号、引号双写: {}",
            out.csv
        );
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn wakeupreason_two_runs_identical() {
        let a = extract_wakeup_reasons(Path::new(POSITIVE), "hammerhead", &SourceBudget::default())
            .unwrap();
        let b = extract_wakeup_reasons(Path::new(POSITIVE), "hammerhead", &SourceBudget::default())
            .unwrap();
        assert_eq!(a.csv, b.csv, "CSV 双跑字节一致");
        assert_eq!(a.warnings, b.warnings);
    }
}
