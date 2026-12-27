//! checkin 解析 notice（内部 draft 类别）。
//!
//! 机制沿用 bh-source 的 R3-11/R3-12 有界收集设计：类别计数全量、
//! 样例有界（256 条）、超界只计数、detail 按 256 字节预算截断、
//! 对外隐私投影不携带原始值。新增类别只属于内部 draft
//! （交接任务 2 口径：不为 notice 新增公共错误码）。

use std::collections::BTreeMap;

/// notice 样例上限（超出只计数，不保留样例）。
pub const MAX_NOTICE_SAMPLES: usize = 256;
/// detail 单条字节预算（超出截断并加标记）。
pub const MAX_NOTICE_DETAIL_BYTES: usize = 256;
const TRUNCATION_MARKER: &str = "…[truncated]";

/// 按字节预算截断（UTF-8 字符边界安全），未超限时原样返回。
pub fn truncate_detail(s: &str) -> String {
    if s.len() <= MAX_NOTICE_DETAIL_BYTES {
        return s.to_string();
    }
    let mut end = MAX_NOTICE_DETAIL_BYTES;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &s[..end], TRUNCATION_MARKER)
}

/// checkin 解析 notice 类别（内部 draft，不进入公共错误码 registry）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckinNoticeKind {
    /// 数值字段以浮点形式出现（gmcd/ble 反例）：宽容接受并保真保留为 Float，
    /// 不静默截断、不舍入（D5=2 已决策，2026-11-04：宽容解析 + 浮点保真）。
    FloatFieldTolerated { record: String, field: String },
    /// 扩展列按登记演进规则处理（bt 第 12 列 screenDozeTime，v27..36 登记窗口）。
    ExtensionColumnHandled { record: String, detail: String },
    /// 实际列数多于版本登记列数：超出列忽略（不静默补值、不入值）。
    ExtraColumnsIgnored {
        record: String,
        expected: usize,
        actual: usize,
    },
    /// 实际列数少于版本登记列数：缺失字段保持缺失（不补 0）。
    MissingColumns {
        record: String,
        expected: usize,
        actual: usize,
    },
    /// 版本超出登记范围（report version <11 / >36 / 未知）：restricted draft
    /// 行为（设计 5.2），只按正式登记字段名保守消费，记明边界。
    RestrictedVersion { record: String, detail: String },
    /// v17 布局歧义已按固定规则判定（gble：整文件 gwfcd + tx 数）：每条有效
    /// 记录发一条，detail 为固定分支文本（不含输入数值）。
    AmbiguousLayoutResolved { record: String, detail: String },
    /// 未登记/未实现记录类别：跳过该行，不 fatal。
    UnknownRecordType { record: String },
    /// 结构已识别但语义解析未实现（h 历史行 / hsp 字符串池，M1-1）：跳过，不 fatal。
    DeferredRecordType { record: String },
    /// 数值字段出现非数字词素：原样保留为 Str，不静默补值。
    NonNumericField { record: String, field: String },
    /// 畸形行（结构不符 8/9 wire 标记 + uid + 类型 + 类别 四段）：跳过，不 fatal。
    MalformedLine { detail: String },
}

impl CheckinNoticeKind {
    /// 稳定类别名（用于按类别计数与投影）。
    pub fn kind_name(&self) -> &'static str {
        match self {
            CheckinNoticeKind::FloatFieldTolerated { .. } => "FloatFieldTolerated",
            CheckinNoticeKind::ExtensionColumnHandled { .. } => "ExtensionColumnHandled",
            CheckinNoticeKind::ExtraColumnsIgnored { .. } => "ExtraColumnsIgnored",
            CheckinNoticeKind::MissingColumns { .. } => "MissingColumns",
            CheckinNoticeKind::RestrictedVersion { .. } => "RestrictedVersion",
            CheckinNoticeKind::AmbiguousLayoutResolved { .. } => "AmbiguousLayoutResolved",
            CheckinNoticeKind::UnknownRecordType { .. } => "UnknownRecordType",
            CheckinNoticeKind::DeferredRecordType { .. } => "DeferredRecordType",
            CheckinNoticeKind::NonNumericField { .. } => "NonNumericField",
            CheckinNoticeKind::MalformedLine { .. } => "MalformedLine",
        }
    }
}

/// 单条 notice（含行号定位）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckinNotice {
    pub line_no: u64,
    pub kind: CheckinNoticeKind,
}

impl CheckinNotice {
    /// 对外隐私投影：只保留类别、行号与记录/字段名，不携带原始值（R3-12 同口径）。
    pub fn privacy_projection(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "kind": self.kind.kind_name(),
            "line_no": self.line_no,
        });
        match &self.kind {
            CheckinNoticeKind::FloatFieldTolerated { record, field }
            | CheckinNoticeKind::NonNumericField { record, field } => {
                v["record"] = serde_json::Value::String(record.clone());
                v["field"] = serde_json::Value::String(field.clone());
            }
            CheckinNoticeKind::ExtensionColumnHandled { record, detail }
            | CheckinNoticeKind::RestrictedVersion { record, detail }
            | CheckinNoticeKind::AmbiguousLayoutResolved { record, detail } => {
                v["record"] = serde_json::Value::String(record.clone());
                v["detail"] = serde_json::Value::String(detail.clone());
            }
            CheckinNoticeKind::ExtraColumnsIgnored {
                record,
                expected,
                actual,
            }
            | CheckinNoticeKind::MissingColumns {
                record,
                expected,
                actual,
            } => {
                v["record"] = serde_json::Value::String(record.clone());
                v["expected"] = serde_json::json!(expected);
                v["actual"] = serde_json::json!(actual);
            }
            CheckinNoticeKind::UnknownRecordType { record }
            | CheckinNoticeKind::DeferredRecordType { record } => {
                v["record"] = serde_json::Value::String(record.clone());
            }
            CheckinNoticeKind::MalformedLine { .. } => {}
        }
        v
    }
}

/// 有界收集结果：样例 + 全量类别计数 + 省略数。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CheckinNoticeTotals {
    pub samples: Vec<CheckinNotice>,
    pub counts: BTreeMap<&'static str, u64>,
    pub omitted: u64,
}

/// 单个（类别, 记录名）键的样例上限：保证 gmcd/ble/bt 等少数类别的
/// notice 不被海量 h/hsp 行挤出样例窗口（计数永远全量）。
pub const MAX_SAMPLES_PER_KEY: usize = 4;

/// 有界 notice 收集器（与 bh-source NoticeCollector 同机制；
/// 差异：样例按 (类别, 记录名) 键分层采样，便于少数类别可观察）。
#[derive(Debug, Default)]
pub struct CheckinNoticeCollector {
    samples: Vec<CheckinNotice>,
    counts: BTreeMap<&'static str, u64>,
    per_key: BTreeMap<(String, String), usize>,
    omitted: u64,
}

fn sanitize(notice: &mut CheckinNotice) {
    match &mut notice.kind {
        CheckinNoticeKind::ExtensionColumnHandled { detail, .. }
        | CheckinNoticeKind::RestrictedVersion { detail, .. }
        | CheckinNoticeKind::AmbiguousLayoutResolved { detail, .. } => {
            *detail = truncate_detail(detail);
        }
        CheckinNoticeKind::MalformedLine { detail } => {
            *detail = truncate_detail(detail);
        }
        _ => {}
    }
}

/// 样例分层键：(类别名, 记录名)；无记录名的类别用空串。
fn sample_key(notice: &CheckinNotice) -> (String, String) {
    let record = match &notice.kind {
        CheckinNoticeKind::FloatFieldTolerated { record, .. }
        | CheckinNoticeKind::NonNumericField { record, .. }
        | CheckinNoticeKind::ExtensionColumnHandled { record, .. }
        | CheckinNoticeKind::RestrictedVersion { record, .. }
        | CheckinNoticeKind::AmbiguousLayoutResolved { record, .. }
        | CheckinNoticeKind::ExtraColumnsIgnored { record, .. }
        | CheckinNoticeKind::MissingColumns { record, .. }
        | CheckinNoticeKind::UnknownRecordType { record }
        | CheckinNoticeKind::DeferredRecordType { record } => record.clone(),
        CheckinNoticeKind::MalformedLine { .. } => String::new(),
    };
    (notice.kind.kind_name().to_string(), record)
}

impl CheckinNoticeCollector {
    pub fn push(&mut self, mut notice: CheckinNotice) {
        sanitize(&mut notice);
        let name = notice.kind.kind_name();
        *self.counts.entry(name).or_insert(0) += 1;
        let key = sample_key(&notice);
        let kept = self.per_key.entry(key).or_insert(0);
        if *kept < MAX_SAMPLES_PER_KEY && self.samples.len() < MAX_NOTICE_SAMPLES {
            *kept += 1;
            self.samples.push(notice);
        } else {
            self.omitted += 1;
        }
    }

    pub fn finish(self) -> CheckinNoticeTotals {
        CheckinNoticeTotals {
            samples: self.samples,
            counts: self.counts,
            omitted: self.omitted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_collector_keeps_full_counts() {
        let mut c = CheckinNoticeCollector::default();
        for i in 0..300 {
            c.push(CheckinNotice {
                line_no: i,
                kind: CheckinNoticeKind::UnknownRecordType {
                    record: format!("rec{i}"),
                },
            });
        }
        let totals = c.finish();
        assert_eq!(totals.samples.len(), MAX_NOTICE_SAMPLES);
        assert_eq!(totals.counts.get("UnknownRecordType"), Some(&300));
        assert_eq!(totals.omitted, 44);
    }

    #[test]
    fn per_key_sampling_keeps_minority_kinds_observable() {
        // 海量同键 notice 不得挤掉其他类别的样例
        let mut c = CheckinNoticeCollector::default();
        for i in 0..1000 {
            c.push(CheckinNotice {
                line_no: i,
                kind: CheckinNoticeKind::DeferredRecordType { record: "h".into() },
            });
        }
        c.push(CheckinNotice {
            line_no: 2000,
            kind: CheckinNoticeKind::FloatFieldTolerated {
                record: "gmcd".into(),
                field: "power_mah".into(),
            },
        });
        let totals = c.finish();
        assert_eq!(totals.counts.get("DeferredRecordType"), Some(&1000));
        assert!(
            totals.samples.iter().any(|n| matches!(
                &n.kind,
                CheckinNoticeKind::FloatFieldTolerated { record, .. } if record == "gmcd"
            )),
            "gmcd 浮点 notice 必须在样例中可观察"
        );
        assert!(totals.omitted >= 1000 - MAX_SAMPLES_PER_KEY as u64);
    }

    #[test]
    fn privacy_projection_drops_raw_values() {
        let n = CheckinNotice {
            line_no: 3,
            kind: CheckinNoticeKind::MalformedLine {
                detail: "secret-token-123".into(),
            },
        };
        let v = n.privacy_projection();
        let s = v.to_string();
        assert!(s.contains("MalformedLine"));
        assert!(!s.contains("secret-token-123"));
    }

    /// AmbiguousLayoutResolved 隐私投影：kind/line_no/record/detail 齐全，
    /// detail 为固定分支文本（构造输入不含数值）。
    #[test]
    fn ambiguous_layout_resolved_privacy_projection() {
        let detail = "branch=no_gwfcd_single_tx; power_mah and tx_0_time_msec swapped";
        let n = CheckinNotice {
            line_no: 5,
            kind: CheckinNoticeKind::AmbiguousLayoutResolved {
                record: "gble".into(),
                detail: detail.into(),
            },
        };
        let v = n.privacy_projection();
        assert_eq!(v["kind"], "AmbiguousLayoutResolved");
        assert_eq!(v["line_no"], 5);
        assert_eq!(v["record"], "gble");
        assert_eq!(v["detail"], detail);
        assert_eq!(n.kind.kind_name(), "AmbiguousLayoutResolved");
    }

    /// AmbiguousLayoutResolved 分层 sample key 按 (类别, 记录名) 分组：
    /// 计数全量，少数记录名不被挤出样例窗口。
    #[test]
    fn ambiguous_layout_resolved_sample_key_groups_by_record() {
        let mut c = CheckinNoticeCollector::default();
        for i in 0..10 {
            c.push(CheckinNotice {
                line_no: i,
                kind: CheckinNoticeKind::AmbiguousLayoutResolved {
                    record: "gble".into(),
                    detail: "branch=gwfcd_present; controller order kept".into(),
                },
            });
        }
        c.push(CheckinNotice {
            line_no: 100,
            kind: CheckinNoticeKind::AmbiguousLayoutResolved {
                record: "other".into(),
                detail: "branch=gwfcd_present; controller order kept".into(),
            },
        });
        let totals = c.finish();
        assert_eq!(totals.counts.get("AmbiguousLayoutResolved"), Some(&11));
        let gble_kept = totals
            .samples
            .iter()
            .filter(|n| {
                matches!(&n.kind,
                CheckinNoticeKind::AmbiguousLayoutResolved { record, .. } if record == "gble")
            })
            .count();
        assert_eq!(gble_kept, MAX_SAMPLES_PER_KEY);
        assert!(totals.samples.iter().any(|n| matches!(
            &n.kind,
            CheckinNoticeKind::AmbiguousLayoutResolved { record, .. } if record == "other"
        )));
    }
}
