//! bh-record（设计 7.2 / 实施文档 §2）
//!
//! M0 最小契约：StandardRecord / Envelope / RecordValue。
//! 只实现纵向原型所需的最小字段集，M1 扩展完整 checkin/history 字段。
//!
//! R3-06 已实现最小 serde/schemars 契约：JSON DTO（json 模块）经 TryFrom
//! 转换并执行登记制校验；contracts/records-v1.schema.json 由 schemars
//! 生成并签入（schema_generation_is_stable 测试防漂移）。

use std::collections::BTreeMap;

use bh_domain::ids::RecordId;
use bh_domain::order::CanonicalOrderKey;
use bh_domain::quality::Quality;
use bh_domain::scope::AggregationScope;
use bh_domain::time::TimePoint;

pub mod json;

/// 记录值（指标值的统一表示）。
#[derive(Debug, Clone, PartialEq)]
pub enum RecordValue {
    /// 整数值（精确，i64）。
    Int(i64),
    /// 浮点值（有限数，禁止 NaN/Inf）。
    Float(f64),
    /// 字符串值。
    Str(String),
    /// 布尔值。
    Bool(bool),
    /// 缺失（保持缺失，不填 0）。
    Missing,
    /// 未知（字段存在但值不确定）。
    Unknown,
    /// 不可用（字段存在但当前条件无法获取）。
    Unavailable,
}

impl RecordValue {
    /// 校验值合法性（R-10：Float 不能是 NaN/Inf）。
    pub fn validate(&self) -> Result<(), String> {
        match self {
            RecordValue::Float(f) => {
                if !f.is_finite() {
                    Err(format!("float value must be finite, got {f}"))
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        }
    }
}

/// 标准记录（设计 7.2：与 CanonicalOrderKey 一致 + 值 + 质量 + warnings）。
#[derive(Debug, Clone, PartialEq)]
pub struct StandardRecord {
    /// 规范排序键（包含 record_id）。
    pub order_key: CanonicalOrderKey,
    /// 记录 ID（order_key.record_id 的冗余，便于 O(1) 查找）。
    pub id: RecordId,
    /// 统计范围。
    pub scope: AggregationScope,
    /// 时间点（如有）。
    pub time: Option<TimePoint>,
    /// 指标名 → 值。
    pub values: BTreeMap<String, RecordValue>,
    /// 质量标记。
    pub quality: Quality,
    /// 警告码（records/v1 正式契约，D3-F=1 于 2026-11-05 冻结；C2 语义保留：
    /// 与 typed-key 投影 warnings 对齐；序列化必填、不得以默认空数组掩盖
    /// 缺失输入——构造时显式传入）。
    pub warnings: Vec<String>,
}

impl StandardRecord {
    /// 校验记录不变量（R-10 / R3-10 / C2 warnings 契约）。
    pub fn validate(&self) -> Result<(), String> {
        // order_key.record_id 必须等于 id
        if self.order_key.record_id != self.id {
            return Err(format!(
                "order_key.record_id mismatch: {:?} vs {:?}",
                self.order_key.record_id, self.id
            ));
        }
        // R3-10：order_key.scope_key 必须与 scope 结构一致（禁止字符串漂移）
        if self.order_key.scope_key != self.scope.scope_key() {
            return Err(format!(
                "order_key.scope_key mismatch: {:?} vs scope {:?}",
                self.order_key.scope_key,
                self.scope.scope_key()
            ));
        }
        // R2-08：完整 scope 领域校验（custom 标签/锚点不变量；受验构造旁路已封闭）
        self.scope.validate().map_err(|e| format!("scope: {e}"))?;
        // R3-10：time 与 order_key.optional_time 一致（同时存在/同时缺失，且值相等）
        match (self.time, self.order_key.optional_time) {
            (Some(tp), Some(t)) if tp.value_us == t => {}
            (None, None) => {}
            (tp, t) => {
                return Err(format!(
                    "time/optional_time mismatch: time={tp:?} vs optional_time={t:?}"
                ));
            }
        }
        // quality 不变量
        self.quality
            .validate()
            .map_err(|e| format!("quality: {e}"))?;
        // 所有值必须合法
        for (name, val) in &self.values {
            val.validate().map_err(|e| format!("value {name}: {e}"))?;
        }
        // warnings 契约（records/v1 正式契约，D3-F=1）：警告码必须非空字符串
        for (i, w) in self.warnings.iter().enumerate() {
            if w.trim().is_empty() {
                return Err(format!("warnings[{i}] must not be empty"));
            }
        }
        Ok(())
    }
}

/// 信封（一组记录 + 来源元数据）。
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    /// 信封 ID（输入内容 SHA-256）。
    pub envelope_id: String,
    /// 投影版本。
    pub projection: String,
    /// 记录列表。
    pub records: Vec<StandardRecord>,
}

impl Envelope {
    pub fn new(envelope_id: String, records: Vec<StandardRecord>) -> Self {
        Self {
            envelope_id,
            projection: "records/v1".to_string(),
            records,
        }
    }

    /// 校验信封内所有记录。
    pub fn validate(&self) -> Result<(), String> {
        if self.projection != "records/v1" {
            return Err(format!("unsupported projection: {}", self.projection));
        }
        for (i, rec) in self.records.iter().enumerate() {
            rec.validate().map_err(|e| format!("record[{i}]: {e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::quality::Quality;
    use bh_domain::time::Clock;

    fn make_key(n: u8) -> CanonicalOrderKey {
        CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: bh_domain::time::SegmentId(1),
            optional_time: Some(n as i64),
            entity_key: bh_domain::entity::EntityKey(String::new()),
            record_kind: RecordKind::Sample,
            metric_name: format!("m{n}"),
            scope_key: bh_domain::scope::AggregationScope::since_charged().scope_key(),
            source_id: Id32([n; 32]),
            record_id: Id32([n; 32]),
        }
    }

    fn make_record(n: u8) -> StandardRecord {
        let key = make_key(n);
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope: bh_domain::scope::AggregationScope::since_charged(),
            time: Some(bh_domain::time::TimePoint::new(
                Clock::WallClock,
                n as i64,
                bh_domain::time::SegmentId(1),
                bh_domain::time::TimeQuality::Exact,
            )),
            values: BTreeMap::new(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn valid_record_passes() {
        let rec = make_record(1);
        assert!(rec.validate().is_ok());
    }

    #[test]
    fn id_mismatch_rejected() {
        let mut rec = make_record(1);
        rec.id = Id32([99; 32]);
        assert!(rec.validate().is_err());
    }

    #[test]
    fn nan_value_rejected() {
        let mut rec = make_record(1);
        rec.values.insert("x".into(), RecordValue::Float(f64::NAN));
        assert!(rec.validate().is_err());
    }

    #[test]
    fn inf_value_rejected() {
        let mut rec = make_record(1);
        rec.values
            .insert("x".into(), RecordValue::Float(f64::INFINITY));
        assert!(rec.validate().is_err());
    }

    #[test]
    fn missing_value_ok() {
        let mut rec = make_record(1);
        rec.values.insert("x".into(), RecordValue::Missing);
        rec.values.insert("y".into(), RecordValue::Unknown);
        rec.values.insert("z".into(), RecordValue::Unavailable);
        assert!(rec.validate().is_ok());
    }

    #[test]
    fn quality_invariant_enforced_at_construction() {
        // R2-08：非法 Quality 无公开构造旁路——非 High 无 reason 在构造边界被拒
        assert!(matches!(
            bh_domain::quality::Quality::try_new(
                bh_domain::quality::EvidenceStrength::Medium,
                None,
                bh_domain::quality::ParseQuality::Complete,
            ),
            Err(bh_domain::quality::QualityError::MissingReasonForNonHigh { .. })
        ));
    }

    #[test]
    fn envelope_validate() {
        let records = vec![make_record(1), make_record(2)];
        let env = Envelope::new("abc123".into(), records);
        assert!(env.validate().is_ok());
    }

    #[test]
    fn envelope_rejects_bad_record() {
        let mut rec = make_record(1);
        rec.id = Id32([99; 32]);
        let env = Envelope::new("abc123".into(), vec![rec]);
        assert!(env.validate().is_err());
    }

    #[test]
    fn envelope_rejects_wrong_projection() {
        let mut env = Envelope::new("abc123".into(), vec![]);
        env.projection = "records/v2".into();
        assert!(env.validate().is_err());
    }

    // ── R3-10：构造/边界一致性反例 ──

    #[test]
    fn scope_key_drift_rejected() {
        // order_key.scope_key 与 scope 结构不一致（字符串漂移）
        let mut rec = make_record(1);
        rec.order_key.scope_key = "sv1|r|~|~|~".into(); // since_reset 的 key，scope 是 since_charged
        assert!(rec.validate().is_err());
    }

    #[test]
    fn time_optional_time_mismatch_rejected() {
        // time 存在但 optional_time 缺失
        let mut rec = make_record(1);
        rec.order_key.optional_time = None;
        assert!(rec.validate().is_err());
        // 值不等
        let mut rec = make_record(1);
        rec.time = Some(bh_domain::time::TimePoint::new(
            Clock::WallClock,
            999,
            bh_domain::time::SegmentId(1),
            bh_domain::time::TimeQuality::Exact,
        ));
        assert!(rec.validate().is_err());
        // optional_time 存在但 time 缺失
        let mut rec = make_record(1);
        rec.time = None;
        assert!(rec.validate().is_err());
    }

    #[test]
    fn invalid_quality_rejected() {
        // 非 High 无原因：DTO 反序列化边界拒绝（登记制不变量，R2-08 无构造旁路）
        let rec = make_record(1);
        let mut dto = crate::json::StandardRecordDto::from(&rec);
        dto.quality = crate::json::QualityDto {
            evidence: crate::json::EvidenceStrengthDto::Low,
            evidence_reason: None,
            parse: crate::json::ParseQualityDto::Complete,
        };
        let err = StandardRecord::try_from(dto).err();
        assert!(err.is_some(), "非 High 无 reason 必须被拒");
    }

    #[test]
    fn json_roundtrip_rejects_inconsistencies() {
        // JSON 反序列化边界再次校验（time/scope 不一致不得进入 case）
        let rec = make_record(1);
        let dto = crate::json::StandardRecordDto::from(&rec);
        let mut v = serde_json::to_value(&dto).unwrap();
        v["order_key"]["scope_key"] = serde_json::Value::String("sv1|r|~|~|~".into());
        let err = serde_json::from_value::<crate::json::StandardRecordDto>(v)
            .ok()
            .and_then(|d| StandardRecord::try_from(d).err());
        assert!(err.is_some(), "漂移的 scope_key 必须在 JSON 边界被拒");
    }
}
