//! 组装器：IR → `vendor-extension/v1`。单位换算（整数比例）、排序去重、缺口登记、
//! 有效区间与 provenance 统一在这里处理；产物经 `validate()` 自检后才交给写盘。

use bh_vendor::{
    vendor_extension_schema_fingerprint, SourceForm, VendorClock, VendorEpoch, VendorExtension,
    VendorGap, VendorNature, VendorProvenance, VendorSample, VendorSeries,
    VENDOR_EXTENSION_SCHEMA_VERSION,
};

use crate::clock::format_utc_seconds;
use crate::error::ConvertError;
use crate::ir::{IrBundle, IrSeries};

/// series 级登记原因码（07 §4）。
pub const SERIES_REASON_CODE: &str = "VENDOR_EXTENSION";
/// 缺口原因码：源未记录（休眠/关机/未在充电）。
pub const GAP_REASON_CODE: &str = "PARTIAL_DATA";
/// 每条 series 的缺口上限；超限则阈值翻倍重算。
pub const GAP_CAP: usize = 256;
/// 阈值翻倍的上限（秒）：一年。
pub const MAX_GAP_THRESHOLD_S: u64 = 365 * 86_400;

/// sidecar 头部的来源声明（07 §5）。
pub struct ProvenanceSpec<'a> {
    pub vendor_id: &'a str,
    pub sample_origin: &'a str,
    /// `--collected-at`；缺省取全部采样的最大时刻（禁用当前时间）。
    pub collected_at: Option<&'a str>,
    pub section_name: &'a str,
}

/// 单条 series 的组装结果摘要（进转换报告）。
#[derive(Debug, Clone)]
pub struct SeriesOutcome {
    pub metric_name: String,
    pub gap_threshold_s: u64,
    pub gaps: usize,
    pub samples: usize,
}

#[derive(Debug)]
pub struct Assembled {
    pub document: VendorExtension,
    pub outcomes: Vec<SeriesOutcome>,
    /// 因无样本而被丢弃的 metric 名。
    pub dropped_empty: Vec<String>,
    pub collected_at: String,
    /// `cli` 或 `max_sample`。
    pub collected_at_origin: &'static str,
}

/// IR → 契约文档。series 按 `metric_name` 字典序；无任何采样即报错（退出码 3）。
pub fn assemble(bundle: &IrBundle, prov: &ProvenanceSpec) -> Result<Assembled, ConvertError> {
    let mut ordered: Vec<&IrSeries> = bundle.series.iter().collect();
    ordered.sort_by(|a, b| a.metric_name.cmp(&b.metric_name));
    let mut series = Vec::new();
    let mut outcomes = Vec::new();
    let mut dropped_empty = Vec::new();
    let mut max_t: Option<i64> = None;
    for s in ordered {
        if s.samples.is_empty() {
            dropped_empty.push(s.metric_name.clone());
            continue;
        }
        let (built, outcome) = build_series(s)?;
        max_t = Some(max_t.map_or(built.valid_to, |m| m.max(built.valid_to)));
        series.push(built);
        outcomes.push(outcome);
    }
    if series.is_empty() {
        return Err(ConvertError::undecodable(
            "格式族命中但没有任何可发射的采样点",
        ));
    }
    let (collected_at, collected_at_origin) = match prov.collected_at {
        Some(c) => (c.to_string(), "cli"),
        None => (format_utc_seconds(max_t.unwrap_or(0)), "max_sample"),
    };
    let document = VendorExtension {
        format: VENDOR_EXTENSION_SCHEMA_VERSION.to_string(),
        schema_fingerprint: vendor_extension_schema_fingerprint(),
        vendor_id: prov.vendor_id.to_string(),
        adapter_version: crate::CONVERTER_VERSION.to_string(),
        provenance: VendorProvenance {
            source_form: SourceForm::BugreportSection,
            sample_origin: prov.sample_origin.to_string(),
            collected_at,
            section_name: Some(prov.section_name.to_string()),
        },
        nature: VendorNature::VendorReported,
        calibrated: false,
        series,
    };
    document
        .validate()
        .map_err(|e| ConvertError::self_check(format!("契约自检失败: {e}")))?;
    let collected_at = document.provenance.collected_at.clone();
    Ok(Assembled {
        document,
        outcomes,
        dropped_empty,
        collected_at,
        collected_at_origin,
    })
}

fn build_series(s: &IrSeries) -> Result<(VendorSeries, SeriesOutcome), ConvertError> {
    // 比例换算 → 按时刻稳定排序 → 同时刻去重（后到者覆盖先到者）。
    let mut raw: Vec<(i64, i64)> = s.samples.iter().map(|p| (p.t_us, p.v)).collect();
    raw.sort_by_key(|p| p.0);
    let mut samples: Vec<VendorSample> = Vec::with_capacity(raw.len());
    for (t, v) in raw {
        let value = v.checked_mul(s.scale).ok_or_else(|| {
            ConvertError::undecodable(format!("{}: 数值 {v} × {} 溢出", s.metric_name, s.scale))
        })?;
        match samples.last_mut() {
            Some(last) if last.t == t => last.value = value,
            _ => samples.push(VendorSample { t, value }),
        }
    }
    let first_t = samples.first().map_or(0, |p| p.t);
    let last_t = samples.last().map_or(0, |p| p.t);
    // 缺口：阈值翻倍直到不超过上限。
    let mut threshold = s.gap_threshold_s.max(1);
    let mut gaps = compute_gaps(&samples, threshold);
    while gaps.len() > GAP_CAP && threshold < MAX_GAP_THRESHOLD_S {
        threshold = threshold.saturating_mul(2).min(MAX_GAP_THRESHOLD_S);
        gaps = compute_gaps(&samples, threshold);
    }
    let outcome = SeriesOutcome {
        metric_name: s.metric_name.clone(),
        gap_threshold_s: threshold,
        gaps: gaps.len(),
        samples: samples.len(),
    };
    let built = VendorSeries {
        metric_name: s.metric_name.clone(),
        entity_ref: s.entity_ref.to_string(),
        unit: s.unit.to_string(),
        clock: VendorClock::WallClock,
        epoch: VendorEpoch::UnixUs,
        valid_from: first_t,
        valid_to: last_t,
        samples,
        gaps,
        reason_code: SERIES_REASON_CODE.to_string(),
    };
    Ok((built, outcome))
}

fn compute_gaps(samples: &[VendorSample], threshold_s: u64) -> Vec<VendorGap> {
    let limit = threshold_s * 1_000_000;
    samples
        .windows(2)
        .filter(|w| (w[1].t - w[0].t) as u64 > limit)
        .map(|w| VendorGap {
            from: w[0].t,
            to: w[1].t,
            reason_code: GAP_REASON_CODE.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{SignConvention, UnitStatus};

    fn series(name: &str, scale: i64, threshold: u64, samples: &[(i64, i64)]) -> IrSeries {
        let mut s = IrSeries::new(
            name,
            "hardware:battery",
            "mV",
            scale,
            threshold,
            "csv",
            UnitStatus::Confirmed,
            SignConvention::NotApplicable,
        );
        for &(t, v) in samples {
            s.push(t, v);
        }
        s
    }

    fn prov() -> ProvenanceSpec<'static> {
        ProvenanceSpec {
            vendor_id: "xiaomi",
            sample_origin: "synthetic_sanitized",
            collected_at: None,
            section_name: "charge_logger.tar",
        }
    }

    fn base() -> i64 {
        1_767_315_600_000_000
    }

    #[test]
    fn scales_sorts_and_dedupes_equal_timestamps_keeping_last() {
        let s = series(
            "m.x",
            10,
            600,
            &[
                (base() + 2_000_000, 3),
                (base(), 1),
                (base(), 9),
                (base() + 1_000_000, 2),
            ],
        );
        let built = build_series(&s).unwrap().0;
        let got: Vec<(i64, i64)> = built.samples.iter().map(|p| (p.t, p.value)).collect();
        assert_eq!(
            got,
            [
                (base(), 90),
                (base() + 1_000_000, 20),
                (base() + 2_000_000, 30)
            ]
        );
        assert_eq!(
            (built.valid_from, built.valid_to),
            (base(), base() + 2_000_000)
        );
        assert!(built.gaps.is_empty());
        assert_eq!(built.reason_code, "VENDOR_EXTENSION");
    }

    #[test]
    fn gap_declared_when_interval_exceeds_threshold() {
        let s = series(
            "m.x",
            1,
            60,
            &[
                (base(), 1),
                (base() + 61_000_000, 2),
                (base() + 120_000_000, 3),
            ],
        );
        let built = build_series(&s).unwrap().0;
        assert_eq!(built.gaps.len(), 1);
        assert_eq!(
            (built.gaps[0].from, built.gaps[0].to),
            (base(), base() + 61_000_000)
        );
        assert_eq!(built.gaps[0].reason_code, "PARTIAL_DATA");
    }

    #[test]
    fn gap_cap_doubles_threshold_until_under_cap() {
        // 600 个间隔，每个 61 s：阈值 60 s 时 600 条缺口 → 翻倍到 120 s 时 0 条。
        let samples: Vec<(i64, i64)> = (0..=600).map(|i| (base() + i * 61_000_000, i)).collect();
        let s = series("m.x", 1, 60, &samples);
        let (built, outcome) = build_series(&s).unwrap();
        assert!(built.gaps.len() <= GAP_CAP);
        assert_eq!(outcome.gap_threshold_s, 120);
        assert_eq!(outcome.gaps, 0);
    }

    #[test]
    fn overflow_is_undecodable_not_panic() {
        let s = series("m.x", 10, 60, &[(base(), i64::MAX)]);
        assert_eq!(
            build_series(&s).unwrap_err().code,
            crate::exit_code::UNDECODABLE
        );
    }

    #[test]
    fn assemble_sets_provenance_and_derives_collected_at_from_max_sample() {
        let mut b = IrBundle::new("xiaomi.mca");
        b.series.push(series(
            "b.y",
            1,
            60,
            &[(base(), 1), (base() + 5_000_000, 2)],
        ));
        b.series
            .push(series("a.z", 1, 60, &[(base() + 1_000_000, 7)]));
        b.series.push(series("c.empty", 1, 60, &[]));
        let got = assemble(&b, &prov()).unwrap();
        assert_eq!(got.dropped_empty, ["c.empty"]);
        let names: Vec<&str> = got
            .document
            .series
            .iter()
            .map(|s| s.metric_name.as_str())
            .collect();
        assert_eq!(names, ["a.z", "b.y"], "按 metric_name 字典序");
        assert_eq!(got.collected_at, "2026-01-02T01:00:05Z");
        assert_eq!(got.collected_at_origin, "max_sample");
        let p = &got.document.provenance;
        assert_eq!(p.sample_origin, "synthetic_sanitized");
        assert_eq!(p.section_name.as_deref(), Some("charge_logger.tar"));
        assert!(!got.document.calibrated);
    }

    #[test]
    fn explicit_collected_at_wins_and_empty_bundle_is_undecodable() {
        let mut b = IrBundle::new("xiaomi.mca");
        b.series.push(series("a.z", 1, 60, &[(base(), 7)]));
        let got = assemble(
            &b,
            &ProvenanceSpec {
                collected_at: Some("2026-01-02T00:00:00Z"),
                ..prov()
            },
        )
        .unwrap();
        assert_eq!(
            (got.collected_at.as_str(), got.collected_at_origin),
            ("2026-01-02T00:00:00Z", "cli")
        );
        let empty = IrBundle::new("xiaomi.mca");
        assert_eq!(
            assemble(&empty, &prov()).unwrap_err().code,
            crate::exit_code::UNDECODABLE
        );
    }
}
