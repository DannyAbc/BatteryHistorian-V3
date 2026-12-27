//! Section 边界索引（bugreportutils.go:44 `BugReportSectionRE`、ExtractBatterystatsCheckin）。
//!
//! header 形态：`------ <section name> -----`（Go 正则 `------\s+(?P<section>.*)\s+-----`，
//! 非锚定、`.*` 贪婪）。section 不假设固定顺序（设计 2.3）。

/// section 记录：原始位置范围（行号 1 起始；字节为解压后偏移）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionRecord {
    pub name: String,
    pub header_line: u64,
    /// body 起始行（header 下一行）。
    pub body_start_line: u64,
    /// body 起始字节偏移。
    pub body_start_byte: u64,
    /// body 结束字节偏移（不含下一个 header 行；EOF 时为总长）。
    pub body_end_byte: u64,
    /// body 结束行（不含，1 起始；下一个 header 行或 EOF 行数 + 1）。
    pub body_end_line: u64,
}

/// 全量 section 索引。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SectionIndex {
    pub sections: Vec<SectionRecord>,
}

impl SectionIndex {
    /// 名称包含给定子串的 section（对应旧 BH `strings.Contains(section, "CHECKIN BATTERYSTATS")`）。
    pub fn find_containing(&self, needle: &str) -> Option<&SectionRecord> {
        self.sections.iter().find(|s| s.name.contains(needle))
    }
}

/// 尝试把一行识别为 section header，返回 section 名（已 trim）。
/// 匹配规则对齐 Go 正则 `------\s+(?P<section>.*)\s+-----` 的非锚定贪婪语义：
/// 从第一个 `------` 起，跳过空白，名称延伸到行内最后一个 `\s+-----` 之前的空白处。
/// 尾部 `-----` 前必须有空白（`\s+`），且不要求 dash 延伸到行尾。
pub fn match_section_header(line: &[u8]) -> Option<String> {
    let text = strip_trailing_cr(line);
    let first_dash = find(text, b"------")?;
    let after = &text[first_dash + 6..];
    let ws_start = after
        .iter()
        .take_while(|b| **b == b' ' || **b == b'\t')
        .count();
    if ws_start == 0 {
        return None; // `\s+` 要求至少一个空白
    }
    let rest = &after[ws_start..];
    // 找到最后一个 `\s+-----`（非锚定，不要求到行尾）
    let (name_end, _dash_start) = find_last_section_delim(rest)?;
    if name_end == 0 {
        return None;
    }
    Some(String::from_utf8_lossy(&rest[..name_end]).into_owned())
}

/// 在 `rest` 中找到最后一个「空白 + ≥5 个 `-`」分隔符。
/// 返回 `(name_end, dash_start)`：name_end 是名称结束位置（空白前），
/// dash_start 是 dash 序列起始位置。
fn find_last_section_delim(rest: &[u8]) -> Option<(usize, usize)> {
    let mut i = rest.len();
    while i > 0 {
        if rest[i - 1] == b'-' {
            // 扫描 dash run 起始
            let mut dash_start = i - 1;
            while dash_start > 0 && rest[dash_start - 1] == b'-' {
                dash_start -= 1;
            }
            let dash_len = i - dash_start;
            if dash_len >= 5 {
                // dash 前必须有空白
                if dash_start > 0 && (rest[dash_start - 1] == b' ' || rest[dash_start - 1] == b'\t')
                {
                    let mut name_end = dash_start - 1;
                    while name_end > 0
                        && (rest[name_end - 1] == b' ' || rest[name_end - 1] == b'\t')
                    {
                        name_end -= 1;
                    }
                    return Some((name_end, dash_start));
                }
            }
            i = dash_start;
        } else {
            i -= 1;
        }
    }
    None
}

fn strip_trailing_cr(line: &[u8]) -> &[u8] {
    if line.last() == Some(&b'\r') {
        &line[..line.len() - 1]
    } else {
        line
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_typical_headers() {
        assert_eq!(
            match_section_header(b"------ CHECKIN BATTERYSTATS ------"),
            Some("CHECKIN BATTERYSTATS".to_string())
        );
        assert_eq!(
            match_section_header(b"------ DUMPSYS (batterystats) -----"),
            Some("DUMPSYS (batterystats)".to_string())
        );
        assert_eq!(
            match_section_header(b"------SECTION------"),
            None, // 名字前无空白
        );
        assert_eq!(match_section_header(b"plain line"), None);
        // 非锚定：行内嵌 header 也能匹配（对齐 Go 正则语义）
        assert_eq!(
            match_section_header(b"prefix ------ FOO -----"),
            Some("FOO".to_string())
        );
    }

    #[test]
    fn crlf_header() {
        assert_eq!(
            match_section_header(b"------ X -----\r"),
            Some("X".to_string())
        );
    }

    #[test]
    fn trailing_dash_requires_whitespace() {
        // R-09：`------ X-----` 尾部 dash 前无空白，不应匹配
        assert_eq!(match_section_header(b"------ X-----"), None);
    }

    #[test]
    fn dashes_not_required_at_eol() {
        // R-09：非锚定，dash 后可有其他文本
        assert_eq!(
            match_section_header(b"------ FOO ----- extra"),
            Some("FOO".to_string())
        );
    }

    #[test]
    fn greedy_captures_up_to_last_delim() {
        // 贪婪 `.*` 取到最后一个 `\s+-----`
        assert_eq!(
            match_section_header(b"------ FOO ----- BAR -----"),
            Some("FOO ----- BAR".to_string())
        );
    }

    #[test]
    fn name_before_dash_with_extra_dashes() {
        // `------` 作为尾部 dash（6 个）也应匹配
        assert_eq!(
            match_section_header(b"------ FOO ------"),
            Some("FOO".to_string())
        );
    }
}
