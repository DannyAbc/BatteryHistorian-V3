//! attribution/v1（P33／F-01 Top 应用时窗归因，Backlog §F-01＋路线 L86）。
//!
//! 口径＝**多快照 checkin-delta 时窗归因**：N≥2 份同设备同起点 checkin 快照，
//! 相邻 delta 为时窗（M1-4 compare_checkin Delta 模式，冻结语义），首末 delta
//! 为总量；Top-N 应用×指标×时窗消耗矩阵。
//!
//! 红线：
//! - **时段之和＝总量守恒**（登记容差内）：Int 精确；Float 容差＝0.005×(W+1)
//!   ——delta roundToTwoDecimal 近零抑制的推导偏差界（每窗 |抑制差|<0.005，
//!   W 窗＋total 侧共 W+1 次），非任意放宽；不动 tools/diff/tolerances.json。
//! - **不可归因时窗显式 null**（该窗 delta 无记录），不填 0 吞掉；记录在而键在
//!   delta 中缺失＝unchanged＝0（忠实 delta changed 门）。
//! - DataNature 保留：白名单全为 app.* 设备计数器 → measured（口径同
//!   series_metadata::metric_nature；per-app 耗电（mAh）派生待设计批——power.use.app
//!   为系统级聚合 entity=""；cpu 类别 P34 已投影，P35 白名单扩维
//!   user_time_ms/system_time_ms，power_ma_ms 电荷量纲 mA·ms 非功耗不入）。
//! - 确定性：无当前时间/随机；排序全确定（metric/value_key 升序、apps total
//!   降序＋entity 升序、warnings code 升序）。
//! - 仅 Delta 模式合格（CLI 编排门）；vers 11..21（compare_checkin 版本门）。
//!
//! P41/B2 固定小时桶（owner 已批口径：固定小时桶＋总量取 Top 后分桶）：
//! - 桶域＝UTC epoch 对齐小时桶，覆盖 [首快照, 末快照]（含端点）；
//!   **整窗放置（window_start）**：窗 delta 全额放入窗起点 from_us 所在小时桶，
//!   不跨桶拆分、不按比例插值（checkin 为聚合值、不含窗内分布；比例拆分会虚构
//!   估算语义）。桶值＝放置于本桶的窗 delta 之和，**不是该小时真实消耗估算**；
//!   每桶 window_indices 提供放置溯源（升序，每窗恰放置一次）。
//! - 空桶＝Some(0)（类型随 total）＋window_indices=[]（声明放置约定下的空集和，
//!   非缺失数据）；null 窗传播至其所在桶（桶值 null，不填 0），bucket_conservation
//!   null（复用 unattributable_reason=PARTIAL_DATA，零新原因码）。
//! - 桶守恒复用 P33 推导界：Int 精确；Float 0.005×(W+1)，W=窗数（舍入事件在
//!   窗 delta＋total 侧，与桶数无关；重分组仅引入 f64 结合律噪声，与窗求和自身
//!   同量级，P33 推导已设可忽略）；不动 tools/diff/tolerances.json。
//! - 总量取 Top 后分桶：Top-N 截断后仅对幸存 app 计算桶值；桶数无上限（时间跨度
//!   驱动，与窗数无上限同口径，登记边界）。

use std::collections::BTreeMap;

use bh_query::AggNumber;
use bh_record::{RecordValue, StandardRecord};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::OutputError;

/// 契约版本（attribution/v1）。
pub const ATTRIBUTION_SCHEMA_VERSION: &str = "attribution/v1";
/// top-N 默认值。
pub const ATTRIBUTION_TOP_DEFAULT: u32 = 10;
/// top-N 上限。
pub const ATTRIBUTION_TOP_MAX: u32 = 100;
/// Float 守恒容差粒度（delta roundToTwoDecimal 近零抑制界）。
pub const ATTRIBUTION_FLOAT_TOLERANCE_STEP: f64 = 0.005;
/// P41/B2：固定小时桶宽（µs；UTC epoch 对齐）。
pub const ATTRIBUTION_BUCKET_US: i64 = 3_600_000_000;
/// 桶类型（固定小时桶）。
const BUCKET_KIND: &str = "fixed_hour";
/// 桶对齐（UTC epoch）。
const BUCKET_ALIGNMENT: &str = "utc_epoch";
/// 窗→桶放置约定（窗起点整窗放置，不拆分）。
const BUCKET_PLACEMENT: &str = "window_start";

/// 指标白名单（登记常量；value_keys 空＝所有 *_bytes_* 数值键）。
/// 全为 app.* per-uid 设备计数器（nature=measured）。P35：app.cpu 仅取
/// user_time_ms/system_time_ms（CPU 时间）；power_ma_ms 为电荷量纲（mA·ms）非功耗，显式不入。
const ATTRIBUTION_METRICS: &[(&str, &[&str])] = &[
    ("app.audio", &["total_time_msec"]),
    ("app.camera", &["total_time_msec"]),
    ("app.cpu", &["user_time_ms", "system_time_ms"]),
    ("app.flashlight", &["total_time_msec"]),
    ("app.foreground", &["total_time_msec"]),
    ("app.network", &[]),
    ("app.vibrator", &["total_time_msec"]),
    ("app.video", &["total_time_msec"]),
];

/// 快照元信息（CLI 从 ExtractOutcome 填充）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SnapshotInfo {
    /// 时间序索引（0 起）。
    pub index: u32,
    /// dumpstate 时间（UTC µs；缺失为 0）。
    pub dumpstate_utc_us: i64,
    /// bt total_realtime_msec（缺失为 null）。
    pub total_realtime_msec: Option<i64>,
    /// 快照 envelope 身份。
    pub envelope_id: String,
}

/// 时窗（相邻快照 dumpstate 时间）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WindowInfo {
    /// 窗索引（0 起）。
    pub index: u32,
    /// 窗起（µs）。
    pub from_us: i64,
    /// 窗止（µs）。
    pub to_us: i64,
}

/// P41/B2：分桶方案（自描述；桶值＝放置窗 delta 之和，非小时消耗估算）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BucketingInfo {
    /// 桶类型（fixed_hour＝固定小时桶）。
    pub kind: String,
    /// 桶宽（µs）。
    pub bucket_us: i64,
    /// 对齐（utc_epoch＝UTC epoch 整点对齐）。
    pub alignment: String,
    /// 放置约定（window_start＝窗起点整窗放置，不拆分）。
    pub placement: String,
}

/// P41/B2：小时桶（时间序；放置溯源 window_indices 升序）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BucketInfo {
    /// 桶索引（0 起）。
    pub index: u32,
    /// 桶起（µs，UTC 整点对齐）。
    pub from_us: i64,
    /// 桶止（µs，不含）。
    pub to_us: i64,
    /// 放置于本桶的窗索引（升序；整窗放置，每窗恰放置一次）。
    pub window_indices: Vec<u32>,
}

/// 守恒校验（全窗可归因时）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conservation {
    /// 时窗值之和。
    pub sum: AggNumber,
    /// |sum − total|。
    pub diff: f64,
    /// 登记容差（Int 0；Float 0.005×(W+1)）。
    pub tolerance: f64,
    /// diff ≤ tolerance。
    pub pass: bool,
}

/// 单应用归因行。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppAttribution {
    /// 实体键（package|name|uid）。
    pub entity_key: String,
    /// 首末 delta 总量（None＝首末均无该 app，不入榜）。
    pub total: Option<AggNumber>,
    /// 逐窗值（null＝该窗 delta 无记录，不可归因；Some(0)＝unchanged）。
    pub window_values: Vec<Option<AggNumber>>,
    /// 守恒校验（任一窗 null → null）。
    pub conservation: Option<Conservation>,
    /// 不可归因原因码（有 null 窗 → PARTIAL_DATA）。
    pub unattributable_reason: Option<String>,
    /// P41/B2：小时桶值（与 report.buckets 平行；null＝含不可归因窗；
    /// Some(0)＝无放置窗（空集和，类型随 total）；Top-N 后计算）。
    pub bucket_values: Vec<Option<AggNumber>>,
    /// P41/B2：桶守恒（任一窗 null → null；容差同窗守恒，W=窗数）。
    pub bucket_conservation: Option<Conservation>,
}

/// 单指标（metric×value_key）归因。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MetricAttribution {
    /// metric 名。
    pub metric_name: String,
    /// 数据性质（白名单全 measured）。
    pub nature: String,
    /// 值键。
    pub value_key: String,
    /// Top-N 应用（total 降序＋entity 升序）。
    pub apps: Vec<AppAttribution>,
}

/// 跳过指标（白名单内但 total 无记录/无键）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkippedMetric {
    /// metric 名。
    pub metric_name: String,
    /// 登记原因码。
    pub reason_code: String,
    /// 固定模板说明。
    pub detail: String,
}

/// 警告聚合（delta 警告码计数）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarningCount {
    /// 登记警告码。
    pub code: String,
    /// 计数。
    pub count: u64,
}

/// attribution/v1 报告。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "attribution-v1",
    description = "bhistorian Top 应用时窗归因（attribution/v1，F-01；多快照 checkin-delta 口径，时段之和＝总量守恒，不可归因显式 null；P41/B2 固定小时桶：UTC 整点对齐、窗起点整窗放置不拆分，桶之和＝总量守恒，空桶 Some(0) 非缺失）"
)]
pub struct AttributionReport {
    /// 报告版本，必须为 "attribution/v1"。
    #[schemars(schema_with = "attribution_version_schema")]
    pub schema_version: String,
    /// 归因模式（仅 delta 合格）。
    pub mode: String,
    /// 请求的 top-N。
    pub top_n: u32,
    /// 快照（时间序）。
    pub snapshots: Vec<SnapshotInfo>,
    /// 时窗（相邻快照）。
    pub windows: Vec<WindowInfo>,
    /// P41/B2：分桶方案（固定小时桶）。
    pub bucketing: BucketingInfo,
    /// P41/B2：小时桶（时间序，覆盖 [首快照, 末快照] 含端点）。
    pub buckets: Vec<BucketInfo>,
    /// 指标归因（(metric_name, value_key) 升序）。
    pub metrics: Vec<MetricAttribution>,
    /// 跳过指标（metric_name 升序）。
    pub skipped_metrics: Vec<SkippedMetric>,
    /// delta 警告聚合（code 升序）。
    pub warnings: Vec<WarningCount>,
}

fn attribution_version_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(
            ATTRIBUTION_SCHEMA_VERSION.to_string(),
        )]),
        metadata: Some(Box::new(Metadata {
            description: Some("报告版本，必须为 \"attribution/v1\"。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// 记录数值 → AggNumber（有限；缺失/非数值/非有限 → None）。
fn agg_of(rec: &StandardRecord, key: &str) -> Option<AggNumber> {
    match rec.values.get(key) {
        Some(RecordValue::Int(i)) => Some(AggNumber::Int(*i)),
        Some(RecordValue::Float(f)) if f.is_finite() => Some(AggNumber::Float(*f)),
        _ => None,
    }
}

fn find_rec<'a>(
    records: &'a [StandardRecord],
    metric: &str,
    entity: &str,
) -> Option<&'a StandardRecord> {
    records
        .iter()
        .find(|r| r.order_key.metric_name == metric && r.order_key.entity_key.0 == entity)
}

/// 白名单 metric 的 value_keys（app.network＝total＋各窗记录中 *_bytes_* 数值键并集，字典序）。
fn value_keys_for(
    metric: &str,
    fixed: &[&str],
    total: &[StandardRecord],
    windows: &[Vec<StandardRecord>],
) -> Vec<String> {
    if !fixed.is_empty() {
        return fixed.iter().map(|s| s.to_string()).collect();
    }
    let mut keys: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut collect = |recs: &[StandardRecord]| {
        for r in recs.iter().filter(|r| r.order_key.metric_name == metric) {
            for (k, v) in &r.values {
                if k.contains("_bytes_") && matches!(v, RecordValue::Int(_) | RecordValue::Float(_))
                {
                    keys.insert(k.clone());
                }
            }
        }
    };
    collect(total);
    for w in windows {
        collect(w);
    }
    keys.into_iter().collect()
}

/// 求和（全 Int→i128 精确收窄 i64；含 Float→f64 有限检查；P33 口径）。
fn sum_agg(vals: &[AggNumber]) -> Result<AggNumber, OutputError> {
    if vals.iter().all(|v| matches!(v, AggNumber::Int(_))) {
        let mut s: i128 = 0;
        for v in vals {
            if let AggNumber::Int(i) = v {
                s = s
                    .checked_add(*i as i128)
                    .ok_or_else(|| OutputError::InputCorrupt("attribution sum overflow".into()))?;
            }
        }
        let sum_i = i64::try_from(s)
            .map_err(|_| OutputError::InputCorrupt("attribution sum exceeds i64".into()))?;
        Ok(AggNumber::Int(sum_i))
    } else {
        let mut s = 0.0f64;
        for v in vals {
            s += v.as_f64();
        }
        if !s.is_finite() {
            return Err(OutputError::InputCorrupt(
                "attribution sum non-finite".into(),
            ));
        }
        Ok(AggNumber::Float(s))
    }
}

/// 守恒校验（全窗 Some 时调用；rounding_events＝delta 侧舍入事件数＝W+1：
/// W 窗 delta＋total，P33 推导；桶侧复用同一界，W=窗数，与桶数无关）。
fn conservation(
    vals: &[AggNumber],
    total: AggNumber,
    rounding_events: usize,
) -> Result<Conservation, OutputError> {
    let all_int =
        vals.iter().all(|v| matches!(v, AggNumber::Int(_))) && matches!(total, AggNumber::Int(_));
    let (sum, diff, tolerance) = if all_int {
        let sum = sum_agg(vals)?;
        let s = match sum {
            AggNumber::Int(i) => i as i128,
            _ => unreachable!(),
        };
        let t = match total {
            AggNumber::Int(i) => i as i128,
            _ => unreachable!(),
        };
        let d = (s - t).unsigned_abs() as f64;
        (sum, d, 0.0)
    } else {
        let mut s = 0.0f64;
        for v in vals {
            s += v.as_f64();
        }
        if !s.is_finite() {
            return Err(OutputError::InputCorrupt(
                "attribution sum non-finite".into(),
            ));
        }
        let d = (s - total.as_f64()).abs();
        (
            AggNumber::Float(s),
            d,
            ATTRIBUTION_FLOAT_TOLERANCE_STEP * rounding_events as f64,
        )
    };
    Ok(Conservation {
        sum,
        diff,
        tolerance,
        pass: diff <= tolerance,
    })
}

/// P41/B2：桶域＋窗放置（D1/D2；snapshots 时间序为既有前置契约）。
/// 桶覆盖 [lo, hi] 含端点（n=floor(hi/H)−floor(lo/H)+1）；lo==hi 退化 1 桶；
/// 窗起点越界→InputCorrupt（防御；CLI 编排保证 from∈[lo,hi]）。
fn build_buckets(
    snapshots: &[SnapshotInfo],
    windows: &[WindowInfo],
) -> Result<Vec<BucketInfo>, OutputError> {
    if snapshots.is_empty() {
        return Ok(Vec::new());
    }
    let a = snapshots.first().unwrap().dumpstate_utc_us;
    let b = snapshots.last().unwrap().dumpstate_utc_us;
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let h = ATTRIBUTION_BUCKET_US;
    let first = lo.div_euclid(h);
    let n = (hi.div_euclid(h) - first + 1) as usize;
    let mut buckets: Vec<BucketInfo> = Vec::with_capacity(n);
    for k in 0..n {
        let from_us = (first + k as i64)
            .checked_mul(h)
            .ok_or_else(|| OutputError::InputCorrupt("attribution bucket range overflow".into()))?;
        let to_us = from_us
            .checked_add(h)
            .ok_or_else(|| OutputError::InputCorrupt("attribution bucket range overflow".into()))?;
        buckets.push(BucketInfo {
            index: k as u32,
            from_us,
            to_us,
            window_indices: Vec::new(),
        });
    }
    for w in windows {
        let k = w.from_us.div_euclid(h) - first;
        if k < 0 || k as usize >= n {
            return Err(OutputError::InputCorrupt(
                "attribution window outside bucket range".into(),
            ));
        }
        buckets[k as usize].window_indices.push(w.index);
    }
    for b in &mut buckets {
        b.window_indices.sort_unstable();
    }
    Ok(buckets)
}

/// 构建归因报告（确定性；window_records 与 windows 等长，total 为首末 delta）。
pub fn build_attribution(
    snapshots: Vec<SnapshotInfo>,
    windows: Vec<WindowInfo>,
    window_records: &[Vec<StandardRecord>],
    total_records: &[StandardRecord],
    warning_codes: &[String],
    top_n: u32,
) -> Result<AttributionReport, OutputError> {
    let mut metrics: Vec<MetricAttribution> = Vec::new();
    let mut skipped: Vec<SkippedMetric> = Vec::new();
    // P41/B2：报告级桶域＋窗放置（仅依赖 snapshots/windows，与指标/app 无关）。
    let buckets = build_buckets(&snapshots, &windows)?;

    for &(metric, fixed_keys) in ATTRIBUTION_METRICS {
        let keys = value_keys_for(metric, fixed_keys, total_records, window_records);
        if keys.is_empty() {
            skipped.push(SkippedMetric {
                metric_name: metric.to_string(),
                reason_code: "INSUFFICIENT_SAMPLES".to_string(),
                detail: "no per-uid records or value keys in total delta".to_string(),
            });
            continue;
        }
        // total 中该 metric 的实体（入榜候选）。
        let mut entities: Vec<&str> = total_records
            .iter()
            .filter(|r| r.order_key.metric_name == metric)
            .map(|r| r.order_key.entity_key.0.as_str())
            .collect();
        entities.sort();
        entities.dedup();
        if entities.is_empty() {
            skipped.push(SkippedMetric {
                metric_name: metric.to_string(),
                reason_code: "INSUFFICIENT_SAMPLES".to_string(),
                detail: "no per-uid records in total delta".to_string(),
            });
            continue;
        }
        for key in keys {
            let mut apps: Vec<AppAttribution> = Vec::new();
            for entity in &entities {
                // entities 来自 total 记录 → 记录必在；键缺失＝unchanged＝0。
                let total_val = find_rec(total_records, metric, entity)
                    .and_then(|r| agg_of(r, &key))
                    .unwrap_or(AggNumber::Int(0));
                let mut window_vals: Vec<Option<AggNumber>> = Vec::new();
                for w in window_records {
                    match find_rec(w, metric, entity) {
                        None => window_vals.push(None),
                        Some(r) => {
                            window_vals.push(Some(agg_of(r, &key).unwrap_or(AggNumber::Int(0))))
                        }
                    }
                }
                let has_null = window_vals.iter().any(|v| v.is_none());
                let cons = if has_null {
                    None
                } else {
                    let vals: Vec<AggNumber> = window_vals.iter().map(|v| v.unwrap()).collect();
                    Some(conservation(&vals, total_val, vals.len() + 1)?)
                };
                apps.push(AppAttribution {
                    entity_key: entity.to_string(),
                    total: Some(total_val),
                    window_values: window_vals,
                    conservation: cons,
                    unattributable_reason: if has_null {
                        Some("PARTIAL_DATA".to_string())
                    } else {
                        None
                    },
                    bucket_values: Vec::new(),
                    bucket_conservation: None,
                });
            }
            // total 降序＋entity 升序（确定）；取 top_n。
            apps.sort_by(|a, b| {
                let av = a.total.map(|v| v.as_f64()).unwrap_or(f64::NEG_INFINITY);
                let bv = b.total.map(|v| v.as_f64()).unwrap_or(f64::NEG_INFINITY);
                bv.partial_cmp(&av)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.entity_key.cmp(&b.entity_key))
            });
            apps.truncate(top_n as usize);
            // P41/B2：总量取 Top 后分桶（D7）——仅对幸存 app 计算桶值/桶守恒。
            for app in apps.iter_mut() {
                let total_val = app.total.unwrap_or(AggNumber::Int(0));
                let mut bucket_vals: Vec<Option<AggNumber>> = Vec::with_capacity(buckets.len());
                for b in &buckets {
                    let mut placed: Vec<AggNumber> = Vec::new();
                    let mut null_hit = false;
                    for &wi in &b.window_indices {
                        match app.window_values.get(wi as usize) {
                            Some(Some(v)) => placed.push(*v),
                            Some(None) => null_hit = true,
                            None => {
                                return Err(OutputError::InputCorrupt(
                                    "attribution window index out of range".into(),
                                ))
                            }
                        }
                    }
                    if null_hit {
                        bucket_vals.push(None);
                    } else if placed.is_empty() {
                        // 空桶＝声明放置约定下的空集和（类型随 total），非缺失数据。
                        bucket_vals.push(Some(match total_val {
                            AggNumber::Int(_) => AggNumber::Int(0),
                            AggNumber::Float(_) => AggNumber::Float(0.0),
                        }));
                    } else {
                        bucket_vals.push(Some(sum_agg(&placed)?));
                    }
                }
                app.bucket_conservation = if app.window_values.iter().any(|v| v.is_none()) {
                    None
                } else {
                    let vals: Vec<AggNumber> = bucket_vals.iter().map(|v| v.unwrap()).collect();
                    Some(conservation(&vals, total_val, app.window_values.len() + 1)?)
                };
                app.bucket_values = bucket_vals;
            }
            metrics.push(MetricAttribution {
                metric_name: metric.to_string(),
                nature: "measured".to_string(),
                value_key: key,
                apps,
            });
        }
    }
    metrics.sort_by(|a, b| (&a.metric_name, &a.value_key).cmp(&(&b.metric_name, &b.value_key)));
    skipped.sort_by(|a, b| a.metric_name.cmp(&b.metric_name));

    let mut wcounts: BTreeMap<&str, u64> = BTreeMap::new();
    for c in warning_codes {
        *wcounts.entry(c.as_str()).or_default() += 1;
    }
    let warnings: Vec<WarningCount> = wcounts
        .into_iter()
        .map(|(code, count)| WarningCount {
            code: code.to_string(),
            count,
        })
        .collect();

    Ok(AttributionReport {
        schema_version: ATTRIBUTION_SCHEMA_VERSION.to_string(),
        mode: "delta".to_string(),
        top_n,
        snapshots,
        windows,
        bucketing: BucketingInfo {
            kind: BUCKET_KIND.to_string(),
            bucket_us: ATTRIBUTION_BUCKET_US,
            alignment: BUCKET_ALIGNMENT.to_string(),
            placement: BUCKET_PLACEMENT.to_string(),
        },
        buckets,
        metrics,
        skipped_metrics: skipped,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::entity::EntityKey;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::quality::Quality;
    use bh_domain::scope::AggregationScope;
    use bh_domain::time::{Clock, SegmentId};

    fn rec(metric: &str, entity: &str, values: Vec<(&str, RecordValue)>) -> StandardRecord {
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: None,
            entity_key: EntityKey(entity.to_string()),
            record_kind: RecordKind::Aggregate,
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([3; 32]),
            record_id: Id32([0; 32]),
        };
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values: values
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    fn i(v: i64) -> RecordValue {
        RecordValue::Int(v)
    }
    fn f(v: f64) -> RecordValue {
        RecordValue::Float(v)
    }

    fn snaps(n: u32) -> Vec<SnapshotInfo> {
        (0..n)
            .map(|index| SnapshotInfo {
                index,
                dumpstate_utc_us: 1_000_000 * (index as i64 + 1),
                total_realtime_msec: Some(3_600_000 * (index as i64 + 1)),
                envelope_id: format!("env{index}"),
            })
            .collect()
    }

    fn wins(n: u32) -> Vec<WindowInfo> {
        (0..n)
            .map(|index| WindowInfo {
                index,
                from_us: 1_000_000 * (index as i64 + 1),
                to_us: 1_000_000 * (index as i64 + 2),
            })
            .collect()
    }

    #[test]
    fn attribution_schema_generation_is_stable() {
        let generated =
            serde_json::to_string_pretty(&schemars::schema_for!(AttributionReport)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/attribution-v1.schema.json"
        );
        let checked = std::fs::read_to_string(path)
            .expect("contracts/attribution-v1.schema.json 已签入（生成链产出）");
        assert_eq!(
            generated.trim_end(),
            checked.trim_end(),
            "attribution-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn ranking_top_n_and_null_window() {
        // total：a=500000, b=100000, c=-80000；窗 1：a=200000, b=-50000, c=-80000；
        // 窗 2：a=300000, b=150000（c 无记录 → null）。
        let total = vec![
            rec(
                "app.foreground",
                "package|a|1",
                vec![("total_time_msec", i(500000))],
            ),
            rec(
                "app.foreground",
                "package|b|2",
                vec![("total_time_msec", i(100000))],
            ),
            rec(
                "app.foreground",
                "package|c|3",
                vec![("total_time_msec", i(-80000))],
            ),
        ];
        let w1 = vec![
            rec(
                "app.foreground",
                "package|a|1",
                vec![("total_time_msec", i(200000))],
            ),
            rec(
                "app.foreground",
                "package|b|2",
                vec![("total_time_msec", i(-50000))],
            ),
            rec(
                "app.foreground",
                "package|c|3",
                vec![("total_time_msec", i(-80000))],
            ),
        ];
        let w2 = vec![
            rec(
                "app.foreground",
                "package|a|1",
                vec![("total_time_msec", i(300000))],
            ),
            rec(
                "app.foreground",
                "package|b|2",
                vec![("total_time_msec", i(150000))],
            ),
        ];
        let r = build_attribution(
            snaps(3),
            wins(2),
            &[w1.clone(), w2.clone()],
            &total,
            &[],
            10,
        )
        .unwrap();
        let fg = r
            .metrics
            .iter()
            .find(|m| m.metric_name == "app.foreground")
            .unwrap();
        assert_eq!(fg.nature, "measured");
        let ids: Vec<&str> = fg.apps.iter().map(|a| a.entity_key.as_str()).collect();
        assert_eq!(ids, vec!["package|a|1", "package|b|2", "package|c|3"]);
        // a/b 守恒精确；c 窗 2 null → conservation None＋PARTIAL_DATA。
        assert!(fg.apps[0].conservation.as_ref().unwrap().pass);
        assert_eq!(
            fg.apps[0].conservation.as_ref().unwrap().sum,
            AggNumber::Int(500000)
        );
        assert!(fg.apps[1].conservation.as_ref().unwrap().pass);
        assert!(fg.apps[2].conservation.is_none());
        assert_eq!(
            fg.apps[2].unattributable_reason.as_deref(),
            Some("PARTIAL_DATA")
        );
        assert_eq!(fg.apps[2].window_values[1], None);
        // top 1 → 仅 a。
        let r1 = build_attribution(snaps(3), wins(2), &[w1.clone(), w2.clone()], &total, &[], 1)
            .unwrap();
        let fg1 = r1
            .metrics
            .iter()
            .find(|m| m.metric_name == "app.foreground")
            .unwrap();
        assert_eq!(fg1.apps.len(), 1);
        assert_eq!(fg1.apps[0].entity_key, "package|a|1");
        // 白名单无 total 记录 → skipped。
        assert!(r
            .skipped_metrics
            .iter()
            .any(|s| s.metric_name == "app.network"));
    }

    #[test]
    fn unchanged_key_is_zero_not_null() {
        // 记录在而键缺失＝unchanged＝Some(0)；记录不在＝None。
        let total = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(10))],
        )];
        let w1 = vec![rec("app.foreground", "package|a|1", vec![("count", i(1))])];
        let r = build_attribution(snaps(2), wins(1), &[w1], &total, &[], 10).unwrap();
        let fg = r
            .metrics
            .iter()
            .find(|m| m.metric_name == "app.foreground")
            .unwrap();
        assert_eq!(fg.apps[0].window_values[0], Some(AggNumber::Int(0)));
        assert!(
            fg.apps[0].conservation.is_some(),
            "Some(0) 窗可守恒（diff=10＞0 → pass=false）"
        );
        assert!(!fg.apps[0].conservation.as_ref().unwrap().pass);
    }

    #[test]
    fn float_conservation_tolerance_boundary() {
        // W=2 → tolerance=0.005×3=0.015；diff＝0.015 pass；diff＞0.015 fail。
        let total = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", f(1.0))],
        )];
        let w1 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", f(0.5))],
        )];
        let w2 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", f(0.49))],
        )];
        let r = build_attribution(snaps(3), wins(2), &[w1.clone(), w2], &total, &[], 10).unwrap();
        let fg = r
            .metrics
            .iter()
            .find(|m| m.metric_name == "app.foreground")
            .unwrap();
        let c = fg.apps[0].conservation.as_ref().unwrap();
        // diff=0.01 严格小于 tolerance=0.015（f64 精确等值不可表示，边界用严格内/外值）。
        assert!((c.diff - 0.01).abs() < 1e-12, "diff={}", c.diff);
        assert!((c.tolerance - 0.015).abs() < 1e-12);
        assert!(c.pass, "diff＜tolerance 应 pass");
        let w2b = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", f(0.48))],
        )];
        let r2 = build_attribution(snaps(3), wins(2), &[w1.clone(), w2b], &total, &[], 10).unwrap();
        let fg2 = r2
            .metrics
            .iter()
            .find(|m| m.metric_name == "app.foreground")
            .unwrap();
        assert!(
            !fg2.apps[0].conservation.as_ref().unwrap().pass,
            "diff＞tolerance 应 fail"
        );
    }

    #[test]
    fn network_bytes_keys_and_warnings_and_determinism() {
        let total = vec![rec(
            "app.network",
            "package|a|1",
            vec![
                ("wifi_bytes_rx", i(5000)),
                ("mobile_bytes_rx", i(500)),
                ("count", i(9)),
            ],
        )];
        let w1 = vec![rec(
            "app.network",
            "package|a|1",
            vec![("wifi_bytes_rx", i(2000)), ("mobile_bytes_rx", i(200))],
        )];
        let w2 = vec![rec(
            "app.network",
            "package|a|1",
            vec![("wifi_bytes_rx", i(3000)), ("mobile_bytes_rx", i(300))],
        )];
        let codes = vec![
            "COUNTER_REGRESSION".to_string(),
            "COUNTER_REGRESSION".to_string(),
        ];
        let r1 = build_attribution(
            snaps(3),
            wins(2),
            &[w1.clone(), w2.clone()],
            &total,
            &codes,
            10,
        )
        .unwrap();
        let r2 = build_attribution(snaps(3), wins(2), &[w1, w2], &total, &codes, 10).unwrap();
        assert_eq!(
            serde_json::to_string(&r1).unwrap(),
            serde_json::to_string(&r2).unwrap()
        );
        let nets: Vec<&MetricAttribution> = r1
            .metrics
            .iter()
            .filter(|m| m.metric_name == "app.network")
            .collect();
        let keys: Vec<&str> = nets.iter().map(|m| m.value_key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["mobile_bytes_rx", "wifi_bytes_rx"],
            "count 不入白名单键"
        );
        assert_eq!(
            r1.warnings,
            vec![WarningCount {
                code: "COUNTER_REGRESSION".into(),
                count: 2
            }]
        );
        for m in nets {
            assert!(m.apps[0].conservation.as_ref().unwrap().pass);
        }
    }

    #[test]
    fn cpu_whitelist_float_keys_and_power_exclusion() {
        // P35：app.cpu 仅取 user_time_ms/system_time_ms（Float）；power_ma_ms 电荷量纲不入。
        let total = vec![rec(
            "app.cpu",
            "package|a|1",
            vec![
                ("user_time_ms", f(5000.0)),
                ("system_time_ms", f(3000.0)),
                ("power_ma_ms", f(500.0)),
            ],
        )];
        let w1 = vec![rec(
            "app.cpu",
            "package|a|1",
            vec![
                ("user_time_ms", f(2000.0)),
                ("system_time_ms", f(1000.0)),
                ("power_ma_ms", f(200.0)),
            ],
        )];
        let w2 = vec![rec(
            "app.cpu",
            "package|a|1",
            vec![
                ("user_time_ms", f(3000.0)),
                ("system_time_ms", f(2000.0)),
                ("power_ma_ms", f(300.0)),
            ],
        )];
        let r = build_attribution(snaps(3), wins(2), &[w1, w2], &total, &[], 10).unwrap();
        let cpus: Vec<&MetricAttribution> = r
            .metrics
            .iter()
            .filter(|m| m.metric_name == "app.cpu")
            .collect();
        let keys: Vec<&str> = cpus.iter().map(|m| m.value_key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["system_time_ms", "user_time_ms"],
            "power_ma_ms 不入白名单键"
        );
        for m in &cpus {
            assert_eq!(m.nature, "measured");
            let a = &m.apps[0];
            let expect_total = if m.value_key == "user_time_ms" {
                5000.0
            } else {
                3000.0
            };
            assert_eq!(a.total, Some(AggNumber::Float(expect_total)));
            let c = a.conservation.as_ref().unwrap();
            assert!(c.pass);
            assert!(
                (c.tolerance - 0.015).abs() < 1e-12,
                "Float 容差 0.005×(W+1)，W=2"
            );
        }
        assert!(r.metrics.iter().all(|m| m.value_key != "power_ma_ms"));
        // total 无 app.cpu 记录 → skipped（INSUFFICIENT_SAMPLES）。
        let fg_total = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", f(10.0))],
        )];
        let r2 = build_attribution(
            snaps(2),
            wins(1),
            std::slice::from_ref(&fg_total),
            &fg_total,
            &[],
            10,
        )
        .unwrap();
        assert!(r2
            .skipped_metrics
            .iter()
            .any(|s| s.metric_name == "app.cpu" && s.reason_code == "INSUFFICIENT_SAMPLES"));
    }

    // ── P41/B2 固定小时桶 ─────────────────────────────────────────────────────

    const H: i64 = ATTRIBUTION_BUCKET_US;

    fn snaps_at(times: &[i64]) -> Vec<SnapshotInfo> {
        times
            .iter()
            .enumerate()
            .map(|(index, &t)| SnapshotInfo {
                index: index as u32,
                dumpstate_utc_us: t,
                total_realtime_msec: Some(t / 1000),
                envelope_id: format!("env{index}"),
            })
            .collect()
    }

    fn wins_at(times: &[i64]) -> Vec<WindowInfo> {
        times
            .windows(2)
            .enumerate()
            .map(|(index, p)| WindowInfo {
                index: index as u32,
                from_us: p[0],
                to_us: p[1],
            })
            .collect()
    }

    fn fg_of(r: &AttributionReport) -> &MetricAttribution {
        r.metrics
            .iter()
            .find(|m| m.metric_name == "app.foreground" && m.value_key == "total_time_msec")
            .unwrap()
    }

    #[test]
    fn hourly_buckets_window_start_placement_empty_zero_provenance() {
        // w0 [0→2H) 跨 2 小时→整窗放置桶 0（不拆分）；w1 [2H→2.5H)→桶 2；桶 1 空。
        let times = [0, 2 * H, 2 * H + H / 2];
        let total = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(300))],
        )];
        let w0 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(100))],
        )];
        let w1 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(200))],
        )];
        let r = build_attribution(
            snaps_at(&times),
            wins_at(&times),
            &[w0, w1],
            &total,
            &[],
            10,
        )
        .unwrap();
        assert_eq!(r.bucketing.kind, "fixed_hour");
        assert_eq!(r.bucketing.bucket_us, H);
        assert_eq!(r.bucketing.alignment, "utc_epoch");
        assert_eq!(r.bucketing.placement, "window_start");
        assert_eq!(r.buckets.len(), 3);
        assert_eq!(r.buckets[0].from_us, 0);
        assert_eq!(r.buckets[0].to_us, H);
        assert_eq!(r.buckets[2].from_us, 2 * H);
        assert_eq!(r.buckets[2].to_us, 3 * H);
        let wi: Vec<Vec<u32>> = r.buckets.iter().map(|b| b.window_indices.clone()).collect();
        assert_eq!(wi, vec![vec![0], vec![], vec![1]]);
        let a = &fg_of(&r).apps[0];
        assert_eq!(
            a.bucket_values,
            vec![
                Some(AggNumber::Int(100)),
                Some(AggNumber::Int(0)),
                Some(AggNumber::Int(200))
            ]
        );
        let bc = a.bucket_conservation.as_ref().unwrap();
        assert_eq!(bc.sum, AggNumber::Int(300));
        assert_eq!(bc.diff, 0.0);
        assert_eq!(bc.tolerance, 0.0);
        assert!(bc.pass);
    }

    #[test]
    fn hourly_buckets_null_window_propagates() {
        // 窗 1 无记录→null 窗→其所在桶（桶 1）null；空桶 2 仍 Some(0)；桶守恒 null。
        let times = [0, H, 2 * H + 1];
        let total = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(100))],
        )];
        let w0 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(100))],
        )];
        let w1: Vec<StandardRecord> = Vec::new();
        let r = build_attribution(
            snaps_at(&times),
            wins_at(&times),
            &[w0, w1],
            &total,
            &[],
            10,
        )
        .unwrap();
        assert_eq!(r.buckets.len(), 3);
        assert_eq!(r.buckets[1].window_indices, vec![1]);
        let a = &fg_of(&r).apps[0];
        assert_eq!(a.window_values, vec![Some(AggNumber::Int(100)), None]);
        assert_eq!(
            a.bucket_values,
            vec![Some(AggNumber::Int(100)), None, Some(AggNumber::Int(0))]
        );
        assert!(a.bucket_conservation.is_none());
        assert_eq!(a.unattributable_reason.as_deref(), Some("PARTIAL_DATA"));
    }

    #[test]
    fn hourly_buckets_float_zero_type_and_window_count_tolerance() {
        // B=3 桶≠W=2 窗→容差＝0.005×(W+1)＝0.015（非按桶数 0.02）；空桶 Float(0.0)。
        let times = [0, 2 * H, 2 * H + 1];
        let total = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", f(1.0))],
        )];
        let w0 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", f(0.5))],
        )];
        let w1 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", f(0.49))],
        )];
        let r = build_attribution(
            snaps_at(&times),
            wins_at(&times),
            &[w0, w1],
            &total,
            &[],
            10,
        )
        .unwrap();
        let a = &fg_of(&r).apps[0];
        assert_eq!(
            a.bucket_values,
            vec![
                Some(AggNumber::Float(0.5)),
                Some(AggNumber::Float(0.0)),
                Some(AggNumber::Float(0.49))
            ]
        );
        let bc = a.bucket_conservation.as_ref().unwrap();
        assert!(
            (bc.tolerance - 0.015).abs() < 1e-12,
            "tolerance={}",
            bc.tolerance
        );
        assert!((bc.diff - 0.01).abs() < 1e-12);
        assert!(bc.pass);
    }

    #[test]
    fn hourly_buckets_boundary_inclusive_and_degenerate() {
        // 起点恰整点＋终点恰整点→含端点产生尾空桶：[H,2H) [2H,3H)。
        let times = [H, 2 * H];
        let total = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(10))],
        )];
        let w0 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(10))],
        )];
        let r = build_attribution(
            snaps_at(&times),
            wins_at(&times),
            std::slice::from_ref(&w0),
            &total,
            &[],
            10,
        )
        .unwrap();
        assert_eq!(r.buckets.len(), 2);
        assert_eq!(r.buckets[0].from_us, H);
        assert_eq!(r.buckets[0].window_indices, vec![0]);
        assert!(r.buckets[1].window_indices.is_empty());
        assert_eq!(
            fg_of(&r).apps[0].bucket_values,
            vec![Some(AggNumber::Int(10)), Some(AggNumber::Int(0))]
        );
        // lo==hi 退化→1 桶；from==to==lo 窗仍放置。
        let r2 =
            build_attribution(snaps_at(&[H, H]), wins_at(&[H, H]), &[w0], &total, &[], 10).unwrap();
        assert_eq!(r2.buckets.len(), 1);
        assert_eq!(r2.buckets[0].window_indices, vec![0]);
        assert_eq!(
            fg_of(&r2).apps[0].bucket_values,
            vec![Some(AggNumber::Int(10))]
        );
    }

    #[test]
    fn hourly_buckets_computed_after_top_n() {
        // 总量取 Top 后分桶（D7）：top 1 仅幸存 app 有桶值；报告级桶域不受 top 影响。
        let times = [0, H, 2 * H];
        let total = vec![
            rec(
                "app.foreground",
                "package|a|1",
                vec![("total_time_msec", i(500))],
            ),
            rec(
                "app.foreground",
                "package|b|2",
                vec![("total_time_msec", i(100))],
            ),
        ];
        let w0 = vec![
            rec(
                "app.foreground",
                "package|a|1",
                vec![("total_time_msec", i(200))],
            ),
            rec(
                "app.foreground",
                "package|b|2",
                vec![("total_time_msec", i(50))],
            ),
        ];
        let w1 = vec![
            rec(
                "app.foreground",
                "package|a|1",
                vec![("total_time_msec", i(300))],
            ),
            rec(
                "app.foreground",
                "package|b|2",
                vec![("total_time_msec", i(50))],
            ),
        ];
        let r = build_attribution(snaps_at(&times), wins_at(&times), &[w0, w1], &total, &[], 1)
            .unwrap();
        let fg = fg_of(&r);
        assert_eq!(fg.apps.len(), 1);
        assert_eq!(fg.apps[0].entity_key, "package|a|1");
        assert_eq!(r.buckets.len(), 3);
        assert_eq!(
            fg.apps[0].bucket_values,
            vec![
                Some(AggNumber::Int(200)),
                Some(AggNumber::Int(300)),
                Some(AggNumber::Int(0))
            ]
        );
        assert!(fg.apps[0].bucket_conservation.as_ref().unwrap().pass);
    }

    #[test]
    fn hourly_buckets_empty_snapshots_guard_and_determinism() {
        // snapshots 空→桶空（元数据仍在）。
        let r = build_attribution(Vec::new(), Vec::new(), &[], &[], &[], 10).unwrap();
        assert!(r.buckets.is_empty());
        assert_eq!(r.bucketing.kind, "fixed_hour");
        // 窗起点越界→防御 InputCorrupt（CLI 编排保证 from∈[lo,hi]）。
        let bad = build_attribution(
            snaps_at(&[0, H]),
            vec![WindowInfo {
                index: 0,
                from_us: 5 * H,
                to_us: 6 * H,
            }],
            &[Vec::new()],
            &[],
            &[],
            10,
        );
        assert!(matches!(bad, Err(OutputError::InputCorrupt(_))));
        // 确定性：两次构建逐字节一致。
        let times = [0, 2 * H, 2 * H + H / 2];
        let total = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(300))],
        )];
        let w0 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(100))],
        )];
        let w1 = vec![rec(
            "app.foreground",
            "package|a|1",
            vec![("total_time_msec", i(200))],
        )];
        let r1 = build_attribution(
            snaps_at(&times),
            wins_at(&times),
            &[w0.clone(), w1.clone()],
            &total,
            &[],
            10,
        )
        .unwrap();
        let r2 = build_attribution(
            snaps_at(&times),
            wins_at(&times),
            &[w0, w1],
            &total,
            &[],
            10,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_string(&r1).unwrap(),
            serde_json::to_string(&r2).unwrap()
        );
    }
}
