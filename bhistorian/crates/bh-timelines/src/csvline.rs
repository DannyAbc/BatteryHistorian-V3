//! `csv.State` 直通子集（csv/csv.go）：`NewState(w, true)` 先写头行
//! `metric,type,start_time,end_time,value,opt`（:27-29,154-162）；`Print`
//! （:251-264）先 `stripQuotes`（:243-246）再按 `encoding/csv.Writer` 语义
//! 写出并立即 Flush（流式 wire 序，无排序/去重）；`PrintInstantEvent`
//! （:272-277）＝`Print(desc,type,start,start,value,opt)`。Go CSV 写出
//! （encoding/csv/writer.go:50-110,160-185）：非空字段含 `"`/`\r`/`\n`/`,`
//! 或首 rune 为 unicode 空白或恰为 `\.` 时整体加引号，引号转义 `""`，
//! 行终止 `\n`（UseCRLF=false），空字段不引号。

pub const FILE_HEADER: &str = "metric,type,start_time,end_time,value,opt";

pub struct Entry {
    pub desc: String,
    pub start: i64,
    pub metric_type: String,
    pub value: String,
    pub opt: String,
}

#[derive(Default)]
pub struct CsvState {
    buf: String,
}

impl CsvState {
    pub fn new() -> CsvState {
        CsvState {
            buf: format!("{FILE_HEADER}\n"),
        }
    }

    pub fn print(
        &mut self,
        desc: &str,
        metric_type: &str,
        start: i64,
        end: i64,
        value: &str,
        opt: &str,
    ) {
        let value = strip_quotes(value);
        let opt = strip_quotes(opt);
        let fields = [
            desc,
            metric_type,
            &start.to_string(),
            &end.to_string(),
            &value,
            &opt,
        ];
        let line: Vec<String> = fields.iter().map(|f| encode_field(f)).collect();
        self.buf.push_str(&line.join(","));
        self.buf.push('\n');
    }

    pub fn print_instant_event(&mut self, e: &Entry) {
        self.print(&e.desc, &e.metric_type, e.start, e.start, &e.value, &e.opt);
    }

    pub fn into_string(self) -> String {
        self.buf
    }
}

pub fn strip_quotes(value: &str) -> String {
    let b = value.as_bytes();
    if b.len() >= 2 && b[0] == b'"' && b[b.len() - 1] == b'"' {
        return value[1..value.len() - 1].to_string();
    }
    value.to_string()
}

fn field_needs_quotes(field: &str) -> bool {
    if field.is_empty() {
        return false;
    }
    if field == "\\." {
        return true;
    }
    if field
        .chars()
        .any(|c| c == '\n' || c == '\r' || c == '"' || c == ',')
    {
        return true;
    }
    field.chars().next().is_some_and(|c| c.is_whitespace())
}

fn encode_field(field: &str) -> String {
    if !field_needs_quotes(field) {
        return field.to_string();
    }
    let mut out = String::with_capacity(field.len() + 2);
    out.push('"');
    for c in field.chars() {
        match c {
            '"' => out.push_str("\"\""),
            '\r' | '\n' => out.push(c),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// `encoding/csv.Writer.Write` 单条记录（LF 行尾由调用方追加）：activity 的
/// raw/canonical 复用同一字段编码语义，不改变既有 `Entry` 形状。
pub fn encode_record(fields: &[&str]) -> String {
    let encoded: Vec<String> = fields.iter().map(|f| encode_field(f)).collect();
    encoded.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(desc: &str, value: &str, opt: &str) -> String {
        let mut s = CsvState::new();
        s.print(desc, "string", 1, 2, value, opt);
        s.into_string()
    }

    #[test]
    fn csvline_header_first() {
        assert_eq!(
            row("x", "y", ""),
            "metric,type,start_time,end_time,value,opt\nx,string,1,2,y,\n"
        );
    }

    #[test]
    fn csvline_quotes_comma_and_inner_quote() {
        assert_eq!(
            row("Low memory killer", "Killing 'a' (1), adj 1,", ""),
            "metric,type,start_time,end_time,value,opt\nLow memory killer,string,1,2,\"Killing 'a' (1), adj 1,\",\n"
        );
        assert_eq!(
            row("SELinux denial", "name=\"cache\"", ""),
            "metric,type,start_time,end_time,value,opt\nSELinux denial,string,1,2,\"name=\"\"cache\"\"\",\n"
        );
    }

    #[test]
    fn csvline_leading_space_and_backslash_dot() {
        assert_eq!(
            row("x", " leading", ""),
            "metric,type,start_time,end_time,value,opt\nx,string,1,2,\" leading\",\n"
        );
        assert_eq!(
            row("x", "\\.", ""),
            "metric,type,start_time,end_time,value,opt\nx,string,1,2,\"\\.\",\n"
        );
    }

    #[test]
    fn csvline_empty_field_unquoted() {
        assert_eq!(
            row("x", "", ""),
            "metric,type,start_time,end_time,value,opt\nx,string,1,2,,\n"
        );
    }

    #[test]
    fn csvline_strip_quotes_only_wrapping_pair() {
        assert_eq!(
            row("x", "\"com.google.android.gm\"", ""),
            "metric,type,start_time,end_time,value,opt\nx,string,1,2,com.google.android.gm,\n"
        );
        assert_eq!(row("x", "TYPE_WIFI:\"CONNECTED\"", ""), "metric,type,start_time,end_time,value,opt\nx,string,1,2,\"TYPE_WIFI:\"\"CONNECTED\"\"\",\n");
        assert_eq!(
            row("x", "\"a", ""),
            "metric,type,start_time,end_time,value,opt\nx,string,1,2,\"\"\"a\",\n"
        );
    }
}
