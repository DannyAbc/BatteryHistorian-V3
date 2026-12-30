//! bh-store（设计 7.2 / 实施文档 §2）
//!
//! 统一为 `bh_record::StandardRecord` 输入（R3-06）；生产封存 case 后端为 JSONL
//!（`records.jsonl`＋`manifest.json`），DuckDB 后端经 ADR-D1（2026-11-04 选项 2）决策缓议、未实现。
//!
//! case 生命周期（R3-06）：
//! - `CaseBuilder::new(path)` 在 `<path>.building` 临时目录内构建；
//! - `insert_batch` 两阶段提交（先完整预检，失败不留半批）；
//! - `seal` 把记录按规范排序键序列化为 `records.jsonl` + `manifest.json`，
//!   并按实际记录 + checkin 投影 parse 派生 `capabilities.json`（M0-2 / R2-02 返修），
//!   然后原子重命名为正式 case 目录——致命失败不会发布 case；
//! - `CaseReader::open` 只读重开：严格校验 manifest（schema_version=manifest/v1）
//!   与 capabilities.json（schema_version=capabilities/v1，缺失/未知字段/错误版本拒绝）、
//!   重算内容哈希、逐条执行 record 校验，并提供稳定排序查询。
//!
//! manifest 与 records.jsonl 均不含时间戳，重复运行内容一致。
//! `contracts/manifest-v1.schema.json` 与 `contracts/capabilities-v1.schema.json`
//! 由 schemars 从本模块类型生成并签入（`examples/gen_case_schemas.rs`）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bh_domain::ids::RecordId;
use bh_domain::order::CanonicalOrderKey;
use bh_domain::ParseQuality;
use bh_record::json::RecordJsonError;
use bh_record::StandardRecord;
use schemars::JsonSchema;

/// capability-detail/v1 旁路契约（P26／ADR-D7 决定二；capabilities/v1 冻结不动）。
pub mod capability_detail;
pub mod capability_detail_v2;
pub use capability_detail::{
    CapabilityDetail, CapabilityDetailEntry, CapabilityEvidence, CompatProfile,
    CAPABILITY_DETAIL_FILE, CAPABILITY_DETAIL_SCHEMA_VERSION,
};
pub use capability_detail_v2::{
    CapabilityDetailEntryV2, CapabilityDetailV2, ProjectionObservation, ProjectionStatus,
    CAPABILITY_DETAIL_SCHEMA_VERSION_V2,
};

/// vendor-extension/v1 旁路契约（P29／M4，ADR-D6；records/v1 投影不动）。
pub use bh_vendor::{
    VendorExtension, VendorIngest, VENDOR_EXTENSION_FILE, VENDOR_EXTENSION_SCHEMA_VERSION,
};

/// case 文件布局版本。
pub const CASE_LAYOUT_VERSION: &str = "case/v1";
/// manifest 契约版本（manifest/v1）。
pub const MANIFEST_SCHEMA_VERSION: &str = "manifest/v1";
/// capabilities 契约版本（capabilities/v1）。
pub const CAPABILITIES_SCHEMA_VERSION: &str = "capabilities/v1";
const RECORDS_FILE: &str = "records.jsonl";
const MANIFEST_FILE: &str = "manifest.json";
const CAPABILITIES_FILE: &str = "capabilities.json";
/// findings/v1 物化旁路文件（P37；Design §3.1；旧 case 无此文件→读时派生兼容）。
pub const FINDINGS_FILE: &str = "findings.json";
/// job-pairs/v1 只读派生旁路；不参与 records.jsonl 与 manifest 哈希。
pub const JOB_PAIRS_FILE: &str = "job-pairs.json";

/// 存储错误。
#[derive(Debug)]
pub enum StoreError {
    /// 记录 ID 冲突（同一 ID 不同内容，或排序键映射到不同 ID）。
    Conflict(RecordId),
    /// order_key.record_id 与记录 id 不一致。
    KeyIdMismatch { id: RecordId },
    /// 记录未通过契约校验。
    InvalidRecord(String),
    /// case 目录或内容损坏 / 哈希不一致。
    Corrupt(String),
    /// I/O 失败。
    Io(String),
    /// 后端不可用。
    BackendUnavailable(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Conflict(id) => write!(f, "record conflict: {id}"),
            StoreError::KeyIdMismatch { id } => {
                write!(f, "order_key.record_id mismatch with record id: {id}")
            }
            StoreError::InvalidRecord(msg) => write!(f, "invalid record: {msg}"),
            StoreError::Corrupt(msg) => write!(f, "corrupt case: {msg}"),
            StoreError::Io(msg) => write!(f, "io error: {msg}"),
            StoreError::BackendUnavailable(msg) => write!(f, "backend unavailable: {msg}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e.to_string())
    }
}

impl From<RecordJsonError> for StoreError {
    fn from(e: RecordJsonError) -> Self {
        StoreError::Corrupt(e.to_string())
    }
}

/// 存储后端 trait（设计 7.3：封存只读，写入仅在构建阶段）。
pub trait CaseStore {
    /// 写入一批记录（构建阶段）。
    ///
    /// 语义：
    /// - 同 ID + 整条内容完全相同 → 幂等跳过；
    /// - 同 ID + 任何字段不同 → `Conflict`；
    /// - `order_key.record_id != rec.id` → `KeyIdMismatch`；
    /// - 记录未通过 `StandardRecord::validate` → `InvalidRecord`；
    /// - 整批原子：预检全部通过才提交，失败不留下半批。
    fn insert_batch(&mut self, records: &[StandardRecord]) -> Result<(), StoreError>;

    /// 按规范排序键范围扫描记录。
    fn scan_range(
        &self,
        start: Option<&CanonicalOrderKey>,
        end: Option<&CanonicalOrderKey>,
    ) -> Result<Vec<StandardRecord>, StoreError>;

    /// 按 ID 查找单条记录。
    fn get(&self, id: &RecordId) -> Result<Option<StandardRecord>, StoreError>;

    /// 记录总数。
    fn count(&self) -> Result<u64, StoreError>;
}

/// 内存后端（测试与开发用内存索引；生产封存 case 读写见 `CaseBuilder` / `CaseReader`）。
///
/// 主索引 `by_id: RecordId -> StandardRecord`，
/// 二级索引 `by_key: CanonicalOrderKey -> RecordId`。
#[derive(Debug, Default)]
pub struct MemoryStore {
    by_id: BTreeMap<RecordId, StandardRecord>,
    by_key: BTreeMap<CanonicalOrderKey, RecordId>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CaseStore for MemoryStore {
    fn insert_batch(&mut self, records: &[StandardRecord]) -> Result<(), StoreError> {
        // ── 阶段一：完整预检，不修改任何状态 ──
        // staged_* 用于检测批内重复/冲突
        let mut staged_ids: BTreeMap<RecordId, &StandardRecord> = BTreeMap::new();
        let mut staged_keys: BTreeMap<CanonicalOrderKey, RecordId> = BTreeMap::new();

        for rec in records {
            // 0) 内部一致性：order_key.record_id 必须等于 rec.id
            if rec.order_key.record_id != rec.id {
                return Err(StoreError::KeyIdMismatch { id: rec.id });
            }

            // 1) 记录契约校验
            rec.validate().map_err(StoreError::InvalidRecord)?;

            // 2) 与已存储数据比对（按 ID）
            if let Some(existing) = self.by_id.get(&rec.id) {
                if existing != rec {
                    return Err(StoreError::Conflict(rec.id));
                }
                // 同 ID + 同内容 → 幂等，允许
            }

            // 3) 排序键唯一性（已存储数据）
            if let Some(&mapped_id) = self.by_key.get(&rec.order_key) {
                if mapped_id != rec.id {
                    return Err(StoreError::Conflict(rec.id));
                }
            }

            // 4) 批内重复检测（按 ID）
            if let Some(prev) = staged_ids.get(&rec.id) {
                if *prev != rec {
                    return Err(StoreError::Conflict(rec.id));
                }
                // 批内同 ID 同内容 → 幂等，允许
            }

            // 5) 批内排序键冲突
            if let Some(&mapped_id) = staged_keys.get(&rec.order_key) {
                if mapped_id != rec.id {
                    return Err(StoreError::Conflict(rec.id));
                }
            }

            staged_ids.insert(rec.id, rec);
            staged_keys.insert(rec.order_key.clone(), rec.id);
        }

        // ── 阶段二：全部通过，一次性提交 ──
        for rec in records {
            self.by_id.insert(rec.id, rec.clone());
            self.by_key.insert(rec.order_key.clone(), rec.id);
        }

        Ok(())
    }

    fn scan_range(
        &self,
        start: Option<&CanonicalOrderKey>,
        end: Option<&CanonicalOrderKey>,
    ) -> Result<Vec<StandardRecord>, StoreError> {
        use std::ops::Bound;
        let s = start.map(Bound::Included).unwrap_or(Bound::Unbounded);
        let e = end.map(Bound::Included).unwrap_or(Bound::Unbounded);
        Ok(self
            .by_key
            .range((s, e))
            .filter_map(|(_, id)| self.by_id.get(id))
            .cloned()
            .collect())
    }

    fn get(&self, id: &RecordId) -> Result<Option<StandardRecord>, StoreError> {
        Ok(self.by_id.get(id).cloned())
    }

    fn count(&self) -> Result<u64, StoreError> {
        Ok(self.by_id.len() as u64)
    }
}

/// case 清单（manifest.json 内容，manifest/v1）。不含时间戳，重复运行内容一致。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "manifest-v1",
    description = "bhistorian case 清单（manifest/v1）"
)]
pub struct CaseManifest {
    /// 清单版本，必须为 "manifest/v1"（CaseReader 校验）。
    #[schemars(schema_with = "manifest_schema_version_schema")]
    pub schema_version: String,
    /// case 布局版本。
    pub layout: String,
    /// 记录序列化投影。
    pub projection: String,
    /// 记录数。
    pub record_count: u64,
    /// records.jsonl 内容的 SHA-256（64 位小写十六进制）。
    #[serde(deserialize_with = "deserialize_sha256_hex")]
    #[schemars(schema_with = "sha256_hex_schema")]
    pub records_sha256: String,
}

/// 能力状态（capabilities/v1）：complete / partial / unsupported。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityStatus {
    Complete,
    Partial,
    Unsupported,
}

impl From<ParseQuality> for CapabilityStatus {
    fn from(p: ParseQuality) -> Self {
        match p {
            ParseQuality::Complete => CapabilityStatus::Complete,
            ParseQuality::Partial => CapabilityStatus::Partial,
            ParseQuality::Unsupported => CapabilityStatus::Unsupported,
        }
    }
}

/// 能力项（只含 name 与 status，不携带自由文本）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilityEntry {
    /// 能力名（如 container.metadata / device.metadata / checkin.records）。
    pub name: String,
    /// 该项能力状态。
    pub status: CapabilityStatus,
}

/// case 能力报告（capabilities.json 内容，capabilities/v1）：
/// `CaseBuilder::seal` 按实际记录派生，不虚构能力、不输出无记录的类别。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "capabilities-v1",
    description = "bhistorian case 能力报告（capabilities/v1）"
)]
pub struct CaseCapabilities {
    /// 报告版本，必须为 "capabilities/v1"。
    #[schemars(schema_with = "capabilities_schema_version_schema")]
    pub schema_version: String,
    /// 整体 parse（任一记录 partial 或 checkin 投影 partial 即 partial）。
    pub parse: CapabilityStatus,
    /// 能力项（按 name 稳定排序）。
    pub capabilities: Vec<CapabilityEntry>,
}

/// 能力类别归属（M0-2 登记的三类实际能力）：annotation 两条 + checkin 语义投影族。
/// 不属于任何类别的记录只参与整体 parse，不虚构能力项。
fn capability_category(metric_name: &str) -> Option<&'static str> {
    match metric_name {
        "container.metadata" => Some("container.metadata"),
        "device.metadata" => Some("device.metadata"),
        m if m.starts_with("checkin.")
            || m.starts_with("battery.")
            || m.starts_with("power.use.")
            || m.starts_with("app.user_activity.") =>
        {
            Some("checkin.records")
        }
        _ => None,
    }
}

/// 记录 parse 聚合（M0-2 口径）：任一 partial → partial；
/// 否则任一 unsupported → unsupported；否则 complete。
fn aggregate_status(parses: impl Iterator<Item = ParseQuality>) -> CapabilityStatus {
    let mut any_partial = false;
    let mut any_unsupported = false;
    for p in parses {
        match p {
            ParseQuality::Partial => any_partial = true,
            ParseQuality::Unsupported => any_unsupported = true,
            ParseQuality::Complete => {}
        }
    }
    if any_partial {
        CapabilityStatus::Partial
    } else if any_unsupported {
        CapabilityStatus::Unsupported
    } else {
        CapabilityStatus::Complete
    }
}

impl CaseCapabilities {
    /// 按实际记录 + checkin 投影 parse（ExtractOutcome.parse）派生能力报告
    /// （确定性：类别按 name 排序，无记录类别不输出）。
    ///
    /// 降级口径：checkin 投影 partial 时 `checkin.records` 项必须 partial、
    /// 整体 parse 必须 partial（与 analyze 整体 parse 一致，summary 删除原输入后
    /// 仍读到同一状态）；记录自身 partial 的规则保留（任一对应记录 partial → 该项
    /// partial，任一 partial → 整体 partial）。
    pub fn derive(records: &[StandardRecord], checkin_projection: Option<ParseQuality>) -> Self {
        let mut groups: BTreeMap<&'static str, Vec<ParseQuality>> = BTreeMap::new();
        let mut overall: Vec<ParseQuality> = Vec::new();
        for rec in records {
            let parse = rec.quality.parse();
            overall.push(parse);
            if let Some(category) = capability_category(&rec.order_key.metric_name) {
                groups.entry(category).or_default().push(parse);
            }
        }
        // checkin 投影信号：并入 checkin.records 项（缺项必建——投影 partial 必须表达）
        if let Some(projection) = checkin_projection {
            overall.push(projection);
            groups
                .entry("checkin.records")
                .or_default()
                .push(projection);
        }
        // 空 case 无任何可表达能力 → 整体 unsupported（不虚构 complete）
        let parse = if overall.is_empty() {
            CapabilityStatus::Unsupported
        } else {
            aggregate_status(overall.into_iter())
        };
        let capabilities = groups
            .into_iter()
            .map(|(name, parses)| CapabilityEntry {
                name: name.to_string(),
                status: aggregate_status(parses.into_iter()),
            })
            .collect();
        Self {
            schema_version: CAPABILITIES_SCHEMA_VERSION.to_string(),
            parse,
            capabilities,
        }
    }
}

/// records_sha256 反序列化校验：64 位小写十六进制（与 sha256_hex 输出口径一致）。
fn deserialize_sha256_hex<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = <String as serde::Deserialize>::deserialize(d)?;
    if s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(s)
    } else {
        Err(serde::de::Error::custom(
            "records_sha256 must be 64 lowercase hex characters",
        ))
    }
}

fn const_string_schema(description: &str, value: &str) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(value.to_string())]),
        metadata: Some(Box::new(Metadata {
            description: Some(description.to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

fn manifest_schema_version_schema(
    _: &mut schemars::gen::SchemaGenerator,
) -> schemars::schema::Schema {
    const_string_schema(
        "清单版本，必须为 \"manifest/v1\"。",
        MANIFEST_SCHEMA_VERSION,
    )
}

fn capabilities_schema_version_schema(
    _: &mut schemars::gen::SchemaGenerator,
) -> schemars::schema::Schema {
    const_string_schema(
        "报告版本，必须为 \"capabilities/v1\"。",
        CAPABILITIES_SCHEMA_VERSION,
    )
}

fn sha256_hex_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject, StringValidation};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        string: Some(Box::new(StringValidation {
            pattern: Some("^[0-9a-f]{64}$".to_string()),
            ..Default::default()
        })),
        metadata: Some(Box::new(Metadata {
            description: Some("records.jsonl 内容的 SHA-256（64 位小写十六进制）。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// case 构建器：所有写入发生在 `<dir>.building` 临时目录，
/// `seal` 原子发布；失败/取消不留下正式 case。
/// findings 物化派生器（P37）：seal 内计算 records_sha256 后调用，
/// 返回 findings/v1 规范 JSON 文本（pretty）写入 findings.json；
/// Err→seal 失败不发布 case。bh-store 契约无关：类型/身份校验归 bh-output。
pub type FindingsDeriver = fn(&[StandardRecord], &str) -> Result<String, StoreError>;

pub struct CaseBuilder {
    dir: PathBuf,
    tmp_dir: PathBuf,
    store: MemoryStore,
    /// checkin 投影 parse（ExtractOutcome.parse）：参与 capabilities 派生（封存参数）。
    checkin_projection: Option<ParseQuality>,
    /// 类别级实际投影观测；engine 提供时写 capability-detail/v2。
    capability_observations: Option<BTreeMap<String, ProjectionObservation>>,
    /// vendor 扩展旁路（P29／M4，ADR-D6；None＝无厂商数据，seal 不写旁路文件）。
    vendor: Option<VendorIngest>,
    /// findings 物化派生器（P37；None＝不写 findings.json，与 P37 前行为逐字节一致）。
    findings_deriver: Option<FindingsDeriver>,
    job_pairs_document: Option<String>,
}

impl CaseBuilder {
    /// 在 `path`（正式 case 目录）上创建构建器；临时目录为 `<path>.building`。
    pub fn new(path: &Path) -> Result<Self, StoreError> {
        let tmp_dir = path.with_extension("building");
        if tmp_dir.exists() {
            return Err(StoreError::Io(format!(
                "case build directory already exists: {}",
                tmp_dir.display()
            )));
        }
        std::fs::create_dir_all(&tmp_dir)?;
        Ok(Self {
            dir: path.to_path_buf(),
            tmp_dir,
            store: MemoryStore::new(),
            checkin_projection: None,
            capability_observations: None,
            vendor: None,
            findings_deriver: None,
            job_pairs_document: None,
        })
    }

    /// 写入一批记录（原子预检，见 `CaseStore::insert_batch`）。
    pub fn insert_batch(&mut self, records: &[StandardRecord]) -> Result<(), StoreError> {
        self.store.insert_batch(records)
    }

    /// 登记 checkin 投影 parse（ExtractOutcome.parse；无投影传 None）。
    /// 封存时并入 capabilities 派生：投影 partial → checkin.records 项与整体 parse
    /// 必须 partial。
    pub fn set_checkin_projection_parse(&mut self, parse: Option<ParseQuality>) {
        self.checkin_projection = parse;
    }

    pub fn set_capability_observations(
        &mut self,
        observations: BTreeMap<String, ProjectionObservation>,
    ) {
        self.capability_observations = Some(observations);
    }

    /// 登记 vendor 扩展旁路（P29／M4，ADR-D6；None＝无厂商数据）。
    /// 封存时写 vendor-extension.ndjson（canonical）＋capability-detail vendor 条目；
    /// records/v1 投影与 manifest 不动。
    pub fn set_vendor_extension(&mut self, vendor: Option<VendorIngest>) {
        self.vendor = vendor;
    }

    /// 登记 findings 物化派生器（P37；Design §3.1）。
    /// 封存时用与 manifest 同源的 records_sha256 派生 findings/v1 并写 findings.json；
    /// None→不写文件（P37 前行为）。派生失败→seal 失败，不发布 case。
    pub fn set_findings_deriver(&mut self, deriver: Option<FindingsDeriver>) {
        self.findings_deriver = deriver;
    }

    pub fn set_job_pairs_document(&mut self, document: Option<String>) {
        self.job_pairs_document = document;
    }

    /// 已暂存记录数（封存后即实际写入数）。
    pub fn count(&self) -> Result<u64, StoreError> {
        self.store.count()
    }

    /// 封存：序列化记录 + manifest + capabilities 到临时目录，然后原子重命名为正式目录。
    /// 任何一步失败都不会发布 case（临时目录保留供排查，可用 `cancel` 清理）。
    pub fn seal(self) -> Result<SealedCase, StoreError> {
        let records = self.store.scan_range(None, None)?;
        let records_jsonl = serialize_records(&records)?;
        let records_sha256 = sha256_hex(records_jsonl.as_bytes());

        std::fs::write(self.tmp_dir.join(RECORDS_FILE), &records_jsonl)?;
        let manifest = CaseManifest {
            schema_version: MANIFEST_SCHEMA_VERSION.to_string(),
            layout: CASE_LAYOUT_VERSION.to_string(),
            projection: "records/v1".to_string(),
            record_count: records.len() as u64,
            records_sha256: records_sha256.clone(),
        };
        let manifest_json = serde_json::to_string_pretty(&manifest)
            .map_err(|e| StoreError::Corrupt(format!("manifest serialize: {e}")))?;
        std::fs::write(self.tmp_dir.join(MANIFEST_FILE), manifest_json)?;

        // M0-2/R2-02 返修：能力报告按实际记录 + checkin 投影 parse 派生
        // （类别按 name 稳定排序，无记录类别不输出；投影 partial 降级 checkin.records 与整体）
        let capabilities = CaseCapabilities::derive(&records, self.checkin_projection);
        let capabilities_json = serde_json::to_string_pretty(&capabilities)
            .map_err(|e| StoreError::Corrupt(format!("capabilities serialize: {e}")))?;
        std::fs::write(self.tmp_dir.join(CAPABILITIES_FILE), capabilities_json)?;

        // 版本布局与实际投影观测分别表达；直接调用旧 builder 且未提供观测时保留 v1。
        let report_version = CapabilityDetail::report_version_from_records(&records);
        let capability_detail_json = if let Some(observations) = &self.capability_observations {
            let mut detail = CapabilityDetailV2::derive(report_version, observations);
            if let Some(v) = &self.vendor {
                detail.push_vendor_entry(v.document.has_gaps());
            }
            serde_json::to_string_pretty(&detail)
        } else {
            let mut detail = CapabilityDetail::derive(report_version);
            if let Some(v) = &self.vendor {
                detail.push_vendor_entry(v.document.has_gaps());
            }
            serde_json::to_string_pretty(&detail)
        }
        .map_err(|e| StoreError::Corrupt(format!("capability-detail serialize: {e}")))?;
        std::fs::write(
            self.tmp_dir.join(CAPABILITY_DETAIL_FILE),
            capability_detail_json,
        )?;

        // P29／M4（ADR-D6）：vendor-extension/v1 旁路（canonical NDJSON；records/v1 投影不动）。
        if let Some(v) = &self.vendor {
            let ndjson = v.document.to_canonical_ndjson();
            std::fs::write(self.tmp_dir.join(VENDOR_EXTENSION_FILE), &ndjson)?;
        }

        // P37（Design §3.1）：findings/v1 物化旁路——与 manifest 同源 records_sha256；
        // 派生失败→seal 失败不发布 case；None→不写文件（P37 前行为逐字节一致）。
        if let Some(deriver) = self.findings_deriver {
            let findings_json = deriver(&records, &records_sha256)?;
            std::fs::write(self.tmp_dir.join(FINDINGS_FILE), findings_json)?;
        }
        if let Some(document) = &self.job_pairs_document {
            std::fs::write(self.tmp_dir.join(JOB_PAIRS_FILE), document)?;
        }

        // 原子发布：重命名临时目录为正式目录（目标不得已存在）
        if self.dir.exists() {
            return Err(StoreError::Io(format!(
                "case directory already exists: {}",
                self.dir.display()
            )));
        }
        std::fs::rename(&self.tmp_dir, &self.dir)?;
        Ok(SealedCase { dir: self.dir })
    }

    /// 放弃构建：删除临时目录，不发布 case。
    pub fn cancel(self) -> Result<(), StoreError> {
        std::fs::remove_dir_all(&self.tmp_dir)?;
        Ok(())
    }
}

/// 已封存的 case（只读句柄）。
pub struct SealedCase {
    dir: PathBuf,
}

impl SealedCase {
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// 只读重开，逐条校验记录与内容哈希。
    pub fn open_reader(&self) -> Result<CaseReader, StoreError> {
        CaseReader::open(&self.dir)
    }
}

/// case 只读查询视图：记录按规范排序键稳定排序。
pub struct CaseReader {
    records: Vec<StandardRecord>,
    by_id: BTreeMap<RecordId, usize>,
    capabilities: CaseCapabilities,
    /// P26 capability-detail/v1（旁路；P26 前封存的旧 case 无此文件 → None）。
    capability_detail: Option<CapabilityDetail>,
    capability_detail_v2: Option<CapabilityDetailV2>,
    /// P29 vendor-extension/v1（旁路；P29 前封存的旧 case 无此文件 → None）。
    vendor_extension: Option<VendorIngest>,
    /// P37 findings/v1 物化（旁路 raw text；P37 前封存的旧 case 无此文件 → None；
    /// 类型/身份校验归 bh-output 读面，bh-store 契约无关）。
    findings_document: Option<String>,
    job_pairs_document: Option<String>,
    /// 已校验 manifest 的 records.jsonl SHA-256（M1-8：tile 缓存身份）。
    records_sha256: String,
}

impl CaseReader {
    /// 打开已封存 case：严格校验 manifest（schema_version/layout/投影/哈希/计数）
    /// 与 capabilities.json（严格反序列化 + schema_version=capabilities/v1）、
    /// 重算 records.jsonl 哈希、逐条 record 校验。
    pub fn open(dir: &Path) -> Result<Self, StoreError> {
        let manifest: CaseManifest =
            serde_json::from_str(&std::fs::read_to_string(dir.join(MANIFEST_FILE))?)
                .map_err(|e| StoreError::Corrupt(format!("manifest parse: {e}")))?;
        if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(StoreError::Corrupt(format!(
                "unsupported manifest schema_version: {}",
                manifest.schema_version
            )));
        }
        if manifest.layout != CASE_LAYOUT_VERSION {
            return Err(StoreError::Corrupt(format!(
                "unsupported case layout: {}",
                manifest.layout
            )));
        }
        if manifest.projection != "records/v1" {
            return Err(StoreError::Corrupt(format!(
                "unsupported projection: {}",
                manifest.projection
            )));
        }

        // capabilities.json：缺失/未知字段/错误版本确定拒绝
        let capabilities: CaseCapabilities =
            serde_json::from_str(&std::fs::read_to_string(dir.join(CAPABILITIES_FILE))?)
                .map_err(|e| StoreError::Corrupt(format!("capabilities parse: {e}")))?;
        if capabilities.schema_version != CAPABILITIES_SCHEMA_VERSION {
            return Err(StoreError::Corrupt(format!(
                "unsupported capabilities schema_version: {}",
                capabilities.schema_version
            )));
        }

        // v1/v2 共用文件名；v1 老 case 保持可读，v2 校验实际投影观测。
        let mut capability_detail = None;
        let mut capability_detail_v2 = None;
        match std::fs::read_to_string(dir.join(CAPABILITY_DETAIL_FILE)) {
            Ok(text) => {
                let version = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| {
                        v.get("schema_version")
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                    });
                match version.as_deref() {
                    Some(CAPABILITY_DETAIL_SCHEMA_VERSION) => {
                        let detail: CapabilityDetail =
                            serde_json::from_str(&text).map_err(|e| {
                                StoreError::Corrupt(format!("capability-detail parse: {e}"))
                            })?;
                        if !detail.reason_codes_registered() {
                            return Err(StoreError::Corrupt(
                                "capability-detail reason_code not registered".to_string(),
                            ));
                        }
                        capability_detail = Some(detail);
                    }
                    Some(CAPABILITY_DETAIL_SCHEMA_VERSION_V2) => {
                        let detail: CapabilityDetailV2 =
                            serde_json::from_str(&text).map_err(|e| {
                                StoreError::Corrupt(format!("capability-detail v2 parse: {e}"))
                            })?;
                        detail.validate().map_err(StoreError::Corrupt)?;
                        capability_detail = Some(detail.as_legacy());
                        capability_detail_v2 = Some(detail);
                    }
                    other => {
                        return Err(StoreError::Corrupt(format!(
                            "unsupported capability-detail schema_version: {other:?}"
                        )))
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(StoreError::Io(format!("capability-detail read: {e}"))),
        }

        // vendor-extension.ndjson（P29 旁路）：存在则严格校验（format/指纹/canonical/登记码）；
        // 不存在 → None（P29 前封存的旧 case 保持可读，records/v1 不受影响）。
        let vendor_extension = match std::fs::read(dir.join(VENDOR_EXTENSION_FILE)) {
            Ok(bytes) => Some(
                bh_vendor::parse_canonical_ndjson(&bytes)
                    .map_err(|e| StoreError::Corrupt(format!("vendor-extension: {e}")))?,
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(StoreError::Io(format!("vendor-extension read: {e}"))),
        };

        // findings.json（P37 旁路）：存在→raw text（类型/身份校验归 bh-output）；
        // 不存在→None（P37 前封存的旧 case 保持可读，读时派生兼容）。
        let findings_document = match std::fs::read_to_string(dir.join(FINDINGS_FILE)) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(StoreError::Io(format!("findings read: {e}"))),
        };

        let job_pairs_document = match std::fs::read_to_string(dir.join(JOB_PAIRS_FILE)) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(StoreError::Io(format!("job-pairs read: {e}"))),
        };

        let records_bytes = std::fs::read(dir.join(RECORDS_FILE))?;
        let records_sha256 = sha256_hex(&records_bytes);
        if records_sha256 != manifest.records_sha256 {
            return Err(StoreError::Corrupt(
                "records.jsonl sha256 does not match manifest".to_string(),
            ));
        }

        let mut records = Vec::new();
        for (i, line) in String::from_utf8_lossy(&records_bytes).lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let rec: StandardRecord = parse_record_line(line)
                .map_err(|e| StoreError::Corrupt(format!("records.jsonl line {}: {e}", i + 1)))?;
            rec.validate().map_err(|e| {
                StoreError::InvalidRecord(format!("records.jsonl line {}: {e}", i + 1))
            })?;
            records.push(rec);
        }
        if records.len() as u64 != manifest.record_count {
            return Err(StoreError::Corrupt(format!(
                "record count {} does not match manifest {}",
                records.len(),
                manifest.record_count
            )));
        }
        records.sort_by(|a, b| a.order_key.cmp(&b.order_key));
        let by_id = records.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        Ok(Self {
            records,
            by_id,
            capabilities,
            capability_detail,
            capability_detail_v2,
            vendor_extension,
            findings_document,
            job_pairs_document,
            records_sha256: manifest.records_sha256,
        })
    }

    /// 全部记录（按规范排序键稳定排序）。
    pub fn records(&self) -> &[StandardRecord] {
        &self.records
    }

    /// 已校验 manifest 的 records.jsonl 内容 SHA-256（64 位小写十六进制，原样值）。
    ///
    /// M1-8：仅供 timeline tile 展示缓存做内容身份判定；`CaseReader::open` 已把
    /// 该值与重算哈希比对通过。只读访问，不改 records/v1 的 RecordId／
    /// CanonicalOrderKey 算法或字节，也不允许调用方据此改写事实记录。
    pub fn records_sha256(&self) -> &str {
        &self.records_sha256
    }

    /// 封存 capabilities（只读视图；整体 parse 与 analyze 一致）。
    pub fn capabilities(&self) -> &CaseCapabilities {
        &self.capabilities
    }

    /// 封存 capability-detail/v1（P26 旁路只读视图；旧 case 无此文件 → None）。
    pub fn capability_detail(&self) -> Option<&CapabilityDetail> {
        self.capability_detail.as_ref()
    }

    pub fn capability_detail_v2(&self) -> Option<&CapabilityDetailV2> {
        self.capability_detail_v2.as_ref()
    }

    /// 封存 vendor-extension/v1（P29 旁路只读视图；旧 case 无此文件 → None）。
    pub fn vendor_extension(&self) -> Option<&VendorIngest> {
        self.vendor_extension.as_ref()
    }

    /// P37 物化 findings/v1 文档（raw text；旧 case 无 findings.json → None）。
    /// 类型/身份校验归 bh-output 读面（reader_findings）；bh-store 契约无关。
    pub fn findings_document(&self) -> Option<&str> {
        self.findings_document.as_deref()
    }

    pub fn job_pairs_document(&self) -> Option<&str> {
        self.job_pairs_document.as_deref()
    }

    /// 按规范排序键范围扫描（闭区间）。
    pub fn scan_range(
        &self,
        start: Option<&CanonicalOrderKey>,
        end: Option<&CanonicalOrderKey>,
    ) -> Result<&[StandardRecord], StoreError> {
        use std::ops::Bound;
        let s = start.map(Bound::Included).unwrap_or(Bound::Unbounded);
        let e = end.map(Bound::Included).unwrap_or(Bound::Unbounded);
        let start_idx = match s {
            Bound::Included(k) => self.records.partition_point(|r| &r.order_key < k),
            Bound::Excluded(k) => self.records.partition_point(|r| &r.order_key <= k),
            Bound::Unbounded => 0,
        };
        let end_idx = match e {
            Bound::Included(k) => self.records.partition_point(|r| &r.order_key <= k),
            Bound::Excluded(k) => self.records.partition_point(|r| &r.order_key < k),
            Bound::Unbounded => self.records.len(),
        };
        Ok(&self.records[start_idx..end_idx])
    }

    /// 按 ID 查找单条记录。
    pub fn get(&self, id: &RecordId) -> Result<Option<&StandardRecord>, StoreError> {
        Ok(self.by_id.get(id).map(|&i| &self.records[i]))
    }

    /// 记录总数。
    pub fn count(&self) -> Result<u64, StoreError> {
        Ok(self.records.len() as u64)
    }
}

/// 记录 -> JSONL 单行（经契约 DTO，字段顺序确定）。
fn serialize_records(records: &[StandardRecord]) -> Result<String, StoreError> {
    let mut out = String::new();
    for rec in records {
        let dto = bh_record::json::StandardRecordDto::from(rec);
        let line = serde_json::to_string(&dto)
            .map_err(|e| StoreError::Corrupt(format!("record serialize: {e}")))?;
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

fn parse_record_line(line: &str) -> Result<StandardRecord, RecordJsonError> {
    let dto: bh_record::json::StandardRecordDto =
        serde_json::from_str(line).map_err(RecordJsonError::Serde)?;
    StandardRecord::try_from(dto).map_err(RecordJsonError::Dto)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::quality::Quality;
    use bh_domain::time::{Clock, SegmentId};

    fn make_key(n: u8) -> CanonicalOrderKey {
        let scope = bh_domain::scope::AggregationScope::since_charged();
        CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: Some(n as i64),
            entity_key: bh_domain::entity::EntityKey(String::new()),
            record_kind: RecordKind::Sample,
            metric_name: format!("m{n}"),
            scope_key: scope.scope_key(),
            source_id: Id32([n; 32]),
            record_id: Id32([n; 32]),
        }
    }

    fn make_record(n: u8) -> StandardRecord {
        let key = make_key(n);
        let mut values = std::collections::BTreeMap::new();
        values.insert(
            "metric".to_string(),
            bh_record::RecordValue::Str(format!("m{n}")),
        );
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope: bh_domain::scope::AggregationScope::since_charged(),
            time: Some(bh_domain::time::TimePoint::new(
                Clock::WallClock,
                n as i64,
                SegmentId(1),
                bh_domain::time::TimeQuality::Exact,
            )),
            values,
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    // ── 内存后端：基本功能 ──

    #[test]
    fn insert_and_query() {
        let mut store = MemoryStore::new();
        let rec = make_record(1);
        store.insert_batch(std::slice::from_ref(&rec)).unwrap();
        assert_eq!(store.count().unwrap(), 1);
        assert_eq!(store.get(&rec.id).unwrap(), Some(rec));
    }

    #[test]
    fn idempotent_same_content() {
        let mut store = MemoryStore::new();
        let rec = make_record(2);
        store.insert_batch(std::slice::from_ref(&rec)).unwrap();
        store.insert_batch(&[rec]).unwrap();
        assert_eq!(store.count().unwrap(), 1);
    }

    #[test]
    fn scan_range() {
        let mut store = MemoryStore::new();
        let recs: Vec<_> = (0..5).map(make_record).collect();
        store.insert_batch(&recs).unwrap();
        let all = store.scan_range(None, None).unwrap();
        assert_eq!(all.len(), 5);
    }

    // ── 内存后端：冲突检测 ──

    #[test]
    fn conflict_same_id_different_values() {
        let mut store = MemoryStore::new();
        let rec_a = make_record(3);
        let mut rec_b = make_record(3); // 同 ID
        rec_b.values.insert(
            "metric".to_string(),
            bh_record::RecordValue::Str("DIFFERENT".into()),
        );
        store.insert_batch(&[rec_a]).unwrap();
        assert!(matches!(
            store.insert_batch(&[rec_b]),
            Err(StoreError::Conflict(_))
        ));
    }

    #[test]
    fn conflict_same_id_different_order_key() {
        let mut store = MemoryStore::new();
        let rec_a = make_record(4);
        let mut rec_b = make_record(4); // 同 ID
        rec_b.order_key.metric_name = "other".to_string();
        // order_key.record_id 仍为 [4;32]，所以通过内部一致性检查
        store.insert_batch(&[rec_a]).unwrap();
        assert!(matches!(
            store.insert_batch(&[rec_b]),
            Err(StoreError::Conflict(_))
        ));
    }

    #[test]
    fn conflict_different_id_same_order_key() {
        let mut store = MemoryStore::new();
        let rec_a = make_record(5);
        let mut rec_b = make_record(6);
        rec_b.order_key = rec_a.order_key.clone(); // 同排序键不同 ID
                                                   // order_key.record_id=[5;32] != rec.id=[6;32] → KeyIdMismatch
        store.insert_batch(&[rec_a]).unwrap();
        assert!(matches!(
            store.insert_batch(&[rec_b]),
            Err(StoreError::KeyIdMismatch { .. })
        ));
    }

    #[test]
    fn key_id_mismatch_detected() {
        let mut store = MemoryStore::new();
        let mut rec = make_record(7);
        rec.order_key.record_id = Id32([99; 32]); // 不一致
        assert!(matches!(
            store.insert_batch(&[rec]),
            Err(StoreError::KeyIdMismatch { .. })
        ));
        // 验证失败后 store 为空
        assert_eq!(store.count().unwrap(), 0);
    }

    #[test]
    fn invalid_record_rejected() {
        let mut store = MemoryStore::new();
        let mut rec = make_record(17);
        rec.values
            .insert("bad".to_string(), bh_record::RecordValue::Float(f64::NAN));
        assert!(matches!(
            store.insert_batch(&[rec]),
            Err(StoreError::InvalidRecord(_))
        ));
    }

    // ── 内存后端：批内冲突与原子性 ──

    #[test]
    fn batch_internal_conflict_detected() {
        let mut store = MemoryStore::new();
        let rec_a = make_record(8);
        let mut rec_b = make_record(8);
        rec_b.values.insert(
            "metric".to_string(),
            bh_record::RecordValue::Str("DIFFERENT".into()),
        );
        assert!(matches!(
            store.insert_batch(&[rec_a, rec_b]),
            Err(StoreError::Conflict(_))
        ));
        assert_eq!(store.count().unwrap(), 0, "半批不得留下");
    }

    #[test]
    fn batch_atomic_no_partial_commit() {
        let mut store = MemoryStore::new();
        let good1 = make_record(10);
        let good2 = make_record(11);
        let mut bad = make_record(12);
        // bad 与 good1 同 ID 不同内容
        bad.id = good1.id;
        bad.order_key = good1.order_key.clone();
        bad.values.insert(
            "metric".to_string(),
            bh_record::RecordValue::Str("CORRUPT".into()),
        );

        assert!(store.insert_batch(&[good1, good2, bad]).is_err());
        assert_eq!(store.count().unwrap(), 0, "批次失败后不得留下任何记录");
    }

    #[test]
    fn batch_idempotent_duplicates_ok() {
        let mut store = MemoryStore::new();
        let rec = make_record(30);
        store
            .insert_batch(&[rec.clone(), rec.clone(), rec])
            .unwrap();
        assert_eq!(store.count().unwrap(), 1);
    }

    // ── case 生命周期（R3-06） ──

    fn temp_case_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bh-store-test-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        dir
    }

    #[test]
    fn case_build_seal_open_roundtrip() {
        let dir = temp_case_dir("roundtrip");
        let recs: Vec<_> = (0..4).map(make_record).collect();

        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&recs[..2]).unwrap();
        builder.insert_batch(&recs[2..]).unwrap();
        let sealed = builder.seal().unwrap();
        assert!(dir.exists());
        assert!(!dir.with_extension("building").exists());

        let reader = sealed.open_reader().unwrap();
        assert_eq!(reader.count().unwrap(), 4);
        // 稳定排序：按 order_key 排序返回
        let all = reader.scan_range(None, None).unwrap();
        let times: Vec<Option<i64>> = all.iter().map(|r| r.order_key.optional_time).collect();
        assert_eq!(times, vec![Some(0), Some(1), Some(2), Some(3)]);
        // 按 ID 查询
        assert_eq!(
            reader
                .get(&recs[1].id)
                .unwrap()
                .unwrap()
                .order_key
                .optional_time,
            Some(1)
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn case_content_is_deterministic() {
        let dir_a = temp_case_dir("det-a");
        let dir_b = temp_case_dir("det-b");
        let recs: Vec<_> = (0..3).map(make_record).collect();
        // 故意乱序 + 分批
        let mut b1 = CaseBuilder::new(&dir_a).unwrap();
        b1.insert_batch(&[recs[2].clone(), recs[0].clone()])
            .unwrap();
        b1.insert_batch(&[recs[1].clone()]).unwrap();
        b1.seal().unwrap();
        // 正序一批
        let mut b2 = CaseBuilder::new(&dir_b).unwrap();
        b2.insert_batch(&recs).unwrap();
        b2.seal().unwrap();

        let a = std::fs::read_to_string(dir_a.join(RECORDS_FILE)).unwrap();
        let b = std::fs::read_to_string(dir_b.join(RECORDS_FILE)).unwrap();
        assert_eq!(a, b, "记录字节内容必须与写入顺序无关（规范排序后序列化）");

        std::fs::remove_dir_all(&dir_a).unwrap();
        std::fs::remove_dir_all(&dir_b).unwrap();
    }

    #[test]
    fn case_not_published_on_insert_failure() {
        let dir = temp_case_dir("nopublish");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        let rec_a = make_record(40);
        let mut rec_b = make_record(40);
        rec_b.values.insert(
            "metric".to_string(),
            bh_record::RecordValue::Str("X".into()),
        );
        assert!(builder.insert_batch(&[rec_a, rec_b]).is_err());
        drop(builder); // 不 seal
        assert!(!dir.exists(), "致命失败不得发布 case");
        assert!(
            dir.with_extension("building").exists(),
            "临时目录保留供排查"
        );

        std::fs::remove_dir_all(dir.with_extension("building")).unwrap();
    }

    #[test]
    fn case_cancel_cleans_up() {
        let dir = temp_case_dir("cancel");
        let builder = CaseBuilder::new(&dir).unwrap();
        builder.cancel().unwrap();
        assert!(!dir.exists());
        assert!(!dir.with_extension("building").exists());
    }

    #[test]
    fn case_reader_rejects_tampered_records() {
        let dir = temp_case_dir("tamper");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(50)]).unwrap();
        builder.seal().unwrap();

        // 篡改 records.jsonl（追加一行伪造记录）
        let records_path = dir.join(RECORDS_FILE);
        let mut content = std::fs::read_to_string(&records_path).unwrap();
        content.push_str("{}\n");
        std::fs::write(&records_path, content).unwrap();

        assert!(matches!(
            CaseReader::open(&dir),
            Err(StoreError::Corrupt(_))
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn case_reader_rejects_missing_manifest() {
        let dir = temp_case_dir("nomanifest");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(60)]).unwrap();
        let sealed = builder.seal().unwrap();
        std::fs::remove_file(dir.join(MANIFEST_FILE)).unwrap();
        assert!(matches!(
            sealed.open_reader(),
            Err(StoreError::Io(_)) | Err(StoreError::Corrupt(_))
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ── R2-08：case 读取语义负例与合法往返 ──

    /// 篡改 records.jsonl 的 scope_key（语义违规）并**同步重算 manifest 哈希**——
    /// 必须命中记录级语义校验（契约违规），而不是只被哈希前置挡住。
    #[test]
    fn case_reader_rejects_semantic_violation_after_rehash() {
        let dir = temp_case_dir("semantic");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(70)]).unwrap();
        builder.seal().unwrap();

        tamper_records_and_rehash(&dir, |content| {
            content.replace(
                "\"scope_key\":\"sv1|c|~|~|~\"",
                "\"scope_key\":\"sv1|r|~|~|~\"",
            )
        });
        match CaseReader::open(&dir) {
            Err(StoreError::Corrupt(msg)) => {
                assert!(
                    msg.contains("contract violation"),
                    "必须命中记录级语义校验（scope_key 漂移），实际: {msg}"
                );
                assert!(!msg.contains("sha256"), "不得只被哈希前置挡住");
            }
            other => panic!("应命中语义校验失败，实际: {:?}", other.err()),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 篡改 records.jsonl 并**同步重算 manifest 哈希**（R2-08 审核返修 helper）：
    /// 穿透哈希前置，让 CaseReader::open 命中记录级语义／契约校验。
    fn tamper_records_and_rehash(dir: &Path, rewrite: impl Fn(&str) -> String) {
        let records_path = dir.join(RECORDS_FILE);
        let content = std::fs::read_to_string(&records_path).unwrap();
        let tampered = rewrite(&content);
        assert_ne!(content, tampered, "篡改必须生效");
        std::fs::write(&records_path, &tampered).unwrap();
        let manifest_path = dir.join(MANIFEST_FILE);
        let mut manifest: CaseManifest =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        manifest.records_sha256 = sha256_hex(tampered.as_bytes());
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
    }

    /// 审核返修 B-1：Quality 改为非 High 且 `evidence_reason=null` + 重算哈希
    /// ——必须在 Quality 语义／契约校验拒绝，错误不得只是 sha256 不匹配。
    #[test]
    fn case_reader_rejects_non_high_quality_without_reason_after_rehash() {
        let dir = temp_case_dir("quality-sem");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(71)]).unwrap();
        builder.seal().unwrap();

        // make_record 的 Quality::measured() 序列化为 "evidence":"high" + "evidence_reason":null；
        // 改成 medium 即构造"非 High 无 reason"的 N1=2 违规状态
        tamper_records_and_rehash(&dir, |content| {
            content.replace("\"evidence\":\"high\"", "\"evidence\":\"medium\"")
        });
        match CaseReader::open(&dir) {
            Err(StoreError::Corrupt(msg)) => {
                assert!(
                    msg.contains("contract violation"),
                    "必须命中 Quality 语义／契约校验，实际: {msg}"
                );
                assert!(!msg.contains("sha256"), "不得只是 sha256 不匹配: {msg}");
            }
            other => panic!("应命中 Quality 语义拒绝，实际: {:?}", other.err()),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 审核返修 B-2：scope 改为非法领域组合（custom + 空白 label）+ 重算哈希
    /// ——必须在 DTO／领域受验边界拒绝，不得靠 scope_key 漂移或哈希前置挡住。
    #[test]
    fn case_reader_rejects_invalid_scope_combo_after_rehash() {
        let dir = temp_case_dir("scope-sem");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(72)]).unwrap();
        builder.seal().unwrap();

        tamper_records_and_rehash(&dir, |content| {
            content
                .replace("\"kind\":\"since_charged\"", "\"kind\":\"custom\"")
                .replace("\"label\":null", "\"label\":\"   \"")
        });
        match CaseReader::open(&dir) {
            Err(StoreError::Corrupt(msg)) => {
                assert!(
                    msg.contains("contract violation") && msg.contains("scope"),
                    "必须命中 scope 领域受验（custom+空白 label），实际: {msg}"
                );
                assert!(!msg.contains("sha256"), "不得只是 sha256 不匹配: {msg}");
                assert!(
                    !msg.contains("scope_key"),
                    "不得靠 scope_key 漂移检查挡下: {msg}"
                );
            }
            other => panic!("应命中 scope 领域拒绝，实际: {:?}", other.err()),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 合法 JSON→Rust→case→查询往返：custom scope（带锚点）+ High+登记 reason。
    #[test]
    fn legal_json_to_case_query_roundtrip() {
        use bh_domain::quality::{EvidenceStrength, ParseQuality, ReasonCode, RegisteredReason};
        use bh_domain::scope::AggregationScope;
        use bh_domain::time::{TimePoint, TimeQuality};

        let anchor = TimePoint::new(Clock::WallClock, 100, SegmentId(1), TimeQuality::Exact);
        let anchor_end = TimePoint::new(Clock::WallClock, 200, SegmentId(1), TimeQuality::Exact);
        let scope = AggregationScope::try_custom("win", Some(anchor), Some(anchor_end)).unwrap();
        let quality = Quality::try_new(
            EvidenceStrength::High,
            Some(ReasonCode::new(RegisteredReason::DerivedComputation)),
            ParseQuality::Complete,
        )
        .unwrap();
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: Some(100),
            entity_key: bh_domain::entity::EntityKey(String::new()),
            record_kind: RecordKind::Sample,
            metric_name: "m-roundtrip".to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([71; 32]),
            record_id: Id32([72; 32]),
        };
        let mut values = std::collections::BTreeMap::new();
        values.insert("metric".to_string(), bh_record::RecordValue::Int(1));
        let record = StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: Some(TimePoint::new(
                Clock::WallClock,
                100,
                SegmentId(1),
                TimeQuality::Exact,
            )),
            values,
            quality,
            // warnings 随合法往返全链贯通（JSON→case→查询）
            warnings: vec!["SDK_VERSION_UNKNOWN".to_string()],
        };
        record.validate().unwrap();

        // JSON 契约往返
        let env = bh_record::Envelope::new("r2-08-roundtrip".to_string(), vec![record.clone()]);
        let back = bh_record::Envelope::from_json(&env.to_json().unwrap()).unwrap();
        assert_eq!(back.records[0], record);

        // case 写入/封存/重开/查询
        let dir = temp_case_dir("legal-roundtrip");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(std::slice::from_ref(&record)).unwrap();
        builder.seal().unwrap();
        let reader = CaseReader::open(&dir).unwrap();
        assert_eq!(reader.get(&record.id).unwrap(), Some(&record));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ── M0-2：manifest / capabilities 契约（合法往返 + 有效负例 + 防漂移） ──

    fn sample_manifest() -> CaseManifest {
        CaseManifest {
            schema_version: MANIFEST_SCHEMA_VERSION.to_string(),
            layout: CASE_LAYOUT_VERSION.to_string(),
            projection: "records/v1".to_string(),
            record_count: 3,
            records_sha256: "ab".repeat(32),
        }
    }

    fn sample_capabilities() -> CaseCapabilities {
        CaseCapabilities {
            schema_version: CAPABILITIES_SCHEMA_VERSION.to_string(),
            parse: CapabilityStatus::Partial,
            capabilities: vec![
                CapabilityEntry {
                    name: "checkin.records".into(),
                    status: CapabilityStatus::Complete,
                },
                CapabilityEntry {
                    name: "device.metadata".into(),
                    status: CapabilityStatus::Partial,
                },
            ],
        }
    }

    #[test]
    fn manifest_json_roundtrip() {
        let m = sample_manifest();
        let json = serde_json::to_string_pretty(&m).unwrap();
        let back: CaseManifest = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m, "manifest 合法 JSON 往返必须一致");
    }

    #[test]
    fn manifest_missing_field_rejected() {
        let json = serde_json::to_value(sample_manifest()).unwrap();
        for field in [
            "schema_version",
            "layout",
            "projection",
            "record_count",
            "records_sha256",
        ] {
            let mut v = json.clone();
            v.as_object_mut().unwrap().remove(field);
            let err = serde_json::from_value::<CaseManifest>(v).err();
            assert!(err.is_some(), "缺字段 {field} 必须拒绝");
        }
    }

    #[test]
    fn manifest_unknown_field_rejected() {
        let mut v = serde_json::to_value(sample_manifest()).unwrap();
        v.as_object_mut()
            .unwrap()
            .insert("timestamp".into(), serde_json::json!(1));
        let err = serde_json::from_value::<CaseManifest>(v).err();
        assert!(err.is_some(), "未知字段必须拒绝（禁止未知字段）");
    }

    #[test]
    fn manifest_illegal_hash_rejected() {
        let json = serde_json::to_value(sample_manifest()).unwrap();
        for bad in [
            "zz".repeat(32), // 非十六进制
            "ab".repeat(31), // 62 位，长度不足
            "ab".repeat(33), // 66 位，长度超限
            "AB".repeat(32), // 大写非规范
            String::new(),   // 空串
        ] {
            let mut v = json.clone();
            v["records_sha256"] = serde_json::Value::String(bad.clone());
            let err = serde_json::from_value::<CaseManifest>(v).err();
            assert!(err.is_some(), "非法 records_sha256 必须拒绝: {bad:?}");
        }
    }

    #[test]
    fn manifest_schema_generation_is_stable() {
        // 签入 schema 与代码生成结果一致（防漂移；trim_end 口径与 records schema 一致）。
        let schema = serde_json::to_string_pretty(&schemars::schema_for!(CaseManifest)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/manifest-v1.schema.json"
        );
        let checked_in =
            std::fs::read_to_string(path).expect("contracts/manifest-v1.schema.json 已签入");
        assert_eq!(
            schema.trim_end(),
            checked_in.trim_end(),
            "contracts/manifest-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn capabilities_json_roundtrip() {
        let caps = sample_capabilities();
        let json = serde_json::to_string_pretty(&caps).unwrap();
        let back: CaseCapabilities = serde_json::from_str(&json).unwrap();
        assert_eq!(back, caps, "capabilities 合法 JSON 往返必须一致");
    }

    #[test]
    fn capabilities_missing_field_rejected() {
        let json = serde_json::to_value(sample_capabilities()).unwrap();
        for field in ["schema_version", "parse", "capabilities"] {
            let mut v = json.clone();
            v.as_object_mut().unwrap().remove(field);
            let err = serde_json::from_value::<CaseCapabilities>(v).err();
            assert!(err.is_some(), "缺字段 {field} 必须拒绝");
        }
        // 项内缺 name / status 同样拒绝
        for field in ["name", "status"] {
            let mut v = json.clone();
            v["capabilities"][0].as_object_mut().unwrap().remove(field);
            let err = serde_json::from_value::<CaseCapabilities>(v).err();
            assert!(err.is_some(), "能力项缺字段 {field} 必须拒绝");
        }
    }

    #[test]
    fn capabilities_unknown_field_rejected() {
        let mut v = serde_json::to_value(sample_capabilities()).unwrap();
        v.as_object_mut()
            .unwrap()
            .insert("reason".into(), serde_json::json!("free text"));
        let err = serde_json::from_value::<CaseCapabilities>(v).err();
        assert!(err.is_some(), "顶层未知字段必须拒绝（禁止自由文本 reason）");
        let mut v = serde_json::to_value(sample_capabilities()).unwrap();
        v["capabilities"][0]
            .as_object_mut()
            .unwrap()
            .insert("detail".into(), serde_json::json!("x"));
        let err = serde_json::from_value::<CaseCapabilities>(v).err();
        assert!(err.is_some(), "能力项未知字段必须拒绝");
    }

    #[test]
    fn capabilities_illegal_status_rejected() {
        let mut v = serde_json::to_value(sample_capabilities()).unwrap();
        v["parse"] = serde_json::json!("bogus");
        let err = serde_json::from_value::<CaseCapabilities>(v).err();
        assert!(err.is_some(), "非法整体状态必须拒绝");
        let mut v = serde_json::to_value(sample_capabilities()).unwrap();
        v["capabilities"][0]["status"] = serde_json::json!("mostly_complete");
        let err = serde_json::from_value::<CaseCapabilities>(v).err();
        assert!(err.is_some(), "非法项状态必须拒绝");
    }

    #[test]
    fn capabilities_schema_generation_is_stable() {
        // 签入 schema 与代码生成结果一致（防漂移；trim_end 口径与 records schema 一致）。
        let schema =
            serde_json::to_string_pretty(&schemars::schema_for!(CaseCapabilities)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/capabilities-v1.schema.json"
        );
        let checked_in =
            std::fs::read_to_string(path).expect("contracts/capabilities-v1.schema.json 已签入");
        assert_eq!(
            schema.trim_end(),
            checked_in.trim_end(),
            "contracts/capabilities-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    // ── M0-2：CaseReader 严格校验 + seal 能力派生 ──

    #[test]
    fn case_reader_rejects_wrong_manifest_schema_version() {
        let dir = temp_case_dir("badsv");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(80)]).unwrap();
        builder.seal().unwrap();

        let mut manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap())
                .unwrap();
        manifest["schema_version"] = serde_json::json!("manifest/v2");
        std::fs::write(
            dir.join(MANIFEST_FILE),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();

        match CaseReader::open(&dir) {
            Err(StoreError::Corrupt(msg)) => {
                assert!(
                    msg.contains("schema_version"),
                    "必须校验 schema_version=manifest/v1，实际: {msg}"
                );
            }
            other => panic!(
                "应拒绝非法 manifest schema_version，实际: {:?}",
                other.err()
            ),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn case_reader_rejects_unknown_manifest_field() {
        let dir = temp_case_dir("badunknown");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(81)]).unwrap();
        builder.seal().unwrap();

        let mut manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap())
                .unwrap();
        manifest["created_at"] = serde_json::json!("2026-11-05");
        std::fs::write(
            dir.join(MANIFEST_FILE),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();

        match CaseReader::open(&dir) {
            Err(StoreError::Corrupt(msg)) => {
                assert!(
                    msg.contains("manifest parse"),
                    "未知字段必须在 manifest 解析层拒绝，实际: {msg}"
                );
            }
            other => panic!("应拒绝未知 manifest 字段，实际: {:?}", other.err()),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 指定 metric/quality 的记录（能力类别派生测试用）。
    fn make_categorized_record(n: u8, metric: &str, quality: Quality) -> StandardRecord {
        let mut rec = make_record(n);
        rec.order_key.metric_name = metric.to_string();
        rec.quality = quality;
        rec
    }

    #[test]
    fn seal_derives_capabilities_from_records() {
        use bh_domain::quality::RegisteredReason;
        let dir = temp_case_dir("caps");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        let recs = [
            make_categorized_record(90, "container.metadata", Quality::measured()),
            make_categorized_record(
                91,
                "device.metadata",
                Quality::partial(RegisteredReason::PartialData),
            ),
            make_categorized_record(92, "checkin.meta", Quality::measured()),
            make_categorized_record(93, "power.use.app", Quality::measured()),
        ];
        builder.insert_batch(&recs).unwrap();
        builder.seal().unwrap();

        let caps: CaseCapabilities =
            serde_json::from_str(&std::fs::read_to_string(dir.join(CAPABILITIES_FILE)).unwrap())
                .unwrap();
        assert_eq!(caps.schema_version, CAPABILITIES_SCHEMA_VERSION);
        assert_eq!(
            caps.parse,
            CapabilityStatus::Partial,
            "任一记录 partial → 整体 partial"
        );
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
            ],
            "按 name 稳定排序；任一对应记录 partial → 该项 partial"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn seal_omits_capability_categories_without_records() {
        let dir = temp_case_dir("caps-omit");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder
            .insert_batch(&[make_categorized_record(
                94,
                "container.metadata",
                Quality::measured(),
            )])
            .unwrap();
        builder.seal().unwrap();

        let caps: CaseCapabilities =
            serde_json::from_str(&std::fs::read_to_string(dir.join(CAPABILITIES_FILE)).unwrap())
                .unwrap();
        assert_eq!(caps.parse, CapabilityStatus::Complete);
        assert_eq!(
            caps.capabilities
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            vec!["container.metadata"],
            "没有对应记录的类别不得虚构输出"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn empty_case_capabilities_are_unsupported() {
        let dir = temp_case_dir("caps-empty");
        let builder = CaseBuilder::new(&dir).unwrap();
        builder.seal().unwrap();

        let caps: CaseCapabilities =
            serde_json::from_str(&std::fs::read_to_string(dir.join(CAPABILITIES_FILE)).unwrap())
                .unwrap();
        assert_eq!(
            caps.parse,
            CapabilityStatus::Unsupported,
            "空 case 不虚构 complete"
        );
        assert!(caps.capabilities.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn seal_merges_checkin_projection_partial() {
        // R2-02 返修：记录全部 complete 但 checkin 投影 partial →
        // checkin.records 项与整体 parse 必须 partial（降级 case 完整记录部分解析）
        let dir = temp_case_dir("caps-proj");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder
            .insert_batch(&[
                make_categorized_record(95, "container.metadata", Quality::measured()),
                make_categorized_record(96, "checkin.meta", Quality::measured()),
            ])
            .unwrap();
        builder.set_checkin_projection_parse(Some(ParseQuality::Partial));
        builder.seal().unwrap();

        let caps: CaseCapabilities =
            serde_json::from_str(&std::fs::read_to_string(dir.join(CAPABILITIES_FILE)).unwrap())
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
                ("checkin.records", CapabilityStatus::Partial),
                ("container.metadata", CapabilityStatus::Complete),
            ],
            "投影 partial 时 checkin.records 项必须 partial，记录 partial 规则保留"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn case_reader_capabilities_roundtrip() {
        // 合法往返：封存 capabilities 与 CaseReader 只读 getter 一致
        let dir = temp_case_dir("caps-roundtrip");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder
            .insert_batch(&[
                make_categorized_record(97, "device.metadata", Quality::measured()),
                make_categorized_record(98, "battery.time", Quality::measured()),
            ])
            .unwrap();
        builder.set_checkin_projection_parse(Some(ParseQuality::Complete));
        builder.seal().unwrap();

        let file: CaseCapabilities =
            serde_json::from_str(&std::fs::read_to_string(dir.join(CAPABILITIES_FILE)).unwrap())
                .unwrap();
        let reader = CaseReader::open(&dir).unwrap();
        assert_eq!(reader.capabilities(), &file, "getter 必须返回封存能力报告");
        assert_eq!(
            reader.capabilities().schema_version,
            CAPABILITIES_SCHEMA_VERSION
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn case_reader_rejects_missing_capabilities() {
        let dir = temp_case_dir("caps-missing");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(82)]).unwrap();
        builder.seal().unwrap();
        std::fs::remove_file(dir.join(CAPABILITIES_FILE)).unwrap();
        match CaseReader::open(&dir) {
            Err(StoreError::Io(_)) | Err(StoreError::Corrupt(_)) => {}
            other => panic!("缺 capabilities.json 必须确定拒绝，实际: {:?}", other.err()),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn case_reader_rejects_unknown_capabilities_field() {
        let dir = temp_case_dir("caps-unknown");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(83)]).unwrap();
        builder.seal().unwrap();

        let mut caps: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(CAPABILITIES_FILE)).unwrap())
                .unwrap();
        caps["reason"] = serde_json::json!("free text");
        std::fs::write(
            dir.join(CAPABILITIES_FILE),
            serde_json::to_string_pretty(&caps).unwrap(),
        )
        .unwrap();

        match CaseReader::open(&dir) {
            Err(StoreError::Corrupt(msg)) => {
                assert!(
                    msg.contains("capabilities parse"),
                    "未知字段必须确定拒绝: {msg}"
                );
            }
            other => panic!("未知 capabilities 字段必须拒绝，实际: {:?}", other.err()),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn case_reader_rejects_wrong_capabilities_schema_version() {
        let dir = temp_case_dir("caps-badsv");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(84)]).unwrap();
        builder.seal().unwrap();

        let mut caps: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(CAPABILITIES_FILE)).unwrap())
                .unwrap();
        caps["schema_version"] = serde_json::json!("capabilities/v2");
        std::fs::write(
            dir.join(CAPABILITIES_FILE),
            serde_json::to_string_pretty(&caps).unwrap(),
        )
        .unwrap();

        match CaseReader::open(&dir) {
            Err(StoreError::Corrupt(msg)) => {
                assert!(
                    msg.contains("schema_version"),
                    "必须校验 schema_version=capabilities/v1，实际: {msg}"
                );
            }
            other => panic!(
                "应拒绝非法 capabilities schema_version，实际: {:?}",
                other.err()
            ),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ── M1-8：records 内容身份访问器（tile 缓存身份，只读） ──

    #[test]
    fn records_sha256_accessor_matches_manifest_and_bytes() {
        let dir = temp_case_dir("records-sha-accessor");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder
            .insert_batch(&[make_record(91), make_record(92)])
            .unwrap();
        builder.seal().unwrap();

        let reader = CaseReader::open(&dir).unwrap();
        let manifest: CaseManifest =
            serde_json::from_str(&std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap())
                .unwrap();
        let bytes = std::fs::read(dir.join(RECORDS_FILE)).unwrap();
        assert_eq!(reader.records_sha256(), manifest.records_sha256.as_str());
        assert_eq!(reader.records_sha256(), sha256_hex(&bytes).as_str());
        // 身份来自规范记录字节，不是 case 路径或 mtime：换路径重开得到同一值。
        let moved = temp_case_dir("records-sha-accessor-moved");
        std::fs::rename(&dir, &moved).unwrap();
        let reader2 = CaseReader::open(&moved).unwrap();
        assert_eq!(reader2.records_sha256(), reader.records_sha256());
        std::fs::remove_dir_all(&moved).unwrap();
    }

    #[test]
    fn records_sha256_rejects_tampered_records_before_accessor() {
        let dir = temp_case_dir("records-sha-tampered");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(93)]).unwrap();
        builder.seal().unwrap();

        let path = dir.join(RECORDS_FILE);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.extend_from_slice(b"\n{\"tampered\":true}\n");
        std::fs::write(&path, &bytes).unwrap();
        // 哈希前置失败：访问器不得暴露未校验 manifest 的身份。
        assert!(CaseReader::open(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ── P37：findings 物化旁路 ──

    fn findings_deriver_ok(records: &[StandardRecord], sha: &str) -> Result<String, StoreError> {
        Ok(format!("{{\"sha\":\"{sha}\",\"n\":{}}}", records.len()))
    }

    fn findings_deriver_err(_: &[StandardRecord], _: &str) -> Result<String, StoreError> {
        Err(StoreError::Corrupt(
            "findings deriver injected failure".to_string(),
        ))
    }

    #[test]
    fn seal_with_findings_deriver_writes_document_and_identity() {
        let dir = temp_case_dir("findings-write");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder
            .insert_batch(&[make_record(1), make_record(2)])
            .unwrap();
        builder.set_findings_deriver(Some(findings_deriver_ok));
        let sealed = builder.seal().unwrap();

        let manifest: CaseManifest =
            serde_json::from_str(&std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap())
                .unwrap();
        let doc = std::fs::read_to_string(dir.join(FINDINGS_FILE)).unwrap();
        assert_eq!(
            doc,
            format!(
                "{{\"sha\":\"{}\",\"n\":{}}}",
                manifest.records_sha256, manifest.record_count
            ),
            "findings.json 必须以与 manifest 同源的身份写入"
        );
        let reader = sealed.open_reader().unwrap();
        assert_eq!(reader.findings_document(), Some(doc.as_str()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn seal_without_deriver_omits_findings_file() {
        let dir = temp_case_dir("findings-absent");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(3)]).unwrap();
        let sealed = builder.seal().unwrap();
        assert!(
            !dir.join(FINDINGS_FILE).exists(),
            "无 deriver 不得写 findings.json（P37 前行为）"
        );
        let reader = sealed.open_reader().unwrap();
        assert_eq!(reader.findings_document(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn findings_deriver_error_does_not_publish_case() {
        let dir = temp_case_dir("findings-err");
        let mut builder = CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(&[make_record(4)]).unwrap();
        builder.set_findings_deriver(Some(findings_deriver_err));
        assert!(builder.seal().is_err());
        assert!(!dir.exists(), "deriver 失败不得发布 case");
        assert!(
            dir.with_extension("building").exists(),
            "临时目录保留供排查"
        );
        std::fs::remove_dir_all(dir.with_extension("building")).unwrap();
    }
}
