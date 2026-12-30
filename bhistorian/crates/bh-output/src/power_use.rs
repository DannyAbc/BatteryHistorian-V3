//! power-use/v1（P43a／B4 单快照 per-app 耗电排名，设计 `docs/b4-per-app-power-design-2026-11-16.md` §9）。
//!
//! 口径＝**extract 车道 raw pwi uid 行直消**（AOSP on-device per-uid 估算，
//! owner 已批 D1=A／D2=选项2／D4=全 uid 忠实／D5=额外列暂不消费）。
//!
//! 红线：
//! - **单快照＝自本次充电以来累计窗**（AOSP STATS_SINCE_CHARGED；checkin 不含
//!   since-unplugged 统计——四真机样本 i,pwi=0＋BatteryStats-v35.java:7587 实证）。
//!   排名**不是「最近」消耗**；window.description 显著自描述。时窗归因＝P43b
//!   （多快照 delta；负窗＝估算重分摊，须注解）。
//! - DataNature=Estimated（AOSP 功耗模型估算）：不与 Measured 求和、不冒充实测
//!   （ADR-D6）；Σapp≠设备总量（比例分摊域，无守恒断言）；app_power_sum 为
//!   与 power.use.app（APP 汇总）的 cross-check 不变量（P42 R1 精确实证）。
//! - **全 uid 忠实**（D4）：uid 0／系统消费者在列；isSystem 标记属后续批（D5）。
//! - 分组＝raw entity 忠实：uid 0→空键；shared GID 50000..=59999 归一
//!   10000..=19999（冻结 packageutils 语义，bh-domain/entity.rs，与 raw/投影层
//!   一致，非新假设）；同 entity 多行累加（冻结 Go checkin_parse.go:1660-1667）。
//! - 确定性：无当前时间/随机；全量和按 uid 升序求和；排名 consumed 降序＋
//!   entity_key 升序（attribution 先例）；packages 字典序。
//! - 既有面零改动：records/v1、bh-delta、attribution、既有 golden 不动
//!   （独立加性输出面；零新错误码/原因码，skipped 复用 INSUFFICIENT_SAMPLES）。

use std::collections::{BTreeMap, BTreeSet};

use bh_record::{RecordValue, StandardRecord};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 契约版本（power-use/v1）。
pub const POWER_USE_SCHEMA_VERSION: &str = "power-use/v1";
/// top-N 默认值。
pub const POWER_USE_TOP_DEFAULT: u32 = 10;
/// top-N 上限。
pub const POWER_USE_TOP_MAX: u32 = 100;
/// 数据性质（AOSP 功耗模型估算，非实测）。
const NATURE: &str = "estimated";
/// 估算模型标识（设备侧 BatteryStats/BatteryUsageStats 链）。
const MODEL: &str = "aosp-batterystats";
/// 观测窗类型（自本次充电以来累计）。
const WINDOW_KIND: &str = "since_charged";
/// 显著语义描述（防「最近消耗」误读，owner 时段讨论结论）。
const WINDOW_DESCRIPTION: &str =
    "自本次充电以来累计（AOSP STATS_SINCE_CHARGED），非最近/时窗消耗；时窗归因需多快照 delta";
/// 跳过原因码（复用登记码，零新码）。
const SKIP_REASON: &str = "INSUFFICIENT_SAMPLES";
/// 每用户 UID 范围（冻结 packageutils 口径，uid 还原用）。
const PER_USER_RANGE: u32 = 100_000;

/// 观测窗（单快照累计语义自描述）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerUseWindow {
    /// 窗类型（since_charged＝自本次充电以来累计）。
    pub kind: String,
    /// 显著语义描述（累计，非最近）。
    pub description: String,
    /// dumpstate 时间（UTC µs；缺失为 null）。
    pub dumpstate_utc_us: Option<i64>,
    /// bt total_realtime_msec（缺失为 null）。
    pub total_realtime_msec: Option<i64>,
    /// checkin report version（缺失为 null）。
    pub report_version: Option<i64>,
}

/// 单应用耗电行（全 uid 忠实，含系统消费者）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerUseApp {
    /// 名次（1 起；consumed 降序＋entity_key 升序）。
    pub rank: u32,
    /// raw 实体键（`uid|<app_id>|<user_id>`；uid 0 为空串）。
    pub entity_key: String,
    /// 归一 uid（app_id＋user_id×100000；uid 0＝0；shared GID 归一口径）。
    pub uid: u32,
    /// 包名（checkin.uid 按 (app_id,user_id) join，字典序；无匹配为空）。
    pub packages: Vec<String>,
    /// AOSP 模型估算消耗（mAh；Estimated，非实测；含比例分摊分量）。
    pub consumed_power_mah: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_power_mah: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proportional_smear_mah: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_system: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality_evidence: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<String>>,
}

/// 跳过登记（无 pwi uid 行→显式，不猜 0）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PowerUseSkipped {
    /// 登记原因码（复用 INSUFFICIENT_SAMPLES）。
    pub reason_code: String,
    /// 固定模板说明。
    pub detail: String,
}

/// power-use/v1 报告。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "power-use-v1",
    description = "bhistorian 单快照 per-app 耗电排名（power-use/v1，P43a/B4；AOSP on-device per-uid 估算 pwi uid 行直消，DataNature=Estimated 非实测；自本次充电以来累计，非最近消耗；全 uid 忠实排名，app_power_sum 为 Top 截断前全量和，与 power.use.app cross-check）"
)]
pub struct PowerUseReport {
    /// 报告版本，必须为 "power-use/v1"。
    #[schemars(schema_with = "power_use_version_schema")]
    pub schema_version: String,
    /// 数据性质（estimated＝AOSP 功耗模型估算，非实测）。
    pub nature: String,
    /// 估算模型标识。
    pub model: String,
    /// 观测窗（累计语义自描述）。
    pub window: PowerUseWindow,
    /// 来源身份（extract source_id）。
    pub source_id: String,
    /// 请求的 top-N。
    pub top_n: u32,
    /// 截断前 uid 实体总数。
    pub app_count: u64,
    /// Top-N 排名（consumed 降序＋entity_key 升序）。
    pub apps: Vec<PowerUseApp>,
    /// 截断前全量和（uid 升序确定性求和；与 power.use.app cross-check）。
    pub app_power_sum: f64,
    /// 功耗模型一致性、覆盖率和异常组件审计。
    pub model_audit: bh_checkin::power::PowerModelAudit,
    /// 跳过（无 pwi uid 行→显式登记，不猜 0）。
    pub skipped: Option<PowerUseSkipped>,
}

fn power_use_version_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(
            POWER_USE_SCHEMA_VERSION.to_string(),
        )]),
        metadata: Some(Box::new(Metadata {
            description: Some("报告版本，必须为 \"power-use/v1\"。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// raw 实体键 → (归一 uid, app_id, user_id)。空键＝uid 0；`uid|a|u` 解析。
/// pub(crate)：P43b power-window 复用（语义零改动）。
pub(crate) fn entity_uid(entity: &str) -> (u32, i64, i64) {
    if entity.is_empty() {
        return (0, 0, 0);
    }
    let mut parts = entity.split('|');
    let _tag = parts.next();
    let a: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let u: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (u * PER_USER_RANGE + a, a as i64, u as i64)
}

/// 记录功耗值（整数字素归一 Float，pws 先例；非有限/缺失→None 忠实跳过）。
/// pub(crate)：P43b power-window 复用（语义零改动）。
pub(crate) fn power_of(rec: &StandardRecord) -> Option<f64> {
    match rec.values.get("computed_power_mah") {
        Some(RecordValue::Float(f)) if f.is_finite() => Some(*f),
        Some(RecordValue::Int(i)) => Some(*i as f64),
        _ => None,
    }
}

/// pwi uid 行按 entity 累加（具名系统项不入 per-app 面；同 entity 多行累加，
/// 冻结 Go checkin_parse.go:1660-1667 语义）。pub(crate)：P43b power-window 复用
/// （自 build_power_use 步1 提取，语义零改动）。
pub(crate) fn pwi_uid_sums(raw: &[StandardRecord]) -> BTreeMap<String, f64> {
    let mut sums: BTreeMap<String, f64> = BTreeMap::new();
    for r in raw
        .iter()
        .filter(|r| r.order_key.metric_name == "checkin.pwi")
    {
        let is_uid = matches!(r.values.get("name"), Some(RecordValue::Str(s)) if s == "uid");
        if !is_uid {
            continue;
        }
        if let Some(p) = power_of(r) {
            *sums.entry(r.order_key.entity_key.0.clone()).or_insert(0.0) += p;
        }
    }
    sums
}

#[derive(Default)]
struct UidAggregate {
    power: f64,
    screen: f64,
    screen_seen: bool,
    smear: f64,
    smear_seen: bool,
    is_system: Option<bool>,
    warnings: std::collections::BTreeSet<String>,
}

fn finite_value(rec: &StandardRecord, key: &str) -> Option<f64> {
    match rec.values.get(key) {
        Some(RecordValue::Int(v)) => Some(*v as f64),
        Some(RecordValue::Float(v)) if v.is_finite() => Some(*v),
        _ => None,
    }
}

fn system_flag(rec: &StandardRecord) -> Option<bool> {
    match rec.values.get("is_system") {
        Some(RecordValue::Bool(v)) => Some(*v),
        Some(RecordValue::Int(v)) if *v == 0 || *v == 1 => Some(*v == 1),
        _ => None,
    }
}

fn pwi_uid_aggregates(
    raw: &[StandardRecord],
    audit: &bh_checkin::power::PowerModelAudit,
) -> BTreeMap<String, UidAggregate> {
    let mut out: BTreeMap<String, UidAggregate> = BTreeMap::new();
    let mut occurrences: BTreeMap<String, u64> = BTreeMap::new();
    for rec in raw
        .iter()
        .filter(|r| r.order_key.metric_name == "checkin.pwi")
        .filter(|r| matches!(r.values.get("name"), Some(RecordValue::Str(s)) if s == "uid"))
    {
        let entity = rec.order_key.entity_key.0.clone();
        let occurrence = occurrences.entry(entity.clone()).or_default();
        let current_occurrence = *occurrence;
        *occurrence += 1;
        let entry = out.entry(entity).or_default();
        if let Some(power) = power_of(rec) {
            entry.power += power;
            for issue in bh_checkin::power::audit_component_value(
                "uid",
                current_occurrence,
                power,
                audit.model_total_mah,
                audit.battery_capacity_mah,
            ) {
                entry.warnings.insert(issue.code);
            }
        }
        if let Some(value) = finite_value(rec, "screen_power_mah") {
            entry.screen += value;
            entry.screen_seen = true;
        }
        if let Some(value) = finite_value(rec, "proportional_smear_mah") {
            entry.smear += value;
            entry.smear_seen = true;
        }
        if let Some(flag) = system_flag(rec) {
            if entry.is_system.is_some_and(|old| old != flag) {
                entry
                    .warnings
                    .insert("POWER_UID_SYSTEM_FLAG_CONFLICT".to_string());
            }
            entry.is_system = Some(flag);
        }
    }
    out
}

/// packages：checkin.uid (app_id,user_id) → 包名集（字典序）。pub(crate)：P43b
/// power-window 复用（自 build_power_use 步2 提取，语义零改动）。
pub(crate) fn packages_by_uid(raw: &[StandardRecord]) -> BTreeMap<(i64, i64), BTreeSet<String>> {
    let mut pkgs: BTreeMap<(i64, i64), BTreeSet<String>> = BTreeMap::new();
    for r in raw
        .iter()
        .filter(|r| r.order_key.metric_name == "checkin.uid")
    {
        if let (Some(RecordValue::Int(a)), Some(RecordValue::Int(u)), Some(RecordValue::Str(p))) = (
            r.values.get("app_id"),
            r.values.get("user_id"),
            r.values.get("package"),
        ) {
            pkgs.entry((*a, *u)).or_default().insert(p.clone());
        }
    }
    pkgs
}

/// bt total_realtime_msec（首个 checkin.bt；Int/Float 均可，缺失 null）。pub(crate)：
/// P43b power-window 复用（自 build_power_use 步3 提取，语义零改动）。
pub(crate) fn bt_total_realtime(raw: &[StandardRecord]) -> Option<i64> {
    raw.iter()
        .find(|r| r.order_key.metric_name == "checkin.bt")
        .and_then(|r| r.values.get("total_realtime_msec"))
        .and_then(|v| match v {
            RecordValue::Int(i) => Some(*i),
            RecordValue::Float(f) => Some(*f as i64),
            _ => None,
        })
}

/// 构建单快照 per-app 耗电排名（raw pwi uid 行直消；不依赖投影/delta/case store）。
///
/// - 分组＝raw entity（uid 0 空键；shared GID 归一与 raw 层一致）；同 entity 累加。
/// - 全量和按 uid 升序求和（确定性）；排名 consumed 降序＋entity 升序；Top 截断。
/// - packages 经 checkin.uid (app_id,user_id) join（字典序）。
/// - 无 pwi uid 行→apps=[]＋skipped{INSUFFICIENT_SAMPLES}（不猜 0）。
pub fn build_power_use(
    raw: &[StandardRecord],
    source_id: &str,
    dumpstate_utc_us: Option<i64>,
    report_version: Option<i64>,
    top_n: u32,
) -> PowerUseReport {
    // 1. pwi uid 行按 entity 累加（具名系统项不入 per-app 面）。
    let sums = pwi_uid_sums(raw);
    let model_audit = bh_checkin::power::build_power_model_audit(raw, sums.values().copied().sum());
    let aggregates = pwi_uid_aggregates(raw, &model_audit);

    // 2. packages：checkin.uid (app_id,user_id) → 包名集（字典序）。
    let pkgs = packages_by_uid(raw);

    // 3. bt total_realtime_msec（首个 checkin.bt；Int/Float 均可，缺失 null）。
    let total_realtime_msec = bt_total_realtime(raw);

    // 4. 实体展开＋uid 升序（确定性求和序）。
    let mut entries: Vec<(u32, String, f64)> = sums
        .iter()
        .map(|(e, s)| {
            let (uid, _, _) = entity_uid(e);
            (uid, e.clone(), *s)
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let app_power_sum: f64 = entries.iter().map(|(_, _, s)| *s).sum();
    let app_count = entries.len() as u64;

    // 5. 排名（consumed 降序＋entity 升序；输入有限→无 NaN）＋Top 截断。
    let mut ranked = entries.clone();
    ranked.sort_by(|a, b| {
        b.2.partial_cmp(&a.2)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    let apps: Vec<PowerUseApp> = ranked
        .iter()
        .take(top_n as usize)
        .enumerate()
        .map(|(i, (uid, e, s))| {
            let (_, a, u) = entity_uid(e);
            let details = aggregates.get(e);
            let warnings = details.map(|d| d.warnings.iter().cloned().collect::<Vec<_>>());
            PowerUseApp {
                rank: (i + 1) as u32,
                entity_key: e.clone(),
                uid: *uid,
                packages: pkgs
                    .get(&(a, u))
                    .map(|set| set.iter().cloned().collect())
                    .unwrap_or_default(),
                consumed_power_mah: *s,
                screen_power_mah: details.and_then(|d| d.screen_seen.then_some(d.screen)),
                proportional_smear_mah: details.and_then(|d| d.smear_seen.then_some(d.smear)),
                is_system: details.and_then(|d| d.is_system),
                quality_evidence: warnings
                    .as_ref()
                    .filter(|w| !w.is_empty())
                    .map(|_| "low".to_string()),
                warnings: warnings.filter(|w| !w.is_empty()),
            }
        })
        .collect();

    let skipped = if entries.is_empty() {
        Some(PowerUseSkipped {
            reason_code: SKIP_REASON.to_string(),
            detail: "checkin 无 pwi uid 行（无 per-app 耗电估算数据）".to_string(),
        })
    } else {
        None
    };

    PowerUseReport {
        schema_version: POWER_USE_SCHEMA_VERSION.to_string(),
        nature: NATURE.to_string(),
        model: MODEL.to_string(),
        window: PowerUseWindow {
            kind: WINDOW_KIND.to_string(),
            description: WINDOW_DESCRIPTION.to_string(),
            dumpstate_utc_us,
            total_realtime_msec,
            report_version,
        },
        source_id: source_id.to_string(),
        top_n,
        app_count,
        apps,
        app_power_sum,
        model_audit,
        skipped,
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

    fn pwi(entity: &str, name: &str, power: RecordValue) -> StandardRecord {
        rec(
            "checkin.pwi",
            entity,
            vec![
                ("name", RecordValue::Str(name.to_string())),
                ("computed_power_mah", power),
            ],
        )
    }

    fn uid_rec(uid: i64, app: i64, user: i64, pkg: &str) -> StandardRecord {
        rec(
            "checkin.uid",
            &format!("package|{pkg}|{user}"),
            vec![
                ("uid", i(uid)),
                ("app_id", i(app)),
                ("user_id", i(user)),
                ("package", RecordValue::Str(pkg.to_string())),
            ],
        )
    }

    #[test]
    fn aggregation_ranking_and_packages() {
        let raw = vec![
            pwi("uid|10001|0", "uid", f(1.5)),
            pwi("uid|10001|0", "uid", f(2.5)), // 同 entity 多行累加（Go 语义）
            pwi("uid|10002|0", "uid", f(10.0)),
            pwi("uid|10003|0", "uid", i(3)), // 整数字素归一 Float
            pwi("", "uid", f(7.0)),          // uid 0 在列（D4 忠实）
            pwi("", "scrn", f(99.0)),        // 具名系统项不入 per-app
            uid_rec(10001, 10001, 0, "com.example.b"),
            uid_rec(10001, 10001, 0, "com.example.a"),
            uid_rec(10002, 10002, 0, "com.example.c"),
        ];
        let r = build_power_use(&raw, "src", Some(100), Some(21), 10);
        assert_eq!(r.schema_version, "power-use/v1");
        assert_eq!(r.nature, "estimated");
        assert_eq!(r.model, "aosp-batterystats");
        assert_eq!(r.window.kind, "since_charged");
        assert!(r.window.description.contains("累计"));
        assert_eq!(r.window.dumpstate_utc_us, Some(100));
        assert_eq!(r.window.report_version, Some(21));
        assert_eq!(r.app_count, 4);
        assert!((r.app_power_sum - 24.0).abs() < 1e-12); // 4+10+3+7
        assert!(r.skipped.is_none());
        // 排名：10002(10) > uid0(7) > 10001(4) > 10003(3)
        let order: Vec<(u32, f64)> = r
            .apps
            .iter()
            .map(|a| (a.uid, a.consumed_power_mah))
            .collect();
        assert_eq!(
            order,
            vec![(10002, 10.0), (0, 7.0), (10001, 4.0), (10003, 3.0)]
        );
        assert_eq!(r.apps[0].rank, 1);
        assert_eq!(r.apps[2].packages, vec!["com.example.a", "com.example.b"]); // 字典序
        assert_eq!(r.apps[1].packages, Vec::<String>::new()); // uid 0 无包
        assert_eq!(r.apps[1].entity_key, "");
    }

    #[test]
    fn tie_break_entity_ascending() {
        let raw = vec![
            pwi("uid|10002|0", "uid", f(5.0)),
            pwi("uid|10001|0", "uid", f(5.0)),
        ];
        let r = build_power_use(&raw, "src", None, None, 10);
        assert_eq!(r.apps[0].entity_key, "uid|10001|0");
        assert_eq!(r.apps[1].entity_key, "uid|10002|0");
        assert_eq!(r.window.dumpstate_utc_us, None);
        assert_eq!(r.window.total_realtime_msec, None);
        assert_eq!(r.window.report_version, None);
    }

    #[test]
    fn top_truncation_sum_is_pre_top() {
        let raw = vec![
            pwi("uid|10001|0", "uid", f(1.0)),
            pwi("uid|10002|0", "uid", f(2.0)),
            pwi("uid|10003|0", "uid", f(3.0)),
        ];
        let r = build_power_use(&raw, "src", None, None, 2);
        assert_eq!(r.apps.len(), 2);
        assert_eq!(r.app_count, 3);
        assert!((r.app_power_sum - 6.0).abs() < 1e-12); // 全量和（截断前）
        assert_eq!(r.top_n, 2);
    }

    #[test]
    fn empty_is_skipped_not_zero_guess() {
        let raw = vec![
            pwi("", "scrn", f(3.0)),
            uid_rec(10001, 10001, 0, "com.example.a"),
        ];
        let r = build_power_use(&raw, "src", None, None, 10);
        assert!(r.apps.is_empty());
        assert_eq!(r.app_count, 0);
        assert_eq!(r.app_power_sum, 0.0);
        let s = r.skipped.unwrap();
        assert_eq!(s.reason_code, "INSUFFICIENT_SAMPLES");
    }

    #[test]
    fn non_finite_and_missing_faithfully_skipped() {
        let raw = vec![
            pwi("uid|10001|0", "uid", f(f64::NAN)),
            pwi("uid|10001|0", "uid", f(f64::INFINITY)),
            pwi("uid|10002|0", "uid", f(2.0)),
            rec(
                "checkin.pwi",
                "uid|10003|0",
                vec![("name", RecordValue::Str("uid".into()))],
            ),
            rec(
                "checkin.pwi",
                "uid|10004|0",
                vec![("computed_power_mah", f(4.0))], // 缺 name
            ),
        ];
        let r = build_power_use(&raw, "src", None, None, 10);
        assert_eq!(r.app_count, 1);
        assert_eq!(r.apps[0].uid, 10002);
        assert!((r.app_power_sum - 2.0).abs() < 1e-12);
    }

    #[test]
    fn shared_gid_and_multi_user_uid_derivation() {
        // shared GID 50291 归一 entity uid|10291|0（raw 层语义）；work profile uid 1010011→uid|10011|10。
        let raw = vec![
            pwi("uid|10291|0", "uid", f(1.0)),
            pwi("uid|10011|10", "uid", f(2.0)),
            uid_rec(50291, 10291, 0, "com.example.shared"),
            uid_rec(1010011, 10011, 10, "com.example.work"),
        ];
        let r = build_power_use(&raw, "src", None, None, 10);
        let by_uid: BTreeMap<u32, &PowerUseApp> = r.apps.iter().map(|a| (a.uid, a)).collect();
        assert_eq!(by_uid[&10291].packages, vec!["com.example.shared"]);
        assert_eq!(by_uid[&1010011].packages, vec!["com.example.work"]);
        assert_eq!(by_uid[&1010011].entity_key, "uid|10011|10");
    }

    #[test]
    fn bt_total_realtime_int_float_missing() {
        let p = pwi("uid|10001|0", "uid", f(1.0));
        let with_int = vec![
            p.clone(),
            rec("checkin.bt", "", vec![("total_realtime_msec", i(7200000))]),
        ];
        let r = build_power_use(&with_int, "src", None, None, 10);
        assert_eq!(r.window.total_realtime_msec, Some(7200000));
        let with_float = vec![
            p.clone(),
            rec(
                "checkin.bt",
                "",
                vec![("total_realtime_msec", f(7200000.0))],
            ),
        ];
        let r2 = build_power_use(&with_float, "src", None, None, 10);
        assert_eq!(r2.window.total_realtime_msec, Some(7200000));
        let r3 = build_power_use(&[p], "src", None, None, 10);
        assert_eq!(r3.window.total_realtime_msec, None);
    }

    #[test]
    fn determinism_input_order_independent() {
        let mut raw = vec![
            pwi("uid|10002|0", "uid", f(2.0)),
            pwi("uid|10001|0", "uid", f(1.0)),
            pwi("uid|10001|0", "uid", f(0.5)),
            uid_rec(10001, 10001, 0, "com.example.a"),
        ];
        let r1 = build_power_use(&raw, "src", Some(5), Some(35), 10);
        raw.reverse();
        let r2 = build_power_use(&raw, "src", Some(5), Some(35), 10);
        assert_eq!(r1, r2);
        let j1 = serde_json::to_string(&r1).unwrap();
        let j2 = serde_json::to_string(&r2).unwrap();
        assert_eq!(j1, j2);
    }

    #[test]
    fn model_audit_and_c1_details_are_structured() {
        let mut uid = pwi("uid|10001|0", "uid", f(40.3));
        uid.values.insert("screen_power_mah".to_string(), f(4.0));
        uid.values
            .insert("proportional_smear_mah".to_string(), f(2.0));
        uid.values.insert("is_system".to_string(), i(1));
        let raw = vec![
            uid,
            rec(
                "checkin.pws",
                "",
                vec![
                    ("computed_power_mah", f(499.0)),
                    ("battery_capacity_mah", f(8469.0)),
                ],
            ),
            rec("checkin.dc", "", vec![("total_mah", f(509.0))]),
        ];
        let report = build_power_use(&raw, "src", None, Some(36), 10);
        assert_eq!(report.model_audit.model_total_mah, Some(499.0));
        assert_eq!(report.model_audit.discharge_total_mah, Some(509.0));
        assert_eq!(report.model_audit.coverage_ratio, Some(40.3 / 499.0));
        assert!(report
            .model_audit
            .warnings
            .iter()
            .any(|w| { w.code == bh_checkin::power::POWER_MODEL_LOW_COVERAGE }));
        let app = &report.apps[0];
        assert_eq!(app.screen_power_mah, Some(4.0));
        assert_eq!(app.proportional_smear_mah, Some(2.0));
        assert_eq!(app.is_system, Some(true));
    }

    #[test]
    fn component_issue_has_global_warning_without_low_coverage() {
        let raw = vec![
            pwi("uid|10001|0", "uid", f(40.0)),
            pwi("", "cell", f(200.0)),
            rec("checkin.pws", "", vec![("computed_power_mah", f(100.0))]),
        ];
        let report = build_power_use(&raw, "src", None, Some(36), 10);
        assert_eq!(report.model_audit.coverage_ratio, Some(0.4));
        assert!(!report
            .model_audit
            .warnings
            .iter()
            .any(|w| w.code == bh_checkin::power::POWER_MODEL_LOW_COVERAGE));
        assert!(report
            .model_audit
            .warnings
            .iter()
            .any(|w| w.code == bh_checkin::power::POWER_COMPONENT_EXCEEDS_REFERENCE));
    }

    #[test]
    fn extreme_uid_and_low_coverage_are_visible() {
        let raw = vec![
            pwi("uid|10001|0", "uid", f(600.0)),
            rec("checkin.pws", "", vec![("computed_power_mah", f(499.0))]),
        ];
        let report = build_power_use(&raw, "src", None, Some(36), 10);
        assert!(report.apps[0]
            .warnings
            .as_ref()
            .unwrap()
            .contains(&bh_checkin::power::POWER_COMPONENT_EXCEEDS_REFERENCE.to_string()));
        assert_eq!(report.apps[0].quality_evidence.as_deref(), Some("low"));
        assert!(report
            .model_audit
            .warnings
            .iter()
            .any(|w| { w.code == bh_checkin::power::POWER_MODEL_APP_SUM_EXCEEDS_REFERENCE }));
    }
}
