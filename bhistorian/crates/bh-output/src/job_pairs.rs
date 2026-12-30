//! P74：job-pairs read-time 只读 view（HTML／AI-context 共享）。
//!
//! 从共享 loader 复用 P71 全外联接得到的 `app.job_pair` StandardRecord 形成
//! 只读呈现视图：不重算 scrub／raw 索引集、不修改 P71 配对语义、不做 case 持久化。
//! summary 由 pair 记录值派生并与 loader 计数交叉校验；缺失侧不补 0、不解释停止码。
//! HTML 与 AI 共用同一 summary／row 类型；read-time 调用不落盘，analyze 可封存同一 DTO 供默认 AI 读取。
//! R1：StandardRecord 无 semantic path；canonical job_path 一律按 record_id 从
//! 同投影的只读 `job_paths` 映射取值，缺失／空／形状非法 fail-closed，
//! 禁止以 metric_name 冒充或反解 record_id。

use std::collections::{BTreeMap, BTreeSet};

use bh_record::{RecordValue, StandardRecord};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::OutputError;

/// 契约面（job-pairs/v1）。
pub const JOB_PAIRS_FACE: &str = "job-pairs/v1";
/// 来源模式（read-time：不持久化 case）。
pub const JOB_PAIRS_SOURCE_MODE: &str = "read-time";
/// HTML canonical 行上限。
pub const JOB_PAIRS_HTML_LIMIT: usize = 200;
/// AI-context 选择行上限。
pub const JOB_PAIRS_AI_LIMIT: usize = 8;

/// 6 项审计计数（与 P71 loader 摘要同口径）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobPairsSummary {
    /// 双侧有效配对组数。
    pub paired: u64,
    /// 仅 scheduled 侧组数。
    pub scheduled_only: u64,
    /// 仅 completion 侧组数。
    pub completion_only: u64,
    /// 双侧均无效的审计组数。
    pub invalid_only: u64,
    /// 多 valid 原名归并组数（merged=true）。
    pub merged_groups: u64,
    /// 含被丢弃 completion 的组数（dropped>0）。
    pub dropped_completion_groups: u64,
}

/// scheduled 四值（total/count Float，background Int；缺失侧不补 0）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobPairsScheduled {
    /// 累计运行时长（ms，Float）。
    pub total_time_msec: f64,
    /// 累计次数（Float）。
    pub count: f64,
    /// 后台时长（ms，Int）。
    pub background_time_msec: i64,
    /// 后台次数（Int）。
    pub background_count: i64,
}

/// 单条 pair 只读行（canonical 身份；不反解原名）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobPairRow {
    /// 记录 ID（canonical 名绑定其中，不反解原名）。
    pub record_id: String,
    /// entity 键（package|display|appID）。
    pub entity_key: String,
    /// canonical 语义路径 `app.job_pair[<canonical>]`（R1：按 record_id 从同投影
    /// 只读 job_paths 映射取值；StandardRecord 无 semantic，不以 metric 名冒充）。
    pub job_path: String,
    /// paired|scheduled_only|completion_only|invalid_only。
    pub state: String,
    /// 观测到的 completion 原始组数。
    pub completion_observed_count: i64,
    /// 有效 completion 源组数。
    pub completion_source_count: i64,
    /// 被丢弃 completion 组数（observed-source 如实显示）。
    pub completion_dropped_count: i64,
    /// 多 valid 原名归并（仅归并，非异常判定）。
    pub completion_merged: bool,
    /// scheduled 四值（仅 scheduled_present 时存在）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled: Option<JobPairsScheduled>,
    /// stop_reason_count_<i> 整数映射（缺位不补 0）。
    pub stop_reason_counts: BTreeMap<String, i64>,
}

/// 完整只读 view（canonical 序全部行；HTML 取前 200，AI 另做选择）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobPairsView {
    /// 契约面（job-pairs/v1）。
    pub face: String,
    /// 来源模式（read-time；analyze 封存副本为 case）。
    pub source_mode: String,
    /// 输入 source_id（空 pair 亦用 loader source_id，不从空记录猜）。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// pair 记录数。
    pub record_count: u64,
    /// 6 项审计计数。
    pub summary: JobPairsSummary,
    /// canonical 序全部行。
    pub rows: Vec<JobPairRow>,
}

/// AI-context 加性可选 job_pairs（有界选择行＋selected/omitted 计数）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiContextJobPairs {
    /// 契约面（job-pairs/v1）。
    pub face: String,
    /// 来源模式（read-time；analyze 封存副本为 case）。
    pub source_mode: String,
    /// 输入 source_id。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// pair 记录数（全量，非选择数）。
    pub record_count: u64,
    /// 6 项审计计数（全量摘要，预算裁剪保留）。
    pub summary: JobPairsSummary,
    /// 稳定优先序选择行（≤8，预算可 8→4→0）。
    pub rows: Vec<JobPairRow>,
    /// 实际选择行数。
    pub selected_count: u64,
    /// 被省略行数（record_count-selected_count）。
    pub omitted_count: u64,
}

impl AiContextJobPairs {
    /// 预算裁剪后刷新 selected/omitted 计数（保留总体摘要）。
    pub fn refresh_counts(&mut self) {
        self.selected_count = self.rows.len() as u64;
        self.omitted_count = self.record_count.saturating_sub(self.selected_count);
    }
}

fn corrupt(msg: impl std::fmt::Display) -> OutputError {
    OutputError::InputCorrupt(format!("job-pairs view: {msg}"))
}

pub fn parse_persisted_view(text: &str) -> Result<JobPairsView, OutputError> {
    let view: JobPairsView =
        serde_json::from_str(text).map_err(|e| corrupt(format!("persisted JSON parse: {e}")))?;
    if view.face != JOB_PAIRS_FACE || view.source_mode != "case" {
        return Err(corrupt(
            "persisted face/source_mode must be job-pairs/v1 case",
        ));
    }
    if !matches!(view.report_version, Some(35 | 36)) {
        return Err(corrupt("persisted report_version outside 35..36"));
    }
    if view.record_count != view.rows.len() as u64 {
        return Err(corrupt("persisted record_count does not match rows"));
    }
    let mut summary = JobPairsSummary::default();
    let mut ids = BTreeSet::new();
    for row in &view.rows {
        if !ids.insert(&row.record_id)
            || !row.job_path.starts_with("app.job_pair[")
            || !row.job_path.ends_with(']')
        {
            return Err(corrupt("persisted row identity or job_path is invalid"));
        }
        match row.state.as_str() {
            "paired" => summary.paired += 1,
            "scheduled_only" => summary.scheduled_only += 1,
            "completion_only" => summary.completion_only += 1,
            "invalid_only" => summary.invalid_only += 1,
            _ => return Err(corrupt("persisted row state is invalid")),
        }
        let scheduled_expected = matches!(row.state.as_str(), "paired" | "scheduled_only");
        if row.scheduled.is_some() != scheduled_expected
            || row.completion_observed_count - row.completion_source_count
                != row.completion_dropped_count
        {
            return Err(corrupt(
                "persisted scheduled/completion counts are inconsistent",
            ));
        }
        if row.completion_merged {
            summary.merged_groups += 1;
        }
        if row.completion_dropped_count > 0 {
            summary.dropped_completion_groups += 1;
        }
    }
    if summary != view.summary {
        return Err(corrupt("persisted summary does not match rows"));
    }
    Ok(view)
}

fn get_bool(rec: &StandardRecord, key: &str) -> Result<bool, OutputError> {
    match rec.values.get(key) {
        Some(RecordValue::Bool(b)) => Ok(*b),
        other => Err(corrupt(format!("字段 {key} 需 Bool，收到 {other:?}"))),
    }
}

fn get_int(rec: &StandardRecord, key: &str) -> Result<i64, OutputError> {
    match rec.values.get(key) {
        Some(RecordValue::Int(i)) => Ok(*i),
        other => Err(corrupt(format!("字段 {key} 需 Int，收到 {other:?}"))),
    }
}

fn get_float(rec: &StandardRecord, key: &str) -> Result<f64, OutputError> {
    match rec.values.get(key) {
        Some(RecordValue::Float(f)) => Ok(*f),
        other => Err(corrupt(format!("字段 {key} 需 Float，收到 {other:?}"))),
    }
}

/// R1：按 record_id 从只读映射取真实 canonical path；缺失／空／非
/// `app.job_pair[<非空 canonical>]` 形状均 InputCorrupt，禁止 metric_name fallback。
fn canonical_job_path(
    rec: &StandardRecord,
    job_paths: &BTreeMap<String, String>,
) -> Result<String, OutputError> {
    let id = rec.id.to_hex();
    let path = job_paths.get(&id).ok_or_else(|| {
        corrupt(format!(
            "record {id} 缺 canonical job_path（只读映射未登记）"
        ))
    })?;
    let name = path
        .strip_prefix("app.job_pair[")
        .and_then(|s| s.strip_suffix(']'))
        .filter(|n| !n.is_empty());
    if name.is_none() {
        return Err(corrupt(format!(
            "record {id} job_path 形状非法（需 app.job_pair[<canonical>]，收到 {path:?}）"
        )));
    }
    Ok(path.clone())
}

/// 从 loader 的 app.job_pair 记录形成只读 view；summary 与 loader 计数交叉校验。
/// R1：`job_paths` 为同投影只读映射（record_id_hex → canonical path）；每条记录
/// 按 id 取真实 path，缺失／空／非 `app.job_pair[...]` 形状均 InputCorrupt，
/// 禁止 metric_name fallback。
pub fn build_view(
    records: &[StandardRecord],
    job_paths: &BTreeMap<String, String>,
    source_id: &str,
    report_version: Option<i64>,
    loader_summary: &JobPairsSummary,
) -> Result<JobPairsView, OutputError> {
    let mut ordered: Vec<&StandardRecord> = records.iter().collect();
    ordered.sort_by(|a, b| a.order_key.cmp(&b.order_key));

    let mut rows = Vec::with_capacity(ordered.len());
    let mut summary = JobPairsSummary::default();
    for rec in ordered {
        if rec.order_key.metric_name != "app.job_pair" {
            return Err(corrupt(format!(
                "非 app.job_pair 记录混入：{}",
                rec.order_key.metric_name
            )));
        }
        let job_path = canonical_job_path(rec, job_paths)?;
        let sp = get_bool(rec, "scheduled_present")?;
        let cp = get_bool(rec, "completion_present")?;
        let observed = get_int(rec, "completion_observed_count")?;
        let source = get_int(rec, "completion_source_count")?;
        let dropped = get_int(rec, "completion_dropped_count")?;
        let merged = get_bool(rec, "completion_merged")?;
        let state = match (sp, cp) {
            (true, true) => "paired",
            (true, false) => "scheduled_only",
            (false, true) => "completion_only",
            (false, false) => "invalid_only",
        };
        match state {
            "paired" => summary.paired += 1,
            "scheduled_only" => summary.scheduled_only += 1,
            "completion_only" => summary.completion_only += 1,
            _ => summary.invalid_only += 1,
        }
        if merged {
            summary.merged_groups += 1;
        }
        if dropped > 0 {
            summary.dropped_completion_groups += 1;
        }
        let scheduled = if sp {
            Some(JobPairsScheduled {
                total_time_msec: get_float(rec, "total_time_msec")?,
                count: get_float(rec, "count")?,
                background_time_msec: get_int(rec, "background_time_msec")?,
                background_count: get_int(rec, "background_count")?,
            })
        } else {
            None
        };
        let mut stop_reason_counts = BTreeMap::new();
        for (k, v) in &rec.values {
            if k.starts_with("stop_reason_count_") {
                match v {
                    RecordValue::Int(i) => {
                        stop_reason_counts.insert(k.clone(), *i);
                    }
                    other => {
                        return Err(corrupt(format!("字段 {k} 需 Int，收到 {other:?}")));
                    }
                }
            }
        }
        rows.push(JobPairRow {
            record_id: rec.id.to_hex(),
            entity_key: rec.order_key.entity_key.0.clone(),
            job_path,
            state: state.to_string(),
            completion_observed_count: observed,
            completion_source_count: source,
            completion_dropped_count: dropped,
            completion_merged: merged,
            scheduled,
            stop_reason_counts,
        });
    }

    if &summary != loader_summary {
        return Err(corrupt(format!(
            "summary 与 loader 计数不一致：view={summary:?} loader={loader_summary:?}"
        )));
    }

    Ok(JobPairsView {
        face: JOB_PAIRS_FACE.to_string(),
        source_mode: JOB_PAIRS_SOURCE_MODE.to_string(),
        source_id: source_id.to_string(),
        report_version,
        record_count: rows.len() as u64,
        summary,
        rows,
    })
}

/// 输出层共享身份校验：case checkin.meta 唯一 source_id 必须等于 loader source_id。
/// 无 checkin.meta／多身份／不匹配均拒绝（禁止仅凭文件名/路径/位置绑定）。
pub fn validate_identity(records: &[StandardRecord], source_id: &str) -> Result<(), OutputError> {
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for rec in records {
        if rec.order_key.metric_name == "checkin.meta" {
            ids.insert(rec.order_key.source_id.to_hex());
        }
    }
    if ids.len() != 1 || !ids.contains(source_id) {
        return Err(OutputError::InputCorrupt(format!(
            "job-pairs read-time 身份不匹配：case checkin.meta source_id 须恰为 1 且等于输入 source_id（case={ids:?} input={source_id}）"
        )));
    }
    Ok(())
}

/// 稳定优先序选择（invalid_only/dropped>0 → scheduled_only/completion_only → merged → paired；
/// 同级按 canonical 序）。选择不代表异常判定。返回有界 AI DTO。
pub fn select_ai(view: &JobPairsView) -> AiContextJobPairs {
    select_ai_with_limit(view, JOB_PAIRS_AI_LIMIT)
}

pub fn select_ai_with_limit(view: &JobPairsView, limit: usize) -> AiContextJobPairs {
    fn tier(row: &JobPairRow) -> u8 {
        if row.state == "invalid_only" || row.completion_dropped_count > 0 {
            0
        } else if row.state == "scheduled_only" || row.state == "completion_only" {
            1
        } else if row.completion_merged {
            2
        } else {
            3
        }
    }
    let mut indexed: Vec<(u8, usize, &JobPairRow)> = view
        .rows
        .iter()
        .enumerate()
        .map(|(i, r)| (tier(r), i, r))
        .collect();
    let total_time = |row: &JobPairRow| {
        row.scheduled
            .as_ref()
            .map(|s| s.total_time_msec)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(f64::NEG_INFINITY)
    };
    indexed.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| total_time(b.2).total_cmp(&total_time(a.2)))
            .then_with(|| a.1.cmp(&b.1))
    });
    let rows: Vec<JobPairRow> = indexed
        .iter()
        .take(limit)
        .map(|(_, _, r)| (*r).clone())
        .collect();
    let mut dto = AiContextJobPairs {
        face: view.face.clone(),
        source_mode: view.source_mode.clone(),
        source_id: view.source_id.clone(),
        report_version: view.report_version,
        record_count: view.record_count,
        summary: view.summary.clone(),
        rows,
        selected_count: 0,
        omitted_count: 0,
    };
    dto.refresh_counts();
    dto
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair_rec(id: u8) -> StandardRecord {
        use bh_domain::entity::EntityKey;
        use bh_domain::ids::{Id32, RecordKind};
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::quality::Quality;
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{Clock, SegmentId};
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: None,
            entity_key: EntityKey("package|com.example.app|10001".to_string()),
            record_kind: RecordKind::Aggregate,
            metric_name: "app.job_pair".to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([9; 32]),
            record_id: Id32([id; 32]),
        };
        let mut values = BTreeMap::new();
        values.insert("scheduled_present".to_string(), RecordValue::Bool(false));
        values.insert("completion_present".to_string(), RecordValue::Bool(false));
        values.insert("completion_observed_count".to_string(), RecordValue::Int(1));
        values.insert("completion_source_count".to_string(), RecordValue::Int(0));
        values.insert("completion_dropped_count".to_string(), RecordValue::Int(1));
        values.insert("completion_merged".to_string(), RecordValue::Bool(false));
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values,
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    fn invalid_only_summary(n: u64) -> JobPairsSummary {
        JobPairsSummary {
            invalid_only: n,
            dropped_completion_groups: n,
            ..JobPairsSummary::default()
        }
    }

    #[test]
    fn empty_view_keeps_loader_source() {
        let summary = JobPairsSummary::default();
        let view = build_view(&[], &BTreeMap::new(), "abc", Some(35), &summary).unwrap();
        assert_eq!(view.source_id, "abc");
        assert_eq!(view.record_count, 0);
        assert_eq!(view.face, "job-pairs/v1");
        assert_eq!(view.source_mode, "read-time");
        assert!(view.rows.is_empty());
    }

    #[test]
    fn persisted_view_roundtrip_and_summary_validation() {
        let summary = JobPairsSummary::default();
        let mut view = build_view(&[], &BTreeMap::new(), "abc", Some(36), &summary).unwrap();
        view.source_mode = "case".to_string();
        let json = serde_json::to_string_pretty(&view).unwrap();
        assert_eq!(parse_persisted_view(&json).unwrap(), view);

        let mut corrupt = view;
        corrupt.summary.paired = 1;
        let json = serde_json::to_string(&corrupt).unwrap();
        assert!(parse_persisted_view(&json).is_err());
    }

    #[test]
    fn identity_requires_unique_matching_source() {
        assert!(validate_identity(&[], "abc").is_err());
    }

    #[test]
    fn view_reads_real_canonical_job_path_by_record_id() {
        let r1 = pair_rec(1);
        let r2 = pair_rec(2);
        let mut paths = BTreeMap::new();
        paths.insert(r1.id.to_hex(), "app.job_pair[m/XXX@c.d]".to_string());
        paths.insert(r2.id.to_hex(), "app.job_pair[s/XXX@c.d]".to_string());
        let view = build_view(
            &[r2.clone(), r1.clone()],
            &paths,
            "abc",
            Some(35),
            &invalid_only_summary(2),
        )
        .unwrap();
        assert_eq!(view.rows.len(), 2);
        for row in &view.rows {
            assert_eq!(row.job_path, paths[&row.record_id], "按 id 取真实 path");
        }
        assert!(view
            .rows
            .iter()
            .any(|r| r.job_path == "app.job_pair[m/XXX@c.d]"));
        assert!(view.rows.iter().all(|r| r.job_path != "app.job_pair"));
    }

    #[test]
    fn ai_selection_uses_total_time_within_audit_tier() {
        let mut first = pair_rec(1);
        let mut second = pair_rec(2);
        for (rec, total) in [(&mut first, 10.0), (&mut second, 20.0)] {
            rec.values
                .insert("scheduled_present".into(), RecordValue::Bool(true));
            rec.values
                .insert("total_time_msec".into(), RecordValue::Float(total));
            rec.values.insert("count".into(), RecordValue::Float(1.0));
            rec.values
                .insert("background_time_msec".into(), RecordValue::Int(0));
            rec.values
                .insert("background_count".into(), RecordValue::Int(0));
        }
        let mut paths = BTreeMap::new();
        paths.insert(first.id.to_hex(), "app.job_pair[a]".to_string());
        paths.insert(second.id.to_hex(), "app.job_pair[b]".to_string());
        let summary = JobPairsSummary {
            scheduled_only: 2,
            dropped_completion_groups: 2,
            ..JobPairsSummary::default()
        };
        let view = build_view(&[first, second], &paths, "abc", Some(35), &summary).unwrap();
        let ai = select_ai_with_limit(&view, 1);
        assert_eq!(ai.rows[0].scheduled.as_ref().unwrap().total_time_msec, 20.0);
        assert_eq!(ai.omitted_count, 1);
    }

    #[test]
    fn view_missing_job_path_fails_closed() {
        let r = pair_rec(1);
        let err = build_view(
            &[r],
            &BTreeMap::new(),
            "abc",
            Some(35),
            &invalid_only_summary(1),
        )
        .unwrap_err();
        assert!(matches!(err, OutputError::InputCorrupt(_)));
    }

    #[test]
    fn view_empty_or_malformed_job_path_fails_closed() {
        let r = pair_rec(1);
        for bad in [
            "",
            "app.job_pair",
            "app.job_pair[]",
            "other[x]",
            "app.job_pair[x]trailing",
        ] {
            let mut paths = BTreeMap::new();
            paths.insert(r.id.to_hex(), bad.to_string());
            let err = build_view(
                std::slice::from_ref(&r),
                &paths,
                "abc",
                Some(35),
                &invalid_only_summary(1),
            )
            .unwrap_err();
            assert!(
                matches!(err, OutputError::InputCorrupt(_)),
                "bad path {bad:?} 须 InputCorrupt"
            );
        }
    }
}
