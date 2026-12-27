//! series-metadata/v1（P27／M2，ADR-D6）——series 元数据旁路契约。
//!
//! `timeline-frame/v1` 冻结（additionalProperties:false，无 nature/来源等级）；
//! UI 经本契约取配色与标注依据，**不在前端硬编码来源判断**。
//! `timeline-query/v1` 的 SeriesRequest.source_id 已支持厂商独立 series，
//! 查询契约无需改动。
//!
//! 红线（ADR-D6）：厂商数据一律 `VendorReported` 且 `calibrated=false`；
//! `VendorReported` 不得升格 `Measured`，不得与 `Estimated` 求和/同轴归一化。
//! 本批（M2）无厂商数据摄入（vendor-input 属 M4），口径先立。
//!
//! 派生确定性：按 (metric_name, source_id) 分组，series_id="<metric>|<source_id>"
//! 字典序；nature 按 metric 来源口径（power.use.* = BH 模型估算 → Estimated；
//! 其余 checkin/battery/app/system 设备计数器 → Measured）；schema_fingerprint =
//! records-v1.schema.json 内容 SHA-256（编译期内嵌，冻结契约）；calibrated=false
//! （工具不做独立校准）。

use bh_record::StandardRecord;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 契约版本（series-metadata/v1）。
pub const SERIES_METADATA_SCHEMA_VERSION: &str = "series-metadata/v1";

/// records/v1 投影契约内容（编译期内嵌；冻结契约，指纹确定）。
const RECORDS_V1_SCHEMA: &str = include_str!("../../../contracts/records-v1.schema.json");

/// series 数据性质（复用 bh-domain DataNature 四态口径；ADR-D6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SeriesNature {
    /// 设备计数器/硬件直接观测（不自动代表已校准）。
    Measured,
    /// AOSP/BH 功耗模型等估算。
    Estimated,
    /// 厂商提供、尚未独立校准（一律 calibrated=false）。
    VendorReported,
    /// 本工具确定性算法计算。
    Derived,
}

impl From<bh_domain::quality::DataNature> for SeriesNature {
    fn from(n: bh_domain::quality::DataNature) -> Self {
        match n {
            bh_domain::quality::DataNature::Measured => SeriesNature::Measured,
            bh_domain::quality::DataNature::Estimated => SeriesNature::Estimated,
            bh_domain::quality::DataNature::VendorReported => SeriesNature::VendorReported,
            bh_domain::quality::DataNature::Derived => SeriesNature::Derived,
        }
    }
}

impl SeriesNature {
    /// 规范 snake_case 字符串（与 serde rename_all 一致；ai-context/展示消费）。
    /// P29：纠正 Debug+lowercase 对 VendorReported 产出 "vendorreported" 的口径漂移。
    pub fn as_str(&self) -> &'static str {
        match self {
            SeriesNature::Measured => "measured",
            SeriesNature::Estimated => "estimated",
            SeriesNature::VendorReported => "vendor_reported",
            SeriesNature::Derived => "derived",
        }
    }
}

/// 单条 series 元数据（ADR-D6 最小字段集）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesMetadataEntry {
    /// series 标识："<metric_name>|<source_id>"（确定性约定）。
    pub series_id: String,
    /// 来源 ID（64 位十六进制；厂商数据为独立 source_id → 独立 series）。
    pub source_id: String,
    /// 数据性质（DataNature 四态）。
    pub nature: SeriesNature,
    /// 适配器标识（内置第 1 适配器 aosp-bugreport；vendor-input 属 M4）。
    pub adapter_ref: String,
    /// 投影契约指纹（records-v1.schema.json 内容 SHA-256）。
    pub schema_fingerprint: String,
    /// 是否经独立校准（工具不做独立校准 → false；厂商一律 false）。
    pub calibrated: bool,
}

/// case series 元数据报告（series-metadata/v1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "series-metadata-v1",
    description = "bhistorian series 元数据（series-metadata/v1，timeline-frame/v1 旁路；ADR-D6）"
)]
pub struct SeriesMetadata {
    /// 报告版本，必须为 "series-metadata/v1"。
    #[schemars(schema_with = "series_metadata_version_schema")]
    pub schema_version: String,
    /// series 元数据（按 series_id 字典序）。
    pub series: Vec<SeriesMetadataEntry>,
}

fn series_metadata_version_schema(
    _: &mut schemars::gen::SchemaGenerator,
) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(
            SERIES_METADATA_SCHEMA_VERSION.to_string(),
        )]),
        metadata: Some(Box::new(Metadata {
            description: Some("报告版本，必须为 \"series-metadata/v1\"。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// records-v1.schema.json 内容 SHA-256（编译期内嵌契约，确定值）。
pub fn records_v1_schema_fingerprint() -> String {
    let mut hasher = Sha256::new();
    hasher.update(RECORDS_V1_SCHEMA.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// metric 来源口径 → nature（M2：无厂商数据；vendor-input 属 M4）。
fn metric_nature(metric_name: &str) -> SeriesNature {
    if metric_name.starts_with("power.use.") {
        // BH 功耗模型估算（ mAh 模型值），非设备直接观测。
        SeriesNature::Estimated
    } else {
        // checkin/battery/app/system 设备计数器（raw 观测投影）。
        SeriesNature::Measured
    }
}

impl SeriesMetadata {
    /// 从规范记录派生 series 元数据（确定性；按 series_id 字典序）。
    pub fn derive(records: &[StandardRecord]) -> Self {
        let fingerprint = records_v1_schema_fingerprint();
        let mut keys: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for rec in records {
            keys.insert((
                rec.order_key.metric_name.clone(),
                rec.order_key.source_id.to_hex(),
            ));
        }
        let series = keys
            .into_iter()
            .map(|(metric, source_id)| SeriesMetadataEntry {
                series_id: format!("{metric}|{source_id}"),
                source_id,
                nature: metric_nature(&metric),
                adapter_ref: "aosp-bugreport".to_string(),
                schema_fingerprint: fingerprint.clone(),
                calibrated: false,
            })
            .collect();
        Self {
            schema_version: SERIES_METADATA_SCHEMA_VERSION.to_string(),
            series,
        }
    }

    /// P29／M4（ADR-D6）：加性并入 vendor series 条目（既有 compat 条目不变）。
    /// vendor=None 等价 derive（逐字节一致）；vendor 条目 nature=VendorReported、
    /// calibrated=false、adapter_ref="vendor-input"、指纹=vendor-extension schema 指纹、
    /// source_id=vendor canonical 内容身份（独立 source_id → 独立 series）。
    /// 整体按 series_id 字典序（确定性）。
    pub fn derive_with_vendor(
        records: &[StandardRecord],
        vendor: Option<&bh_vendor::VendorIngest>,
    ) -> Self {
        let mut meta = Self::derive(records);
        if let Some(v) = vendor {
            let fp = bh_vendor::vendor_extension_schema_fingerprint();
            for s in &v.document.series {
                meta.series.push(SeriesMetadataEntry {
                    series_id: bh_vendor::VendorExtension::series_id(&s.metric_name, &v.source_id),
                    source_id: v.source_id.clone(),
                    nature: SeriesNature::VendorReported,
                    adapter_ref: bh_vendor::VENDOR_ADAPTER_ID.to_string(),
                    schema_fingerprint: fp.clone(),
                    calibrated: false,
                });
            }
            meta.series.sort_by(|a, b| a.series_id.cmp(&b.series_id));
        }
        meta
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::ids::Id32;
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::quality::Quality;
    use bh_domain::scope::AggregationScope;
    use bh_domain::time::{Clock, SegmentId};
    use std::collections::BTreeMap;

    fn rec(metric: &str, source: u8) -> StandardRecord {
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: None,
            entity_key: bh_domain::entity::EntityKey(String::new()),
            record_kind: bh_domain::ids::RecordKind::Aggregate,
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([source; 32]),
            record_id: Id32([source; 32]),
        };
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values: BTreeMap::new(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn series_metadata_schema_generation_is_stable() {
        let generated =
            serde_json::to_string_pretty(&schemars::schema_for!(SeriesMetadata)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/series-metadata-v1.schema.json"
        );
        let checked =
            std::fs::read_to_string(path).expect("contracts/series-metadata-v1.schema.json 已签入");
        assert_eq!(
            generated.trim_end(),
            checked.trim_end(),
            "series-metadata-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn derive_nature_and_order_deterministic() {
        let records = vec![
            rec("power.use.app", 1),
            rec("checkin.bt", 1),
            rec("battery.time", 1),
            rec("checkin.bt", 2), // 异 source → 独立 series
            rec("checkin.bt", 1), // 重复 → 去重
        ];
        let m = SeriesMetadata::derive(&records);
        assert_eq!(m.schema_version, SERIES_METADATA_SCHEMA_VERSION);
        assert_eq!(m.series.len(), 4);
        // 字典序
        let ids: Vec<&str> = m.series.iter().map(|s| s.series_id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
        for s in &m.series {
            assert_eq!(s.adapter_ref, "aosp-bugreport");
            assert_eq!(s.schema_fingerprint, records_v1_schema_fingerprint());
            assert!(!s.calibrated, "工具不做独立校准");
            if s.series_id.starts_with("power.use.") {
                assert_eq!(s.nature, SeriesNature::Estimated, "BH 模型估算");
            } else {
                assert_eq!(s.nature, SeriesNature::Measured, "设备计数器");
            }
        }
        // 确定性
        assert_eq!(m, SeriesMetadata::derive(&records));
        // 指纹为 64 位小写十六进制
        let fp = records_v1_schema_fingerprint();
        assert_eq!(fp.len(), 64);
        assert!(fp
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn vendor_nature_rule_is_declared() {
        // ADR-D6 口径先立：VendorReported 不得升格 Measured；厂商 calibrated=false。
        // M2 无厂商数据摄入（vendor-input 属 M4），此处断言口径映射存在且正确。
        assert_eq!(
            SeriesNature::from(bh_domain::quality::DataNature::VendorReported),
            SeriesNature::VendorReported
        );
        assert_eq!(
            SeriesNature::from(bh_domain::quality::DataNature::Measured),
            SeriesNature::Measured
        );
        assert_ne!(SeriesNature::VendorReported, SeriesNature::Measured);
    }

    /// P29：nature 规范 snake_case（纠正 VendorReported→"vendorreported" 漂移）。
    #[test]
    fn nature_as_str_is_snake_case() {
        assert_eq!(SeriesNature::Measured.as_str(), "measured");
        assert_eq!(SeriesNature::Estimated.as_str(), "estimated");
        assert_eq!(SeriesNature::VendorReported.as_str(), "vendor_reported");
        assert_eq!(SeriesNature::Derived.as_str(), "derived");
        for n in [
            SeriesNature::Measured,
            SeriesNature::Estimated,
            SeriesNature::VendorReported,
            SeriesNature::Derived,
        ] {
            assert_eq!(
                serde_json::to_value(n).unwrap().as_str().unwrap(),
                n.as_str()
            );
        }
    }

    #[test]
    fn empty_records_empty_series() {
        let m = SeriesMetadata::derive(&[]);
        assert!(m.series.is_empty());
        let json = serde_json::to_string(&m).unwrap();
        let back: SeriesMetadata = serde_json::from_str(&json).unwrap();
        assert_eq!(m, back);
    }

    /// P29：vendor 条目加性（nature/calibrated/adapter_ref/指纹），无 vendor 等价 derive。
    #[test]
    fn derive_with_vendor_additive_entries() {
        let records = vec![rec("checkin.bt", 1), rec("power.use.app", 1)];
        let base = SeriesMetadata::derive(&records);
        assert_eq!(SeriesMetadata::derive_with_vendor(&records, None), base);
        let doc_json = format!(
            r#"{{"format":"vendor-extension/v1","schema_fingerprint":"{}","vendor_id":"synthetic-vendor","adapter_version":"0.1.0","provenance":{{"source_form":"sidecar_file","sample_origin":"synthetic_sanitized","collected_at":"2026-11-13","section_name":null}},"nature":"vendor_reported","calibrated":false,"series":[{{"metric_name":"battery.current_avg","entity_ref":"hardware:battery","unit":"uA","clock":"wall_clock","epoch":"unix_us","valid_from":1763000000000000,"valid_to":1763003600000000,"samples":[{{"t":1763000000000000,"value":-120000}}],"gaps":[],"reason_code":"VENDOR_EXTENSION"}}]}}"#,
            bh_vendor::vendor_extension_schema_fingerprint()
        );
        let ing =
            bh_vendor::ingest_bytes(doc_json.as_bytes(), bh_vendor::VENDOR_MAX_FILE_BYTES).unwrap();
        let m = SeriesMetadata::derive_with_vendor(&records, Some(&ing));
        assert_eq!(m.series.len(), base.series.len() + 1);
        for b in &base.series {
            assert!(m.series.contains(b), "既有 compat 条目不得改变");
        }
        let v = m
            .series
            .iter()
            .find(|s| s.adapter_ref == "vendor-input")
            .unwrap();
        assert_eq!(v.nature, SeriesNature::VendorReported);
        assert!(!v.calibrated);
        assert_eq!(v.source_id, ing.source_id);
        assert_eq!(
            v.schema_fingerprint,
            bh_vendor::vendor_extension_schema_fingerprint()
        );
        assert_eq!(
            v.series_id,
            format!("battery.current_avg|{}", ing.source_id)
        );
        let ids: Vec<&str> = m.series.iter().map(|s| s.series_id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
        assert_eq!(m, SeriesMetadata::derive_with_vendor(&records, Some(&ing)));
    }
}
