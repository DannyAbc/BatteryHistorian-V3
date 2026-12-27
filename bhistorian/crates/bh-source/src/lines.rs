//! 流式有界行扫描（设计 5.1）。
//!
//! - 行解析使用有界迭代器，禁止对完整报告执行 `split("\n")`；
//! - 不构造整份字符串副本；结构 token 按字节识别；
//! - CRLF、BOM、NUL、非法 UTF-8 和超长行有确定行为及警告；
//! - 原始字节范围（行起止偏移）随扫描记录，供 provenance 定位。
//!
//! R-08 修复：
//! - NUL/UTF-8 检测覆盖原始块（含被截断部分）；
//! - `byte_start`/`byte_end` 统一为规范化内容范围（BOM 去除、`\r` 去除后），
//!   不变量：`byte_end == byte_start + content.len()`；
//! - notice 有界（样例上限 + 按类别计数 + 省略计数）；
//! - sink 返回 `Result`，支持传播错误。

use std::collections::BTreeMap;
use std::io::Read;

use sha2::{Digest, Sha256};

use crate::budget::SourceBudget;
use crate::error::{NoticeKind, ScanNotice, SourceError};
use crate::notice::NoticeCollector;
#[cfg(test)]
use crate::notice::MAX_NOTICE_SAMPLES;

/// 一行的视图：规范化字节 + 原始位置。
///
/// - `byte_start`/`byte_end`：规范化内容在原始输入中的字节范围
///   （BOM 去除、CRLF `\r` 去除后）。不变量：`byte_end == byte_start + content.len()`。
/// - `next_start`：下一行起始字节偏移（含行终止符之后），可据此回溯原始行全貌。
/// - `content`：长度不超过 `budget.max_line_len`；超长行被截断。
#[derive(Debug)]
pub struct LineRef<'a> {
    /// 1 起始行号。
    pub line_no: u64,
    /// 规范化内容起始字节偏移。
    pub byte_start: u64,
    /// 规范化内容结束字节偏移。
    pub byte_end: u64,
    /// 下一行起始字节偏移（含行终止符之后）。
    pub next_start: u64,
    /// 行内容（规范化视图）。
    pub content: &'a [u8],
    /// 是否被截断。
    pub truncated: bool,
}

/// 扫描统计。
#[derive(Debug)]
pub struct ScanTotals {
    pub total_bytes: u64,
    pub line_count: u64,
    pub sha256: [u8; 32],
    /// 有界 notice 样例。
    pub notices: Vec<ScanNotice>,
    /// 按类别计数。
    pub notice_counts: BTreeMap<&'static str, u64>,
    /// 省略的 notice 数。
    pub notices_omitted: u64,
}

/// 流式扫描输入，按行回调 `sink`。行内容借用内部缓冲区。
///
/// sink 返回 `Err` 时立即终止扫描并传播错误。
pub fn scan_lines<R: Read, F>(
    mut reader: R,
    budget: &SourceBudget,
    mut sink: F,
) -> Result<ScanTotals, SourceError>
where
    F: FnMut(&LineRef<'_>) -> Result<(), SourceError>,
{
    const CHUNK: usize = 64 * 1024;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut carry: Vec<u8> = Vec::new();
    let mut carry_start: u64 = 0;
    let mut abs: u64 = 0;
    let mut line_no: u64 = 0;
    let mut nc = NoticeCollector::default();
    let mut crlf_seen = false;

    // 每行的原始字节级检测状态
    let mut raw_len: usize = 0;
    let mut truncated_pending = false;
    let mut has_nul = false;
    let mut utf8 = Utf8Checker::default();

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        abs = abs
            .checked_add(n as u64)
            .ok_or_else(|| SourceError::InputLimit {
                detail: "total byte overflow".into(),
            })?;
        if abs > budget.max_total_bytes {
            return Err(SourceError::InputLimit {
                detail: format!(
                    "total bytes {} exceed budget {}",
                    abs, budget.max_total_bytes
                ),
            });
        }

        let chunk_base = abs - n as u64;
        let mut pos = 0usize;
        while pos < n {
            match buf[pos..n].iter().position(|b| *b == b'\n') {
                None => {
                    // 剩余部分并入 carry；对原始字节做 NUL / UTF-8 检测
                    let raw = &buf[pos..n];
                    feed_raw_checks(raw, &mut has_nul, &mut utf8);
                    push_bounded(
                        &mut carry,
                        raw,
                        budget.max_line_len,
                        &mut truncated_pending,
                        &mut raw_len,
                    );
                    pos = n;
                }
                Some(rel) => {
                    let nl = pos + rel;
                    let raw = &buf[pos..nl];
                    feed_raw_checks(raw, &mut has_nul, &mut utf8);
                    push_bounded(
                        &mut carry,
                        raw,
                        budget.max_line_len,
                        &mut truncated_pending,
                        &mut raw_len,
                    );
                    line_no += 1;

                    // BOM 去除（仅首行）
                    let mut bom_offset: u64 = 0;
                    if line_no == 1 && carry.len() >= 3 && carry[..3] == [0xEF, 0xBB, 0xBF] {
                        carry.drain(..3);
                        bom_offset = 3;
                        nc.push(ScanNotice {
                            line_no: Some(1),
                            kind: NoticeKind::BomStripped,
                        });
                    }

                    // CRLF 规范化：从 content 去掉 \r
                    if carry.last() == Some(&b'\r') {
                        carry.pop();
                        if !crlf_seen {
                            crlf_seen = true;
                            nc.push(ScanNotice {
                                line_no: Some(line_no),
                                kind: NoticeKind::CrlfNormalized,
                            });
                        }
                    }

                    // NUL / UTF-8 / 截断 notice
                    if has_nul {
                        nc.push(ScanNotice {
                            line_no: Some(line_no),
                            kind: NoticeKind::NulByte,
                        });
                    }
                    if utf8.is_invalid() {
                        nc.push(ScanNotice {
                            line_no: Some(line_no),
                            kind: NoticeKind::InvalidUtf8,
                        });
                    }
                    let truncated = truncated_pending;
                    if truncated {
                        nc.push(ScanNotice {
                            line_no: Some(line_no),
                            kind: NoticeKind::LineTruncated { full_len: raw_len },
                        });
                    }

                    let next_start = chunk_base + nl as u64 + 1;
                    let byte_start = carry_start + bom_offset;
                    sink(&LineRef {
                        line_no,
                        byte_start,
                        byte_end: byte_start + carry.len() as u64,
                        next_start,
                        content: &carry,
                        truncated,
                    })?;

                    carry.clear();
                    truncated_pending = false;
                    raw_len = 0;
                    has_nul = false;
                    utf8 = Utf8Checker::default();
                    carry_start = next_start;
                    pos = nl + 1;
                }
            }
        }
    }

    // 末行无终止符
    if !carry.is_empty() || truncated_pending {
        line_no += 1;
        let mut bom_offset: u64 = 0;
        if line_no == 1 && carry.len() >= 3 && carry[..3] == [0xEF, 0xBB, 0xBF] {
            carry.drain(..3);
            bom_offset = 3;
            nc.push(ScanNotice {
                line_no: Some(1),
                kind: NoticeKind::BomStripped,
            });
        }
        if carry.last() == Some(&b'\r') {
            carry.pop();
        }
        if has_nul {
            nc.push(ScanNotice {
                line_no: Some(line_no),
                kind: NoticeKind::NulByte,
            });
        }
        if utf8.is_invalid() {
            nc.push(ScanNotice {
                line_no: Some(line_no),
                kind: NoticeKind::InvalidUtf8,
            });
        }
        let truncated = truncated_pending;
        if truncated {
            nc.push(ScanNotice {
                line_no: Some(line_no),
                kind: NoticeKind::LineTruncated { full_len: raw_len },
            });
        }
        let byte_start = carry_start + bom_offset;
        sink(&LineRef {
            line_no,
            byte_start,
            byte_end: byte_start + carry.len() as u64,
            next_start: abs,
            content: &carry,
            truncated,
        })?;
    }

    let mut sha = [0u8; 32];
    sha.copy_from_slice(&hasher.finalize());
    let notice_totals = nc.finish();
    Ok(ScanTotals {
        total_bytes: abs,
        line_count: line_no,
        sha256: sha,
        notices: notice_totals.samples,
        notice_counts: notice_totals.counts,
        notices_omitted: notice_totals.omitted,
    })
}

/// 对原始字节块（含被截断部分）做 NUL / UTF-8 流式检测。
fn feed_raw_checks(raw: &[u8], has_nul: &mut bool, utf8: &mut Utf8Checker) {
    if raw.contains(&0) {
        *has_nul = true;
    }
    utf8.feed(raw);
}

/// 有界追加到 carry；`raw_len` 累计原始字节数（不受截断影响）。
fn push_bounded(
    carry: &mut Vec<u8>,
    chunk: &[u8],
    max_len: usize,
    truncated: &mut bool,
    raw_len: &mut usize,
) {
    *raw_len = raw_len.saturating_add(chunk.len());
    if carry.len() < max_len {
        let room = max_len - carry.len();
        let take = room.min(chunk.len());
        carry.extend_from_slice(&chunk[..take]);
        if take < chunk.len() {
            *truncated = true;
        }
    } else {
        *truncated = true;
    }
}

/// 流式 UTF-8 校验器，包括首字节对第一 continuation 的范围约束。
#[derive(Debug, Default)]
struct Utf8Checker {
    /// 期望的后续字节数。
    expect: u8,
    next_min: u8,
    next_max: u8,
    /// 是否已发现非法序列。
    invalid: bool,
}

impl Utf8Checker {
    fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if self.expect > 0 {
                if (self.next_min..=self.next_max).contains(&b) {
                    self.expect -= 1;
                    self.next_min = 0x80;
                    self.next_max = 0xBF;
                } else {
                    self.invalid = true;
                    self.expect = 0;
                    self.feed_start(b);
                }
            } else {
                self.feed_start(b);
            }
        }
    }

    fn feed_start(&mut self, b: u8) {
        match b {
            0x00..=0x7F => {}
            0xC2..=0xDF => self.expect_continuations(1, 0x80, 0xBF),
            0xE0 => self.expect_continuations(2, 0xA0, 0xBF),
            0xED => self.expect_continuations(2, 0x80, 0x9F),
            0xE1..=0xEC | 0xEE..=0xEF => self.expect_continuations(2, 0x80, 0xBF),
            0xF0 => self.expect_continuations(3, 0x90, 0xBF),
            0xF4 => self.expect_continuations(3, 0x80, 0x8F),
            0xF1..=0xF3 => self.expect_continuations(3, 0x80, 0xBF),
            _ => self.invalid = true,
        }
    }

    fn expect_continuations(&mut self, count: u8, next_min: u8, next_max: u8) {
        self.expect = count;
        self.next_min = next_min;
        self.next_max = next_max;
    }

    fn is_invalid(&self) -> bool {
        self.invalid || self.expect > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(input: &[u8], budget: &SourceBudget) -> (Vec<(u64, Vec<u8>)>, ScanTotals) {
        let mut out = Vec::new();
        let totals = scan_lines(input, budget, |l| {
            out.push((l.line_no, l.content.to_vec()));
            Ok(())
        })
        .unwrap();
        (out, totals)
    }

    #[test]
    fn splits_lines_with_offsets() {
        let budget = SourceBudget::default();
        let (lines, totals) = run(b"aaa\nbb\nccc", &budget);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], (1, b"aaa".to_vec()));
        assert_eq!(lines[2], (3, b"ccc".to_vec()));
        assert_eq!(totals.line_count, 3);
        assert_eq!(totals.total_bytes, 10);
    }

    #[test]
    fn crlf_and_bom() {
        let budget = SourceBudget::default();
        let (lines, totals) = run("\u{feff}a\r\nb\r\n".as_bytes(), &budget);
        assert_eq!(lines[0], (1, b"a".to_vec()));
        assert_eq!(lines[1], (2, b"b".to_vec()));
        assert!(totals
            .notices
            .iter()
            .any(|n| n.kind == NoticeKind::BomStripped));
        assert!(totals
            .notices
            .iter()
            .any(|n| n.kind == NoticeKind::CrlfNormalized));
    }

    #[test]
    fn byte_offsets_match_content_len() {
        // 不变量：byte_end == byte_start + content.len()
        let budget = SourceBudget::default();
        let input = "\u{feff}hello\r\nworld\r\nlast";
        let mut check = Vec::new();
        scan_lines(input.as_bytes(), &budget, |l| {
            assert_eq!(l.byte_end, l.byte_start + l.content.len() as u64);
            check.push((l.line_no, l.byte_start, l.byte_end));
            Ok(())
        })
        .unwrap();
        assert_eq!(check.len(), 3);
        // 首行 BOM 去除后 byte_start 为 3
        assert_eq!(check[0], (1, 3, 8)); // "hello" = 5 bytes
    }

    #[test]
    fn eof_cr_excluded_from_byte_end() {
        // R-08：EOF 的 \r 也要从 byte_end 中排除
        let budget = SourceBudget::default();
        let input = b"abc\r";
        let mut result = None;
        scan_lines(&input[..], &budget, |l| {
            result = Some((l.byte_start, l.byte_end, l.content.to_vec()));
            Ok(())
        })
        .unwrap();
        let (s, e, content) = result.unwrap();
        assert_eq!(content, b"abc".to_vec());
        assert_eq!(e, s + 3, "byte_end 不应包含 EOF \\r");
    }

    #[test]
    fn long_line_truncated_with_notice() {
        let budget = SourceBudget {
            max_line_len: 4,
            ..Default::default()
        };
        let (lines, totals) = run(b"abcdefg\nxy", &budget);
        assert_eq!(lines[0], (1, b"abcd".to_vec()));
        assert!(totals
            .notices
            .iter()
            .any(|n| matches!(n.kind, NoticeKind::LineTruncated { full_len: 7 })));
        assert_eq!(lines[1], (2, b"xy".to_vec()));
    }

    #[test]
    fn total_bytes_budget_enforced() {
        let budget = SourceBudget {
            max_total_bytes: 5,
            ..Default::default()
        };
        let err = scan_lines(&b"0123456789"[..], &budget, |_| Ok(())).unwrap_err();
        assert_eq!(err.code(), "INPUT_LIMIT");
    }

    #[test]
    fn sha256_matches_reference() {
        let budget = SourceBudget::default();
        let (_, totals) = run(b"hello", &budget);
        let expect = [
            0x2c, 0xf2, 0x4d, 0xba, 0x5f, 0xb0, 0xa3, 0x0e, 0x26, 0xe8, 0x3b, 0x2a, 0xc5, 0xb9,
            0xe2, 0x9e, 0x1b, 0x16, 0x1e, 0x5c, 0x1f, 0xa7, 0x42, 0x5e, 0x73, 0x04, 0x33, 0x62,
            0x93, 0x8b, 0x98, 0x24,
        ];
        assert_eq!(totals.sha256, expect);
    }

    // ── R-08 新增测试 ──

    #[test]
    fn nul_detected_in_raw_bytes() {
        let budget = SourceBudget::default();
        let (_, totals) = run(b"ab\x00c\nd", &budget);
        assert!(totals.notices.iter().any(|n| n.kind == NoticeKind::NulByte));
        assert_eq!(totals.notice_counts.get("NulByte"), Some(&1));
    }

    #[test]
    fn nul_detected_in_truncated_tail() {
        // NUL 在被截断的尾部也要检测到
        let budget = SourceBudget {
            max_line_len: 3,
            ..Default::default()
        };
        let input = b"abc\x00defg\n";
        let (_, totals) = run(input, &budget);
        assert!(
            totals.notices.iter().any(|n| n.kind == NoticeKind::NulByte),
            "截断尾部的 NUL 不应漏报"
        );
    }

    #[test]
    fn invalid_utf8_detected() {
        let budget = SourceBudget::default();
        let (_, totals) = run(b"ab\xFFcd\nef", &budget);
        assert!(totals
            .notices
            .iter()
            .any(|n| n.kind == NoticeKind::InvalidUtf8));
    }

    #[test]
    fn incomplete_utf8_at_eof_detected() {
        let budget = SourceBudget::default();
        let (_, totals) = run(b"abc\xE2\x82", &budget); // 不完整 3 字节序列
        assert!(totals
            .notices
            .iter()
            .any(|n| n.kind == NoticeKind::InvalidUtf8));
    }

    #[test]
    fn valid_utf8_no_false_positive() {
        let budget = SourceBudget::default();
        let (_, totals) = run("héllo wörld\n中文测试\n".as_bytes(), &budget);
        assert!(!totals
            .notices
            .iter()
            .any(|n| n.kind == NoticeKind::InvalidUtf8));
    }

    #[test]
    fn sink_error_propagates() {
        let budget = SourceBudget::default();
        let err = scan_lines(&b"a\nb\nc\n"[..], &budget, |_| {
            Err(SourceError::InputCorrupt {
                detail: "stop".into(),
            })
        })
        .unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");
    }

    #[test]
    fn notice_budget_bounds_samples() {
        let budget = SourceBudget::default();
        // 300 行都有 NUL
        let mut input = Vec::new();
        for _ in 0..300 {
            input.extend_from_slice(b"a\x00\n");
        }
        let (_, totals) = run(&input, &budget);
        assert!(totals.notices.len() <= MAX_NOTICE_SAMPLES);
        assert_eq!(totals.notice_counts.get("NulByte"), Some(&300));
        assert_eq!(totals.notices_omitted, 300 - MAX_NOTICE_SAMPLES as u64);
    }

    struct ChunkedReader<'a> {
        input: &'a [u8],
        chunks: &'a [usize],
        pos: usize,
        chunk_index: usize,
    }

    impl Read for ChunkedReader<'_> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.pos == self.input.len() {
                return Ok(0);
            }
            let requested = self.chunks[self.chunk_index % self.chunks.len()];
            self.chunk_index += 1;
            let count = requested.min(out.len()).min(self.input.len() - self.pos);
            out[..count].copy_from_slice(&self.input[self.pos..self.pos + count]);
            self.pos += count;
            Ok(count)
        }
    }

    fn invalid_utf8_with_chunks(input: &[u8], chunks: &[usize]) -> bool {
        let reader = ChunkedReader {
            input,
            chunks,
            pos: 0,
            chunk_index: 0,
        };
        let totals = scan_lines(reader, &SourceBudget::default(), |_| Ok(())).unwrap();
        totals
            .notice_counts
            .get("InvalidUtf8")
            .copied()
            .unwrap_or(0)
            > 0
    }

    #[test]
    fn utf8_scalar_boundaries_accepted_for_all_chunkings() {
        for codepoint in [
            0x7F, 0x80, 0x7FF, 0x800, 0xD7FF, 0xE000, 0xFFFF, 0x10000, 0x10FFFF,
        ] {
            let ch = char::from_u32(codepoint).unwrap();
            let mut input = ch.to_string().into_bytes();
            assert!(std::str::from_utf8(&input).is_ok());
            input.push(b'\n');
            for chunks in [vec![input.len()], vec![1], vec![2, 1, 3, 1, 4]] {
                assert!(
                    !invalid_utf8_with_chunks(&input, &chunks),
                    "valid U+{codepoint:04X} rejected with chunks {chunks:?}"
                );
            }
        }
    }

    #[test]
    fn utf8_illegal_sequences_rejected_for_all_chunkings() {
        let sequences: &[&[u8]] = &[
            b"\xC0\xAF",
            b"\xE0\x80\xAF",
            b"\xED\xA0\x80",
            b"\xF0\x80\x80\x80",
            b"\xF4\x90\x80\x80",
            b"\x80",
            b"\xE2\x82",
        ];
        for sequence in sequences {
            assert!(std::str::from_utf8(sequence).is_err());
            let mut input = sequence.to_vec();
            input.push(b'\n');
            for chunks in [vec![input.len()], vec![1], vec![2, 1, 3, 1, 4]] {
                assert!(
                    invalid_utf8_with_chunks(&input, &chunks),
                    "illegal {sequence:02X?} accepted with chunks {chunks:?}"
                );
            }
        }
    }

    #[test]
    fn utf8_second_byte_constraints_cross_64k_chunks() {
        let cases: &[(&[u8], bool)] = &[
            (b"\xE0\xA0\x80", false),
            (b"\xE0\x9F\xBF", true),
            (b"\xED\x9F\xBF", false),
            (b"\xED\xA0\x80", true),
            (b"\xF0\x90\x80\x80", false),
            (b"\xF0\x8F\xBF\xBF", true),
            (b"\xF4\x8F\xBF\xBF", false),
            (b"\xF4\x90\x80\x80", true),
        ];
        for (sequence, invalid) in cases {
            let mut input = vec![b'a'; 64 * 1024 - 1];
            input.extend_from_slice(sequence);
            input.push(b'\n');
            assert_eq!(
                invalid_utf8_with_chunks(&input, &[64 * 1024]),
                *invalid,
                "unexpected result for {sequence:02X?} at 64 KiB boundary"
            );
        }
    }
}
