//! P85：ctf／gcf read-time 呈现（HTML／ai-context）的只读视图、AI DTO 与选择规则。
//!
//! 仅消费既有 records/v1 投影记录（`app.cpu_freq_time`／`system.cpu_freq_table`）；
//! 不包含 raw parse、投影或 ctf↔gcf kHz 联接算法，不新增语义/诊断/能量派生。

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::OutputError;

/// 契约面（复用 records/v1）。
pub const CPU_FREQUENCY_FACE: &str = "records/v1";

/// 呈现来源模式（固定 read-time，不持久化）。
pub const CPU_FREQUENCY_SOURCE_MODE: &str = "read-time";

/// ctf 投影 metric 名。
pub const CTF_METRIC: &str = "app.cpu_freq_time";

/// gcf 投影 metric 名。
pub const GCF_METRIC: &str = "system.cpu_freq_table";

/// ctf HTML 面板 canonical 展示上限（呈现截断，不改派生数组）。
pub const CTF_HTML_LIMIT: usize = 200;

/// gcf HTML 面板 canonical 展示上限（呈现截断，不改派生数组）。
pub const GCF_HTML_LIMIT: usize = 200;

/// ctf AI 可选对象 canonical 前缀初始上限（预算可 8→4→0）。
pub const CTF_AI_LIMIT: usize = 8;

/// gcf AI 可选对象 canonical 前缀初始上限（预算可 8→4→0）。
pub const GCF_AI_LIMIT: usize = 8;

/// CTF HTML 固定注记。
pub const CTF_NOTE: &str = "CTF CPU Times 为 read-time 呈现：本次 export/ai-context 由显式输入重新抽取 records/v1（app.cpu_freq_time），不写入 case、不持久化；procState raw-only 不投影；ctf 不做 kHz 联接；无能量/诊断结论。";

/// GCF HTML 固定注记。
pub const GCF_NOTE: &str = "GCF CPU Frequency Table 为 read-time 呈现：本次 export/ai-context 由显式输入重新抽取 records/v1（system.cpu_freq_table），不写入 case、不持久化；procState raw-only 不投影；ctf 不做 kHz 联接，gcf 仅呈现 kHz 表；无能量/诊断结论。";

/// ctf 单行（每个 frequency_index 一行；任一侧缺失为 null，不补 0）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CtfFrequencyRow {
    /// 投影记录 record_id（hex）。
    pub record_id: String,
    /// 投影记录 entity_key。
    pub entity_key: String,
    /// 投影记录 freq_count 值。
    pub freq_count: i64,
    /// 频率索引（数值升序）。
    pub frequency_index: u64,
    /// total_time_msec_<i>（缺失 null）。
    pub total_time_msec: Option<i64>,
    /// screen_off_time_msec_<i>（缺失 null）。
    pub screen_off_time_msec: Option<i64>,
}

/// gcf 单行（每个 freq_khz_<i> 一行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GcfFrequencyRow {
    /// 投影记录 record_id（hex）。
    pub record_id: String,
    /// 频率索引（数值升序）。
    pub frequency_index: u64,
    /// freq_khz_<i> 值。
    pub freq_khz: i64,
}

/// ctf 只读视图（loader 元数据＋flatten 行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CtfCpuFrequencyView {
    /// 契约面（records/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// 呈现 metric（app.cpu_freq_time）。
    pub metric: String,
    /// app 投影记录数。
    pub record_total: u64,
    /// flatten 频率行总数。
    pub frequency_row_total: u64,
    /// canonical 原序 flatten 行。
    pub rows: Vec<CtfFrequencyRow>,
}

/// gcf 只读视图（loader 元数据＋flatten 行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GcfCpuFrequencyView {
    /// 契约面（records/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// 呈现 metric（system.cpu_freq_table）。
    pub metric: String,
    /// gcf 投影记录数（0/1）。
    pub record_total: u64,
    /// 实际频率行总数。
    pub frequency_row_total: u64,
    /// canonical 原序 flatten 行。
    pub rows: Vec<GcfFrequencyRow>,
}

/// AI-context 加性可选 ctf（恰 10 键：canonical 前缀行＋total/selected/omitted 计数）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextCtf {
    /// 契约面（records/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// 呈现 metric（app.cpu_freq_time）。
    pub metric: String,
    /// app 投影记录数（预算裁剪不改）。
    pub record_total: u64,
    /// flatten 频率行总数（预算裁剪不改）。
    pub frequency_row_total: u64,
    /// 实际选择行数。
    pub selected_count: u64,
    /// 被省略行数（frequency_row_total-selected_count）。
    pub omitted_count: u64,
    /// canonical 前缀选择行（≤8，预算可 8→4→0）。
    pub rows: Vec<CtfFrequencyRow>,
}

impl AiContextCtf {
    /// 预算裁剪后刷新 selected/omitted 计数（保留 total）。
    pub fn refresh_counts(&mut self) {
        self.selected_count = self.rows.len() as u64;
        self.omitted_count = self.frequency_row_total.saturating_sub(self.selected_count);
    }
}

/// AI-context 加性可选 gcf（恰 10 键：canonical 前缀行＋total/selected/omitted 计数）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextGcf {
    /// 契约面（records/v1）。
    pub face: String,
    /// 来源模式（read-time）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// 呈现 metric（system.cpu_freq_table）。
    pub metric: String,
    /// gcf 投影记录数（预算裁剪不改）。
    pub record_total: u64,
    /// 频率行总数（预算裁剪不改）。
    pub frequency_row_total: u64,
    /// 实际选择行数。
    pub selected_count: u64,
    /// 被省略行数（frequency_row_total-selected_count）。
    pub omitted_count: u64,
    /// canonical 前缀选择行（≤8，预算可 8→4→0）。
    pub rows: Vec<GcfFrequencyRow>,
}

impl AiContextGcf {
    /// 预算裁剪后刷新 selected/omitted 计数（保留 total）。
    pub fn refresh_counts(&mut self) {
        self.selected_count = self.rows.len() as u64;
        self.omitted_count = self.frequency_row_total.saturating_sub(self.selected_count);
    }
}

fn parse_index(metric: &str, key: &str, prefix: &str) -> Result<Option<u64>, OutputError> {
    let Some(suffix) = key.strip_prefix(prefix) else {
        return Ok(None);
    };
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
        return Err(OutputError::InputCorrupt(format!(
            "{metric} read-time 非法频率索引键 {key:?}"
        )));
    }
    suffix
        .parse::<u64>()
        .map(Some)
        .map_err(|_| OutputError::InputCorrupt(format!("{metric} read-time 频率索引溢出 {key:?}")))
}

fn int_value(metric: &str, key: &str, v: &bh_record::RecordValue) -> Result<i64, OutputError> {
    match v {
        bh_record::RecordValue::Int(n) => Ok(*n),
        _ => Err(OutputError::InputCorrupt(format!(
            "{metric} read-time 非 Int 值 key={key:?}"
        ))),
    }
}

/// 从单条 app.cpu_freq_time 投影记录 flatten 频率行（实际键并集按数值索引升序）。
pub fn flatten_ctf_record(
    rec: &bh_record::StandardRecord,
) -> Result<Vec<CtfFrequencyRow>, OutputError> {
    if rec.order_key.metric_name != CTF_METRIC {
        return Err(OutputError::InputCorrupt(format!(
            "ctf read-time 记录 metric 不符：期望 {CTF_METRIC}，收到 {}",
            rec.order_key.metric_name
        )));
    }
    let mut freq_count: Option<i64> = None;
    let mut total: BTreeMap<u64, i64> = BTreeMap::new();
    let mut screen_off: BTreeMap<u64, i64> = BTreeMap::new();
    for (k, v) in &rec.values {
        if k == "freq_count" {
            freq_count = Some(int_value(CTF_METRIC, k, v)?);
            continue;
        }
        if let Some(i) = parse_index(CTF_METRIC, k, "total_time_msec_")? {
            let x = int_value(CTF_METRIC, k, v)?;
            if total.insert(i, x).is_some() {
                return Err(OutputError::InputCorrupt(format!(
                    "ctf read-time 重复索引 {i}（total_time_msec）"
                )));
            }
        } else if let Some(i) = parse_index(CTF_METRIC, k, "screen_off_time_msec_")? {
            let x = int_value(CTF_METRIC, k, v)?;
            if screen_off.insert(i, x).is_some() {
                return Err(OutputError::InputCorrupt(format!(
                    "ctf read-time 重复索引 {i}（screen_off_time_msec）"
                )));
            }
        } else {
            return Err(OutputError::InputCorrupt(format!(
                "ctf read-time 记录含未知字段 {k:?}"
            )));
        }
    }
    let freq_count = freq_count.ok_or_else(|| {
        OutputError::InputCorrupt(format!(
            "ctf read-time 记录缺 freq_count record_id={}",
            rec.id.to_hex()
        ))
    })?;
    let mut indices: BTreeSet<u64> = BTreeSet::new();
    indices.extend(total.keys().copied());
    indices.extend(screen_off.keys().copied());
    let record_id = rec.id.to_hex();
    let entity_key = rec.order_key.entity_key.0.clone();
    Ok(indices
        .into_iter()
        .map(|i| CtfFrequencyRow {
            record_id: record_id.clone(),
            entity_key: entity_key.clone(),
            freq_count,
            frequency_index: i,
            total_time_msec: total.get(&i).copied(),
            screen_off_time_msec: screen_off.get(&i).copied(),
        })
        .collect())
}

/// 从单条 system.cpu_freq_table 投影记录 flatten 频率行（freq_khz_<i> 数值升序）。
pub fn flatten_gcf_record(
    rec: &bh_record::StandardRecord,
) -> Result<Vec<GcfFrequencyRow>, OutputError> {
    if rec.order_key.metric_name != GCF_METRIC {
        return Err(OutputError::InputCorrupt(format!(
            "gcf read-time 记录 metric 不符：期望 {GCF_METRIC}，收到 {}",
            rec.order_key.metric_name
        )));
    }
    let mut declared: Option<i64> = None;
    let mut khz: BTreeMap<u64, i64> = BTreeMap::new();
    for (k, v) in &rec.values {
        if k == "freq_count" {
            declared = Some(int_value(GCF_METRIC, k, v)?);
            continue;
        }
        match parse_index(GCF_METRIC, k, "freq_khz_")? {
            Some(i) => {
                let x = int_value(GCF_METRIC, k, v)?;
                if khz.insert(i, x).is_some() {
                    return Err(OutputError::InputCorrupt(format!(
                        "gcf read-time 重复索引 {i}（freq_khz）"
                    )));
                }
            }
            None => {
                return Err(OutputError::InputCorrupt(format!(
                    "gcf read-time 记录含未知字段 {k:?}"
                )))
            }
        }
    }
    let actual = khz.len() as i64;
    match declared {
        Some(d) if d == actual => {}
        Some(d) => {
            return Err(OutputError::InputCorrupt(format!(
                "gcf read-time freq_count 不一致：freq_count={d} 实际键数={actual}"
            )))
        }
        None => {
            return Err(OutputError::InputCorrupt(format!(
                "gcf read-time 记录缺 freq_count record_id={}",
                rec.id.to_hex()
            )))
        }
    }
    let record_id = rec.id.to_hex();
    Ok(khz
        .into_iter()
        .map(|(i, v)| GcfFrequencyRow {
            record_id: record_id.clone(),
            frequency_index: i,
            freq_khz: v,
        })
        .collect())
}

/// 由 records/v1 记录构建 ctf 只读视图（envelope canonical 原序选择）。
pub fn build_ctf_view(
    records: &[bh_record::StandardRecord],
    source_id: &str,
    report_version: Option<i64>,
) -> Result<CtfCpuFrequencyView, OutputError> {
    let mut rows = Vec::new();
    let mut record_total = 0u64;
    for rec in records {
        if rec.order_key.metric_name != CTF_METRIC {
            continue;
        }
        record_total += 1;
        rows.extend(flatten_ctf_record(rec)?);
    }
    Ok(CtfCpuFrequencyView {
        face: CPU_FREQUENCY_FACE.to_string(),
        source_mode: CPU_FREQUENCY_SOURCE_MODE.to_string(),
        source_id: source_id.to_string(),
        report_version,
        metric: CTF_METRIC.to_string(),
        record_total,
        frequency_row_total: rows.len() as u64,
        rows,
    })
}

/// 由 records/v1 记录构建 gcf 只读视图（envelope canonical 原序选择）。
pub fn build_gcf_view(
    records: &[bh_record::StandardRecord],
    source_id: &str,
    report_version: Option<i64>,
) -> Result<GcfCpuFrequencyView, OutputError> {
    let mut rows = Vec::new();
    let mut record_total = 0u64;
    for rec in records {
        if rec.order_key.metric_name != GCF_METRIC {
            continue;
        }
        record_total += 1;
        rows.extend(flatten_gcf_record(rec)?);
    }
    Ok(GcfCpuFrequencyView {
        face: CPU_FREQUENCY_FACE.to_string(),
        source_mode: CPU_FREQUENCY_SOURCE_MODE.to_string(),
        source_id: source_id.to_string(),
        report_version,
        metric: GCF_METRIC.to_string(),
        record_total,
        frequency_row_total: rows.len() as u64,
        rows,
    })
}

/// ctf canonical 前缀选择（≤8，不做数值重排）。返回有界 AI DTO。
pub fn select_ctf_ai(view: &CtfCpuFrequencyView) -> AiContextCtf {
    let rows: Vec<CtfFrequencyRow> = view.rows.iter().take(CTF_AI_LIMIT).cloned().collect();
    let mut dto = AiContextCtf {
        face: view.face.clone(),
        source_mode: CPU_FREQUENCY_SOURCE_MODE.to_string(),
        source_id: view.source_id.clone(),
        report_version: view.report_version,
        metric: view.metric.clone(),
        record_total: view.record_total,
        frequency_row_total: view.frequency_row_total,
        selected_count: 0,
        omitted_count: 0,
        rows,
    };
    dto.refresh_counts();
    dto
}

/// gcf canonical 前缀选择（≤8，不做数值重排）。返回有界 AI DTO。
pub fn select_gcf_ai(view: &GcfCpuFrequencyView) -> AiContextGcf {
    let rows: Vec<GcfFrequencyRow> = view.rows.iter().take(GCF_AI_LIMIT).cloned().collect();
    let mut dto = AiContextGcf {
        face: view.face.clone(),
        source_mode: CPU_FREQUENCY_SOURCE_MODE.to_string(),
        source_id: view.source_id.clone(),
        report_version: view.report_version,
        metric: view.metric.clone(),
        record_total: view.record_total,
        frequency_row_total: view.frequency_row_total,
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

    fn ctf_rec(
        entity: &str,
        id_byte: u8,
        values: &[(&str, RecordValue)],
    ) -> bh_record::StandardRecord {
        record(CTF_METRIC, entity, id_byte, values)
    }

    fn gcf_rec(id_byte: u8, values: &[(&str, RecordValue)]) -> bh_record::StandardRecord {
        record(GCF_METRIC, "", id_byte, values)
    }

    fn hex_id(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn sample_ctf_records() -> Vec<bh_record::StandardRecord> {
        vec![
            ctf_rec(
                "package|com.example.a|10001",
                1,
                &[
                    ("freq_count", RecordValue::Int(2)),
                    ("total_time_msec_0", RecordValue::Int(10)),
                    ("screen_off_time_msec_0", RecordValue::Int(1)),
                    ("total_time_msec_1", RecordValue::Int(20)),
                ],
            ),
            ctf_rec(
                "package|com.example.b|10002",
                2,
                &[
                    ("freq_count", RecordValue::Int(1)),
                    ("total_time_msec_0", RecordValue::Int(0)),
                    ("screen_off_time_msec_0", RecordValue::Int(0)),
                ],
            ),
        ]
    }

    /// V03：ctf flatten 取两侧实际键并集、数值升序、单侧缺失 null，记录顺序保持。
    #[test]
    fn v03_ctf_flatten_union_indices_and_counts() {
        let recs = sample_ctf_records();
        let view = build_ctf_view(&recs, "src-ctf", Some(35)).unwrap();
        assert_eq!(view.face, "records/v1");
        assert_eq!(view.source_mode, "read-time");
        assert_eq!(view.metric, CTF_METRIC);
        assert_eq!(view.record_total, 2);
        assert_eq!(view.frequency_row_total, 3);
        assert_eq!(
            view.rows,
            vec![
                CtfFrequencyRow {
                    record_id: hex_id(1),
                    entity_key: "package|com.example.a|10001".to_string(),
                    freq_count: 2,
                    frequency_index: 0,
                    total_time_msec: Some(10),
                    screen_off_time_msec: Some(1),
                },
                CtfFrequencyRow {
                    record_id: hex_id(1),
                    entity_key: "package|com.example.a|10001".to_string(),
                    freq_count: 2,
                    frequency_index: 1,
                    total_time_msec: Some(20),
                    screen_off_time_msec: None,
                },
                CtfFrequencyRow {
                    record_id: hex_id(2),
                    entity_key: "package|com.example.b|10002".to_string(),
                    freq_count: 1,
                    frequency_index: 0,
                    total_time_msec: Some(0),
                    screen_off_time_msec: Some(0),
                },
            ]
        );
    }

    /// V04：ctf AI 恰 10 键、行恰 6 键，prefix 8/omitted 2，schema 类型与 null。
    #[test]
    fn v04_ctf_ai_exact_10_and_6_keys() {
        let mut recs = sample_ctf_records();
        for i in 0..8u8 {
            recs.push(ctf_rec(
                &format!("package|com.example.x{i}|2000{i}"),
                10 + i,
                &[
                    ("freq_count", RecordValue::Int(1)),
                    ("total_time_msec_0", RecordValue::Int(i as i64)),
                    ("screen_off_time_msec_0", RecordValue::Int(i as i64)),
                ],
            ));
        }
        let view = build_ctf_view(&recs, "src-ctf", Some(36)).unwrap();
        let dto = select_ctf_ai(&view);
        assert_eq!(
            (
                dto.record_total,
                dto.frequency_row_total,
                dto.selected_count,
                dto.omitted_count
            ),
            (10, 11, 8, 3)
        );
        let v = serde_json::to_value(&dto).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "face",
                "frequency_row_total",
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
        let row = &v["rows"][1];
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
                "entity_key",
                "freq_count",
                "frequency_index",
                "record_id",
                "screen_off_time_msec",
                "total_time_msec",
            ]
        );
        assert!(row["screen_off_time_msec"].is_null());
        assert_eq!(row["total_time_msec"], 20);
        assert_eq!(v["report_version"], 36);
    }

    /// V05：gcf flatten 按 freq_khz_<i> 升序，AI 恰 10 键、行恰 3 键。
    #[test]
    fn v05_gcf_flatten_and_ai_shape() {
        let rec = gcf_rec(
            7,
            &[
                ("freq_count", RecordValue::Int(3)),
                ("freq_khz_0", RecordValue::Int(200000)),
                ("freq_khz_1", RecordValue::Int(400000)),
                ("freq_khz_2", RecordValue::Int(800000)),
            ],
        );
        let view = build_gcf_view(&[rec], "src-gcf", Some(35)).unwrap();
        assert_eq!((view.record_total, view.frequency_row_total), (1, 3));
        assert_eq!(view.metric, GCF_METRIC);
        let dto = select_gcf_ai(&view);
        assert_eq!((dto.selected_count, dto.omitted_count), (3, 0));
        let v = serde_json::to_value(&dto).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 10);
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "face",
                "frequency_row_total",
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
        assert_eq!(rkeys, vec!["freq_khz", "frequency_index", "record_id"]);
        assert_eq!(row["frequency_index"], 2);
        assert_eq!(row["freq_khz"], 800000);
        assert!(!v["rows"][0].as_object().unwrap().contains_key("entity_key"));
    }

    /// V08/V10：gcf freq_count 不一致与错 metric 均 InputCorrupt（fail-closed）。
    #[test]
    fn v08_gcf_mismatch_and_wrong_metric_input_corrupt() {
        let bad = gcf_rec(
            3,
            &[
                ("freq_count", RecordValue::Int(2)),
                ("freq_khz_0", RecordValue::Int(1)),
            ],
        );
        let err = flatten_gcf_record(&bad).unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");
        let no_count = gcf_rec(4, &[("freq_khz_0", RecordValue::Int(1))]);
        assert_eq!(
            flatten_gcf_record(&no_count).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let wrong = ctf_rec(
            "package|p|1",
            5,
            &[
                ("freq_count", RecordValue::Int(1)),
                ("total_time_msec_0", RecordValue::Int(1)),
            ],
        );
        assert_eq!(
            flatten_gcf_record(&wrong).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let wrong_gcf = gcf_rec(
            6,
            &[
                ("freq_count", RecordValue::Int(1)),
                ("freq_khz_0", RecordValue::Int(1)),
            ],
        );
        assert_eq!(
            flatten_ctf_record(&wrong_gcf).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
    }

    /// V07：空投影保留 loader 元数据、计数 0，不报错不补记录。
    #[test]
    fn v07_empty_projection_keeps_metadata_zero_counts() {
        let recs = vec![record("checkin.meta", "", 9, &[("x", RecordValue::Int(1))])];
        let ctf = build_ctf_view(&recs, "src-empty", Some(35)).unwrap();
        assert_eq!((ctf.record_total, ctf.frequency_row_total), (0, 0));
        assert!(ctf.rows.is_empty());
        assert_eq!(ctf.metric, CTF_METRIC);
        assert_eq!(ctf.source_id, "src-empty");
        assert_eq!(ctf.report_version, Some(35));
        let ctf_ai = select_ctf_ai(&ctf);
        assert_eq!(
            (
                ctf_ai.record_total,
                ctf_ai.frequency_row_total,
                ctf_ai.selected_count,
                ctf_ai.omitted_count
            ),
            (0, 0, 0, 0)
        );
        let gcf = build_gcf_view(&recs, "src-empty", None).unwrap();
        assert_eq!((gcf.record_total, gcf.frequency_row_total), (0, 0));
        assert!(gcf.rows.is_empty());
        assert_eq!(gcf.report_version, None);
        assert_eq!(select_gcf_ai(&gcf).rows.len(), 0);
    }

    /// V10：错形状（非 Int／非法索引／重复索引／缺 freq_count）InputCorrupt。
    #[test]
    fn v10_invalid_ctf_shapes_input_corrupt() {
        let non_int = ctf_rec(
            "package|p|1",
            1,
            &[
                ("freq_count", RecordValue::Int(1)),
                ("total_time_msec_0", RecordValue::Str("10".to_string())),
            ],
        );
        assert_eq!(
            flatten_ctf_record(&non_int).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let bad_index = ctf_rec(
            "package|p|1",
            1,
            &[
                ("freq_count", RecordValue::Int(1)),
                ("total_time_msec_x", RecordValue::Int(1)),
            ],
        );
        assert_eq!(
            flatten_ctf_record(&bad_index).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let dup = ctf_rec(
            "package|p|1",
            1,
            &[
                ("freq_count", RecordValue::Int(1)),
                ("total_time_msec_1", RecordValue::Int(1)),
                ("total_time_msec_01", RecordValue::Int(2)),
            ],
        );
        assert_eq!(
            flatten_ctf_record(&dup).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let no_count = ctf_rec(
            "package|p|1",
            1,
            &[("total_time_msec_0", RecordValue::Int(1))],
        );
        assert_eq!(
            flatten_ctf_record(&no_count).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let bad_count = ctf_rec(
            "package|p|1",
            1,
            &[
                ("freq_count", RecordValue::Str("1".to_string())),
                ("total_time_msec_0", RecordValue::Int(1)),
            ],
        );
        assert_eq!(
            flatten_ctf_record(&bad_count).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
        let gcf_non_int = gcf_rec(
            2,
            &[
                ("freq_count", RecordValue::Int(1)),
                ("freq_khz_0", RecordValue::Str("1".to_string())),
            ],
        );
        assert_eq!(
            flatten_gcf_record(&gcf_non_int).unwrap_err().code(),
            "INPUT_CORRUPT"
        );
    }

    /// V11/V12：AI 裁剪 8→4→0 自洽刷新计数并保留 total。
    #[test]
    fn v11_ai_trim_8_4_0_refresh_counts() {
        let rows: Vec<CtfFrequencyRow> = (0..10u64)
            .map(|i| CtfFrequencyRow {
                record_id: hex_id(1),
                entity_key: "package|p|1".to_string(),
                freq_count: 10,
                frequency_index: i,
                total_time_msec: Some(i as i64),
                screen_off_time_msec: None,
            })
            .collect();
        let view = CtfCpuFrequencyView {
            face: CPU_FREQUENCY_FACE.to_string(),
            source_mode: CPU_FREQUENCY_SOURCE_MODE.to_string(),
            source_id: "src".to_string(),
            report_version: Some(35),
            metric: CTF_METRIC.to_string(),
            record_total: 1,
            frequency_row_total: 10,
            rows,
        };
        let mut dto = select_ctf_ai(&view);
        assert_eq!(
            (
                dto.frequency_row_total,
                dto.selected_count,
                dto.omitted_count
            ),
            (10, 8, 2)
        );
        dto.rows.truncate(4);
        dto.refresh_counts();
        assert_eq!(
            (
                dto.frequency_row_total,
                dto.selected_count,
                dto.omitted_count
            ),
            (10, 4, 6)
        );
        dto.rows.clear();
        dto.refresh_counts();
        assert_eq!(
            (
                dto.frequency_row_total,
                dto.selected_count,
                dto.omitted_count
            ),
            (10, 0, 10)
        );
        assert_eq!(dto.record_total, 1);
        assert_eq!(dto.rows.len(), 0);
    }

    /// 精确序列化：null 保留不补 0，字段与行键稳定。
    #[test]
    fn serialization_exact_fields_and_null_preserved() {
        let rec = ctf_rec(
            "package|com.example.short|10003",
            3,
            &[
                ("freq_count", RecordValue::Int(2)),
                ("total_time_msec_0", RecordValue::Int(75)),
                ("total_time_msec_1", RecordValue::Int(25)),
                ("screen_off_time_msec_0", RecordValue::Int(10)),
            ],
        );
        let view = build_ctf_view(&[rec], "src-1", Some(35)).unwrap();
        let dto = select_ctf_ai(&view);
        let text = serde_json::to_string(&dto).unwrap();
        let expected = format!(
            "{{\"face\":\"records/v1\",\"source_mode\":\"read-time\",\"source_id\":\"src-1\",\"report_version\":35,\"metric\":\"app.cpu_freq_time\",\"record_total\":1,\"frequency_row_total\":2,\"selected_count\":2,\"omitted_count\":0,\"rows\":[{{\"record_id\":\"{}\",\"entity_key\":\"package|com.example.short|10003\",\"freq_count\":2,\"frequency_index\":0,\"total_time_msec\":75,\"screen_off_time_msec\":10}},{{\"record_id\":\"{}\",\"entity_key\":\"package|com.example.short|10003\",\"freq_count\":2,\"frequency_index\":1,\"total_time_msec\":25,\"screen_off_time_msec\":null}}]}}",
            hex_id(3),
            hex_id(3)
        );
        assert_eq!(text, expected);
        assert!(!text.contains("screen_off_time_msec\":0"));
    }
}
