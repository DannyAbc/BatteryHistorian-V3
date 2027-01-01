//! bh-engine（设计 7.2 / 实施文档 §2）
//!
//! R3-06 最小编排：open_path → 生成 StandardRecord → case 写入/封存。
//! M0 样本输出：设备元数据 + 容器元数据 annotation 记录（scan.meta / OpenedSource）
//! 与 checkin 语义记录（R2-02：复用 extract_records 的 records/v1 语义投影）。

use std::collections::BTreeMap;
use std::path::Path;

use bh_domain::entity::EntityKey;
use bh_domain::ids::{RecordKind, SourceId};
use bh_domain::order::CanonicalOrderKey;
use bh_domain::quality::{ParseQuality, Quality, RegisteredReason};
use bh_domain::scope::AggregationScope;
use bh_domain::time::{Clock, SegmentId, TimePoint};
use bh_provenance::derive::{record_id_v1, RecordIdInputs};
use bh_provenance::source::source_id_from_content;
use bh_record::{RecordValue, StandardRecord};
use bh_source::{open_path, ContainerKind, OpenedSource};

pub use bh_source::budget::{DEFAULT_MAX_ENTRIES, MAX_ENTRIES_CEILING};
pub use bh_source::ErrorObject;
pub use bh_source::SourceBudget;
pub use bh_source::SourceError;

pub mod entity;
pub use entity::{build_entity_mapping, RawUidDecl};
pub mod extract;
pub use extract::{
    extract_checkin_records, extract_checkin_records_with_package_metadata, extract_records,
    extract_vendor_extension, ExtractOutcome,
};
pub mod compare;
pub use bh_delta::ComparisonWarning;
pub use compare::{compare_checkin, CompareError, ComparisonReport, ComparisonResultItem};
pub mod powermonitor;
pub use powermonitor::{extract_power_monitor, PowerMonitorOutcome};
pub mod kernel;
pub use kernel::{extract_kernel_trace, KernelTraceOutcome};
pub mod wakeupreason;
pub use wakeupreason::{
    extract_wakeup_reasons, WakeupReasonOutcome, WakeupReasonRow, WAKEUP_REASON_CSV_HEADER,
    WAKEUP_REASON_ORDER_KEY,
};
pub mod timelines;
pub use timelines::{
    extract_activity, extract_broadcasts, extract_dmesg, extract_wearable, ActivityOutcome,
    TimelinesOutcome,
};

/// 引擎错误。
#[derive(Debug)]
pub enum EngineError {
    Source(SourceError),
    Store(bh_store::StoreError),
    /// P29／M4：vendor 扩展摄入错误（精确登记码，CLI exit 2）。
    Vendor(bh_vendor::VendorError),
}

impl EngineError {
    /// 稳定错误码（contracts/error-codes.json）。
    pub fn code(&self) -> &'static str {
        match self {
            EngineError::Source(e) => e.code(),
            EngineError::Store(_) => "INTERNAL",
            EngineError::Vendor(e) => e.code(),
        }
    }
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Source(e) => write!(f, "{e}"),
            EngineError::Store(e) => write!(f, "{e}"),
            EngineError::Vendor(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<SourceError> for EngineError {
    fn from(e: SourceError) -> Self {
        EngineError::Source(e)
    }
}

impl From<bh_store::StoreError> for EngineError {
    fn from(e: bh_store::StoreError) -> Self {
        EngineError::Store(e)
    }
}

/// 一次分析的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisOutcome {
    /// 已发布 case 目录。
    pub case_dir: std::path::PathBuf,
    /// 写入记录数。
    pub record_count: u64,
    /// 主报告来源 ID（内容哈希，十六进制）。
    pub source_id: String,
    /// 能力表达：complete / partial（任一记录 partial 或 checkin 投影 partial
    /// 即整体 partial——同时反映 annotation 与 checkin 投影的 partial，
    /// 与封存 capabilities 的整体 parse 同口径）。
    pub parse: ParseQuality,
}

/// P2-3：废弃蓝牙控制器字段（gble；batterystats.proto v22+ 弃用，投影窗口 11..21）。
/// 这 4 个字段在 v22+ 恒无有效值，raw 有意跳过；不应把整体健康状态拉成异常。
pub const DEPRECATED_GBLE_FIELDS: [&str; 4] = [
    "gble.idle_time_msec",
    "gble.rx_time_msec",
    "gble.tx_0_time_msec",
    "gble.power_mah",
];
/// P2-3：gble 废弃豁免的版本下限（含；版本依据＝proto deprecated 与投影 gate 22+）。
pub const GBLE_DEPRECATED_SINCE_VERSION: i64 = 22;

/// P2-3：字段级版本豁免判定——仅对登记废弃 key 且满足版本条件返回豁免原因；
/// 其他字段/版本一律 None（不吞真实核心异常）。
pub fn deprecated_field_exemption_reason(
    field: &str,
    report_version: Option<i64>,
) -> Option<&'static str> {
    if report_version.is_some_and(|v| v >= GBLE_DEPRECATED_SINCE_VERSION)
        && DEPRECATED_GBLE_FIELDS.contains(&field)
    {
        Some("已废弃字段（gble proto v22+ 弃用），不计入整体健康状态")
    } else {
        None
    }
}

/// P2-3：核心字段状态汇总（排除版本豁免废弃字段后，仅由核心字段决定整体状态）。
pub struct CoreFieldStatus {
    /// 核心字段整体状态（any partial → partial；否则 any unsupported → unsupported）。
    pub core_status: bh_store::CapabilityStatus,
    /// 参与判定的核心条目数。
    pub core_count: usize,
    /// 被豁免废弃字段（field, 原因）；保留单字段说明供明细表标注。
    pub exempted: Vec<(String, &'static str)>,
}

/// P2-3：过滤字段状态列表——返回核心状态＋豁免清单（供 KPI/明细表共用）。
pub fn core_field_status(
    entries: &[bh_store::CapabilityDetailEntryV2],
    report_version: Option<i64>,
) -> CoreFieldStatus {
    let mut exempted = Vec::new();
    let mut any_partial = false;
    let mut any_unsupported = false;
    let mut core_count = 0usize;
    for e in entries {
        if let Some(field) = e.field.as_deref() {
            if let Some(reason) = deprecated_field_exemption_reason(field, report_version) {
                exempted.push((field.to_string(), reason));
                continue;
            }
        }
        core_count += 1;
        match e.layout_status {
            bh_store::CapabilityStatus::Partial => any_partial = true,
            bh_store::CapabilityStatus::Unsupported => any_unsupported = true,
            bh_store::CapabilityStatus::Complete => {}
        }
    }
    let core_status = if any_partial {
        bh_store::CapabilityStatus::Partial
    } else if any_unsupported {
        bh_store::CapabilityStatus::Unsupported
    } else {
        bh_store::CapabilityStatus::Complete
    };
    CoreFieldStatus {
        core_status,
        core_count,
        exempted,
    }
}

/// P2-3：投影 parse 的废弃字段豁免——仅当 Partial 的唯一来源是 v22+ 废弃 gble
/// 的有意跳过（无 package 错误、无映射冲突、无其他/未归因跳过）时回升 Complete；
/// 任一其他降级来源存在则保持 Partial（不放宽真实核心异常）。
pub fn projection_parse_with_deprecated_exemption(outcome: &ExtractOutcome) -> ParseQuality {
    projection_parse_exempted(
        outcome.parse,
        &outcome.stats,
        outcome.package_errors.is_empty(),
        !outcome.entity_mapping.has_conflicts(),
    )
}

fn projection_parse_exempted(
    parse: ParseQuality,
    stats: &bh_checkin::CheckinStats,
    no_package_errors: bool,
    no_mapping_conflicts: bool,
) -> ParseQuality {
    if parse != ParseQuality::Partial || !no_package_errors || !no_mapping_conflicts {
        return parse;
    }
    let gble_exempt = stats
        .report_version
        .is_some_and(|v| v >= GBLE_DEPRECATED_SINCE_VERSION);
    let gble_skipped = stats.per_type.get("gble").map(|s| s.skipped).unwrap_or(0);
    if gble_exempt && gble_skipped > 0 && stats.skipped == gble_skipped {
        ParseQuality::Complete
    } else {
        parse
    }
}

/// 最小分析链：打开输入 → annotation 记录 + checkin 语义投影 → case 构建/封存。
///
/// R2-02 真实纵向链：保留 container.metadata / device.metadata 两条 annotation，
/// 同时复用 `extract_records` 的 records/v1 语义投影，把真实 checkin 语义记录
/// 写入同一个 case（M0 复用现有入口，允许重复读取文本输入）。
/// M1-1：ZIP 容器复用与 TXT 相同的 checkin 投影路径（受控读取主条目）；
/// 无 CHECKIN BATTERYSTATS 段的输入不产出 checkin 记录（不虚构）。
///
/// 致命失败（打开失败、抽取失败、记录校验失败、封存失败）不发布 case。
pub fn analyze(
    input: &Path,
    case_dir: &Path,
    budget: &SourceBudget,
) -> Result<AnalysisOutcome, EngineError> {
    analyze_inner(input, case_dir, budget, None)
}

/// P29／M4（ADR-D6）：analyze＋vendor 扩展旁路摄入（加性入口）。
/// vendor 输入失败 → 致命（不发布 case，登记码 exit 2）；成功 → seal 写
/// vendor-extension.ndjson＋capability-detail vendor 条目；records/v1 投影不动。
pub fn analyze_with_vendor(
    input: &Path,
    case_dir: &Path,
    budget: &SourceBudget,
    vendor_input: &Path,
) -> Result<AnalysisOutcome, EngineError> {
    analyze_inner(input, case_dir, budget, Some(vendor_input))
}

/// P37（Design §3.1）：findings 物化派生器——seal 内以与 manifest 同源的
/// records_sha256 派生 findings/v1 并序列化为 pretty JSON。bh-store 契约无关；
/// 类型/身份校验归 bh-output 读面（reader_findings）。
fn findings_document(
    records: &[StandardRecord],
    records_sha256: &str,
) -> Result<String, bh_store::StoreError> {
    let report = bh_output::derive_findings(records, records_sha256);
    serde_json::to_string_pretty(&report)
        .map_err(|e| bh_store::StoreError::Corrupt(format!("findings serialize: {e}")))
}

fn job_pairs_document(
    input: &Path,
    outcome: &ExtractOutcome,
) -> Result<Option<String>, bh_store::StoreError> {
    if !matches!(outcome.stats.report_version, Some(35 | 36)) {
        return Ok(None);
    }
    let labels = &outcome.entity_mapping.shared_labels;
    let projection = bh_checkin::project_job_pairs(
        &outcome.raw,
        &bh_checkin::ProjectionContext {
            source_id: &outcome.source,
            entry_name: &bh_source::source_display_name(input),
            build_fingerprint: outcome.build_fingerprint.as_deref(),
            session_sdk_version: None,
            shared_uid_labels: if labels.is_empty() {
                None
            } else {
                Some(labels)
            },
        },
    );
    let summary = bh_output::JobPairsSummary {
        paired: projection.paired as u64,
        scheduled_only: projection.scheduled_only as u64,
        completion_only: projection.completion_only as u64,
        invalid_only: projection.invalid_only as u64,
        merged_groups: projection.merged_groups as u64,
        dropped_completion_groups: projection.dropped_completion_groups as u64,
    };
    let mut view = bh_output::build_job_pairs_view(
        &projection.records,
        &projection.job_paths,
        &outcome.source_id,
        outcome.stats.report_version,
        &summary,
    )
    .map_err(|e| bh_store::StoreError::Corrupt(format!("job-pairs view: {e}")))?;
    view.source_mode = "case".to_string();
    let json = serde_json::to_string_pretty(&view)
        .map_err(|e| bh_store::StoreError::Corrupt(format!("job-pairs serialize: {e}")))?;
    Ok(Some(json))
}

fn analyze_inner(
    input: &Path,
    case_dir: &Path,
    budget: &SourceBudget,
    vendor_input: Option<&Path>,
) -> Result<AnalysisOutcome, EngineError> {
    let opened = match open_path(input, budget) {
        Ok(opened) => Some(opened),
        Err(SourceError::UnsupportedFormat { .. } | SourceError::InputLimit { .. }) => None,
        Err(e) => return Err(e.into()),
    };
    let source_id = match &opened {
        Some(opened) => source_id_from_content(&opened.scan.sha256),
        None => crate::extract_checkin_records_with_package_metadata(input, budget)?.source,
    };
    let mut records = match &opened {
        Some(opened) => annotation_records(opened, &source_id),
        None => Vec::new(),
    };

    // checkin 语义投影（records/v1 同口径）：与 annotation 同批原子写入
    let mut checkin_projection: Option<ParseQuality> = None;
    let mut capability_observations = None;
    let mut persisted_job_pairs = None;
    match crate::extract_checkin_records_with_package_metadata(input, budget) {
        Ok(outcome) => {
            // 来源 ID 一致性：checkin 投影必须与 annotation 同源
            if outcome.source_id != source_id.to_hex()
                || outcome
                    .envelope
                    .records
                    .iter()
                    .any(|r| r.order_key.source_id != source_id)
            {
                return Err(EngineError::Store(bh_store::StoreError::InvalidRecord(
                    "checkin projection source_id mismatch with container source_id".to_string(),
                )));
            }
            checkin_projection = Some(projection_parse_with_deprecated_exemption(&outcome));
            persisted_job_pairs = job_pairs_document(input, &outcome)?;
            capability_observations = Some(
                bh_checkin::projection_coverage(&outcome.raw, &outcome.envelope.records)
                    .into_iter()
                    .map(|(category, c)| {
                        (
                            category,
                            bh_store::ProjectionObservation::from_counts(
                                c.raw_count,
                                c.emitted_count,
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>(),
            );
            records.extend(outcome.envelope.records);
        }
        // 无 checkin 语义可投影（无 CHECKIN BATTERYSTATS 段）：
        // 仅 annotation，不虚构记录；其余错误为致命失败
        Err(EngineError::Source(SourceError::UnsupportedFormat { .. })) => {}
        Err(e) => return Err(e),
    }

    let mut builder = bh_store::CaseBuilder::new(case_dir)?;
    // 投影 parse 传入封存：checkin 投影 partial → capabilities 的 checkin.records
    // 项与整体 parse 降级 partial（summary 删除原输入后仍读到同一状态）
    builder.set_checkin_projection_parse(checkin_projection);
    if let Some(observations) = capability_observations {
        builder.set_capability_observations(observations);
    }
    // P37（Design §3.1）：findings 物化——seal 写 findings.json（analyze/analyze_with_vendor 共用）。
    builder.set_findings_deriver(Some(findings_document));
    builder.set_job_pairs_document(persisted_job_pairs);
    // P29／M4：vendor 旁路摄入（fail-fast：失败取消构建，不发布 case）。
    if let Some(vp) = vendor_input {
        let ingest = match extract_vendor_extension(vp, budget) {
            Ok(i) => i,
            Err(e) => {
                let _ = builder.cancel();
                return Err(e);
            }
        };
        builder.set_vendor_extension(Some(ingest));
    }
    let result = builder.insert_batch(&records);
    if let Err(e) = result {
        // 构建失败：清理临时目录，不发布 case
        let _ = builder.cancel();
        return Err(e.into());
    }
    // record_count = 实际写入数（store 暂存计数，与封存 manifest 同源）
    let record_count = builder.count()?;
    let sealed = builder.seal()?;

    // 整体 parse 同时反映 annotation 与 checkin 投影的 partial
    //（与封存 capabilities 的整体 parse 同口径）
    let parse = if records
        .iter()
        .any(|r| r.quality.parse() == ParseQuality::Partial)
        || checkin_projection == Some(ParseQuality::Partial)
    {
        ParseQuality::Partial
    } else {
        ParseQuality::Complete
    };

    Ok(AnalysisOutcome {
        case_dir: sealed.path().to_path_buf(),
        record_count,
        source_id: source_id.to_hex(),
        parse,
    })
}

/// 从已打开来源生成 M0 样本 annotation 记录：
/// `container.metadata`（容器索引摘要）与 `device.metadata`（scan.meta 设备字段）。
pub fn annotation_records(opened: &OpenedSource, source_id: &SourceId) -> Vec<StandardRecord> {
    vec![
        container_meta_record(opened, source_id),
        device_meta_record(opened, source_id),
    ]
}

fn container_meta_record(opened: &OpenedSource, source_id: &SourceId) -> StandardRecord {
    let main_entry = opened.entries[opened.main_index].name.clone();
    let mut values: BTreeMap<String, RecordValue> = BTreeMap::new();
    values.insert(
        "container_kind".into(),
        RecordValue::Str(
            match opened.container_kind {
                ContainerKind::Text => "text",
                ContainerKind::Zip => "zip",
            }
            .to_string(),
        ),
    );
    values.insert("main_entry".into(), RecordValue::Str(main_entry));
    values.insert(
        "entry_count".into(),
        RecordValue::Int(opened.entries.len() as i64),
    );
    values.insert(
        "container_sha256".into(),
        RecordValue::Str(hex32(&opened.container_sha256)),
    );
    make_annotation(
        opened,
        source_id,
        "container.metadata",
        values,
        Quality::measured(),
    )
    .build()
}

fn device_meta_record(opened: &OpenedSource, source_id: &SourceId) -> StandardRecord {
    let meta = &opened.scan.meta;
    let mut values: BTreeMap<String, RecordValue> = BTreeMap::new();
    let mut present = 0u32;
    let mut semantic: Vec<(String, String)> = Vec::new();

    let mut put = |name: &str, v: Option<RecordValue>, raw: Option<String>| match (v, raw) {
        (Some(v), Some(raw)) => {
            present += 1;
            semantic.push((name.to_string(), raw));
            values.insert(name.to_string(), v);
        }
        _ => {
            values.insert(name.to_string(), RecordValue::Missing);
        }
    };

    put(
        "device_id",
        meta.device_id.clone().map(RecordValue::Str),
        meta.device_id.clone(),
    );
    put(
        "sdk_version",
        meta.sdk_version.map(|v| RecordValue::Int(v as i64)),
        meta.sdk_version.map(|v| v.to_string()),
    );
    put(
        "build_fingerprint",
        meta.build_fingerprint.clone().map(RecordValue::Str),
        meta.build_fingerprint.clone(),
    );
    put(
        "model_name",
        meta.model_name.clone().map(RecordValue::Str),
        meta.model_name.clone(),
    );

    let quality = if present == 4 {
        Quality::measured()
    } else {
        Quality::partial(RegisteredReason::PartialData)
    };
    make_annotation(opened, source_id, "device.metadata", values, quality).with_semantic(semantic)
}

/// annotation 记录构造：身份由来源、入口名、类别、指标名、scope 与语义字段派生。
fn make_annotation<'a>(
    opened: &'a OpenedSource,
    source_id: &'a SourceId,
    metric_name: &'a str,
    values: BTreeMap<String, RecordValue>,
    quality: Quality,
) -> AnnotationBuilder<'a> {
    AnnotationBuilder {
        opened,
        source_id,
        metric_name: metric_name.to_string(),
        values,
        quality,
        semantic: Vec::new(),
    }
}

struct AnnotationBuilder<'a> {
    opened: &'a OpenedSource,
    source_id: &'a SourceId,
    metric_name: String,
    values: BTreeMap<String, RecordValue>,
    quality: Quality,
    semantic: Vec<(String, String)>,
}

impl AnnotationBuilder<'_> {
    fn with_semantic(mut self, semantic: Vec<(String, String)>) -> StandardRecord {
        self.semantic = semantic;
        self.build()
    }

    fn build(self) -> StandardRecord {
        let scope = AggregationScope::since_charged();
        let semantic_refs: Vec<(&str, &str)> = self
            .semantic
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let record_id = record_id_v1(&RecordIdInputs {
            source_id: self.source_id,
            entry_name: Some(&self.opened.entries[self.opened.main_index].name),
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Annotation,
            entity_key: "",
            metric_name: &self.metric_name,
            scope_key: &scope.scope_key(),
            semantic: &semantic_refs,
        });

        let time = self.opened.scan.meta.dumpstate_utc_us.map(|us| {
            TimePoint::new(
                Clock::WallClock,
                us,
                SegmentId(1),
                self.opened.scan.meta.dumpstate_quality,
            )
        });

        StandardRecord {
            id: record_id,
            order_key: CanonicalOrderKey {
                clock: Clock::WallClock,
                segment_id: SegmentId(1),
                optional_time: self.opened.scan.meta.dumpstate_utc_us,
                entity_key: EntityKey(String::new()),
                record_kind: RecordKind::Annotation,
                metric_name: self.metric_name,
                scope_key: scope.scope_key(),
                source_id: *self.source_id,
                record_id,
            },
            scope,
            time,
            values: self.values,
            quality: self.quality,
            warnings: Vec::new(),
        }
    }
}

fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/bugreport/synthetic-minimal.txt"
    );

    /// 缺 device_id / sdk / model 行的变体：仍为合法 bugreport，但设备元数据 partial。
    const PARTIAL_FIXTURE: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,21,21,21\n\
------ SECTION DUMPSYS (batterystats) ------\n\
x\n";

    fn temp_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "bh-engine-test-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn full_chain_on_fixture() {
        let work = temp_dir("full");
        std::fs::create_dir_all(&work).unwrap();
        let input = work.join("bugreport.txt");
        std::fs::copy(FIXTURE, &input).unwrap();
        let case_dir = work.join("case");

        let outcome = analyze(&input, &case_dir, &SourceBudget::default()).unwrap();
        // R2-02：2 条 annotation + checkin 语义投影（与 extract_records 记录数一致 +2）
        let extracted =
            extract_records(std::path::Path::new(FIXTURE), &SourceBudget::default()).unwrap();
        assert_eq!(
            outcome.record_count,
            extracted.envelope.records.len() as u64 + 2
        );
        assert_eq!(outcome.source_id, extracted.source_id, "来源 ID 必须一致");
        assert_eq!(outcome.parse, ParseQuality::Complete);
        assert!(case_dir.exists());

        // 移除原文件后的只读查询
        std::fs::remove_file(&input).unwrap();
        let reader = bh_store::CaseReader::open(&case_dir).unwrap();
        assert_eq!(reader.count().unwrap(), 9);
        let all = reader.scan_range(None, None).unwrap();
        let metrics: Vec<&str> = all
            .iter()
            .map(|r| r.order_key.metric_name.as_str())
            .collect();
        assert_eq!(
            metrics,
            vec![
                // checkin 语义投影（records/v1，规范排序键序）
                "battery.discharge",
                "battery.time",
                "power.use.app",
                "checkin.meta",
                "app.user_activity.button",
                "app.user_activity.other",
                "app.user_activity.touch",
                // annotation
                "container.metadata",
                "device.metadata",
            ],
            "checkin 语义记录必须与 annotation 一起写入同一 case"
        );

        // 记录内容：设备元数据字段齐备
        let device = all
            .iter()
            .find(|r| r.order_key.metric_name == "device.metadata")
            .unwrap();
        assert_eq!(
            device.values.get("build_fingerprint"),
            Some(&RecordValue::Str(
                "google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys".into()
            ))
        );
        assert_eq!(
            device.values.get("sdk_version"),
            Some(&RecordValue::Int(23))
        );
        assert_eq!(device.quality, Quality::measured());
        // dumpstate 时间已解析（Asia/Shanghai +08:00）
        assert_eq!(device.order_key.optional_time, Some(1_432_813_827_000_000));

        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn repeated_runs_are_deterministic() {
        let work = temp_dir("det");
        std::fs::create_dir_all(&work).unwrap();
        let case_a = work.join("case-a");
        let case_b = work.join("case-b");
        analyze(
            std::path::Path::new(FIXTURE),
            &case_a,
            &SourceBudget::default(),
        )
        .unwrap();
        analyze(
            std::path::Path::new(FIXTURE),
            &case_b,
            &SourceBudget::default(),
        )
        .unwrap();
        for file in ["records.jsonl", "manifest.json", "capabilities.json"] {
            let a = std::fs::read_to_string(case_a.join(file)).unwrap();
            let b = std::fs::read_to_string(case_b.join(file)).unwrap();
            assert_eq!(a, b, "重复运行 {file} 字节必须一致");
        }
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn partial_meta_expresses_partial_capability() {
        use bh_store::{CapabilityStatus, CaseCapabilities};
        let work = temp_dir("partial");
        std::fs::create_dir_all(&work).unwrap();
        let input = work.join("partial.txt");
        std::fs::write(&input, PARTIAL_FIXTURE).unwrap();
        let case_dir = work.join("case");

        let outcome = analyze(&input, &case_dir, &SourceBudget::default()).unwrap();
        assert_eq!(outcome.parse, ParseQuality::Partial);
        assert_eq!(
            outcome.record_count, 4,
            "2 条 annotation + checkin.meta + power.use.app（恒定 APP 汇总）"
        );

        let reader = bh_store::CaseReader::open(&case_dir).unwrap();
        let all = reader.scan_range(None, None).unwrap();
        let device = all
            .iter()
            .find(|r| r.order_key.metric_name == "device.metadata")
            .cloned()
            .unwrap();
        assert_eq!(
            device.quality,
            Quality::partial(RegisteredReason::PartialData)
        );
        assert_eq!(device.values.get("device_id"), Some(&RecordValue::Missing));
        assert_eq!(device.values.get("model_name"), Some(&RecordValue::Missing));
        // 缺失字段不参与身份派生，但记录仍确定性生成
        assert!(device.validate().is_ok());
        assert!(
            all.iter()
                .any(|r| r.order_key.metric_name == "checkin.meta"),
            "checkin 语义记录必须写入 case"
        );

        // M0-2：capabilities.json 按实际记录派生（任一对应记录 partial → 该项/整体 partial）
        let caps: CaseCapabilities = serde_json::from_str(
            &std::fs::read_to_string(case_dir.join("capabilities.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(caps.parse, CapabilityStatus::Partial);
        let items: Vec<(&str, CapabilityStatus)> = caps
            .capabilities
            .iter()
            .map(|e| (e.name.as_str(), e.status))
            .collect();
        assert_eq!(
            items,
            vec![
                ("checkin.records", CapabilityStatus::Complete),
                ("container.metadata", CapabilityStatus::Complete),
                ("device.metadata", CapabilityStatus::Partial),
            ]
        );

        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn fatal_failure_does_not_publish_case() {
        let work = temp_dir("fatal");
        std::fs::create_dir_all(&work).unwrap();
        let bad = work.join("bad.txt");
        std::fs::write(&bad, b"not a bug report\n").unwrap();
        let case_dir = work.join("case");
        assert!(analyze(&bad, &case_dir, &SourceBudget::default()).is_err());
        assert!(!case_dir.exists(), "致命失败不得发布 case");
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn cli_json_passes_contract_schema() {
        // 验收：summary 输出（Envelope JSON）通过签入 schema 校验。
        let work = temp_dir("schema");
        std::fs::create_dir_all(&work).unwrap();
        let case_dir = work.join("case");
        analyze(
            std::path::Path::new(FIXTURE),
            &case_dir,
            &SourceBudget::default(),
        )
        .unwrap();

        let reader = bh_store::CaseReader::open(&case_dir).unwrap();
        let records: Vec<_> = reader.scan_range(None, None).unwrap().to_vec();
        let envelope = bh_record::Envelope::new(outcome_envelope_id(&case_dir), records);
        envelope.validate().unwrap();
        let json = envelope.to_json().unwrap();
        let back = bh_record::Envelope::from_json(&json).unwrap();
        assert_eq!(back, envelope, "契约 JSON 往返一致");

        std::fs::remove_dir_all(&work).unwrap();
    }

    fn outcome_envelope_id(case_dir: &Path) -> String {
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(case_dir.join("manifest.json")).unwrap())
                .unwrap();
        manifest["records_sha256"].as_str().unwrap().to_string()
    }

    /// R2-02 真实纵向链（默认测试）：已入库真实脱敏 fixture mate40p-a12。
    /// 复制到临时目录 → analyze → 删除复制输入 → CaseReader 只读重开 →
    /// 断言真实 checkin 语义记录、记录数 = extract_records+2、合法 Envelope 查询输出。
    #[test]
    fn real_fixture_checkin_vertical_chain() {
        const MATE40P: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testdata/bugreport/mate40p-a12.checkin.scrubbed.txt"
        );
        let work = temp_dir("mate40p");
        std::fs::create_dir_all(&work).unwrap();
        let input = work.join("mate40p-a12.checkin.scrubbed.txt");
        std::fs::copy(MATE40P, &input).unwrap();
        let case_dir = work.join("case");

        let outcome = analyze(&input, &case_dir, &SourceBudget::default()).unwrap();
        // 记录数与 extract_records+2 一致（2 条 annotation + checkin 语义投影）
        let extracted =
            extract_records(std::path::Path::new(MATE40P), &SourceBudget::default()).unwrap();
        assert_eq!(
            outcome.record_count,
            extracted.envelope.records.len() as u64 + 2,
            "record_count 必须等于实际写入数（extract_records+2）"
        );
        assert_eq!(outcome.source_id, extracted.source_id, "来源 ID 必须一致");
        // 整体 parse 同时反映 annotation 与 checkin 投影的 partial（真实 fixture 跳过行 > 0）
        assert_eq!(extracted.parse, ParseQuality::Partial);
        assert_eq!(outcome.parse, ParseQuality::Partial);

        // 删除复制输入后只读重开
        std::fs::remove_file(&input).unwrap();
        let reader = bh_store::CaseReader::open(&case_dir).unwrap();
        assert_eq!(reader.count().unwrap(), outcome.record_count);
        let all = reader.scan_range(None, None).unwrap();
        let metrics: Vec<&str> = all
            .iter()
            .map(|r| r.order_key.metric_name.as_str())
            .collect();
        for name in [
            "container.metadata",
            "device.metadata",
            "checkin.meta",
            "battery.time",
            "power.use.app",
        ] {
            assert!(metrics.contains(&name), "缺少实际语义记录 {name}");
        }
        assert!(metrics.len() > 2, "不得只有 metadata");

        // 再次构造合法 Envelope 查询输出（summary 同口径）
        let envelope = bh_record::Envelope::new(outcome_envelope_id(&case_dir), all.to_vec());
        envelope.validate().unwrap();
        let json = envelope.to_json().unwrap();
        let back = bh_record::Envelope::from_json(&json).unwrap();
        assert_eq!(back, envelope, "case 查询输出必须可构造合法 Envelope");

        // 封存 capabilities 与 analyze 整体 parse 一致（summary --fail-on-partial 同源）
        assert_eq!(
            reader.capabilities().parse,
            bh_store::CapabilityStatus::Partial
        );
        let checkin_item = reader
            .capabilities()
            .capabilities
            .iter()
            .find(|e| e.name == "checkin.records")
            .expect("mate40p 必须有 checkin.records 能力项");
        assert_eq!(
            checkin_item.status,
            bh_store::CapabilityStatus::Partial,
            "真实 fixture 跳过行 > 0 → checkin.records 项 partial"
        );

        std::fs::remove_dir_all(&work).unwrap();
    }

    /// 设备元数据齐备但 checkin 含未登记行（zzz）：记录全部 complete，
    /// 整体 parse 仍必须反映 checkin 投影的 partial。
    const CHECKIN_SKIP_FIXTURE: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
[persist.sys.timezone]: [Asia/Shanghai]\n\
[ro.build.version.sdk]: [23]\n\
[ro.product.model]: [Nexus 5]\n\
DeviceID: 123456789012345\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,21,21,21\n\
9,0,l,zzz,1,2,3\n\
------ SECTION DUMPSYS (batterystats) ------\n\
x\n";

    #[test]
    fn checkin_projection_partial_reflects_in_outcome() {
        let work = temp_dir("ckpartial");
        std::fs::create_dir_all(&work).unwrap();
        let input = work.join("skip.txt");
        std::fs::write(&input, CHECKIN_SKIP_FIXTURE).unwrap();
        let case_dir = work.join("case");

        let extracted = extract_records(&input, &SourceBudget::default()).unwrap();
        assert_eq!(
            extracted.parse,
            ParseQuality::Partial,
            "跳过行 > 0 时 checkin 投影为 partial"
        );

        let outcome = analyze(&input, &case_dir, &SourceBudget::default()).unwrap();
        assert_eq!(
            outcome.parse,
            ParseQuality::Partial,
            "整体 parse 必须反映 checkin 投影的 partial"
        );

        // 所有记录本身 complete——partial 只可能来自 checkin 投影
        let reader = bh_store::CaseReader::open(&case_dir).unwrap();
        let all = reader.scan_range(None, None).unwrap();
        assert!(
            all.iter()
                .all(|r| r.quality.parse() == ParseQuality::Complete),
            "本场景记录全部 complete"
        );

        // 返修：记录全部 complete 时，封存 capabilities 的 checkin.records 与
        // 整体仍必须 partial（降级 case 完整记录部分解析；summary 删除原输入后同状态）
        let caps = reader.capabilities();
        assert_eq!(caps.parse, bh_store::CapabilityStatus::Partial);
        let items: Vec<(&str, bh_store::CapabilityStatus)> = caps
            .capabilities
            .iter()
            .map(|e| (e.name.as_str(), e.status))
            .collect();
        assert_eq!(
            items,
            vec![
                ("checkin.records", bh_store::CapabilityStatus::Partial),
                ("container.metadata", bh_store::CapabilityStatus::Complete),
                ("device.metadata", bh_store::CapabilityStatus::Complete),
            ],
            "checkin 投影 partial → checkin.records 项与整体 partial"
        );

        std::fs::remove_dir_all(&work).unwrap();
    }

    /// M1-1 ZIP 纵向链（默认测试）：显式 main 声明 ZIP analyze → case →
    /// 删除原 ZIP → CaseReader 只读重开；record_count = extract 记录数 + 2
    /// 且 source_id 一致（主报告内容哈希），checkin 投影与 container/device
    /// annotation 原子写入同一 case。
    #[test]
    fn zip_full_chain_readonly_reopen() {
        let work = temp_dir("zipchain");
        std::fs::create_dir_all(&work).unwrap();
        let content = std::fs::read(FIXTURE).unwrap();
        let zip_path = work.join("bugreport.zip");
        {
            use std::io::Write;
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts: zip::write::SimpleFileOptions = Default::default();
            writer.start_file("main-entry.txt", opts).unwrap();
            writer.write_all(b"synthetic-minimal.txt\n").unwrap();
            writer.start_file("synthetic-minimal.txt", opts).unwrap();
            writer.write_all(&content).unwrap();
            writer.finish().unwrap();
        }
        let case_dir = work.join("case");

        let outcome = analyze(&zip_path, &case_dir, &SourceBudget::default()).unwrap();
        let extracted = extract_records(&zip_path, &SourceBudget::default()).unwrap();
        assert_eq!(
            outcome.record_count,
            extracted.envelope.records.len() as u64 + 2,
            "record_count = extract 记录数 + 2（annotation 与 checkin 投影原子写入）"
        );
        assert_eq!(outcome.source_id, extracted.source_id, "来源 ID 必须一致");
        assert_eq!(outcome.parse, ParseQuality::Complete);

        // 删除原 ZIP 后只读重开
        std::fs::remove_file(&zip_path).unwrap();
        let reader = bh_store::CaseReader::open(&case_dir).unwrap();
        assert_eq!(reader.count().unwrap(), outcome.record_count);
        let all = reader.scan_range(None, None).unwrap();
        let metrics: Vec<&str> = all
            .iter()
            .map(|r| r.order_key.metric_name.as_str())
            .collect();
        for name in ["container.metadata", "device.metadata", "checkin.meta"] {
            assert!(metrics.contains(&name), "缺少记录 {name}");
        }

        std::fs::remove_dir_all(&work).unwrap();
    }

    // ── P37：findings 物化 ──

    #[test]
    fn analyze_materializes_findings_with_manifest_identity() {
        let work = temp_dir("findings-mat");
        std::fs::create_dir_all(&work).unwrap();
        let input = work.join("bugreport.txt");
        std::fs::copy(FIXTURE, &input).unwrap();
        let case_dir = work.join("case");
        analyze(&input, &case_dir, &SourceBudget::default()).unwrap();

        let doc = std::fs::read_to_string(case_dir.join(bh_store::FINDINGS_FILE)).unwrap();
        let report: bh_output::FindingsReport = serde_json::from_str(&doc).unwrap();
        let manifest: bh_store::CaseManifest =
            serde_json::from_str(&std::fs::read_to_string(case_dir.join("manifest.json")).unwrap())
                .unwrap();
        assert_eq!(report.schema_version, bh_output::FINDINGS_SCHEMA_VERSION);
        assert_eq!(report.case.records_sha256, manifest.records_sha256);
        assert_eq!(report.case.record_count, manifest.record_count);
        // 物化不改语义：与读时派生值一致。
        let reader = bh_store::CaseReader::open(&case_dir).unwrap();
        assert_eq!(
            report,
            bh_output::derive_findings(reader.records(), reader.records_sha256())
        );
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn analyze_findings_materialization_is_deterministic() {
        let work = temp_dir("findings-det");
        std::fs::create_dir_all(&work).unwrap();
        let input = work.join("bugreport.txt");
        std::fs::copy(FIXTURE, &input).unwrap();
        let case_a = work.join("case-a");
        let case_b = work.join("case-b");
        analyze(&input, &case_a, &SourceBudget::default()).unwrap();
        analyze(&input, &case_b, &SourceBudget::default()).unwrap();
        assert_eq!(
            std::fs::read(case_a.join(bh_store::FINDINGS_FILE)).unwrap(),
            std::fs::read(case_b.join(bh_store::FINDINGS_FILE)).unwrap(),
            "findings.json 必须逐字节确定性"
        );
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn v36_case_seals_projection_observations_and_usable_findings_inputs() {
        let work = temp_dir("v36-capability-observation");
        std::fs::create_dir_all(&work).unwrap();
        let input = work.join("bugreport.txt");
        std::fs::write(
            &input,
            "== dumpstate: 2026-01-02 01:00:00\n\
             Build fingerprint: 'google/test/test:16/ABC/1:user/release-keys'\n\
             ------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
             9,0,i,vers,36,216,X,Y\n\
             9,0,l,bt,0,7200000,1000,7200000,1000,1767315600000,3600000,500\n\
             9,10001,l,wl,nm,1,f,2,3,4,5,6,p,7,8,9,10,11,bp,12,13,14,15,16,w,17,18,19,20\n\
             9,0,l,kwl,core,100,2,3,4\n\
             9,0,l,dsd,1000,90,s-,p-,i-\n\
             9,0,l,dsd,2000,80,s-,p-,i-\n\
             ------ SECTION DUMPSYS ------\n",
        )
        .unwrap();
        let case = work.join("case");
        analyze(&input, &case, &SourceBudget::default()).unwrap();
        let reader = bh_store::CaseReader::open(&case).unwrap();
        let detail = reader.capability_detail_v2().expect("v2 capability detail");
        let wl = detail
            .entries
            .iter()
            .find(|e| e.field.as_deref() == Some("wl"))
            .unwrap();
        let projection = wl.projection.as_ref().unwrap();
        assert_eq!(projection.raw_count, Some(1));
        assert_eq!(projection.emitted_count, Some(1));
        assert_eq!(projection.status, bh_store::ProjectionStatus::Complete);
        let findings = bh_output::derive_findings(reader.records(), reader.records_sha256());
        assert!(!findings.skipped.iter().any(|s| {
            s.rule_id == bh_output::history_findings::RULE_B2_KWL
                && s.detail == "metric app.wakelock absent"
        }));
        assert!(!findings.skipped.iter().any(|s| {
            s.rule_id == "A-KWL-LONG" && s.detail == "metric system.kernel_wakelock absent"
        }));
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn deprecated_bluetooth_fields_exempted_from_core_status() {
        let mk =
            |field: &str, status: bh_store::CapabilityStatus| bh_store::CapabilityDetailEntryV2 {
                name: "checkin.records".into(),
                layout_status: status,
                report_version: Some(36),
                compat_profile: bh_store::CompatProfile::AospCurrent,
                field: Some(field.into()),
                reason_code: None,
                evidence: bh_store::CapabilityEvidence::Unverified,
                projection: None,
            };
        let mut entries: Vec<_> = DEPRECATED_GBLE_FIELDS
            .iter()
            .map(|f| mk(f, bh_store::CapabilityStatus::Unsupported))
            .collect();
        entries.push(mk("bt", bh_store::CapabilityStatus::Complete));
        // 反例修复：仅 4 个废弃蓝牙字段异常 → 整体不再异常。
        let core = core_field_status(&entries, Some(36));
        assert_eq!(core.core_status, bh_store::CapabilityStatus::Complete);
        assert_eq!(core.exempted.len(), 4);
        assert_eq!(core.core_count, 1);
        // 正例：任一核心字段异常 → 整体仍异常且核心计数正确。
        entries.push(mk("bt.some_field", bh_store::CapabilityStatus::Unsupported));
        let core2 = core_field_status(&entries, Some(36));
        assert_eq!(core2.core_status, bh_store::CapabilityStatus::Unsupported);
        assert_eq!(core2.core_count, 2);
        // 版本条件：v21 不豁免（废弃自 v22 起）。
        let core3 = core_field_status(&entries, Some(21));
        assert_eq!(core3.core_status, bh_store::CapabilityStatus::Unsupported);
        assert!(core3.exempted.is_empty());
    }

    #[test]
    fn projection_partial_only_from_deprecated_gble_is_exempted() {
        let mut stats = bh_checkin::CheckinStats::default();
        stats.report_version = Some(36);
        stats.skipped = 1;
        stats.per_type.insert(
            "gble".into(),
            bh_checkin::TypeStat {
                lines: 1,
                records: 0,
                skipped: 1,
            },
        );
        assert_eq!(
            projection_parse_exempted(ParseQuality::Partial, &stats, true, true),
            ParseQuality::Complete
        );
        // 其他类别跳过存在 → 保持 Partial。
        stats.skipped = 2;
        stats.per_type.insert(
            "zzz".into(),
            bh_checkin::TypeStat {
                lines: 1,
                records: 0,
                skipped: 1,
            },
        );
        assert_eq!(
            projection_parse_exempted(ParseQuality::Partial, &stats, true, true),
            ParseQuality::Partial
        );
        // package 错误 / 映射冲突 → 保持 Partial。
        stats.per_type.remove("zzz");
        stats.skipped = 1;
        assert_eq!(
            projection_parse_exempted(ParseQuality::Partial, &stats, false, true),
            ParseQuality::Partial
        );
        assert_eq!(
            projection_parse_exempted(ParseQuality::Partial, &stats, true, false),
            ParseQuality::Partial
        );
        // v21 不豁免；Complete 不变。
        stats.report_version = Some(21);
        assert_eq!(
            projection_parse_exempted(ParseQuality::Partial, &stats, true, true),
            ParseQuality::Partial
        );
        assert_eq!(
            projection_parse_exempted(ParseQuality::Complete, &stats, true, true),
            ParseQuality::Complete
        );
    }
}
