//! P86：awl read-time 呈现（HTML／ai-context）的只读视图、AI DTO 与选择规则。
//!
//! 仅呈现既有 records/v1 投影记录 `app.aggregated_wakelock`（since reset、per-uid
//! Int 聚合，P67 已冻结）；不包含 raw parse、投影或 UID 聚合算法，不新增语义/诊断/
//! 阈值/证据等级/真机结论。

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::OutputError;

/// 契约面（复用 records/v1）。
pub const AWL_FACE: &str = "records/v1";

/// 呈现来源模式（固定 read-time，不持久化）。
pub const AWL_SOURCE_MODE: &str = "read-time";

/// awl 投影 metric 名。
pub const AWL_METRIC: &str = "app.aggregated_wakelock";

/// awl HTML 面板 canonical 展示上限（呈现截断，不改派生数组）。
pub const AWL_HTML_LIMIT: usize = 200;

/// awl AI 可选对象 canonical 前缀初始上限（预算可 8→4→0）。
pub const AWL_AI_LIMIT: usize = 8;

/// AWL HTML 固定注记。
pub const AWL_NOTE: &str = "AWL Aggregated Wakelock 为 read-time 呈现：本次 export/ai-context 由显式输入重新抽取 records/v1（app.aggregated_wakelock），不写入 case、不持久化；since reset 聚合而非逐 wakelock；UID 聚合按登记口径；AOSP 版本证据按登记口径（12/13/14 tag 确证，15/16 常量连续性推定），不得升格；无诊断/真机结论。";

/// awl 单行（每条 canonical 投影记录一行；缺失数值为 null，不补 0）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AwlRow {
    /// 投影记录 record_id（hex）。
    pub record_id: String,
    /// 投影记录 entity_key（package|display_name|uid，原样保留）。
    pub entity_key: String,
    /// total_time_msec 值（缺失 null）。
    pub total_time_msec: Option<i64>,
    /// bg_time_msec 值（缺失 null）。
    pub bg_time_msec: Option<i64>,
    /// records/v1 Quality 证据强度（high/medium/low/unknown）。
    pub evidence: bh_record::json::EvidenceStrengthDto,
}

/// awl 只读视图（loader 元数据＋canonical 行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AggregatedWakelockView {
    /// 契约面（records/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// 呈现 metric（app.aggregated_wakelock）。
    pub metric: String,
    /// app.aggregated_wakelock 投影记录数。
    pub record_total: u64,
    /// canonical 原序行。
    pub rows: Vec<AwlRow>,
}

/// AI-context 加性可选 awl（恰 9 键：canonical 前缀行＋total/selected/omitted 计数）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextAggregatedWakelock {
    /// 契约面（records/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// 呈现 metric（app.aggregated_wakelock）。
    pub metric: String,
    /// 投影记录数（预算裁剪不改）。
    pub record_total: u64,
    /// 实际选择行数。
    pub selected_count: u64,
    /// 被省略行数（record_total-selected_count）。
    pub omitted_count: u64,
    /// canonical 前缀选择行（≤8，预算可 8→4→0）。
    pub rows: Vec<AwlRow>,
}

impl AiContextAggregatedWakelock {
    /// 预算裁剪后刷新 selected/omitted 计数（保留 total）。
    pub fn refresh_counts(&mut self) {
        self.selected_count = self.rows.len() as u64;
        self.omitted_count = self.record_total.saturating_sub(self.selected_count);
    }
}

fn int_value(key: &str, v: &bh_record::RecordValue) -> Result<i64, OutputError> {
    match v {
        bh_record::RecordValue::Int(n) => Ok(*n),
        _ => Err(OutputError::InputCorrupt(format!(
            "awl read-time 非 Int 值 key={key:?}"
        ))),
    }
}

/// 从单条 app.aggregated_wakelock 投影记录读取 canonical 行（不求和、不反解包名）。
pub fn flatten_awl_record(rec: &bh_record::StandardRecord) -> Result<AwlRow, OutputError> {
    if rec.order_key.metric_name != AWL_METRIC {
        return Err(OutputError::InputCorrupt(format!(
            "awl read-time 记录 metric 不符：期望 {AWL_METRIC}，收到 {}",
            rec.order_key.metric_name
        )));
    }
    let mut total_time_msec: Option<i64> = None;
    let mut bg_time_msec: Option<i64> = None;
    for (k, v) in &rec.values {
        match k.as_str() {
            "total_time_msec" => total_time_msec = Some(int_value(k, v)?),
            "bg_time_msec" => bg_time_msec = Some(int_value(k, v)?),
            other => {
                return Err(OutputError::InputCorrupt(format!(
                    "awl read-time 记录含未知字段 {other:?}"
                )))
            }
        }
    }
    Ok(AwlRow {
        record_id: rec.id.to_hex(),
        entity_key: rec.order_key.entity_key.0.clone(),
        total_time_msec,
        bg_time_msec,
        evidence: bh_record::json::EvidenceStrengthDto::from(rec.quality.evidence()),
    })
}

/// 由 records/v1 记录构建 awl 只读视图（envelope canonical 原序选择）。
pub fn build_awl_view(
    records: &[bh_record::StandardRecord],
    source_id: &str,
    report_version: Option<i64>,
) -> Result<AggregatedWakelockView, OutputError> {
    let mut rows = Vec::new();
    let mut record_total = 0u64;
    for rec in records {
        if rec.order_key.metric_name != AWL_METRIC {
            continue;
        }
        record_total += 1;
        rows.push(flatten_awl_record(rec)?);
    }
    Ok(AggregatedWakelockView {
        face: AWL_FACE.to_string(),
        source_mode: AWL_SOURCE_MODE.to_string(),
        source_id: source_id.to_string(),
        report_version,
        metric: AWL_METRIC.to_string(),
        record_total,
        rows,
    })
}

/// awl canonical 前缀选择（≤8，不做数值重排）。返回有界 AI DTO。
pub fn select_awl_ai(view: &AggregatedWakelockView) -> AiContextAggregatedWakelock {
    let rows: Vec<AwlRow> = view.rows.iter().take(AWL_AI_LIMIT).cloned().collect();
    let mut dto = AiContextAggregatedWakelock {
        face: view.face.clone(),
        source_mode: AWL_SOURCE_MODE.to_string(),
        source_id: view.source_id.clone(),
        report_version: view.report_version,
        metric: view.metric.clone(),
        record_total: view.record_total,
        selected_count: 0,
        omitted_count: 0,
        rows,
    };
    dto.refresh_counts();
    dto
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::quality::Quality;
    use bh_domain::scope::AggregationScope;
    use bh_domain::time::{Clock, SegmentId};
    use bh_record::RecordValue;

    fn record(
        metric_name: &str,
        entity_key: &str,
        id_byte: u8,
        values: &[(&str, RecordValue)],
    ) -> bh_record::StandardRecord {
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: None,
            entity_key: bh_domain::entity::EntityKey(entity_key.to_string()),
            record_kind: RecordKind::Aggregate,
            metric_name: metric_name.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([id_byte; 32]),
            record_id: Id32([id_byte; 32]),
        };
        let mut map = BTreeMap::new();
        for (k, v) in values {
            map.insert(k.to_string(), v.clone());
        }
        bh_record::StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values: map,
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    fn awl_rec(
        entity: &str,
        id_byte: u8,
        values: &[(&str, RecordValue)],
    ) -> bh_record::StandardRecord {
        record(AWL_METRIC, entity, id_byte, values)
    }

    fn hex_id(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn sample_records() -> Vec<bh_record::StandardRecord> {
        vec![
            awl_rec(
                "package|com.example.a|10001",
                1,
                &[
                    ("total_time_msec", RecordValue::Int(1250)),
                    ("bg_time_msec", RecordValue::Int(625)),
                ],
            ),
            awl_rec(
                "package|com.example.other|10002",
                2,
                &[
                    ("total_time_msec", RecordValue::Int(60)),
                    ("bg_time_msec", RecordValue::Int(0)),
                ],
            ),
            awl_rec(
                "package|com.example.short|10003",
                3,
                &[("total_time_msec", RecordValue::Int(75))],
            ),
        ]
    }

    /// V03：只选择目标 metric，canonical 原序，行五键同源，evidence=high。
    #[test]
    fn v03_view_selects_metric_canonical_and_evidence() {
        let mut recs = sample_records();
        recs.insert(
            0,
            record("checkin.meta", "", 9, &[("x", RecordValue::Int(1))]),
        );
        let view = build_awl_view(&recs, "src-awl", Some(35)).unwrap();
        assert_eq!(view.face, "records/v1");
        assert_eq!(view.source_mode, "read-time");
        assert_eq!(view.metric, AWL_METRIC);
        assert_eq!(view.record_total, 3);
        assert_eq!(
            view.rows,
            vec![
                AwlRow {
                    record_id: hex_id(1),
                    entity_key: "package|com.example.a|10001".to_string(),
                    total_time_msec: Some(1250),
                    bg_time_msec: Some(625),
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                },
                AwlRow {
                    record_id: hex_id(2),
                    entity_key: "package|com.example.other|10002".to_string(),
                    total_time_msec: Some(60),
                    bg_time_msec: Some(0),
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                },
                AwlRow {
                    record_id: hex_id(3),
                    entity_key: "package|com.example.short|10003".to_string(),
                    total_time_msec: Some(75),
                    bg_time_msec: None,
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                },
            ]
        );
    }

    /// V04：awl AI 恰 9 键、行恰 5 键，prefix 8/omitted N，类型与 null。
    #[test]
    fn v04_awl_ai_exact_9_and_5_keys() {
        let mut recs = sample_records();
        for i in 0..8u8 {
            recs.push(awl_rec(
                &format!("package|com.example.x{i}|2000{i}"),
                10 + i,
                &[
                    ("total_time_msec", RecordValue::Int(i as i64)),
                    ("bg_time_msec", RecordValue::Int(i as i64)),
                ],
            ));
        }
        let view = build_awl_view(&recs, "src-awl", Some(36)).unwrap();
        let dto = select_awl_ai(&view);
        assert_eq!(
            (dto.record_total, dto.selected_count, dto.omitted_count),
            (11, 8, 3)
        );
        let v = serde_json::to_value(&dto).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "face",
                "metric",
                "omitted_count",
                "record_total",
                "report_version",
                "rows",
                "selected_count",
                "source_id",
                "source_mode",
            ]
        );
        let row = &v["rows"][2];
        let mut rkeys: Vec<&str> = row
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        rkeys.sort_unstable();
        assert_eq!(
            rkeys,
            vec![
                "bg_time_msec",
                "entity_key",
                "evidence",
                "record_id",
                "total_time_msec",
            ]
        );
        assert!(row["bg_time_msec"].is_null());
        assert_eq!(row["total_time_msec"], 75);
        assert_eq!(row["evidence"], "high");
        assert_eq!(v["report_version"], 36);
    }

    /// V05：缺失值为 null，0 值保留，不补 0。
    #[test]
    fn v05_missing_value_null_and_zero_preserved() {
        let recs = sample_records();
        let view = build_awl_view(&recs, "src-awl", Some(35)).unwrap();
        let zero = view
            .rows
            .iter()
            .find(|r| r.entity_key.ends_with("|10002"))
            .unwrap();
        assert_eq!(zero.bg_time_msec, Some(0));
        assert_eq!(zero.total_time_msec, Some(60));
        let short = view
            .rows
            .iter()
            .find(|r| r.entity_key.ends_with("|10003"))
            .unwrap();
        assert_eq!(short.total_time_msec, Some(75));
        assert_eq!(short.bg_time_msec, None);
        let text = serde_json::to_string(&select_awl_ai(&view)).unwrap();
        assert!(text.contains("\"bg_time_msec\":0"));
        assert!(text.contains("\"bg_time_msec\":null"));
    }

    /// V06：投影已聚合；view 直接采用每条记录，不对重复/多行重算求和。
    #[test]
    fn v06_view_does_not_reaggregate_projection_rows() {
        let recs = vec![
            awl_rec(
                "package|com.example.a|10001",
                1,
                &[("total_time_msec", RecordValue::Int(5))],
            ),
            awl_rec(
                "package|com.example.a|10001",
                2,
                &[("total_time_msec", RecordValue::Int(7))],
            ),
        ];
        let view = build_awl_view(&recs, "src-awl", Some(35)).unwrap();
        assert_eq!(view.record_total, 2);
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].total_time_msec, Some(5));
        assert_eq!(view.rows[1].total_time_msec, Some(7));
        assert_eq!(view.rows[0].record_id, hex_id(1));
    }

    /// V07：空投影保留 loader 元数据、计数 0，不报错不补记录。
    #[test]
    fn v07_empty_projection_keeps_metadata_zero_counts() {
        let recs = vec![record("checkin.meta", "", 9, &[("x", RecordValue::Int(1))])];
        let view = build_awl_view(&recs, "src-empty", None).unwrap();
        assert_eq!(view.record_total, 0);
        assert!(view.rows.is_empty());
        assert_eq!(view.metric, AWL_METRIC);
        assert_eq!(view.source_id, "src-empty");
        assert_eq!(view.report_version, None);
        let dto = select_awl_ai(&view);
        assert_eq!(
            (dto.record_total, dto.selected_count, dto.omitted_count),
            (0, 0, 0)
        );
        assert!(dto.rows.is_empty());
    }

    /// V08/V10：错 metric、非 Int 值、未知字段均 InputCorrupt（fail-closed）。
    #[test]
    fn v08_wrong_metric_non_int_unknown_field_input_corrupt() {
        let non_int = awl_rec(
            "package|p|1",
            1,
            &[("total_time_msec", RecordValue::Str("10".to_string()))],
        );
        assert_eq!(
            flatten_awl_record(&non_int).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let unknown = awl_rec(
            "package|p|1",
            2,
            &[("unexpected_field", RecordValue::Int(1))],
        );
        assert_eq!(
            flatten_awl_record(&unknown).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let wrong_metric = record(
            "app.cpu_freq_time",
            "package|p|1",
            3,
            &[("total_time_msec", RecordValue::Int(1))],
        );
        assert_eq!(
            flatten_awl_record(&wrong_metric).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let bad_bg = awl_rec(
            "package|p|1",
            4,
            &[("bg_time_msec", RecordValue::Bool(true))],
        );
        assert_eq!(
            flatten_awl_record(&bad_bg).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
    }

    /// V11/V12：AI 裁剪 8→4→0 自洽刷新计数并保留 total。
    #[test]
    fn v11_ai_trim_8_4_0_refresh_counts() {
        let rows: Vec<AwlRow> = (0..10u64)
            .map(|i| AwlRow {
                record_id: hex_id(1),
                entity_key: format!("package|p|{i}"),
                total_time_msec: Some(i as i64),
                bg_time_msec: None,
                evidence: bh_record::json::EvidenceStrengthDto::High,
            })
            .collect();
        let view = AggregatedWakelockView {
            face: AWL_FACE.to_string(),
            source_mode: AWL_SOURCE_MODE.to_string(),
            source_id: "src".to_string(),
            report_version: Some(35),
            metric: AWL_METRIC.to_string(),
            record_total: 10,
            rows,
        };
        let mut dto = select_awl_ai(&view);
        assert_eq!(
            (dto.record_total, dto.selected_count, dto.omitted_count),
            (10, 8, 2)
        );
        dto.rows.truncate(4);
        dto.refresh_counts();
        assert_eq!(
            (dto.record_total, dto.selected_count, dto.omitted_count),
            (10, 4, 6)
        );
        dto.rows.clear();
        dto.refresh_counts();
        assert_eq!(
            (dto.record_total, dto.selected_count, dto.omitted_count),
            (10, 0, 10)
        );
        assert_eq!(dto.rows.len(), 0);
    }

    /// 精确序列化：null 保留不补 0，字段与行键稳定。
    #[test]
    fn serialization_exact_fields_and_null_preserved() {
        let rec = awl_rec(
            "package|com.example.short|10003",
            3,
            &[("total_time_msec", RecordValue::Int(75))],
        );
        let view = build_awl_view(&[rec], "src-1", Some(35)).unwrap();
        let dto = select_awl_ai(&view);
        let text = serde_json::to_string(&dto).unwrap();
        let expected = format!(
            "{{\"face\":\"records/v1\",\"source_mode\":\"read-time\",\"source_id\":\"src-1\",\"report_version\":35,\"metric\":\"app.aggregated_wakelock\",\"record_total\":1,\"selected_count\":1,\"omitted_count\":0,\"rows\":[{{\"record_id\":\"{}\",\"entity_key\":\"package|com.example.short|10003\",\"total_time_msec\":75,\"bg_time_msec\":null,\"evidence\":\"high\"}}]}}",
            hex_id(3)
        );
        assert_eq!(text, expected);
    }
}
