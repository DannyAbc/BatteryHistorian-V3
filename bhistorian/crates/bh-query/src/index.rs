//! 候选记录获取：direct 从规范记录全表过滤；indexed 使用 partition_point 分区裁剪。
//!
//! 两条路径输出同一份「按 CanonicalOrderKey 全序排列」的候选切片，桶聚合函数
//! 完全一致。区间族按 `start < to` 上界裁剪后仍保留所有 `end > from` 的
//! carry-in 区间（长区间与跨窗口重叠不得静默丢弃）。

use bh_domain::ids::Id32;
use bh_domain::time::SegmentId;
use bh_record::StandardRecord;
use bh_store::CaseReader;

use crate::aggregate::interval_end_us;
use crate::model::{QueryError, QueryStrategy, SeriesRequest, TimelineQuery};

fn selector_matches(
    rec: &StandardRecord,
    query: &TimelineQuery,
    req: &SeriesRequest,
    source: Id32,
) -> bool {
    let k = &rec.order_key;
    let segment = SegmentId(req.segment_id);
    if k.clock != query.axis.clock()
        || k.segment_id != segment
        || k.entity_key.0 != req.entity_key
        || k.record_kind != req.aggregation.record_kind()
        || k.metric_name != req.metric_name
        || k.scope_key != req.scope_key
        || k.source_id != source
    {
        return false;
    }
    // time 的 clock/segment 也必须精确匹配（设计 §4.1：不同时间域不得互相替代）。
    match rec.time {
        Some(t) => t.clock == query.axis.clock() && t.segment_id == segment,
        None => false,
    }
}

/// 返回与窗口相交、按 CanonicalOrderKey 全序排列的候选记录。
/// 无匹配记录是空结果，不是错误。
pub fn candidates<'a>(
    reader: &'a CaseReader,
    query: &TimelineQuery,
    req: &SeriesRequest,
    strategy: QueryStrategy,
) -> Result<Vec<&'a StandardRecord>, QueryError> {
    let source = Id32::from_hex(&req.source_id)
        .ok_or_else(|| QueryError::InputCorrupt(format!("invalid source_id: {}", req.source_id)))?;
    let records = reader.records();
    let interval_family = req.aggregation.is_interval_family();

    // direct：不建索引、不读 tile，始终从规范记录取全部候选。
    // indexed：按 optional_time 做上界（必要时下界）分区裁剪。
    let slice: &[StandardRecord] = match strategy {
        QueryStrategy::Direct => records,
        QueryStrategy::Indexed => {
            // CanonicalOrderKey 第三维是 optional_time；None 排在最前。
            // 谓词对全序单调：None -> true，Some(t < bound) -> true，其余 false。
            let hi = records
                .partition_point(|r| r.order_key.optional_time.is_none_or(|t| t < query.to_us));
            let lo = if interval_family {
                // 区间不得按 start >= from 裁剪：carry-in 与长区间可能 start < from。
                0
            } else {
                records[..hi].partition_point(|r| {
                    r.order_key.optional_time.is_none_or(|t| t < query.from_us)
                })
            };
            &records[lo..hi]
        }
    };

    let mut out = Vec::new();
    for rec in slice {
        if !selector_matches(rec, query, req, source) {
            continue;
        }
        let t = rec
            .time
            .ok_or_else(|| QueryError::InputCorrupt("selected record has no time".to_string()))?
            .value_us;
        if interval_family {
            let end = interval_end_us(rec, req)?;
            if t < query.to_us && end > query.from_us {
                out.push(rec);
            }
        } else if query.from_us <= t && t < query.to_us {
            out.push(rec);
        }
    }
    Ok(out)
}
