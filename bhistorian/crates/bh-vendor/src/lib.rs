//! bh-vendor（ADR-D6 选项 3／M4，P29）：vendor-extension/v1 数据契约。
//!
//! 厂商私有数据的适配由厂商自己完成；工具只定义数据契约＋唯一 vendor-input
//! 适配器负责校验与摄入，**不加载、不执行任何厂商代码**（Design §8.2/§8.3）。
//!
//! 红线（ADR-D6／交接 §2）：
//! - 扩展数据走独立旁路，不进入 records/v1 投影、不引起既有 golden diff；
//! - `nature` 一律 `vendor_reported`，`calibrated` 强制 false；不得升格 Measured、
//!   不得与 Estimated 求和/同轴归一化；
//! - 缺口/拒绝走登记错误码与 RegisteredReason，禁自由文本、禁填 0 冒充；
//! - 指纹＝工具当前 vendor-extension-v1.schema.json 内容 SHA-256（编译期内嵌，
//!   沿用 P27 series-metadata 指纹做法）；声明指纹不匹配→确定性拒绝。
//!
//! 输入＝单 JSON 文档（本契约类型）；case 旁路＝canonical NDJSON
//! （首行头＋series 行，compact＋struct 字段序＋metric 字典序＋LF，见
//! `to_canonical_ndjson`）。source_id＝canonical NDJSON 内容 SHA-256
//! （reader 可重算，确定性；P29 decision.md 裁决 2）。
//!
//! schema 由生成链产出并签入（examples/gen_vendor_schemas.rs），防漂移测试
//! `vendor_extension_schema_generation_is_stable`；禁止手写或从 JSON 输出反推。
//!
//! 依赖规则（设计 7.2）：bh-domain＋serde/schemars/sha2；禁止 engine/store/query/UI。

use bh_domain::quality::RegisteredReason;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 契约版本（vendor-extension/v1）。
pub const VENDOR_EXTENSION_SCHEMA_VERSION: &str = "vendor-extension/v1";
/// case 内旁路文件名（canonical NDJSON；records/v1 投影不动）。
pub const VENDOR_EXTENSION_FILE: &str = "vendor-extension.ndjson";
/// 唯一可信摄入适配器标识（ADR-D6）。
pub const VENDOR_ADAPTER_ID: &str = "vendor-input";
/// 标准电池电流指标：正值放电、负值充电；仅由厂商适配器在符号约定已取证时发射。
pub const VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC: &str = "battery.current.charging_negative";

/// 预算上限（P28 §4 提案定稿；超限 INPUT_LIMIT，Design §8.3 资源预算）。
pub const VENDOR_MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// series 数上限。
pub const VENDOR_MAX_SERIES: usize = 256;
/// 单 series samples 数上限。
pub const VENDOR_MAX_SAMPLES_PER_SERIES: usize = 100_000;
/// 全文件 samples 总数上限。
pub const VENDOR_MAX_TOTAL_SAMPLES: usize = 1_000_000;

/// 登记单位词表（厂商负责转换到这些单位；禁自由文本单位）。
///
/// P108（2026-12-26）一次性扩至 15 项：新增 `uV`、`mOhm`、`deci_percent`、`centi_percent`
/// （power_supply 标准电压、电池内阻、0.1% / 0.01% 精度的 SoH 与原始电量）。
/// 改动词表即改契约指纹：须重生成 schema 并同步 fixture。
pub const VENDOR_UNITS: &[&str] = &[
    "uA",
    "mA",
    "mAh",
    "uAh",
    "uV",
    "mV",
    "mOhm",
    "deci_celsius",
    "percent",
    "deci_percent",
    "centi_percent",
    "count",
    "us",
    "ms",
    "s",
];

/// vendor-extension-v1.schema.json 内容（编译期内嵌；生成链产出，指纹确定）。
const VENDOR_SCHEMA: &str = include_str!("../../../contracts/vendor-extension-v1.schema.json");

/// vendor-extension-v1.schema.json 内容 SHA-256（64 位小写十六进制）。
pub fn vendor_extension_schema_fingerprint() -> String {
    let mut hasher = Sha256::new();
    hasher.update(VENDOR_SCHEMA.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// 摄入错误（稳定错误码取 contracts/error-codes.json 登记值；零新码，P28 §3 结论）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VendorError {
    /// INPUT_IO：读取失败。
    Io(String),
    /// INPUT_CORRUPT：格式/字段/校验损坏（含缺 provenance、错 format、非法值）。
    Corrupt(String),
    /// INPUT_LIMIT：超出文件/series/samples 预算。
    Limit(String),
    /// SCHEMA_FINGERPRINT_MISMATCH：声明指纹与工具当前契约指纹不符（首次接线）。
    FingerprintMismatch(String),
    /// UNSUPPORTED_FORMAT：输入类型未实现。
    UnsupportedFormat(String),
}

impl VendorError {
    /// 稳定错误码（contracts/error-codes.json 登记值）。
    pub fn code(&self) -> &'static str {
        match self {
            VendorError::Io(_) => "INPUT_IO",
            VendorError::Corrupt(_) => "INPUT_CORRUPT",
            VendorError::Limit(_) => "INPUT_LIMIT",
            VendorError::FingerprintMismatch(_) => "SCHEMA_FINGERPRINT_MISMATCH",
            VendorError::UnsupportedFormat(_) => "UNSUPPORTED_FORMAT",
        }
    }
}

impl std::fmt::Display for VendorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VendorError::Io(m) => write!(f, "vendor-extension io: {m}"),
            VendorError::Corrupt(m) => write!(f, "vendor-extension corrupt: {m}"),
            VendorError::Limit(m) => write!(f, "vendor-extension limit: {m}"),
            VendorError::FingerprintMismatch(m) => write!(f, "vendor-extension fingerprint: {m}"),
            VendorError::UnsupportedFormat(m) => write!(f, "vendor-extension format: {m}"),
        }
    }
}

impl std::error::Error for VendorError {}

/// 数据性质（ADR-D6：厂商一律 VendorReported；单 variant 枚举在 schema 层强制）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VendorNature {
    /// 厂商提供、尚未独立校准（calibrated 强制 false）。
    VendorReported,
}

/// 来源形态（ADR-D6：bugreport 内厂商私有 section 或随报告 sidecar 文件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceForm {
    /// bugreport 内厂商私有 section（section_name 必填）。
    BugreportSection,
    /// 随报告提供的 sidecar 文件。
    SidecarFile,
}

/// 时间域（bh-domain::time::Clock 四态词表；不同时间域不得互相替代，Design §4.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VendorClock {
    /// 墙上时间（UTC 微秒）。
    WallClock,
    /// Android elapsedRealtime（含深度睡眠）。
    ElapsedRealtime,
    /// Android uptime（不含深度睡眠）。
    Uptime,
    /// 内核单调时钟。
    KernelMonotonic,
}

/// 时间纪元（固定 unix 微秒；i64，Design §4.1 L4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VendorEpoch {
    /// Unix 纪元微秒（i64）。
    UnixUs,
}

/// 必填 provenance（ADR-D6 两层接口对外行；证据等级＝VendorReported＋指纹＋适配器版本＋样本来源）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VendorProvenance {
    /// 来源形态。
    pub source_form: SourceForm,
    /// 样本来源（synthetic_sanitized 或真机机型标识；禁空）。
    pub sample_origin: String,
    /// 采集时间（确定日期字符串；禁当前时间/随机值，Design §8.1）。
    pub collected_at: String,
    /// 厂商私有 section 名（source_form=bugreport_section 时必填；否则显式 null）。
    #[schemars(required, schema_with = "nullable_string_schema")]
    #[serde(deserialize_with = "deserialize_required_option")]
    pub section_name: Option<String>,
}

/// 单个采样点（value＝声明单位下整数；禁 f64 累加，Design §14）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VendorSample {
    /// 时间戳（epoch 微秒，i64）。
    pub t: i64,
    /// 值（声明单位下整数）。
    pub value: i64,
}

/// 缺口声明（禁填 0 冒充；reason_code 取 RegisteredReason 登记值）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VendorGap {
    /// 缺口起（epoch 微秒）。
    pub from: i64,
    /// 缺口止（epoch 微秒）。
    pub to: i64,
    /// 登记原因码（RegisteredReason，禁自由文本）。
    pub reason_code: String,
}

/// 单条厂商 series（独立 source_id → 独立 series，ADR-D6；查询契约无需改动）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VendorSeries {
    /// 指标名（series_id="<metric_name>|<source_id>" 确定性约定，派生非输入）。
    pub metric_name: String,
    /// 实体引用（hardware:battery／package:<name>／uid:<n>）。
    pub entity_ref: String,
    /// 单位（登记词表 VENDOR_UNITS）。
    #[schemars(schema_with = "unit_schema")]
    pub unit: String,
    /// 时间域。
    pub clock: VendorClock,
    /// 时间纪元（固定 unix_us）。
    pub epoch: VendorEpoch,
    /// 有效区间起（epoch 微秒）。
    pub valid_from: i64,
    /// 有效区间止（epoch 微秒；from≤to）。
    pub valid_to: i64,
    /// 采样点（非空；t 单调不减且落在有效区间）。
    pub samples: Vec<VendorSample>,
    /// 缺口声明（可空；reason_code 登记制）。
    pub gaps: Vec<VendorGap>,
    /// series 级登记原因码（VENDOR_EXTENSION/UNCALIBRATED 等）。
    pub reason_code: String,
}

/// vendor-extension/v1 输入文档（自描述头＋series；schema 生成链源头）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "vendor-extension-v1",
    description = "bhistorian 厂商扩展数据契约（vendor-extension/v1，ADR-D6 选项 3；厂商产物是数据不是代码）"
)]
pub struct VendorExtension {
    /// 契约版本，必须为 "vendor-extension/v1"。
    #[schemars(schema_with = "vendor_format_schema")]
    pub format: String,
    /// 工具当前契约指纹（vendor-extension-v1.schema.json 内容 SHA-256，64 位小写 hex）。
    #[schemars(schema_with = "fingerprint_schema")]
    pub schema_fingerprint: String,
    /// 厂商标识（稳定非空，如 huawei/xiaomi/synthetic-vendor）。
    pub vendor_id: String,
    /// vendor-input 适配器版本（整数主版本语义）。
    pub adapter_version: String,
    /// 必填 provenance。
    pub provenance: VendorProvenance,
    /// 数据性质（一律 vendor_reported）。
    pub nature: VendorNature,
    /// 是否经独立校准（强制 false；ADR-D6）。
    pub calibrated: bool,
    /// 厂商 series（非空，≤VENDOR_MAX_SERIES；metric_name 唯一）。
    pub series: Vec<VendorSeries>,
}

/// canonical NDJSON 首行头（输入文档去掉 series；字段序确定）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VendorHeader {
    format: String,
    schema_fingerprint: String,
    vendor_id: String,
    adapter_version: String,
    provenance: VendorProvenance,
    nature: VendorNature,
    calibrated: bool,
}

/// 一次摄入的结果（文档＋内容身份）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorIngest {
    /// 已校验的契约文档。
    pub document: VendorExtension,
    /// 来源 ID＝canonical NDJSON 内容 SHA-256（64 位小写 hex；reader 可重算）。
    pub source_id: String,
}

impl VendorExtension {
    /// 全量校验（确定性；无 I/O、无当前时间/随机数）。
    pub fn validate(&self) -> Result<(), VendorError> {
        if self.format != VENDOR_EXTENSION_SCHEMA_VERSION {
            return Err(VendorError::Corrupt(format!(
                "format must be {VENDOR_EXTENSION_SCHEMA_VERSION}, got {:?}",
                self.format
            )));
        }
        let expected = vendor_extension_schema_fingerprint();
        if self.schema_fingerprint != expected {
            return Err(VendorError::FingerprintMismatch(format!(
                "declared {} != tool current {}",
                self.schema_fingerprint, expected
            )));
        }
        if self.vendor_id.trim().is_empty() {
            return Err(VendorError::Corrupt("vendor_id must not be empty".into()));
        }
        if self.adapter_version.trim().is_empty() {
            return Err(VendorError::Corrupt(
                "adapter_version must not be empty".into(),
            ));
        }
        if self.provenance.sample_origin.trim().is_empty() {
            return Err(VendorError::Corrupt(
                "provenance.sample_origin must not be empty".into(),
            ));
        }
        if self.provenance.collected_at.trim().is_empty() {
            return Err(VendorError::Corrupt(
                "provenance.collected_at must not be empty".into(),
            ));
        }
        match self.provenance.source_form {
            SourceForm::BugreportSection => {
                let ok = self
                    .provenance
                    .section_name
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if !ok {
                    return Err(VendorError::Corrupt(
                        "provenance.section_name required for bugreport_section".into(),
                    ));
                }
            }
            SourceForm::SidecarFile => {
                if let Some(s) = &self.provenance.section_name {
                    if s.trim().is_empty() {
                        return Err(VendorError::Corrupt(
                            "provenance.section_name must be null or non-empty".into(),
                        ));
                    }
                }
            }
        }
        if self.nature != VendorNature::VendorReported {
            return Err(VendorError::Corrupt(
                "nature must be vendor_reported".into(),
            ));
        }
        if self.calibrated {
            return Err(VendorError::Corrupt(
                "calibrated must be false (vendor data not independently calibrated)".into(),
            ));
        }
        if self.series.is_empty() {
            return Err(VendorError::Corrupt("series must not be empty".into()));
        }
        if self.series.len() > VENDOR_MAX_SERIES {
            return Err(VendorError::Limit(format!(
                "series count {} exceeds budget {}",
                self.series.len(),
                VENDOR_MAX_SERIES
            )));
        }
        let mut total_samples = 0usize;
        let mut seen_metrics: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        for s in &self.series {
            if s.metric_name.trim().is_empty() {
                return Err(VendorError::Corrupt(
                    "series.metric_name must not be empty".into(),
                ));
            }
            if !seen_metrics.insert(s.metric_name.as_str()) {
                return Err(VendorError::Corrupt(format!(
                    "duplicate series metric_name {:?}",
                    s.metric_name
                )));
            }
            if s.entity_ref.trim().is_empty() {
                return Err(VendorError::Corrupt(format!(
                    "series {:?}: entity_ref must not be empty",
                    s.metric_name
                )));
            }
            if !VENDOR_UNITS.contains(&s.unit.as_str()) {
                return Err(VendorError::Corrupt(format!(
                    "series {:?}: unit {:?} not registered",
                    s.metric_name, s.unit
                )));
            }
            if s.valid_from > s.valid_to {
                return Err(VendorError::Corrupt(format!(
                    "series {:?}: valid_from > valid_to",
                    s.metric_name
                )));
            }
            if s.samples.is_empty() {
                return Err(VendorError::Corrupt(format!(
                    "series {:?}: samples must not be empty",
                    s.metric_name
                )));
            }
            if s.samples.len() > VENDOR_MAX_SAMPLES_PER_SERIES {
                return Err(VendorError::Limit(format!(
                    "series {:?}: samples count {} exceeds budget {}",
                    s.metric_name,
                    s.samples.len(),
                    VENDOR_MAX_SAMPLES_PER_SERIES
                )));
            }
            total_samples += s.samples.len();
            if total_samples > VENDOR_MAX_TOTAL_SAMPLES {
                return Err(VendorError::Limit(format!(
                    "total samples exceeds budget {VENDOR_MAX_TOTAL_SAMPLES}"
                )));
            }
            let mut prev: Option<i64> = None;
            for p in &s.samples {
                if p.t < s.valid_from || p.t > s.valid_to {
                    return Err(VendorError::Corrupt(format!(
                        "series {:?}: sample t={} outside valid interval [{}, {}]",
                        s.metric_name, p.t, s.valid_from, s.valid_to
                    )));
                }
                if let Some(pt) = prev {
                    if p.t < pt {
                        return Err(VendorError::Corrupt(format!(
                            "series {:?}: sample t not monotonic ({} after {})",
                            s.metric_name, p.t, pt
                        )));
                    }
                }
                prev = Some(p.t);
            }
            for g in &s.gaps {
                if g.from > g.to {
                    return Err(VendorError::Corrupt(format!(
                        "series {:?}: gap from > to",
                        s.metric_name
                    )));
                }
                if g.from < s.valid_from || g.to > s.valid_to {
                    return Err(VendorError::Corrupt(format!(
                        "series {:?}: gap outside valid interval",
                        s.metric_name
                    )));
                }
                if RegisteredReason::from_code(&g.reason_code).is_none() {
                    return Err(VendorError::Corrupt(format!(
                        "series {:?}: gap reason_code {:?} not registered",
                        s.metric_name, g.reason_code
                    )));
                }
            }
            if RegisteredReason::from_code(&s.reason_code).is_none() {
                return Err(VendorError::Corrupt(format!(
                    "series {:?}: reason_code {:?} not registered",
                    s.metric_name, s.reason_code
                )));
            }
        }
        Ok(())
    }

    /// canonical NDJSON 序列化（首行头＋series 行；compact＋struct 字段序＋
    /// metric_name 字典序＋LF＋尾换行；确定性，同输入逐字节一致）。
    pub fn to_canonical_ndjson(&self) -> String {
        let header = VendorHeader {
            format: self.format.clone(),
            schema_fingerprint: self.schema_fingerprint.clone(),
            vendor_id: self.vendor_id.clone(),
            adapter_version: self.adapter_version.clone(),
            provenance: self.provenance.clone(),
            nature: self.nature,
            calibrated: self.calibrated,
        };
        let mut out = serde_json::to_string(&header).expect("vendor header serialize");
        out.push('\n');
        let mut ordered: Vec<&VendorSeries> = self.series.iter().collect();
        ordered.sort_by(|a, b| a.metric_name.cmp(&b.metric_name));
        for s in ordered {
            out.push_str(&serde_json::to_string(s).expect("vendor series serialize"));
            out.push('\n');
        }
        out
    }

    /// series_id 确定性约定（"<metric_name>|<source_id>"，沿用 series-metadata 口径）。
    pub fn series_id(metric_name: &str, source_id: &str) -> String {
        format!("{metric_name}|{source_id}")
    }

    /// samples 总数。
    pub fn total_samples(&self) -> usize {
        self.series.iter().map(|s| s.samples.len()).sum()
    }

    /// gaps 总数（capability-detail vendor 条目 status 依据）。
    pub fn total_gaps(&self) -> usize {
        self.series.iter().map(|s| s.gaps.len()).sum()
    }

    /// 是否存在缺口声明。
    pub fn has_gaps(&self) -> bool {
        self.total_gaps() > 0
    }
}

/// 摄入字节流（预算→解析→校验→canonical 身份）；确定性，无当前时间/随机数。
pub fn ingest_bytes(bytes: &[u8], max_bytes: u64) -> Result<VendorIngest, VendorError> {
    if bytes.len() as u64 > max_bytes {
        return Err(VendorError::Limit(format!(
            "vendor-extension file size {} exceeds budget {}",
            bytes.len(),
            max_bytes
        )));
    }
    if bytes.is_empty() {
        return Err(VendorError::Corrupt("empty vendor-extension input".into()));
    }
    let document: VendorExtension = serde_json::from_slice(bytes)
        .map_err(|e| VendorError::Corrupt(format!("vendor-extension parse: {e}")))?;
    document.validate()?;
    let ndjson = document.to_canonical_ndjson();
    let source_id = sha256_hex(ndjson.as_bytes());
    Ok(VendorIngest {
        document,
        source_id,
    })
}

/// 解析 case 旁路 canonical NDJSON（reader/validate 消费；严格：非 canonical 拒绝）。
pub fn parse_canonical_ndjson(bytes: &[u8]) -> Result<VendorIngest, VendorError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|e| VendorError::Corrupt(format!("vendor-extension ndjson utf8: {e}")))?;
    let mut lines = text.lines();
    let header_line = lines
        .next()
        .ok_or_else(|| VendorError::Corrupt("empty vendor-extension ndjson".into()))?;
    let header: VendorHeader = serde_json::from_str(header_line)
        .map_err(|e| VendorError::Corrupt(format!("vendor-extension header parse: {e}")))?;
    let mut series = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let s: VendorSeries = serde_json::from_str(line)
            .map_err(|e| VendorError::Corrupt(format!("vendor-extension series parse: {e}")))?;
        series.push(s);
    }
    let document = VendorExtension {
        format: header.format,
        schema_fingerprint: header.schema_fingerprint,
        vendor_id: header.vendor_id,
        adapter_version: header.adapter_version,
        provenance: header.provenance,
        nature: header.nature,
        calibrated: header.calibrated,
        series,
    };
    document.validate()?;
    // canonical 形态复核：重序列化必须逐字节一致（保证 source_id 可重算、确定性）。
    if document.to_canonical_ndjson().as_bytes() != bytes {
        return Err(VendorError::Corrupt(
            "vendor-extension ndjson is not canonical".into(),
        ));
    }
    let source_id = sha256_hex(bytes);
    Ok(VendorIngest {
        document,
        source_id,
    })
}

/// SHA-256 十六进制（64 位小写）。
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

// ── schema 辅助（schemars 0.8；先例：series_metadata.rs / capability_detail.rs） ──

fn vendor_format_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(
            VENDOR_EXTENSION_SCHEMA_VERSION.to_string(),
        )]),
        metadata: Some(Box::new(Metadata {
            description: Some("契约版本，必须为 \"vendor-extension/v1\"。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

fn fingerprint_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject, StringValidation};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        string: Some(Box::new(StringValidation {
            pattern: Some("^[0-9a-f]{64}$".to_string()),
            ..Default::default()
        })),
        metadata: Some(Box::new(Metadata {
            description: Some(
                "工具当前契约指纹（vendor-extension-v1.schema.json 内容 SHA-256，64 位小写 hex）。"
                    .to_string(),
            ),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

fn unit_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(
            VENDOR_UNITS
                .iter()
                .map(|u| serde_json::Value::String(u.to_string()))
                .collect(),
        ),
        metadata: Some(Box::new(Metadata {
            description: Some("单位（登记词表；厂商负责转换，禁自由文本）。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

fn nullable_string_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(vec![InstanceType::String, InstanceType::Null].into()),
        metadata: Some(Box::new(Metadata {
            description: Some(
                "厂商私有 section 名（source_form=bugreport_section 时必填；否则显式 null）。"
                    .to_string(),
            ),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// 必填的 Option 字段反序列化：缺失 → 错误（显式 null 合法；沿用 capability_detail 口径）。
fn deserialize_required_option<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: i64, value: i64) -> VendorSample {
        VendorSample { t, value }
    }

    fn series(metric: &str) -> VendorSeries {
        VendorSeries {
            metric_name: metric.to_string(),
            entity_ref: "hardware:battery".to_string(),
            unit: "uA".to_string(),
            clock: VendorClock::WallClock,
            epoch: VendorEpoch::UnixUs,
            valid_from: 1_763_000_000_000_000,
            valid_to: 1_763_003_600_000_000,
            samples: vec![
                sample(1_763_000_000_000_000, -120_000),
                sample(1_763_001_800_000_000, -95_000),
                sample(1_763_003_600_000_000, -110_000),
            ],
            gaps: vec![],
            reason_code: "VENDOR_EXTENSION".to_string(),
        }
    }

    fn doc() -> VendorExtension {
        VendorExtension {
            format: VENDOR_EXTENSION_SCHEMA_VERSION.to_string(),
            schema_fingerprint: vendor_extension_schema_fingerprint(),
            vendor_id: "synthetic-vendor".to_string(),
            adapter_version: "0.1.0".to_string(),
            provenance: VendorProvenance {
                source_form: SourceForm::SidecarFile,
                sample_origin: "synthetic_sanitized".to_string(),
                collected_at: "2026-11-13".to_string(),
                section_name: None,
            },
            nature: VendorNature::VendorReported,
            calibrated: false,
            series: vec![series("battery.current_avg"), series("battery.temperature")],
        }
    }

    #[test]
    fn vendor_extension_schema_generation_is_stable() {
        let generated =
            serde_json::to_string_pretty(&schemars::schema_for!(VendorExtension)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/vendor-extension-v1.schema.json"
        );
        let checked = std::fs::read_to_string(path)
            .expect("contracts/vendor-extension-v1.schema.json 已签入");
        assert_eq!(
            generated.trim_end(),
            checked.trim_end(),
            "vendor-extension-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn fingerprint_is_64_lowercase_hex() {
        let fp = vendor_extension_schema_fingerprint();
        assert_eq!(fp.len(), 64);
        assert!(fp
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn happy_path_validates_and_ingests() {
        let d = doc();
        assert!(d.validate().is_ok());
        let json = serde_json::to_vec(&d).unwrap();
        let ing = ingest_bytes(&json, VENDOR_MAX_FILE_BYTES).unwrap();
        assert_eq!(ing.document, d);
        assert_eq!(ing.source_id.len(), 64);
        assert_eq!(
            ing.source_id,
            sha256_hex(d.to_canonical_ndjson().as_bytes())
        );
    }

    #[test]
    fn wrong_format_rejected() {
        let mut d = doc();
        d.format = "vendor-extension/v2".into();
        let e = d.validate().unwrap_err();
        assert_eq!(e.code(), "INPUT_CORRUPT");
    }

    #[test]
    fn wrong_fingerprint_rejected_with_registered_code() {
        let mut d = doc();
        d.schema_fingerprint = "0".repeat(64);
        let e = d.validate().unwrap_err();
        assert_eq!(e.code(), "SCHEMA_FINGERPRINT_MISMATCH");
    }

    #[test]
    fn missing_provenance_rejected() {
        let d = doc();
        let mut v = serde_json::to_value(&d).unwrap();
        v.as_object_mut().unwrap().remove("provenance");
        let e = ingest_bytes(&serde_json::to_vec(&v).unwrap(), VENDOR_MAX_FILE_BYTES).unwrap_err();
        assert_eq!(e.code(), "INPUT_CORRUPT");
        // 空 sample_origin 亦拒绝
        let mut d2 = doc();
        d2.provenance.sample_origin = "  ".into();
        assert_eq!(d2.validate().unwrap_err().code(), "INPUT_CORRUPT");
    }

    #[test]
    fn bugreport_section_requires_section_name() {
        let mut d = doc();
        d.provenance.source_form = SourceForm::BugreportSection;
        d.provenance.section_name = None;
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_CORRUPT");
        d.provenance.section_name = Some("HUAWEI POWER".into());
        assert!(d.validate().is_ok());
    }

    #[test]
    fn calibrated_true_rejected() {
        let mut d = doc();
        d.calibrated = true;
        let e = d.validate().unwrap_err();
        assert_eq!(e.code(), "INPUT_CORRUPT");
        assert!(e.to_string().contains("calibrated"));
    }

    #[test]
    fn empty_series_rejected() {
        let mut d = doc();
        d.series.clear();
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_CORRUPT");
    }

    #[test]
    fn unregistered_unit_rejected() {
        let mut d = doc();
        d.series[0].unit = "furlongs".into();
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_CORRUPT");
    }

    #[test]
    fn invalid_clock_rejected_at_parse() {
        let d = doc();
        let mut v = serde_json::to_value(&d).unwrap();
        v["series"][0]["clock"] = serde_json::Value::String("local_time".into());
        let e = ingest_bytes(&serde_json::to_vec(&v).unwrap(), VENDOR_MAX_FILE_BYTES).unwrap_err();
        assert_eq!(e.code(), "INPUT_CORRUPT");
    }

    #[test]
    fn p108_new_units_accepted_and_vocabulary_has_no_duplicates() {
        for unit in ["uV", "mOhm", "deci_percent", "centi_percent"] {
            let mut d = doc();
            d.series[0].unit = unit.into();
            d.validate().unwrap_or_else(|e| panic!("{unit}: {e}"));
        }
        assert_eq!(VENDOR_UNITS.len(), 15);
        let mut sorted = VENDOR_UNITS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), VENDOR_UNITS.len());
    }

    #[test]
    fn non_monotonic_samples_rejected() {
        let mut d = doc();
        d.series[0].samples[1].t = d.series[0].samples[0].t - 1;
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_CORRUPT");
    }

    #[test]
    fn sample_outside_interval_rejected() {
        let mut d = doc();
        d.series[0].samples[0].t = d.series[0].valid_from - 1;
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_CORRUPT");
    }

    #[test]
    fn unregistered_reason_code_rejected() {
        let mut d = doc();
        d.series[0].reason_code = "MADE_UP".into();
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_CORRUPT");
        let mut d2 = doc();
        let (vf, vt) = (d2.series[0].valid_from, d2.series[0].valid_to);
        d2.series[0].gaps.push(VendorGap {
            from: vf,
            to: vt,
            reason_code: "FREE_TEXT".into(),
        });
        assert_eq!(d2.validate().unwrap_err().code(), "INPUT_CORRUPT");
    }

    #[test]
    fn duplicate_metric_rejected() {
        let mut d = doc();
        d.series[1].metric_name = d.series[0].metric_name.clone();
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_CORRUPT");
    }

    #[test]
    fn file_budget_enforced() {
        let d = doc();
        let json = serde_json::to_vec(&d).unwrap();
        let e = ingest_bytes(&json, 10).unwrap_err();
        assert_eq!(e.code(), "INPUT_LIMIT");
    }

    #[test]
    fn series_budget_enforced() {
        let mut d = doc();
        d.series = (0..VENDOR_MAX_SERIES + 1)
            .map(|i| series(&format!("m{i}")))
            .collect();
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_LIMIT");
    }

    #[test]
    fn samples_budget_enforced() {
        let mut d = doc();
        let base = d.series[0].valid_from;
        d.series[0].samples = (0..VENDOR_MAX_SAMPLES_PER_SERIES + 1)
            .map(|i| sample(base + i as i64, -1))
            .collect();
        d.series[0].valid_to = base + VENDOR_MAX_SAMPLES_PER_SERIES as i64 + 1;
        assert_eq!(d.validate().unwrap_err().code(), "INPUT_LIMIT");
    }

    #[test]
    fn canonical_ndjson_deterministic_and_sorted() {
        let d = doc();
        let a = d.to_canonical_ndjson();
        let b = d.to_canonical_ndjson();
        assert_eq!(a, b, "同输入逐字节一致");
        assert!(a.ends_with('\n'));
        let lines: Vec<&str> = a.lines().collect();
        assert_eq!(lines.len(), 3, "首行头＋2 series");
        // metric 字典序：battery.current_avg < battery.temperature
        assert!(lines[1].contains("battery.current_avg"));
        assert!(lines[2].contains("battery.temperature"));
        // 头行不含 series
        assert!(!lines[0].contains("\"series\""));
    }

    #[test]
    fn canonical_roundtrip_and_non_canonical_rejected() {
        let d = doc();
        let ing = ingest_bytes(&serde_json::to_vec(&d).unwrap(), VENDOR_MAX_FILE_BYTES).unwrap();
        let ndjson = d.to_canonical_ndjson();
        let back = parse_canonical_ndjson(ndjson.as_bytes()).unwrap();
        assert_eq!(back, ing);
        // 非 canonical（pretty JSON）拒绝
        let pretty = serde_json::to_string_pretty(&d).unwrap();
        let e = parse_canonical_ndjson(pretty.as_bytes()).unwrap_err();
        assert_eq!(e.code(), "INPUT_CORRUPT");
    }

    #[test]
    fn unknown_fields_rejected() {
        let d = doc();
        let mut v = serde_json::to_value(&d).unwrap();
        v["extra"] = serde_json::Value::String("x".into());
        let e = ingest_bytes(&serde_json::to_vec(&v).unwrap(), VENDOR_MAX_FILE_BYTES).unwrap_err();
        assert_eq!(e.code(), "INPUT_CORRUPT");
    }

    #[test]
    fn gap_declaration_accepted() {
        let mut d = doc();
        d.series[0].gaps.push(VendorGap {
            from: 1_763_001_800_000_000,
            to: 1_763_003_600_000_000,
            reason_code: "PARTIAL_DATA".into(),
        });
        d.series[1].reason_code = "UNCALIBRATED".into();
        assert!(d.validate().is_ok());
        assert!(d.has_gaps());
        assert_eq!(d.total_gaps(), 1);
        assert_eq!(d.total_samples(), 6);
    }
}
