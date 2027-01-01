//! P78／B2：history-findings read-time 呈现视图（HTML／ai-context 共享）。
//!
//! 消费既有 P63 `derive_history_findings` 产出的 `FindingsReport`（同一派生，
//! 不重算六规则／不重排 findings／不二次舍入），形成只读呈现视图：
//! - `face="findings/v1"`、`source_mode="read-time"`、`source_id`、`report_version: i64`；
//! - `case{record_count,records_sha256}` 与 `window/rules/findings/skipped/truncated`
//!   字段口径逐字沿用既有 `FindingsReport`（severity 镜像 Finding 顶层标准字段；
//!   不新增 rank/confidence/device 等无来源字段）；
//! - HTML 与 AI 共用同一行／摘要类型，避免两套数值分别实现。
//!
//! `report_version` 直接保留 history header 的 i64：缺 header／末行非 summary 由
//! 既有源码（`cmd_history_findings`）回退为 0，本层不做 Option/null/`~` 呈现。
//! 不持久化 case、不解析输入、不计算规则；身份校验复用 P74 同构谓词
//! （case records 的 `checkin.meta` source_id 恰为 1 且等于输入 source_id）。

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use bh_query::AggNumber;
use bh_record::StandardRecord;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::findings::{
    Finding, FindingsCase, FindingsReport, RuleDecl, SkippedRule, FINDINGS_SCHEMA_VERSION,
};
use crate::{OutputError, SummaryWindow};

/// 契约面（复用 findings/v1：同一 DTO 口径）。
pub const HISTORY_FINDINGS_FACE: &str = FINDINGS_SCHEMA_VERSION;
/// 来源模式（read-time：不持久化 case）。
pub const HISTORY_FINDINGS_SOURCE_MODE: &str = "read-time";
/// AI 选择行上限（canonical 前缀）。
pub const HISTORY_FINDINGS_AI_LIMIT: usize = 8;
/// AI 单行证据上限（同 finding HTML 证据前 3 项）。
pub const HISTORY_FINDINGS_AI_EVIDENCE_LIMIT: usize = 3;

/// HTML 固定注记（原样经 html_escape 渲染）。
pub const B2_NOTE_READ_TIME: &str = "B2 为 read-time 派生：报告在本次 export/ai-context 调用时由同一输入重新计算，不写入 case、不持久化；evidence_record_ids 与 case.records_sha256 属 history 投影，不能用 evidence --case 或 export --format ndjson 下钻；finding_id 仅在本次报告内按规则编号。";
/// 有信号状态行模板（`{n}`＝findings 条数）。
pub const B2_STATE_FINDINGS: &str =
    "B2 history 异常信号（{n} 条；六规则：CHG/DSG/DOZE/KWL/SCREEN/WAKE；启发式阈值·事实比较·非因果断言）";
/// 零信号状态行。
pub const B2_STATE_NO_SIGNAL: &str = "无 B2 异常信号（规则评估完成；见跳过规则）";
/// 跳过（部分证据）小节标题。
pub const B2_STATE_PARTIAL: &str =
    "部分证据：下列规则前置不满足或证据门跳过（未评估/未归因；不补造）";
/// 呈现派生／身份失败固定 stderr 行。
pub const B2_STATE_ERROR: &str = "未生成 B2 呈现：输入或身份校验失败（无部分输出）";

/// 有信号状态行（n＝findings 条数；n=0 时调用方用 `B2_STATE_NO_SIGNAL`）。
pub fn state_findings(n: usize) -> String {
    B2_STATE_FINDINGS.replace("{n}", &n.to_string())
}

/// read-time history-findings 只读视图（HTML 全量 canonical 序；AI 另做选择）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HistoryFindingsView {
    /// 契约面（findings/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id（内容域分离哈希；不从 case 反推）。
    pub source_id: String,
    /// 观测 report_version（history header i64；缺 header 由上层回退 0）。
    pub report_version: i64,
    /// case 身份摘要（history 投影 envelope；非 case records.jsonl）。
    pub case: FindingsCase,
    /// 观测窗口（history 投影 summary 口径；不参与规则阈值）。
    pub window: SummaryWindow,
    /// 6 规则声明（rule_id 字典序；既有派生原序）。
    pub rules: Vec<RuleDecl>,
    /// 异常信号（canonical 原序，≤64；不重排、不二次舍入）。
    pub findings: Vec<Finding>,
    /// 跳过规则（既有派生原序）。
    pub skipped: Vec<SkippedRule>,
    #[serde(default)]
    pub matched_count: u64,
    #[serde(default)]
    pub emitted_count: u64,
    /// 是否发生 B2 派生 64 上限截断（与 AI 预算裁剪互不相干）。
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_summaries: Option<Vec<crate::bh_report_model::BhHistoryOverview>>,
}

/// 单条 AI 有界行（canonical 前缀；证据取同 finding 前 3 项）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HistoryFindingRow {
    /// 确定性 ID（本次报告内按规则编号）。
    pub finding_id: String,
    /// 规则 ID（登记常量）。
    pub rule_id: String,
    /// 实体键（无实体为空串）。
    pub entity_key: String,
    /// 主 metric。
    pub metric_name: String,
    /// 观测值（DTO 数值原样，BTreeMap 键序）。
    pub observed: BTreeMap<String, AggNumber>,
    /// applied 阈值（DTO 数值原样，BTreeMap 键序）。
    pub threshold: BTreeMap<String, AggNumber>,
    /// 证据 record ID（canonical 前 3，属 history 投影）。
    pub evidence_record_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<BTreeMap<String, String>>,
    /// 严重度档位（顶层标准字段，镜像 Finding.severity；N-3）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
}

/// AI-context 加性可选 history_findings（有界行＋total/selected/omitted 计数）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextHistoryFindings {
    /// 契约面（findings/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 report_version（i64；缺 header 回退 0）。
    pub report_version: i64,
    /// history 投影记录数。
    pub record_count: u64,
    /// history 投影 records_sha256（envelope JSON 口径）。
    pub records_sha256: String,
    /// 截断前匹配 findings 条数（预算裁剪不改）。
    pub findings_total: u64,
    /// 实际选择行数。
    pub selected_count: u64,
    /// 被省略行数（findings_total-selected_count）。
    pub omitted_count: u64,
    /// 6 规则声明（全量摘要，预算裁剪保留）。
    pub rules: Vec<RuleDecl>,
    /// canonical 前缀选择行（≤8，预算可 8→4→0）。
    pub rows: Vec<HistoryFindingRow>,
    /// 跳过规则（全量摘要，预算裁剪保留）。
    pub skipped: Vec<SkippedRule>,
    /// B2 派生 64 上限截断标志（非 AI 预算裁剪）。
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_summaries: Option<Vec<crate::bh_report_model::BhHistoryOverview>>,
}

impl AiContextHistoryFindings {
    /// 预算裁剪后刷新 selected/omitted 计数（保留总体摘要）。
    pub fn refresh_counts(&mut self) {
        self.selected_count = self.rows.len() as u64;
        self.omitted_count = self.findings_total.saturating_sub(self.selected_count);
    }
}

/// 视图层错误前缀（区别于 job-pairs 面：呈现面固定 stderr 行只认本前缀）。
const VIEW_ERROR_PREFIX: &str = "history-findings view:";

fn corrupt(msg: impl std::fmt::Display) -> OutputError {
    OutputError::InputCorrupt(format!("{VIEW_ERROR_PREFIX} {msg}"))
}

/// 呈现面身份／视图错误识别（CLI 据此统一固定 stderr 行＋exit 2；
/// job-pairs 身份错误不受影响）。
pub fn is_history_findings_identity_error(e: &OutputError) -> bool {
    matches!(e, OutputError::InputCorrupt(detail) if detail.starts_with(VIEW_ERROR_PREFIX))
}

/// 既有 `FindingsReport` → 只读呈现视图（字段口径零漂移，不重算／不重排）。
pub fn build_view(
    report: &FindingsReport,
    source_id: &str,
    report_version: i64,
) -> HistoryFindingsView {
    HistoryFindingsView {
        face: HISTORY_FINDINGS_FACE.to_string(),
        source_mode: HISTORY_FINDINGS_SOURCE_MODE.to_string(),
        source_id: source_id.to_string(),
        report_version,
        case: report.case.clone(),
        window: report.window.clone(),
        rules: report.rules.clone(),
        findings: report.findings.clone(),
        skipped: report.skipped.clone(),
        matched_count: report.matched_count,
        emitted_count: report.emitted_count,
        truncated: report.truncated,
        history_summaries: None,
    }
}

/// 输出层共享身份校验：case checkin.meta 唯一 source_id 必须等于输入 source_id。
/// 无 checkin.meta／多身份／不匹配均拒绝（禁止仅凭文件名/路径/位置绑定）。
pub fn validate_identity(records: &[StandardRecord], source_id: &str) -> Result<(), OutputError> {
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for rec in records {
        if rec.order_key.metric_name == "checkin.meta" {
            ids.insert(rec.order_key.source_id.to_hex());
        }
    }
    if ids.len() != 1 || !ids.contains(source_id) {
        return Err(corrupt(format!(
            "read-time 身份不匹配：case checkin.meta source_id 须恰为 1 且等于输入 source_id（case={ids:?} input={source_id}）"
        )));
    }
    Ok(())
}

/// canonical 前缀选择（不做数值重排；证据取前 3）。返回有界 AI DTO。
pub fn select_ai(view: &HistoryFindingsView) -> AiContextHistoryFindings {
    let rows: Vec<HistoryFindingRow> = view
        .findings
        .iter()
        .take(HISTORY_FINDINGS_AI_LIMIT)
        .map(|f| HistoryFindingRow {
            finding_id: f.finding_id.clone(),
            rule_id: f.rule_id.clone(),
            entity_key: f.entity_key.clone(),
            metric_name: f.metric_name.clone(),
            observed: f.observed.clone(),
            threshold: f.threshold.clone(),
            evidence_record_ids: f
                .evidence_record_ids
                .iter()
                .take(HISTORY_FINDINGS_AI_EVIDENCE_LIMIT)
                .cloned()
                .collect(),
            dimensions: f.dimensions.clone(),
            severity: f.severity.clone(),
        })
        .collect();
    let mut dto = AiContextHistoryFindings {
        face: view.face.clone(),
        source_mode: view.source_mode.clone(),
        source_id: view.source_id.clone(),
        report_version: view.report_version,
        record_count: view.case.record_count,
        records_sha256: view.case.records_sha256.clone(),
        findings_total: view.matched_count,
        selected_count: 0,
        omitted_count: 0,
        rules: view.rules.clone(),
        rows,
        skipped: view.skipped.clone(),
        truncated: view.truncated,
        history_summaries: view
            .history_summaries
            .as_ref()
            .map(|rows| rows.iter().take(8).cloned().collect()),
    };
    dto.refresh_counts();
    dto
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::findings::FINDING_EVIDENCE_LIMIT;

    fn agg_int(v: i64) -> AggNumber {
        AggNumber::Int(v)
    }

    fn finding(rule: &str, n: usize, ev: usize) -> Finding {
        let mut observed = BTreeMap::new();
        observed.insert("count".to_string(), agg_int(n as i64));
        let mut threshold = BTreeMap::new();
        threshold.insert("min_count".to_string(), agg_int(100));
        Finding {
            finding_id: format!("{rule}-{n:03}"),
            rule_id: rule.to_string(),
            nature: "derived".to_string(),
            entity_key: format!("entity|{n}"),
            metric_name: "system.history.event".to_string(),
            observed,
            threshold,
            evidence_record_ids: (0..ev).map(|i| format!("ev{n}-{i}")).collect(),
            reason_code: "DERIVED_COMPUTATION".to_string(),
            dimensions: None,
            severity: None,
        }
    }

    fn report_with(findings: Vec<Finding>, truncated: bool) -> FindingsReport {
        FindingsReport {
            schema_version: FINDINGS_SCHEMA_VERSION.to_string(),
            case: FindingsCase {
                records_sha256: "sha-history".to_string(),
                record_count: 42,
            },
            window: SummaryWindow {
                from: None,
                to: None,
                axis: None,
            },
            window_kind: None,
            discharge_window: None,
            rules: Vec::new(),
            matched_count: findings.len() as u64,
            emitted_count: findings.len() as u64,
            findings,
            skipped: Vec::new(),
            truncated,
        }
    }

    fn view_of(findings: Vec<Finding>) -> HistoryFindingsView {
        build_view(&report_with(findings, false), "src-1", 35)
    }

    #[test]
    fn history_findings_view_builds_face_and_fields() {
        let v = view_of(vec![finding("B-DOZE-INTRUSION", 1, 2)]);
        assert_eq!(v.face, "findings/v1");
        assert_eq!(v.source_mode, "read-time");
        assert_eq!(v.source_id, "src-1");
        assert_eq!(v.report_version, 35);
        assert_eq!(v.case.record_count, 42);
        assert_eq!(v.case.records_sha256, "sha-history");
        assert!(v.window.from.is_none() && v.window.axis.is_none());
        assert_eq!(v.findings.len(), 1);
        assert!(!v.truncated);
    }

    #[test]
    fn history_findings_view_keeps_version_zero_when_header_missing() {
        let v = build_view(&report_with(Vec::new(), false), "src-1", 0);
        assert_eq!(v.report_version, 0);
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(
            json["report_version"], 0,
            "0 值必须是数值，不是 null/字符串"
        );
        assert!(json["report_version"].is_i64());
    }

    #[test]
    fn history_findings_view_keeps_canonical_order_and_values() {
        let v = view_of(vec![
            finding("B-KWL-SESSION", 1, 2),
            finding("B-SCREEN-OFF-DRAIN", 2, 9),
        ]);
        let ids: Vec<&str> = v.findings.iter().map(|f| f.finding_id.as_str()).collect();
        assert_eq!(ids, vec!["B-KWL-SESSION-001", "B-SCREEN-OFF-DRAIN-002"]);
        assert_eq!(
            v.findings[0].observed.get("count"),
            Some(&AggNumber::Int(1)),
            "observed 保留 DTO 数值"
        );
        assert_eq!(v.findings[1].evidence_record_ids.len(), 9);
    }

    #[test]
    fn history_findings_view_select_ai_is_canonical_prefix() {
        let findings: Vec<Finding> = (1..=12).map(|n| finding("B-WAKEUP-STORM", n, 1)).collect();
        let v = view_of(findings);
        let dto = select_ai(&v);
        assert_eq!(dto.rows.len(), HISTORY_FINDINGS_AI_LIMIT);
        assert_eq!(dto.findings_total, 12);
        assert_eq!(dto.selected_count, 8);
        assert_eq!(dto.omitted_count, 4);
        let ids: Vec<String> = dto.rows.iter().map(|r| r.finding_id.clone()).collect();
        assert_eq!(
            ids,
            (1..=8)
                .map(|n| format!("B-WAKEUP-STORM-{n:03}"))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn history_findings_view_ai_row_keys_are_exact() {
        let v = view_of(vec![finding("B-DOZE-INTRUSION", 1, 2)]);
        let dto = select_ai(&v);
        let json = serde_json::to_value(&dto).unwrap();
        let row = &json["rows"][0];
        let mut keys: Vec<&str> = row
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "entity_key",
                "evidence_record_ids",
                "finding_id",
                "metric_name",
                "observed",
                "rule_id",
                "threshold",
            ],
            "AI row 键恰为登记矩阵 7 键（不输出 nature/reason_code 等）"
        );
        let text = serde_json::to_string(&dto).unwrap();
        assert!(
            text.contains(
                r#"{"finding_id":"B-DOZE-INTRUSION-001","rule_id":"B-DOZE-INTRUSION","entity_key":"entity|1","metric_name":"system.history.event""#
            ),
            "row 序列化保持声明序：{text}"
        );
        assert!(!text.contains("\"nature\""), "AI row 不得输出 nature");
        assert!(
            !text.contains("\"reason_code\""),
            "AI row 不得输出 reason_code"
        );
    }

    #[test]
    fn history_findings_view_select_ai_takes_first_three_evidence() {
        let v = view_of(vec![finding("B-DOZE-INTRUSION", 1, FINDING_EVIDENCE_LIMIT)]);
        let dto = select_ai(&v);
        assert_eq!(dto.rows.len(), 1);
        assert_eq!(dto.rows[0].evidence_record_ids.len(), 3);
        assert_eq!(
            dto.rows[0].evidence_record_ids,
            vec![
                "ev1-0".to_string(),
                "ev1-1".to_string(),
                "ev1-2".to_string()
            ]
        );
        assert_eq!(
            v.findings[0].evidence_record_ids.len(),
            FINDING_EVIDENCE_LIMIT,
            "HTML 侧证据不截断"
        );
    }

    #[test]
    fn history_findings_view_refresh_counts_after_trim() {
        let findings: Vec<Finding> = (1..=12).map(|n| finding("B-WAKEUP-STORM", n, 1)).collect();
        let mut dto = select_ai(&view_of(findings));
        dto.rows.truncate(4);
        dto.refresh_counts();
        assert_eq!(dto.selected_count, 4);
        assert_eq!(dto.omitted_count, 8);
        assert_eq!(dto.findings_total, 12, "裁剪不改 total/摘要");
        dto.rows.clear();
        dto.refresh_counts();
        assert_eq!(dto.selected_count, 0);
        assert_eq!(dto.omitted_count, 12);
    }

    #[test]
    fn history_findings_view_zero_value_and_two_kinds_of_truncated() {
        let empty = build_view(&report_with(Vec::new(), false), "src-1", 0);
        let json = serde_json::to_value(&empty).unwrap();
        let mut keys: Vec<String> = json.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "case",
                "emitted_count",
                "face",
                "findings",
                "matched_count",
                "report_version",
                "rules",
                "skipped",
                "source_id",
                "source_mode",
                "truncated",
                "window",
            ],
            "字段集合稳定（无新增无来源字段）"
        );
        // 序列化按声明序（face/source_mode/source_id/report_version/...）。
        let text = serde_json::to_string(&empty).unwrap();
        let order = [
            "\"face\"",
            "\"source_mode\"",
            "\"source_id\"",
            "\"report_version\"",
            "\"case\"",
            "\"window\"",
            "\"rules\"",
            "\"findings\"",
            "\"skipped\"",
            "\"truncated\"",
        ];
        let mut at = 0usize;
        for key in order {
            let found = text[at..].find(key).unwrap_or_else(|| {
                panic!("序列化缺字段 {key}");
            });
            at += found + key.len();
        }
        assert_eq!(json["findings"].as_array().unwrap().len(), 0);
        assert_eq!(state_findings(0), B2_STATE_FINDINGS.replace("{n}", "0"));

        let dto = select_ai(&empty);
        assert_eq!(dto.findings_total, 0);
        assert_eq!(dto.selected_count, 0);
        assert_eq!(dto.omitted_count, 0);
        assert!(!dto.truncated);

        let capped = build_view(
            &report_with(vec![finding("B-WAKEUP-STORM", 1, 1)], true),
            "s",
            35,
        );
        let capped_dto = select_ai(&capped);
        assert!(
            capped_dto.truncated,
            "对象内 truncated 表示 B2 派生 64 上限"
        );
        assert_eq!(
            capped_dto.findings_total, 1,
            "派生截断与 AI 预算裁剪互不混用"
        );
    }

    #[test]
    fn history_findings_view_identity_requires_unique_matching_source() {
        use bh_domain::ids::Id32;
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::quality::Quality;
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{Clock, SegmentId};

        let scope = AggregationScope::since_charged();
        let mk = |metric: &str, src: u8, n: u8| {
            let scope = scope.clone();
            let key = CanonicalOrderKey {
                clock: Clock::WallClock,
                segment_id: SegmentId(1),
                optional_time: None,
                entity_key: bh_domain::entity::EntityKey(String::new()),
                record_kind: bh_domain::ids::RecordKind::Aggregate,
                metric_name: metric.to_string(),
                scope_key: scope.scope_key(),
                source_id: Id32([src; 32]),
                record_id: Id32([n; 32]),
            };
            StandardRecord {
                id: key.record_id,
                order_key: key,
                scope,
                time: None,
                values: BTreeMap::new(),
                quality: Quality::measured(),
                warnings: Vec::new(),
            }
        };
        let src = Id32([7u8; 32]).to_hex();

        // 无 checkin.meta → 拒绝（ids.len()!=1 同一谓词）。
        let err = validate_identity(&[mk("app.history.event", 7, 1)], &src).unwrap_err();
        assert!(matches!(err, OutputError::InputCorrupt(_)));
        assert!(is_history_findings_identity_error(&err));

        // 唯一且匹配 → 通过。
        assert!(validate_identity(&[mk("checkin.meta", 7, 1)], &src).is_ok());

        // 多 source_id → 拒绝。
        let err = validate_identity(&[mk("checkin.meta", 7, 1), mk("checkin.meta", 9, 2)], &src)
            .unwrap_err();
        assert!(is_history_findings_identity_error(&err));

        // 唯一但不匹配 → 拒绝。
        assert!(validate_identity(&[mk("checkin.meta", 9, 1)], &src).is_err());
        // 空记录 → 拒绝。
        assert!(validate_identity(&[], &src).is_err());
        // 非视图面错误不受固定出口影响。
        assert!(!is_history_findings_identity_error(&OutputError::InputIo(
            "x".to_string()
        )));
    }

    #[test]
    fn history_findings_view_state_constants_are_fixed() {
        assert!(B2_STATE_FINDINGS.contains("六规则：CHG/DSG/DOZE/KWL/SCREEN/WAKE"));
        assert_eq!(
            B2_STATE_NO_SIGNAL,
            "无 B2 异常信号（规则评估完成；见跳过规则）"
        );
        assert!(B2_STATE_PARTIAL.starts_with("部分证据："));
        assert!(B2_NOTE_READ_TIME.contains("read-time"));
        assert!(B2_NOTE_READ_TIME.contains("不能用 evidence --case"));
        assert_eq!(
            B2_STATE_ERROR,
            "未生成 B2 呈现：输入或身份校验失败（无部分输出）"
        );
    }
}
