//! capability-detail/v1（P26／M1.6-B，ADR-D7 决定二）——字段级能力声明旁路契约。
//!
//! `capabilities/v1` 冻结不动；本契约按 case 关联（seal 写 capability-detail.json），
//! 逐字段说明「哪些能用、哪些没解析、为什么、依据哪一版」：
//! - name 沿用 capabilities/v1 词表（container.metadata / device.metadata / checkin.records）；
//! - field 约定：类别级=`<category>`；字段级=`<category>.<field>`；无字段级信息显式 null；
//! - reason_code 只取 RegisteredReason 登记码（禁自由文本）；complete 项可为 null，
//!   unverified 窗口的 complete 项携带解释性 LAYOUT_UNVERIFIED；
//! - evidence：AOSP 锚点（tag/commit/写出点）或显式 unverified。
//!
//! 派生是**版本能力声明**（registry 布局登记 × 观测版本），确定性、无 I/O；
//! 实际记录产出状态仍由 capabilities/v1 表达（两者按 case 关联，不互相替代）。
//! 元数据事实源 = source-registry.yaml layouts 段＋record_layouts.dc（生成链
//! generate-capability-detail.py → capability_detail_gen.rs，禁手写）。

use bh_domain::quality::RegisteredReason;
use bh_record::StandardRecord;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::CapabilityStatus;

/// 契约版本（capability-detail/v1）。
pub const CAPABILITY_DETAIL_SCHEMA_VERSION: &str = "capability-detail/v1";
/// case 内文件名（旁路，capabilities.json 冻结不动）。
pub const CAPABILITY_DETAIL_FILE: &str = "capability-detail.json";

#[path = "capability_detail_gen.rs"]
mod capability_detail_gen;
pub use capability_detail_gen::{InDomainGap, LayoutEvidence, FIXED_CATEGORIES, LAYOUT_CATEGORIES};

/// 兼容档案（Design §5.4）：bh-compat 11..21 / aosp-current 22..36 / restricted 未登记。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum CompatProfile {
    /// vers 11..21（旧 BH 语义 oracle 域）。
    BhCompat,
    /// vers 22..36（AOSP 源码锚点域）。
    AospCurrent,
    /// 未登记版本（无有效 vers / <11 / >36）：安全降级。
    Restricted,
}

/// 证据：AOSP 锚点或显式 unverified（ADR-D6/D7 证据分级）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CapabilityEvidence {
    /// 已登记 AOSP 写出点锚点。
    Verified {
        /// release tag。
        tag: String,
        /// commit hash。
        commit: String,
        /// 写出点描述。
        anchor: String,
    },
    /// 显式未取证（不冒充已取证）。
    Unverified,
}

/// 单条能力声明（ADR-D7 决定二契约字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilityDetailEntry {
    /// 能力名（capabilities/v1 词表）。
    pub name: String,
    /// complete / partial / unsupported。
    pub status: CapabilityStatus,
    /// 观测到的 reportVersion；无有效 vers 显式 null（必填字段，不得省略）。
    #[schemars(required, schema_with = "nullable_int64_schema")]
    #[serde(deserialize_with = "deserialize_required_option")]
    pub report_version: Option<i64>,
    /// 兼容档案。
    pub compat_profile: CompatProfile,
    /// 受影响字段：类别级=`<category>`，字段级=`<category>.<field>`；
    /// 无字段级信息显式 null（不用空字符串；必填字段，不得省略）。
    #[schemars(required, schema_with = "nullable_string_schema")]
    #[serde(deserialize_with = "deserialize_required_option")]
    pub field: Option<String>,
    /// 登记原因码（RegisteredReason）；complete 且无解释需要时 null。
    #[schemars(schema_with = "reason_code_schema")]
    pub reason_code: Option<String>,
    /// AOSP 锚点或显式 unverified。
    pub evidence: CapabilityEvidence,
}

/// case 能力详情报告（capability-detail.json 内容）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "capability-detail-v1",
    description = "bhistorian case 字段级能力详情（capability-detail/v1，capabilities/v1 旁路）"
)]
pub struct CapabilityDetail {
    /// 报告版本，必须为 "capability-detail/v1"。
    #[schemars(schema_with = "capability_detail_version_schema")]
    pub schema_version: String,
    /// 能力项（构造序确定：container/device → 布局相关 10 类 → 固定布局类别）。
    pub entries: Vec<CapabilityDetailEntry>,
}

/// 必填的 Option 字段反序列化：缺失 → 错误（显式 null 合法；ADR-D7「显式 null」口径）。
fn deserialize_required_option<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Option::<T>::deserialize(d)
}

/// 必填可 null 字符串 schema（schemars required 会去掉 null 类型，显式补回）。
fn nullable_string_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(vec![InstanceType::String, InstanceType::Null].into()),
        metadata: Some(Box::new(Metadata {
            description: Some(
                "受影响字段：类别级=`<category>`，字段级=`<category>.<field>`；无字段级信息显式 null（不用空字符串；必填字段，不得省略）。"
                    .to_string(),
            ),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// 必填可 null int64 schema（同上）。
fn nullable_int64_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(vec![InstanceType::Integer, InstanceType::Null].into()),
        format: Some("int64".to_string()),
        metadata: Some(Box::new(Metadata {
            description: Some(
                "观测到的 reportVersion；无有效 vers 显式 null（必填字段，不得省略）。".to_string(),
            ),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

fn capability_detail_version_schema(
    _: &mut schemars::gen::SchemaGenerator,
) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(
            CAPABILITY_DETAIL_SCHEMA_VERSION.to_string(),
        )]),
        metadata: Some(Box::new(Metadata {
            description: Some("报告版本，必须为 \"capability-detail/v1\"。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// reason_code schema：null 或已登记原因码枚举（登记制在 schema 层强制）。
fn reason_code_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    let mut values: Vec<serde_json::Value> = RegisteredReason::all()
        .iter()
        .map(|r| serde_json::Value::String(r.code().to_string()))
        .collect();
    values.push(serde_json::Value::Null);
    SchemaObject {
        instance_type: Some(vec![InstanceType::String, InstanceType::Null].into()),
        enum_values: Some(values),
        metadata: Some(Box::new(Metadata {
            description: Some(
                "登记原因码（RegisteredReason，禁自由文本）；complete 且无解释需要时 null。"
                    .to_string(),
            ),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

impl CapabilityDetail {
    /// 从 records/v1 记录提取观测 reportVersion（checkin.meta.report_version；
    /// 投影口径 0 = 无有效 vers → None）。
    pub fn report_version_from_records(records: &[StandardRecord]) -> Option<i64> {
        for rec in records {
            if rec.order_key.metric_name == "checkin.meta" {
                if let Some(bh_record::RecordValue::Int(v)) = rec.values.get("report_version") {
                    return if *v == 0 { None } else { Some(*v) };
                }
            }
        }
        None
    }

    /// 版本能力声明派生（确定性，无 I/O）。
    ///
    /// 口径：
    /// - compat_profile：11..21 bh-compat / 22..36 aosp-current / 其余 restricted；
    /// - 布局相关 10 类：有登记窗口 → 类别级 complete＋窗口 evidence（unverified
    ///   窗口附解释性 LAYOUT_UNVERIFIED）；restricted 版本 → 逐字段 unsupported＋
    ///   VERSION_UNREGISTERED（不得按 ≤36 布局猜值）；域内无窗口：gble 22+
    ///   raw 跳过 → 逐字段 unsupported；dc 22..26 raw 冻结 proto compat → 类别级 partial；
    /// - 固定布局类别（语法稳定）→ 类别级 complete＋unverified（冻结 BH 语义，无 AOSP 布局锚点）；
    /// - container/device metadata → complete＋field=null＋unverified（版本无关）。
    pub fn derive(report_version: Option<i64>) -> Self {
        let profile = match report_version {
            Some(v) if (11..=21).contains(&v) => CompatProfile::BhCompat,
            Some(v) if (22..=36).contains(&v) => CompatProfile::AospCurrent,
            _ => CompatProfile::Restricted,
        };
        let restricted = profile == CompatProfile::Restricted;
        let mut entries: Vec<CapabilityDetailEntry> = Vec::new();
        let mut push = |name: &str,
                        status: CapabilityStatus,
                        field: Option<String>,
                        reason: Option<RegisteredReason>,
                        evidence: CapabilityEvidence| {
            entries.push(CapabilityDetailEntry {
                name: name.to_string(),
                status,
                report_version,
                compat_profile: profile,
                field,
                reason_code: reason.map(|r| r.code().to_string()),
                evidence,
            });
        };
        // 版本无关容器/设备元数据（无字段级信息 → field=null）。
        push(
            "container.metadata",
            CapabilityStatus::Complete,
            None,
            None,
            CapabilityEvidence::Unverified,
        );
        push(
            "device.metadata",
            CapabilityStatus::Complete,
            None,
            None,
            CapabilityEvidence::Unverified,
        );
        // 布局相关 10 类。
        for cat in LAYOUT_CATEGORIES {
            let window =
                report_version.and_then(|v| cat.windows.iter().find(|w| w.lo <= v && v <= w.hi));
            match window {
                Some(w) => {
                    let (reason, evidence) = match &w.evidence {
                        LayoutEvidence::Verified {
                            tag,
                            commit,
                            anchor,
                        } => (
                            None,
                            CapabilityEvidence::Verified {
                                tag: tag.to_string(),
                                commit: commit.to_string(),
                                anchor: anchor.to_string(),
                            },
                        ),
                        LayoutEvidence::Unverified => (
                            Some(RegisteredReason::LayoutUnverified),
                            CapabilityEvidence::Unverified,
                        ),
                    };
                    push(
                        "checkin.records",
                        CapabilityStatus::Complete,
                        Some(cat.category.to_string()),
                        reason,
                        evidence,
                    );
                }
                None => {
                    let partial_compat =
                        !restricted && cat.in_domain_gap == InDomainGap::PartialCompat;
                    if partial_compat {
                        // dc 22..26：版本已登记、布局窗口未确认；raw 冻结 proto compat。
                        push(
                            "checkin.records",
                            CapabilityStatus::Partial,
                            Some(cat.category.to_string()),
                            Some(RegisteredReason::VersionUnregistered),
                            CapabilityEvidence::Unverified,
                        );
                    } else {
                        // 逐字段 unsupported＋登记原因码（tx 尾以 tx_0_time_msec 代表）。
                        for f in cat.all_fields {
                            push(
                                "checkin.records",
                                CapabilityStatus::Unsupported,
                                Some(format!("{}.{}", cat.category, f)),
                                Some(RegisteredReason::VersionUnregistered),
                                CapabilityEvidence::Unverified,
                            );
                        }
                    }
                }
            }
        }
        // 固定布局类别（语法稳定、版本无关；冻结 BH 语义）。
        for cat in FIXED_CATEGORIES {
            push(
                "checkin.records",
                CapabilityStatus::Complete,
                Some(cat.to_string()),
                None,
                CapabilityEvidence::Unverified,
            );
        }
        Self {
            schema_version: CAPABILITY_DETAIL_SCHEMA_VERSION.to_string(),
            entries,
        }
    }

    /// 登记制校验：所有 reason_code 必须是 RegisteredReason 登记值。
    pub fn reason_codes_registered(&self) -> bool {
        self.entries.iter().all(|e| match &e.reason_code {
            None => true,
            Some(code) => RegisteredReason::from_code(code).is_some(),
        })
    }

    /// P29／M4（ADR-D6）：vendor 扩展能力声明（仅 vendor 数据存在时追加，末位，确定序）。
    /// name="vendor.extension"；继承 case compat_profile；evidence=Unverified（厂商数据无 AOSP 锚点）；
    /// reason_code=VENDOR_EXTENSION（登记）；report_version=null（厂商数据独立于 checkin vers）；
    /// status＝有 gaps 则 Partial 否则 Complete。无 vendor 时不调用，capability-detail.json 逐字节不变。
    pub fn push_vendor_entry(&mut self, has_gaps: bool) {
        let profile = self
            .entries
            .first()
            .map(|e| e.compat_profile)
            .unwrap_or(CompatProfile::Restricted);
        self.entries.push(CapabilityDetailEntry {
            name: "vendor.extension".to_string(),
            status: if has_gaps {
                CapabilityStatus::Partial
            } else {
                CapabilityStatus::Complete
            },
            report_version: None,
            compat_profile: profile,
            field: None,
            reason_code: Some(RegisteredReason::VendorExtension.code().to_string()),
            evidence: CapabilityEvidence::Unverified,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries_for<'a>(d: &'a CapabilityDetail, field: &str) -> Vec<&'a CapabilityDetailEntry> {
        d.entries
            .iter()
            .filter(|e| e.field.as_deref() == Some(field))
            .collect()
    }

    #[test]
    fn restricted_versions_declare_field_level_gaps() {
        for v in [None, Some(10), Some(37), Some(99), Some(i64::MAX)] {
            let d = CapabilityDetail::derive(v);
            assert_eq!(d.schema_version, CAPABILITY_DETAIL_SCHEMA_VERSION);
            assert!(d.reason_codes_registered(), "vers={v:?}");
            for e in &d.entries {
                assert_eq!(e.compat_profile, CompatProfile::Restricted, "vers={v:?}");
                assert_eq!(e.report_version, v, "vers={v:?}");
            }
            // 布局相关 10 类逐字段 unsupported＋VERSION_UNREGISTERED（无 ≤36 猜值声明）。
            for cat in LAYOUT_CATEGORIES {
                let field_entries: Vec<&CapabilityDetailEntry> = d
                    .entries
                    .iter()
                    .filter(|e| {
                        e.field
                            .as_deref()
                            .is_some_and(|f| f.starts_with(&format!("{}.", cat.category)))
                    })
                    .collect();
                assert!(
                    !field_entries.is_empty(),
                    "vers={v:?} {} 应有逐字段缺口",
                    cat.category
                );
                for e in field_entries {
                    assert_eq!(e.status, CapabilityStatus::Unsupported);
                    assert_eq!(e.reason_code.as_deref(), Some("VERSION_UNREGISTERED"));
                    assert_eq!(e.evidence, CapabilityEvidence::Unverified);
                }
            }
            // 版本无关部分仍 complete。
            for f in [None, Some("pws"), Some("uid"), Some("vers")] {
                let es: Vec<&CapabilityDetailEntry> = d
                    .entries
                    .iter()
                    .filter(|e| e.field.as_deref() == f)
                    .collect();
                assert!(!es.is_empty(), "vers={v:?} field={f:?}");
                for e in es {
                    assert_eq!(e.status, CapabilityStatus::Complete);
                }
            }
        }
    }

    #[test]
    fn bh_compat_domain_complete_with_evidence() {
        let d = CapabilityDetail::derive(Some(21));
        for e in &d.entries {
            assert_eq!(e.compat_profile, CompatProfile::BhCompat);
        }
        // 10 类均有 11..21 窗口 → 类别级 complete。
        for cat in LAYOUT_CATEGORIES {
            let es = entries_for(&d, cat.category);
            assert_eq!(es.len(), 1, "{}", cat.category);
            assert_eq!(es[0].status, CapabilityStatus::Complete);
        }
        // st 11..16 / wl 11..18 / gble 11..16 窗口 unverified → 解释性 LAYOUT_UNVERIFIED。
        let d16 = CapabilityDetail::derive(Some(16));
        for cat in ["st", "wl", "gble"] {
            let es = entries_for(&d16, cat);
            assert_eq!(es[0].status, CapabilityStatus::Complete);
            assert_eq!(es[0].reason_code.as_deref(), Some("LAYOUT_UNVERIFIED"));
            assert_eq!(es[0].evidence, CapabilityEvidence::Unverified);
        }
        // bt 21 窗口 verified（20..26）→ 无 reason＋Verified 锚点。
        let bt = entries_for(&d, "bt");
        assert_eq!(bt[0].reason_code, None);
        assert!(matches!(
            bt[0].evidence,
            CapabilityEvidence::Verified { .. }
        ));
    }

    #[test]
    fn aosp_current_domain_gaps_explicit() {
        let d = CapabilityDetail::derive(Some(36));
        for e in &d.entries {
            assert_eq!(e.compat_profile, CompatProfile::AospCurrent);
        }
        // st/wl 已登记至 36 → 类别级 complete。
        for cat in ["st", "wl"] {
            let es = entries_for(&d, cat);
            assert_eq!(es.len(), 1, "{cat}");
            assert_eq!(es[0].status, CapabilityStatus::Complete);
            assert!(matches!(
                es[0].evidence,
                CapabilityEvidence::Verified { .. }
            ));
        }
        // gble 22+ 无窗口 → 逐字段 unsupported（无类别级 complete 项）。
        let es = entries_for(&d, "gble");
        assert_eq!(es.len(), 0, "gble 类别级不应存在");
        let field_entries: Vec<&CapabilityDetailEntry> = d
            .entries
            .iter()
            .filter(|e| e.field.as_deref().is_some_and(|f| f.starts_with("gble.")))
            .collect();
        assert!(!field_entries.is_empty());
        // bt/控制器/dc 36 有窗口 → complete。
        for cat in ["bt", "ble", "mcd", "wfcd", "gmcd", "gwfcd", "dc"] {
            let es = entries_for(&d, cat);
            assert_eq!(es.len(), 1, "{cat}");
            assert_eq!(es[0].status, CapabilityStatus::Complete);
        }
        // dc 22..26：域内窗口缺口 → 类别级 partial＋VERSION_UNREGISTERED。
        for v in 22..=26 {
            let d22 = CapabilityDetail::derive(Some(v));
            let es = entries_for(&d22, "dc");
            assert_eq!(es.len(), 1, "vers={v}");
            assert_eq!(es[0].status, CapabilityStatus::Partial);
            assert_eq!(es[0].reason_code.as_deref(), Some("VERSION_UNREGISTERED"));
        }
    }

    #[test]
    fn derive_deterministic_and_serializable() {
        let a = CapabilityDetail::derive(Some(99));
        let b = CapabilityDetail::derive(Some(99));
        assert_eq!(a, b);
        let json = serde_json::to_string(&a).unwrap();
        let back: CapabilityDetail = serde_json::from_str(&json).unwrap();
        assert_eq!(a, back);
        // 未知字段拒绝（deny_unknown_fields）。
        let mut v = serde_json::to_value(&a).unwrap();
        v["entries"][0]["free_text"] = serde_json::json!("x");
        assert!(serde_json::from_value::<CapabilityDetail>(v).is_err());
        // 必填 Option 字段缺失拒绝（显式 null 合法，省略非法）。
        for key in ["report_version", "field"] {
            let mut v = serde_json::to_value(&a).unwrap();
            v["entries"][0].as_object_mut().unwrap().remove(key);
            assert!(
                serde_json::from_value::<CapabilityDetail>(v).is_err(),
                "缺 {key} 必须拒绝"
            );
        }
    }

    #[test]
    fn capability_detail_schema_generation_is_stable() {
        // 签入 schema 与代码生成结果一致（防漂移；trim_end 口径与 capabilities 一致）。
        let schema =
            serde_json::to_string_pretty(&schemars::schema_for!(CapabilityDetail)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/capability-detail-v1.schema.json"
        );
        let checked_in = std::fs::read_to_string(path)
            .expect("contracts/capability-detail-v1.schema.json 已签入");
        assert_eq!(
            schema.trim_end(),
            checked_in.trim_end(),
            "contracts/capability-detail-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn report_version_from_records_meta() {
        use bh_domain::ids::Id32;
        use bh_domain::order::CanonicalOrderKey;
        use bh_domain::time::{Clock, SegmentId};
        use bh_record::RecordValue;
        use std::collections::BTreeMap;

        fn meta_record(v: i64) -> StandardRecord {
            let scope = bh_domain::scope::AggregationScope::since_charged();
            let key = CanonicalOrderKey {
                clock: Clock::WallClock,
                segment_id: SegmentId(1),
                optional_time: None,
                entity_key: bh_domain::entity::EntityKey(String::new()),
                record_kind: bh_domain::ids::RecordKind::Annotation,
                metric_name: "checkin.meta".to_string(),
                scope_key: scope.scope_key(),
                source_id: Id32([0u8; 32]),
                record_id: Id32([0u8; 32]),
            };
            let mut values = BTreeMap::new();
            values.insert("report_version".to_string(), RecordValue::Int(v));
            StandardRecord {
                id: key.record_id,
                order_key: key,
                scope,
                time: None,
                values,
                quality: bh_domain::quality::Quality::measured(),
                warnings: Vec::new(),
            }
        }
        assert_eq!(
            CapabilityDetail::report_version_from_records(&[meta_record(36)]),
            Some(36)
        );
        assert_eq!(
            CapabilityDetail::report_version_from_records(&[meta_record(0)]),
            None,
            "0 = 无有效 vers"
        );
        assert_eq!(CapabilityDetail::report_version_from_records(&[]), None);
    }
}
