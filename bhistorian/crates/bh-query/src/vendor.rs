//! P31／M4（ADR-D6 展示后置→查询集成）：vendor 旁路 series 查询路径。
//!
//! 路由：`run_query` 中 request.source_id 与 case 旁路 `VendorIngest.source_id`
//! 精确相等时走本路径；否则 records 路径逐行不动（无旁路 case 零漂移）。
//!
//! selector 契约（PLAN-P31 A2；判定顺序固定）：
//! 1. aggregation 必须 sample——类别错误显式拒绝 INPUT_CORRUPT（exit 2）；
//! 2. metric_name 精确匹配，无匹配 → 空结果（沿用「无匹配＝空结果非错误」）；
//! 3. query.axis 必须等于 series.clock（时间域红线，不同域不得互相替代）→
//!    不符显式拒绝 INPUT_CORRUPT；
//! 4. value_key=="value"／entity_key==entity_ref／scope_key==""／segment_id==0
//!    精确匹配，任一不符 → 空结果（vendor 无 scope/segment 维度，""/0 为唯一
//!    忠实匹配值；选择器语义与 records 侧一致）。
//!
//! 聚合：与 records 路径共用桶量化（origin 0、ceil 桶宽、[start,end) 裁剪）与
//! `aggregate::sample_value`（checked i128、average 最终派生）；samples 单调不减
//! 由摄入 validate 保证，每桶二分取区间。total 经 `merge_values` 合并。
//!
//! 红线：gaps 恒 []（sample 非区间族，timeline-frame/v1 冻结语义；vendor gap
//! 声明留旁路供展示消费，不进 frame）；vendor 永不 tile-eligible（tile 身份＝
//! records_sha256，vendor 不在 records）；不升格 VendorReported、不与 Estimated
//! 求和/同轴归一（本路径只产出独立 series 的 sample 聚合）。

use bh_vendor::{VendorClock, VendorIngest};

use crate::aggregate::{empty_value, merge_values, sample_value};
use crate::model::{
    AggNumber, AggregationKind, AggregationValue, Bucket, QueryError, SeriesRequest, TimeAxis,
    TimelineQuery,
};

/// VendorClock → TimeAxis 双射（bh-domain Clock 四态词表一一对应）。
pub(crate) fn axis_of(clock: VendorClock) -> TimeAxis {
    match clock {
        VendorClock::WallClock => TimeAxis::WallClock,
        VendorClock::ElapsedRealtime => TimeAxis::ElapsedRealtime,
        VendorClock::Uptime => TimeAxis::Uptime,
        VendorClock::KernelMonotonic => TimeAxis::KernelMonotonic,
    }
}

/// VendorClock 规范 tag（错误消息/展示用；与 serde snake_case 一致）。
pub(crate) fn clock_tag(clock: VendorClock) -> &'static str {
    match clock {
        VendorClock::WallClock => "wall_clock",
        VendorClock::ElapsedRealtime => "elapsed_realtime",
        VendorClock::Uptime => "uptime",
        VendorClock::KernelMonotonic => "kernel_monotonic",
    }
}

/// 请求命中的 vendor 旁路（source_id 精确匹配；无旁路/不匹配 → None）。
pub(crate) fn vendor_for_request<'a>(
    vendor: Option<&'a VendorIngest>,
    req: &SeriesRequest,
) -> Option<&'a VendorIngest> {
    vendor.filter(|v| v.source_id == req.source_id)
}

fn narrow(v: i128, what: &str) -> Result<i64, QueryError> {
    i64::try_from(v).map_err(|_| QueryError::InputCorrupt(format!("{what} exceeds i64 range")))
}

/// vendor series 的桶序列与 window total（契约见模块文档）。
/// 返回 (buckets, total)；选择器不匹配时以空样本集桶量化——空桶仍输出
/// （count 0、average None），与 records 路径形状一致；total 为 empty_value(Sample)。
pub(crate) fn vendor_series_buckets(
    vendor: &VendorIngest,
    query: &TimelineQuery,
    req: &SeriesRequest,
    first: i64,
    last_exclusive: i64,
    bucket_us: i64,
) -> Result<(Vec<Bucket>, AggregationValue), QueryError> {
    // A2-1：类别检查先于 metric 查找（vendor 数据只有点采样，无区间/能量语义）。
    if req.aggregation != AggregationKind::Sample {
        return Err(QueryError::InputCorrupt(format!(
            "vendor series supports only sample aggregation, got {}",
            req.aggregation.as_tag()
        )));
    }
    // A2-2/3/4：metric 精确匹配→时间域红线→选择器精确匹配。
    // 不匹配时以空样本集走桶量化——与 records 路径「空桶仍输出」语义一致
    // （无匹配＝空结果非错误；桶序列形状与 records 侧逐一对应）。
    let samples: &[bh_vendor::VendorSample] = match vendor
        .document
        .series
        .iter()
        .find(|s| s.metric_name == req.metric_name)
    {
        None => &[],
        Some(series) => {
            // 时间域红线（不同时间域不得互相替代，Design §4.1）。
            if query.axis != axis_of(series.clock) {
                return Err(QueryError::InputCorrupt(format!(
                    "vendor series clock {} does not match query axis {}",
                    clock_tag(series.clock),
                    query.axis.as_tag()
                )));
            }
            // 选择器精确匹配（vendor 无 scope/segment 维度，""/0 为唯一忠实匹配值）。
            if req.value_key != "value"
                || req.entity_key != series.entity_ref
                || !req.scope_key.is_empty()
                || req.segment_id != 0
            {
                &[]
            } else {
                &series.samples
            }
        }
    };

    // A3：桶量化与 records 路径一致；samples 单调 → 每桶二分取 [start,end)。
    let mut buckets: Vec<Bucket> = Vec::new();
    let mut total: Option<AggregationValue> = None;
    for index in first..last_exclusive {
        let raw_start = narrow(index as i128 * bucket_us as i128, "bucket start_us")?;
        let raw_end = narrow(raw_start as i128 + bucket_us as i128, "bucket end_us")?;
        let start = raw_start.max(query.from_us);
        let end = raw_end.min(query.to_us);
        if start >= end {
            continue;
        }
        let lo = samples.partition_point(|p| p.t < start);
        let hi = samples.partition_point(|p| p.t < end);
        let points: Vec<(i64, AggNumber)> = samples[lo..hi]
            .iter()
            .map(|p| (p.t, AggNumber::Int(p.value)))
            .collect();
        let value = sample_value(&points)?;
        total = Some(match total {
            None => value.clone(),
            Some(acc) => merge_values(&acc, &value)?,
        });
        buckets.push(Bucket {
            index,
            start_us: start,
            end_us: end,
            value,
        });
    }
    let total =
        total.unwrap_or_else(|| empty_value(AggregationKind::Sample, query.from_us, query.to_us));
    Ok((buckets, total))
}
