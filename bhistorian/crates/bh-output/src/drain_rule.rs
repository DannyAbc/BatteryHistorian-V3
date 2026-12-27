//! B-APP-DRAIN（P65／B 类大值异常规则实现；设计 `docs/b-class-drain-rule-design-2026-11-25.md`，
//! owner D1–D7 全按推荐批准 `docs/owner-decisions-2026-11-25.md`）。
//!
//! 车道＝**power-window/v1 多快照 CLI 车道加性节**（D7）：窗率（P57 面）在多快照
//! extract 车道，seal 只见单 case records/v1，故本规则不入 findings/v1/seal 物化链
//! （findings-v1.schema.json 逐字节零改动）；报告级 `drain` 节加性，windows/total/
//! buckets/snapshots 既有面字节零漂移。
//!
//! 口径（P64 设计＋owner 批复）：
//! - D1 绝对 500 mAh/h 单档 high（rate≥500 触发，含等号）；统计 MAD/份额仅 observation
//!   登记不产 finding（重使用≠异常，避免误报）。
//! - D2 率唯一输入红线：仅消费 rate_mah_per_hour（P57）＋consumed/duration/窗Σrate 下钻；
//!   total 面构造性排除；快照累积/小时桶值不入（P58 边界）。
//! - D3 skip 六向量显式计数（DrainSkipCounts）＋固定 skip_policy 文案；零新原因码
//!   （计数＋固定模板，power-window skipped_power_rows 先例）；缺失不填 0、不猜值。
//! - D4 单窗触发；consecutive_windows＝同 entity 连续相邻窗触发 run 长度（注解非条件）。
//! - D5 finding_id＝`B-APP-DRAIN-<entity_key>-<window_start_us>`；window_start_us＝
//!   from_dumpstate_utc_us；null→`...-w<window_index>` 确定性回退（显式登记）。
//! - nature 一律 derived；reason_code DERIVED_COMPUTATION；Estimated 非因果注解（P32）。
//! - 确定性：无当前时间/随机；findings 序 (window_index,entity_key)；observations 序
//!   (window_index,kind,entity_key)；同输入同输出同 ID。

use std::collections::BTreeMap;

use bh_query::AggNumber;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::power_window::rate_mah_per_hour;

/// 规则 ID（登记常量）。
pub const RULE_B_APP_DRAIN: &str = "B-APP-DRAIN";
/// 绝对档阈值（mAh/h；rate≥此值触发 high；owner D1 候选常量，启发式非物理推导）。
pub const DRAIN_MIN_RATE_MAH_PER_HOUR: f64 = 500.0;
/// 统计档 modified z-score 阈值（MAD；observation）。
pub const DRAIN_MAD_MIN_Z: f64 = 3.5;
/// 统计档率下限（mAh/h；防 idle 窗噪声；observation）。
pub const DRAIN_MAD_FLOOR_MAH_PER_HOUR: f64 = 50.0;
/// 份额档阈值（rate/窗Σrate；observation）。
pub const DRAIN_SHARE_MIN: f64 = 0.50;
/// 份额档率下限（mAh/h；observation）。
pub const DRAIN_SHARE_FLOOR_MAH_PER_HOUR: f64 = 100.0;
/// 统计档最小队列（n<5 MAD 不适用，skip）。
pub const DRAIN_MIN_QUEUE_N: usize = 5;
/// 主 metric（登记常量）。
pub const DRAIN_METRIC_NAME: &str = "power_window.app.rate_mah_per_hour";

/// 窗类型（相邻快照对；与 power_window KIND_ADJACENT 同值）。
const KIND_ADJACENT: &str = "adjacent_delta";
/// 窗状态（可归因；与 power_window STATUS_OK 同值）。
const STATUS_OK: &str = "ok";

/// finding 固定注解（Estimated 非因果；无自由因果文本，P32）。
const DRAIN_NOTE: &str =
    "DataNature=Estimated（AOSP 功耗模型估算，非实测）；率超阈值事实比较·非因果断言；物理合理性不裁定";
/// observation 固定注解。
const DRAIN_OBS_NOTE: &str =
    "重使用/离群信号登记（observation，不产 finding，无 severity）；Estimated 非因果；绝对档未触发";
/// 规则口径描述（固定模板）。
const DRAIN_DESCRIPTION: &str =
    "per-app 窗率≥500 mAh/h 单档 high（绝对阈，启发式·事实比较·非因果断言）；统计 MAD/份额仅 observation 登记不产 finding；率唯一输入取自窗口区间，快照累积值与小时桶值不混入；单窗触发，≥2 连续窗 confidence 注解；finding_id 窗起点＝from_dumpstate_utc_us，null→w<窗索引>确定性回退";
/// skip 政策固定文案（六向量显式计数；total 构造性排除）。
const DRAIN_SKIP_POLICY: &str =
    "skip 向量（显式计数，不猜值）：null_rate_rows（rate None＝窗长 None/≤0）/negative_rate_rows（负率＝重分摊忠实）/zero_rate_rows（抑制门 0.0）/partial_windows（PARTIAL_DATA 整窗不可归因）/small_queue_windows（队列 n<5 MAD 不适用）/mad_degenerate_windows（MAD=0 退化）；total 面构造性排除（kind=total_delta 不入）；MAD 队列含忠实负率/零率（分布忠实），触发侧另受率下限约束";

/// 窗证据（下钻锚点；无 records/v1 record ID——多快照 extract 车道）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrainEvidence {
    /// 相邻窗索引（0..W−1）。
    pub window_index: u32,
    /// 起点快照来源身份。
    pub from_source_id: String,
    /// 止点快照来源身份。
    pub to_source_id: String,
    /// 窗起点（µs；＝from_dumpstate_utc_us；缺失为 null，finding_id 回退 w<窗索引>）。
    pub window_start_us: Option<i64>,
}

/// 单条 B-APP-DRAIN finding（绝对档 high；事实比较＋窗证据，非因果）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrainFinding {
    /// 确定性 ID：`B-APP-DRAIN-<entity_key>-<window_start_us>`（null→w<窗索引>）。
    pub finding_id: String,
    /// 规则 ID（登记常量 B-APP-DRAIN）。
    pub rule_id: String,
    /// 数据性质（一律 derived）。
    pub nature: String,
    /// raw 实体键（`uid|<app_id>|<user_id>`；uid 0 为空串，保真不虚构占位）。
    pub entity_key: String,
    /// 归一 uid。
    pub uid: u32,
    /// 主 metric（登记常量）。
    pub metric_name: String,
    /// 观测值（rate/consumed/duration/窗Σrate 原值保真）。
    pub observed: BTreeMap<String, AggNumber>,
    /// applied 阈值（min_rate_mah_per_hour=500）。
    pub threshold: BTreeMap<String, AggNumber>,
    /// 严重度（绝对档恒 high；owner D1 单档）。
    pub severity: String,
    /// 持续度注解（同 entity 连续相邻窗触发 run 长度，≥1；非触发条件，D4）。
    pub consecutive_windows: u32,
    /// 窗证据（下钻锚点）。
    pub evidence: DrainEvidence,
    /// 登记原因码（DERIVED_COMPUTATION）。
    pub reason_code: String,
    /// 固定注解（Estimated 非因果）。
    pub note: String,
}

/// observation（统计 MAD/份额信号；不产 finding，无 severity/finding_id）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrainObservation {
    /// 信号类型（mad＝modified z-score；share＝窗内份额）。
    pub kind: String,
    /// 相邻窗索引。
    pub window_index: u32,
    /// raw 实体键。
    pub entity_key: String,
    /// 归一 uid。
    pub uid: u32,
    /// 小时率（mAh/h；原值保真）。
    pub rate_mah_per_hour: f64,
    /// 信号值（mad＝modified z；share＝rate/窗Σrate）。
    pub signal: f64,
    /// 窗Σrate（全 union 有限率和；下钻）。
    pub window_rate_sum: f64,
    /// 窗证据。
    pub evidence: DrainEvidence,
    /// 固定注解。
    pub note: String,
}

/// skip 六向量显式计数（不猜值；total 构造性排除见 skip_policy 文案）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrainSkipCounts {
    /// rate None 行数（窗长 None/≤0；除零/负时间无定义）。
    pub null_rate_rows: u64,
    /// 负率行数（重分摊忠实，非负异常）。
    pub negative_rate_rows: u64,
    /// 零率行数（抑制门 0.0）。
    pub zero_rate_rows: u64,
    /// PARTIAL_DATA 窗数（整窗不可归因）。
    pub partial_windows: u64,
    /// 队列 n<5 窗数（MAD 不适用）。
    pub small_queue_windows: u64,
    /// MAD=0 退化窗数。
    pub mad_degenerate_windows: u64,
}

/// 规则声明（阈值常量登记＋口径/skip 政策自描述）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrainRuleDecl {
    /// 规则 ID。
    pub rule_id: String,
    /// 固定口径描述。
    pub description: String,
    /// 登记阈值常量。
    pub thresholds: BTreeMap<String, AggNumber>,
    /// skip 政策固定文案。
    pub skip_policy: String,
}

/// power-window/v1 加性 drain 节（报告级恒在，自描述；D7）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrainReport {
    /// 规则声明。
    pub rule: DrainRuleDecl,
    /// 绝对档 findings（稳定序 window_index/entity_key）。
    pub findings: Vec<DrainFinding>,
    /// 统计/份额 observations（稳定序 window_index/kind/entity_key；不产 finding）。
    pub observations: Vec<DrainObservation>,
    /// skip 六向量计数。
    pub skip_counts: DrainSkipCounts,
}

/// 单窗评估输入（Top 截断前全 union entries；uid 升序）。
pub struct DrainInput<'a> {
    /// 窗索引。
    pub window_index: u32,
    /// 窗类型（adjacent_delta/total_delta）。
    pub kind: &'a str,
    /// 窗状态（ok/PARTIAL_DATA）。
    pub status: &'a str,
    /// 起点来源身份。
    pub from_source_id: &'a str,
    /// 止点来源身份。
    pub to_source_id: &'a str,
    /// 窗起点（µs；from_dumpstate_utc_us）。
    pub window_start_us: Option<i64>,
    /// 窗长（realtime ms）。
    pub duration_realtime_msec: Option<i64>,
    /// 全 union 实体（uid, entity_key, consumed delta）；PARTIAL_DATA 窗为空。
    pub entries: &'a [(u32, String, f64)],
}

/// 跨窗累加器（build_power_window 持有；finalize 排序＋confidence）。
#[derive(Default)]
pub struct DrainState {
    /// findings（未排序）。
    pub findings: Vec<DrainFinding>,
    /// observations（未排序）。
    pub observations: Vec<DrainObservation>,
    /// skip 计数。
    pub skip_counts: DrainSkipCounts,
}

fn evidence(inp: &DrainInput<'_>) -> DrainEvidence {
    DrainEvidence {
        window_index: inp.window_index,
        from_source_id: inp.from_source_id.to_string(),
        to_source_id: inp.to_source_id.to_string(),
        window_start_us: inp.window_start_us,
    }
}

fn finding_id(entity_key: &str, window_start_us: Option<i64>, window_index: u32) -> String {
    match window_start_us {
        Some(t) => format!("{RULE_B_APP_DRAIN}-{entity_key}-{t}"),
        None => format!("{RULE_B_APP_DRAIN}-{entity_key}-w{window_index}"),
    }
}

/// 排序切片中位数（偶数取中间两数均值）。
fn median_sorted(v: &[f64]) -> f64 {
    let n = v.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// 单窗评估（仅相邻 ok 窗产 finding/observation；total 构造性排除；skip 显式计数）。
pub fn evaluate_window(inp: &DrainInput<'_>, state: &mut DrainState) {
    if inp.kind != KIND_ADJACENT {
        return; // total 面构造性排除（D2/P58 双面教训）。
    }
    if inp.status != STATUS_OK {
        state.skip_counts.partial_windows += 1;
        return;
    }
    // 逐实体率（P57 同函数，IEEE 序一致）；null/负/零计数；有限率入分布队列。
    let mut rates: Vec<(usize, f64)> = Vec::new();
    for (i, (_uid, _ek, consumed)) in inp.entries.iter().enumerate() {
        match rate_mah_per_hour(*consumed, inp.duration_realtime_msec) {
            None => state.skip_counts.null_rate_rows += 1,
            Some(r) => {
                if r < 0.0 {
                    state.skip_counts.negative_rate_rows += 1;
                } else if r == 0.0 {
                    state.skip_counts.zero_rate_rows += 1;
                }
                rates.push((i, r));
            }
        }
    }
    // 窗Σrate（全 union 有限率和，uid 升序确定性求和）。
    let window_rate_sum: f64 = rates.iter().map(|(_, r)| *r).sum();

    // 绝对档 finding（rate≥500）。
    for (i, r) in &rates {
        if *r >= DRAIN_MIN_RATE_MAH_PER_HOUR {
            let (uid, ek, consumed) = &inp.entries[*i];
            let mut observed = BTreeMap::new();
            observed.insert("rate_mah_per_hour".to_string(), AggNumber::Float(*r));
            observed.insert(
                "consumed_power_mah".to_string(),
                AggNumber::Float(*consumed),
            );
            observed.insert(
                "duration_realtime_msec".to_string(),
                AggNumber::Int(inp.duration_realtime_msec.unwrap_or(0)),
            );
            observed.insert(
                "window_rate_sum".to_string(),
                AggNumber::Float(window_rate_sum),
            );
            let mut threshold = BTreeMap::new();
            threshold.insert(
                "min_rate_mah_per_hour".to_string(),
                AggNumber::Float(DRAIN_MIN_RATE_MAH_PER_HOUR),
            );
            state.findings.push(DrainFinding {
                finding_id: finding_id(ek, inp.window_start_us, inp.window_index),
                rule_id: RULE_B_APP_DRAIN.to_string(),
                nature: "derived".to_string(),
                entity_key: ek.clone(),
                uid: *uid,
                metric_name: DRAIN_METRIC_NAME.to_string(),
                observed,
                threshold,
                severity: "high".to_string(),
                consecutive_windows: 1,
                evidence: evidence(inp),
                reason_code: "DERIVED_COMPUTATION".to_string(),
                note: DRAIN_NOTE.to_string(),
            });
        }
    }

    // 统计档 observation（MAD modified z；队列＝全有限率，含忠实负率/零率）。
    let n = rates.len();
    if n < DRAIN_MIN_QUEUE_N {
        state.skip_counts.small_queue_windows += 1;
    } else {
        let mut vals: Vec<f64> = rates.iter().map(|(_, r)| *r).collect();
        vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = median_sorted(&vals);
        let mut devs: Vec<f64> = vals.iter().map(|v| (v - median).abs()).collect();
        devs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mad = median_sorted(&devs);
        if mad == 0.0 {
            state.skip_counts.mad_degenerate_windows += 1;
        } else {
            for (i, r) in &rates {
                let z = 0.6745 * (r - median) / mad;
                if z >= DRAIN_MAD_MIN_Z
                    && *r >= DRAIN_MAD_FLOOR_MAH_PER_HOUR
                    && *r < DRAIN_MIN_RATE_MAH_PER_HOUR
                {
                    let (uid, ek, _) = &inp.entries[*i];
                    state.observations.push(DrainObservation {
                        kind: "mad".to_string(),
                        window_index: inp.window_index,
                        entity_key: ek.clone(),
                        uid: *uid,
                        rate_mah_per_hour: *r,
                        signal: z,
                        window_rate_sum,
                        evidence: evidence(inp),
                        note: DRAIN_OBS_NOTE.to_string(),
                    });
                }
            }
        }
    }

    // 份额档 observation（rate/窗Σrate≥0.50∧rate≥100；Σ≤0 无定义不产）。
    if window_rate_sum > 0.0 {
        for (i, r) in &rates {
            let share = r / window_rate_sum;
            if share >= DRAIN_SHARE_MIN
                && *r >= DRAIN_SHARE_FLOOR_MAH_PER_HOUR
                && *r < DRAIN_MIN_RATE_MAH_PER_HOUR
            {
                let (uid, ek, _) = &inp.entries[*i];
                state.observations.push(DrainObservation {
                    kind: "share".to_string(),
                    window_index: inp.window_index,
                    entity_key: ek.clone(),
                    uid: *uid,
                    rate_mah_per_hour: *r,
                    signal: share,
                    window_rate_sum,
                    evidence: evidence(inp),
                    note: DRAIN_OBS_NOTE.to_string(),
                });
            }
        }
    }
}

fn rule_decl() -> DrainRuleDecl {
    let mut thresholds = BTreeMap::new();
    thresholds.insert(
        "min_rate_mah_per_hour".to_string(),
        AggNumber::Float(DRAIN_MIN_RATE_MAH_PER_HOUR),
    );
    thresholds.insert("mad_min_z".to_string(), AggNumber::Float(DRAIN_MAD_MIN_Z));
    thresholds.insert(
        "mad_floor_mah_per_hour".to_string(),
        AggNumber::Float(DRAIN_MAD_FLOOR_MAH_PER_HOUR),
    );
    thresholds.insert("share_min".to_string(), AggNumber::Float(DRAIN_SHARE_MIN));
    thresholds.insert(
        "share_floor_mah_per_hour".to_string(),
        AggNumber::Float(DRAIN_SHARE_FLOOR_MAH_PER_HOUR),
    );
    thresholds.insert(
        "min_queue_n".to_string(),
        AggNumber::Int(DRAIN_MIN_QUEUE_N as i64),
    );
    DrainRuleDecl {
        rule_id: RULE_B_APP_DRAIN.to_string(),
        description: DRAIN_DESCRIPTION.to_string(),
        thresholds,
        skip_policy: DRAIN_SKIP_POLICY.to_string(),
    }
}

/// 收口：confidence 注解（同 entity 连续相邻窗 run 长度）＋稳定排序＋规则声明。
pub fn finalize(mut state: DrainState) -> DrainReport {
    // 同 entity 触发窗索引集（升序去重）→连续 run 长度。
    let mut by_entity: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for f in &state.findings {
        by_entity
            .entry(f.entity_key.clone())
            .or_default()
            .push(f.evidence.window_index);
    }
    let mut run_len: BTreeMap<(String, u32), u32> = BTreeMap::new();
    for (ek, wins) in &mut by_entity {
        wins.sort_unstable();
        wins.dedup();
        let mut i = 0;
        while i < wins.len() {
            let mut j = i;
            while j + 1 < wins.len() && wins[j + 1] == wins[j] + 1 {
                j += 1;
            }
            let len = (j - i + 1) as u32;
            for &w in &wins[i..=j] {
                run_len.insert((ek.clone(), w), len);
            }
            i = j + 1;
        }
    }
    for f in &mut state.findings {
        f.consecutive_windows = *run_len
            .get(&(f.entity_key.clone(), f.evidence.window_index))
            .unwrap_or(&1);
    }
    state.findings.sort_by(|a, b| {
        a.evidence
            .window_index
            .cmp(&b.evidence.window_index)
            .then_with(|| a.entity_key.cmp(&b.entity_key))
    });
    state.observations.sort_by(|a, b| {
        a.window_index
            .cmp(&b.window_index)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.entity_key.cmp(&b.entity_key))
    });
    DrainReport {
        rule: rule_decl(),
        findings: state.findings,
        observations: state.observations,
        skip_counts: state.skip_counts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(v: &[(u32, &str, f64)]) -> Vec<(u32, String, f64)> {
        v.iter().map(|(u, e, c)| (*u, e.to_string(), *c)).collect()
    }

    fn inp<'a>(
        window_index: u32,
        kind: &'a str,
        status: &'a str,
        start_us: Option<i64>,
        duration: Option<i64>,
        entries: &'a [(u32, String, f64)],
    ) -> DrainInput<'a> {
        DrainInput {
            window_index,
            kind,
            status,
            from_source_id: "src-from",
            to_source_id: "src-to",
            window_start_us: start_us,
            duration_realtime_msec: duration,
            entries,
        }
    }

    // 1h 窗（duration 3_600_000）：rate==consumed。
    fn eval(
        wi: u32,
        start_us: Option<i64>,
        duration: Option<i64>,
        e: &[(u32, String, f64)],
    ) -> DrainState {
        let mut st = DrainState::default();
        evaluate_window(
            &inp(wi, KIND_ADJACENT, STATUS_OK, start_us, duration, e),
            &mut st,
        );
        st
    }

    #[test]
    fn absolute_trigger_boundary_inclusive() {
        // rate 500 含等号触发；499.99 不触发。
        let e = entries(&[
            (10001, "uid|10001|0", 500.0),
            (10002, "uid|10002|0", 499.99),
        ]);
        let st = eval(0, Some(1_000), Some(3_600_000), &e);
        assert_eq!(st.findings.len(), 1);
        assert_eq!(st.findings[0].entity_key, "uid|10001|0");
        assert_eq!(st.findings[0].severity, "high");
        assert_eq!(st.findings[0].finding_id, "B-APP-DRAIN-uid|10001|0-1000");
        assert_eq!(
            st.findings[0].observed["rate_mah_per_hour"],
            AggNumber::Float(500.0)
        );
        assert_eq!(st.findings[0].reason_code, "DERIVED_COMPUTATION");
        assert_eq!(st.findings[0].nature, "derived");
    }

    #[test]
    fn rate_scale_realtime_basis() {
        // 902 mAh / 53min → 率≈1021（P52 锚点）；500 阈触发。
        let e = entries(&[(10001, "uid|10001|0", 902.0)]);
        let st = eval(0, Some(1_000), Some(53 * 60 * 1000), &e);
        assert_eq!(st.findings.len(), 1);
        let r = st.findings[0].observed["rate_mah_per_hour"].as_f64();
        assert!((r - 902.0 / (53.0 / 60.0)).abs() < 1e-9);
        assert!(r > 500.0);
    }

    #[test]
    fn skip_vectors_negative_zero_null() {
        // 负率/零率/null（窗长 None）计数；不产 finding。
        let e = entries(&[
            (10001, "uid|10001|0", -7.25),
            (10002, "uid|10002|0", 0.0),
            (10003, "uid|10003|0", 600.0),
        ]);
        let mut st = DrainState::default();
        // 窗长 None → 全 null。
        evaluate_window(
            &inp(0, KIND_ADJACENT, STATUS_OK, Some(1), None, &e),
            &mut st,
        );
        assert_eq!(st.skip_counts.null_rate_rows, 3);
        assert!(st.findings.is_empty());
        // 窗长有效 → 负/零计数，600 触发。
        let st2 = eval(0, Some(1), Some(3_600_000), &e);
        assert_eq!(st2.skip_counts.negative_rate_rows, 1);
        assert_eq!(st2.skip_counts.zero_rate_rows, 1);
        assert_eq!(st2.findings.len(), 1);
    }

    #[test]
    fn partial_window_skipped() {
        let e: Vec<(u32, String, f64)> = Vec::new();
        let mut st = DrainState::default();
        evaluate_window(
            &inp(
                0,
                KIND_ADJACENT,
                "PARTIAL_DATA",
                Some(1),
                Some(3_600_000),
                &e,
            ),
            &mut st,
        );
        assert_eq!(st.skip_counts.partial_windows, 1);
        assert!(st.findings.is_empty());
    }

    #[test]
    fn total_window_constructively_excluded() {
        let e = entries(&[(10001, "uid|10001|0", 9999.0)]);
        let mut st = DrainState::default();
        evaluate_window(
            &inp(1, "total_delta", STATUS_OK, Some(1), Some(3_600_000), &e),
            &mut st,
        );
        assert!(st.findings.is_empty());
        assert_eq!(st.skip_counts, DrainSkipCounts::default());
    }

    #[test]
    fn small_queue_mad_skipped_absolute_still_works() {
        // n=2<5：MAD skip，绝对档仍触发。
        let e = entries(&[(10001, "uid|10001|0", 600.0), (10002, "uid|10002|0", 10.0)]);
        let st = eval(0, Some(1), Some(3_600_000), &e);
        assert_eq!(st.skip_counts.small_queue_windows, 1);
        assert_eq!(st.findings.len(), 1);
        assert!(st.observations.is_empty());
    }

    #[test]
    fn mad_degenerate_skipped() {
        // 全同率 → MAD=0 退化。
        let e = entries(&[
            (10001, "uid|10001|0", 100.0),
            (10002, "uid|10002|0", 100.0),
            (10003, "uid|10003|0", 100.0),
            (10004, "uid|10004|0", 100.0),
            (10005, "uid|10005|0", 100.0),
        ]);
        let st = eval(0, Some(1), Some(3_600_000), &e);
        assert_eq!(st.skip_counts.mad_degenerate_windows, 1);
        assert!(st.observations.is_empty());
    }

    #[test]
    fn share_observation_not_finding() {
        // xhs 档：123/Σ147.83≈83%≥50%∧rate≥100∧<500 → share observation，无 finding。
        let e = entries(&[
            (10001, "uid|10001|0", 123.0),
            (10002, "uid|10002|0", 24.8327),
            (10003, "uid|10003|0", 0.0),
            (10004, "uid|10004|0", 0.0),
            (10005, "uid|10005|0", 0.0),
        ]);
        let st = eval(0, Some(1), Some(3_600_000), &e);
        assert!(st.findings.is_empty());
        let share: Vec<&DrainObservation> = st
            .observations
            .iter()
            .filter(|o| o.kind == "share" && o.entity_key == "uid|10001|0")
            .collect();
        assert_eq!(share.len(), 1);
        assert!(share[0].signal >= 0.50);
        assert!((share[0].signal - 123.0 / 147.8327).abs() < 1e-9);
    }

    #[test]
    fn mad_observation_outlier() {
        // 离群高率（<500）触发 mad observation（MAD 非退化：基线散布 9..13）。
        let e = entries(&[
            (10001, "uid|10001|0", 200.0),
            (10002, "uid|10002|0", 10.0),
            (10003, "uid|10003|0", 12.0),
            (10004, "uid|10004|0", 11.0),
            (10005, "uid|10005|0", 13.0),
            (10006, "uid|10006|0", 9.0),
        ]);
        let st = eval(0, Some(1), Some(3_600_000), &e);
        assert!(st.findings.is_empty());
        assert!(st
            .observations
            .iter()
            .any(|o| o.kind == "mad" && o.entity_key == "uid|10001|0" && o.signal >= 3.5));
    }

    #[test]
    fn finding_id_null_start_fallback() {
        let e = entries(&[(10001, "uid|10001|0", 600.0)]);
        let st = eval(3, None, Some(3_600_000), &e);
        assert_eq!(st.findings[0].finding_id, "B-APP-DRAIN-uid|10001|0-w3");
        assert_eq!(st.findings[0].evidence.window_start_us, None);
    }

    #[test]
    fn uid0_empty_entity_faithful() {
        let e = entries(&[(0, "", 600.0)]);
        let st = eval(0, Some(1_000), Some(3_600_000), &e);
        assert_eq!(st.findings[0].finding_id, "B-APP-DRAIN--1000");
        assert_eq!(st.findings[0].uid, 0);
    }

    #[test]
    fn confidence_consecutive_run() {
        // 同 entity 窗 0/1 连续触发 → run 2；窗 3 孤立 → run 1。
        let e = entries(&[(10001, "uid|10001|0", 600.0)]);
        let mut st = DrainState::default();
        for wi in [0u32, 1, 3] {
            evaluate_window(
                &inp(wi, KIND_ADJACENT, STATUS_OK, Some(1), Some(3_600_000), &e),
                &mut st,
            );
        }
        let r = finalize(st);
        assert_eq!(r.findings.len(), 3);
        assert_eq!(r.findings[0].consecutive_windows, 2); // window 0
        assert_eq!(r.findings[1].consecutive_windows, 2); // window 1
        assert_eq!(r.findings[2].consecutive_windows, 1); // window 3
                                                          // 稳定序 window_index 升序。
        assert_eq!(r.findings[0].evidence.window_index, 0);
        assert_eq!(r.findings[2].evidence.window_index, 3);
    }

    #[test]
    fn determinism_same_input_same_id() {
        let e = entries(&[
            (10002, "uid|10002|0", 123.0),
            (10001, "uid|10001|0", 600.0),
            (10003, "uid|10003|0", -5.0),
        ]);
        let a = finalize(eval(0, Some(1), Some(3_600_000), &e));
        let b = finalize(eval(0, Some(1), Some(3_600_000), &e));
        assert_eq!(a, b);
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
    }

    #[test]
    fn rule_decl_thresholds_registered() {
        let d = rule_decl();
        assert_eq!(d.rule_id, "B-APP-DRAIN");
        assert_eq!(
            d.thresholds["min_rate_mah_per_hour"],
            AggNumber::Float(500.0)
        );
        assert_eq!(d.thresholds["min_queue_n"], AggNumber::Int(5));
        assert!(d.skip_policy.contains("null_rate_rows"));
    }
}
