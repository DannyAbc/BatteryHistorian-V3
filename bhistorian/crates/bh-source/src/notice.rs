use std::collections::BTreeMap;

use crate::error::{NoticeKind, ScanNotice};

/// notice 样例上限（超出只计数，不保留样例）。
pub(crate) const MAX_NOTICE_SAMPLES: usize = 256;

/// R3-12：notice detail 单条字节预算（超出截断并加标记；计数不受影响）。
pub(crate) const MAX_NOTICE_DETAIL_BYTES: usize = 256;
const TRUNCATION_MARKER: &str = "…[truncated]";

/// 按字节预算截断（UTF-8 字符边界安全），未超限时原样返回。
pub(crate) fn truncate_detail(s: &str) -> String {
    if s.len() <= MAX_NOTICE_DETAIL_BYTES {
        return s.to_string();
    }
    let mut end = MAX_NOTICE_DETAIL_BYTES;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &s[..end], TRUNCATION_MARKER)
}

/// R3-12：detail 字段截断（MetadataConflict / LayoutNoticed / 时区与日期 detail）。
fn sanitize_notice(notice: &mut ScanNotice) {
    match &mut notice.kind {
        NoticeKind::MetadataConflict { kept, dropped, .. } => {
            *kept = truncate_detail(kept);
            *dropped = truncate_detail(dropped);
        }
        NoticeKind::LayoutNoticed { detail } => {
            *detail = truncate_detail(detail);
        }
        NoticeKind::TimezoneUnresolved { detail } => {
            *detail = truncate_detail(detail);
        }
        NoticeKind::InvalidDumpstateTime { detail } => {
            *detail = truncate_detail(detail);
        }
        _ => {}
    }
}

#[derive(Debug, Default)]
pub struct NoticeTotals {
    pub samples: Vec<ScanNotice>,
    pub counts: BTreeMap<&'static str, u64>,
    pub omitted: u64,
}

impl NoticeTotals {
    pub fn iter(&self) -> std::slice::Iter<'_, ScanNotice> {
        self.samples.iter()
    }
}

/// 所有扫描 notice 共用的有界收集与收尾规则。
#[derive(Debug, Default)]
pub(crate) struct NoticeCollector {
    samples: Vec<ScanNotice>,
    counts: BTreeMap<&'static str, u64>,
    omitted: u64,
}

impl NoticeCollector {
    pub fn push(&mut self, mut notice: ScanNotice) {
        sanitize_notice(&mut notice);
        let name = notice.kind.kind_name();
        *self.counts.entry(name).or_insert(0) += 1;
        if self.samples.len() < MAX_NOTICE_SAMPLES {
            self.samples.push(notice);
        } else {
            self.omitted += 1;
        }
    }

    /// 合并另一个已完成的有界结果；未保留样例的类别计数不会丢失。
    pub fn extend(&mut self, totals: NoticeTotals) {
        let mut kept_by_kind = BTreeMap::new();
        for notice in totals.samples {
            *kept_by_kind.entry(notice.kind.kind_name()).or_insert(0_u64) += 1;
            self.push(notice);
        }
        for (kind, count) in totals.counts {
            let not_kept = count.saturating_sub(kept_by_kind.get(kind).copied().unwrap_or(0));
            *self.counts.entry(kind).or_insert(0) += not_kept;
            self.omitted += not_kept;
        }
    }

    pub fn finish(self) -> NoticeTotals {
        NoticeTotals {
            samples: self.samples,
            counts: self.counts,
            omitted: self.omitted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{NoticeKind, ScanNotice};

    #[test]
    fn detail_truncated_with_marker() {
        let long = "x".repeat(300);
        let t = truncate_detail(&long);
        assert!(t.ends_with(TRUNCATION_MARKER), "截断必须有标记: {t:?}");
        assert!(t.len() <= MAX_NOTICE_DETAIL_BYTES + TRUNCATION_MARKER.len());
        assert_ne!(t, long);
    }

    #[test]
    fn utf8_boundary_safe_truncation() {
        let long = "中".repeat(200); // 600 字节
        let t = truncate_detail(&long);
        assert!(t.ends_with(TRUNCATION_MARKER));
        assert!(std::str::from_utf8(t.as_bytes()).is_ok());
    }

    #[test]
    fn short_detail_untouched() {
        assert_eq!(truncate_detail("ok"), "ok");
    }

    #[test]
    fn collector_truncates_conflict_details_and_keeps_counts() {
        let mut c = NoticeCollector::default();
        let long = "y".repeat(500);
        c.push(ScanNotice {
            line_no: Some(7),
            kind: NoticeKind::MetadataConflict {
                field: "device_id".into(),
                kept: long.clone(),
                dropped: long,
            },
        });
        let totals = c.finish();
        assert_eq!(totals.counts.get("MetadataConflict"), Some(&1));
        let n = &totals.samples[0];
        match &n.kind {
            NoticeKind::MetadataConflict { kept, dropped, .. } => {
                assert!(kept.ends_with(TRUNCATION_MARKER));
                assert!(dropped.ends_with(TRUNCATION_MARKER));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn collector_truncates_layout_detail() {
        let mut c = NoticeCollector::default();
        c.push(ScanNotice {
            line_no: None,
            kind: NoticeKind::LayoutNoticed {
                detail: "z".repeat(400),
            },
        });
        let totals = c.finish();
        match &totals.samples[0].kind {
            NoticeKind::LayoutNoticed { detail } => assert!(detail.ends_with(TRUNCATION_MARKER)),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn mixed_notices_preserved_with_full_counts() {
        let mut c = NoticeCollector::default();
        for i in 0..300 {
            c.push(ScanNotice {
                line_no: Some(i),
                kind: NoticeKind::NulByte,
            });
            c.push(ScanNotice {
                line_no: Some(i),
                kind: NoticeKind::MetadataConflict {
                    field: "f".into(),
                    kept: "a".repeat(300),
                    dropped: "b".into(),
                },
            });
        }
        let totals = c.finish();
        // 样例上限不变；计数全量
        assert_eq!(totals.samples.len(), MAX_NOTICE_SAMPLES);
        assert_eq!(totals.counts.get("NulByte"), Some(&300));
        assert_eq!(totals.counts.get("MetadataConflict"), Some(&300));
        // 样例内 detail 已截断
        assert!(totals.samples.iter().all(|n| match &n.kind {
            NoticeKind::MetadataConflict { kept, .. } => kept.ends_with(TRUNCATION_MARKER),
            _ => true,
        }));
    }

    #[test]
    fn privacy_projection_hides_values() {
        // R3-12：对外投影不携带 kept/dropped 原始值
        let n = ScanNotice {
            line_no: Some(3),
            kind: NoticeKind::MetadataConflict {
                field: "device_id".into(),
                kept: "secret-a".into(),
                dropped: "secret-b".into(),
            },
        };
        let v = n.privacy_projection();
        let s = v.to_string();
        assert!(s.contains("\"field\":\"device_id\""));
        assert!(!s.contains("secret-a") && !s.contains("secret-b"));
    }
}
