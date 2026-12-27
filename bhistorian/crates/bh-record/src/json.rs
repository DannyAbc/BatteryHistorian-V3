//! JSON 契约 DTO（R3-06）：StandardRecord / Envelope 的序列化表示。
//!
//! 设计约束：bh-domain 保持零业务依赖（不引 serde/schemars），
//! 因此序列化表示定义在本 crate，经 `TryFrom` 与领域类型互相转换，
//! 转换时执行全部登记制校验（原因代码、scope 不变量、有限浮点等）。
//! `contracts/records-v1.schema.json` 由 schemars 从本模块生成并签入。

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use bh_domain::entity::EntityKey;
use bh_domain::ids::{Id32, RecordKind};
use bh_domain::order::CanonicalOrderKey;
use bh_domain::quality::{EvidenceStrength, ParseQuality, Quality, ReasonCode};
use bh_domain::scope::{AggregationScope, AggregationScopeKind};
use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};

use crate::{Envelope, RecordValue, StandardRecord};

/// DTO 转换错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordDtoError {
    /// 未登记的原因代码（登记制）。
    UnregisteredReason(String),
    /// ID 不是 64 位小写/大写十六进制。
    InvalidId(String),
    /// 非法 scope 结构（custom 缺标签 / 非 custom 携带标签 / 锚点不变量违背）。
    InvalidScope(String),
    /// 浮点值非有限数。
    NonFiniteFloat,
    /// 领域校验失败（质量不变量、id 一致性等）。
    Invalid(String),
}

impl core::fmt::Display for RecordDtoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RecordDtoError::UnregisteredReason(c) => write!(f, "unregistered reason code: {c}"),
            RecordDtoError::InvalidId(s) => write!(f, "invalid id hex: {s}"),
            RecordDtoError::InvalidScope(s) => write!(f, "invalid scope: {s}"),
            RecordDtoError::NonFiniteFloat => write!(f, "float value must be finite"),
            RecordDtoError::Invalid(s) => write!(f, "invalid record: {s}"),
        }
    }
}

impl std::error::Error for RecordDtoError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClockDto {
    WallClock,
    ElapsedRealtime,
    Uptime,
    KernelMonotonic,
}

impl From<Clock> for ClockDto {
    fn from(c: Clock) -> Self {
        match c {
            Clock::WallClock => ClockDto::WallClock,
            Clock::ElapsedRealtime => ClockDto::ElapsedRealtime,
            Clock::Uptime => ClockDto::Uptime,
            Clock::KernelMonotonic => ClockDto::KernelMonotonic,
        }
    }
}

impl From<ClockDto> for Clock {
    fn from(c: ClockDto) -> Self {
        match c {
            ClockDto::WallClock => Clock::WallClock,
            ClockDto::ElapsedRealtime => Clock::ElapsedRealtime,
            ClockDto::Uptime => Clock::Uptime,
            ClockDto::KernelMonotonic => Clock::KernelMonotonic,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimeQualityDto {
    Exact,
    Anchored,
    Estimated,
    Unresolved,
}

impl From<TimeQuality> for TimeQualityDto {
    fn from(q: TimeQuality) -> Self {
        match q {
            TimeQuality::Exact => TimeQualityDto::Exact,
            TimeQuality::Anchored => TimeQualityDto::Anchored,
            TimeQuality::Estimated => TimeQualityDto::Estimated,
            TimeQuality::Unresolved => TimeQualityDto::Unresolved,
        }
    }
}

impl From<TimeQualityDto> for TimeQuality {
    fn from(q: TimeQualityDto) -> Self {
        match q {
            TimeQualityDto::Exact => TimeQuality::Exact,
            TimeQualityDto::Anchored => TimeQuality::Anchored,
            TimeQualityDto::Estimated => TimeQuality::Estimated,
            TimeQualityDto::Unresolved => TimeQuality::Unresolved,
        }
    }
}

/// 时间点 DTO。墙上时间 value_us 为 UTC 微秒。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TimePointDto {
    pub clock: ClockDto,
    pub value_us: i64,
    pub segment_id: u32,
    pub quality: TimeQualityDto,
}

impl From<TimePoint> for TimePointDto {
    fn from(tp: TimePoint) -> Self {
        Self {
            clock: tp.clock.into(),
            value_us: tp.value_us,
            segment_id: tp.segment_id.0,
            quality: tp.quality.into(),
        }
    }
}

impl From<TimePointDto> for TimePoint {
    fn from(d: TimePointDto) -> Self {
        TimePoint::new(
            d.clock.into(),
            d.value_us,
            SegmentId(d.segment_id),
            d.quality.into(),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AggregationScopeKindDto {
    SinceReset,
    SinceCharged,
    SinceUnplugged,
    Custom,
}

impl From<AggregationScopeKind> for AggregationScopeKindDto {
    fn from(k: AggregationScopeKind) -> Self {
        match k {
            AggregationScopeKind::SinceReset => AggregationScopeKindDto::SinceReset,
            AggregationScopeKind::SinceCharged => AggregationScopeKindDto::SinceCharged,
            AggregationScopeKind::SinceUnplugged => AggregationScopeKindDto::SinceUnplugged,
            AggregationScopeKind::Custom => AggregationScopeKindDto::Custom,
        }
    }
}

impl From<AggregationScopeKindDto> for AggregationScopeKind {
    fn from(k: AggregationScopeKindDto) -> Self {
        match k {
            AggregationScopeKindDto::SinceReset => AggregationScopeKind::SinceReset,
            AggregationScopeKindDto::SinceCharged => AggregationScopeKind::SinceCharged,
            AggregationScopeKindDto::SinceUnplugged => AggregationScopeKind::SinceUnplugged,
            AggregationScopeKindDto::Custom => AggregationScopeKind::Custom,
        }
    }
}

/// 聚合范围 DTO。锚点两端若均存在必须同 clock、同 segment、start <= end
/// （转换时经 `AggregationScope::try_custom` 验证）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AggregationScopeDto {
    pub kind: AggregationScopeKindDto,
    /// 自定义范围标签（kind=custom 时必填且非空白）。
    pub label: Option<String>,
    pub start_anchor: Option<TimePointDto>,
    pub end_anchor: Option<TimePointDto>,
}

impl From<&AggregationScope> for AggregationScopeDto {
    fn from(s: &AggregationScope) -> Self {
        Self {
            kind: s.kind().into(),
            label: s.label().map(str::to_string),
            start_anchor: s.start_anchor().map(Into::into),
            end_anchor: s.end_anchor().map(Into::into),
        }
    }
}

impl TryFrom<AggregationScopeDto> for AggregationScope {
    type Error = RecordDtoError;
    fn try_from(d: AggregationScopeDto) -> Result<Self, Self::Error> {
        // R2-08：统一受验构造，不过滤/不修正输入（空白 label 直接拒绝），
        // 非 custom 携带 label/anchors、锚点不变量由领域边界统一判定。
        AggregationScope::try_new(
            d.kind.into(),
            d.label,
            d.start_anchor.map(Into::into),
            d.end_anchor.map(Into::into),
        )
        .map_err(|e| RecordDtoError::InvalidScope(e.to_string()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecordKindDto {
    Interval,
    Sample,
    Aggregate,
    Entity,
    Annotation,
}

impl From<RecordKind> for RecordKindDto {
    fn from(k: RecordKind) -> Self {
        match k {
            RecordKind::Interval => RecordKindDto::Interval,
            RecordKind::Sample => RecordKindDto::Sample,
            RecordKind::Aggregate => RecordKindDto::Aggregate,
            RecordKind::Entity => RecordKindDto::Entity,
            RecordKind::Annotation => RecordKindDto::Annotation,
        }
    }
}

impl From<RecordKindDto> for RecordKind {
    fn from(k: RecordKindDto) -> Self {
        match k {
            RecordKindDto::Interval => RecordKind::Interval,
            RecordKindDto::Sample => RecordKind::Sample,
            RecordKindDto::Aggregate => RecordKind::Aggregate,
            RecordKindDto::Entity => RecordKind::Entity,
            RecordKindDto::Annotation => RecordKind::Annotation,
        }
    }
}

/// 规范排序键 DTO。ID 为 64 位十六进制（完整 32 字节，不截断）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CanonicalOrderKeyDto {
    pub clock: ClockDto,
    pub segment_id: u32,
    pub optional_time: Option<i64>,
    /// 无实体记录为空字符串。
    pub entity_key: String,
    pub record_kind: RecordKindDto,
    pub metric_name: String,
    pub scope_key: String,
    pub source_id: String,
    pub record_id: String,
}

fn id_to_hex(id: Id32) -> String {
    id.to_hex()
}

fn id_from_hex(s: &str) -> Result<Id32, RecordDtoError> {
    Id32::from_hex(s).ok_or_else(|| RecordDtoError::InvalidId(s.to_string()))
}

impl From<&CanonicalOrderKey> for CanonicalOrderKeyDto {
    fn from(k: &CanonicalOrderKey) -> Self {
        Self {
            clock: k.clock.into(),
            segment_id: k.segment_id.0,
            optional_time: k.optional_time,
            entity_key: k.entity_key.0.clone(),
            record_kind: k.record_kind.into(),
            metric_name: k.metric_name.clone(),
            scope_key: k.scope_key.clone(),
            source_id: id_to_hex(k.source_id),
            record_id: id_to_hex(k.record_id),
        }
    }
}

impl TryFrom<CanonicalOrderKeyDto> for CanonicalOrderKey {
    type Error = RecordDtoError;
    fn try_from(d: CanonicalOrderKeyDto) -> Result<Self, Self::Error> {
        Ok(Self {
            clock: d.clock.into(),
            segment_id: SegmentId(d.segment_id),
            optional_time: d.optional_time,
            entity_key: EntityKey(d.entity_key),
            record_kind: d.record_kind.into(),
            metric_name: d.metric_name,
            scope_key: d.scope_key,
            source_id: id_from_hex(&d.source_id)?,
            record_id: id_from_hex(&d.record_id)?,
        })
    }
}

/// 记录值 DTO。外部标签枚举：`{"int":3}` / `{"float":1.5}` / `{"str":"x"}` /
/// `{"bool":true}` / `"missing"` / `"unknown"` / `"unavailable"`。
/// 缺失保持缺失，不填 0。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RecordValueDto {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Missing,
    Unknown,
    Unavailable,
}

impl From<&RecordValue> for RecordValueDto {
    fn from(v: &RecordValue) -> Self {
        match v {
            RecordValue::Int(i) => RecordValueDto::Int(*i),
            RecordValue::Float(f) => RecordValueDto::Float(*f),
            RecordValue::Str(s) => RecordValueDto::Str(s.clone()),
            RecordValue::Bool(b) => RecordValueDto::Bool(*b),
            RecordValue::Missing => RecordValueDto::Missing,
            RecordValue::Unknown => RecordValueDto::Unknown,
            RecordValue::Unavailable => RecordValueDto::Unavailable,
        }
    }
}

impl TryFrom<RecordValueDto> for RecordValue {
    type Error = RecordDtoError;
    fn try_from(d: RecordValueDto) -> Result<Self, Self::Error> {
        Ok(match d {
            RecordValueDto::Int(i) => RecordValue::Int(i),
            RecordValueDto::Float(f) => {
                if !f.is_finite() {
                    return Err(RecordDtoError::NonFiniteFloat);
                }
                RecordValue::Float(f)
            }
            RecordValueDto::Str(s) => RecordValue::Str(s),
            RecordValueDto::Bool(b) => RecordValue::Bool(b),
            RecordValueDto::Missing => RecordValue::Missing,
            RecordValueDto::Unknown => RecordValue::Unknown,
            RecordValueDto::Unavailable => RecordValue::Unavailable,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStrengthDto {
    High,
    Medium,
    Low,
    Unknown,
}

impl From<EvidenceStrength> for EvidenceStrengthDto {
    fn from(e: EvidenceStrength) -> Self {
        match e {
            EvidenceStrength::High => EvidenceStrengthDto::High,
            EvidenceStrength::Medium => EvidenceStrengthDto::Medium,
            EvidenceStrength::Low => EvidenceStrengthDto::Low,
            EvidenceStrength::Unknown => EvidenceStrengthDto::Unknown,
        }
    }
}

impl From<EvidenceStrengthDto> for EvidenceStrength {
    fn from(e: EvidenceStrengthDto) -> Self {
        match e {
            EvidenceStrengthDto::High => EvidenceStrength::High,
            EvidenceStrengthDto::Medium => EvidenceStrength::Medium,
            EvidenceStrengthDto::Low => EvidenceStrength::Low,
            EvidenceStrengthDto::Unknown => EvidenceStrength::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ParseQualityDto {
    Complete,
    Partial,
    Unsupported,
}

impl From<ParseQuality> for ParseQualityDto {
    fn from(p: ParseQuality) -> Self {
        match p {
            ParseQuality::Complete => ParseQualityDto::Complete,
            ParseQuality::Partial => ParseQualityDto::Partial,
            ParseQuality::Unsupported => ParseQualityDto::Unsupported,
        }
    }
}

impl From<ParseQualityDto> for ParseQuality {
    fn from(p: ParseQualityDto) -> Self {
        match p {
            ParseQualityDto::Complete => ParseQuality::Complete,
            ParseQualityDto::Partial => ParseQuality::Partial,
            ParseQualityDto::Unsupported => ParseQuality::Unsupported,
        }
    }
}

/// 质量标记 DTO。原因代码只接受登记值（`RegisteredReason`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QualityDto {
    pub evidence: EvidenceStrengthDto,
    /// 登记原因代码字符串（如 "PARTIAL_DATA"）。evidence != high 时必填。
    pub evidence_reason: Option<String>,
    pub parse: ParseQualityDto,
}

impl From<&Quality> for QualityDto {
    fn from(q: &Quality) -> Self {
        Self {
            evidence: q.evidence().into(),
            evidence_reason: q.evidence_reason().map(|r| r.code().to_string()),
            parse: q.parse().into(),
        }
    }
}

impl TryFrom<QualityDto> for Quality {
    type Error = RecordDtoError;
    fn try_from(d: QualityDto) -> Result<Self, Self::Error> {
        let evidence_reason = d
            .evidence_reason
            .map(|c| ReasonCode::from_code(&c).ok_or(RecordDtoError::UnregisteredReason(c)))
            .transpose()?;
        // R2-08：统一受验构造（N1=2 规则在领域边界执行）
        Quality::try_new(d.evidence.into(), evidence_reason, d.parse.into())
            .map_err(|e| RecordDtoError::Invalid(e.to_string()))
    }
}

/// 标准记录 DTO（records/v1 投影的序列化形态）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StandardRecordDto {
    pub order_key: CanonicalOrderKeyDto,
    /// 64 位十六进制，必须等于 order_key.record_id。
    pub id: String,
    pub scope: AggregationScopeDto,
    pub time: Option<TimePointDto>,
    /// 指标名 → 值（BTreeMap 规范排序）。
    pub values: BTreeMap<String, RecordValueDto>,
    pub quality: QualityDto,
    /// 警告码（records/v1 正式契约，D3-F=1 于 2026-11-05 冻结；C2 语义保留）：
    /// 序列化必填，缺失即输入错误，不得以默认空数组掩盖缺失输入。
    pub warnings: Vec<String>,
}

impl From<&StandardRecord> for StandardRecordDto {
    fn from(r: &StandardRecord) -> Self {
        Self {
            order_key: (&r.order_key).into(),
            id: id_to_hex(r.id),
            scope: (&r.scope).into(),
            time: r.time.map(Into::into),
            values: r
                .values
                .iter()
                .map(|(k, v)| (k.clone(), v.into()))
                .collect(),
            quality: (&r.quality).into(),
            warnings: r.warnings.clone(),
        }
    }
}

impl TryFrom<StandardRecordDto> for StandardRecord {
    type Error = RecordDtoError;
    fn try_from(d: StandardRecordDto) -> Result<Self, Self::Error> {
        let order_key = CanonicalOrderKey::try_from(d.order_key)?;
        let id = id_from_hex(&d.id)?;
        let scope = AggregationScope::try_from(d.scope)?;
        let values = d
            .values
            .into_iter()
            .map(|(k, v)| RecordValue::try_from(v).map(|v| (k, v)))
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let rec = StandardRecord {
            order_key,
            id,
            scope,
            time: d.time.map(Into::into),
            values,
            quality: Quality::try_from(d.quality)?,
            warnings: d.warnings,
        };
        rec.validate().map_err(RecordDtoError::Invalid)?;
        Ok(rec)
    }
}

/// 信封 DTO（records/v1 投影）。schema 签入 contracts/records-v1.schema.json。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(
    title = "records-v1",
    description = "bhistorian 标准记录信封（records/v1 投影）"
)]
pub struct EnvelopeDto {
    /// 信封 ID（记录内容 SHA-256，十六进制）。
    pub envelope_id: String,
    /// 投影版本，必须为 "records/v1"。
    pub projection: String,
    pub records: Vec<StandardRecordDto>,
}

impl From<&Envelope> for EnvelopeDto {
    fn from(e: &Envelope) -> Self {
        Self {
            envelope_id: e.envelope_id.clone(),
            projection: e.projection.clone(),
            records: e.records.iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<EnvelopeDto> for Envelope {
    type Error = RecordDtoError;
    fn try_from(d: EnvelopeDto) -> Result<Self, Self::Error> {
        let env = Envelope {
            envelope_id: d.envelope_id,
            projection: d.projection,
            records: d
                .records
                .into_iter()
                .map(StandardRecord::try_from)
                .collect::<Result<Vec<_>, _>>()?,
        };
        env.validate().map_err(RecordDtoError::Invalid)?;
        Ok(env)
    }
}

impl Envelope {
    /// 序列化为契约 JSON（records/v1）。
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&EnvelopeDto::from(self))
    }

    /// 从契约 JSON 反序列化并执行全部登记制校验。
    pub fn from_json(s: &str) -> Result<Self, RecordJsonError> {
        let dto: EnvelopeDto = serde_json::from_str(s).map_err(RecordJsonError::Serde)?;
        Envelope::try_from(dto).map_err(RecordJsonError::Dto)
    }
}

/// 信封 JSON 错误（解析错误或契约校验错误）。
#[derive(Debug)]
pub enum RecordJsonError {
    Serde(serde_json::Error),
    Dto(RecordDtoError),
}

impl core::fmt::Display for RecordJsonError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RecordJsonError::Serde(e) => write!(f, "json parse error: {e}"),
            RecordJsonError::Dto(e) => write!(f, "record contract violation: {e}"),
        }
    }
}

impl std::error::Error for RecordJsonError {}

impl From<RecordDtoError> for RecordJsonError {
    fn from(e: RecordDtoError) -> Self {
        RecordJsonError::Dto(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::ids::{Id32, SourceId};
    use bh_domain::quality::RegisteredReason;
    use bh_domain::time::Clock;

    fn sample_record() -> StandardRecord {
        let sid: SourceId = Id32([7; 32]);
        let rid = Id32([8; 32]);
        let scope = AggregationScope::since_charged();
        let mut values = BTreeMap::new();
        values.insert("device_id".into(), RecordValue::Str("123".into()));
        values.insert("sdk_version".into(), RecordValue::Int(23));
        values.insert("missing_field".into(), RecordValue::Missing);
        StandardRecord {
            id: rid,
            order_key: CanonicalOrderKey {
                clock: Clock::WallClock,
                segment_id: SegmentId(1),
                optional_time: Some(1_432_813_827_000_000),
                entity_key: EntityKey(String::new()),
                record_kind: RecordKind::Annotation,
                metric_name: "device.metadata".into(),
                scope_key: scope.scope_key(),
                source_id: sid,
                record_id: Id32([8; 32]),
            },
            scope,
            time: Some(TimePoint::new(
                Clock::WallClock,
                1_432_813_827_000_000,
                SegmentId(1),
                TimeQuality::Exact,
            )),
            values,
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn json_roundtrip() {
        let rec = sample_record();
        let env = Envelope::new("e".repeat(64), vec![rec.clone()]);
        let json = env.to_json().unwrap();
        let back = Envelope::from_json(&json).unwrap();
        assert_eq!(back, env);
    }

    #[test]
    fn custom_scope_with_anchors_roundtrip() {
        let mut rec = sample_record();
        let tp = TimePoint::new(Clock::WallClock, 100, SegmentId(1), TimeQuality::Exact);
        rec.scope = AggregationScope::try_custom("win", Some(tp), Some(tp)).unwrap();
        rec.order_key.scope_key = rec.scope.scope_key();
        rec.quality = Quality::partial(RegisteredReason::PartialData);
        let env = Envelope::new("ab".repeat(32), vec![rec.clone()]);
        let back = Envelope::from_json(&env.to_json().unwrap()).unwrap();
        assert_eq!(back, env);
    }

    /// High + 登记制解释性 reason 的 DTO／JSON／Envelope 往返（N1=2，2026-11-04）。
    /// 测试只用真实登记值（`RegisteredReason`），不自造 reason。
    #[test]
    fn high_with_registered_reason_roundtrip() {
        for reason in [
            RegisteredReason::DerivedComputation,
            RegisteredReason::VendorExtension,
        ] {
            let mut rec = sample_record();
            rec.quality = Quality::try_new(
                EvidenceStrength::High,
                Some(ReasonCode::new(reason)),
                ParseQuality::Complete,
            )
            .unwrap();
            // DTO 往返
            let dto = StandardRecordDto::from(&rec);
            let back = StandardRecord::try_from(dto).unwrap();
            assert_eq!(back, rec, "High+登记 reason 的 DTO 往返必须一致");
            // Envelope JSON 往返（序列化 + 反序列化）
            let env = Envelope::new("n1-high-reason".repeat(4), vec![rec.clone()]);
            let back_env = Envelope::from_json(&env.to_json().unwrap()).unwrap();
            assert_eq!(back_env, env);
        }
    }

    /// 负例：High 携带未登记 reason 仍必须拒绝（登记制不因 N1 放松）。
    #[test]
    fn high_with_unregistered_reason_rejected() {
        let mut rec = sample_record();
        rec.quality = Quality::try_new(
            EvidenceStrength::High,
            Some(ReasonCode::new(RegisteredReason::DerivedComputation)),
            ParseQuality::Complete,
        )
        .unwrap();
        let dto = StandardRecordDto::from(&rec);
        let mut json = serde_json::to_value(&dto).unwrap();
        json["quality"]["evidence_reason"] = serde_json::Value::String("MADE_UP".into());
        let err = serde_json::from_value::<StandardRecordDto>(json)
            .ok()
            .and_then(|d| StandardRecord::try_from(d).err());
        assert!(matches!(err, Some(RecordDtoError::UnregisteredReason(_))));
    }

    /// warnings 契约往返（records/v1 正式契约，D3-F=1）：有 warnings 的记录序列化/反序列化保真。
    #[test]
    fn warnings_roundtrip_preserved() {
        let mut rec = sample_record();
        rec.warnings = vec![
            "SDK_VERSION_UNKNOWN".to_string(),
            "EXAMPLE_CODE".to_string(),
        ];
        let dto = StandardRecordDto::from(&rec);
        assert_eq!(dto.warnings, vec!["SDK_VERSION_UNKNOWN", "EXAMPLE_CODE"]);
        let back = StandardRecord::try_from(dto).unwrap();
        assert_eq!(back.warnings, rec.warnings, "warnings 必须原样往返");
        let env = Envelope::new("warn-roundtrip".repeat(2), vec![rec.clone()]);
        let back_env = Envelope::from_json(&env.to_json().unwrap()).unwrap();
        assert_eq!(back_env.records[0].warnings, rec.warnings);
    }

    /// 负例（records/v1 正式契约，D3-F=1）：JSON 缺 warnings 字段必须确定失败——
    /// 不得以默认空数组掩盖缺失输入。
    #[test]
    fn missing_warnings_field_rejected() {
        let rec = sample_record();
        let dto = StandardRecordDto::from(&rec);
        let mut json = serde_json::to_value(&dto).unwrap();
        json.as_object_mut().unwrap().remove("warnings");
        let err = serde_json::from_value::<StandardRecordDto>(json).err();
        assert!(err.is_some(), "缺 warnings 字段必须报输入错误");
    }

    /// 负例：空字符串警告码被记录校验拒绝。
    #[test]
    fn empty_warning_entry_rejected() {
        let mut rec = sample_record();
        rec.warnings = vec!["  ".to_string()];
        assert!(rec.validate().is_err(), "空白警告码必须拒绝");
    }

    #[test]
    fn unregistered_reason_rejected() {
        let mut rec = sample_record();
        rec.quality = Quality::partial(RegisteredReason::PartialData);
        let dto = StandardRecordDto::from(&rec);
        let mut json = serde_json::to_value(&dto).unwrap();
        json["quality"]["evidence_reason"] = serde_json::Value::String("MADE_UP".into());
        let err = serde_json::from_value::<StandardRecordDto>(json)
            .ok()
            .and_then(|d| StandardRecord::try_from(d).err());
        assert!(matches!(err, Some(RecordDtoError::UnregisteredReason(_))));
    }

    #[test]
    fn non_custom_scope_with_label_rejected() {
        // R2-08：非法 scope 组合在 DTO/领域受验边界拒绝（无公开构造旁路）
        let rec = sample_record();
        let mut dto = StandardRecordDto::from(&rec);
        dto.scope = AggregationScopeDto {
            kind: AggregationScopeKindDto::SinceCharged,
            label: Some("oops".into()),
            start_anchor: None,
            end_anchor: None,
        };
        let err = StandardRecord::try_from(dto).err();
        assert!(matches!(err, Some(RecordDtoError::InvalidScope(_))));
    }

    #[test]
    fn custom_scope_without_label_rejected() {
        let rec = sample_record();
        let mut dto = StandardRecordDto::from(&rec);
        dto.scope = AggregationScopeDto {
            kind: AggregationScopeKindDto::Custom,
            label: None,
            start_anchor: None,
            end_anchor: None,
        };
        let err = StandardRecord::try_from(dto.clone()).err();
        assert!(matches!(err, Some(RecordDtoError::InvalidScope(_))));
        // 空白 label 同样拒绝，且不得被静默过滤成合法值
        dto.scope.label = Some("   ".into());
        let err = StandardRecord::try_from(dto).err();
        assert!(matches!(err, Some(RecordDtoError::InvalidScope(_))));
    }

    #[test]
    fn reversed_anchor_rejected() {
        let rec = sample_record();
        let mut dto = StandardRecordDto::from(&rec);
        let s = TimePointDto::from(TimePoint::new(
            Clock::WallClock,
            200,
            SegmentId(1),
            TimeQuality::Exact,
        ));
        let e = TimePointDto::from(TimePoint::new(
            Clock::WallClock,
            100,
            SegmentId(1),
            TimeQuality::Exact,
        ));
        dto.scope = AggregationScopeDto {
            kind: AggregationScopeKindDto::Custom,
            label: Some("win".into()),
            start_anchor: Some(s),
            end_anchor: Some(e),
        };
        let err = StandardRecord::try_from(dto).err();
        assert!(matches!(err, Some(RecordDtoError::InvalidScope(_))));
    }

    #[test]
    fn id_mismatch_rejected_on_deserialize() {
        let rec = sample_record();
        let mut dto = StandardRecordDto::from(&rec);
        dto.id = Id32([9; 32]).to_hex();
        let err = StandardRecord::try_from(dto).err();
        assert!(matches!(err, Some(RecordDtoError::Invalid(_))));
    }

    #[test]
    fn schema_generation_is_stable() {
        // 签入 schema 与代码生成结果一致（防漂移）。
        let schema = serde_json::to_string_pretty(&schemars::schema_for!(EnvelopeDto)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/records-v1.schema.json"
        );
        let checked_in =
            std::fs::read_to_string(path).expect("contracts/records-v1.schema.json 已签入");
        assert_eq!(
            schema.trim_end(),
            checked_in.trim_end(),
            "contracts/records-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }
}
