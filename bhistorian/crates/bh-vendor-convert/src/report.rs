//! 转换报告与探测报告（JSON，确定性输出：固定字段序、无当前时间）。
//! 设备标识只列字段名，永不出值（07 §7）。

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::assembler::SeriesOutcome;
use crate::error::ConvertError;
use crate::input::InputBundle;
use crate::ir::{IrBundle, NotEmitted, SkippedLines};
use crate::probe::FamilyHit;

pub const REPORT_FORMAT: &str = "bh-vendor-convert-report/1";
pub const PROBE_FORMAT: &str = "bh-vendor-convert-probe/1";

/// 写 JSON（pretty + 尾换行）；父目录不存在则创建。
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), ConvertError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut text = serde_json::to_string_pretty(value)
        .map_err(|e| ConvertError::self_check(format!("报告序列化失败: {e}")))?;
    text.push('\n');
    fs::write(path, text)?;
    Ok(())
}

#[derive(Serialize)]
pub struct InputReport {
    pub kind: &'static str,
    pub label: String,
    pub files: usize,
    pub bytes: u64,
    pub sha256: String,
    /// 本次装载的目标 section 读取预算（字节）。
    pub section_budget_bytes: u64,
    /// 因预算不足被跳过的目标成员（显式截断声明）。
    pub truncated: Vec<crate::input::TruncatedMember>,
    /// `--extra` 并入的输入标签（无 extra 时省略，保持旧报告字节不变）。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extras: Vec<String>,
}

impl InputReport {
    pub fn new(bundle: &InputBundle) -> Self {
        Self {
            kind: bundle.kind.as_str(),
            label: bundle.label.clone(),
            files: bundle.files.len(),
            bytes: bundle.total_bytes,
            sha256: bundle.sha256.clone(),
            section_budget_bytes: bundle.budget.max_section_bytes,
            truncated: bundle.truncated.clone(),
            extras: Vec::new(),
        }
    }
}

#[derive(Serialize)]
pub struct SourceReport {
    pub name: String,
    pub kind: &'static str,
    pub bytes: usize,
    pub rows: usize,
    pub sha256_16: String,
    pub header_ok: bool,
}

#[derive(Serialize)]
pub struct FamilyReport {
    pub family: &'static str,
    pub status: &'static str,
    pub evidence: Vec<String>,
    pub sources: Vec<SourceReport>,
}

impl From<&FamilyHit> for FamilyReport {
    fn from(h: &FamilyHit) -> Self {
        Self {
            family: h.family,
            status: h.status.as_str(),
            evidence: h.evidence.clone(),
            sources: h
                .sources
                .iter()
                .map(|s| SourceReport {
                    name: s.name.clone(),
                    kind: s.kind,
                    bytes: s.bytes,
                    rows: s.rows,
                    sha256_16: s.sha256_16.clone(),
                    header_ok: s.header_ok,
                })
                .collect(),
        }
    }
}

/// `probe` 子命令的输出（也用于 `convert` 未发现格式族时）。
#[derive(Serialize)]
pub struct ProbeOutput {
    pub format: &'static str,
    pub converter_version: &'static str,
    /// `probed` 或 `no_family_found`。
    pub status: &'static str,
    pub input: InputReport,
    /// 只列非 Absent 的族。
    pub families: Vec<FamilyReport>,
}

#[derive(Serialize)]
pub struct Assumptions {
    pub vendor_id: String,
    pub sample_origin: String,
    pub timezone: Option<String>,
    pub timezone_origin: Option<&'static str>,
    pub collected_at: Option<String>,
    pub collected_at_origin: Option<&'static str>,
}

#[derive(Serialize)]
pub struct SeriesReport {
    pub metric_name: String,
    pub source: &'static str,
    pub entity_ref: String,
    pub unit: &'static str,
    pub scale: i64,
    pub samples: usize,
    pub gaps: usize,
    pub gap_threshold_s: u64,
    pub first_t: i64,
    pub last_t: i64,
    pub unit_status: &'static str,
    pub sign_convention: &'static str,
    /// 全部采样为同一值时给出该值（如本样本中恒为 0 的电荷泵列），便于读者识别无信息量的 series。
    pub constant_value: Option<i64>,
}

#[derive(Serialize)]
pub struct NotEmittedReport {
    pub source: &'static str,
    pub field: String,
    pub reason: &'static str,
    pub detail: String,
    pub evidence: String,
}

impl From<&NotEmitted> for NotEmittedReport {
    fn from(n: &NotEmitted) -> Self {
        Self {
            source: n.source,
            field: n.field.clone(),
            reason: n.reason,
            detail: n.detail.clone(),
            evidence: n.evidence.clone(),
        }
    }
}

#[derive(Serialize)]
pub struct SkippedReport {
    pub source: String,
    pub count: u64,
    pub first: Option<String>,
}

impl From<&SkippedLines> for SkippedReport {
    fn from(s: &SkippedLines) -> Self {
        Self {
            source: s.file.clone(),
            count: s.count,
            first: s.first.clone(),
        }
    }
}

#[derive(Serialize, Clone)]
pub struct SidecarReport {
    pub bytes: usize,
    pub sha256: String,
    pub source_id: String,
    pub series: usize,
    pub samples: usize,
}

/// `convert` 子命令的完整报告。
#[derive(Serialize)]
pub struct ConvertReport {
    pub format: &'static str,
    pub converter_version: &'static str,
    pub schema_fingerprint: String,
    /// `ok` 或 `undecodable`。
    pub status: &'static str,
    pub input: InputReport,
    pub probe: Vec<FamilyReport>,
    pub assumptions: Assumptions,
    pub series: Vec<SeriesReport>,
    pub not_emitted: Vec<NotEmittedReport>,
    pub skipped_lines: Vec<SkippedReport>,
    pub warnings: Vec<String>,
    pub sidecar: Option<SidecarReport>,
}

impl ConvertReport {
    /// 解码/组装失败时的报告（退出码 3）。
    pub fn failure(
        bundle: &InputBundle,
        hits: &[FamilyHit],
        assumptions: Assumptions,
        error: &ConvertError,
    ) -> Self {
        Self {
            format: REPORT_FORMAT,
            converter_version: crate::CONVERTER_VERSION,
            schema_fingerprint: bh_vendor::vendor_extension_schema_fingerprint(),
            status: "undecodable",
            input: InputReport::new(bundle),
            probe: hits.iter().map(FamilyReport::from).collect(),
            assumptions,
            series: Vec::new(),
            not_emitted: Vec::new(),
            skipped_lines: Vec::new(),
            warnings: vec![format!("error {}: {}", error.code, error.message)],
            sidecar: None,
        }
    }

    /// 成功时的报告。
    pub fn success(
        bundle: &InputBundle,
        hits: &[FamilyHit],
        assumptions: Assumptions,
        ir: &IrBundle,
        outcomes: &[SeriesOutcome],
        extra_warnings: Vec<String>,
        sidecar: SidecarReport,
    ) -> Self {
        let mut warnings = ir.warnings.clone();
        warnings.extend(extra_warnings);
        Self {
            format: REPORT_FORMAT,
            converter_version: crate::CONVERTER_VERSION,
            schema_fingerprint: bh_vendor::vendor_extension_schema_fingerprint(),
            status: "ok",
            input: InputReport::new(bundle),
            probe: hits.iter().map(FamilyReport::from).collect(),
            assumptions,
            series: series_reports(ir, outcomes),
            not_emitted: ir.not_emitted.iter().map(NotEmittedReport::from).collect(),
            skipped_lines: ir.skipped.iter().map(SkippedReport::from).collect(),
            warnings,
            sidecar: Some(sidecar),
        }
    }
}

/// 发射 series 的逐条摘要（取自 IR 与组装结果）。
pub fn series_reports(ir: &IrBundle, outcomes: &[SeriesOutcome]) -> Vec<SeriesReport> {
    ir.series
        .iter()
        .filter(|s| !s.samples.is_empty())
        .map(|s| {
            let (samples, gaps, gap_threshold_s) = outcomes
                .iter()
                .find(|o| o.metric_name == s.metric_name)
                .map_or((0, 0, s.gap_threshold_s), |o| {
                    (o.samples, o.gaps, o.gap_threshold_s)
                });
            SeriesReport {
                metric_name: s.metric_name.clone(),
                source: s.source,
                entity_ref: s.entity_ref.clone(),
                unit: s.unit,
                scale: s.scale,
                samples,
                gaps,
                gap_threshold_s,
                first_t: s.samples.iter().map(|p| p.t_us).min().unwrap_or(0),
                last_t: s.samples.iter().map(|p| p.t_us).max().unwrap_or(0),
                unit_status: s.unit_status.as_str(),
                sign_convention: s.sign_convention.as_str(),
                constant_value: constant_value(s),
            }
        })
        .collect()
}

fn constant_value(s: &crate::ir::IrSeries) -> Option<i64> {
    let first = s.samples.first()?.v;
    s.samples.iter().all(|p| p.v == first).then_some(first)
}
