//! power-window/v1（P43b／B4 时窗 per-app mAh 矩阵，设计 `docs/b4-per-app-power-design-2026-11-16.md` §9；
//! owner D6-W＝独立车道 raw 直消＋冻结语义等价对拍，零 golden 漂移）。
//!
//! 口径＝**N≥2 同放电会话快照 raw pwi uid 行 delta 时窗矩阵**（extract 车道内存态，
//! 不依赖 case store／投影／delta 链）：相邻快照对为时窗（W=N−1）＋首末全程，
//! 每窗 Top-N＋全程 Top-N 同表（owner A/B 例：全程 Top≠最近时段 Top）。
//!
//! 红线：
//! - **per-uid delta＝冻结 subtract_entry 语义忠实复刻**（delta.rs:231-277/910-964；
//!   registry:3633 float_slots）：both→diff=l−e，roundToTwoDecimal(diff)==0→0.0
//!   unchanged 显式（抑制门，model.rs:309-316 half-away-from-zero 逐字复刻），
//!   非零输出**未舍入 diff**（round2 仅抑制判定，非输出舍入）；later-only→原值
//!   不舍入（delta.rs:267）；earlier-only→0−e 同一抑制门，负值保留（delta.rs:269-273）。
//!   冻结链本身零改动（独立面；等价对拍由 gate 探针独立重算＋冻结 APP 参照容差内承担）。
//! - **负窗＝估算重分摊**（consumedPower 含比例 smear，BatteryStats-v35:8610-8618）：
//!   值忠实保留不钳零；description 固定模板注解；设备舍入界 q(a)+q(b)（formatCharge
//!   ≈3 有效位，P44）为语义注解非内部断言（L2）；L1 守恒界 0.005×(W+1)（P33 推导）。
//! - DataNature=Estimated（AOSP 功耗模型估算）：不与 Measured 求和、不冒充实测；
//!   Σapp≠设备总量（比例分摊域，无跨聚合域守恒断言，P44 四域）。
//! - **全 uid 忠实**（D4 延续）：uid 0／系统消费者在列；分组＝raw entity（uid 0 空键；
//!   shared GID 归一冻结 packageutils）；同 entity 多行累加（冻结 Go 语义）。
//! - **不可归因显式 null**（P33 先例）：端点快照无 pwi uid 数据→涉该快照窗 apps null＋
//!   status PARTIAL_DATA（不猜 0）；全程窗仅依赖首末端点。
//! - 门（CLI 编排，P49/D8）：逐快照 vers **11..=36**（P26 登记常量上界；v37+ 拒）＋
//!   same-start（bt.start_clock_time_msec f64 精确相等，registry:3624）＋身份三态：
//!   全 DeviceID 有效且精确相等→device_id／全 DeviceID 无效且 build_fingerprint
//!   非空精确相等→fingerprint_fallback（真机无 DeviceID 回退，P48 取证）／混合或
//!   证据缺→拒（fail-closed）。identity_mode 报告级自描述。**冻结 compare 链
//!   （11..21）零改动**（独立面门扩展，非 delta 链语义变更）；零新错误码。
//! - 确定性：无当前时间/随机；窗按快照序；全量和 uid 升序；Top consumed 降序＋
//!   entity_key 升序；packages 字典序（取 later 快照 checkin.uid join）。
//! - 既有面零改动：power-use/v1 输出字节不变（helpers pub(crate) 重构语义零改动）；
//!   records/v1、bh-delta、attribution、既有 golden 不动。
//! - P65：报告级加性 `drain` 节（B-APP-DRAIN per-app 大值 drain 规则，drain_rule.rs）；
//!   率唯一输入红线（P57 面），相邻窗评估、total 构造性排除；windows/total/buckets/
//!   snapshots 既有面字节零漂移；findings/v1/seal 链零改动（D7 车道）。

use std::collections::BTreeMap;

use bh_record::{RecordValue, StandardRecord};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::power_use::{bt_total_realtime, entity_uid, packages_by_uid, power_of, pwi_uid_sums};

/// 契约版本（power-window/v1）。
pub const POWER_WINDOW_SCHEMA_VERSION: &str = "power-window/v1";
/// top-N 默认值。
pub const POWER_WINDOW_TOP_DEFAULT: u32 = 10;
/// top-N 上限。
pub const POWER_WINDOW_TOP_MAX: u32 = 100;
/// L1 守恒容差粒度（P33 roundToTwoDecimal 近零抑制推导界 0.005×(W+1)）。
pub const POWER_WINDOW_FLOAT_TOLERANCE_STEP: f64 = 0.005;
/// 数据性质（AOSP 功耗模型估算，非实测）。
const NATURE: &str = "estimated";
/// 估算模型标识（设备侧 BatteryStats/BatteryUsageStats 链）。
const MODEL: &str = "aosp-batterystats";
/// 负窗注解固定模板（重分摊语义＋设备舍入界 L2 注解；PLAN 契约 6）。
const WINDOW_DESCRIPTION: &str =
    "窗 delta＝估算重分摊（consumedPower 含比例 smear，BatteryStats-v35:8610-8618），负值＝重分摊非负消耗；设备舍入界 q(a)+q(b)（formatCharge ≈3 有效位）";
/// 窗类型（相邻快照对）。
const KIND_ADJACENT: &str = "adjacent_delta";
/// 窗类型（首末全程）。
const KIND_TOTAL: &str = "total_delta";
/// 窗状态（可归因）。
const STATUS_OK: &str = "ok";
/// 窗状态／跳过原因码（复用登记码 PARTIAL_DATA，零新码）。
const STATUS_PARTIAL: &str = "PARTIAL_DATA";
/// P58/57B：固定小时桶宽（µs；UTC epoch 对齐；P41 同口径）。
pub const POWER_WINDOW_BUCKET_US: i64 = 3_600_000_000;
/// 桶类型（固定小时桶；P41 同口径）。
const BUCKET_KIND: &str = "fixed_hour";
/// 桶对齐（UTC epoch；P41 同口径）。
const BUCKET_ALIGNMENT: &str = "utc_epoch";
/// 窗→桶放置约定（窗起点整窗放置，不拆分；P41 同口径）。
const BUCKET_PLACEMENT: &str = "window_start";

/// 快照输入（CLI 编排自 ExtractOutcome 构造；时间序已排序）。
pub struct PowerWindowInput<'a> {
    /// raw checkin 记录（extract 内存态）。
    pub raw: &'a [StandardRecord],
    /// 来源身份（extract source_id）。
    pub source_id: &'a str,
    /// dumpstate 时间（UTC µs；缺失为 null）。
    pub dumpstate_utc_us: Option<i64>,
    /// checkin report version（缺失为 null）。
    pub report_version: Option<i64>,
    /// 头部 DeviceID（缺失/空/not available＝无效；身份门 CLI 判定）。
    pub device_id: Option<&'a str>,
    /// 头部 Build fingerprint（DeviceID 全缺时身份回退证据；CLI 判定）。
    pub build_fingerprint: Option<&'a str>,
}

/// 快照元信息（时间序）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerWindowSnapshot {
    /// 时间序索引（0 起）。
    pub index: u32,
    /// 来源身份（extract source_id）。
    pub source_id: String,
    /// dumpstate 时间（UTC µs；缺失为 null）。
    pub dumpstate_utc_us: Option<i64>,
    /// bt total_realtime_msec（缺失为 null）。
    pub total_realtime_msec: Option<i64>,
    /// checkin report version（缺失为 null）。
    pub report_version: Option<i64>,
    /// 是否有 pwi uid 数据（false→涉该快照窗 PARTIAL_DATA）。
    pub has_pwi_uid: bool,
    /// 非有限/缺失功耗值忠实跳过行数（计数登记，不补 0）。
    pub skipped_power_rows: u64,
    /// 头部 DeviceID（缺失为 null；身份证据自描述，P49/D8）。
    pub device_id: Option<String>,
    /// 头部 Build fingerprint（缺失为 null；身份回退证据自描述，P49/D8）。
    pub build_fingerprint: Option<String>,
    /// 该快照的模型覆盖率与异常审计。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_audit: Option<bh_checkin::power::PowerModelAudit>,
}

/// 单应用时窗 delta 行（全 uid 忠实，含系统消费者；负值＝重分摊）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerWindowApp {
    /// 名次（1 起；consumed 降序＋entity_key 升序）。
    pub rank: u32,
    /// raw 实体键（`uid|<app_id>|<user_id>`；uid 0 为空串）。
    pub entity_key: String,
    /// 归一 uid（app_id＋user_id×100000；uid 0＝0；shared GID 归一口径）。
    pub uid: u32,
    /// 包名（later 快照 checkin.uid 按 (app_id,user_id) join，字典序；无匹配为空）。
    pub packages: Vec<String>,
    /// 窗 delta（mAh；Estimated；冻结 subtract_entry 语义：未舍入 diff＋round2 抑制门；
    /// 负值＝估算重分摊，非负消耗；0.0＝unchanged 显式）。
    pub consumed_power_mah: f64,
    /// 小时率（mAh/h；P57 加性派生＝consumed_power_mah ÷（duration_realtime_msec/3_600_000），
    /// realtime 口径（owner 决策 2026-11-22 #7）；全精度 f64 不舍入；负值＝重分摊忠实负率；
    /// 窗长 None/≤0 → null 显式不猜 0（除零/负时间无定义）；PARTIAL_DATA 窗无 apps 行。
    pub rate_mah_per_hour: Option<f64>,
    /// P58/57B：小时桶值（平行 report.buckets；仅 total.apps 幸存行携值，windows[].apps
    /// 行 None 不序列化→窗面字节零漂移；null＝放置窗 PARTIAL_DATA 或该窗无此 app 记录
    /// （P41 移植）；Some(0.0)＝空桶空集和；桶值＝放置窗 delta 之和，非小时消耗估算；Top-N 后计算）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bucket_values: Option<Vec<Option<f64>>>,
    /// P58/57B：桶守恒（任一相邻窗 null→None；Σ桶值 vs total consumed，容差 0.005×(W+1)，W＝相邻窗数）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bucket_conservation: Option<PowerWindowBucketConservation>,
    /// P58/57B：桶不可归因原因码（复用 PARTIAL_DATA，零新码；ok→None 不序列化）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bucket_unattributable_reason: Option<String>,
}

/// 跳过登记（不可归因窗显式，不猜 0）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerWindowSkipped {
    /// 登记原因码（复用 PARTIAL_DATA）。
    pub reason_code: String,
    /// 固定模板说明。
    pub detail: String,
}

/// P58/57B：分桶方案（自描述；桶值＝放置窗 delta 之和，非小时消耗估算；P41 同口径）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerWindowBucketing {
    /// 桶类型（fixed_hour＝固定小时桶）。
    pub kind: String,
    /// 桶宽（µs）。
    pub bucket_us: i64,
    /// 对齐（utc_epoch＝UTC epoch 整点对齐）。
    pub alignment: String,
    /// 放置约定（window_start＝窗起点整窗放置，不拆分）。
    pub placement: String,
}

/// P58/57B：小时桶（时间序；放置溯源 window_indices 升序；仅相邻窗，total 不放置）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerWindowBucket {
    /// 桶索引（0 起）。
    pub index: u32,
    /// 桶起（µs，UTC 整点对齐）。
    pub from_us: i64,
    /// 桶止（µs，不含）。
    pub to_us: i64,
    /// 放置于本桶的相邻窗索引（升序；整窗放置，每窗恰放置一次）。
    pub window_indices: Vec<u32>,
}

/// P58/57B：桶守恒（Σ桶值 vs total consumed；P41 同口径容差 0.005×(W+1)，W＝相邻窗数；
/// 抑制非线性＋f64 结合律噪声，P55 真机实证 per-entity max 0.0053@W=3 界内）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerWindowBucketConservation {
    /// 桶值之和。
    pub sum: f64,
    /// |sum − total consumed|。
    pub diff: f64,
    /// 登记容差（0.005×(W+1)）。
    pub tolerance: f64,
    /// diff ≤ tolerance。
    pub pass: bool,
}

/// 时窗（相邻快照对或首末全程；元数据＋Top-N＋截断前全量和）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerWindow {
    /// 窗索引（相邻窗 0..W−1；全程窗＝W）。
    pub index: u32,
    /// 窗类型（adjacent_delta＝相邻快照对；total_delta＝首末全程）。
    pub kind: String,
    /// 起点快照索引。
    pub from_snapshot: u32,
    /// 止点快照索引。
    pub to_snapshot: u32,
    /// 起点来源身份。
    pub from_source_id: String,
    /// 止点来源身份。
    pub to_source_id: String,
    /// 起点 dumpstate 时间（UTC µs；缺失为 null）。
    pub from_dumpstate_utc_us: Option<i64>,
    /// 止点 dumpstate 时间（UTC µs；缺失为 null）。
    pub to_dumpstate_utc_us: Option<i64>,
    /// 窗长（bt total_realtime_msec 差 to−from；任一端缺失为 null；忠实不钳零）。
    pub duration_realtime_msec: Option<i64>,
    /// 负窗注解固定模板（重分摊语义＋设备舍入界 L2 注解）。
    pub description: String,
    /// 窗状态（ok＝可归因；PARTIAL_DATA＝端点快照无 pwi uid 数据）。
    pub status: String,
    /// union 实体总数（截断前；PARTIAL_DATA 窗仍登记 union 计数）。
    pub app_count: u64,
    /// Top-N 排名（consumed 降序＋entity_key 升序；PARTIAL_DATA→null，不猜 0）。
    pub apps: Option<Vec<PowerWindowApp>>,
    /// 截断前全量和（uid 升序确定性求和；PARTIAL_DATA→null）。
    pub app_power_sum: Option<f64>,
    /// 跳过（PARTIAL_DATA 窗显式登记；ok→null）。
    pub skipped: Option<PowerWindowSkipped>,
}

/// power-window/v1 报告。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "power-window-v1",
    description = "bhistorian 时窗 per-app mAh 矩阵（power-window/v1，P43b/B4；N≥2 同放电会话快照 raw pwi uid 行 delta，DataNature=Estimated 非实测；冻结 subtract_entry 语义忠实复刻（round2 抑制门＋非零未舍入 diff／later-only 原值／earlier-only 负值）；每窗 Top＋全程 Top 同表；负窗＝估算重分摊注解；不可归因窗显式 null PARTIAL_DATA；app_power_sum 为 Top 截断前全量和）"
)]
pub struct PowerWindowReport {
    /// 报告版本，必须为 "power-window/v1"。
    #[schemars(schema_with = "power_window_version_schema")]
    pub schema_version: String,
    /// 数据性质（estimated＝AOSP 功耗模型估算，非实测）。
    pub nature: String,
    /// 估算模型标识。
    pub model: String,
    /// 身份判定模式（device_id＝DeviceID 精确相等；fingerprint_fallback＝DeviceID
    /// 全缺时 Build fingerprint 精确相等＋start_clock 锚点；CLI 门判定传入，P49/D8）。
    pub identity_mode: String,
    /// 负窗注解固定模板（报告级自描述）。
    pub description: String,
    /// 请求的 top-N。
    pub top_n: u32,
    /// 快照数（N≥2）。
    pub snapshot_count: u64,
    /// 相邻时窗数（W=N−1；全程窗另见 total）。
    pub window_count: u64,
    /// 快照元信息（时间序）。
    pub snapshots: Vec<PowerWindowSnapshot>,
    /// 相邻时窗（快照序，index 0..W−1）。
    pub windows: Vec<PowerWindow>,
    /// 全程窗（首→末，index＝W）。
    pub total: PowerWindow,
    /// P58/57B：分桶方案（自描述；P41 同口径 fixed_hour/utc_epoch/window_start）。
    pub bucketing: PowerWindowBucketing,
    /// P58/57B：小时桶（时间序；仅相邻窗放置，total 不放置；dumpstate 缺失/溢出防御→空列，不猜时间）。
    pub buckets: Vec<PowerWindowBucket>,
    /// P65：B-APP-DRAIN 加性节（per-app 大值 drain 异常规则；率唯一输入红线；
    /// 绝对 500 mAh/h 单档 high＋统计/份额 observation；skip 六向量计数；D7 车道）。
    pub drain: crate::drain_rule::DrainReport,
}

fn power_window_version_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(
            POWER_WINDOW_SCHEMA_VERSION.to_string(),
        )]),
        metadata: Some(Box::new(Metadata {
            description: Some("报告版本，必须为 \"power-window/v1\"。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// roundToTwoDecimal（frozen model.rs:309-316 逐字复刻；half-away-from-zero，
/// Go math.Floor/Ceil 语义，不用 half-even/银行家舍入）。仅用于抑制判定。
fn round_to_two_decimal(val: f64) -> f64 {
    let rounded = if val > 0.0 {
        (val * 100.0 + 0.5).floor()
    } else {
        (val * 100.0 - 0.5).ceil()
    };
    rounded / 100.0
}

/// 冻结 subtract_entry 语义 replica（delta.rs:231-277；registry:3633 float_slots：
/// roundToTwoDecimal(diff)==0 判无变化；非零输出未舍入 diff）。
/// both→diff 抑制门；later-only→原值不舍入（delta.rs:267）；earlier-only→0−e
/// 同一抑制门，负值保留（delta.rs:269-273）。unchanged 显式 0.0（P33 先例／PLAN 契约 3）。
fn subtract_uid(later: Option<f64>, earlier: Option<f64>) -> f64 {
    match (later, earlier) {
        (Some(l), Some(e)) => {
            let diff = l - e;
            if round_to_two_decimal(diff) == 0.0 {
                0.0
            } else {
                diff
            }
        }
        (Some(l), None) => l,
        (None, Some(e)) => {
            let diff = 0.0 - e;
            if round_to_two_decimal(diff) == 0.0 {
                0.0
            } else {
                diff
            }
        }
        (None, None) => unreachable!("union 实体键至少一侧存在"),
    }
}

/// 快照派生数据（entity 累加和＋bt 元信息＋跳过计数）。
struct SnapshotData {
    sums: BTreeMap<String, f64>,
    total_realtime_msec: Option<i64>,
    skipped_power_rows: u64,
    model_audit: bh_checkin::power::PowerModelAudit,
}

fn snapshot_data(raw: &[StandardRecord]) -> SnapshotData {
    let sums = pwi_uid_sums(raw);
    let skipped_power_rows = raw
        .iter()
        .filter(|r| {
            r.order_key.metric_name == "checkin.pwi"
                && matches!(r.values.get("name"), Some(RecordValue::Str(s)) if s == "uid")
                && power_of(r).is_none()
        })
        .count() as u64;
    let app_power_sum = sums.values().copied().sum();
    SnapshotData {
        sums,
        total_realtime_msec: bt_total_realtime(raw),
        skipped_power_rows,
        model_audit: bh_checkin::power::build_power_model_audit(raw, app_power_sum),
    }
}

/// 构建单窗（相邻对或全程）：union 实体→冻结 replica→uid 升序全量和→Top 截断。
/// from/to＝快照时间序索引（inputs/data 平行切片）。
#[allow(clippy::too_many_arguments)] // 内部窗构建器：窗身份/类型/端点/输入/派生数据/Top/drain 累加器
fn build_window(
    index: u32,
    kind: &str,
    from: usize,
    to: usize,
    inputs: &[PowerWindowInput<'_>],
    data: &[SnapshotData],
    top_n: u32,
    drain: &mut crate::drain_rule::DrainState,
) -> PowerWindow {
    let from_data = &data[from];
    let to_data = &data[to];
    let duration_realtime_msec = match (from_data.total_realtime_msec, to_data.total_realtime_msec)
    {
        (Some(a), Some(b)) => Some(b - a),
        _ => None,
    };
    // union 实体键（BTreeMap 并集，entity_key 升序迭代）。
    let mut union: BTreeMap<String, (Option<f64>, Option<f64>)> = BTreeMap::new();
    for (k, v) in &from_data.sums {
        union.entry(k.clone()).or_insert((None, None)).1 = Some(*v);
    }
    for (k, v) in &to_data.sums {
        union.entry(k.clone()).or_insert((None, None)).0 = Some(*v);
    }
    let app_count = union.len() as u64;
    let partial = from_data.sums.is_empty() || to_data.sums.is_empty();
    let (apps, app_power_sum, skipped, status) = if partial {
        // P65：PARTIAL_DATA 窗整窗跳过（drain skip 显式计数）。
        crate::drain_rule::evaluate_window(
            &crate::drain_rule::DrainInput {
                window_index: index,
                kind,
                status: STATUS_PARTIAL,
                from_source_id: inputs[from].source_id,
                to_source_id: inputs[to].source_id,
                window_start_us: inputs[from].dumpstate_utc_us,
                duration_realtime_msec,
                entries: &[],
            },
            drain,
        );
        (
            None,
            None,
            Some(PowerWindowSkipped {
                reason_code: STATUS_PARTIAL.to_string(),
                detail: "端点快照无 pwi uid 数据（无 per-app 耗电估算），窗不可归因，不猜 0"
                    .to_string(),
            }),
            STATUS_PARTIAL.to_string(),
        )
    } else {
        // 冻结 replica 逐实体；uid 升序确定性求和序（power_use 先例）。
        let mut entries: Vec<(u32, String, f64)> = union
            .iter()
            .map(|(e, (l, ee))| {
                let (uid, _, _) = entity_uid(e);
                (uid, e.clone(), subtract_uid(*l, *ee))
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let sum: f64 = entries.iter().map(|(_, _, v)| *v).sum();
        // packages＝later 快照 checkin.uid join（delta 身份取 later）。
        let pkgs = packages_by_uid(inputs[to].raw);
        let mut ranked = entries.clone();
        ranked.sort_by(|a, b| {
            b.2.partial_cmp(&a.2)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });
        let apps: Vec<PowerWindowApp> = ranked
            .iter()
            .take(top_n as usize)
            .enumerate()
            .map(|(i, (uid, e, v))| {
                let (_, a, u) = entity_uid(e);
                PowerWindowApp {
                    rank: (i + 1) as u32,
                    entity_key: e.clone(),
                    uid: *uid,
                    packages: pkgs
                        .get(&(a, u))
                        .map(|set| set.iter().cloned().collect())
                        .unwrap_or_default(),
                    consumed_power_mah: *v,
                    rate_mah_per_hour: rate_mah_per_hour(*v, duration_realtime_msec),
                    // P58：桶字段仅 total.apps 幸存行由 attach_bucket_values 填充；
                    // 窗行 None 不序列化（窗面字节零漂移）。
                    bucket_values: None,
                    bucket_conservation: None,
                    bucket_unattributable_reason: None,
                }
            })
            .collect();
        // P65：相邻 ok 窗 drain 评估（Top 截断前全 union entries；total 构造性排除）。
        crate::drain_rule::evaluate_window(
            &crate::drain_rule::DrainInput {
                window_index: index,
                kind,
                status: STATUS_OK,
                from_source_id: inputs[from].source_id,
                to_source_id: inputs[to].source_id,
                window_start_us: inputs[from].dumpstate_utc_us,
                duration_realtime_msec,
                entries: &entries,
            },
            drain,
        );
        (Some(apps), Some(sum), None, STATUS_OK.to_string())
    };
    PowerWindow {
        index,
        kind: kind.to_string(),
        from_snapshot: from as u32,
        to_snapshot: to as u32,
        from_source_id: inputs[from].source_id.to_string(),
        to_source_id: inputs[to].source_id.to_string(),
        from_dumpstate_utc_us: inputs[from].dumpstate_utc_us,
        to_dumpstate_utc_us: inputs[to].dumpstate_utc_us,
        duration_realtime_msec,
        description: WINDOW_DESCRIPTION.to_string(),
        status,
        app_count,
        apps,
        app_power_sum,
        skipped,
    }
}

/// 小时率派生（P57；realtime 口径，owner 决策 2026-11-22 #7）：
/// consumed ÷（duration_ms/3_600_000）；窗长 None/≤0 → None（不猜 0，除零/负时间无定义）。
/// 全精度 f64 不舍入；负值＝重分摊忠实负率；抑制 0.0 → 0.0 率。
pub(crate) fn rate_mah_per_hour(consumed: f64, duration_ms: Option<i64>) -> Option<f64> {
    match duration_ms {
        Some(d) if d > 0 => Some(consumed / (d as f64 / 3_600_000.0)),
        _ => None,
    }
}

/// P58/57B：桶域（P41 build_buckets 同口径：含端点＋div_euclid＋lo==hi 退化 1 桶）。
///
/// 不可归因防御（infallible 面，P43b 零新错误码约束）：任一 dumpstate 缺失或 i64
/// 溢出时返回空桶列（不猜时间；P41 Result 面 InputCorrupt 语义在本面登记为差异，
/// PLAN D1 修订 1）。
fn build_bucket_domain(snapshots: &[PowerWindowSnapshot]) -> Vec<PowerWindowBucket> {
    let times: Vec<i64> = match snapshots
        .iter()
        .map(|s| s.dumpstate_utc_us)
        .collect::<Option<Vec<_>>>()
    {
        Some(t) => t,
        None => return Vec::new(),
    };
    if times.is_empty() {
        return Vec::new();
    }
    let (a, b) = (times[0], times[times.len() - 1]);
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let h = POWER_WINDOW_BUCKET_US;
    let first = lo.div_euclid(h);
    let n = match hi
        .div_euclid(h)
        .checked_sub(first)
        .and_then(|d| d.checked_add(1))
    {
        Some(n) if n > 0 => n as usize,
        _ => return Vec::new(),
    };
    let mut buckets: Vec<PowerWindowBucket> = Vec::with_capacity(n);
    for k in 0..n {
        let from_us = match first.checked_add(k as i64).and_then(|v| v.checked_mul(h)) {
            Some(v) => v,
            None => return Vec::new(),
        };
        let to_us = match from_us.checked_add(h) {
            Some(v) => v,
            None => return Vec::new(),
        };
        buckets.push(PowerWindowBucket {
            index: k as u32,
            from_us,
            to_us,
            window_indices: Vec::new(),
        });
    }
    buckets
}

/// P58/57B：窗放置（仅相邻窗；total_delta 不放置——聚合面放置即双计，D2；
/// 整窗放置窗起点桶，不拆分/不插值；window_indices 升序溯源，每窗恰放置一次）。
fn place_windows(buckets: &mut [PowerWindowBucket], windows: &[PowerWindow]) {
    if buckets.is_empty() {
        return;
    }
    let h = POWER_WINDOW_BUCKET_US;
    let first = buckets[0].from_us.div_euclid(h);
    for w in windows {
        if w.kind != KIND_ADJACENT {
            continue;
        }
        let from = match w.from_dumpstate_utc_us {
            Some(v) => v,
            None => continue,
        };
        let k = from.div_euclid(h) - first;
        if k < 0 || k as usize >= buckets.len() {
            continue; // 防御：桶域覆盖全部快照时结构上不可达。
        }
        buckets[k as usize].window_indices.push(w.index);
    }
    for b in buckets.iter_mut() {
        b.window_indices.sort_unstable();
    }
}

/// P58/57B：Top 后分桶（D6）：仅 total.apps 幸存行计桶值（P41 同口径）。
/// null 语义 P41 移植：空桶 Some(0.0)；放置窗 PARTIAL_DATA 或 app 缺该窗记录→该桶 None
/// ＋reason PARTIAL_DATA（零新码）；任一相邻窗 null→bucket_conservation None。
/// 守恒＝Σ桶值 vs total consumed，容差 0.005×(W+1)（W＝相邻窗数；抑制非线性＋f64 噪声）。
fn attach_bucket_values(
    total: &mut PowerWindow,
    windows: &[PowerWindow],
    buckets: &[PowerWindowBucket],
    window_count: usize,
) {
    let apps = match total.apps.as_mut() {
        Some(a) => a,
        None => return,
    };
    if buckets.is_empty() {
        return; // D7：桶域不可建立→app 桶字段 None（不猜时间）。
    }
    let tolerance = POWER_WINDOW_FLOAT_TOLERANCE_STEP * (window_count as f64 + 1.0);
    for app in apps.iter_mut() {
        let mut vals: Vec<Option<f64>> = Vec::with_capacity(buckets.len());
        for b in buckets {
            if b.window_indices.is_empty() {
                vals.push(Some(0.0)); // 空桶＝空集和（P41）。
                continue;
            }
            let mut sum = 0.0;
            let mut complete = true;
            for &wi in &b.window_indices {
                let w = &windows[wi as usize];
                let found = w
                    .apps
                    .as_ref()
                    .and_then(|rows| rows.iter().find(|r| r.entity_key == app.entity_key));
                match found {
                    Some(r) => sum += r.consumed_power_mah,
                    None => {
                        complete = false;
                        break;
                    }
                }
            }
            vals.push(if complete { Some(sum) } else { None });
        }
        let incomplete = vals.iter().any(|v| v.is_none());
        app.bucket_unattributable_reason = if incomplete {
            Some(STATUS_PARTIAL.to_string())
        } else {
            None
        };
        app.bucket_conservation = if incomplete {
            None
        } else {
            let sum: f64 = vals.iter().map(|v| v.unwrap()).sum();
            let diff = (sum - app.consumed_power_mah).abs();
            Some(PowerWindowBucketConservation {
                sum,
                diff,
                tolerance,
                pass: diff <= tolerance,
            })
        };
        app.bucket_values = Some(vals);
    }
}

/// 构建时窗 per-app mAh 矩阵（N≥2 时间序快照；CLI 编排负责门与排序）。
///
/// - 窗＝相邻对 (s_i→s_{i+1})（W=N−1）＋全程 (s1→sN)；每窗 Top-N＋全程 Top-N 同表。
/// - per-uid＝冻结 subtract_entry replica（未舍入 diff＋round2 抑制门／later-only 原值／
///   earlier-only 负值／unchanged 0.0 显式）。
/// - 端点快照无 pwi uid 数据→涉该快照窗 apps null＋PARTIAL_DATA（全程仅依赖首末）。
/// - app_power_sum＝截断前全量和（uid 升序）；packages 取 later 快照 join。
/// - identity_mode＝CLI 身份门判定结果（device_id/fingerprint_fallback；模块不做门）。
/// - P58/57B：小时桶加性面（bucketing/buckets＋total.apps 桶字段；仅相邻窗放置；
///   Top 后分桶；窗行不携桶字段→窗面字节零漂移）。
pub fn build_power_window(
    inputs: &[PowerWindowInput<'_>],
    top_n: u32,
    identity_mode: &str,
) -> PowerWindowReport {
    assert!(inputs.len() >= 2, "power-window 需要 N≥2 快照（CLI 门）");
    let data: Vec<SnapshotData> = inputs.iter().map(|s| snapshot_data(s.raw)).collect();
    let snapshots: Vec<PowerWindowSnapshot> = inputs
        .iter()
        .enumerate()
        .map(|(i, s)| PowerWindowSnapshot {
            index: i as u32,
            source_id: s.source_id.to_string(),
            dumpstate_utc_us: s.dumpstate_utc_us,
            total_realtime_msec: data[i].total_realtime_msec,
            report_version: s.report_version,
            has_pwi_uid: !data[i].sums.is_empty(),
            skipped_power_rows: data[i].skipped_power_rows,
            device_id: s.device_id.map(|d| d.to_string()),
            build_fingerprint: s.build_fingerprint.map(|f| f.to_string()),
            model_audit: Some(data[i].model_audit.clone()),
        })
        .collect();
    let n = inputs.len();
    let w = n - 1;
    // P65：drain 跨窗累加器（相邻窗评估；total 构造性排除；finalize 排序＋confidence）。
    let mut drain_state = crate::drain_rule::DrainState::default();
    let mut windows: Vec<PowerWindow> = Vec::with_capacity(w);
    for i in 0..w {
        windows.push(build_window(
            i as u32,
            KIND_ADJACENT,
            i,
            i + 1,
            inputs,
            &data,
            top_n,
            &mut drain_state,
        ));
    }
    let mut total = build_window(
        w as u32,
        KIND_TOTAL,
        0,
        n - 1,
        inputs,
        &data,
        top_n,
        &mut drain_state,
    );
    let drain = crate::drain_rule::finalize(drain_state);
    // P58/57B：小时桶（P41 语义移植；仅相邻窗放置；Top 后分桶；桶域不可建立→空列）。
    let mut buckets = build_bucket_domain(&snapshots);
    place_windows(&mut buckets, &windows);
    attach_bucket_values(&mut total, &windows, &buckets, w);
    let bucketing = PowerWindowBucketing {
        kind: BUCKET_KIND.to_string(),
        bucket_us: POWER_WINDOW_BUCKET_US,
        alignment: BUCKET_ALIGNMENT.to_string(),
        placement: BUCKET_PLACEMENT.to_string(),
    };
    PowerWindowReport {
        schema_version: POWER_WINDOW_SCHEMA_VERSION.to_string(),
        nature: NATURE.to_string(),
        model: MODEL.to_string(),
        identity_mode: identity_mode.to_string(),
        description: WINDOW_DESCRIPTION.to_string(),
        top_n,
        snapshot_count: n as u64,
        window_count: w as u64,
        snapshots,
        windows,
        total,
        bucketing,
        buckets,
        drain,
    }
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

    fn pwi(entity: &str, power: RecordValue) -> StandardRecord {
        rec(
            "checkin.pwi",
            entity,
            vec![
                ("name", RecordValue::Str("uid".to_string())),
                ("computed_power_mah", power),
            ],
        )
    }

    fn uid_rec(app: i64, user: i64, pkg: &str) -> StandardRecord {
        rec(
            "checkin.uid",
            &format!("package|{pkg}|{user}"),
            vec![
                ("uid", i(user * 100000 + app)),
                ("app_id", i(app)),
                ("user_id", i(user)),
                ("package", RecordValue::Str(pkg.to_string())),
            ],
        )
    }

    fn bt(total_realtime: i64) -> StandardRecord {
        rec(
            "checkin.bt",
            "",
            vec![
                ("total_realtime_msec", i(total_realtime)),
                ("start_clock_time_msec", i(1411399763148)),
            ],
        )
    }

    fn input<'a>(
        raw: &'a [StandardRecord],
        source_id: &'a str,
        us: Option<i64>,
    ) -> PowerWindowInput<'a> {
        PowerWindowInput {
            raw,
            source_id,
            dumpstate_utc_us: us,
            report_version: Some(21),
            device_id: Some("123456789012345"),
            build_fingerprint: Some(
                "google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys",
            ),
        }
    }

    #[test]
    fn round2_half_away_from_zero_replica() {
        assert_eq!(round_to_two_decimal(0.004), 0.0);
        assert_eq!(round_to_two_decimal(-0.004), 0.0);
        assert_eq!(round_to_two_decimal(0.005), 0.01);
        assert_eq!(round_to_two_decimal(-0.005), -0.01);
        assert_eq!(round_to_two_decimal(14.996), 15.0);
        assert_eq!(round_to_two_decimal(2.675), 2.68);
    }

    #[test]
    fn rate_derivation_realtime_basis() {
        // P57：realtime 口径（owner 决策）；全精度不舍入；None/≤0 → None 不猜 0。
        assert_eq!(
            rate_mah_per_hour(212.759147, Some(3_004_087)),
            Some(212.759147 / (3_004_087.0 / 3_600_000.0))
        );
        assert_eq!(rate_mah_per_hour(1.0, Some(3_600_000)), Some(1.0));
        assert_eq!(rate_mah_per_hour(-7.25, Some(3_600_000)), Some(-7.25));
        assert_eq!(rate_mah_per_hour(0.0, Some(3_600_000)), Some(0.0));
        assert_eq!(
            rate_mah_per_hour(0.0000489, Some(3_600_000)),
            Some(0.0000489)
        );
        assert_eq!(rate_mah_per_hour(5.0, None), None);
        assert_eq!(rate_mah_per_hour(5.0, Some(0)), None);
        assert_eq!(rate_mah_per_hour(5.0, Some(-1000)), None);
    }

    #[test]
    fn rate_in_report_realtime_and_zero_duration_null() {
        // P57：报告级 rate＝consumed÷（realtime 窗长小时数）；负值/抑制忠实；窗长 0 → null。
        let s1 = vec![
            pwi("uid|10001|0", f(12.5)),
            pwi("uid|10002|0", f(30.0)),
            pwi("uid|10003|0", f(7.25)),
            uid_rec(10001, 0, "com.example.alpha"),
            bt(3600000),
        ];
        let s2 = vec![
            pwi("uid|10001|0", f(20.5)),
            pwi("uid|10002|0", f(30.004)),
            uid_rec(10002, 0, "com.example.beta"),
            bt(7200000),
        ];
        let inputs = [
            input(&s1, "a", Some(1432807200000000)),
            input(&s2, "b", Some(1432810800000000)),
        ];
        let rep = build_power_window(&inputs, 10, "device_id");
        let w = &rep.windows[0];
        assert_eq!(w.duration_realtime_msec, Some(3600000));
        for a in w.apps.as_ref().unwrap() {
            assert_eq!(
                a.rate_mah_per_hour,
                Some(a.consumed_power_mah / (3600000.0 / 3_600_000.0)),
                "1h 窗 rate==consumed（含负值 gamma -7.25／抑制 beta 0.0）"
            );
        }
        assert_eq!(rep.total.duration_realtime_msec, Some(3600000));
        // 窗长 0（bt tr 相同）→ rate null；consumed 语义零改动。
        let z1 = vec![pwi("uid|10001|0", f(12.5)), bt(0)];
        let z2 = vec![pwi("uid|10001|0", f(20.5)), bt(0)];
        let zi = [
            input(&z1, "a", Some(1432807200000000)),
            input(&z2, "b", Some(1432810800000000)),
        ];
        let zr = build_power_window(&zi, 10, "device_id");
        assert_eq!(zr.windows[0].duration_realtime_msec, Some(0));
        for a in zr.windows[0].apps.as_ref().unwrap() {
            assert_eq!(a.rate_mah_per_hour, None);
            assert_eq!(a.consumed_power_mah, 8.0);
        }
    }

    // P58/57B：小时桶（P41 语义移植）。基准时刻＝UTC 整点（398000×H）。
    const BUCKET_BASE_US: i64 = 1_432_800_000_000_000;
    const H_US: i64 = 3_600_000_000;

    #[test]
    fn bucket_domain_placement_values_and_conservation() {
        let s1 = vec![
            pwi("uid|10001|0", f(12.5)),
            pwi("uid|10002|0", f(30.0)),
            pwi("uid|10003|0", f(7.25)),
            bt(3600000),
        ];
        let s2 = vec![
            pwi("uid|10001|0", f(20.5)),
            pwi("uid|10002|0", f(30.004)),
            bt(7200000),
        ];
        let s3 = vec![
            pwi("uid|10001|0", f(25.0)),
            pwi("uid|10002|0", f(31.0)),
            pwi("uid|10003|0", f(7.25)),
            bt(10800000),
        ];
        let inputs = [
            input(&s1, "a", Some(BUCKET_BASE_US + 600_000_000)),
            input(&s2, "b", Some(BUCKET_BASE_US + H_US + 600_000_000)),
            input(&s3, "c", Some(BUCKET_BASE_US + 2 * H_US + 600_000_000)),
        ];
        let rep = build_power_window(&inputs, 10, "device_id");
        assert_eq!(rep.bucketing.kind, "fixed_hour");
        assert_eq!(rep.bucketing.bucket_us, H_US);
        assert_eq!(rep.bucketing.alignment, "utc_epoch");
        assert_eq!(rep.bucketing.placement, "window_start");
        // 桶域含端点：08:10→10:10 覆盖 3 桶；末桶空（无窗起点落入）。
        assert_eq!(rep.buckets.len(), 3);
        assert_eq!(rep.buckets[0].from_us, BUCKET_BASE_US);
        assert_eq!(rep.buckets[2].to_us, BUCKET_BASE_US + 3 * H_US);
        let wi: Vec<Vec<u32>> = rep
            .buckets
            .iter()
            .map(|b| b.window_indices.clone())
            .collect();
        assert_eq!(
            wi,
            vec![vec![0], vec![1], vec![]],
            "仅相邻窗放置，total 不放置"
        );
        let apps = rep.total.apps.as_ref().unwrap();
        let alpha = apps.iter().find(|a| a.entity_key == "uid|10001|0").unwrap();
        assert_eq!(
            alpha.bucket_values,
            Some(vec![Some(8.0), Some(4.5), Some(0.0)])
        );
        let ac = alpha.bucket_conservation.as_ref().unwrap();
        assert_eq!(ac.sum, 12.5);
        assert_eq!(ac.diff, 0.0);
        assert_eq!(ac.tolerance, 0.005 * 3.0);
        assert!(ac.pass);
        assert_eq!(alpha.bucket_unattributable_reason, None);
        // beta：抑制门使 Σ桶值 ≠ total 1.0（非平凡守恒，diff≈0.004 ≤ 0.015；
        // 31.0−30.004 与字面量 0.996 有 1 ULP 差，逐元素同式断言，P50 教训）。
        let beta = apps.iter().find(|a| a.entity_key == "uid|10002|0").unwrap();
        let bv = beta.bucket_values.as_ref().unwrap();
        assert_eq!(bv[0], Some(0.0));
        assert_eq!(bv[1], Some(31.0 - 30.004));
        assert_eq!(bv[2], Some(0.0));
        let bc = beta.bucket_conservation.as_ref().unwrap();
        assert!((bc.diff - 0.004).abs() < 1e-9 && bc.pass);
        // gamma：earlier-only 负值＋later-only 原值＋空桶 0.0。
        let gamma = apps.iter().find(|a| a.entity_key == "uid|10003|0").unwrap();
        assert_eq!(
            gamma.bucket_values,
            Some(vec![Some(-7.25), Some(7.25), Some(0.0)])
        );
        assert!(gamma.bucket_conservation.as_ref().unwrap().pass);
        // 窗行不携桶字段（窗面字节零漂移前提）。
        for w in &rep.windows {
            for a in w.apps.as_ref().unwrap() {
                assert_eq!(a.bucket_values, None);
                assert_eq!(a.bucket_conservation, None);
                assert_eq!(a.bucket_unattributable_reason, None);
            }
        }
    }

    #[test]
    fn bucket_null_propagation_middle_absent_and_partial_window() {
        // 4 快照：alpha 仅 s1/s4 有记录→中间窗 w1 无 alpha→其桶 null（P41 移植）。
        let s1 = vec![
            pwi("uid|10001|0", f(10.0)),
            pwi("uid|10002|0", f(1.0)),
            bt(0),
        ];
        let s2 = vec![pwi("uid|10002|0", f(2.0)), bt(3600000)];
        let s3 = vec![pwi("uid|10002|0", f(3.0)), bt(7200000)];
        let s4 = vec![
            pwi("uid|10001|0", f(20.0)),
            pwi("uid|10002|0", f(4.0)),
            bt(10800000),
        ];
        let inputs = [
            input(&s1, "a", Some(BUCKET_BASE_US + 600_000_000)),
            input(&s2, "b", Some(BUCKET_BASE_US + H_US + 600_000_000)),
            input(&s3, "c", Some(BUCKET_BASE_US + 2 * H_US + 600_000_000)),
            input(&s4, "d", Some(BUCKET_BASE_US + 3 * H_US + 600_000_000)),
        ];
        let rep = build_power_window(&inputs, 10, "device_id");
        assert_eq!(rep.buckets.len(), 4);
        let apps = rep.total.apps.as_ref().unwrap();
        let alpha = apps.iter().find(|a| a.entity_key == "uid|10001|0").unwrap();
        assert_eq!(
            alpha.bucket_values,
            Some(vec![Some(-10.0), None, Some(20.0), Some(0.0)])
        );
        assert_eq!(
            alpha.bucket_unattributable_reason,
            Some("PARTIAL_DATA".to_string())
        );
        assert_eq!(alpha.bucket_conservation, None);
        let beta = apps.iter().find(|a| a.entity_key == "uid|10002|0").unwrap();
        assert_eq!(
            beta.bucket_values,
            Some(vec![Some(1.0), Some(1.0), Some(1.0), Some(0.0)])
        );
        assert!(beta.bucket_conservation.as_ref().unwrap().pass);
        // PARTIAL_DATA 窗（s2 无 pwi）→放置桶 null；total（s1→s3）ok。
        let np = vec![bt(3600000)];
        let p1 = vec![pwi("uid|10001|0", f(10.0)), bt(0)];
        let p3 = vec![pwi("uid|10001|0", f(20.0)), bt(7200000)];
        let pi = [
            input(&p1, "a", Some(BUCKET_BASE_US + 600_000_000)),
            input(&np, "b", Some(BUCKET_BASE_US + H_US + 600_000_000)),
            input(&p3, "c", Some(BUCKET_BASE_US + 2 * H_US + 600_000_000)),
        ];
        let pr = build_power_window(&pi, 10, "device_id");
        assert_eq!(pr.windows[0].status, "PARTIAL_DATA");
        assert_eq!(pr.total.status, "ok");
        let pa = &pr.total.apps.as_ref().unwrap()[0];
        assert_eq!(pa.bucket_values, Some(vec![None, None, Some(0.0)]));
        assert_eq!(
            pa.bucket_unattributable_reason,
            Some("PARTIAL_DATA".to_string())
        );
        assert_eq!(pa.bucket_conservation, None);
    }

    #[test]
    fn bucket_top_after_empty_domain_degenerate_and_serialization() {
        let s1 = vec![
            pwi("uid|10001|0", f(12.5)),
            pwi("uid|10002|0", f(30.0)),
            pwi("uid|10003|0", f(7.25)),
            bt(3600000),
        ];
        let s2 = vec![
            pwi("uid|10001|0", f(20.5)),
            pwi("uid|10002|0", f(31.0)),
            pwi("uid|10003|0", f(9.0)),
            bt(7200000),
        ];
        // Top 后分桶：top 2 → 仅幸存 2 行携桶值。
        let inputs = [
            input(&s1, "a", Some(BUCKET_BASE_US + 600_000_000)),
            input(&s2, "b", Some(BUCKET_BASE_US + H_US + 600_000_000)),
        ];
        let rep = build_power_window(&inputs, 2, "device_id");
        assert_eq!(rep.total.apps.as_ref().unwrap().len(), 2);
        for a in rep.total.apps.as_ref().unwrap() {
            assert!(a.bucket_values.is_some());
        }
        // dumpstate 缺失→桶域不可建立：buckets 空＋bucketing 仍自描述＋app 桶字段 None。
        let ni = [input(&s1, "a", None), input(&s2, "b", Some(BUCKET_BASE_US))];
        let nr = build_power_window(&ni, 10, "device_id");
        assert!(nr.buckets.is_empty());
        assert_eq!(nr.bucketing.kind, "fixed_hour");
        for a in nr.total.apps.as_ref().unwrap() {
            assert_eq!(a.bucket_values, None);
        }
        // 退化 lo==hi（同小时两快照）→1 桶，窗放置其中。
        let di = [
            input(&s1, "a", Some(BUCKET_BASE_US + 600_000_000)),
            input(&s2, "b", Some(BUCKET_BASE_US + 1_200_000_000)),
        ];
        let dr = build_power_window(&di, 10, "device_id");
        assert_eq!(dr.buckets.len(), 1);
        assert_eq!(dr.buckets[0].window_indices, vec![0]);
        // 序列化：窗行（桶字段 None）无 bucket_ 键；total 行（Some）携键。
        let wrow = &dr.windows[0].apps.as_ref().unwrap()[0];
        let js = serde_json::to_string(wrow).unwrap();
        assert!(!js.contains("bucket_"), "窗面字节零漂移：{js}");
        let trow = &dr.total.apps.as_ref().unwrap()[0];
        let ts = serde_json::to_string(trow).unwrap();
        assert!(ts.contains("\"bucket_values\":[8.0]"));
        assert!(ts.contains("\"bucket_conservation\":"));
        assert!(
            !ts.contains("bucket_unattributable_reason"),
            "ok→None 不序列化"
        );
    }

    #[test]
    fn subtract_uid_five_states() {
        // both：未舍入 diff（registry:3633）。
        assert_eq!(subtract_uid(Some(45.0), Some(30.004)), 45.0 - 30.004);
        // 抑制门：round2(diff)==0 → 0.0 显式。
        assert_eq!(subtract_uid(Some(30.004), Some(30.0)), 0.0);
        assert_eq!(subtract_uid(Some(6.0), Some(6.0)), 0.0);
        // later-only：原值不舍入。
        assert_eq!(subtract_uid(Some(3.5), None), 3.5);
        assert_eq!(subtract_uid(Some(9.12345), None), 9.12345);
        // earlier-only：负值保留（未舍入）。
        assert_eq!(subtract_uid(None, Some(7.25)), -7.25);
        assert_eq!(subtract_uid(None, Some(0.004)), 0.0);
        // 负窗（both later<earlier）。
        assert_eq!(subtract_uid(Some(18.0), Some(20.5)), -2.5);
    }

    #[test]
    fn matrix_five_states_conservation_and_top() {
        // 预演向量（R2）：alpha 15→20.5→18；beta 30→30.004→45；gamma 7.25→缺→9；
        // uid0 5→6→6；delta 缺→3.5→4。
        let s1 = vec![
            pwi("uid|10001|0", f(12.5)),
            pwi("uid|10001|0", f(2.5)),
            pwi("uid|10002|0", f(30.0)),
            pwi("uid|10003|0", f(7.25)),
            pwi("", f(5.0)),
            uid_rec(10001, 0, "com.example.alpha"),
            bt(3600000),
        ];
        let s2 = vec![
            pwi("uid|10001|0", f(20.5)),
            pwi("uid|10002|0", f(30.004)),
            pwi("", f(6.0)),
            pwi("uid|10004|0", f(3.5)),
            uid_rec(10004, 0, "com.example.delta"),
            bt(7200000),
        ];
        let s3 = vec![
            pwi("uid|10001|0", f(18.0)),
            pwi("uid|10002|0", f(45.0)),
            pwi("uid|10003|0", f(9.0)),
            pwi("", f(6.0)),
            pwi("uid|10004|0", f(4.0)),
            uid_rec(10003, 0, "com.example.gamma"),
            bt(10800000),
        ];
        let inputs = [
            input(&s1, "a", Some(1432807200000000)),
            input(&s2, "b", Some(1432810800000000)),
            input(&s3, "c", Some(1432814400000000)),
        ];
        let rep = build_power_window(&inputs, 10, "device_id");
        assert_eq!(rep.schema_version, "power-window/v1");
        assert_eq!(rep.nature, "estimated");
        assert_eq!(rep.snapshot_count, 3);
        assert_eq!(rep.window_count, 2);
        assert_eq!(rep.windows.len(), 2);
        assert_eq!(rep.total.index, 2);
        assert_eq!(rep.total.kind, "total_delta");
        assert_eq!(rep.windows[0].duration_realtime_msec, Some(3600000));
        assert_eq!(rep.total.duration_realtime_msec, Some(7200000));
        let val = |w: &PowerWindow, key: &str| -> f64 {
            w.apps
                .as_ref()
                .unwrap()
                .iter()
                .find(|a| a.entity_key == key)
                .map(|a| a.consumed_power_mah)
                .unwrap_or_else(|| panic!("entity {key} 必须在榜（top 10 全量）"))
        };
        let w1 = &rep.windows[0];
        let w2 = &rep.windows[1];
        let tot = &rep.total;
        // w1：both 5.5／抑制 0／earlier-only −7.25／uid0 1／later-only 3.5。
        assert!((val(w1, "uid|10001|0") - 5.5).abs() < 1e-12);
        assert_eq!(val(w1, "uid|10002|0"), 0.0);
        assert!((val(w1, "uid|10003|0") - -7.25).abs() < 1e-12);
        assert!((val(w1, "") - 1.0).abs() < 1e-12);
        assert!((val(w1, "uid|10004|0") - 3.5).abs() < 1e-12);
        // w2：负窗 −2.5／未舍入 14.996／later-only 9／抑制 0／both 0.5。
        assert!((val(w2, "uid|10001|0") - -2.5).abs() < 1e-12);
        assert!((val(w2, "uid|10002|0") - (45.0 - 30.004)).abs() < 1e-12);
        assert!((val(w2, "uid|10003|0") - 9.0).abs() < 1e-12);
        assert_eq!(val(w2, ""), 0.0);
        assert!((val(w2, "uid|10004|0") - 0.5).abs() < 1e-12);
        // total：3／15／1.75／1／4（later-only 原值）。
        assert!((val(tot, "uid|10001|0") - 3.0).abs() < 1e-12);
        assert!((val(tot, "uid|10002|0") - 15.0).abs() < 1e-12);
        assert!((val(tot, "uid|10003|0") - 1.75).abs() < 1e-12);
        assert!((val(tot, "") - 1.0).abs() < 1e-12);
        assert!((val(tot, "uid|10004|0") - 4.0).abs() < 1e-12);
        // 守恒（L1 界 0.005×(W+1)=0.015；beta 抑制偏差 0.004 非平凡）。
        for key in [
            "uid|10001|0",
            "uid|10002|0",
            "uid|10003|0",
            "",
            "uid|10004|0",
        ] {
            let s = val(w1, key) + val(w2, key);
            assert!(
                (s - val(tot, key)).abs() <= 0.005 * 3.0 + 1e-12,
                "conservation {key}: {s} vs {}",
                val(tot, key)
            );
        }
        // app_power_sum＝截断前全量和（uid 升序）；w1 Σ=2.75。
        assert!((w1.app_power_sum.unwrap() - 2.75).abs() < 1e-9);
        assert!((tot.app_power_sum.unwrap() - 24.75).abs() < 1e-9);
        // Top 序：w2 consumed 降序（beta 14.996 > gamma 9 > delta 0.5 > uid0 0 > alpha −2.5）。
        let order: Vec<&str> = w2
            .apps
            .as_ref()
            .unwrap()
            .iter()
            .map(|a| a.entity_key.as_str())
            .collect();
        assert_eq!(
            order,
            vec![
                "uid|10002|0",
                "uid|10003|0",
                "uid|10004|0",
                "",
                "uid|10001|0"
            ]
        );
        // packages＝later 快照 join（w1 delta 包名来自 s2；total gamma 来自 s3）。
        let delta_app = w1
            .apps
            .as_ref()
            .unwrap()
            .iter()
            .find(|a| a.uid == 10004)
            .unwrap();
        assert_eq!(delta_app.packages, vec!["com.example.delta"]);
        let gamma_tot = tot
            .apps
            .as_ref()
            .unwrap()
            .iter()
            .find(|a| a.uid == 10003)
            .unwrap();
        assert_eq!(gamma_tot.packages, vec!["com.example.gamma"]);
        // 负窗注解＋nature/model 自描述。
        assert!(w2.description.contains("重分摊"));
        assert!(w2.description.contains("q(a)+q(b)"));
        assert!(rep.description.contains("smear"));
    }

    #[test]
    fn top_truncation_keeps_full_sum_and_count() {
        let s1 = vec![
            pwi("uid|10001|0", f(1.0)),
            pwi("uid|10002|0", f(2.0)),
            bt(1000),
        ];
        let s2 = vec![
            pwi("uid|10001|0", f(4.0)),
            pwi("uid|10002|0", f(6.0)),
            bt(2000),
        ];
        let inputs = [input(&s1, "a", Some(1)), input(&s2, "b", Some(2))];
        let rep = build_power_window(&inputs, 1, "device_id");
        let w = &rep.windows[0];
        assert_eq!(w.apps.as_ref().unwrap().len(), 1);
        assert_eq!(w.apps.as_ref().unwrap()[0].uid, 10002);
        assert_eq!(w.app_count, 2);
        assert!((w.app_power_sum.unwrap() - 7.0).abs() < 1e-12);
    }

    #[test]
    fn partial_data_null_window_not_zero_guess() {
        // s2 无 pwi uid 行 → w1/w2 null＋PARTIAL_DATA；total（s1→s3）仍可归因。
        let s1 = vec![pwi("uid|10001|0", f(10.0)), bt(1000)];
        let s2 = vec![bt(2000)];
        let s3 = vec![pwi("uid|10001|0", f(15.0)), bt(3000)];
        let inputs = [
            input(&s1, "a", Some(1)),
            input(&s2, "b", Some(2)),
            input(&s3, "c", Some(3)),
        ];
        let rep = build_power_window(&inputs, 10, "device_id");
        assert!(!rep.snapshots[1].has_pwi_uid);
        for w in &rep.windows {
            assert_eq!(w.status, "PARTIAL_DATA");
            assert!(w.apps.is_none());
            assert!(w.app_power_sum.is_none());
            assert_eq!(w.skipped.as_ref().unwrap().reason_code, "PARTIAL_DATA");
        }
        assert_eq!(rep.total.status, "ok");
        assert!((rep.total.app_power_sum.unwrap() - 5.0).abs() < 1e-12);
    }

    #[test]
    fn non_finite_skip_count_and_uid0_shared_gid() {
        let s1 = vec![
            pwi("uid|10001|0", f(f64::NAN)),
            pwi("uid|10291|0", f(1.0)), // raw 50291 shared GID 归一（entity 层已归一）
            pwi("", f(2.0)),
            bt(1000),
        ];
        let s2 = vec![pwi("uid|10291|0", f(1.75)), pwi("", f(2.0)), bt(2000)];
        let inputs = [input(&s1, "a", Some(1)), input(&s2, "b", Some(2))];
        let rep = build_power_window(&inputs, 10, "device_id");
        assert_eq!(rep.snapshots[0].skipped_power_rows, 1);
        let w = &rep.windows[0];
        // uid0 unchanged 0.0 显式；shared GID 实体 delta 0.75。
        assert_eq!(val_of(w, ""), 0.0);
        assert!((val_of(w, "uid|10291|0") - 0.75).abs() < 1e-12);
        assert_eq!(w.app_count, 2);
    }

    fn val_of(w: &PowerWindow, key: &str) -> f64 {
        w.apps
            .as_ref()
            .unwrap()
            .iter()
            .find(|a| a.entity_key == key)
            .unwrap()
            .consumed_power_mah
    }

    #[test]
    fn determinism_input_order_within_module() {
        let s1 = vec![
            pwi("uid|10002|0", f(30.0)),
            pwi("uid|10001|0", f(15.0)),
            bt(1000),
        ];
        let s2 = vec![
            pwi("uid|10001|0", f(20.5)),
            pwi("uid|10002|0", f(45.0)),
            bt(2000),
        ];
        let a = build_power_window(
            &[input(&s1, "a", Some(1)), input(&s2, "b", Some(2))],
            10,
            "device_id",
        );
        let b = build_power_window(
            &[input(&s1, "a", Some(1)), input(&s2, "b", Some(2))],
            10,
            "device_id",
        );
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        // 同 entity 多行累加与行序无关（加法交换；f64 结合律噪声在容差内）。
        let s1b = vec![
            pwi("uid|10001|0", f(15.0)),
            pwi("uid|10002|0", f(30.0)),
            bt(1000),
        ];
        let c = build_power_window(
            &[input(&s1b, "a", Some(1)), input(&s2, "b", Some(2))],
            10,
            "device_id",
        );
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&c).unwrap()
        );
    }

    #[test]
    fn identity_fields_propagate_and_mode_passthrough() {
        let s1 = vec![pwi("uid|10001|0", f(1.0)), bt(1000)];
        let s2 = vec![pwi("uid|10001|0", f(2.0)), bt(2000)];
        let mut i1 = input(&s1, "a", Some(1));
        let mut i2 = input(&s2, "b", Some(2));
        i1.device_id = None;
        i2.device_id = None;
        let rep = build_power_window(&[i1, i2], 10, "fingerprint_fallback");
        assert_eq!(rep.identity_mode, "fingerprint_fallback");
        assert_eq!(rep.snapshots[0].device_id, None);
        assert!(rep.snapshots[0]
            .build_fingerprint
            .as_ref()
            .unwrap()
            .contains("hammerhead"));
        let rep2 = build_power_window(
            &[input(&s1, "a", Some(1)), input(&s2, "b", Some(2))],
            10,
            "device_id",
        );
        assert_eq!(rep2.identity_mode, "device_id");
        assert_eq!(
            rep2.snapshots[0].device_id.as_deref(),
            Some("123456789012345")
        );
    }

    #[test]
    fn missing_bt_duration_null() {
        let s1 = vec![pwi("uid|10001|0", f(1.0))];
        let s2 = vec![pwi("uid|10001|0", f(2.0)), bt(2000)];
        let rep = build_power_window(
            &[input(&s1, "a", None), input(&s2, "b", Some(2))],
            10,
            "device_id",
        );
        assert_eq!(rep.windows[0].duration_realtime_msec, None);
        assert_eq!(rep.snapshots[0].total_realtime_msec, None);
        assert_eq!(rep.snapshots[0].dumpstate_utc_us, None);
    }
}
