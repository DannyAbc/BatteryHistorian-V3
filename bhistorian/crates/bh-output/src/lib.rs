//! bh-output（设计 §3.3 / §7.2 / §10）——M1-9 输出契约。
//!
//! 四个 CLI 命令共用的输出类型与只读逻辑：
//! - `validate`：只读校验已封存 case，输出结构化检查明细（不修改 case）；
//! - `evidence`：按 record_id 或 metric_name 从规范记录反查证据（tile 不是证据来源）；
//! - `diff`：两个 case 的规范记录差分，结果按 record_id 字典序；
//! - `export --format ndjson`：**流式**逐行导出，不把整个结果载入内存。
//!
//! 实现红线：所有 JSON 含 `schema_version`；输出不含当前时间、随机 ID、
//! 机器绝对路径或未定义顺序；错误复用 contracts/error-codes.json 已登记码。

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

use bh_domain::ids::{Id32, RecordId};
use bh_record::json::StandardRecordDto;
use bh_record::StandardRecord;
use bh_store::{CaseCapabilities, CaseManifest, CaseReader, StoreError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const VALIDATION_SCHEMA_VERSION: &str = "validation-report/v1";
pub const EVIDENCE_SCHEMA_VERSION: &str = "evidence-frame/v1";
pub const DIFF_SCHEMA_VERSION: &str = "diff-report/v1";
pub const NDJSON_SCHEMA_VERSION: &str = "ndjson-record/v1";
pub const EXPORT_SCHEMA_VERSION: &str = "export-manifest/v1";
pub const DEFAULT_EVIDENCE_LIMIT: u32 = 50;
pub const MAX_EVIDENCE_LIMIT: u32 = 10_000;
pub const NDJSON_FILE: &str = "records.ndjson";
pub const EXPORT_MANIFEST_FILE: &str = "export.json";

macro_rules! version_schema {
    ($fn_name:ident, $value:expr, $desc:expr) => {
        fn $fn_name(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
            use schemars::schema::{InstanceType, Metadata, SchemaObject};
            SchemaObject {
                instance_type: Some(InstanceType::String.into()),
                enum_values: Some(vec![serde_json::Value::String($value.to_string())]),
                metadata: Some(Box::new(Metadata {
                    description: Some($desc.to_string()),
                    ..Default::default()
                })),
                ..Default::default()
            }
            .into()
        }
    };
}

version_schema!(
    validation_version_schema,
    VALIDATION_SCHEMA_VERSION,
    "必须为 validation-report/v1。"
);
version_schema!(
    evidence_version_schema,
    EVIDENCE_SCHEMA_VERSION,
    "必须为 evidence-frame/v1。"
);
version_schema!(
    diff_version_schema,
    DIFF_SCHEMA_VERSION,
    "必须为 diff-report/v1。"
);
version_schema!(
    ndjson_version_schema,
    NDJSON_SCHEMA_VERSION,
    "必须为 ndjson-record/v1。"
);
version_schema!(
    export_version_schema,
    EXPORT_SCHEMA_VERSION,
    "必须为 export-manifest/v1。"
);

pub mod aggregated_wakelock;
pub mod ai_context;
pub mod attribution;
pub mod bh_app_stats;
pub mod bh_checkin_model;
pub mod bh_history_stats;
pub mod bh_report_model;
pub mod bh_system_stats;
pub mod cpu_frequency;
pub mod drain_rule;
mod estimated_power_text;
pub mod fgs_wmct;
pub mod findings;
pub mod format_value;
pub mod history_findings;
pub mod history_findings_view;
pub mod history_lock_facts;
pub mod history_timeline;
pub mod jbc_diagnostics;
pub mod jbc_diagnostics_view;
pub mod job_pairs;
pub mod power_html;
pub mod power_insights;
pub mod power_use;
pub mod power_window;
pub mod report;
pub mod report_overview;
pub(crate) mod report_v2;
pub(crate) mod report_v2_i18n;
pub(crate) mod report_v2_panels;
pub mod rule_config;
pub mod svg_charts;
pub(crate) mod vendor_r4;
pub use aggregated_wakelock::{
    build_awl_view, flatten_awl_record, select_awl_ai, AggregatedWakelockView,
    AiContextAggregatedWakelock, AwlRow, AWL_AI_LIMIT, AWL_FACE, AWL_HTML_LIMIT, AWL_METRIC,
    AWL_NOTE, AWL_SOURCE_MODE,
};
pub use ai_context::{
    apply_vendor_current_audit, build_ai_context, build_ai_context_with_job_pairs,
    build_ai_context_with_views, build_ai_context_with_views_and_job_limit,
    build_ai_context_with_views_and_job_limit_and_vendor_window, AiContext, AI_CONTEXT_MAX_BYTES,
    AI_CONTEXT_SCHEMA_VERSION,
};
pub use attribution::{
    build_attribution, AppAttribution, AttributionReport, BucketInfo, BucketingInfo, Conservation,
    MetricAttribution, SnapshotInfo, WindowInfo, ATTRIBUTION_BUCKET_US, ATTRIBUTION_SCHEMA_VERSION,
    ATTRIBUTION_TOP_DEFAULT, ATTRIBUTION_TOP_MAX,
};
pub use cpu_frequency::{
    build_ctf_view, build_gcf_view, flatten_ctf_record, flatten_gcf_record, select_ctf_ai,
    select_gcf_ai, AiContextCtf, AiContextGcf, CtfCpuFrequencyView, CtfFrequencyRow,
    GcfCpuFrequencyView, GcfFrequencyRow, CPU_FREQUENCY_FACE, CPU_FREQUENCY_SOURCE_MODE,
    CTF_AI_LIMIT, CTF_HTML_LIMIT, CTF_METRIC, CTF_NOTE, GCF_AI_LIMIT, GCF_HTML_LIMIT, GCF_METRIC,
    GCF_NOTE,
};
pub use drain_rule::{
    DrainEvidence, DrainFinding, DrainObservation, DrainReport, DrainRuleDecl, DrainSkipCounts,
    DRAIN_MIN_RATE_MAH_PER_HOUR, RULE_B_APP_DRAIN,
};
pub use estimated_power_text::{
    EstimatedPowerParseResult, EstimatedPowerSection, PowerComponentMah, PowerModeBlock,
    PowerUidPowerRow,
};
pub use fgs_wmct::{
    build_fgs_view, build_wmct_view, flatten_fgs_record, flatten_wmct_record, select_fgs_ai,
    select_wmct_ai, AiContextFgsWmct, FgsWmctRow, FgsWmctView, FGS_AI_LIMIT, FGS_HTML_LIMIT,
    FGS_METRIC, FGS_NOTE, FGS_WMCT_FACE, FGS_WMCT_SOURCE_MODE, WMCT_AI_LIMIT, WMCT_HTML_LIMIT,
    WMCT_METRIC, WMCT_NOTE,
};
pub use findings::{
    build_findings, build_findings_with_config, build_findings_with_config_and_limit,
    derive_findings, derive_findings_with_config, derive_findings_with_config_and_limit, Finding,
    FindingSummary, FindingsReport, FINDINGS_SCHEMA_VERSION, MAX_FINDINGS, MAX_FINDINGS_LIMIT,
};
pub use history_findings_view::{
    build_view as build_history_findings_view, is_history_findings_identity_error,
    select_ai as select_history_findings_ai, state_findings as history_findings_state,
    validate_identity as validate_history_findings_identity, AiContextHistoryFindings,
    HistoryFindingRow, HistoryFindingsView, B2_NOTE_READ_TIME, B2_STATE_ERROR, B2_STATE_FINDINGS,
    B2_STATE_NO_SIGNAL, B2_STATE_PARTIAL, HISTORY_FINDINGS_AI_EVIDENCE_LIMIT,
    HISTORY_FINDINGS_AI_LIMIT, HISTORY_FINDINGS_FACE, HISTORY_FINDINGS_SOURCE_MODE,
};
pub use history_timeline::{
    build_history_timeline_view, build_stat_groups, timeline_panel, CurveKind, HistoryTimelineView,
    StatGroup, StatRow, TimelineCurve, TimelineInterval, TimelineLane, TimelineMeta, TimelinePoint,
    TimelineTick, HISTORY_TIMELINE_FACE, HISTORY_TIMELINE_SOURCE_MODE, MAX_HISTORY_EVENTS,
    MAX_HTML_WITH_HISTORY_BYTES, MAX_TIMELINE_JSON_BYTES,
};
pub use jbc_diagnostics::{
    build_jbc_diagnostics, JbcCalibration, JbcDiagnostics, JbcEvidenceGrade, JbcMetric,
    JbcStopIndex, JbcTable, JbcUniverse, JBC_DIAGNOSTICS_FACE, REGISTERED_TABLES,
};
pub use jbc_diagnostics_view::{
    select_ai as select_jbc_diagnostics_ai, AiContextJbcDiagnostics, JBC_DIAGNOSTICS_AI_LIMIT,
    JBC_DIAGNOSTICS_HTML_LIMIT, JBC_DIAGNOSTICS_NOTE, JBC_DIAGNOSTICS_SOURCE_MODE,
};
pub use job_pairs::{
    build_view as build_job_pairs_view, select_ai as select_job_pairs_ai,
    validate_identity as validate_job_pairs_identity, AiContextJobPairs, JobPairRow,
    JobPairsScheduled, JobPairsSummary, JobPairsView, JOB_PAIRS_AI_LIMIT, JOB_PAIRS_FACE,
    JOB_PAIRS_HTML_LIMIT, JOB_PAIRS_SOURCE_MODE,
};
pub use power_html::{render_power_use_html, render_power_window_html};
pub use power_insights::{
    build_power_insights, DrainWindowView, PowerInsightsConfig, PowerInsightsInput,
    PowerInsightsView, SnapshotWindowView, WindowAppRow, WindowMetric,
};
pub use power_use::{
    build_power_use, PowerUseApp, PowerUseReport, PowerUseSkipped, PowerUseWindow,
    POWER_USE_SCHEMA_VERSION, POWER_USE_TOP_DEFAULT, POWER_USE_TOP_MAX,
};
pub use power_window::{
    build_power_window, PowerWindow, PowerWindowApp, PowerWindowBucket,
    PowerWindowBucketConservation, PowerWindowBucketing, PowerWindowInput, PowerWindowReport,
    PowerWindowSkipped, PowerWindowSnapshot, POWER_WINDOW_BUCKET_US,
    POWER_WINDOW_FLOAT_TOLERANCE_STEP, POWER_WINDOW_SCHEMA_VERSION, POWER_WINDOW_TOP_DEFAULT,
    POWER_WINDOW_TOP_MAX,
};
pub use report::{
    export_html, export_html_v2, export_html_v2_with_notes, export_html_with_job_pairs,
    export_html_with_views, export_html_with_views_and_timeline,
    export_html_with_views_and_timeline_with_notes, HTML_REPORT_FILE,
};
pub use report_v2::HtmlV2Extra;

/// 输出错误（复用 contracts/error-codes.json 登记码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputError {
    /// 命令行用法错误（USAGE，exit 64）。
    Usage(String),
    InputCorrupt(String),
    InputIo(String),
    /// 明确要求的格式未实现（exit 3，如 HTML 静态报告属 M2）。
    UnsupportedFormat(String),
    ResourceLimit(String),
    Internal(String),
}

impl OutputError {
    pub fn code(&self) -> &'static str {
        match self {
            OutputError::Usage(_) => "USAGE",
            OutputError::InputCorrupt(_) => "INPUT_CORRUPT",
            OutputError::InputIo(_) => "INPUT_IO",
            OutputError::UnsupportedFormat(_) => "UNSUPPORTED_FORMAT",
            OutputError::ResourceLimit(_) => "RESOURCE_LIMIT",
            OutputError::Internal(_) => "INTERNAL",
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            OutputError::Usage(_) => 64,
            OutputError::UnsupportedFormat(_) => 3,
            OutputError::Internal(_) => 5,
            _ => 2,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            OutputError::Usage(m)
            | OutputError::InputCorrupt(m)
            | OutputError::InputIo(m)
            | OutputError::UnsupportedFormat(m)
            | OutputError::ResourceLimit(m)
            | OutputError::Internal(m) => m,
        }
    }
}

impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for OutputError {}

fn map_store_error(e: StoreError) -> OutputError {
    match e {
        StoreError::Io(msg) => OutputError::InputIo(msg),
        other => OutputError::InputCorrupt(other.to_string()),
    }
}

/// 增量文件 SHA-256（分块读取，不整体载入）。
fn sha256_file(path: &Path) -> Result<String, OutputError> {
    let file = std::fs::File::open(path)
        .map_err(|e| OutputError::InputIo(format!("cannot open {}: {e}", path.display())))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| OutputError::InputIo(format!("read {}: {e}", path.display())))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// validate
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckEntry {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidationReport {
    #[schemars(schema_with = "validation_version_schema")]
    pub schema_version: String,
    /// "valid" / "invalid"；降级与警告走 warnings，不用自由文本状态。
    pub status: String,
    pub record_count: u64,
    pub checks: Vec<CheckEntry>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

fn push_check(
    checks: &mut Vec<CheckEntry>,
    errors: &mut Vec<String>,
    name: &str,
    r: Result<String, String>,
) {
    match r {
        Ok(detail) => checks.push(CheckEntry {
            name: name.to_string(),
            ok: true,
            detail,
        }),
        Err(detail) => {
            checks.push(CheckEntry {
                name: name.to_string(),
                ok: false,
                detail: detail.clone(),
            });
            errors.push(format!("{name}: {detail}"));
        }
    }
}

/// 只读校验已封存 case：逐项给出检查明细，损坏以 `status=invalid` 结构化表达，
/// 不因内容损坏而让校验命令自身失败（只有路径/I/O 不可达才返回 INPUT_IO）。
pub fn validate_case(case: &Path) -> Result<ValidationReport, OutputError> {
    if !case.is_dir() {
        return Err(OutputError::InputIo(format!(
            "case directory not found: {}",
            case.display()
        )));
    }
    let mut checks = Vec::new();
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut record_count = 0u64;

    push_check(
        &mut checks,
        &mut errors,
        "manifest",
        (|| {
            let m: CaseManifest = read_json(&case.join("manifest.json"))?;
            if m.schema_version != "manifest/v1"
                || m.layout != "case/v1"
                || m.projection != "records/v1"
            {
                return Err("manifest version/layout/projection mismatch".to_string());
            }
            if m.records_sha256.len() != 64
                || !m
                    .records_sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err("records_sha256 is not 64 lowercase hex".to_string());
            }
            record_count = m.record_count;
            Ok(format!(
                "record_count={} sha256={}",
                m.record_count, m.records_sha256
            ))
        })(),
    );

    push_check(
        &mut checks,
        &mut errors,
        "capabilities",
        (|| {
            let c: CaseCapabilities = read_json(&case.join("capabilities.json"))?;
            if c.schema_version != "capabilities/v1" {
                return Err("capabilities schema_version mismatch".to_string());
            }
            if c.parse != bh_store::CapabilityStatus::Complete {
                warnings.push("PARTIAL_PARSE: capabilities.parse is not complete".to_string());
            }
            Ok(format!(
                "entries={} parse={:?}",
                c.capabilities.len(),
                c.parse
            ))
        })(),
    );

    push_check(
        &mut checks,
        &mut errors,
        "capability-detail",
        (|| {
            // P26 旁路契约：存在则严格校验；P26 前封存的旧 case 无此文件 → 通过（加性检查）。
            let path = case.join(bh_store::CAPABILITY_DETAIL_FILE);
            if !path.exists() {
                return Ok("absent (capability-detail not stored)".to_string());
            }
            let value: serde_json::Value = read_json(&path)?;
            let version = value
                .get("schema_version")
                .and_then(|v| v.as_str())
                .ok_or("capability-detail schema_version missing")?;
            let (entries, restricted) = match version {
                bh_store::CAPABILITY_DETAIL_SCHEMA_VERSION => {
                    let d: bh_store::CapabilityDetail = serde_json::from_value(value)
                        .map_err(|e| format!("capability-detail parse: {e}"))?;
                    if !d.reason_codes_registered() {
                        return Err("capability-detail reason_code not registered".to_string());
                    }
                    let restricted = d
                        .entries
                        .iter()
                        .any(|e| e.compat_profile == bh_store::CompatProfile::Restricted);
                    (d.entries.len(), restricted)
                }
                bh_store::CAPABILITY_DETAIL_SCHEMA_VERSION_V2 => {
                    let d: bh_store::CapabilityDetailV2 = serde_json::from_value(value)
                        .map_err(|e| format!("capability-detail v2 parse: {e}"))?;
                    d.validate()?;
                    (
                        d.entries.len(),
                        d.compat_profile() == bh_store::CompatProfile::Restricted,
                    )
                }
                _ => return Err("capability-detail schema_version mismatch".to_string()),
            };
            if restricted {
                warnings.push(
                    "RESTRICTED_DEGRADED_CASE: report version unregistered; field-level gaps declared in capability-detail"
                        .to_string(),
                );
            }
            Ok(format!("entries={entries} restricted={restricted}"))
        })(),
    );

    push_check(
        &mut checks,
        &mut errors,
        "vendor-extension",
        (|| {
            // P29 旁路契约：存在则严格复核（format/指纹/canonical/登记码）；
            // 缺失 → 通过（加性检查，P29 前封存的旧 case 不受影响）。
            let path = case.join(bh_store::VENDOR_EXTENSION_FILE);
            if !path.exists() {
                return Ok("absent (vendor-extension not stored)".to_string());
            }
            let bytes = std::fs::read(&path).map_err(|e| format!("vendor-extension read: {e}"))?;
            match bh_vendor::parse_canonical_ndjson(&bytes) {
                Ok(ing) => {
                    warnings.push(
                        "VENDOR_REPORTED_UNCALIBRATED: vendor extension present; VendorReported data not independently calibrated"
                            .to_string(),
                    );
                    Ok(format!(
                        "series={} source_id={}",
                        ing.document.series.len(),
                        ing.source_id
                    ))
                }
                Err(e) => {
                    // PLAN-P29 ⑨：损坏旁路 → 登记码警告（records/v1 完好，case 仍 valid；
                    // 消费门禁在 CaseReader 严格拒绝，见 P29 decision.md 裁决 4）。
                    warnings.push(format!("VENDOR_BYPASS_CORRUPT: {} ({e})", e.code()));
                    Ok(format!("corrupt (warning: {})", e.code()))
                }
            }
        })(),
    );

    push_check(
        &mut checks,
        &mut errors,
        "findings",
        (|| {
            // P37 物化旁路：存在则严格复核（解析＋版本＋身份对 manifest）；
            // 缺失→通过（加性检查，P37 前封存的旧 case 不受影响，读时派生兼容）。
            let path = case.join(bh_store::FINDINGS_FILE);
            if !path.exists() {
                return Ok("absent (findings.json not stored)".to_string());
            }
            let report: findings::FindingsReport = read_json(&path)?;
            if report.schema_version != findings::FINDINGS_SCHEMA_VERSION {
                return Err("findings schema_version mismatch".to_string());
            }
            let m: CaseManifest = read_json(&case.join("manifest.json"))?;
            if report.case.records_sha256 != m.records_sha256 {
                return Err("findings records_sha256 does not match manifest".to_string());
            }
            if report.case.record_count != m.record_count {
                return Err("findings record_count does not match manifest".to_string());
            }
            Ok(format!(
                "findings={} skipped={} truncated={}",
                report.findings.len(),
                report.skipped.len(),
                report.truncated
            ))
        })(),
    );

    let records_path = case.join("records.jsonl");
    push_check(
        &mut checks,
        &mut errors,
        "records_sha256",
        (|| {
            let m: CaseManifest = read_json(&case.join("manifest.json"))?;
            let actual = sha256_file(&records_path).map_err(|e| e.message().to_string())?;
            if actual != m.records_sha256 {
                return Err("records.jsonl sha256 does not match manifest".to_string());
            }
            Ok(actual)
        })(),
    );

    push_check(
        &mut checks,
        &mut errors,
        "records_contract",
        (|| {
            let file = std::fs::File::open(&records_path).map_err(|e| e.to_string())?;
            let mut seen_ids: BTreeSet<RecordId> = BTreeSet::new();
            let mut prev_key: Option<bh_domain::CanonicalOrderKey> = None;
            let mut count = 0u64;
            for (i, line) in BufReader::new(file).lines().enumerate() {
                let line = line.map_err(|e| e.to_string())?;
                if line.trim().is_empty() {
                    continue;
                }
                let dto: StandardRecordDto =
                    serde_json::from_str(&line).map_err(|e| format!("line {}: {e}", i + 1))?;
                let rec =
                    StandardRecord::try_from(dto).map_err(|e| format!("line {}: {e}", i + 1))?;
                rec.validate().map_err(|e| format!("line {}: {e}", i + 1))?;
                if !seen_ids.insert(rec.id) {
                    return Err(format!("line {}: duplicate record_id", i + 1));
                }
                if let Some(prev) = prev_key.as_ref() {
                    if prev > &rec.order_key {
                        return Err(format!(
                            "line {}: records not in CanonicalOrderKey order",
                            i + 1
                        ));
                    }
                }
                prev_key = Some(rec.order_key.clone());
                count += 1;
            }
            if count != record_count {
                return Err(format!("record count {count} != manifest {record_count}"));
            }
            Ok(format!("records={count} ordered, unique ids"))
        })(),
    );

    push_check(
        &mut checks,
        &mut errors,
        "reader_reopen",
        (|| {
            let reader = CaseReader::open(case).map_err(|e| e.to_string())?;
            Ok(format!("records={}", reader.records().len()))
        })(),
    );

    Ok(ValidationReport {
        schema_version: VALIDATION_SCHEMA_VERSION.to_string(),
        status: if errors.is_empty() {
            "valid"
        } else {
            "invalid"
        }
        .to_string(),
        record_count,
        checks,
        errors,
        warnings,
    })
}

// ---------------------------------------------------------------------------
// summary 观测窗口（P27／M2；加性，records/v1 信封结构不变）
// ---------------------------------------------------------------------------

/// summary 观测窗口（P27）：from/to 为记录时间点 min/max（微秒），axis 为时间域。
/// 多时钟域不混算（Design §4.1）：axis="mixed" 且 from/to=null；无时间记录全 null。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SummaryWindow {
    /// 窗口起点（微秒；混域/无时间记录为 null）。
    pub from: Option<i64>,
    /// 窗口终点（微秒；混域/无时间记录为 null）。
    pub to: Option<i64>,
    /// 时间域（wall_clock/elapsed_realtime/uptime/kernel_monotonic）；
    /// 多域="mixed"；无时间记录=null。
    pub axis: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DischargeWindow {
    pub kind: String,
    pub duration_ms: i64,
    pub source_field: String,
}

pub fn summary_window_kind(records: &[StandardRecord]) -> &'static str {
    if records.iter().any(|r| {
        r.order_key.metric_name.starts_with("app.history.")
            || r.order_key.metric_name.starts_with("system.history.")
    }) {
        "history_event_bounds"
    } else {
        "record_time_bounds"
    }
}

fn battery_realtime_ms(records: &[StandardRecord]) -> Option<i64> {
    let value = records
        .iter()
        .find(|r| r.order_key.metric_name == "battery.time")?
        .values
        .get("battery_realtime_msec")?;
    match value {
        bh_record::RecordValue::Int(value) if *value > 0 => Some(*value),
        bh_record::RecordValue::Float(value)
            if value.is_finite() && *value >= 1.0 && *value <= i64::MAX as f64 =>
        {
            Some(*value as i64)
        }
        _ => None,
    }
}

pub fn discharge_window(records: &[StandardRecord]) -> Option<DischargeWindow> {
    let duration_ms = battery_realtime_ms(records)?;
    Some(DischargeWindow {
        kind: "battery_realtime_since_charged".to_string(),
        duration_ms,
        source_field: "battery.time.battery_realtime_msec".to_string(),
    })
}

pub fn analysis_window(records: &[StandardRecord]) -> SummaryWindow {
    let Some(record) = records
        .iter()
        .find(|r| r.order_key.metric_name == "battery.time")
    else {
        return summary_window(records);
    };
    let Some(start) = record.time else {
        return summary_window(records);
    };
    let Some(duration_us) = battery_realtime_ms(records).and_then(|ms| ms.checked_mul(1000)) else {
        return summary_window(records);
    };
    let Some(end) = start.value_us.checked_add(duration_us) else {
        return summary_window(records);
    };
    SummaryWindow {
        from: Some(start.value_us),
        to: Some(end),
        axis: Some(clock_tag(start.clock).to_string()),
    }
}

pub fn analysis_window_kind(records: &[StandardRecord]) -> &'static str {
    if records.iter().any(|r| {
        r.order_key.metric_name == "battery.time"
            && r.time.is_some()
            && battery_realtime_ms(records).is_some()
    }) {
        "battery_realtime_since_charged"
    } else {
        summary_window_kind(records)
    }
}

/// 从规范记录派生观测窗口（确定性；不依赖当前时间）。
pub fn summary_window(records: &[StandardRecord]) -> SummaryWindow {
    let mut clock: Option<bh_domain::time::Clock> = None;
    let mut mixed = false;
    let mut from: Option<i64> = None;
    let mut to: Option<i64> = None;
    for rec in records {
        let Some(tp) = rec.time else { continue };
        match clock {
            None => clock = Some(tp.clock),
            Some(c) if c != tp.clock => mixed = true,
            _ => {}
        }
        from = Some(from.map_or(tp.value_us, |v: i64| v.min(tp.value_us)));
        to = Some(to.map_or(tp.value_us, |v: i64| v.max(tp.value_us)));
    }
    if mixed {
        return SummaryWindow {
            from: None,
            to: None,
            axis: Some("mixed".to_string()),
        };
    }
    SummaryWindow {
        from,
        to,
        axis: clock.map(|c| clock_tag(c).to_string()),
    }
}

/// 时间域 tag（与 records/v1 ClockDto 口径一致）。
pub(crate) fn clock_tag(c: bh_domain::time::Clock) -> &'static str {
    match c {
        bh_domain::time::Clock::WallClock => "wall_clock",
        bh_domain::time::Clock::ElapsedRealtime => "elapsed_realtime",
        bh_domain::time::Clock::Uptime => "uptime",
        bh_domain::time::Clock::KernelMonotonic => "kernel_monotonic",
    }
}

// ---------------------------------------------------------------------------
// evidence
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceFrame {
    #[schemars(schema_with = "evidence_version_schema")]
    pub schema_version: String,
    /// 请求中的 finding（record_id 十六进制、finding_id 或精确 metric_name）。
    pub finding: String,
    pub limit: u32,
    /// 返回条数（无命中为 0，不是错误）。
    pub total: u32,
    /// 规范记录（按 CanonicalOrderKey 全序），不携带 tile/cache 诊断。
    pub records: Vec<StandardRecordDto>,
}

/// 证据反查：只从规范记录取，不从 tile/cache 取。
/// 解析序（P32 加性）：`--finding` 为 64 位十六进制时按 record_id 精确命中，
/// 并带出同 metric/source 的邻域记录；否则按 finding_id 精确命中 findings/v1
/// 报告，取其证据 record ID 对应记录（canonical 序）；再否则按 metric_name
/// 精确匹配。未命中＝空结果（非错误）。
pub fn evidence(case: &Path, finding: &str, limit: u32) -> Result<EvidenceFrame, OutputError> {
    let reader = CaseReader::open(case).map_err(map_store_error)?;
    let records = reader.records();
    let mut selected: Vec<&StandardRecord> = Vec::new();

    if let Some(id) = Id32::from_hex(finding) {
        if let Some(hit) = reader.get(&id).map_err(map_store_error)? {
            let metric = hit.order_key.metric_name.clone();
            let source = hit.order_key.source_id;
            selected.extend(
                records.iter().filter(|r| {
                    r.order_key.metric_name == metric && r.order_key.source_id == source
                }),
            );
        }
    } else {
        // P32：finding_id 下钻（findings/v1 证据引用）；P37：优先物化。
        let report = findings::reader_findings(&reader)?;
        if let Some(f) = report.findings.iter().find(|f| f.finding_id == finding) {
            let ids: std::collections::BTreeSet<&str> =
                f.evidence_record_ids.iter().map(String::as_str).collect();
            selected.extend(
                records
                    .iter()
                    .filter(|r| ids.contains(r.id.to_hex().as_str())),
            );
        } else {
            selected.extend(
                records
                    .iter()
                    .filter(|r| r.order_key.metric_name == finding),
            );
        }
    }

    let total = selected.len().min(limit as usize);
    let dto: Vec<StandardRecordDto> = selected
        .into_iter()
        .take(limit as usize)
        .map(StandardRecordDto::from)
        .collect();
    Ok(EvidenceFrame {
        schema_version: EVIDENCE_SCHEMA_VERSION.to_string(),
        finding: finding.to_string(),
        limit,
        total: total as u32,
        records: dto,
    })
}

// ---------------------------------------------------------------------------
// diff
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffReport {
    #[schemars(schema_with = "diff_version_schema")]
    pub schema_version: String,
    pub older_records_sha256: String,
    pub newer_records_sha256: String,
    pub record_count_older: u64,
    pub record_count_newer: u64,
    /// 仅 newer 存在的 record_id（字典序）。
    pub added: Vec<String>,
    /// 仅 older 存在的 record_id（字典序）。
    pub removed: Vec<String>,
    /// 两边都有但内容不同的 record_id（字典序）。
    pub changed: Vec<String>,
}

fn canonical_index(reader: &CaseReader) -> Result<BTreeMap<String, String>, OutputError> {
    let mut out = BTreeMap::new();
    for rec in reader.records() {
        let dto = StandardRecordDto::from(rec);
        let json = serde_json::to_string(&dto)
            .map_err(|e| OutputError::Internal(format!("record serialize: {e}")))?;
        out.insert(rec.id.to_hex(), json);
    }
    Ok(out)
}

/// case 级规范记录差分：按 record_id 对齐，内容用 canonical DTO JSON 比较。
pub fn diff_cases(older: &Path, newer: &Path) -> Result<DiffReport, OutputError> {
    let o = CaseReader::open(older).map_err(map_store_error)?;
    let n = CaseReader::open(newer).map_err(map_store_error)?;
    let om = canonical_index(&o)?;
    let nm = canonical_index(&n)?;
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for (id, oval) in &om {
        match nm.get(id) {
            None => removed.push(id.clone()),
            Some(nval) if nval != oval => changed.push(id.clone()),
            _ => {}
        }
    }
    for id in nm.keys() {
        if !om.contains_key(id) {
            added.push(id.clone());
        }
    }
    Ok(DiffReport {
        schema_version: DIFF_SCHEMA_VERSION.to_string(),
        older_records_sha256: o.records_sha256().to_string(),
        newer_records_sha256: n.records_sha256().to_string(),
        record_count_older: om.len() as u64,
        record_count_newer: nm.len() as u64,
        added,
        removed,
        changed,
    })
}

// ---------------------------------------------------------------------------
// export / NDJSON
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NdjsonRecord {
    #[schemars(schema_with = "ndjson_version_schema")]
    pub schema_version: String,
    /// 一行一条规范记录；不嵌入原始长文本、不含机器绝对路径。
    pub record: StandardRecordDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportManifest {
    #[schemars(schema_with = "export_version_schema")]
    pub schema_version: String,
    /// 导出格式：ndjson 或 html。
    pub format: String,
    pub record_count: u64,
    /// case 的 manifest 原样 records_sha256。
    pub records_sha256: String,
    pub output_file: String,
    /// 自描述字段：`output_file` 指向文件的真实 SHA-256（html 与 ndjson 均填）。
    /// 加性可选；旧 manifest 无此字段时为 None，消费方应回退 `ndjson_sha256`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_file_sha256: Option<String>,
    /// 遗留字段（deprecated）：仅 ndjson 导出填真实 ndjson 哈希；html 导出为 null
    /// （不再把 HTML 哈希塞入此字段）。新消费方请用 `output_file_sha256`。
    #[serde(default)]
    pub ndjson_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tables_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tables_sha256: Option<String>,
}

/// 流式 NDJSON 导出：逐行读 records.jsonl、逐行写，不把整个结果载入内存。
/// 输出文件名固定；manifest 不含当前时间或绝对路径。
pub fn export_ndjson(case: &Path, out_dir: &Path) -> Result<ExportManifest, OutputError> {
    let reader = CaseReader::open(case).map_err(map_store_error)?;
    std::fs::create_dir_all(out_dir)
        .map_err(|e| OutputError::InputIo(format!("cannot create export dir: {e}")))?;
    let src = std::fs::File::open(case.join("records.jsonl"))
        .map_err(|e| OutputError::InputIo(format!("cannot open records.jsonl: {e}")))?;
    let dst_path = out_dir.join(NDJSON_FILE);
    let dst = std::fs::File::create(&dst_path)
        .map_err(|e| OutputError::InputIo(format!("cannot create {NDJSON_FILE}: {e}")))?;
    let mut writer = BufWriter::new(dst);
    let mut hasher = Sha256::new();
    let mut count = 0u64;
    for (i, line) in BufReader::new(src).lines().enumerate() {
        let line = line.map_err(|e| OutputError::InputIo(format!("read line {}: {e}", i + 1)))?;
        if line.trim().is_empty() {
            continue;
        }
        let dto: StandardRecordDto = serde_json::from_str(&line)
            .map_err(|e| OutputError::InputCorrupt(format!("records.jsonl line {}: {e}", i + 1)))?;
        // 复用契约转换，逐条校验但不保留全部记录。
        StandardRecord::try_from(dto.clone())
            .map_err(|e| OutputError::InputCorrupt(format!("records.jsonl line {}: {e}", i + 1)))?;
        let row = NdjsonRecord {
            schema_version: NDJSON_SCHEMA_VERSION.to_string(),
            record: dto,
        };
        let mut bytes = serde_json::to_vec(&row)
            .map_err(|e| OutputError::Internal(format!("ndjson serialize: {e}")))?;
        bytes.push(b'\n');
        hasher.update(&bytes);
        writer
            .write_all(&bytes)
            .map_err(|e| OutputError::InputIo(format!("write {NDJSON_FILE}: {e}")))?;
        count += 1;
    }
    writer
        .flush()
        .map_err(|e| OutputError::InputIo(format!("flush {NDJSON_FILE}: {e}")))?;
    if count != reader.records().len() as u64 {
        return Err(OutputError::InputCorrupt(format!(
            "exported {count} records but case has {}",
            reader.records().len()
        )));
    }
    let ndjson_sha: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let manifest = ExportManifest {
        schema_version: EXPORT_SCHEMA_VERSION.to_string(),
        format: "ndjson".to_string(),
        record_count: count,
        records_sha256: reader.records_sha256().to_string(),
        output_file: NDJSON_FILE.to_string(),
        output_file_sha256: Some(ndjson_sha.clone()),
        ndjson_sha256: Some(ndjson_sha),
        tables_file: None,
        tables_sha256: None,
    };
    let manifest_json = serde_json::to_string(&manifest)
        .map_err(|e| OutputError::Internal(format!("export manifest serialize: {e}")))?;
    std::fs::write(
        out_dir.join(EXPORT_MANIFEST_FILE),
        format!("{manifest_json}\n"),
    )
    .map_err(|e| OutputError::InputIo(format!("write {EXPORT_MANIFEST_FILE}: {e}")))?;
    Ok(manifest)
}

/// 校验导出的 NDJSON 文件与 manifest 的 SHA（供测试/门禁只读复核）。
pub fn verify_ndjson(out_dir: &Path, manifest: &ExportManifest) -> Result<u64, OutputError> {
    let path = out_dir.join(&manifest.output_file);
    let actual = sha256_file(&path)?;
    // 优先自描述字段 output_file_sha256；旧 manifest 回退遗留 ndjson_sha256。
    let expected = manifest
        .output_file_sha256
        .as_deref()
        .or(manifest.ndjson_sha256.as_deref())
        .ok_or_else(|| {
            OutputError::InputCorrupt("manifest missing output_file_sha256/ndjson_sha256".to_string())
        })?;
    if actual != expected {
        return Err(OutputError::InputCorrupt(
            "ndjson sha256 mismatch".to_string(),
        ));
    }
    let file = std::fs::File::open(&path)
        .map_err(|e| OutputError::InputIo(format!("open {}: {e}", path.display())))?;
    let mut count = 0u64;
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|e| OutputError::InputIo(e.to_string()))?;
        let row: NdjsonRecord = serde_json::from_str(&line)
            .map_err(|e| OutputError::InputCorrupt(format!("ndjson line {}: {e}", count + 1)))?;
        if row.schema_version != NDJSON_SCHEMA_VERSION {
            return Err(OutputError::InputCorrupt(
                "ndjson schema_version mismatch".to_string(),
            ));
        }
        StandardRecord::try_from(row.record)
            .map_err(|e| OutputError::InputCorrupt(format!("ndjson line {}: {e}", count + 1)))?;
        count += 1;
    }
    if count != manifest.record_count {
        return Err(OutputError::InputCorrupt(
            "ndjson record count mismatch".to_string(),
        ));
    }
    Ok(count)
}

/// 供 CLI 输出单行 JSON（UTF-8 + 末尾 LF）。
pub fn to_json_line<T: Serialize>(value: &T) -> Result<String, OutputError> {
    serde_json::to_string(value)
        .map(|s| format!("{s}\n"))
        .map_err(|e| OutputError::Internal(format!("json serialize: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema_path(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts")
            .join(name)
    }

    fn assert_schema_stable<T: JsonSchema>(name: &str) {
        let generated = serde_json::to_string_pretty(&schemars::schema_for!(T)).unwrap();
        let checked = std::fs::read_to_string(schema_path(name)).unwrap();
        assert_eq!(generated.trim_end(), checked.trim_end(), "{name} 漂移");
    }

    #[test]
    fn validation_schema_generation_is_stable() {
        assert_schema_stable::<ValidationReport>("validation-report-v1.schema.json");
    }

    #[test]
    fn evidence_schema_generation_is_stable() {
        assert_schema_stable::<EvidenceFrame>("evidence-frame-v1.schema.json");
    }

    #[test]
    fn diff_schema_generation_is_stable() {
        assert_schema_stable::<DiffReport>("diff-report-v1.schema.json");
    }

    #[test]
    fn ndjson_schema_generation_is_stable() {
        assert_schema_stable::<NdjsonRecord>("ndjson-record-v1.schema.json");
    }

    #[test]
    fn export_schema_generation_is_stable() {
        assert_schema_stable::<ExportManifest>("export-manifest-v1.schema.json");
    }

    #[test]
    fn power_use_schema_generation_is_stable() {
        assert_schema_stable::<PowerUseReport>("power-use-v1.schema.json");
    }

    #[test]
    fn power_window_schema_generation_is_stable() {
        assert_schema_stable::<PowerWindowReport>("power-window-v1.schema.json");
    }

    #[test]
    fn jbc_diagnostics_schema_generation_is_stable() {
        assert_schema_stable::<JbcDiagnostics>("jbc-diagnostics-v1.schema.json");
    }

    #[test]
    fn output_error_maps_registered_codes_and_exits() {
        assert_eq!(OutputError::Usage("x".into()).exit_code(), 64);
        assert_eq!(
            OutputError::UnsupportedFormat("html".into()).code(),
            "UNSUPPORTED_FORMAT"
        );
        assert_eq!(OutputError::UnsupportedFormat("html".into()).exit_code(), 3);
        assert_eq!(OutputError::InputIo("x".into()).code(), "INPUT_IO");
        assert_eq!(OutputError::Internal("x".into()).exit_code(), 5);
    }

    #[test]
    fn report_serialization_has_schema_version_and_lf() {
        let report = ValidationReport {
            schema_version: VALIDATION_SCHEMA_VERSION.to_string(),
            status: "valid".to_string(),
            record_count: 0,
            checks: Vec::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
        };
        let line = to_json_line(&report).unwrap();
        assert!(line.ends_with('\n'));
        let back: ValidationReport = serde_json::from_str(line.trim_end()).unwrap();
        assert_eq!(back, report);
    }

    // ── P27 summary 观测窗口 ──

    fn timed_record(t: i64, clock: bh_domain::time::Clock) -> StandardRecord {
        use bh_domain::ids::Id32;
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::quality::Quality;
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{SegmentId, TimePoint, TimeQuality};
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock,
            segment_id: SegmentId(1),
            optional_time: Some(t),
            entity_key: bh_domain::entity::EntityKey(String::new()),
            record_kind: bh_domain::ids::RecordKind::Sample,
            metric_name: "m".to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([0; 32]),
            record_id: Id32([t as u8; 32]),
        };
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: Some(TimePoint::new(clock, t, SegmentId(1), TimeQuality::Exact)),
            values: std::collections::BTreeMap::new(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn summary_window_single_clock_min_max() {
        let recs = vec![
            timed_record(300, bh_domain::time::Clock::WallClock),
            timed_record(100, bh_domain::time::Clock::WallClock),
            timed_record(200, bh_domain::time::Clock::WallClock),
        ];
        let w = summary_window(&recs);
        assert_eq!(w.from, Some(100));
        assert_eq!(w.to, Some(300));
        assert_eq!(w.axis.as_deref(), Some("wall_clock"));
    }

    #[test]
    fn summary_window_mixed_clocks_not_conflated() {
        let recs = vec![
            timed_record(100, bh_domain::time::Clock::WallClock),
            timed_record(50, bh_domain::time::Clock::ElapsedRealtime),
        ];
        let w = summary_window(&recs);
        assert_eq!(w.axis.as_deref(), Some("mixed"));
        assert_eq!(w.from, None, "混域不混算（Design §4.1）");
        assert_eq!(w.to, None);
    }

    #[test]
    fn summary_window_no_timed_records_all_null() {
        let mut rec = timed_record(100, bh_domain::time::Clock::WallClock);
        rec.time = None;
        rec.order_key.optional_time = None;
        let w = summary_window(&[rec]);
        assert_eq!(
            w,
            SummaryWindow {
                from: None,
                to: None,
                axis: None
            }
        );
        assert_eq!(summary_window(&[]), w);
    }
}
