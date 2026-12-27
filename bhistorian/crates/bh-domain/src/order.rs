//! 规范排序全序（设计 4.6）。
//!
//! 任何 Map、集合和证据列表都有明确排序，不能依赖 HashMap、SQL 未指定顺序或文件遍历顺序。
//!
//! 全序键：
//! ```text
//! (clock, segment_id, optional_time, entity_key, record_kind,
//!  metric_name, scope_key, source_id, record_id)
//! ```

use crate::entity::EntityKey;
use crate::ids::{RecordId, RecordKind, SourceId};
use crate::time::{Clock, SegmentId};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CanonicalOrderKey {
    pub clock: Clock,
    pub segment_id: SegmentId,
    /// 无单一观察时间的记录为 None，排在同一 (clock, segment) 的有时间记录之前。
    pub optional_time: Option<i64>,
    /// 无实体的记录使用空键 ""。
    pub entity_key: EntityKey,
    pub record_kind: RecordKind,
    pub metric_name: String,
    pub scope_key: String,
    pub source_id: SourceId,
    pub record_id: RecordId,
}

impl CanonicalOrderKey {
    /// 无实体记录的占位键。
    pub const NO_ENTITY: &'static str = "";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::Id32;

    fn key(t: Option<i64>, metric: &str) -> CanonicalOrderKey {
        CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: t,
            entity_key: EntityKey(String::new()),
            record_kind: RecordKind::Interval,
            metric_name: metric.to_string(),
            scope_key: "since_charged".to_string(),
            source_id: Id32([1; 32]),
            record_id: Id32([2; 32]),
        }
    }

    #[test]
    fn total_order_follows_field_priority() {
        let a = key(Some(100), "zzz");
        let b = key(Some(50), "aaa");
        // 时间优先于 metric_name
        assert!(b < a);
        let c = key(None, "aaa");
        // None 排在有时间之前
        assert!(c < b);
    }

    #[test]
    fn sort_is_deterministic() {
        let mut v = [key(Some(3), "m"), key(Some(1), "m"), key(Some(2), "m")];
        v.sort();
        let times: Vec<Option<i64>> = v.iter().map(|k| k.optional_time).collect();
        assert_eq!(times, vec![Some(1), Some(2), Some(3)]);
    }
}
