use std::collections::BTreeMap;

use bh_domain::quality::RegisteredReason;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::capability_detail::{CapabilityDetail, CapabilityEvidence, CompatProfile};
use crate::CapabilityStatus;

pub const CAPABILITY_DETAIL_SCHEMA_VERSION_V2: &str = "capability-detail/v2";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionStatus {
    Complete,
    Partial,
    Empty,
    Unsupported,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectionObservation {
    pub status: ProjectionStatus,
    pub raw_count: Option<u64>,
    pub emitted_count: Option<u64>,
    /// 只在投影器实际逐行统计时有值；多行聚合成一条时不做减法伪造。
    pub dropped_count: Option<u64>,
    pub reason_code: Option<String>,
}

impl ProjectionObservation {
    pub fn from_counts(raw_count: u64, emitted_count: u64) -> Self {
        let (status, reason) = if raw_count == 0 {
            (ProjectionStatus::Empty, None)
        } else if emitted_count == 0 {
            (
                ProjectionStatus::Partial,
                Some(RegisteredReason::PartialData.code().to_string()),
            )
        } else {
            (ProjectionStatus::Complete, None)
        };
        Self {
            status,
            raw_count: Some(raw_count),
            emitted_count: Some(emitted_count),
            dropped_count: None,
            reason_code: reason,
        }
    }

    pub fn unknown() -> Self {
        Self {
            status: ProjectionStatus::Unknown,
            raw_count: None,
            emitted_count: None,
            dropped_count: None,
            reason_code: None,
        }
    }

    fn validate(&self) -> bool {
        self.reason_code
            .as_deref()
            .is_none_or(|code| RegisteredReason::from_code(code).is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilityDetailEntryV2 {
    pub name: String,
    pub layout_status: CapabilityStatus,
    pub report_version: Option<i64>,
    pub compat_profile: CompatProfile,
    pub field: Option<String>,
    pub reason_code: Option<String>,
    pub evidence: CapabilityEvidence,
    /// 类别级条目携带观测；逐字段 unsupported 条目不复制类别计数。
    pub projection: Option<ProjectionObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilityDetailV2 {
    pub schema_version: String,
    pub entries: Vec<CapabilityDetailEntryV2>,
}

impl CapabilityDetailV2 {
    pub fn derive(
        report_version: Option<i64>,
        observations: &BTreeMap<String, ProjectionObservation>,
    ) -> Self {
        Self::from_legacy(&CapabilityDetail::derive(report_version), observations)
    }

    pub fn from_legacy(
        legacy: &CapabilityDetail,
        observations: &BTreeMap<String, ProjectionObservation>,
    ) -> Self {
        let entries = legacy
            .entries
            .iter()
            .map(|entry| {
                let is_category = entry.field.as_deref().is_some_and(|f| !f.contains('.'));
                let projection = if is_category {
                    let category = entry.field.as_deref().unwrap_or_default();
                    let mut observation = observations
                        .get(category)
                        .cloned()
                        .unwrap_or_else(ProjectionObservation::unknown);
                    if observation.status == ProjectionStatus::Unknown
                        && observation.raw_count.is_none()
                        && !observations.is_empty()
                    {
                        observation = ProjectionObservation::from_counts(0, 0);
                    }
                    if entry.status == CapabilityStatus::Unsupported
                        && observation.status == ProjectionStatus::Partial
                    {
                        observation.status = ProjectionStatus::Unsupported;
                        observation.reason_code = entry.reason_code.clone();
                    }
                    Some(observation)
                } else {
                    None
                };
                CapabilityDetailEntryV2 {
                    name: entry.name.clone(),
                    layout_status: entry.status,
                    report_version: entry.report_version,
                    compat_profile: entry.compat_profile,
                    field: entry.field.clone(),
                    reason_code: entry.reason_code.clone(),
                    evidence: entry.evidence.clone(),
                    projection,
                }
            })
            .collect();
        Self {
            schema_version: CAPABILITY_DETAIL_SCHEMA_VERSION_V2.to_string(),
            entries,
        }
    }

    pub fn push_vendor_entry(&mut self, has_gaps: bool) {
        let profile = self
            .entries
            .first()
            .map(|e| e.compat_profile)
            .unwrap_or(CompatProfile::Restricted);
        self.entries.push(CapabilityDetailEntryV2 {
            name: "vendor.extension".to_string(),
            layout_status: if has_gaps {
                CapabilityStatus::Partial
            } else {
                CapabilityStatus::Complete
            },
            report_version: None,
            compat_profile: profile,
            field: None,
            reason_code: Some(RegisteredReason::VendorExtension.code().to_string()),
            evidence: CapabilityEvidence::Unverified,
            projection: None,
        });
    }

    pub fn as_legacy(&self) -> CapabilityDetail {
        CapabilityDetail {
            schema_version: crate::CAPABILITY_DETAIL_SCHEMA_VERSION.to_string(),
            entries: self
                .entries
                .iter()
                .map(|entry| crate::CapabilityDetailEntry {
                    name: entry.name.clone(),
                    status: entry.layout_status,
                    report_version: entry.report_version,
                    compat_profile: entry.compat_profile,
                    field: entry.field.clone(),
                    reason_code: entry.reason_code.clone(),
                    evidence: entry.evidence.clone(),
                })
                .collect(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != CAPABILITY_DETAIL_SCHEMA_VERSION_V2 {
            return Err(format!(
                "unsupported capability-detail schema_version: {}",
                self.schema_version
            ));
        }
        if self.entries.iter().any(|entry| {
            entry
                .reason_code
                .as_deref()
                .is_some_and(|code| RegisteredReason::from_code(code).is_none())
                || entry.projection.as_ref().is_some_and(|p| !p.validate())
        }) {
            return Err("capability-detail reason_code not registered".to_string());
        }
        Ok(())
    }

    pub fn report_version(&self) -> Option<i64> {
        self.entries.first().and_then(|e| e.report_version)
    }

    pub fn compat_profile(&self) -> CompatProfile {
        self.entries
            .first()
            .map(|e| e.compat_profile)
            .unwrap_or(CompatProfile::Restricted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_layout_and_projection_and_preserves_aggregation_counts() {
        let legacy = CapabilityDetail::derive(Some(36));
        let mut observations = BTreeMap::new();
        observations.insert("wl".to_string(), ProjectionObservation::from_counts(4, 2));
        observations.insert("kwl".to_string(), ProjectionObservation::from_counts(3, 0));
        let v2 = CapabilityDetailV2::from_legacy(&legacy, &observations);
        let wl = v2
            .entries
            .iter()
            .find(|e| e.field.as_deref() == Some("wl"))
            .unwrap();
        assert_eq!(wl.layout_status, CapabilityStatus::Complete);
        assert_eq!(
            wl.projection.as_ref().unwrap().status,
            ProjectionStatus::Complete
        );
        assert_eq!(wl.projection.as_ref().unwrap().raw_count, Some(4));
        assert_eq!(wl.projection.as_ref().unwrap().emitted_count, Some(2));
        assert_eq!(wl.projection.as_ref().unwrap().dropped_count, None);
        let kwl = v2
            .entries
            .iter()
            .find(|e| e.field.as_deref() == Some("kwl"))
            .unwrap();
        assert_eq!(
            kwl.projection.as_ref().unwrap().status,
            ProjectionStatus::Partial
        );
        assert_eq!(v2.validate(), Ok(()));
    }

    #[test]
    fn legacy_case_without_observation_is_explicitly_unknown() {
        let v2 =
            CapabilityDetailV2::from_legacy(&CapabilityDetail::derive(Some(36)), &BTreeMap::new());
        let wl = v2
            .entries
            .iter()
            .find(|e| e.field.as_deref() == Some("wl"))
            .unwrap();
        assert_eq!(
            wl.projection.as_ref().unwrap().status,
            ProjectionStatus::Unknown
        );
        assert_eq!(wl.projection.as_ref().unwrap().raw_count, None);
    }

    #[test]
    fn schema_generation_is_stable() {
        let generated =
            serde_json::to_string_pretty(&schemars::schema_for!(CapabilityDetailV2)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/capability-detail-v2.schema.json"
        );
        let checked = std::fs::read_to_string(path).expect("v2 schema 已签入");
        assert_eq!(generated.trim_end(), checked.trim_end());
    }
}
