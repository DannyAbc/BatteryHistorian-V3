//! bh-query（设计 7.3 / 9，实施 §2）——M1-8 case store 完整查询。
//!
//! 只读封存 `CaseReader` 的规范记录，提供视口 timeline 查询、七类聚合、
//! direct/indexed 双路径精确等价与可删除重建的展示 tile 缓存。
//!
//! 实现红线（设计 §14 / 实施 §7 / PLAN-P22）：
//! - 缺失、unknown、unavailable 不填 0、不插值；区间不覆盖即输出 gap；
//! - 规范计数、时长、能量用 checked i128 累加，浮点只接受有限 f64；
//! - 两条路径共用 selector／桶量化／聚合／序列化，frame 不含诊断字段；
//! - tile 只是可重建展示缓存，不写回 records/manifest，不存证据 ID。

pub mod aggregate;
pub mod engine;
pub mod index;
pub mod model;
pub mod series_metadata;
pub mod tile;
mod vendor;

pub use engine::run_query;
pub use model::{
    AggNumber, AggregationKind, AggregationValue, Bucket, Gap, QueryError, QueryStrategy,
    SeriesFrame, SeriesRequest, TileCache, TimeAxis, TimelineFrame, TimelineQuery,
    BUCKET_ORIGIN_US, FRAME_SCHEMA_VERSION, MAX_BUCKETS, MAX_RECORDS, MAX_WIDTH_PX,
    QUERY_SCHEMA_VERSION, TILE_SCHEMA_VERSION, TILE_WIDTHS,
};
pub use series_metadata::{
    records_v1_schema_fingerprint, SeriesMetadata, SeriesMetadataEntry, SeriesNature,
    SERIES_METADATA_SCHEMA_VERSION,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aggregate::{empty_value, merge_gaps, merge_values};

    fn schema_path(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts")
            .join(name)
    }

    fn assert_schema_stable<T: schemars::JsonSchema>(name: &str) {
        let generated = serde_json::to_string_pretty(&schemars::schema_for!(T)).unwrap();
        let checked = std::fs::read_to_string(schema_path(name))
            .unwrap_or_else(|e| panic!("{name} 未签入: {e}"));
        assert_eq!(
            generated.trim_end(),
            checked.trim_end(),
            "{name} 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn timeline_query_schema_generation_is_stable() {
        assert_schema_stable::<TimelineQuery>("timeline-query-v1.schema.json");
    }

    #[test]
    fn timeline_frame_schema_generation_is_stable() {
        assert_schema_stable::<TimelineFrame>("timeline-frame-v1.schema.json");
    }

    #[test]
    fn timeline_tile_schema_generation_is_stable() {
        assert_schema_stable::<TileCache>("timeline-tile-v1.schema.json");
    }

    fn query(from: i64, to: i64, width: u32) -> TimelineQuery {
        TimelineQuery {
            schema_version: QUERY_SCHEMA_VERSION.to_string(),
            axis: TimeAxis::WallClock,
            from_us: from,
            to_us: to,
            target_width_px: width,
            series: Vec::new(),
        }
    }

    #[test]
    fn bucket_width_is_ceil_and_indices_use_euclidean_floor() {
        let q = query(-1_001, 2_999, 4);
        assert_eq!(q.bucket_us().unwrap(), 1_000);
        // from=-1001 -> bucket -2；to-1=2998 -> bucket 2，故 [-2,3)
        assert_eq!(q.bucket_indices(1_000).unwrap(), (-2, 3));
        assert_eq!(query(0, 4_000, 4).bucket_indices(1_000).unwrap(), (0, 4));
        assert_eq!(query(0, 1, 1).bucket_indices(1).unwrap(), (0, 1));
    }

    #[test]
    fn bucket_and_pixel_budgets_are_bounded() {
        assert!(query(0, 2, 0).validate().is_err());
        assert!(query(0, 2, MAX_WIDTH_PX + 1).validate().is_err());
        assert!(query(5, 5, 1).validate().is_err());
        let q = TimelineQuery {
            schema_version: QUERY_SCHEMA_VERSION.to_string(),
            axis: TimeAxis::WallClock,
            from_us: 0,
            to_us: 1,
            target_width_px: 1,
            series: vec![],
        };
        assert!(q.validate().is_ok());
    }

    #[test]
    fn adjacent_gaps_merge_but_disjoint_gaps_do_not() {
        let a = vec![Gap {
            start_us: 0,
            end_us: 10,
        }];
        let b = vec![Gap {
            start_us: 10,
            end_us: 20,
        }];
        assert_eq!(
            merge_gaps(&a, &b),
            vec![Gap {
                start_us: 0,
                end_us: 20
            }]
        );
        let c = vec![Gap {
            start_us: 30,
            end_us: 40,
        }];
        assert_eq!(merge_gaps(&a, &c).len(), 2);
    }

    #[test]
    fn empty_interval_bucket_reports_whole_bucket_gap() {
        let v = empty_value(AggregationKind::Interval, 100, 200);
        assert_eq!(
            v.gaps(),
            &[Gap {
                start_us: 100,
                end_us: 200
            }]
        );
        assert_eq!(merge_values(&v, &v).unwrap().gaps().len(), 1);
    }

    #[test]
    fn sample_merge_keeps_numerator_and_recomputes_average() {
        let a = AggregationValue::Sample {
            count: 2,
            sum: AggNumber::Int(10),
            average: Some(5.0),
            min: Some(AggNumber::Int(4)),
            max: Some(AggNumber::Int(6)),
            first_us: Some(0),
            last_us: Some(1),
        };
        let b = AggregationValue::Sample {
            count: 1,
            sum: AggNumber::Int(20),
            average: Some(20.0),
            min: Some(AggNumber::Int(20)),
            max: Some(AggNumber::Int(20)),
            first_us: Some(2),
            last_us: Some(2),
        };
        let merged = merge_values(&a, &b).unwrap();
        match merged {
            AggregationValue::Sample {
                count,
                sum,
                average,
                min,
                max,
                ..
            } => {
                assert_eq!(count, 3);
                assert_eq!(sum, AggNumber::Int(30));
                assert_eq!(average, Some(10.0));
                assert_eq!(min, Some(AggNumber::Int(4)));
                assert_eq!(max, Some(AggNumber::Int(20)));
            }
            other => panic!("unexpected variant: {other:?}"),
        }
    }
}
