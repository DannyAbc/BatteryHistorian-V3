//! CSV 回读（M1-2-c）。
//!
//! 锚点：`CEV` = 冻结树 `csv/events.go`：`Event` CEV:40-46、`ExtractEvents` CEV:52-83、
//! `eventFromRecord` CEV:87-106（`MergeEvents` CEV:109-129 为非目标）。
//! `CUTIL` = `checkinutil/checkin_util.go`：`ParseCSV` CUTIL:81-97。
//!
//! `ParseCSV` 手写复刻 Go `encoding/csv` Reader：`LazyQuotes=true`（裸引号容忍、
//! 未闭合引号不报错）、`TrimLeadingSpace=true`（引号外前导空白）、`FieldsPerRecord=-1`、
//! 读入后每个 cell `strings.TrimSpace`；任一行解析失败则整体返回 `None`（对齐 `nil`）。
//! Go map 的 key 顺序不复刻——返回 `HashMap`，需要顺序的断言由调用方按键取值。

use std::collections::HashMap;

use crate::csv_state::FILE_HEADER;

/// `csv.Event`（CEV:40-46）。`AppName` 为 package info 回填用，本批不使用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Event {
    pub event_type: String,
    pub start: i64,
    pub end: i64,
    pub value: String,
    pub opt: String,
}

/// `ParseCSV`（CUTIL:81-97）：解析失败返回 `None`。
pub fn parse_csv(content: &str) -> Option<Vec<Vec<String>>> {
    let mut reader = CsvReader::new(content);
    let mut records = Vec::new();
    while let Some(mut record) = reader.read_record() {
        for cell in &mut record {
            *cell = cell.trim().to_string();
        }
        records.push(record);
    }
    Some(records)
}

/// Go `encoding/csv` Reader 的最小复刻（`LazyQuotes`、`TrimLeadingSpace`）。
struct CsvReader {
    data: Vec<char>,
    pos: usize,
}

enum FieldEnd {
    Comma,
    Record,
}

impl CsvReader {
    fn new(content: &str) -> Self {
        Self {
            data: content.chars().collect(),
            pos: 0,
        }
    }

    fn eof(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn peek(&self) -> Option<char> {
        self.data.get(self.pos).copied()
    }

    /// 跳过空行（Go 的 `readRecord` 会跳过 `"\n"` 行）。
    fn skip_blank_lines(&mut self) {
        loop {
            match self.peek() {
                Some('\n') => self.pos += 1,
                Some('\r') if self.data.get(self.pos + 1) == Some(&'\n') => self.pos += 2,
                _ => return,
            }
        }
    }

    fn read_record(&mut self) -> Option<Vec<String>> {
        self.skip_blank_lines();
        if self.eof() {
            return None;
        }
        let mut fields = Vec::new();
        loop {
            let mut field = String::new();
            match self.read_field(&mut field) {
                FieldEnd::Comma => fields.push(field),
                FieldEnd::Record => {
                    fields.push(field);
                    return Some(fields);
                }
            }
        }
    }

    fn read_field(&mut self, out: &mut String) -> FieldEnd {
        // `TrimLeadingSpace`：引号外的前导空白（不跨行）。
        while let Some(c) = self.peek() {
            if c != '\n' && c.is_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.peek() != Some('"') {
            while let Some(c) = self.peek() {
                match c {
                    ',' => {
                        self.pos += 1;
                        return FieldEnd::Comma;
                    }
                    '\n' => {
                        self.pos += 1;
                        // Go readLine 把 "\r\n" 归一为 "\n"。
                        if out.ends_with('\r') {
                            out.pop();
                        }
                        return FieldEnd::Record;
                    }
                    _ => {
                        out.push(c);
                        self.pos += 1;
                    }
                }
            }
            return FieldEnd::Record;
        }

        self.pos += 1; // 开引号
        loop {
            match self.peek() {
                None => return FieldEnd::Record,
                Some('\n') => {
                    // 引号内跨行：Go 的 readLine 已把 "\r\n" 归一为 "\n"。
                    if out.ends_with('\r') {
                        out.pop();
                    }
                    out.push('\n');
                    self.pos += 1;
                }
                Some('"') => {
                    self.pos += 1;
                    match self.peek() {
                        Some('"') => {
                            out.push('"');
                            self.pos += 1;
                        }
                        Some(',') => {
                            self.pos += 1;
                            return FieldEnd::Comma;
                        }
                        Some('\n') => {
                            self.pos += 1;
                            return FieldEnd::Record;
                        }
                        None => return FieldEnd::Record,
                        Some(_) => out.push('"'),
                    }
                }
                Some(c) => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
    }
}

/// `ExtractEvents`（CEV:52-83）：`metrics` 为 `None` 时提取全部。
///
/// 返回（按 desc 分组的事件, 错误列表）。`ParseCSV` 返回 `nil` 时返回空表与
/// `nil result generated by ParseCSV`（对齐 Go 的 `nil, []error{...}`）。
pub fn extract_events(
    csv_input: &str,
    metrics: Option<&[&str]>,
) -> (HashMap<String, Vec<Event>>, Vec<String>) {
    let records = match parse_csv(csv_input) {
        Some(r) => r,
        None => {
            return (
                HashMap::new(),
                vec!["nil result generated by ParseCSV".to_string()],
            )
        }
    };

    let mut events: HashMap<String, Vec<Event>> = HashMap::new();
    if let Some(metrics) = metrics {
        for m in metrics {
            events.insert((*m).to_string(), Vec::new());
        }
    }

    let mut errs = Vec::new();
    for (i, parts) in records.iter().enumerate() {
        if parts.is_empty() || parts.join(",") == FILE_HEADER {
            continue;
        }
        let desc = &parts[0];
        let known = events.contains_key(desc);
        if metrics.is_some() && !known {
            continue;
        }
        match event_from_record(parts) {
            Ok(e) => events.entry(desc.clone()).or_default().push(e),
            Err(e) => errs.push(format!("record {}: {}", i, e)),
        }
    }
    (events, errs)
}

/// `eventFromRecord`（CEV:87-106）：恰 6 列，start/end 必须为 int64。
fn event_from_record(parts: &[String]) -> Result<Event, String> {
    if parts.len() != 6 {
        return Err(format!(
            "non matching {}, len was {}",
            go_slice(parts),
            parts.len()
        ));
    }
    let start = parse_int(&parts[2])?;
    let end = parse_int(&parts[3])?;
    Ok(Event {
        event_type: parts[1].clone(),
        start,
        end,
        value: parts[4].clone(),
        opt: parts[5].clone(),
    })
}

/// Go `%v` 对 `[]string` 的打印形态：`[a b c]`。
fn go_slice(parts: &[String]) -> String {
    format!("[{}]", parts.join(" "))
}

/// `strconv.ParseInt(s, 10, 64)` 的等价错误文本。
fn parse_int(s: &str) -> Result<i64, String> {
    s.parse::<i64>().map_err(|_| {
        let reason = if s.parse::<i128>().is_ok() {
            "value out of range"
        } else {
            "invalid syntax"
        };
        format!("strconv.ParseInt: parsing \"{}\": {}", s, reason)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Go `encoding/csv` 读取语义：引号、双写引号、逗号、前导空白、裸引号。
    #[test]
    fn parse_csv_matches_go_reader() {
        let records = parse_csv("a,b,c\n\"x,y\",\"\"\"quoted\"\"\",z\n  lead, bare\"quote\n")
            .expect("records");
        assert_eq!(
            records,
            vec![
                vec!["a", "b", "c"],
                vec!["x,y", "\"quoted\"", "z"],
                vec!["lead", "bare\"quote"],
            ]
        );
    }

    /// 引号内跨行保留换行（Go readLine 归一 "\r\n" → "\n"）。
    #[test]
    fn parse_csv_multiline_quoted_field() {
        let records = parse_csv("a,\"line1\r\nline2\",c\n").expect("records");
        assert_eq!(records, vec![vec!["a", "line1\nline2", "c"]]);
    }

    /// 空行被跳过；变量列数允许。
    #[test]
    fn parse_csv_skips_blank_lines_and_allows_variable_fields() {
        let records = parse_csv("a,b\n\nc\n").expect("records");
        assert_eq!(records, vec![vec!["a", "b"], vec!["c"]]);
    }

    /// `TestExtractEvents`（CEVT:25）三个主分支：过滤、全量、错误聚合。
    #[test]
    fn extract_events_filters_and_aggregates_errors() {
        let input = [
            FILE_HEADER,
            "Mobile network type,string,1422620452417,1422620453917,hspa,",
            "Reboot,bool,notanumber,1430000000000,1430000000000,",
            "Reboot,bool,1422620454417,1430000000000,",
            "Charging status,string,1422620452417,1422620453917,c,",
        ]
        .join("\n");

        let (events, errs) = extract_events(&input, Some(&["Reboot"]));
        assert_eq!(
            errs,
            vec![
                "record 2: strconv.ParseInt: parsing \"notanumber\": invalid syntax".to_string(),
                "record 3: non matching [Reboot bool 1422620454417 1430000000000 ], len was 5"
                    .to_string(),
            ]
        );
        assert_eq!(events["Reboot"].len(), 0);
        assert!(!events.contains_key("Mobile network type"));

        let (events, errs) = extract_events(&input, None);
        assert!(errs.len() == 2);
        assert_eq!(events["Charging status"].len(), 1);
        assert_eq!(events["Charging status"][0].value, "c");
    }
}
