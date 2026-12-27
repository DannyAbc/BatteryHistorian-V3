//! timeline tile 展示缓存（PLAN-P22 / 设计 §7.3）。
//!
//! tile 只存聚合 accumulator，不存证据 ID 列表或原始长文本；身份含 manifest
//! 原样 records_sha256 与 query/frame/tile schema 版本。缓存缺失、损坏、未知
//! 字段/版本或 SHA 不符一律按冷缓存回退重建，绝不参与结果。

use std::path::{Path, PathBuf};

use crate::model::{
    AggregationValue, QueryError, SeriesRequest, TileCache, TimeAxis, TILE_SCHEMA_VERSION,
    TILE_WIDTHS,
};

pub const TILE_FILE: &str = "timeline-tiles.json";

pub fn cache_path(case_dir: &Path) -> PathBuf {
    case_dir.join(TILE_FILE)
}

/// key 含 axis、完整 series selector、aggregation、bucket_us、index。
pub fn tile_key(axis: TimeAxis, req: &SeriesRequest, bucket_us: i64, index: i64) -> String {
    format!(
        "{}|{}|{}|{}",
        axis.as_tag(),
        req.selector_identity(),
        bucket_us,
        index
    )
}

/// 只有完整、origin 对齐、宽度在固定表内且不深于 1ms 的桶可用 tile。
/// 裁边桶、非对齐桶与窄桶一律从规范记录直算。
pub fn is_tile_eligible(bucket_us: i64, raw_start: i64, start: i64, end: i64) -> bool {
    TILE_WIDTHS.contains(&bucket_us)
        && raw_start == start
        && start.rem_euclid(bucket_us) == 0
        && end - start == bucket_us
}

/// 读取缓存；任何异常一律返回冷缓存（空 tiles），由调用方重新物化。
/// 用「原文 Value == 反序列化后再序列化 Value」检测未知字段/形状漂移。
pub fn load_cache(case_dir: &Path, records_sha256: &str) -> TileCache {
    let cold = || TileCache::new(records_sha256);
    let path = cache_path(case_dir);
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return cold(),
    };
    let raw: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return cold(),
    };
    let cache: TileCache = match serde_json::from_value(raw.clone()) {
        Ok(c) => c,
        Err(_) => return cold(),
    };
    match serde_json::to_value(&cache) {
        Ok(canonical) if canonical == raw => {}
        _ => return cold(),
    }
    if !cache.is_valid(records_sha256) {
        return cold();
    }
    cache
}

/// 发布缓存：先校验 schema/identity，再写同目录临时文件并 rename。
/// Windows 替换既有文件前先移除旧 cache；崩溃最多丢缓存，不触碰 records/manifest。
pub fn save_cache(case_dir: &Path, cache: &TileCache) -> Result<(), String> {
    if !cache.is_valid(&cache.records_sha256) {
        return Err("tile cache identity/schema validation failed".to_string());
    }
    let value = serde_json::to_value(cache).map_err(|e| e.to_string())?;
    let back: TileCache = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    if serde_json::to_value(&back).map_err(|e| e.to_string())? != value {
        return Err("tile cache roundtrip drift".to_string());
    }
    if cache.tiles.values().any(|v| !all_finite(v)) {
        return Err("tile cache contains non-finite numeric value".to_string());
    }
    if cache.schema_version != TILE_SCHEMA_VERSION {
        return Err("tile cache schema version mismatch".to_string());
    }
    let payload = format!(
        "{}\n",
        serde_json::to_string(cache).map_err(|e| e.to_string())?
    );
    let path = cache_path(case_dir);
    let tmp = case_dir.join(format!("{TILE_FILE}.tmp.{}", std::process::id()));
    std::fs::write(&tmp, payload).map_err(|e| e.to_string())?;
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

fn all_finite(v: &AggregationValue) -> bool {
    match v {
        AggregationValue::Sample {
            sum,
            average,
            min,
            max,
            ..
        } => {
            number_finite(*sum)
                && option_finite(*average)
                && option_number(*min)
                && option_number(*max)
        }
        AggregationValue::Interval {
            numerator,
            average,
            min,
            max,
            ..
        }
        | AggregationValue::Energy {
            numerator,
            average,
            min,
            max,
            ..
        } => {
            number_finite(*numerator)
                && option_finite(*average)
                && option_number(*min)
                && option_number(*max)
        }
        AggregationValue::Battery {
            first,
            last,
            min,
            max,
            ..
        } => {
            option_number(*first)
                && option_number(*last)
                && option_number(*min)
                && option_number(*max)
        }
        AggregationValue::State { .. }
        | AggregationValue::Event { .. }
        | AggregationValue::Categorical { .. } => true,
    }
}

fn number_finite(n: crate::model::AggNumber) -> bool {
    n.is_finite()
}

fn option_number(n: Option<crate::model::AggNumber>) -> bool {
    n.map(number_finite).unwrap_or(true)
}

fn option_finite(n: Option<f64>) -> bool {
    n.map(f64::is_finite).unwrap_or(true)
}

/// 删除缓存。显式 `--rebuild-tiles` 删除 I/O 失败映射 INPUT_IO；
/// 正常查询的删除/回退失败静默退化为直算，不让只读 case 查询失败。
pub fn remove_cache(case_dir: &Path, explicit: bool) -> Result<(), QueryError> {
    match std::fs::remove_file(cache_path(case_dir)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) if explicit => Err(QueryError::InputIo(format!(
            "rebuild-tiles: cannot remove {TILE_FILE}: {e}"
        ))),
        Err(_) => Ok(()),
    }
}
