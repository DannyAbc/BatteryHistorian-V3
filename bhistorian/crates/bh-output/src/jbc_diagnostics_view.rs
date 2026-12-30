//! P84：jbc-diagnostics read-time 呈现（HTML／ai-context）的只读 DTO 与选择规则。
//!
//! 仅复用既有 `JbcDiagnostics`（jbc-diagnostics/v1）做 canonical 前缀选择与计数刷新；
//! 不包含 scrub、配对、状态机、ppm 或码表等诊断算法。

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::jbc_diagnostics::{
    JbcCalibration, JbcDiagnostics, JbcEvidenceGrade, JbcMetric, JbcStopIndex, JbcTable,
    JbcUniverse,
};
use crate::job_pairs::JobPairsSummary;

/// 呈现来源模式（固定 read-time，不持久化）。
pub const JBC_DIAGNOSTICS_SOURCE_MODE: &str = "read-time";

/// HTML 面板 canonical 展示上限（超出仅展示截断，不改派生数组）。
pub const JBC_DIAGNOSTICS_HTML_LIMIT: usize = 16;

/// AI 可选对象 canonical 前缀初始上限（预算可 8→4→0）。
pub const JBC_DIAGNOSTICS_AI_LIMIT: usize = 8;

/// HTML 固定注记（口径与 PLAN-P84 D2 一致）。
pub const JBC_DIAGNOSTICS_NOTE: &str = "JBC Diagnostics 为 read-time 派生：本次 export/ai-context 由显式输入重新计算，复用 jbc-diagnostics/v1，不写入 case、不持久化；未解析码表不补名，calibration=uncalibrated，不产出阈值或真机结论。";

/// AI-context 加性可选 jbc_diagnostics（canonical 前缀行＋total/selected/omitted 计数）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextJbcDiagnostics {
    /// 契约面（jbc-diagnostics/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// pair 记录数与 completion 观测计数（全量摘要，预算裁剪保留）。
    pub universe: JbcUniverse,
    /// 码表装配状态（全量摘要，预算裁剪保留）。
    pub table: JbcTable,
    /// 恰 5 键指标（全量摘要，预算裁剪保留）。
    pub metrics: BTreeMap<String, JbcMetric>,
    /// 派生 stop_reason_share 总行数（预算裁剪不改）。
    pub stop_reason_total: u64,
    /// 实际选择行数。
    pub selected_count: u64,
    /// 被省略行数（stop_reason_total-selected_count）。
    pub omitted_count: u64,
    /// canonical 前缀选择行（≤8，预算可 8→4→0）。
    pub rows: Vec<JbcStopIndex>,
    /// 证据等级三分量（全量摘要，预算裁剪保留）。
    pub evidence_grade: JbcEvidenceGrade,
    /// 校准状态（全量摘要，预算裁剪保留）。
    pub calibration: JbcCalibration,
    /// 配对摘要六值（全量摘要，预算裁剪保留；与诊断同源克隆）。
    pub pair_summary: JobPairsSummary,
}

impl AiContextJbcDiagnostics {
    /// 预算裁剪后刷新 selected/omitted 计数（保留总体摘要）。
    pub fn refresh_counts(&mut self) {
        self.selected_count = self.rows.len() as u64;
        self.omitted_count = self.stop_reason_total.saturating_sub(self.selected_count);
    }
}

/// canonical 前缀选择（不做数值重排、不二次计算）。返回有界 AI DTO。
pub fn select_ai(diag: &JbcDiagnostics) -> AiContextJbcDiagnostics {
    let rows: Vec<JbcStopIndex> = diag
        .stop_reason_share
        .iter()
        .take(JBC_DIAGNOSTICS_AI_LIMIT)
        .cloned()
        .collect();
    let mut dto = AiContextJbcDiagnostics {
        face: diag.face.clone(),
        source_mode: JBC_DIAGNOSTICS_SOURCE_MODE.to_string(),
        source_id: diag.source_id.clone(),
        report_version: diag.report_version,
        universe: diag.universe.clone(),
        table: diag.table.clone(),
        metrics: diag.metrics.clone(),
        stop_reason_total: diag.stop_reason_share.len() as u64,
        selected_count: 0,
        omitted_count: 0,
        rows,
        evidence_grade: diag.evidence_grade.clone(),
        calibration: diag.calibration.clone(),
        pair_summary: diag.pair_summary.clone(),
    };
    dto.refresh_counts();
    dto
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jbc_diagnostics::{
        JbcCalibration, JbcEvidenceGrade, JbcMetric, JbcStopIndex, JbcTable, JbcUniverse,
    };

    fn metric(num: Option<u64>, den: Option<u64>, reason: Option<&str>) -> JbcMetric {
        JbcMetric {
            num,
            den,
            ppm: None,
            zero_denominator_reason: reason.map(str::to_string),
            metric_kind: "ratio".to_string(),
            not_applicable_reason: None,
        }
    }

    fn sample_diag(rows: Vec<JbcStopIndex>) -> JbcDiagnostics {
        let mut metrics = BTreeMap::new();
        metrics.insert("pair_coverage".to_string(), metric(Some(1), Some(1), None));
        metrics.insert(
            "completion_validity".to_string(),
            metric(Some(1), Some(1), None),
        );
        metrics.insert(
            "completion_drop_ratio".to_string(),
            metric(Some(0), Some(1), None),
        );
        metrics.insert(
            "stop_reason_share".to_string(),
            metric(None, Some(1), Some("no_stop_events")),
        );
        metrics.insert(
            "success_finish_share".to_string(),
            metric(Some(0), Some(1), Some("table_unresolved")),
        );
        JbcDiagnostics {
            face: "jbc-diagnostics/v1".to_string(),
            source_id: "src-841".to_string(),
            report_version: Some(35),
            universe: JbcUniverse {
                pair_records: 1,
                completion_valid_records: 1,
                observed: 1,
                source: 1,
                dropped: 0,
                merged: 0,
            },
            table: JbcTable {
                state: "resolved".to_string(),
                table_id: Some("T12".to_string()),
                k: Some(1),
                reason: None,
                index_set: Some(vec![0]),
            },
            metrics,
            stop_reason_share: rows,
            evidence_grade: JbcEvidenceGrade {
                code_table: "A".to_string(),
                index_mapping: "B".to_string(),
                metrics: "A".to_string(),
            },
            calibration: JbcCalibration {
                state: "uncalibrated".to_string(),
            },
            pair_summary: JobPairsSummary {
                paired: 1,
                ..JobPairsSummary::default()
            },
        }
    }

    fn row(index: u64, code: Option<&str>, name_state: &str) -> JbcStopIndex {
        JbcStopIndex {
            index,
            count: index + 1,
            ppm: Some(index * 10),
            code: code.map(str::to_string),
            name_state: name_state.to_string(),
        }
    }

    fn meta_record(metric_name: &str, source_byte: u8) -> bh_record::StandardRecord {
        use bh_domain::ids::Id32;
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::quality::Quality;
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{Clock, SegmentId};
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: None,
            entity_key: bh_domain::entity::EntityKey(String::new()),
            record_kind: bh_domain::ids::RecordKind::Aggregate,
            metric_name: metric_name.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([source_byte; 32]),
            record_id: Id32([source_byte; 32]),
        };
        bh_record::StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values: BTreeMap::new(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    fn src_id(sources: &[u8]) -> String {
        sources
            .iter()
            .map(|b| format!("{b:02x}").repeat(32))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// V04：A12 形状 11 行 → 前缀 8/omitted 3，精确键集与同源字段。
    #[test]
    fn v04_select_ai_exact_fields_and_canonical_prefix() {
        let rows: Vec<JbcStopIndex> = (0..11)
            .map(|i| row(i, Some("CANCELED"), "resolved"))
            .collect();
        let mut diag = sample_diag(rows);
        diag.pair_summary.merged_groups = 7;
        let dto = select_ai(&diag);
        assert_eq!(dto.face, "jbc-diagnostics/v1");
        assert_eq!(dto.source_mode, "read-time");
        assert_eq!(dto.source_id, "src-841");
        assert_eq!(dto.report_version, Some(35));
        assert_eq!(dto.stop_reason_total, 11);
        assert_eq!(dto.selected_count, 8);
        assert_eq!(dto.omitted_count, 3);
        assert_eq!(dto.rows, diag.stop_reason_share[..8].to_vec());
        assert_eq!(dto.universe, diag.universe);
        assert_eq!(dto.table, diag.table);
        assert_eq!(dto.metrics, diag.metrics);
        assert_eq!(dto.evidence_grade, diag.evidence_grade);
        assert_eq!(dto.calibration, diag.calibration);
        assert_eq!(dto.pair_summary, diag.pair_summary);
        assert_eq!(dto.pair_summary.merged_groups, 7);
        let v = serde_json::to_value(&dto).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "calibration",
                "evidence_grade",
                "face",
                "metrics",
                "omitted_count",
                "pair_summary",
                "report_version",
                "rows",
                "selected_count",
                "source_id",
                "source_mode",
                "stop_reason_total",
                "table",
                "universe",
            ]
        );
        assert_eq!(keys.len(), 14);
    }

    /// V10：预算裁剪 refresh_counts 保持自洽（8→4→0）。
    #[test]
    fn v10_refresh_counts_after_trims() {
        let rows: Vec<JbcStopIndex> = (0..11)
            .map(|i| row(i, Some("CANCELED"), "resolved"))
            .collect();
        let diag = sample_diag(rows);
        let mut dto = select_ai(&diag);
        dto.rows.truncate(4);
        dto.refresh_counts();
        assert_eq!(
            (dto.stop_reason_total, dto.selected_count, dto.omitted_count),
            (11, 4, 7)
        );
        dto.rows.clear();
        dto.refresh_counts();
        assert_eq!(
            (dto.stop_reason_total, dto.selected_count, dto.omitted_count),
            (11, 0, 11)
        );
        assert_eq!(dto.universe, diag.universe);
        assert_eq!(dto.metrics.len(), 5);
        assert_eq!(dto.pair_summary, diag.pair_summary);
    }

    /// V08：scheduled-only 空行与 null 指标不补 0。
    #[test]
    fn v08_empty_rows_and_null_metrics_preserved() {
        let mut diag = sample_diag(Vec::new());
        diag.table = JbcTable {
            state: "unresolved".to_string(),
            table_id: None,
            k: None,
            reason: Some("no_completion_evidence".to_string()),
            index_set: None,
        };
        diag.metrics.insert(
            "completion_drop_ratio".to_string(),
            metric(Some(0), Some(0), Some("no_completion_groups")),
        );
        diag.metrics.insert(
            "stop_reason_share".to_string(),
            metric(None, Some(0), Some("no_stop_events")),
        );
        let dto = select_ai(&diag);
        assert!(dto.rows.is_empty());
        assert_eq!(
            (dto.stop_reason_total, dto.selected_count, dto.omitted_count),
            (0, 0, 0)
        );
        let v = serde_json::to_value(&dto).unwrap();
        assert_eq!(v["report_version"], 35);
        assert!(v["table"]["table_id"].is_null());
        assert!(v["table"]["k"].is_null());
        assert!(v["table"]["index_set"].is_null());
        assert!(v["metrics"]["stop_reason_share"]["num"].is_null());
        assert!(v["metrics"]["stop_reason_share"]["ppm"].is_null());
        assert_eq!(v["metrics"]["stop_reason_share"]["den"], 0);
        assert_eq!(
            v["metrics"]["completion_drop_ratio"]["zero_denominator_reason"],
            "no_completion_groups"
        );
    }

    /// V09：构造未解析 16 行 DTO（code=null/name_state=unresolved）验证 select_ai 前缀 16/8/8。
    #[test]
    fn v09_unresolved_16_rows_select_eight_of_sixteen() {
        let rows: Vec<JbcStopIndex> = (0..16).map(|i| row(i, None, "unresolved")).collect();
        let mut diag = sample_diag(rows);
        diag.table = JbcTable {
            state: "unresolved".to_string(),
            table_id: None,
            k: Some(16),
            reason: Some("no_table_for_k".to_string()),
            index_set: Some((0..16).collect()),
        };
        diag.evidence_grade.code_table = "unregistered".to_string();
        let dto = select_ai(&diag);
        assert_eq!(
            (dto.stop_reason_total, dto.selected_count, dto.omitted_count),
            (16, 8, 8)
        );
        assert_eq!(dto.rows.len(), 8);
        assert!(dto
            .rows
            .iter()
            .all(|r| r.code.is_none() && r.name_state == "unresolved"));
        assert_eq!(
            dto.rows.iter().map(|r| r.index).collect::<Vec<_>>(),
            (0..8).collect::<Vec<_>>()
        );
        assert_eq!(dto.evidence_grade.code_table, "unregistered");
    }

    /// V05：身份谓词复用 job_pairs::validate_identity（唯一 checkin.meta source_id）。
    #[test]
    fn v05_identity_validation_reuses_job_pairs_predicate() {
        let ok_recs = vec![meta_record("checkin.meta", 1)];
        assert!(crate::job_pairs::validate_identity(&ok_recs, &src_id(&[1])).is_ok());
        assert!(crate::job_pairs::validate_identity(&ok_recs, &src_id(&[2])).is_err());
        let no_meta = vec![meta_record("checkin.other", 1)];
        assert!(crate::job_pairs::validate_identity(&no_meta, &src_id(&[1])).is_err());
        let multi = vec![
            meta_record("checkin.meta", 1),
            meta_record("checkin.meta", 2),
        ];
        assert!(crate::job_pairs::validate_identity(&multi, &src_id(&[1])).is_err());
    }

    /// 序列化字段/计数边界：13 键精确有序、None 省略在父级、8/4/0 边界自洽。
    #[test]
    fn serialization_fields_and_count_boundary() {
        let diag = sample_diag((0..8).map(|i| row(i, None, "unresolved")).collect());
        let dto = select_ai(&diag);
        assert_eq!(
            (dto.stop_reason_total, dto.selected_count, dto.omitted_count),
            (8, 8, 0)
        );
        let text = serde_json::to_string(&dto).unwrap();
        for key in [
            "\"face\":\"jbc-diagnostics/v1\"",
            "\"source_mode\":\"read-time\"",
            "\"stop_reason_total\":8",
            "\"selected_count\":8",
            "\"omitted_count\":0",
            "\"pair_summary\":",
        ] {
            assert!(text.contains(key), "序列化缺 {key}");
        }
        assert!(!text.contains("record_id"));
        assert!(!text.contains("job_path"));
        let empty = sample_diag(Vec::new());
        let zero = select_ai(&empty);
        assert_eq!(
            (
                zero.stop_reason_total,
                zero.selected_count,
                zero.omitted_count
            ),
            (0, 0, 0)
        );
        let four = sample_diag((0..5).map(|i| row(i, None, "unresolved")).collect());
        let mut mid = select_ai(&four);
        assert_eq!(
            (mid.stop_reason_total, mid.selected_count, mid.omitted_count),
            (5, 5, 0)
        );
        mid.rows.truncate(4);
        mid.refresh_counts();
        assert_eq!(
            (mid.stop_reason_total, mid.selected_count, mid.omitted_count),
            (5, 4, 1)
        );
        assert_eq!(mid.pair_summary, diag.pair_summary);
        mid.rows.clear();
        mid.refresh_counts();
        assert_eq!(
            (mid.stop_reason_total, mid.selected_count, mid.omitted_count),
            (5, 0, 5)
        );
        assert_eq!(mid.pair_summary, diag.pair_summary);
    }
}
