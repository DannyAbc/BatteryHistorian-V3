use bh_record::{RecordValue, StandardRecord};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const DEFAULT_MODEL_COVERAGE_MIN: f64 = 0.3;
pub const POWER_COMPONENT_EXCEEDS_REFERENCE: &str = "POWER_COMPONENT_EXCEEDS_REFERENCE";
pub const POWER_COMPONENT_NEGATIVE: &str = "POWER_COMPONENT_NEGATIVE";
pub const POWER_COMPONENT_UNKNOWN: &str = "POWER_COMPONENT_UNKNOWN";
pub const POWER_MODEL_LOW_COVERAGE: &str = "POWER_MODEL_LOW_COVERAGE";
pub const POWER_MODEL_APP_SUM_EXCEEDS_REFERENCE: &str = "POWER_MODEL_APP_SUM_EXCEEDS_REFERENCE";
pub const POWER_MODEL_VS_DISCHARGE_GAP: &str = "POWER_MODEL_VS_DISCHARGE_GAP";
pub const DEFAULT_MODEL_DISCHARGE_GAP_MAX: f64 = 0.2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerValueIssue {
    pub raw_name: String,
    pub occurrence: u64,
    pub value_mah: f64,
    pub reference_mah: f64,
    pub reference_kind: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerModelWarning {
    pub severity: String,
    pub code: String,
    pub observed: Option<f64>,
    pub reference: Option<f64>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerModelAudit {
    pub nature: String,
    pub model_total_mah: Option<f64>,
    pub discharge_total_mah: Option<f64>,
    pub battery_capacity_mah: Option<f64>,
    pub app_power_sum: f64,
    pub coverage_ratio: Option<f64>,
    pub app_to_discharge_ratio: Option<f64>,
    pub coverage_min: f64,
    pub quality_evidence: Option<String>,
    pub component_issues: Vec<PowerValueIssue>,
    pub warnings: Vec<PowerModelWarning>,
}

fn finite_number(value: Option<&RecordValue>) -> Option<f64> {
    match value {
        Some(RecordValue::Int(v)) => Some(*v as f64),
        Some(RecordValue::Float(v)) if v.is_finite() => Some(*v),
        _ => None,
    }
}

fn first_number(raw: &[StandardRecord], metric: &str, key: &str) -> Option<f64> {
    raw.iter()
        .find(|r| r.order_key.metric_name == metric)
        .and_then(|r| finite_number(r.values.get(key)))
        .filter(|v| *v > 0.0)
}

fn reference_for(
    value: f64,
    model_total: Option<f64>,
    capacity: Option<f64>,
) -> Option<(f64, String)> {
    [
        model_total.map(|v| (v, "pws")),
        capacity.map(|v| (v, "battery_capacity")),
    ]
    .into_iter()
    .flatten()
    .filter(|(v, _)| v.is_finite() && *v > 0.0 && value > *v)
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(v, k)| (v, k.to_string()))
}

pub fn audit_component_value(
    raw_name: &str,
    occurrence: u64,
    value: f64,
    model_total: Option<f64>,
    battery_capacity: Option<f64>,
) -> Vec<PowerValueIssue> {
    let mut issues = Vec::new();
    if value < 0.0 {
        issues.push(PowerValueIssue {
            raw_name: raw_name.to_string(),
            occurrence,
            value_mah: value,
            reference_mah: 0.0,
            reference_kind: "non_negative".to_string(),
            code: POWER_COMPONENT_NEGATIVE.to_string(),
        });
    }
    if let Some((reference, kind)) = reference_for(value, model_total, battery_capacity) {
        issues.push(PowerValueIssue {
            raw_name: raw_name.to_string(),
            occurrence,
            value_mah: value,
            reference_mah: reference,
            reference_kind: kind,
            code: POWER_COMPONENT_EXCEEDS_REFERENCE.to_string(),
        });
    }
    issues
}

pub fn build_power_model_audit(raw: &[StandardRecord], app_power_sum: f64) -> PowerModelAudit {
    let model_total_mah = first_number(raw, "checkin.pws", "computed_power_mah");
    let discharge_total_mah = first_number(raw, "checkin.dc", "total_mah");
    let battery_capacity_mah = first_number(raw, "checkin.pws", "battery_capacity_mah")
        .or_else(|| first_number(raw, "checkin.bt", "estimated_battery_capacity_mah"));
    let coverage_ratio = model_total_mah.map(|total| app_power_sum / total);
    let app_to_discharge_ratio = discharge_total_mah.map(|total| app_power_sum / total);
    let mut component_issues = Vec::new();
    let mut unknown = 0u64;
    let mut occurrences = std::collections::BTreeMap::<String, u64>::new();
    for rec in raw
        .iter()
        .filter(|r| r.order_key.metric_name == "checkin.pwi")
    {
        let Some(RecordValue::Str(name)) = rec.values.get("name") else {
            continue;
        };
        if name == "uid" {
            continue;
        }
        let occurrence = occurrences.entry(name.clone()).or_default();
        let current_occurrence = *occurrence;
        *occurrence += 1;
        let Some(value) = finite_number(rec.values.get("computed_power_mah")) else {
            continue;
        };
        component_issues.extend(audit_component_value(
            name,
            current_occurrence,
            value,
            model_total_mah,
            battery_capacity_mah,
        ));
        if name == "???" {
            unknown += 1;
        }
    }
    let mut warnings = Vec::new();
    if let Some(ratio) = coverage_ratio.filter(|v| v.is_finite()) {
        if ratio < DEFAULT_MODEL_COVERAGE_MIN {
            warnings.push(PowerModelWarning {
                severity: "warning".to_string(),
                code: POWER_MODEL_LOW_COVERAGE.to_string(),
                observed: Some(ratio),
                reference: Some(DEFAULT_MODEL_COVERAGE_MIN),
                detail:
                    "模型 app 汇总覆盖低于阈值；排名只表示已上报 UID 模型值，不代表真实耗电占比"
                        .to_string(),
            });
        }
    }
    if let (Some(model), Some(discharge)) = (model_total_mah, discharge_total_mah) {
        let gap = (model - discharge).abs() / discharge;
        if gap >= DEFAULT_MODEL_DISCHARGE_GAP_MAX {
            warnings.push(PowerModelWarning {
                severity: "warning".to_string(),
                code: POWER_MODEL_VS_DISCHARGE_GAP.to_string(),
                observed: Some(gap),
                reference: Some(DEFAULT_MODEL_DISCHARGE_GAP_MAX),
                detail: format!(
                    "模型算耗 {model:.3} mAh 与实测放电 {discharge:.3} mAh 相差 {gap:.1}%；模型覆盖或单位需复核"
                ),
            });
        }
    }
    if let Some((reference, _kind)) =
        reference_for(app_power_sum, model_total_mah, battery_capacity_mah)
    {
        warnings.push(PowerModelWarning {
            severity: "warning".to_string(),
            code: POWER_MODEL_APP_SUM_EXCEEDS_REFERENCE.to_string(),
            observed: Some(app_power_sum),
            reference: Some(reference),
            detail: "app 汇总超过模型/容量参照；保留原值并标记源数据或单位异常".to_string(),
        });
    }
    let mut component_warning_codes = std::collections::BTreeSet::new();
    for issue in &component_issues {
        if component_warning_codes.insert(issue.code.as_str()) {
            warnings.push(PowerModelWarning {
                severity: "warning".to_string(),
                code: issue.code.clone(),
                observed: Some(issue.value_mah),
                reference: Some(issue.reference_mah),
                detail: "组件功耗为负或超过模型/容量参照；保留原值并标记源数据或单位异常，明细见 component_issues"
                    .to_string(),
            });
        }
    }
    if unknown > 0 {
        warnings.push(PowerModelWarning {
            severity: "info".to_string(),
            code: POWER_COMPONENT_UNKNOWN.to_string(),
            observed: Some(unknown as f64),
            reference: None,
            detail: "存在 wire 未命名的 ??? 组件；按原始行序保留，不推断枚举名".to_string(),
        });
    }
    let quality_evidence = (!component_issues.is_empty()
        || warnings.iter().any(|warning| warning.severity == "warning"))
    .then(|| "low".to_string());
    PowerModelAudit {
        nature: "estimated".to_string(),
        model_total_mah,
        discharge_total_mah,
        battery_capacity_mah,
        app_power_sum,
        coverage_ratio,
        app_to_discharge_ratio,
        coverage_min: DEFAULT_MODEL_COVERAGE_MIN,
        quality_evidence,
        component_issues,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::entity::EntityKey;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::quality::Quality;
    use bh_domain::scope::AggregationScope;

    fn rec(metric: &str, values: &[(&str, RecordValue)]) -> StandardRecord {
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock: bh_domain::time::Clock::WallClock,
            segment_id: bh_domain::time::SegmentId(0),
            optional_time: None,
            entity_key: EntityKey(String::new()),
            record_kind: RecordKind::Aggregate,
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([1; 32]),
            record_id: Id32([1; 32]),
        };
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values: values
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn flags_extreme_component_without_changing_value() {
        let raw = vec![
            rec(
                "checkin.pws",
                &[
                    ("computed_power_mah", RecordValue::Float(499.0)),
                    ("battery_capacity_mah", RecordValue::Float(8469.0)),
                ],
            ),
            rec("checkin.dc", &[("total_mah", RecordValue::Float(509.0))]),
            rec(
                "checkin.pwi",
                &[
                    ("name", RecordValue::Str("cell".to_string())),
                    ("computed_power_mah", RecordValue::Float(369_517_575.0)),
                ],
            ),
        ];
        let audit = build_power_model_audit(&raw, 40.3);
        assert_eq!(audit.model_total_mah, Some(499.0));
        assert_eq!(audit.discharge_total_mah, Some(509.0));
        assert_eq!(audit.component_issues.len(), 1);
        assert_eq!(audit.component_issues[0].value_mah, 369_517_575.0);
        assert_eq!(
            audit.component_issues[0].code,
            POWER_COMPONENT_EXCEEDS_REFERENCE
        );
        assert_eq!(audit.quality_evidence.as_deref(), Some("low"));
        assert!(audit
            .warnings
            .iter()
            .any(|w| w.code == POWER_COMPONENT_EXCEEDS_REFERENCE));
        assert!(audit
            .warnings
            .iter()
            .any(|w| w.code == POWER_MODEL_LOW_COVERAGE));
    }

    #[test]
    fn model_discharge_gap_is_warning_and_unknown_component_is_info() {
        let raw = vec![
            rec(
                "checkin.pws",
                &[("computed_power_mah", RecordValue::Float(2332.0))],
            ),
            rec("checkin.dc", &[("total_mah", RecordValue::Int(3460))]),
            rec("checkin.pwi", &[("name", RecordValue::Str("???".into()))]),
        ];
        let audit = build_power_model_audit(&raw, 0.0);
        assert!(audit.warnings.iter().any(|warning| {
            warning.code == POWER_MODEL_VS_DISCHARGE_GAP && warning.severity == "warning"
        }));
        assert!(audit.warnings.iter().any(|warning| {
            warning.code == POWER_COMPONENT_UNKNOWN && warning.severity == "info"
        }));
        let only_unknown = build_power_model_audit(&raw[2..], 0.0);
        assert_eq!(only_unknown.quality_evidence, None);
    }

    #[test]
    fn low_coverage_has_reference_and_unknown_rows_are_counted() {
        let raw = vec![
            rec(
                "checkin.pws",
                &[("computed_power_mah", RecordValue::Float(100.0))],
            ),
            rec(
                "checkin.pwi",
                &[
                    ("name", RecordValue::Str("???".to_string())),
                    ("computed_power_mah", RecordValue::Float(1.0)),
                ],
            ),
        ];
        let audit = build_power_model_audit(&raw, 20.0);
        assert_eq!(audit.coverage_ratio, Some(0.2));
        assert!(audit
            .warnings
            .iter()
            .any(|w| w.code == POWER_MODEL_LOW_COVERAGE));
        assert!(audit
            .warnings
            .iter()
            .any(|w| w.code == POWER_COMPONENT_UNKNOWN));
    }
}
