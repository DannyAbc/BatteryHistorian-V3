//! M1-8 查询执行入口：direct / indexed 共用窗口、桶、聚合与序列化。

use std::path::Path;

use bh_store::{CaseReader, StoreError};

use crate::aggregate::{bucket_value, merge_values, union_gaps};
use crate::index::candidates;
use crate::model::{
    Bucket, QueryError, QueryStrategy, SeriesFrame, TileCache, TimelineFrame, TimelineQuery,
    BUCKET_ORIGIN_US, FRAME_SCHEMA_VERSION, MAX_RECORDS,
};
use crate::tile::{is_tile_eligible, load_cache, remove_cache, save_cache, tile_key};

fn narrow(v: i128, what: &str) -> Result<i64, QueryError> {
    i64::try_from(v).map_err(|_| QueryError::InputCorrupt(format!("{what} exceeds i64 range")))
}

/// 执行查询，返回 timeline-frame/v1 的 canonical JSON（UTF-8 + 末尾 LF）。
/// 成功时两条路径对同一请求的 stdout 逐字节相同。
pub fn run_query(
    case_dir: &Path,
    request_json: &str,
    strategy: QueryStrategy,
    rebuild_tiles: bool,
) -> Result<String, QueryError> {
    if rebuild_tiles && strategy != QueryStrategy::Indexed {
        return Err(QueryError::Usage(
            "--rebuild-tiles is only valid with --strategy indexed".to_string(),
        ));
    }

    let query: TimelineQuery = serde_json::from_str(request_json).map_err(|e| {
        QueryError::InputCorrupt(format!("timeline query JSON parse/validation: {e}"))
    })?;
    query.validate()?;

    let reader = CaseReader::open(case_dir).map_err(|e| match e {
        StoreError::Io(msg) => QueryError::InputIo(format!("cannot open case: {msg}")),
        other => QueryError::InputCorrupt(format!("cannot open case: {other}")),
    })?;
    if reader.records().len() > MAX_RECORDS {
        return Err(QueryError::ResourceLimit(format!(
            "record count {} exceeds {MAX_RECORDS}",
            reader.records().len()
        )));
    }
    // P31／M4（ADR-D6）：vendor 旁路（旧 case 无此文件 → None，records 路径零漂移）。
    let vendor = reader.vendor_extension();

    let bucket_us = query.bucket_us()?;
    let (first, last_exclusive) = query.bucket_indices(bucket_us)?;

    // direct 不读取、不创建、不修改 tile cache。
    let mut cache: Option<TileCache> = None;
    if strategy == QueryStrategy::Indexed {
        remove_cache(case_dir, rebuild_tiles)?;
        cache = Some(load_cache(case_dir, reader.records_sha256()));
    }

    let mut requests: Vec<_> = query.series.iter().collect();
    requests.sort_by(|a, b| a.series_id.cmp(&b.series_id));

    let mut frame_series = Vec::new();
    let mut all_gaps: Vec<Vec<crate::model::Gap>> = Vec::new();

    for req in requests {
        // P31／M4（ADR-D6）：vendor 旁路路由（source_id 精确匹配）。vendor 永不
        // tile-eligible（tile 身份＝records_sha256），direct/indexed 均直算 →
        // 两路径逐字节等价保持；sample 族 gaps 恒 []，不参与 frame.gaps 并集。
        if let Some(v) = crate::vendor::vendor_for_request(vendor, req) {
            let (buckets, total) = crate::vendor::vendor_series_buckets(
                v,
                &query,
                req,
                first,
                last_exclusive,
                bucket_us,
            )?;
            let gaps = total.gaps().to_vec();
            frame_series.push(SeriesFrame {
                series_id: req.series_id.clone(),
                buckets,
                total,
                gaps,
            });
            continue;
        }
        let selected = candidates(&reader, &query, req, strategy)?;
        let mut buckets: Vec<Bucket> = Vec::new();
        let mut total: Option<crate::model::AggregationValue> = None;

        for index in first..last_exclusive {
            let raw_start = narrow(index as i128 * bucket_us as i128, "bucket start_us")?;
            let raw_end = narrow(raw_start as i128 + bucket_us as i128, "bucket end_us")?;
            let start = raw_start.max(query.from_us);
            let end = raw_end.min(query.to_us);
            if start >= end {
                continue;
            }
            let eligible = strategy == QueryStrategy::Indexed
                && is_tile_eligible(bucket_us, raw_start, start, end);
            let key = tile_key(query.axis, req, bucket_us, index);

            let value = match (eligible, cache.as_ref()) {
                (true, Some(c)) if c.tiles.contains_key(&key) => c.tiles[&key].clone(),
                _ => {
                    let v = bucket_value(req, &selected, start, end)?;
                    if eligible {
                        if let Some(c) = cache.as_mut() {
                            c.tiles.insert(key, v.clone());
                        }
                    }
                    v
                }
            };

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

        let total = total.unwrap_or_else(|| {
            crate::aggregate::empty_value(req.aggregation, query.from_us, query.to_us)
        });
        let gaps = total.gaps().to_vec();
        if req.aggregation.is_interval_family() {
            all_gaps.push(gaps.clone());
        }
        frame_series.push(SeriesFrame {
            series_id: req.series_id.clone(),
            buckets,
            total,
            gaps,
        });
    }

    let gap_refs: Vec<&[crate::model::Gap]> = all_gaps.iter().map(Vec::as_slice).collect();
    let frame_gaps = union_gaps(&gap_refs);
    let frame = TimelineFrame {
        schema_version: FRAME_SCHEMA_VERSION.to_string(),
        axis: query.axis,
        from_us: query.from_us,
        to_us: query.to_us,
        bucket_us,
        bucket_origin_us: BUCKET_ORIGIN_US,
        truncated: false,
        gaps: frame_gaps,
        series: frame_series,
    };

    // 缓存可选：写出失败静默退化为同语义直算，不让只读 case 查询失败。
    if let Some(c) = cache.as_ref() {
        let _ = save_cache(case_dir, c);
    }

    let json = serde_json::to_string(&frame)
        .map_err(|e| QueryError::Internal(format!("frame serialize: {e}")))?;
    Ok(format!("{json}\n"))
}
