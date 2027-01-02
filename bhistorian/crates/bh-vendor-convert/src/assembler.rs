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
    /// 是否为满足 sidecar 预算执行了时间桶降采样。
    pub sampled: bool,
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
    // 先按契约体量与 sidecar 预算降采样，再自检：超体量不拒写（N-2）。
    let mut thresholds: std::collections::BTreeMap<String, u64> = outcomes
        .iter()
        .map(|o| (o.metric_name.clone(), o.gap_threshold_s))
        .collect();
    let (document, sampled) = fit_document_budget(document, &mut thresholds)?;
    document
        .validate()
        .map_err(|e| ConvertError::self_check(format!("契约自检失败: {e}")))?;
    // 报告口径与最终侧车一致：降采样后的采样数/缺口数/实际阈值。
    let outcomes = outcomes
        .into_iter()
        .map(|mut o| {
            if let Some(s) = document.series.iter().find(|s| s.metric_name == o.metric_name) {
                o.samples = s.samples.len();
                o.gaps = s.gaps.len();
                if let Some(&thr) = thresholds.get(&o.metric_name) {
                    o.gap_threshold_s = thr;
                }
            }
            o
        })
        .collect();
    let collected_at = document.provenance.collected_at.clone();
    Ok(Assembled {
        document,
        outcomes,
        dropped_empty,
        collected_at,
        collected_at_origin,
        sampled,
    })
}

/// 降采样后按该 series 的缺口阈值重算缺口（阈值翻倍至上限），
/// 使缺口声明始终描述「实际发射的采样」而非原始采样；返回实际使用的阈值。
fn regaps(series: &mut VendorSeries, threshold: u64) -> u64 {
    let mut threshold = threshold.max(1);
    let mut gaps = compute_gaps(&series.samples, threshold);
    while gaps.len() > GAP_CAP && threshold < MAX_GAP_THRESHOLD_S {
        threshold = threshold.saturating_mul(2).min(MAX_GAP_THRESHOLD_S);
        gaps = compute_gaps(&series.samples, threshold);
    }
    series.gaps = gaps;
    threshold
}

fn fit_document_budget(
    mut document: VendorExtension,
    thresholds: &mut std::collections::BTreeMap<String, u64>,
) -> Result<(VendorExtension, bool), ConvertError> {
    let encoded = |doc: &VendorExtension| {
        serde_json::to_vec(doc)
            .map(|mut bytes| {
                bytes.push(b'\n');
                bytes
            })
            .map_err(|e| ConvertError::self_check(format!("sidecar 序列化失败: {e}")))
    };
    // 契约采样数上限（单 series / 总量）：超限先按时间桶降采样，首末值保留，绝不拒写。
    let mut sampled = false;
    for series in &mut document.series {
        if series.samples.len() > bh_vendor::VENDOR_MAX_SAMPLES_PER_SERIES {
            series.samples = downsample_time_buckets(
                &series.samples,
                bh_vendor::VENDOR_MAX_SAMPLES_PER_SERIES,
            );
            series.reason_code = "PARTIAL_DATA".to_string();
            let thr0 = thresholds
                .get(&series.metric_name)
                .copied()
                .unwrap_or(MAX_GAP_THRESHOLD_S);
            let thr = regaps(series, thr0);
            thresholds.insert(series.metric_name.clone(), thr);
            sampled = true;
        }
    }
    let mut total: usize = document.series.iter().map(|s| s.samples.len()).sum();
    if total > bh_vendor::VENDOR_MAX_TOTAL_SAMPLES {
        let scale = bh_vendor::VENDOR_MAX_TOTAL_SAMPLES as f64 / total as f64;
        for series in &mut document.series {
            let target = ((series.samples.len() as f64 * scale).floor() as usize).max(2);
            if target < series.samples.len() {
                series.samples = downsample_time_buckets(&series.samples, target);
                series.reason_code = "PARTIAL_DATA".to_string();
                let thr0 = thresholds
                .get(&series.metric_name)
                .copied()
                .unwrap_or(MAX_GAP_THRESHOLD_S);
            let thr = regaps(series, thr0);
            thresholds.insert(series.metric_name.clone(), thr);
                sampled = true;
            }
        }
        total = document.series.iter().map(|s| s.samples.len()).sum();
        if total > bh_vendor::VENDOR_MAX_TOTAL_SAMPLES && !document.series.is_empty() {
            let per = (bh_vendor::VENDOR_MAX_TOTAL_SAMPLES / document.series.len()).max(2);
            for series in &mut document.series {
                if series.samples.len() > per {
                    series.samples = downsample_time_buckets(&series.samples, per);
                    series.reason_code = "PARTIAL_DATA".to_string();
                    let thr0 = thresholds
                .get(&series.metric_name)
                .copied()
                .unwrap_or(MAX_GAP_THRESHOLD_S);
            let thr = regaps(series, thr0);
            thresholds.insert(series.metric_name.clone(), thr);
                    sampled = true;
                }
            }
        }
    }
    if encoded(&document)?.len() as u64 <= bh_vendor::VENDOR_MAX_FILE_BYTES {
        return Ok((document, sampled));
    }
    let original = document.clone();
    let mut scale = 0.5f64;
    for _ in 0..24 {
        document = original.clone();
        let mut reduced = false;
        for series in &mut document.series {
            let target = ((series.samples.len() as f64 * scale).floor() as usize).max(2);
            if target < series.samples.len() {
                series.samples = downsample_time_buckets(&series.samples, target);
                series.reason_code = "PARTIAL_DATA".to_string();
                let thr0 = thresholds
                .get(&series.metric_name)
                .copied()
                .unwrap_or(MAX_GAP_THRESHOLD_S);
            let thr = regaps(series, thr0);
            thresholds.insert(series.metric_name.clone(), thr);
                reduced = true;
            }
        }
        if (reduced || sampled)
            && encoded(&document)?.len() as u64 <= bh_vendor::VENDOR_MAX_FILE_BYTES
        {
            return Ok((document, true));
        }
        scale *= 0.5;
    }
    // 兜底：全部 series 只保留首末采样（SOH / 循环次数等汇总统计的首末值仍在），
    // 缺口按降采样后的样本重算；绝不因「降采样后仍超」而丢弃整份 sidecar。
    let mut last_resort = original;
    for series in &mut last_resort.series {
        if series.samples.len() > 2 {
            series.samples = vec![series.samples[0], series.samples[series.samples.len() - 1]];
            series.reason_code = "PARTIAL_DATA".to_string();
        }
        let thr0 = thresholds
            .get(&series.metric_name)
            .copied()
            .unwrap_or(MAX_GAP_THRESHOLD_S);
        let thr = regaps(series, thr0);
        thresholds.insert(series.metric_name.clone(), thr);
    }
    if encoded(&last_resort)?.len() as u64 <= bh_vendor::VENDOR_MAX_FILE_BYTES {
        last_resort
            .validate()
            .map_err(|e| ConvertError::self_check(format!("降采样契约自检失败: {e}")))?;
        return Ok((last_resort, true));
    }
    Err(ConvertError::self_check(format!(
        "sidecar 元数据超过 {} 字节，无法通过时间桶降采样满足预算",
        bh_vendor::VENDOR_MAX_FILE_BYTES
    )))
}

/// 时间桶降采样：首末值保留；目标配额按「非空时间桶」分配（事件触发式数据
/// 集中在少数时段，均匀时间桶会把大部分配额浪费在空桶上、导致保留率远低于
/// 目标），桶内按秩等距抽取。均匀采样数据下与逐桶取中点等价。
fn downsample_time_buckets(
    samples: &[bh_vendor::VendorSample],
    target: usize,
) -> Vec<bh_vendor::VendorSample> {
    if target >= samples.len() {
        return samples.to_vec();
    }
    if target <= 2 {
        return vec![samples[0], samples[samples.len() - 1]];
    }
    let first = samples[0];
    let last = samples[samples.len() - 1];
    let span = (last.t - first.t).max(1);
    let buckets = target - 1;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for bucket in 1..buckets {
        let from = first.t + span * (bucket as i64) / buckets as i64;
        let to = first.t + span * (bucket as i64 + 1) / buckets as i64;
        let start = samples.partition_point(|sample| sample.t < from);
        let end = samples.partition_point(|sample| sample.t < to);
        if start < end {
            ranges.push((start, end));
        }
    }
    let mut out = Vec::with_capacity(target);
    out.push(first);
    if !ranges.is_empty() {
        let quota_total = target - 2;
        let base = quota_total / ranges.len();
        let rem = quota_total % ranges.len();
        let occ: Vec<usize> = ranges.iter().map(|&(s, e)| e - s).collect();
        let mut quota: Vec<usize> = occ
            .iter()
            .enumerate()
            .map(|(i, &o)| (base + usize::from(i < rem)).min(o))
            .collect();
        // 小桶容量截断后的余量再分配给仍有容量的桶（按剩余容量降序，确定性）。
        let mut leftover = quota_total - quota.iter().sum::<usize>();
        let mut spare: Vec<usize> = (0..ranges.len()).filter(|&i| occ[i] > quota[i]).collect();
        spare.sort_by_key(|&i| std::cmp::Reverse(occ[i] - quota[i]));
        for i in spare {
            if leftover == 0 {
                break;
            }
            let add = (occ[i] - quota[i]).min(leftover);
            quota[i] += add;
            leftover -= add;
        }
        for (i, &(start, end)) in ranges.iter().enumerate() {
            let quota = quota[i];
            let n = end - start;
            for k in 0..quota {
                let idx = if quota == 1 {
                    start + (n - 1) / 2
                } else {
                    start + k * n / quota
                };
                out.push(samples[idx]);
            }
        }
    }
    out.push(last);
    out.dedup_by_key(|sample| sample.t);
    out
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
    fn oversized_sidecar_is_time_bucket_sampled_and_marked() {
        let mut bundle = IrBundle::new("xiaomi.mca");
        for index in 0..4 {
            let mut series = series(&format!("current.{index}"), 1, 60, &[]);
            for i in 0..90_000i64 {
                series.push(base() + i * 1_000_000, i % 101 - 50);
            }
            bundle.series.push(series);
        }
        let assembled = assemble(&bundle, &prov()).unwrap();
        assert!(assembled.sampled);
        let mut bytes = serde_json::to_vec(&assembled.document).unwrap();
        bytes.push(b'\n');
        assert!(bytes.len() as u64 <= bh_vendor::VENDOR_MAX_FILE_BYTES);
        for series in &assembled.document.series {
            assert_eq!(series.reason_code, "PARTIAL_DATA");
            assert!(series.samples.len() < 90_000);
            assert_eq!(series.samples.first().unwrap().t, base());
            assert_eq!(series.samples.last().unwrap().t, base() + 89_999_000_000);
        }
    }

    #[test]
    fn per_series_sample_cap_is_downsampled_not_rejected() {
        // N-2：单 series 超过契约采样数上限时降采样并标记，而不是契约自检拒写。
        let mut bundle = IrBundle::new("xiaomi.mca");
        let mut s = series("m.x", 1, 60, &[]);
        for i in 0..120_000i64 {
            s.push(base() + i * 1_000_000, i % 101 - 50);
        }
        bundle.series.push(s);
        let assembled = assemble(&bundle, &prov()).unwrap();
        assert!(assembled.sampled);
        let built = &assembled.document.series[0];
        assert!(built.samples.len() <= bh_vendor::VENDOR_MAX_SAMPLES_PER_SERIES);
        assert_eq!(built.reason_code, "PARTIAL_DATA");
        assert_eq!(built.samples.first().unwrap().t, base());
        assert_eq!(built.samples.last().unwrap().t, base() + 119_999_000_000);
    }

    #[test]
    fn bursty_series_downsample_retains_target_quota() {
        // 事件触发式数据：10 个密集 burst 散布在 30 天里。降采样到 5000 时
        // 配额按非空桶分配，保留率应接近目标（旧均匀时间桶会丢到 <10%）。
        let mut samples: Vec<bh_vendor::VendorSample> = Vec::new();
        let mut t = base();
        for _ in 0..10 {
            for i in 0..2000 {
                samples.push(bh_vendor::VendorSample { t, value: i });
                t += 1_000_000;
            }
            t += 3 * 86_400 * 1_000_000;
        }
        let out = downsample_time_buckets(&samples, 5000);
        assert!(out.len() >= 4900, "保留 {} / 5000", out.len());
        assert_eq!(out.first().unwrap().t, samples.first().unwrap().t);
        assert_eq!(out.last().unwrap().t, samples.last().unwrap().t);
        assert!(out.windows(2).all(|w| w[0].t <= w[1].t));
    }

    #[test]
    fn downsampled_gaps_describe_emitted_samples_not_originals() {
        // 4×90k 采样（超 8 MiB 字节预算）＋每 1000 个采样一次 10 天跳变：
        // 降采样后缺口必须按实际发射的采样重算（端点 ∈ 发射采样时刻）。
        let mut bundle = IrBundle::new("xiaomi.mca");
        for index in 0..4 {
            let mut s = series(&format!("current.{index}"), 1, 60, &[]);
            let mut t = base();
            for i in 0..90_000i64 {
                s.push(t, i % 101 - 50);
                t += if i % 1000 == 999 {
                    10 * 86_400 * 1_000_000
                } else {
                    1_000_000
                };
            }
            bundle.series.push(s);
        }
        let assembled = assemble(&bundle, &prov()).unwrap();
        assert!(assembled.sampled);
        for s in &assembled.document.series {
            assert_eq!(s.reason_code, "PARTIAL_DATA");
            assert!(!s.gaps.is_empty(), "跳变缺口应保留");
            let ts: std::collections::BTreeSet<i64> = s.samples.iter().map(|p| p.t).collect();
            for g in &s.gaps {
                assert!(ts.contains(&g.from), "gap.from 必须是发射采样时刻");
                assert!(ts.contains(&g.to), "gap.to 必须是发射采样时刻");
            }
        }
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
