//! 七类聚合、桶内累积与 window total 合并（PLAN-P22 / 设计 §9.2）。
//!
//! 两条路径共用本文件：direct 与 indexed 只在「候选记录获取／已物化桶来源」上不同。
//! 所有整数用 checked i128 累加，浮点只接受有限 f64；整数/浮点混合统一转 f64。
//! 分子/分母保留到最终序列化才求 average；gap 合并相邻区间；battery 跨桶跳变
//! 在 merge 时由相邻桶边界值单独补记。

use std::collections::{BTreeMap, BTreeSet};

use bh_domain::ids::Id32;
use bh_record::{RecordValue, StandardRecord};

use crate::model::{
    AggNumber, AggregationKind, AggregationValue, Gap, QueryError, SeriesRequest,
    DEFAULT_END_TIME_KEY,
};

/// 精确数值累加器（内部计算用；最终收窄为 AggNumber）。
#[derive(Debug, Clone, Copy, PartialEq)]
enum NumAcc {
    Int(i128),
    Float(f64),
}

impl NumAcc {
    fn zero() -> Self {
        NumAcc::Int(0)
    }

    fn from_number(n: AggNumber) -> Self {
        match n {
            AggNumber::Int(i) => NumAcc::Int(i as i128),
            AggNumber::Float(f) => NumAcc::Float(f),
        }
    }

    fn add_i128(self, v: i128) -> Result<Self, QueryError> {
        match self {
            NumAcc::Int(a) => Ok(NumAcc::Int(
                a.checked_add(v)
                    .ok_or_else(|| overflow("integer accumulator"))?,
            )),
            NumAcc::Float(a) => float_sum(a, v as f64),
        }
    }

    fn add_number(self, n: AggNumber) -> Result<Self, QueryError> {
        match (self, n) {
            (NumAcc::Int(_), AggNumber::Int(b)) => self.add_i128(b as i128),
            (NumAcc::Int(a), AggNumber::Float(b)) => float_sum(a as f64, b),
            (NumAcc::Float(a), AggNumber::Int(b)) => float_sum(a, b as f64),
            (NumAcc::Float(a), AggNumber::Float(b)) => float_sum(a, b),
        }
    }

    /// value × duration（区间积分分子）。
    fn add_scaled(self, n: AggNumber, duration: i128) -> Result<Self, QueryError> {
        match n {
            AggNumber::Int(v) => {
                let product = (v as i128)
                    .checked_mul(duration)
                    .ok_or_else(|| overflow("interval numerator"))?;
                self.add_i128(product)
            }
            AggNumber::Float(v) => {
                let product = v * duration as f64;
                match self {
                    NumAcc::Int(a) => float_sum(a as f64, product),
                    NumAcc::Float(a) => float_sum(a, product),
                }
            }
        }
    }

    fn finalize(self) -> Result<AggNumber, QueryError> {
        match self {
            NumAcc::Int(i) => i64::try_from(i)
                .map(AggNumber::Int)
                .map_err(|_| overflow("integer result exceeds i64")),
            NumAcc::Float(f) if f.is_finite() => Ok(AggNumber::Float(f)),
            NumAcc::Float(_) => Err(QueryError::InputCorrupt(
                "non-finite float accumulator".to_string(),
            )),
        }
    }

    fn as_f64(self) -> f64 {
        match self {
            NumAcc::Int(i) => i as f64,
            NumAcc::Float(f) => f,
        }
    }
}

fn overflow(what: &str) -> QueryError {
    QueryError::InputCorrupt(format!("{what} overflow / non-finite result"))
}

fn float_sum(a: f64, b: f64) -> Result<NumAcc, QueryError> {
    let sum = a + b;
    if !sum.is_finite() {
        return Err(overflow("float accumulator"));
    }
    Ok(NumAcc::Float(sum))
}

fn narrow(v: i128, what: &str) -> Result<i64, QueryError> {
    i64::try_from(v).map_err(|_| overflow(what))
}

fn checked_add_i64(a: i64, b: i64, what: &str) -> Result<i64, QueryError> {
    narrow(a as i128 + b as i128, what)
}

fn average(numerator: NumAcc, denominator: i64) -> Result<Option<f64>, QueryError> {
    if denominator == 0 {
        return Ok(None);
    }
    let avg = numerator.as_f64() / denominator as f64;
    if !avg.is_finite() {
        return Err(overflow("average"));
    }
    Ok(Some(avg))
}

fn min_num(a: Option<AggNumber>, b: Option<AggNumber>) -> Option<AggNumber> {
    match (a, b) {
        (Some(x), Some(y)) => {
            if x.as_f64() <= y.as_f64() {
                Some(x)
            } else {
                Some(y)
            }
        }
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

fn max_num(a: Option<AggNumber>, b: Option<AggNumber>) -> Option<AggNumber> {
    match (a, b) {
        (Some(x), Some(y)) => {
            if x.as_f64() >= y.as_f64() {
                Some(x)
            } else {
                Some(y)
            }
        }
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

/// 值分类：缺失保持缺失（含字面 "missing"），类型错误返回 INPUT_CORRUPT。
enum Classified {
    Missing,
    Number(AggNumber),
    Text(String),
}

fn classify(v: Option<&RecordValue>, kind: AggregationKind) -> Result<Classified, QueryError> {
    let Some(v) = v else {
        return Ok(Classified::Missing);
    };
    match v {
        RecordValue::Missing | RecordValue::Unknown | RecordValue::Unavailable => {
            Ok(Classified::Missing)
        }
        RecordValue::Str(s) if matches!(s.as_str(), "missing" | "unknown" | "unavailable") => {
            Ok(Classified::Missing)
        }
        RecordValue::Int(i) if kind.is_numeric_family() => {
            Ok(Classified::Number(AggNumber::Int(*i)))
        }
        RecordValue::Float(f) if kind.is_numeric_family() => {
            if !f.is_finite() {
                return Err(QueryError::InputCorrupt(
                    "non-finite float record value".to_string(),
                ));
            }
            Ok(Classified::Number(AggNumber::Float(*f)))
        }
        RecordValue::Str(s)
            if matches!(kind, AggregationKind::State | AggregationKind::Categorical) =>
        {
            Ok(Classified::Text(s.clone()))
        }
        RecordValue::Bool(b) if kind == AggregationKind::State => {
            Ok(Classified::Text(b.to_string()))
        }
        _ => Err(QueryError::InputCorrupt(format!(
            "record value type mismatch for aggregation {}",
            kind.as_tag()
        ))),
    }
}

/// 区间结束时间：interval 族用请求的 end_value_key，其余区间族用固定 "end_us"。
/// 返回起点（rec.time.value_us）与终点；零宽或负宽区间不产生有效覆盖。
fn interval_bounds(rec: &StandardRecord, req: &SeriesRequest) -> Result<(i64, i64), QueryError> {
    let start = rec
        .time
        .ok_or_else(|| QueryError::InputCorrupt("interval record has no time point".to_string()))?
        .value_us;
    let key = req.end_value_key.as_deref().unwrap_or(DEFAULT_END_TIME_KEY);
    let end = match rec.values.get(key) {
        Some(RecordValue::Int(v)) => *v,
        _ => {
            return Err(QueryError::InputCorrupt(format!(
                "interval record missing Int end-time key {key:?}"
            )))
        }
    };
    Ok((start, end))
}

/// 供索引裁剪读取区间结束时间（与聚合共用同一口径）。
pub fn interval_end_us(rec: &StandardRecord, req: &SeriesRequest) -> Result<i64, QueryError> {
    let (_, end) = interval_bounds(rec, req)?;
    Ok(end)
}

/// 合并有序/无序覆盖区间为不相交、相邻合并的列表。
fn normalize_spans(mut spans: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    spans.retain(|(l, r)| l < r);
    spans.sort();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (l, r) in spans {
        if let Some(last) = out.last_mut() {
            if l <= last.1 {
                last.1 = last.1.max(r);
                continue;
            }
        }
        out.push((l, r));
    }
    out
}

fn uncovered(start: i64, end: i64, spans: Vec<(i64, i64)>) -> Vec<Gap> {
    let mut cursor = start;
    let mut gaps = Vec::new();
    for (l, r) in normalize_spans(spans) {
        let l = l.max(start);
        let r = r.min(end);
        if l > cursor {
            gaps.push(Gap {
                start_us: cursor,
                end_us: l,
            });
        }
        cursor = cursor.max(r);
    }
    if cursor < end {
        gaps.push(Gap {
            start_us: cursor,
            end_us: end,
        });
    }
    gaps
}

/// 合并两端 gap 列表（相邻区间合并，跨桶边界不重复记缺失）。
pub fn merge_gaps(left: &[Gap], right: &[Gap]) -> Vec<Gap> {
    let spans: Vec<(i64, i64)> = left
        .iter()
        .chain(right.iter())
        .map(|g| (g.start_us, g.end_us))
        .collect();
    let merged = normalize_spans(spans);
    merged
        .into_iter()
        .map(|(start_us, end_us)| Gap { start_us, end_us })
        .collect()
}

/// frame.gaps：所有区间族 series gaps 的有序并集。
pub fn union_gaps(all: &[&[Gap]]) -> Vec<Gap> {
    let spans: Vec<(i64, i64)> = all
        .iter()
        .flat_map(|gs| gs.iter().map(|g| (g.start_us, g.end_us)))
        .collect();
    normalize_spans(spans)
        .into_iter()
        .map(|(start_us, end_us)| Gap { start_us, end_us })
        .collect()
}

fn dominant(durations: &BTreeMap<String, i64>) -> Option<String> {
    let mut best: Option<(&str, i64)> = None;
    // BTreeMap 字典序：等长时保留先出现者（字典序最小）。
    for (k, v) in durations {
        match best {
            None => best = Some((k.as_str(), *v)),
            Some((_, bv)) if *v > bv => best = Some((k.as_str(), *v)),
            _ => {}
        }
    }
    best.map(|(k, _)| k.to_string())
}

fn merge_durations(
    left: &BTreeMap<String, i64>,
    right: &BTreeMap<String, i64>,
) -> Result<BTreeMap<String, i64>, QueryError> {
    let mut out = left.clone();
    for (k, v) in right {
        let next = match out.get(k) {
            Some(prev) => checked_add_i64(*prev, *v, "duration_us")?,
            None => *v,
        };
        out.insert(k.clone(), next);
    }
    Ok(out)
}

/// 空桶值：空桶仍输出，保持空/缺失语义（区间族 gap 覆盖整个桶）。
pub fn empty_value(kind: AggregationKind, start: i64, end: i64) -> AggregationValue {
    let whole = vec![Gap {
        start_us: start,
        end_us: end,
    }];
    match kind {
        AggregationKind::State => AggregationValue::State {
            durations_us: BTreeMap::new(),
            count: 0,
            first_state: None,
            last_state: None,
            gaps: whole,
        },
        AggregationKind::Event => AggregationValue::Event {
            count: 0,
            first_us: None,
            last_us: None,
        },
        AggregationKind::Sample => AggregationValue::Sample {
            count: 0,
            sum: AggNumber::Int(0),
            average: None,
            min: None,
            max: None,
            first_us: None,
            last_us: None,
        },
        AggregationKind::Interval => AggregationValue::Interval {
            count: 0,
            numerator: AggNumber::Int(0),
            denominator_us: 0,
            average: None,
            min: None,
            max: None,
            covered_us: 0,
            gaps: whole,
        },
        AggregationKind::Energy => AggregationValue::Energy {
            count: 0,
            numerator: AggNumber::Int(0),
            energy_us_units: AggNumber::Int(0),
            denominator_us: 0,
            average: None,
            min: None,
            max: None,
            covered_us: 0,
            gaps: whole,
        },
        AggregationKind::Battery => AggregationValue::Battery {
            count: 0,
            first: None,
            last: None,
            min: None,
            max: None,
            first_us: None,
            last_us: None,
            jumps: 0,
            jump_us: Vec::new(),
        },
        AggregationKind::Categorical => AggregationValue::Categorical {
            durations_us: BTreeMap::new(),
            count: 0,
            dominant: None,
            gaps: whole,
        },
    }
}

/// 单个桶的聚合（记录已按 CanonicalOrderKey 全序排列、且已做过窗口相交预筛）。
#[allow(clippy::too_many_lines)]
pub fn bucket_value(
    req: &SeriesRequest,
    records: &[&StandardRecord],
    start: i64,
    end: i64,
) -> Result<AggregationValue, QueryError> {
    let kind = req.aggregation;
    let is_interval = kind.is_interval_family();

    let mut points: Vec<(i64, Classified)> = Vec::new();
    let mut valid_spans: Vec<(i64, i64, Classified)> = Vec::new();
    let mut event_ids: BTreeSet<Id32> = BTreeSet::new();
    let mut event_times: Vec<i64> = Vec::new();

    for rec in records {
        if is_interval {
            let (rec_start, rec_end) = interval_bounds(rec, req)?;
            let left = start.max(rec_start);
            let right = end.min(rec_end);
            if left >= right {
                continue; // 不相交或零宽端点，不得伪造成零时长事件
            }
            let value = classify(rec.values.get(&req.value_key), kind)?;
            valid_spans.push((left, right, value));
        } else {
            let t = rec
                .time
                .ok_or_else(|| {
                    QueryError::InputCorrupt("point record has no time point".to_string())
                })?
                .value_us;
            if !(start <= t && t < end) {
                continue; // 记录点仅在 [start,end) 入选，只落一个半开桶
            }
            if kind == AggregationKind::Event {
                event_ids.insert(rec.id);
                event_times.push(t);
            } else {
                let value = classify(rec.values.get(&req.value_key), kind)?;
                points.push((t, value));
            }
        }
    }

    if kind == AggregationKind::Event {
        return Ok(AggregationValue::Event {
            count: event_ids.len() as u64,
            first_us: event_times.iter().copied().min(),
            last_us: event_times.iter().copied().max(),
        });
    }

    // 缺失值：点采样跳过；区间不产生覆盖并输出 gap，禁止填 0/插值。
    let valid_points: Vec<(i64, &Classified)> = points
        .iter()
        .filter_map(|(t, v)| match v {
            Classified::Missing => None,
            other => Some((*t, other)),
        })
        .collect();
    let covered_spans: Vec<(i64, i64)> = valid_spans
        .iter()
        .filter_map(|(l, r, v)| match v {
            Classified::Missing => None,
            _ => Some((*l, *r)),
        })
        .collect();
    let gaps = if is_interval {
        uncovered(start, end, covered_spans.clone())
    } else {
        Vec::new()
    };
    let covered_us = narrow(
        (end as i128 - start as i128)
            - gaps
                .iter()
                .map(|g| g.end_us as i128 - g.start_us as i128)
                .sum::<i128>(),
        "covered_us",
    )?;

    match kind {
        AggregationKind::Sample => {
            let points: Vec<(i64, AggNumber)> = valid_points
                .iter()
                .map(|(t, v)| number_of(v).map(|n| (*t, n)))
                .collect::<Result<_, _>>()?;
            sample_value(&points)
        }
        AggregationKind::Battery => {
            let mut first: Option<AggNumber> = None;
            let mut last: Option<AggNumber> = None;
            let mut min: Option<AggNumber> = None;
            let mut max: Option<AggNumber> = None;
            let mut first_us = None;
            let mut last_us = None;
            let mut jumps = 0u64;
            let mut jump_us = Vec::new();
            let mut count = 0u64;
            for (t, v) in &valid_points {
                let n = number_of(v)?;
                if let Some(prev) = last {
                    if prev.as_f64() != n.as_f64() {
                        jumps += 1;
                        jump_us.push(*t);
                    }
                }
                if first.is_none() {
                    first = Some(n);
                    first_us = Some(*t);
                }
                last = Some(n);
                last_us = Some(*t);
                min = min_num(min, Some(n));
                max = max_num(max, Some(n));
                count += 1;
            }
            Ok(AggregationValue::Battery {
                count,
                first,
                last,
                min,
                max,
                first_us,
                last_us,
                jumps,
                jump_us,
            })
        }
        AggregationKind::State | AggregationKind::Categorical => {
            let mut durations: BTreeMap<String, i64> = BTreeMap::new();
            let mut first_state: Option<String> = None;
            let mut last_state: Option<String> = None;
            let mut count = 0u64;
            for (l, r, v) in &valid_spans {
                let text = match v {
                    Classified::Text(s) => s.clone(),
                    Classified::Missing => continue,
                    Classified::Number(_) => {
                        return Err(QueryError::InputCorrupt(
                            "state/categorical interval needs a string or bool value".to_string(),
                        ))
                    }
                };
                let duration = narrow(*r as i128 - *l as i128, "state duration_us")?;
                let entry = durations.entry(text.clone()).or_insert(0);
                *entry = checked_add_i64(*entry, duration, "state duration_us")?;
                if first_state.is_none() {
                    first_state = Some(text.clone());
                }
                last_state = Some(text);
                count += 1;
            }
            if kind == AggregationKind::State {
                Ok(AggregationValue::State {
                    durations_us: durations,
                    count,
                    first_state,
                    last_state,
                    gaps,
                })
            } else {
                let dom = dominant(&durations);
                Ok(AggregationValue::Categorical {
                    durations_us: durations,
                    count,
                    dominant: dom,
                    gaps,
                })
            }
        }
        AggregationKind::Interval | AggregationKind::Energy => {
            let mut numerator = NumAcc::zero();
            let mut denominator: i128 = 0;
            let mut min: Option<AggNumber> = None;
            let mut max: Option<AggNumber> = None;
            let mut count = 0u64;
            for (l, r, v) in &valid_spans {
                let n = match v {
                    Classified::Number(n) => *n,
                    Classified::Missing => continue,
                    Classified::Text(_) => {
                        return Err(QueryError::InputCorrupt(
                            "interval/energy needs a numeric value".to_string(),
                        ))
                    }
                };
                let duration = *r as i128 - *l as i128;
                numerator = numerator.add_scaled(n, duration)?;
                denominator = denominator
                    .checked_add(duration)
                    .ok_or_else(|| overflow("denominator_us"))?;
                min = min_num(min, Some(n));
                max = max_num(max, Some(n));
                count += 1;
            }
            let denominator_us = narrow(denominator, "denominator_us")?;
            let num = numerator.finalize()?;
            let avg = average(numerator, denominator_us)?;
            if kind == AggregationKind::Interval {
                Ok(AggregationValue::Interval {
                    count,
                    numerator: num,
                    denominator_us,
                    average: avg,
                    min,
                    max,
                    covered_us,
                    gaps,
                })
            } else {
                Ok(AggregationValue::Energy {
                    count,
                    numerator: num,
                    energy_us_units: num,
                    denominator_us,
                    average: avg,
                    min,
                    max,
                    covered_us,
                    gaps,
                })
            }
        }
        _ => unreachable!("event handled above"),
    }
}

/// Sample 族共享聚合（P31／M4：records 路径与 vendor 旁路路径共用同一实现，
/// 语义等价由构造保证）。points 按时间升序（first_us/last_us 取首/末）；
/// checked i128 累加、i64 收窄溢出→INPUT_CORRUPT；average 仅在 finalize 派生
/// （count=0 → None，空桶保持空/缺失语义，不填 0 冒充观测）。
pub(crate) fn sample_value(points: &[(i64, AggNumber)]) -> Result<AggregationValue, QueryError> {
    let mut sum = NumAcc::zero();
    let mut min: Option<AggNumber> = None;
    let mut max: Option<AggNumber> = None;
    let mut first_us = None;
    let mut last_us = None;
    let mut count = 0u64;
    for (t, n) in points {
        sum = sum.add_number(*n)?;
        min = min_num(min, Some(*n));
        max = max_num(max, Some(*n));
        if first_us.is_none() {
            first_us = Some(*t);
        }
        last_us = Some(*t);
        count = count.checked_add(1).ok_or_else(|| overflow("count"))?;
    }
    Ok(AggregationValue::Sample {
        count,
        sum: sum.finalize()?,
        average: average(sum, count as i64)?,
        min,
        max,
        first_us,
        last_us,
    })
}

fn number_of(v: &Classified) -> Result<AggNumber, QueryError> {
    match v {
        Classified::Number(n) => Ok(*n),
        _ => Err(QueryError::InputCorrupt(
            "numeric aggregation requires numeric values".to_string(),
        )),
    }
}

/// window total：按 bucket index 升序合并桶 accumulator，两条路径共用。
/// 保留分子/分母到最后；gap 合并相邻区间；跨桶 battery 跳变单独补记。
pub fn merge_values(
    left: &AggregationValue,
    right: &AggregationValue,
) -> Result<AggregationValue, QueryError> {
    match (left, right) {
        (
            AggregationValue::State {
                durations_us: ld,
                count: lc,
                first_state: lf,
                last_state: ll,
                gaps: lg,
            },
            AggregationValue::State {
                durations_us: rd,
                count: rc,
                first_state: rf,
                last_state: rl,
                gaps: rg,
            },
        ) => Ok(AggregationValue::State {
            durations_us: merge_durations(ld, rd)?,
            count: lc + rc,
            first_state: lf.as_ref().or(rf.as_ref()).cloned(),
            last_state: rl.as_ref().or(ll.as_ref()).cloned(),
            gaps: merge_gaps(lg, rg),
        }),
        (
            AggregationValue::Categorical {
                durations_us: ld,
                count: lc,
                gaps: lg,
                ..
            },
            AggregationValue::Categorical {
                durations_us: rd,
                count: rc,
                gaps: rg,
                ..
            },
        ) => {
            let durations_us = merge_durations(ld, rd)?;
            let dom = dominant(&durations_us);
            Ok(AggregationValue::Categorical {
                durations_us,
                count: lc + rc,
                dominant: dom,
                gaps: merge_gaps(lg, rg),
            })
        }
        (
            AggregationValue::Event {
                count: lc,
                first_us: lf,
                last_us: ll,
            },
            AggregationValue::Event {
                count: rc,
                first_us: rf,
                last_us: rl,
            },
        ) => Ok(AggregationValue::Event {
            count: lc + rc,
            first_us: lf.or(*rf),
            last_us: rl.or(*ll),
        }),
        (
            AggregationValue::Sample {
                count: lc,
                sum: ls,
                min: lmin,
                max: lmax,
                first_us: lf,
                last_us: ll,
                ..
            },
            AggregationValue::Sample {
                count: rc,
                sum: rs,
                min: rmin,
                max: rmax,
                first_us: rf,
                last_us: rl,
                ..
            },
        ) => {
            let sum = NumAcc::from_number(*ls).add_number(*rs)?;
            let count = lc + rc;
            Ok(AggregationValue::Sample {
                count,
                sum: sum.finalize()?,
                average: average(sum, count as i64)?,
                min: min_num(*lmin, *rmin),
                max: max_num(*lmax, *rmax),
                first_us: lf.or(*rf),
                last_us: rl.or(*ll),
            })
        }
        (
            AggregationValue::Interval {
                count: lc,
                numerator: ln,
                denominator_us: ld,
                min: lmin,
                max: lmax,
                covered_us: lc_us,
                gaps: lg,
                ..
            },
            AggregationValue::Interval {
                count: rc,
                numerator: rn,
                denominator_us: rd,
                min: rmin,
                max: rmax,
                covered_us: rc_us,
                gaps: rg,
                ..
            },
        ) => {
            let numerator = NumAcc::from_number(*ln).add_number(*rn)?;
            let denominator_us = checked_add_i64(*ld, *rd, "denominator_us")?;
            Ok(AggregationValue::Interval {
                count: lc + rc,
                numerator: numerator.finalize()?,
                denominator_us,
                average: average(numerator, denominator_us)?,
                min: min_num(*lmin, *rmin),
                max: max_num(*lmax, *rmax),
                covered_us: checked_add_i64(*lc_us, *rc_us, "covered_us")?,
                gaps: merge_gaps(lg, rg),
            })
        }
        (
            AggregationValue::Energy {
                count: lc,
                numerator: ln,
                denominator_us: ld,
                min: lmin,
                max: lmax,
                covered_us: lc_us,
                gaps: lg,
                ..
            },
            AggregationValue::Energy {
                count: rc,
                numerator: rn,
                denominator_us: rd,
                min: rmin,
                max: rmax,
                covered_us: rc_us,
                gaps: rg,
                ..
            },
        ) => {
            let numerator = NumAcc::from_number(*ln).add_number(*rn)?;
            let num = numerator.finalize()?;
            let denominator_us = checked_add_i64(*ld, *rd, "denominator_us")?;
            Ok(AggregationValue::Energy {
                count: lc + rc,
                numerator: num,
                energy_us_units: num,
                denominator_us,
                average: average(numerator, denominator_us)?,
                min: min_num(*lmin, *rmin),
                max: max_num(*lmax, *rmax),
                covered_us: checked_add_i64(*lc_us, *rc_us, "covered_us")?,
                gaps: merge_gaps(lg, rg),
            })
        }
        (
            AggregationValue::Battery {
                count: lc,
                first: lf,
                last: ll,
                min: lmin,
                max: lmax,
                first_us: lfu,
                last_us: llu,
                jumps: lj,
                jump_us: lju,
            },
            AggregationValue::Battery {
                count: rc,
                first: rf,
                last: rl,
                min: rmin,
                max: rmax,
                first_us: rfu,
                last_us: rlu,
                jumps: rj,
                jump_us: rju,
            },
        ) => {
            let mut jumps = lj + rj;
            let mut jump_us = lju.clone();
            // 跨桶边界的相邻值跳变只在这里补记，不把各桶 jumps 简单相加了事。
            if let (Some(lv), Some(rv), Some(rt)) = (ll, rf, rfu) {
                if lv.as_f64() != rv.as_f64() {
                    jumps += 1;
                    jump_us.push(*rt);
                }
            }
            jump_us.extend(rju.iter().copied());
            Ok(AggregationValue::Battery {
                count: lc + rc,
                first: lf.or(*rf),
                last: rl.or(*ll),
                min: min_num(*lmin, *rmin),
                max: max_num(*lmax, *rmax),
                first_us: lfu.or(*rfu),
                last_us: rlu.or(*llu),
                jumps,
                jump_us,
            })
        }
        _ => Err(QueryError::Internal(
            "cannot merge different aggregation kinds".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P31：sample_value 共享 helper 行为向量（空/单点/多点/溢出/average 口径）。
    #[test]
    fn sample_value_empty_keeps_missing_semantics() {
        let v = sample_value(&[]).unwrap();
        assert_eq!(
            v,
            AggregationValue::Sample {
                count: 0,
                sum: AggNumber::Int(0),
                average: None,
                min: None,
                max: None,
                first_us: None,
                last_us: None,
            }
        );
    }

    #[test]
    fn sample_value_single_and_multi_points() {
        let v = sample_value(&[(5, AggNumber::Int(-3))]).unwrap();
        match v {
            AggregationValue::Sample {
                count,
                sum,
                average,
                min,
                max,
                first_us,
                last_us,
            } => {
                assert_eq!(count, 1);
                assert_eq!(sum, AggNumber::Int(-3));
                assert_eq!(average, Some(-3.0));
                assert_eq!(min, Some(AggNumber::Int(-3)));
                assert_eq!(max, Some(AggNumber::Int(-3)));
                assert_eq!(first_us, Some(5));
                assert_eq!(last_us, Some(5));
            }
            other => panic!("unexpected {other:?}"),
        }
        let v = sample_value(&[
            (0, AggNumber::Int(10)),
            (100, AggNumber::Int(20)),
            (200, AggNumber::Int(30)),
        ])
        .unwrap();
        match v {
            AggregationValue::Sample {
                count,
                sum,
                average,
                min,
                max,
                first_us,
                last_us,
            } => {
                assert_eq!(count, 3);
                assert_eq!(sum, AggNumber::Int(60));
                assert_eq!(average, Some(20.0));
                assert_eq!(min, Some(AggNumber::Int(10)));
                assert_eq!(max, Some(AggNumber::Int(30)));
                assert_eq!(first_us, Some(0));
                assert_eq!(last_us, Some(200));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn sample_value_i64_overflow_is_input_corrupt() {
        let err =
            sample_value(&[(0, AggNumber::Int(i64::MAX)), (1, AggNumber::Int(1))]).unwrap_err();
        assert_eq!(err.code(), "INPUT_CORRUPT");
    }

    #[test]
    fn sample_value_mixed_int_float_promotes_to_f64() {
        let v = sample_value(&[(0, AggNumber::Int(1)), (1, AggNumber::Float(2.5))]).unwrap();
        match v {
            AggregationValue::Sample { sum, average, .. } => {
                assert_eq!(sum, AggNumber::Float(3.5));
                assert_eq!(average, Some(1.75));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
