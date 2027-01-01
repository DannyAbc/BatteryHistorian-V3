//! M1-8 视口查询公开契约（PLAN-P22 / 设计 §9）。
//!
//! 三份版本化 JSON Schema 由 `examples/gen_query_schemas.rs` 从本模块类型生成。
//! direct / indexed 两条路径共用同一请求校验、桶量化、聚合与序列化；frame 不含
//! strategy、tile 命中、耗时等诊断字段，故两路径 stdout 可逐字节相同。

use std::collections::BTreeMap;

use bh_domain::ids::{Id32, RecordKind};
use bh_domain::time::Clock;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const QUERY_SCHEMA_VERSION: &str = "timeline-query/v1";
pub const FRAME_SCHEMA_VERSION: &str = "timeline-frame/v1";
pub const TILE_SCHEMA_VERSION: &str = "timeline-tile/v1";
pub const BUCKET_ORIGIN_US: i64 = 0;
pub const MAX_RECORDS: usize = 1_000_000;
pub const MAX_BUCKETS: usize = 16_384;
pub const MAX_WIDTH_PX: u32 = 16_384;
pub const TILE_WIDTHS: [i64; 7] = [
    1_000, 2_000, 10_000, 100_000, 1_000_000, 10_000_000, 60_000_000,
];
/// 非 interval 族的区间结束时间键（显式实现口径，见执行 result.md）。
/// 只有 aggregation=interval 的请求通过 `end_value_key` 指定结束时间键。
pub const DEFAULT_END_TIME_KEY: &str = "end_us";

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

fn query_version_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    const_string_schema("必须为 \"timeline-query/v1\"。", QUERY_SCHEMA_VERSION)
}

fn frame_version_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    const_string_schema("必须为 \"timeline-frame/v1\"。", FRAME_SCHEMA_VERSION)
}

fn tile_version_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    const_string_schema("必须为 \"timeline-tile/v1\"。", TILE_SCHEMA_VERSION)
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
            description: Some("已校验 manifest 原样 records_sha256。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// 查询时间轴（设计 §4.1：不同时间域不得互相替代）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimeAxis {
    WallClock,
    ElapsedRealtime,
    Uptime,
    KernelMonotonic,
}

impl TimeAxis {
    pub fn as_tag(self) -> &'static str {
        match self {
            TimeAxis::WallClock => "wall_clock",
            TimeAxis::ElapsedRealtime => "elapsed_realtime",
            TimeAxis::Uptime => "uptime",
            TimeAxis::KernelMonotonic => "kernel_monotonic",
        }
    }

    pub fn clock(self) -> Clock {
        match self {
            TimeAxis::WallClock => Clock::WallClock,
            TimeAxis::ElapsedRealtime => Clock::ElapsedRealtime,
            TimeAxis::Uptime => Clock::Uptime,
            TimeAxis::KernelMonotonic => Clock::KernelMonotonic,
        }
    }
}

/// 七类聚合族（设计 §9.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AggregationKind {
    State,
    Event,
    Sample,
    Interval,
    Energy,
    Battery,
    Categorical,
}

impl AggregationKind {
    /// selector 精确匹配的 RecordKind。
    pub fn record_kind(self) -> RecordKind {
        match self {
            AggregationKind::State
            | AggregationKind::Categorical
            | AggregationKind::Interval
            | AggregationKind::Energy => RecordKind::Interval,
            AggregationKind::Sample | AggregationKind::Battery => RecordKind::Sample,
            AggregationKind::Event => RecordKind::Annotation,
        }
    }

    /// 区间族：产生 gap 覆盖语义，且参与 frame.gaps 并集。
    pub fn is_interval_family(self) -> bool {
        matches!(
            self,
            AggregationKind::State
                | AggregationKind::Categorical
                | AggregationKind::Interval
                | AggregationKind::Energy
        )
    }

    /// 数值族：值必须是有限整数或有限浮点。
    pub fn is_numeric_family(self) -> bool {
        matches!(
            self,
            AggregationKind::Sample
                | AggregationKind::Battery
                | AggregationKind::Interval
                | AggregationKind::Energy
        )
    }

    pub fn needs_end_value_key(self) -> bool {
        self == AggregationKind::Interval
    }
}

/// 查询策略：direct 永远从规范记录直算；indexed 使用分区裁剪与精确 tile。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryStrategy {
    Direct,
    Indexed,
}

impl QueryStrategy {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "direct" => Some(QueryStrategy::Direct),
            "indexed" => Some(QueryStrategy::Indexed),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            QueryStrategy::Direct => "direct",
            QueryStrategy::Indexed => "indexed",
        }
    }
}

/// 单条 series 的完整 selector。所有字段均为精确匹配，不模糊、不回填。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesRequest {
    /// 请求内唯一且非空；frame 的 series 按此字典序输出，而非请求顺序。
    pub series_id: String,
    pub metric_name: String,
    /// values 中的值键。
    pub value_key: String,
    /// 仅 interval 族必填：values 中的区间结束时间键（Int，微秒）。
    /// 其余族必须为空。
    pub end_value_key: Option<String>,
    pub entity_key: String,
    pub scope_key: String,
    /// 64 位十六进制 source_id。
    pub source_id: String,
    pub segment_id: u32,
    pub aggregation: AggregationKind,
}

impl SeriesRequest {
    /// tile key 的身份部分：axis 之外的完整 selector + aggregation。
    pub fn selector_identity(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.metric_name,
            self.value_key,
            self.end_value_key.as_deref().unwrap_or("~"),
            self.entity_key,
            self.scope_key,
            self.source_id,
            self.segment_id,
            self.aggregation.as_tag()
        )
    }
}

impl AggregationKind {
    pub fn as_tag(self) -> &'static str {
        match self {
            AggregationKind::State => "state",
            AggregationKind::Event => "event",
            AggregationKind::Sample => "sample",
            AggregationKind::Interval => "interval",
            AggregationKind::Energy => "energy",
            AggregationKind::Battery => "battery",
            AggregationKind::Categorical => "categorical",
        }
    }
}

/// 视口查询请求（timeline-query/v1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimelineQuery {
    /// 必须为 "timeline-query/v1"。
    #[schemars(schema_with = "query_version_schema")]
    pub schema_version: String,
    pub axis: TimeAxis,
    /// 半开窗口 [from_us, to_us)。
    pub from_us: i64,
    pub to_us: i64,
    pub target_width_px: u32,
    pub series: Vec<SeriesRequest>,
}

impl TimelineQuery {
    pub fn validate(&self) -> Result<(), QueryError> {
        if self.schema_version != QUERY_SCHEMA_VERSION {
            return Err(QueryError::InputCorrupt(format!(
                "unsupported timeline query schema_version: {}",
                self.schema_version
            )));
        }
        if self.from_us >= self.to_us {
            return Err(QueryError::InputCorrupt(format!(
                "window requires from_us < to_us, got {}..{}",
                self.from_us, self.to_us
            )));
        }
        if self.target_width_px == 0 || self.target_width_px > MAX_WIDTH_PX {
            return Err(QueryError::InputCorrupt(format!(
                "target_width_px must be 1..={MAX_WIDTH_PX}, got {}",
                self.target_width_px
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for (i, s) in self.series.iter().enumerate() {
            if s.series_id.trim().is_empty() {
                return Err(QueryError::InputCorrupt(format!(
                    "series[{i}].series_id must not be empty"
                )));
            }
            if !seen.insert(s.series_id.as_str()) {
                return Err(QueryError::InputCorrupt(format!(
                    "duplicate series_id: {}",
                    s.series_id
                )));
            }
            if s.metric_name.is_empty() || s.value_key.is_empty() {
                return Err(QueryError::InputCorrupt(format!(
                    "series[{i}] metric_name/value_key must not be empty"
                )));
            }
            if Id32::from_hex(&s.source_id).is_none() {
                return Err(QueryError::InputCorrupt(format!(
                    "series[{}].source_id must be 64 hex characters",
                    s.series_id
                )));
            }
            if s.aggregation.needs_end_value_key() {
                match s.end_value_key.as_deref() {
                    Some(k) if !k.is_empty() => {}
                    _ => {
                        return Err(QueryError::InputCorrupt(format!(
                            "series[{}] (interval) requires non-empty end_value_key",
                            s.series_id
                        )))
                    }
                }
            } else if s.end_value_key.is_some() {
                return Err(QueryError::InputCorrupt(format!(
                    "series[{}] ({}) must not carry end_value_key",
                    s.series_id,
                    s.aggregation.as_tag()
                )));
            }
        }
        Ok(())
    }

    /// bucket_us = ceil((to-from)/target_width_px)，中间用 i128 并收窄。
    pub fn bucket_us(&self) -> Result<i64, QueryError> {
        let span = self.to_us as i128 - self.from_us as i128;
        let width = self.target_width_px as i128;
        let q = span.div_euclid(width);
        let r = span.rem_euclid(width);
        let bucket = if r == 0 { q } else { q + 1 };
        i64::try_from(bucket)
            .map_err(|_| QueryError::ResourceLimit("bucket_us exceeds i64 range".to_string()))
    }

    /// origin=0 对齐、与窗口相交的桶 index 范围 [first, last_exclusive)。
    pub fn bucket_indices(&self, bucket_us: i64) -> Result<(i64, i64), QueryError> {
        let b = bucket_us as i128;
        let first = (self.from_us as i128).div_euclid(b);
        let last_exclusive = (self.to_us as i128 - 1).div_euclid(b) + 1;
        let count = last_exclusive - first;
        if count > MAX_BUCKETS as i128 {
            return Err(QueryError::ResourceLimit(format!(
                "bucket count {count} exceeds {MAX_BUCKETS}"
            )));
        }
        Ok((
            i64::try_from(first)
                .map_err(|_| QueryError::ResourceLimit("bucket index overflow".to_string()))?,
            i64::try_from(last_exclusive)
                .map_err(|_| QueryError::ResourceLimit("bucket index overflow".to_string()))?,
        ))
    }
}

/// 缺失覆盖区间（半开）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gap {
    pub start_us: i64,
    pub end_us: i64,
}

/// 聚合数值：整数保持 i64 精确，浮点只接受有限 f64；整数/浮点混合统一转 f64。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AggNumber {
    Int(i64),
    Float(f64),
}

impl AggNumber {
    pub fn as_f64(self) -> f64 {
        match self {
            AggNumber::Int(i) => i as f64,
            AggNumber::Float(f) => f,
        }
    }

    pub fn is_finite(self) -> bool {
        match self {
            AggNumber::Int(_) => true,
            AggNumber::Float(f) => f.is_finite(),
        }
    }
}

/// 类型化聚合值。bucket 与 window total 共用同一形状；tile 缓存也存此形状，
/// 其中 numerator/denominator 等分子分母保持精确，average 为最终派生字段。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "aggregation", rename_all = "snake_case")]
pub enum AggregationValue {
    State {
        durations_us: BTreeMap<String, i64>,
        count: u64,
        first_state: Option<String>,
        last_state: Option<String>,
        gaps: Vec<Gap>,
    },
    Event {
        count: u64,
        first_us: Option<i64>,
        last_us: Option<i64>,
    },
    Sample {
        count: u64,
        sum: AggNumber,
        average: Option<f64>,
        min: Option<AggNumber>,
        max: Option<AggNumber>,
        first_us: Option<i64>,
        last_us: Option<i64>,
    },
    Interval {
        count: u64,
        numerator: AggNumber,
        denominator_us: i64,
        average: Option<f64>,
        min: Option<AggNumber>,
        max: Option<AggNumber>,
        covered_us: i64,
        gaps: Vec<Gap>,
    },
    Energy {
        count: u64,
        numerator: AggNumber,
        energy_us_units: AggNumber,
        denominator_us: i64,
        average: Option<f64>,
        min: Option<AggNumber>,
        max: Option<AggNumber>,
        covered_us: i64,
        gaps: Vec<Gap>,
    },
    Battery {
        count: u64,
        first: Option<AggNumber>,
        last: Option<AggNumber>,
        min: Option<AggNumber>,
        max: Option<AggNumber>,
        first_us: Option<i64>,
        last_us: Option<i64>,
        jumps: u64,
        jump_us: Vec<i64>,
    },
    Categorical {
        durations_us: BTreeMap<String, i64>,
        count: u64,
        dominant: Option<String>,
        gaps: Vec<Gap>,
    },
}

impl AggregationValue {
    pub fn kind(&self) -> AggregationKind {
        match self {
            AggregationValue::State { .. } => AggregationKind::State,
            AggregationValue::Event { .. } => AggregationKind::Event,
            AggregationValue::Sample { .. } => AggregationKind::Sample,
            AggregationValue::Interval { .. } => AggregationKind::Interval,
            AggregationValue::Energy { .. } => AggregationKind::Energy,
            AggregationValue::Battery { .. } => AggregationKind::Battery,
            AggregationValue::Categorical { .. } => AggregationKind::Categorical,
        }
    }

    pub fn gaps(&self) -> &[Gap] {
        match self {
            AggregationValue::State { gaps, .. }
            | AggregationValue::Interval { gaps, .. }
            | AggregationValue::Energy { gaps, .. }
            | AggregationValue::Categorical { gaps, .. } => gaps,
            AggregationValue::Event { .. }
            | AggregationValue::Sample { .. }
            | AggregationValue::Battery { .. } => &[],
        }
    }
}

/// 单个展示桶。index 为 origin 对齐的桶序号（不是诊断信息）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bucket {
    pub index: i64,
    pub start_us: i64,
    pub end_us: i64,
    pub value: AggregationValue,
}

/// 一条 series 的 frame 结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesFrame {
    pub series_id: String,
    pub buckets: Vec<Bucket>,
    pub total: AggregationValue,
    /// 该 series 的缺失覆盖（合并相邻区间；非区间族为空）。
    pub gaps: Vec<Gap>,
}

/// timeline-frame/v1。字段序固定，map 键字典序，UTF-8 JSON + 末尾 LF。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimelineFrame {
    #[schemars(schema_with = "frame_version_schema")]
    pub schema_version: String,
    pub axis: TimeAxis,
    pub from_us: i64,
    pub to_us: i64,
    pub bucket_us: i64,
    pub bucket_origin_us: i64,
    pub truncated: bool,
    /// 所有区间族 series gaps 的有序并集；无区间族则为空。
    pub gaps: Vec<Gap>,
    /// 按 series_id 字典序。
    pub series: Vec<SeriesFrame>,
}

/// timeline-tile/v1：可选展示缓存，不属于 case/v1 事实三元组。
/// 身份含已校验 manifest 的 records_sha256 与 query/frame/tile schema 版本。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TileCache {
    #[schemars(schema_with = "tile_version_schema")]
    pub schema_version: String,
    #[schemars(schema_with = "sha256_hex_schema")]
    pub records_sha256: String,
    #[schemars(schema_with = "query_version_schema")]
    pub query_schema_version: String,
    #[schemars(schema_with = "frame_version_schema")]
    pub frame_schema_version: String,
    #[schemars(schema_with = "tile_version_schema")]
    pub tile_schema_version: String,
    /// key 含 axis、完整 selector、aggregation、bucket_us、index；值只存 accumulator。
    pub tiles: BTreeMap<String, AggregationValue>,
}

impl TileCache {
    pub fn new(records_sha256: &str) -> Self {
        Self {
            schema_version: TILE_SCHEMA_VERSION.to_string(),
            records_sha256: records_sha256.to_string(),
            query_schema_version: QUERY_SCHEMA_VERSION.to_string(),
            frame_schema_version: FRAME_SCHEMA_VERSION.to_string(),
            tile_schema_version: TILE_SCHEMA_VERSION.to_string(),
            tiles: BTreeMap::new(),
        }
    }

    /// 文件身份：manifest 原样 records SHA + 三份 schema 版本，缺一即失效。
    pub fn is_valid(&self, records_sha256: &str) -> bool {
        self.schema_version == TILE_SCHEMA_VERSION
            && self.tile_schema_version == TILE_SCHEMA_VERSION
            && self.query_schema_version == QUERY_SCHEMA_VERSION
            && self.frame_schema_version == FRAME_SCHEMA_VERSION
            && self.records_sha256 == records_sha256
            && self.tiles.iter().all(|(k, v)| {
                // key 尾三段为 aggregation|bucket_us|index；值类型必须与键一致。
                let mut parts = k.rsplit('|');
                let _index = parts.next();
                let _bucket_us = parts.next();
                parts.next() == Some(v.kind().as_tag())
            })
    }
}

/// 查询错误（复用 contracts/error-codes.json 登记码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryError {
    /// 命令行用法错误（USAGE，exit 64）。
    Usage(String),
    /// INPUT_CORRUPT（exit 2）：请求 JSON/语义、记录类型或算术约束。
    InputCorrupt(String),
    /// INPUT_IO（exit 2）：case/request I/O、显式 rebuild 删除失败。
    InputIo(String),
    /// RESOURCE_LIMIT（exit 2）。
    ResourceLimit(String),
    /// INTERNAL（exit 5）：内部序列化错误。
    Internal(String),
}

impl QueryError {
    pub fn code(&self) -> &'static str {
        match self {
            QueryError::Usage(_) => "USAGE",
            QueryError::InputCorrupt(_) => "INPUT_CORRUPT",
            QueryError::InputIo(_) => "INPUT_IO",
            QueryError::ResourceLimit(_) => "RESOURCE_LIMIT",
            QueryError::Internal(_) => "INTERNAL",
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            QueryError::Usage(_) => 64,
            QueryError::InputCorrupt(_) | QueryError::InputIo(_) | QueryError::ResourceLimit(_) => {
                2
            }
            QueryError::Internal(_) => 5,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            QueryError::Usage(m)
            | QueryError::InputCorrupt(m)
            | QueryError::InputIo(m)
            | QueryError::ResourceLimit(m)
            | QueryError::Internal(m) => m,
        }
    }
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for QueryError {}
