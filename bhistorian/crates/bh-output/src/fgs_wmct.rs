//! P87：fgs／wmct read-time 呈现（HTML／ai-context）的共享只读视图、AI DTO 与选择规则。
//!
//! 仅呈现既有 records/v1 投影记录 `app.foreground_service`（fgs per-uid Int 聚合，P69）
//! 与 `system.wifi_multicast`（wmct 末行替换，P69）；不包含 raw parse、投影、per-uid
//! 累加或末行替换算法，不新增语义/诊断/阈值/能量派生/真机结论。

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::OutputError;

/// 契约面（复用 records/v1）。
pub const FGS_WMCT_FACE: &str = "records/v1";

/// 呈现来源模式（固定 read-time，不持久化）。
pub const FGS_WMCT_SOURCE_MODE: &str = "read-time";

/// fgs 投影 metric 名。
pub const FGS_METRIC: &str = "app.foreground_service";

/// wmct 投影 metric 名。
pub const WMCT_METRIC: &str = "system.wifi_multicast";

/// fgs HTML 面板 canonical 展示上限（呈现截断，不改派生数组）。
pub const FGS_HTML_LIMIT: usize = 200;

/// wmct HTML 面板 canonical 展示上限（呈现截断，不改派生数组）。
pub const WMCT_HTML_LIMIT: usize = 200;

/// fgs AI 可选对象 canonical 前缀初始上限（预算可 8→4→0）。
pub const FGS_AI_LIMIT: usize = 8;

/// wmct AI 可选对象 canonical 前缀初始上限（预算可 8→4→0）。
pub const WMCT_AI_LIMIT: usize = 8;

/// FGS HTML 固定注记。
pub const FGS_NOTE: &str = "FGS Foreground Service 为 read-time 呈现：本次 export/ai-context 由显式输入重新抽取 records/v1（app.foreground_service），不写入 case、不持久化；per-uid 聚合按登记口径；区别于 st.procState；AOSP 版本证据按登记口径，不升格；无能量/诊断/真机结论。";

/// WMCT HTML 固定注记。
pub const WMCT_NOTE: &str = "WMCT WiFi Multicast 为 read-time 呈现：本次 export/ai-context 由显式输入重新抽取 records/v1（system.wifi_multicast），不写入 case、不持久化；末行替换与 system entity 空串按登记口径；不含逐 uid wmc；AOSP 版本证据按登记口径，不升格；无能量/诊断/真机结论。";

/// fgs／wmct 共享单行（每条 canonical 投影记录一行；缺失数值为 null，不补 0）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FgsWmctRow {
    /// 投影记录 record_id（hex）。
    pub record_id: String,
    /// 投影记录 entity_key（原样保留；wmct 为 system 级空串）。
    pub entity_key: String,
    /// total_time_msec 值（缺失 null）。
    pub total_time_msec: Option<i64>,
    /// count 值（缺失 null）。
    pub count: Option<i64>,
    /// records/v1 Quality 证据强度（high/medium/low/unknown）。
    pub evidence: bh_record::json::EvidenceStrengthDto,
}

/// fgs／wmct 共享只读视图（loader 元数据＋canonical 行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FgsWmctView {
    /// 契约面（records/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// 呈现 metric（app.foreground_service／system.wifi_multicast）。
    pub metric: String,
    /// 目标 metric 投影记录数。
    pub record_total: u64,
    /// canonical 原序行。
    pub rows: Vec<FgsWmctRow>,
}

/// AI-context 加性可选 fgs／wmct（恰 9 键：canonical 前缀行＋total/selected/omitted 计数）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextFgsWmct {
    /// 契约面（records/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// 呈现 metric（app.foreground_service／system.wifi_multicast）。
    pub metric: String,
    /// 投影记录数（预算裁剪不改）。
    pub record_total: u64,
    /// 实际选择行数。
    pub selected_count: u64,
    /// 被省略行数（record_total-selected_count）。
    pub omitted_count: u64,
    /// canonical 前缀选择行（≤8，预算可 8→4→0）。
    pub rows: Vec<FgsWmctRow>,
}

impl AiContextFgsWmct {
    /// 预算裁剪后刷新 selected/omitted 计数（保留 total）。
    pub fn refresh_counts(&mut self) {
        self.selected_count = self.rows.len() as u64;
        self.omitted_count = self.record_total.saturating_sub(self.selected_count);
    }
}

fn int_value(metric: &str, key: &str, v: &bh_record::RecordValue) -> Result<i64, OutputError> {
    match v {
        bh_record::RecordValue::Int(n) => Ok(*n),
        _ => Err(OutputError::InputCorrupt(format!(
            "{metric} read-time 非 Int 值 key={key:?}"
        ))),
    }
}

/// 从单条投影记录读取 canonical 行（不求和、不替换、不反解 UID/包名）。
fn flatten_time_count_record(
    metric: &str,
    rec: &bh_record::StandardRecord,
) -> Result<FgsWmctRow, OutputError> {
    if rec.order_key.metric_name != metric {
        return Err(OutputError::InputCorrupt(format!(
            "{metric} read-time 记录 metric 不符：期望 {metric}，收到 {}",
            rec.order_key.metric_name
        )));
    }
    let mut total_time_msec: Option<i64> = None;
    let mut count: Option<i64> = None;
    for (k, v) in &rec.values {
        match k.as_str() {
            "total_time_msec" => total_time_msec = Some(int_value(metric, k, v)?),
            "count" => count = Some(int_value(metric, k, v)?),
            other => {
                return Err(OutputError::InputCorrupt(format!(
                    "{metric} read-time 记录含未知字段 {other:?}"
                )))
            }
        }
    }
    Ok(FgsWmctRow {
        record_id: rec.id.to_hex(),
        entity_key: rec.order_key.entity_key.0.clone(),
        total_time_msec,
        count,
        evidence: bh_record::json::EvidenceStrengthDto::from(rec.quality.evidence()),
    })
}

/// 从单条 app.foreground_service 投影记录读取 canonical 行。
pub fn flatten_fgs_record(rec: &bh_record::StandardRecord) -> Result<FgsWmctRow, OutputError> {
    flatten_time_count_record(FGS_METRIC, rec)
}

/// 从单条 system.wifi_multicast 投影记录读取 canonical 行。
pub fn flatten_wmct_record(rec: &bh_record::StandardRecord) -> Result<FgsWmctRow, OutputError> {
    flatten_time_count_record(WMCT_METRIC, rec)
}

fn build_time_count_view(
    records: &[bh_record::StandardRecord],
    source_id: &str,
    report_version: Option<i64>,
    metric: &str,
    flatten: fn(&bh_record::StandardRecord) -> Result<FgsWmctRow, OutputError>,
) -> Result<FgsWmctView, OutputError> {
    let mut rows = Vec::new();
    let mut record_total = 0u64;
    for rec in records {
        if rec.order_key.metric_name != metric {
            continue;
        }
        record_total += 1;
        rows.push(flatten(rec)?);
    }
    Ok(FgsWmctView {
        face: FGS_WMCT_FACE.to_string(),
        source_mode: FGS_WMCT_SOURCE_MODE.to_string(),
        source_id: source_id.to_string(),
        report_version,
        metric: metric.to_string(),
        record_total,
        rows,
    })
}

/// 由 records/v1 记录构建 fgs 只读视图（envelope canonical 原序选择）。
pub fn build_fgs_view(
    records: &[bh_record::StandardRecord],
    source_id: &str,
    report_version: Option<i64>,
) -> Result<FgsWmctView, OutputError> {
    build_time_count_view(
        records,
        source_id,
        report_version,
        FGS_METRIC,
        flatten_fgs_record,
    )
}

/// 由 records/v1 记录构建 wmct 只读视图（envelope canonical 原序选择）。
pub fn build_wmct_view(
    records: &[bh_record::StandardRecord],
    source_id: &str,
    report_version: Option<i64>,
) -> Result<FgsWmctView, OutputError> {
    build_time_count_view(
        records,
        source_id,
        report_version,
        WMCT_METRIC,
        flatten_wmct_record,
    )
}

fn select_ai(view: &FgsWmctView, limit: usize) -> AiContextFgsWmct {
    let rows: Vec<FgsWmctRow> = view.rows.iter().take(limit).cloned().collect();
    let mut dto = AiContextFgsWmct {
        face: view.face.clone(),
        source_mode: FGS_WMCT_SOURCE_MODE.to_string(),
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

/// fgs canonical 前缀选择（≤8，不做数值重排）。返回有界 AI DTO。
pub fn select_fgs_ai(view: &FgsWmctView) -> AiContextFgsWmct {
    select_ai(view, FGS_AI_LIMIT)
}

/// wmct canonical 前缀选择（≤8，不做数值重排）。返回有界 AI DTO。
pub fn select_wmct_ai(view: &FgsWmctView) -> AiContextFgsWmct {
    select_ai(view, WMCT_AI_LIMIT)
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

    fn fgs_rec(
        entity: &str,
        id_byte: u8,
        values: &[(&str, RecordValue)],
    ) -> bh_record::StandardRecord {
        record(FGS_METRIC, entity, id_byte, values)
    }

    fn wmct_rec(id_byte: u8, values: &[(&str, RecordValue)]) -> bh_record::StandardRecord {
        record(WMCT_METRIC, "", id_byte, values)
    }

    fn hex_id(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn sample_fgs_records() -> Vec<bh_record::StandardRecord> {
        vec![
            fgs_rec(
                "package|com.example.a|10001",
                1,
                &[
                    ("total_time_msec", RecordValue::Int(67550212)),
                    ("count", RecordValue::Int(6)),
                ],
            ),
            fgs_rec(
                "package|com.example.b|10002",
                2,
                &[
                    ("total_time_msec", RecordValue::Int(1655029)),
                    ("count", RecordValue::Int(5)),
                ],
            ),
            fgs_rec(
                "package|com.example.short|10003",
                3,
                &[("total_time_msec", RecordValue::Int(75))],
            ),
        ]
    }

    /// V03：只选择目标 metric，canonical 原序，行五键同源，evidence=high。
    #[test]
    fn v03_fgs_view_selects_metric_canonical_and_evidence() {
        let mut recs = sample_fgs_records();
        recs.push(wmct_rec(
            9,
            &[
                ("total_time_msec", RecordValue::Int(76593)),
                ("count", RecordValue::Int(2)),
            ],
        ));
        recs.insert(
            0,
            record("checkin.meta", "", 8, &[("x", RecordValue::Int(1))]),
        );
        let view = build_fgs_view(&recs, "src-fgs", Some(35)).unwrap();
        assert_eq!(view.face, "records/v1");
        assert_eq!(view.source_mode, "read-time");
        assert_eq!(view.metric, FGS_METRIC);
        assert_eq!(view.record_total, 3);
        assert_eq!(
            view.rows,
            vec![
                FgsWmctRow {
                    record_id: hex_id(1),
                    entity_key: "package|com.example.a|10001".to_string(),
                    total_time_msec: Some(67550212),
                    count: Some(6),
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                },
                FgsWmctRow {
                    record_id: hex_id(2),
                    entity_key: "package|com.example.b|10002".to_string(),
                    total_time_msec: Some(1655029),
                    count: Some(5),
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                },
                FgsWmctRow {
                    record_id: hex_id(3),
                    entity_key: "package|com.example.short|10003".to_string(),
                    total_time_msec: Some(75),
                    count: None,
                    evidence: bh_record::json::EvidenceStrengthDto::High,
                },
            ]
        );
    }

    /// V04：fgs AI 恰 9 键、行恰 5 键，prefix 8/omitted N，类型与 null。
    #[test]
    fn v04_fgs_ai_exact_9_and_5_keys() {
        let mut recs = sample_fgs_records();
        for i in 0..8u8 {
            recs.push(fgs_rec(
                &format!("package|com.example.x{i}|2000{i}"),
                10 + i,
                &[
                    ("total_time_msec", RecordValue::Int(i as i64)),
                    ("count", RecordValue::Int(i as i64)),
                ],
            ));
        }
        let view = build_fgs_view(&recs, "src-fgs", Some(36)).unwrap();
        let dto = select_fgs_ai(&view);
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
                "count",
                "entity_key",
                "evidence",
                "record_id",
                "total_time_msec",
            ]
        );
        assert!(row["count"].is_null());
        assert_eq!(row["total_time_msec"], 75);
        assert_eq!(row["evidence"], "high");
        assert_eq!(v["report_version"], 36);
    }

    /// V05：wmct 视图选 system.wifi_multicast，entity 空串原样，AI 恰 9 键/行 5 键。
    #[test]
    fn v05_wmct_view_empty_entity_and_ai_shape() {
        let recs = vec![
            record("checkin.meta", "", 8, &[("x", RecordValue::Int(1))]),
            fgs_rec(
                "package|com.example.a|10001",
                1,
                &[("total_time_msec", RecordValue::Int(1))],
            ),
            wmct_rec(
                7,
                &[
                    ("total_time_msec", RecordValue::Int(76593)),
                    ("count", RecordValue::Int(2)),
                ],
            ),
        ];
        let view = build_wmct_view(&recs, "src-wmct", Some(35)).unwrap();
        assert_eq!(view.face, "records/v1");
        assert_eq!(view.source_mode, "read-time");
        assert_eq!(view.metric, WMCT_METRIC);
        assert_eq!(view.record_total, 1);
        assert_eq!(
            view.rows,
            vec![FgsWmctRow {
                record_id: hex_id(7),
                entity_key: String::new(),
                total_time_msec: Some(76593),
                count: Some(2),
                evidence: bh_record::json::EvidenceStrengthDto::High,
            }]
        );
        let dto = select_wmct_ai(&view);
        assert_eq!(
            (dto.record_total, dto.selected_count, dto.omitted_count),
            (1, 1, 0)
        );
        let v = serde_json::to_value(&dto).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 9);
        let row = &v["rows"][0];
        assert_eq!(row.as_object().unwrap().len(), 5);
        assert_eq!(row["entity_key"], "");
        assert_eq!(row["total_time_msec"], 76593);
        assert_eq!(row["count"], 2);
    }

    /// V06：缺失字段 null 不补 0；0 值保留（wmct 0,0 有效）。
    #[test]
    fn v06_missing_value_null_and_zero_preserved() {
        let recs = vec![
            fgs_rec(
                "package|com.example.short|10003",
                1,
                &[("total_time_msec", RecordValue::Int(75))],
            ),
            wmct_rec(
                2,
                &[
                    ("total_time_msec", RecordValue::Int(0)),
                    ("count", RecordValue::Int(0)),
                ],
            ),
        ];
        let fgs = build_fgs_view(&recs, "src", Some(35)).unwrap();
        assert_eq!(fgs.rows[0].total_time_msec, Some(75));
        assert_eq!(fgs.rows[0].count, None);
        let wmct = build_wmct_view(&recs, "src", Some(35)).unwrap();
        assert_eq!(wmct.rows[0].total_time_msec, Some(0));
        assert_eq!(wmct.rows[0].count, Some(0));
        let fgs_text = serde_json::to_string(&select_fgs_ai(&fgs)).unwrap();
        assert!(fgs_text.contains("\"count\":null"));
        let wmct_text = serde_json::to_string(&select_wmct_ai(&wmct)).unwrap();
        assert!(wmct_text.contains("\"total_time_msec\":0,\"count\":0"));
    }

    /// V07：空投影保留 loader 元数据、计数 0，不报错不补记录。
    #[test]
    fn v07_empty_projection_keeps_metadata_zero_counts() {
        let recs = vec![record("checkin.meta", "", 9, &[("x", RecordValue::Int(1))])];
        let fgs = build_fgs_view(&recs, "src-empty", None).unwrap();
        assert_eq!(fgs.record_total, 0);
        assert!(fgs.rows.is_empty());
        assert_eq!(fgs.metric, FGS_METRIC);
        assert_eq!(fgs.source_id, "src-empty");
        assert_eq!(fgs.report_version, None);
        let fgs_ai = select_fgs_ai(&fgs);
        assert_eq!(
            (
                fgs_ai.record_total,
                fgs_ai.selected_count,
                fgs_ai.omitted_count
            ),
            (0, 0, 0)
        );
        assert!(fgs_ai.rows.is_empty());
        let wmct = build_wmct_view(&recs, "src-empty", Some(36)).unwrap();
        assert_eq!(wmct.record_total, 0);
        assert!(wmct.rows.is_empty());
        assert_eq!(wmct.metric, WMCT_METRIC);
        assert_eq!(wmct.report_version, Some(36));
        let wmct_ai = select_wmct_ai(&wmct);
        assert_eq!(
            (
                wmct_ai.record_total,
                wmct_ai.selected_count,
                wmct_ai.omitted_count
            ),
            (0, 0, 0)
        );
    }

    /// V08/V10：错 metric、非 Int 值、未知字段均 InputCorrupt（fail-closed）。
    #[test]
    fn v08_wrong_metric_non_int_unknown_field_input_corrupt() {
        let wrong_for_fgs = wmct_rec(
            1,
            &[
                ("total_time_msec", RecordValue::Int(1)),
                ("count", RecordValue::Int(1)),
            ],
        );
        assert_eq!(
            flatten_fgs_record(&wrong_for_fgs).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let wrong_for_wmct = fgs_rec(
            "package|p|1",
            2,
            &[("total_time_msec", RecordValue::Int(1))],
        );
        assert_eq!(
            flatten_wmct_record(&wrong_for_wmct).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let non_int = fgs_rec(
            "package|p|1",
            3,
            &[
                ("total_time_msec", RecordValue::Str("10".to_string())),
                ("count", RecordValue::Int(1)),
            ],
        );
        assert_eq!(
            flatten_fgs_record(&non_int).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let bad_count = wmct_rec(
            4,
            &[
                ("total_time_msec", RecordValue::Int(1)),
                ("count", RecordValue::Bool(true)),
            ],
        );
        assert_eq!(
            flatten_wmct_record(&bad_count).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let unknown = fgs_rec(
            "package|p|1",
            5,
            &[
                ("total_time_msec", RecordValue::Int(1)),
                ("unexpected_field", RecordValue::Int(2)),
            ],
        );
        assert_eq!(
            flatten_fgs_record(&unknown).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
    }

    /// V11/V12：AI 裁剪 8→4→0 自洽刷新计数并保留 total。
    #[test]
    fn v11_ai_trim_8_4_0_refresh_counts() {
        let rows: Vec<FgsWmctRow> = (0..10u64)
            .map(|i| FgsWmctRow {
                record_id: hex_id(1),
                entity_key: format!("package|p|{i}"),
                total_time_msec: Some(i as i64),
                count: Some(1),
                evidence: bh_record::json::EvidenceStrengthDto::High,
            })
            .collect();
        let view = FgsWmctView {
            face: FGS_WMCT_FACE.to_string(),
            source_mode: FGS_WMCT_SOURCE_MODE.to_string(),
            source_id: "src".to_string(),
            report_version: Some(35),
            metric: FGS_METRIC.to_string(),
            record_total: 10,
            rows,
        };
        let mut dto = select_fgs_ai(&view);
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
        let rec = fgs_rec(
            "package|com.example.short|10003",
            3,
            &[("total_time_msec", RecordValue::Int(75))],
        );
        let view = build_fgs_view(&[rec], "src-1", Some(35)).unwrap();
        let dto = select_fgs_ai(&view);
        let text = serde_json::to_string(&dto).unwrap();
        let expected = format!(
            "{{\"face\":\"records/v1\",\"source_mode\":\"read-time\",\"source_id\":\"src-1\",\"report_version\":35,\"metric\":\"app.foreground_service\",\"record_total\":1,\"selected_count\":1,\"omitted_count\":0,\"rows\":[{{\"record_id\":\"{}\",\"entity_key\":\"package|com.example.short|10003\",\"total_time_msec\":75,\"count\":null,\"evidence\":\"high\"}}]}}",
            hex_id(3)
        );
        assert_eq!(text, expected);
        let wrec = wmct_rec(
            4,
            &[
                ("total_time_msec", RecordValue::Int(0)),
                ("count", RecordValue::Int(0)),
            ],
        );
        let wview = build_wmct_view(&[wrec], "src-1", None).unwrap();
        let wtext = serde_json::to_string(&select_wmct_ai(&wview)).unwrap();
        let wexpected = format!(
            "{{\"face\":\"records/v1\",\"source_mode\":\"read-time\",\"source_id\":\"src-1\",\"report_version\":null,\"metric\":\"system.wifi_multicast\",\"record_total\":1,\"selected_count\":1,\"omitted_count\":0,\"rows\":[{{\"record_id\":\"{}\",\"entity_key\":\"\",\"total_time_msec\":0,\"count\":0,\"evidence\":\"high\"}}]}}",
            hex_id(4)
        );
        assert_eq!(wtext, wexpected);
    }
}
