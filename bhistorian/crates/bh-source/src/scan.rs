//! 单文本报告的完整流式扫描：section 索引 + 元数据 + 哈希 + 预算。
//!
//! 对应 bugreportutils.go 的 ExtractBatterystatsCheckin / ParseMetaInfo 组合，
//! 但一次流式扫描完成，不构造整份字符串副本（设计 5.1）。

use std::io::Read;

use crate::budget::SourceBudget;
use crate::error::{ScanNotice, SourceError};
use crate::lines::scan_lines;
use crate::metadata::{BugReportFeatures, BugReportMeta, MetaCollector};
use crate::notice::{NoticeCollector, NoticeTotals};
use crate::section::{match_section_header, SectionIndex, SectionRecord};
use std::collections::BTreeMap;

/// 一份文本 bugreport 的扫描结果（全部为小型元数据，原始内容不驻留内存）。
#[derive(Debug)]
pub struct TextScan {
    pub meta: BugReportMeta,
    pub features: BugReportFeatures,
    pub sections: SectionIndex,
    /// CHECKIN BATTERYSTATS section（ExtractBatterystatsCheckin 的范围版）。
    pub checkin: Option<SectionRecord>,
    /// 首条 checkin vers 原文（供按需 section 读取保留版本门）。
    pub vers_line: Option<String>,
    pub sha256: [u8; 32],
    pub total_bytes: u64,
    pub line_count: u64,
    /// 有界 notice 样例。
    pub notices: Vec<ScanNotice>,
    /// 按类别计数。
    pub notice_counts: BTreeMap<&'static str, u64>,
    /// 省略的 notice 数。
    pub notices_omitted: u64,
}

/// 流式扫描一份文本输入。
pub fn scan_reader<R: Read>(reader: R, budget: &SourceBudget) -> Result<TextScan, SourceError> {
    let mut collector = MetaCollector::new();
    let mut sections: Vec<SectionRecord> = Vec::new();
    let mut vers_line = None;
    // 当前打开的 section 在 sections 中的下标；body 边界在遇到下个 header / EOF 时闭合。
    let mut open: Option<usize> = None;

    let totals = scan_lines(reader, budget, |line| {
        collector.accept(line.line_no, line.content);
        if vers_line.is_none() && line.content.windows(6).any(|window| window == b",vers,") {
            vers_line = Some(String::from_utf8_lossy(line.content).into_owned());
        }
        if let Some(name) = match_section_header(line.content) {
            if let Some(idx) = open {
                sections[idx].body_end_byte = line.byte_start;
                sections[idx].body_end_line = line.line_no;
            }
            sections.push(SectionRecord {
                name,
                header_line: line.line_no,
                body_start_line: line.line_no + 1,
                body_start_byte: line.next_start,
                body_end_byte: line.next_start, // 占位，闭合时修正
                body_end_line: line.line_no + 1,
            });
            open = Some(sections.len() - 1);
        }
        Ok(())
    })?;

    // EOF 闭合
    if let Some(idx) = open {
        sections[idx].body_end_byte = totals.total_bytes;
        sections[idx].body_end_line = totals.line_count + 1;
    }

    let (meta, features, meta_notices) = collector.finish();
    let mut notice_collector = NoticeCollector::default();
    notice_collector.extend(meta_notices);
    notice_collector.extend(NoticeTotals {
        samples: totals.notices,
        counts: totals.notice_counts,
        omitted: totals.notices_omitted,
    });
    let notice_totals = notice_collector.finish();

    let checkin = sections
        .iter()
        .find(|s| s.name.contains("CHECKIN BATTERYSTATS"))
        .cloned();

    Ok(TextScan {
        meta,
        features,
        sections: SectionIndex { sections },
        checkin,
        vers_line,
        sha256: totals.sha256,
        total_bytes: totals.total_bytes,
        line_count: totals.line_count,
        notices: notice_totals.samples,
        notice_counts: notice_totals.counts,
        notices_omitted: notice_totals.omitted,
    })
}

/// 提取 checkin section 的原始字节范围（供流式重读；ZIP 条目为解压后偏移）。
pub fn checkin_byte_range(scan: &TextScan) -> Option<(u64, u64)> {
    scan.checkin
        .as_ref()
        .map(|s| (s.body_start_byte, s.body_end_byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const SAMPLE: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,l,vers,21,21,21\n\
9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400\n\
------ SECTION DUMPSYS ------\n\
some dump content\n";

    #[test]
    fn scans_sections_and_meta() {
        let budget = SourceBudget::default();
        let scan = scan_reader(SAMPLE.as_bytes(), &budget).unwrap();
        assert!(scan.features.is_bug_report());
        assert_eq!(scan.meta.sdk_version, None); // 本样本无 sdk 行，保持缺失
        assert_eq!(scan.sections.sections.len(), 2);
        let checkin = scan.checkin.as_ref().unwrap();
        assert_eq!(
            checkin.name,
            "CHECKIN BATTERYSTATS (dumpsys batterystats --checkin)"
        );
        assert_eq!(checkin.body_start_line, 4);
        assert_eq!(checkin.body_end_line, 6);
        // 字节范围精确：截取内容应为两行 checkin
        let (s, e) = checkin_byte_range(&scan).unwrap();
        let body = &SAMPLE.as_bytes()[s as usize..e as usize];
        assert_eq!(
            String::from_utf8_lossy(body),
            "9,0,l,vers,21,21,21\n9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400\n"
        );
    }

    #[test]
    fn not_a_bug_report_without_features() {
        let budget = SourceBudget::default();
        let scan = scan_reader(b"hello world\n".as_slice(), &budget).unwrap();
        assert!(!scan.features.is_bug_report());
        assert!(scan.checkin.is_none());
    }

    #[test]
    fn deterministic_hash() {
        let budget = SourceBudget::default();
        let a = scan_reader(SAMPLE.as_bytes(), &budget).unwrap();
        let b = scan_reader(SAMPLE.as_bytes(), &budget).unwrap();
        assert_eq!(a.sha256, b.sha256);
    }

    #[test]
    fn metadata_conflicts_use_bounded_samples_and_complete_counts() {
        let mut input = b"DeviceID: 0\n".to_vec();
        for id in 1..=300 {
            input.extend_from_slice(format!("DeviceID: {id}\n").as_bytes());
        }
        let scan = scan_reader(input.as_slice(), &SourceBudget::default()).unwrap();
        assert_eq!(scan.notices.len(), 256);
        assert_eq!(scan.notice_counts.get("MetadataConflict"), Some(&300));
        assert_eq!(scan.notices_omitted, 44);
        assert_eq!(scan.meta.device_id.as_deref(), Some("300"));
    }

    #[test]
    fn line_and_metadata_notices_share_one_final_budget() {
        let mut input = b"DeviceID: 0\n".to_vec();
        for id in 1..=300 {
            input.extend_from_slice(format!("DeviceID: {id}\n").as_bytes());
        }
        for _ in 0..300 {
            input.extend_from_slice(b"bad\x00line\n");
        }
        let scan = scan_reader(input.as_slice(), &SourceBudget::default()).unwrap();
        assert_eq!(scan.notices.len(), 256);
        assert_eq!(scan.notice_counts.get("MetadataConflict"), Some(&300));
        assert_eq!(scan.notice_counts.get("NulByte"), Some(&300));
        assert_eq!(scan.notices_omitted, 344);
    }
}
