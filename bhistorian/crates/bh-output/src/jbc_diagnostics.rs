//! P76：jbc（JOB_COMPLETION_DATA）停止原因语义诊断（jbc-diagnostics/v1）。
//!
//! 显式只读子命令面：输入经共享 P71 loader（`load_job_pairs`）→ P74 `JobPairRow`
//! ＋样本级 K_obs（raw `checkin.jbc` 键扫描，见 bh-cli）→ 本模块纯函数投影。
//! 只消费 pair 记录的 completion 计数与 raw 键集：不读 `job_path`、不反解
//! `record_id`、不复制 scrub／配对／守卫算法、不持久化 case。
//!
//! 码表成员 A 级（P69 pack 实读：android-12.0.0_r1／android-13.0.0_r1／
//! lineage-21.0；P92：android-16.0.0_r1 T16；2026-12-27 源码取证：android-17.0.0_r1 T17）。
//! 索引→列映射 T12/T13/T21 为 B 级（`source-registry.yaml:591` 引 `BatteryStats.java`
//! 写出源不在包内）；T16/T17 为 A 级（对应 tag `BatteryStats`＋`JobParameters` 源码直证）。
//! 一律按观测 `K_obs` 选表，未登记 K（如 K=13）保持 `no_table_for_k`，不补名、不凭 vers 选表。
//!
//! 精度：全程整数；`ppm = (num*1_000_000 + den/2) / den`；零分母一律 null＋原因，
//! 禁 f64 比例、禁百分比字符串、禁 `0/0` 伪装。

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::job_pairs::{JobPairRow, JobPairsSummary};
use crate::OutputError;

/// 契约面（jbc-diagnostics/v1；单文档 JSON＋单个 LF）。
pub const JBC_DIAGNOSTICS_FACE: &str = "jbc-diagnostics/v1";

/// android-12.0.0_r1 停止原因码表（K=11，成员 A 级；索引→列映射 B 级）。
pub const T12: &[&str] = &[
    "CANCELED",
    "CONSTRAINTS_NOT_SATISFIED",
    "PREEMPT",
    "TIMEOUT",
    "DEVICE_IDLE",
    "DEVICE_THERMAL",
    "RESTRICTED_BUCKET",
    "UNINSTALL",
    "DATA_CLEARED",
    "RTC_UPDATED",
    "SUCCESSFUL_FINISH",
];

/// android-13.0.0_r1 停止原因码表（K=12；索引 0 为 `UNKNOWN` 哨兵，其余同 T12）。
pub const T13: &[&str] = &[
    "UNKNOWN",
    "CANCELED",
    "CONSTRAINTS_NOT_SATISFIED",
    "PREEMPT",
    "TIMEOUT",
    "DEVICE_IDLE",
    "DEVICE_THERMAL",
    "RESTRICTED_BUCKET",
    "UNINSTALL",
    "DATA_CLEARED",
    "RTC_UPDATED",
    "SUCCESSFUL_FINISH",
];

/// lineage-21.0 停止原因码表（K=14；T13 后追加 USER_UI_STOP／ANR，无 wire 样本）。
pub const T21: &[&str] = &[
    "UNKNOWN",
    "CANCELED",
    "CONSTRAINTS_NOT_SATISFIED",
    "PREEMPT",
    "TIMEOUT",
    "DEVICE_IDLE",
    "DEVICE_THERMAL",
    "RESTRICTED_BUCKET",
    "UNINSTALL",
    "DATA_CLEARED",
    "RTC_UPDATED",
    "SUCCESSFUL_FINISH",
    "USER_UI_STOP",
    "ANR",
];

/// android-16.0.0_r1 停止原因码表（K=15；T21 后追加 TIMEOUT_ABANDONED，无 wire 样本）。
pub const T16: &[&str] = &[
    "UNKNOWN",
    "CANCELED",
    "CONSTRAINTS_NOT_SATISFIED",
    "PREEMPT",
    "TIMEOUT",
    "DEVICE_IDLE",
    "DEVICE_THERMAL",
    "RESTRICTED_BUCKET",
    "UNINSTALL",
    "DATA_CLEARED",
    "RTC_UPDATED",
    "SUCCESSFUL_FINISH",
    "USER_UI_STOP",
    "ANR",
    "TIMEOUT_ABANDONED",
];

/// android-17.0.0_r1 停止原因码表（K=16；T16 后追加 DEVICE_STATE_BATTERY_SAVER，有 K=16 wire 样本）。
/// 源码锚点：`JobParameters.java` `android-17.0.0_r1` blob `006526c7…`（成员行 154–169；`r2`/`android17-release`
/// 同源一致）与 `core/java/android/os/BatteryStats.java` L362/L4791–4803 按 `getJobStopReasonCodes()` 数组序写出；
/// 引入提交 `5cbade33932c…`（flag `enhanced_pending_and_stop_reasons_api`）纯末尾追加。wire 样本
/// `p7p-android17-dp11.checkin.scrubbed.txt` 129 行全 K=16（本样本索引 15 计数为 0，列在场如实登记）。
pub const T17: &[&str] = &[
    "UNKNOWN",
    "CANCELED",
    "CONSTRAINTS_NOT_SATISFIED",
    "PREEMPT",
    "TIMEOUT",
    "DEVICE_IDLE",
    "DEVICE_THERMAL",
    "RESTRICTED_BUCKET",
    "UNINSTALL",
    "DATA_CLEARED",
    "RTC_UPDATED",
    "SUCCESSFUL_FINISH",
    "USER_UI_STOP",
    "ANR",
    "TIMEOUT_ABANDONED",
    "DEVICE_STATE_BATTERY_SAVER",
];

/// 已登记码表（可执行事实源；registry 节为契约登记，p43 逐索引交叉核对防漂移）。
pub const REGISTERED_TABLES: &[(&str, &[&str])] = &[
    ("T12", T12),
    ("T13", T13),
    ("T21", T21),
    ("T16", T16),
    ("T17", T17),
];

/// 表状态（resolved|ambiguous|unresolved）。
const TABLE_RESOLVED: &str = "resolved";
const TABLE_AMBIGUOUS: &str = "ambiguous";
const TABLE_UNRESOLVED: &str = "unresolved";

/// 零分母原因（唯一允许的四种；不新增原因码）。
const REASON_NO_COMPLETION_EVIDENCE: &str = "no_completion_evidence";
const REASON_KDISAGREEMENT: &str = "k_disagreement_across_groups";
const REASON_INDEX_SET_PARTIAL: &str = "index_set_partial";
const REASON_NO_TABLE_FOR_K: &str = "no_table_for_k";
const REASON_MULTI_TABLE_SAME_K: &str = "multi_table_same_k";
const REASON_NO_PAIR_KEYS: &str = "no_pair_keys";
const REASON_NO_COMPLETION_GROUPS: &str = "no_completion_groups";
const REASON_NO_STOP_EVENTS: &str = "no_stop_events";
const REASON_TABLE_UNRESOLVED: &str = "table_unresolved";

/// universe：pair 记录数与 completion 观测/有效/丢弃/归并计数（loader 口径）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JbcUniverse {
    /// pair 记录数（= rows.len()）。
    pub pair_records: u64,
    /// state∈{paired,completion_only} 的记录数。
    pub completion_valid_records: u64,
    /// Σ 各行 completion_observed_count。
    pub observed: i64,
    /// Σ 各行 completion_source_count。
    pub source: i64,
    /// Σ 各行 completion_dropped_count。
    pub dropped: i64,
    /// completion_merged=true 的记录数。
    pub merged: u64,
}

/// 码表装配状态（状态机唯一出口；顺序不可换）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JbcTable {
    /// resolved|ambiguous|unresolved。
    pub state: String,
    /// 命中的码表 id（仅 resolved）。
    pub table_id: Option<String>,
    /// 样本级 K_obs（无任何 jbc stop_reason_count_* 键时 null）。
    pub k: Option<u64>,
    /// 未 resolved／ambiguous 的结构化原因；resolved 为 null。
    pub reason: Option<String>,
    /// `S` 恰 1 个元素时该索引集升序（含 partial），否则 null。
    pub index_set: Option<Vec<u64>>,
}

/// 单个指标（num/den/ppm + 零分母原因；整数口径）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JbcMetric {
    /// 分子（无分母语义时为 null，如逐索引份额总指标）。
    pub num: Option<u64>,
    /// 分母（零分母亦照实写 0）。
    pub den: Option<u64>,
    /// 百万分率（den=0 或非比例指标为 null）。
    pub ppm: Option<u64>,
    /// 零分母原因；den>0 时不得用此字段表示非比例语义。
    pub zero_denominator_reason: Option<String>,
    /// 指标类别：ratio/distribution_total/count。
    pub metric_kind: String,
    /// 非比例或当前不可计算的原因。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_applicable_reason: Option<String>,
}

/// 逐索引停止原因观测（零计数桶照列；未 resolved 不输出猜测码名）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JbcStopIndex {
    /// wire 索引（0-based，升序 0..K_obs）。
    pub index: u64,
    /// 该索引计数（completion_present 行求和）。
    pub count: u64,
    /// count/STOP_TOTAL 的 ppm（STOP_TOTAL=0 时 null）。
    pub ppm: Option<u64>,
    /// 码常量（仅 table.state=resolved；否则 null）。
    pub code: Option<String>,
    /// resolved|unresolved（与 table.state 一致）。
    pub name_state: String,
}

/// 证据等级三分量（本 PLAN 冻结）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JbcEvidenceGrade {
    /// code_table：A（resolved，P69 包实读）| unregistered。
    pub code_table: String,
    /// index_mapping：T16（K=15）与 T17（K=16）=A（BatteryStats＋JobParameters 源码直证）；其余=B（registry:591 引 BatteryStats.java，写出源不在包内）。
    pub index_mapping: String,
    /// metrics：恒 A（pair 记录值直接派生）。
    pub metrics: String,
}

/// 校准状态（样本不足，恒定 uncalibrated）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JbcCalibration {
    /// 恒 "uncalibrated"（不产出阈值/结论）。
    pub state: String,
}

/// jbc-diagnostics/v1 单文档（字段声明序即序列化序）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JbcDiagnostics {
    /// 契约面（jbc-diagnostics/v1）。
    pub face: String,
    /// 输入 source_id（loader hex）。
    pub source_id: String,
    /// 观测 reportVersion。
    pub report_version: Option<i64>,
    /// pair 记录数与 completion 观测计数。
    pub universe: JbcUniverse,
    /// 码表装配状态。
    pub table: JbcTable,
    /// 恰 5 键（字母序）：pair_coverage/completion_validity/
    /// completion_drop_ratio/stop_reason_share/success_finish_share。
    pub metrics: BTreeMap<String, JbcMetric>,
    /// 逐索引观测（index 升序 0..K_obs；k=null 时空数组）。
    pub stop_reason_share: Vec<JbcStopIndex>,
    /// 证据等级三分量。
    pub evidence_grade: JbcEvidenceGrade,
    /// 校准状态。
    pub calibration: JbcCalibration,
    /// 配对摘要六值（与 job-pairs 同源；不由诊断行重算）。
    pub pair_summary: JobPairsSummary,
}

fn corrupt(msg: impl std::fmt::Display) -> OutputError {
    OutputError::InputCorrupt(format!("jbc-diagnostics: {msg}"))
}

fn pair_summary_invariant(msg: impl std::fmt::Display) -> OutputError {
    OutputError::InputCorrupt(format!("jbc-diagnostics: pair_summary invariant: {msg}"))
}

/// 整数四舍五入 ppm；den=0 → None（禁 0/0 伪装）。
fn ppm(num: u64, den: u64) -> Option<u64> {
    if den == 0 {
        return None;
    }
    let n = u128::from(num) * 1_000_000 + u128::from(den) / 2;
    let q = n / u128::from(den);
    Some(u64::try_from(q).unwrap_or(u64::MAX))
}

/// 键校验（fail-closed：前缀缺失／后缀非十进制 u64 均 InputCorrupt）。
fn parse_key_index(key: &str) -> Result<u64, OutputError> {
    let suffix = key
        .strip_prefix("stop_reason_count_")
        .ok_or_else(|| corrupt(format!("键 {key:?} 不以 stop_reason_count_ 开头")))?;
    suffix
        .parse::<u64>()
        .map_err(|_| corrupt(format!("键 {key:?} 索引后缀非十进制 u64")))
}

fn known_state(state: &str) -> bool {
    matches!(
        state,
        "paired" | "scheduled_only" | "completion_only" | "invalid_only"
    )
}

fn completion_present(state: &str) -> bool {
    matches!(state, "paired" | "completion_only")
}

/// 码表内 SUCCESSFUL_FINISH 位置（四表各恰 1 个，单测断言）。
fn success_finish_index(codes: &[&str]) -> Option<usize> {
    codes.iter().position(|c| *c == "SUCCESSFUL_FINISH")
}

struct TableDecision<'a> {
    state: &'static str,
    table_id: Option<&'a str>,
    reason: Option<&'static str>,
    index_set: Option<Vec<u64>>,
}

/// 状态机（顺序不可换）：1 S=∅→no_completion_evidence；2 |S|>1→ambiguous(
/// k_disagreement_across_groups)；3 唯一 I≠{0..k-1}→index_set_partial；4 候选表
/// len==k：1→resolved／0→no_table_for_k／≥2→ambiguous(multi_table_same_k）。
/// 不一致守卫：K_obs=null 而 S≠∅ → InputCorrupt（先于歧义判定，不被遮蔽）。
fn decide_table<'a>(
    tables: &[(&'a str, &[&'a str])],
    sets: &BTreeSet<Vec<u64>>,
    k_obs: Option<u64>,
) -> Result<TableDecision<'a>, OutputError> {
    if sets.is_empty() {
        return Ok(TableDecision {
            state: TABLE_UNRESOLVED,
            table_id: None,
            reason: Some(REASON_NO_COMPLETION_EVIDENCE),
            index_set: None,
        });
    }
    let k = k_obs.ok_or_else(|| {
        corrupt("K_obs 为 null 但存在 completion 索引集（样本级键集与 pair 记录不一致）")
    })?;
    if sets.len() > 1 {
        return Ok(TableDecision {
            state: TABLE_AMBIGUOUS,
            table_id: None,
            reason: Some(REASON_KDISAGREEMENT),
            index_set: None,
        });
    }
    let index_set = sets.iter().next().cloned().unwrap_or_default();
    let full: Vec<u64> = (0..k).collect();
    if index_set != full {
        return Ok(TableDecision {
            state: TABLE_UNRESOLVED,
            table_id: None,
            reason: Some(REASON_INDEX_SET_PARTIAL),
            index_set: Some(index_set),
        });
    }
    let mut candidates = tables
        .iter()
        .filter(|(_, codes)| codes.len() as u64 == k)
        .map(|(id, _)| *id);
    match (candidates.next(), candidates.next()) {
        (Some(id), None) => Ok(TableDecision {
            state: TABLE_RESOLVED,
            table_id: Some(id),
            reason: None,
            index_set: Some(index_set),
        }),
        (None, _) => Ok(TableDecision {
            state: TABLE_UNRESOLVED,
            table_id: None,
            reason: Some(REASON_NO_TABLE_FOR_K),
            index_set: Some(index_set),
        }),
        (Some(_), Some(_)) => Ok(TableDecision {
            state: TABLE_AMBIGUOUS,
            table_id: None,
            reason: Some(REASON_MULTI_TABLE_SAME_K),
            index_set: Some(index_set),
        }),
    }
}

fn metric(num: Option<u64>, den: Option<u64>, reason: Option<&str>) -> JbcMetric {
    let ppm = match (num, den) {
        (Some(n), Some(d)) => ppm(n, d),
        _ => None,
    };
    let zero_denominator_reason = reason.filter(|_| den == Some(0)).map(str::to_string);
    let not_applicable_reason = if den.is_some_and(|d| d > 0) && num.is_none() {
        Some(reason.unwrap_or("numerator_not_applicable").to_string())
    } else {
        None
    };
    JbcMetric {
        num,
        den,
        ppm,
        zero_denominator_reason,
        metric_kind: "ratio".to_string(),
        not_applicable_reason,
    }
}

/// 诊断投影：pair 记录（P74 视图行）＋配对摘要＋样本级 K_obs → jbc-diagnostics/v1。
pub fn build_jbc_diagnostics(
    rows: &[JobPairRow],
    pair_summary: &JobPairsSummary,
    k_obs: Option<u64>,
    source_id: &str,
    report_version: Option<i64>,
) -> Result<JbcDiagnostics, OutputError> {
    build_with_tables(
        rows,
        pair_summary,
        k_obs,
        source_id,
        report_version,
        REGISTERED_TABLES,
    )
}

/// 可注入码表的构造入口（多同 K 表等不可达分支由单测注入，产品恒用
/// `REGISTERED_TABLES`）。
fn build_with_tables(
    rows: &[JobPairRow],
    pair_summary: &JobPairsSummary,
    k_obs: Option<u64>,
    source_id: &str,
    report_version: Option<i64>,
    tables: &[(&str, &[&str])],
) -> Result<JbcDiagnostics, OutputError> {
    let mut paired = 0u64;
    let mut scheduled_only = 0u64;
    let mut completion_only = 0u64;
    let mut invalid_only = 0u64;
    let mut merged = 0u64;
    let mut observed = 0i64;
    let mut source = 0i64;
    let mut dropped = 0i64;
    let mut sets: BTreeSet<Vec<u64>> = BTreeSet::new();
    let mut per_index: BTreeMap<u64, u64> = BTreeMap::new();
    let mut stop_total = 0u64;

    for row in rows {
        if !known_state(&row.state) {
            return Err(corrupt(format!("行 state 非法：{:?}", row.state)));
        }
        let mut indices = Vec::new();
        let mut row_counts: BTreeMap<u64, u64> = BTreeMap::new();
        let mut row_stop = 0u64;
        for (key, count) in &row.stop_reason_counts {
            let index = parse_key_index(key)?;
            if *count < 0 {
                return Err(corrupt(format!("字段 {key} 计数为负：{count}")));
            }
            indices.push(index);
            *row_counts.entry(index).or_insert(0) += *count as u64;
            row_stop += *count as u64;
        }
        indices.sort_unstable();
        indices.dedup();
        observed += row.completion_observed_count;
        source += row.completion_source_count;
        dropped += row.completion_dropped_count;
        match row.state.as_str() {
            "paired" => paired += 1,
            "scheduled_only" => scheduled_only += 1,
            "completion_only" => completion_only += 1,
            "invalid_only" => invalid_only += 1,
            _ => {}
        }
        if row.completion_merged {
            merged += 1;
        }
        if completion_present(&row.state) {
            // 空集也作为元素保留（跨行集合去重；不推断“从未发生”）。
            for (index, count) in &row_counts {
                *per_index.entry(*index).or_insert(0) += count;
            }
            sets.insert(indices);
            stop_total += row_stop;
        }
    }

    let decision = decide_table(tables, &sets, k_obs)?;
    let resolved_codes: Option<&[&str]> = decision.table_id.and_then(|id| {
        tables
            .iter()
            .find(|(tid, _)| *tid == id)
            .map(|(_, codes)| *codes)
    });

    let n = rows.len() as u64;
    let valid_records = paired
        .checked_add(completion_only)
        .ok_or_else(|| pair_summary_invariant("paired + completion_only overflow"))?;
    let drop_num = u64::try_from(dropped).unwrap_or(0);
    let drop_den = u64::try_from(observed).unwrap_or(0);
    let sf_num = match resolved_codes {
        Some(codes) => {
            success_finish_index(codes).map(|i| per_index.get(&(i as u64)).copied().unwrap_or(0))
        }
        None => None,
    };

    let mut metrics: BTreeMap<String, JbcMetric> = BTreeMap::new();
    metrics.insert(
        "pair_coverage".to_string(),
        metric(
            Some(paired),
            Some(n),
            if n == 0 {
                Some(REASON_NO_PAIR_KEYS)
            } else {
                None
            },
        ),
    );
    metrics.insert(
        "completion_validity".to_string(),
        metric(
            Some(valid_records),
            Some(n),
            if n == 0 {
                Some(REASON_NO_PAIR_KEYS)
            } else {
                None
            },
        ),
    );
    metrics.insert(
        "completion_drop_ratio".to_string(),
        metric(
            Some(drop_num),
            Some(drop_den),
            if drop_den == 0 {
                Some(REASON_NO_COMPLETION_GROUPS)
            } else {
                None
            },
        ),
    );
    let mut stop_reason_total = metric(
        None,
        Some(stop_total),
        if stop_total == 0 {
            Some(REASON_NO_STOP_EVENTS)
        } else {
            None
        },
    );
    stop_reason_total.metric_kind = "distribution_total".to_string();
    if stop_total > 0 {
        stop_reason_total.not_applicable_reason = Some("distribution_total_not_ratio".to_string());
    }
    metrics.insert("stop_reason_share".to_string(), stop_reason_total);
    metrics.insert(
        "success_finish_share".to_string(),
        if stop_total == 0 {
            metric(None, Some(0), Some(REASON_NO_STOP_EVENTS))
        } else {
            match sf_num {
                Some(num) => metric(Some(num), Some(stop_total), None),
                None => metric(None, Some(stop_total), Some(REASON_TABLE_UNRESOLVED)),
            }
        },
    );

    let name_state = decision.state;
    let mut shares = Vec::new();
    if let Some(k) = k_obs {
        for index in 0..k {
            let count = per_index.get(&index).copied().unwrap_or(0);
            let code = resolved_codes
                .and_then(|codes| codes.get(index as usize))
                .map(|c| (*c).to_string());
            shares.push(JbcStopIndex {
                index,
                count,
                ppm: ppm(count, stop_total),
                code,
                name_state: if name_state == TABLE_RESOLVED {
                    TABLE_RESOLVED.to_string()
                } else {
                    TABLE_UNRESOLVED.to_string()
                },
            });
        }
    }

    let state_sum = paired
        .checked_add(scheduled_only)
        .and_then(|v| v.checked_add(completion_only))
        .and_then(|v| v.checked_add(invalid_only))
        .ok_or_else(|| pair_summary_invariant("four-state sum overflow"))?;
    if state_sum != n {
        return Err(pair_summary_invariant(format!(
            "four-state sum {state_sum} != rows.len() {n}"
        )));
    }
    let summary_valid = pair_summary
        .paired
        .checked_add(pair_summary.completion_only)
        .ok_or_else(|| pair_summary_invariant("summary paired + completion_only overflow"))?;
    let summary_state_sum = summary_valid
        .checked_add(pair_summary.scheduled_only)
        .and_then(|v| v.checked_add(pair_summary.invalid_only))
        .ok_or_else(|| pair_summary_invariant("summary four-state sum overflow"))?;
    if summary_state_sum != n {
        return Err(pair_summary_invariant(format!(
            "summary four-state sum {summary_state_sum} != rows.len() {n}"
        )));
    }
    if summary_valid != valid_records {
        return Err(pair_summary_invariant(format!(
            "summary valid {summary_valid} != universe.completion_valid_records {valid_records}"
        )));
    }
    if pair_summary.merged_groups != merged {
        return Err(pair_summary_invariant(format!(
            "summary merged_groups {} != universe.merged {merged}",
            pair_summary.merged_groups
        )));
    }
    let dropped_groups = rows
        .iter()
        .filter(|row| row.completion_dropped_count > 0)
        .count() as u64;
    if pair_summary.dropped_completion_groups != dropped_groups {
        return Err(pair_summary_invariant(format!(
            "summary dropped_completion_groups {} != rows dropped>0 {dropped_groups}",
            pair_summary.dropped_completion_groups
        )));
    }

    Ok(JbcDiagnostics {
        face: JBC_DIAGNOSTICS_FACE.to_string(),
        source_id: source_id.to_string(),
        report_version,
        universe: JbcUniverse {
            pair_records: n,
            completion_valid_records: valid_records,
            observed,
            source,
            dropped,
            merged,
        },
        table: JbcTable {
            state: name_state.to_string(),
            table_id: decision.table_id.map(str::to_string),
            k: k_obs,
            reason: decision.reason.map(str::to_string),
            index_set: decision.index_set,
        },
        metrics,
        stop_reason_share: shares,
        evidence_grade: JbcEvidenceGrade {
            code_table: if name_state == TABLE_RESOLVED {
                "A".to_string()
            } else {
                "unregistered".to_string()
            },
            index_mapping: if matches!(decision.table_id, Some("T16" | "T17")) {
                "A".to_string()
            } else {
                "B".to_string()
            },
            metrics: "A".to_string(),
        },
        calibration: JbcCalibration {
            state: "uncalibrated".to_string(),
        },
        pair_summary: pair_summary.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        state: &str,
        observed: i64,
        source: i64,
        dropped: i64,
        merged: bool,
        counts: &[(u64, i64)],
    ) -> JobPairRow {
        let mut stop_reason_counts = BTreeMap::new();
        for (i, v) in counts {
            stop_reason_counts.insert(format!("stop_reason_count_{i}"), *v);
        }
        JobPairRow {
            record_id: format!("id-{state}-{observed}"),
            entity_key: "package|com.example.app|10001".to_string(),
            job_path: "app.job_pair[com.example.app/.J]".to_string(),
            state: state.to_string(),
            completion_observed_count: observed,
            completion_source_count: source,
            completion_dropped_count: dropped,
            completion_merged: merged,
            scheduled: None,
            stop_reason_counts,
        }
    }

    fn full(k: u64, count: i64) -> Vec<(u64, i64)> {
        (0..k).map(|i| (i, count)).collect()
    }

    fn summary_for(rows: &[JobPairRow]) -> JobPairsSummary {
        let mut s = JobPairsSummary::default();
        for r in rows {
            match r.state.as_str() {
                "paired" => s.paired += 1,
                "scheduled_only" => s.scheduled_only += 1,
                "completion_only" => s.completion_only += 1,
                _ => s.invalid_only += 1,
            }
            if r.completion_merged {
                s.merged_groups += 1;
            }
            if r.completion_dropped_count > 0 {
                s.dropped_completion_groups += 1;
            }
        }
        s
    }

    #[test]
    fn code_tables_have_one_successful_finish_at_frozen_index() {
        assert_eq!(T12.len(), 11);
        assert_eq!(T13.len(), 12);
        assert_eq!(T21.len(), 14);
        assert_eq!(T16.len(), 15);
        assert_eq!(T17.len(), 16);
        assert_eq!(success_finish_index(T12), Some(10));
        assert_eq!(success_finish_index(T13), Some(11));
        assert_eq!(success_finish_index(T21), Some(11));
        assert_eq!(success_finish_index(T16), Some(11));
        assert_eq!(success_finish_index(T17), Some(11));
        assert_eq!(T13[0], "UNKNOWN");
        assert_eq!(T21[12], "USER_UI_STOP");
        assert_eq!(T21[13], "ANR");
        assert_eq!(T16[14], "TIMEOUT_ABANDONED");
        assert_eq!(T17[1], "CANCELED");
        assert_eq!(T17[15], "DEVICE_STATE_BATTERY_SAVER");
        assert_eq!(
            T16,
            T21.iter()
                .copied()
                .chain(["TIMEOUT_ABANDONED"])
                .collect::<Vec<_>>()
                .as_slice()
        );
        assert_eq!(
            T17,
            T16.iter()
                .copied()
                .chain(["DEVICE_STATE_BATTERY_SAVER"])
                .collect::<Vec<_>>()
                .as_slice()
        );
        assert_eq!(
            REGISTERED_TABLES,
            &[
                ("T12", T12),
                ("T13", T13),
                ("T21", T21),
                ("T16", T16),
                ("T17", T17)
            ]
        );
        for (_, codes) in REGISTERED_TABLES {
            assert_eq!(
                codes.iter().filter(|c| **c == "SUCCESSFUL_FINISH").count(),
                1
            );
        }
        // 各表互不共享同一长度（当前 registry 每 K 仅一表）。
        let mut ks: Vec<usize> = REGISTERED_TABLES.iter().map(|(_, c)| c.len()).collect();
        ks.sort();
        ks.dedup();
        assert_eq!(ks.len(), REGISTERED_TABLES.len());
    }

    #[test]
    fn table_driven_k_selection_and_unregistered_k_stays_unresolved() {
        for (k, id, mapping) in [
            (11usize, "T12", "B"),
            (12, "T13", "B"),
            (14, "T21", "B"),
            (15, "T16", "A"),
            (16, "T17", "A"),
        ] {
            let mut counts = full(k as u64, 0);
            counts[0] = (0, 1);
            let rows = [row("paired", 1, 1, 0, false, &counts)];
            let d =
                build_jbc_diagnostics(&rows, &summary_for(&rows), Some(k as u64), "abc", Some(35))
                    .unwrap();
            assert_eq!(d.table.state, "resolved", "k={k}");
            assert_eq!(d.table.table_id.as_deref(), Some(id), "k={k}");
            assert_eq!(d.table.k, Some(k as u64), "k={k}");
            assert_eq!(d.evidence_grade.code_table, "A", "k={k}");
            assert_eq!(d.evidence_grade.index_mapping, mapping, "k={k}");
            assert_eq!(d.evidence_grade.metrics, "A", "k={k}");
        }

        for missing_k in [2u64, 13, 17] {
            let counts = full(missing_k, 0);
            let rows = [row("paired", 1, 1, 0, false, &counts)];
            let d =
                build_jbc_diagnostics(&rows, &summary_for(&rows), Some(missing_k), "abc", Some(35))
                    .unwrap();
            assert_eq!(d.table.state, "unresolved");
            assert_eq!(d.table.reason.as_deref(), Some("no_table_for_k"));
            assert_eq!(d.table.table_id, None);
            assert_eq!(d.stop_reason_share.len(), missing_k as usize);
            assert!(d
                .stop_reason_share
                .iter()
                .all(|s| s.code.is_none() && s.name_state == "unresolved"));
            assert_eq!(d.evidence_grade.code_table, "unregistered");
            assert_eq!(d.evidence_grade.index_mapping, "B");
        }
    }

    #[test]
    fn t17_positive_vector_maps_idx15_and_p7p_shaped_counts() {
        let mut counts = full(16, 0);
        counts[0] = (0, 26);
        counts[11] = (11, 291);
        counts[15] = (15, 28);
        let rows = [row("paired", 1, 1, 0, false, &counts)];
        let d =
            build_jbc_diagnostics(&rows, &summary_for(&rows), Some(16), "abc", Some(36)).unwrap();
        assert_eq!(d.table.state, "resolved");
        assert_eq!(d.table.table_id.as_deref(), Some("T17"));
        assert_eq!(d.table.k, Some(16));
        assert_eq!(d.table.reason, None);
        assert_eq!(d.table.index_set, Some((0..16).collect()));
        assert_eq!(d.stop_reason_share.len(), 16);
        for (i, share) in d.stop_reason_share.iter().enumerate() {
            assert_eq!(share.index, i as u64);
            assert_eq!(share.code.as_deref(), Some(T17[i]));
            assert_eq!(share.name_state, "resolved");
        }
        assert_eq!(
            d.stop_reason_share[15].code.as_deref(),
            Some("DEVICE_STATE_BATTERY_SAVER")
        );
        assert_eq!(d.stop_reason_share[15].count, 28);
        assert_eq!(d.metrics["stop_reason_share"].den, Some(345));
        assert_eq!(d.metrics["success_finish_share"].num, Some(291));
        assert_eq!(d.metrics["success_finish_share"].den, Some(345));
        assert_eq!(d.metrics["success_finish_share"].ppm, Some(843_478));
        assert_eq!(
            d.metrics["success_finish_share"].zero_denominator_reason,
            None
        );
        assert_eq!(d.evidence_grade.code_table, "A");
        assert_eq!(d.evidence_grade.index_mapping, "A");
        assert_eq!(d.evidence_grade.metrics, "A");

        // 真实 p7p 脱敏样本各索引计数和：26+26+1+1+291=345，索引 15 为 0。
        let p7p_like: Vec<(u64, i64)> = (0..16)
            .map(|i| {
                let v = match i {
                    0 | 1 => 26,
                    2 | 5 => 1,
                    11 => 291,
                    _ => 0,
                };
                (i, v)
            })
            .collect();
        let rows0 = [row("paired", 1, 1, 0, false, &p7p_like)];
        let d0 =
            build_jbc_diagnostics(&rows0, &summary_for(&rows0), Some(16), "abc", Some(36)).unwrap();
        assert_eq!(d0.table.table_id.as_deref(), Some("T17"));
        assert_eq!(d0.stop_reason_share[15].count, 0);
        assert_eq!(d0.stop_reason_share[15].ppm, Some(0));
        assert_eq!(d0.metrics["stop_reason_share"].den, Some(345));
        assert_eq!(d0.metrics["success_finish_share"].num, Some(291));
        assert_eq!(d0.metrics["success_finish_share"].ppm, Some(843_478));
    }

    #[test]
    fn t16_positive_vector_maps_idx14_and_metrics() {
        let mut counts = full(15, 0);
        counts[0] = (0, 1);
        counts[11] = (11, 4);
        counts[14] = (14, 5);
        let rows = [row("paired", 1, 1, 0, false, &counts)];
        let d =
            build_jbc_diagnostics(&rows, &summary_for(&rows), Some(15), "abc", Some(35)).unwrap();
        assert_eq!(d.table.state, "resolved");
        assert_eq!(d.table.table_id.as_deref(), Some("T16"));
        assert_eq!(d.table.k, Some(15));
        assert_eq!(d.table.index_set, Some((0..15).collect()));
        assert_eq!(d.stop_reason_share.len(), 15);
        for (i, share) in d.stop_reason_share.iter().enumerate() {
            assert_eq!(share.index, i as u64);
            assert_eq!(share.code.as_deref(), Some(T16[i]));
            assert_eq!(share.name_state, "resolved");
        }
        assert_eq!(
            d.stop_reason_share[11].code.as_deref(),
            Some("SUCCESSFUL_FINISH")
        );
        assert_eq!(d.stop_reason_share[11].count, 4);
        assert_eq!(d.stop_reason_share[11].ppm, Some(400_000));
        assert_eq!(
            d.stop_reason_share[14].code.as_deref(),
            Some("TIMEOUT_ABANDONED")
        );
        assert_eq!(d.stop_reason_share[14].count, 5);
        assert_eq!(d.stop_reason_share[14].ppm, Some(500_000));
        assert_eq!(d.metrics["stop_reason_share"].den, Some(10));
        assert_eq!(d.metrics["success_finish_share"].num, Some(4));
        assert_eq!(d.metrics["success_finish_share"].den, Some(10));
        assert_eq!(d.metrics["success_finish_share"].ppm, Some(400_000));
        assert_eq!(d.evidence_grade.code_table, "A");
        assert_eq!(d.evidence_grade.index_mapping, "A");
        assert_eq!(d.evidence_grade.metrics, "A");
    }

    #[test]
    fn empty_index_set_is_no_completion_evidence() {
        let rows = [
            row("scheduled_only", 0, 0, 0, false, &[]),
            row("scheduled_only", 0, 0, 0, false, &[]),
        ];
        let d = build_jbc_diagnostics(&rows, &summary_for(&rows), None, "abc", Some(35)).unwrap();
        assert_eq!(d.table.state, "unresolved");
        assert_eq!(d.table.reason.as_deref(), Some("no_completion_evidence"));
        assert_eq!(d.table.k, None);
        assert_eq!(d.table.index_set, None);
        assert!(d.stop_reason_share.is_empty());
        assert_eq!(d.universe.pair_records, 2);
        assert_eq!(d.metrics["pair_coverage"].num, Some(0));
        assert_eq!(d.metrics["pair_coverage"].den, Some(2));
        assert_eq!(d.metrics["pair_coverage"].ppm, Some(0));
        assert_eq!(d.metrics["completion_validity"].ppm, Some(0));
        assert_eq!(d.metrics["completion_drop_ratio"].num, Some(0));
        assert_eq!(d.metrics["completion_drop_ratio"].den, Some(0));
        assert_eq!(d.metrics["completion_drop_ratio"].ppm, None);
        assert_eq!(
            d.metrics["completion_drop_ratio"]
                .zero_denominator_reason
                .as_deref(),
            Some("no_completion_groups")
        );
        assert_eq!(d.metrics["stop_reason_share"].num, None);
        assert_eq!(d.metrics["stop_reason_share"].den, Some(0));
        assert_eq!(
            d.metrics["stop_reason_share"]
                .zero_denominator_reason
                .as_deref(),
            Some("no_stop_events")
        );
        assert_eq!(d.metrics["success_finish_share"].num, None);
        assert_eq!(d.metrics["success_finish_share"].den, Some(0));
        assert_eq!(
            d.metrics["success_finish_share"]
                .zero_denominator_reason
                .as_deref(),
            Some("no_stop_events")
        );
        assert_eq!(d.evidence_grade.code_table, "unregistered");
    }

    #[test]
    fn disagreeing_index_sets_win_over_partial_rule() {
        let rows = [
            row("paired", 1, 1, 0, false, &[(0, 1), (1, 1)]),
            row("completion_only", 1, 1, 0, false, &[(0, 1), (1, 1), (2, 1)]),
        ];
        let d =
            build_jbc_diagnostics(&rows, &summary_for(&rows), Some(3), "abc", Some(35)).unwrap();
        assert_eq!(d.table.state, "ambiguous");
        assert_eq!(
            d.table.reason.as_deref(),
            Some("k_disagreement_across_groups")
        );
        assert_eq!(d.table.index_set, None);
        assert_eq!(d.stop_reason_share.len(), 3);
        assert_eq!(d.stop_reason_share[0].count, 2);
        assert!(d.stop_reason_share.iter().all(|s| s.code.is_none()));
        assert!(d
            .stop_reason_share
            .iter()
            .all(|s| s.name_state == "unresolved"));
    }

    #[test]
    fn partial_index_set_is_unresolved_and_shares_kept() {
        let rows = [row("paired", 1, 1, 0, false, &[(0, 2), (1, 3)])];
        let d =
            build_jbc_diagnostics(&rows, &summary_for(&rows), Some(3), "abc", Some(35)).unwrap();
        assert_eq!(d.table.state, "unresolved");
        assert_eq!(d.table.reason.as_deref(), Some("index_set_partial"));
        assert_eq!(d.table.index_set, Some(vec![0, 1]));
        assert_eq!(d.table.k, Some(3));
        assert_eq!(d.stop_reason_share.len(), 3);
        assert_eq!(d.stop_reason_share[0].count, 2);
        assert_eq!(d.stop_reason_share[0].ppm, Some(400_000));
        assert_eq!(d.stop_reason_share[2].count, 0);
        assert_eq!(d.stop_reason_share[2].ppm, Some(0));
        assert!(d.stop_reason_share.iter().all(|s| s.code.is_none()));
        assert!(d
            .stop_reason_share
            .iter()
            .all(|s| s.name_state == "unresolved"));
        assert_eq!(d.metrics["success_finish_share"].num, None);
        assert_eq!(d.metrics["success_finish_share"].den, Some(5));
        assert_eq!(
            d.metrics["success_finish_share"].zero_denominator_reason,
            None
        );
        assert_eq!(
            d.metrics["success_finish_share"]
                .not_applicable_reason
                .as_deref(),
            Some("table_unresolved")
        );
    }

    #[test]
    fn missing_table_for_k_is_unresolved() {
        let rows = [row("paired", 1, 1, 0, false, &[(0, 3), (1, 4)])];
        let d =
            build_jbc_diagnostics(&rows, &summary_for(&rows), Some(2), "abc", Some(35)).unwrap();
        assert_eq!(d.table.state, "unresolved");
        assert_eq!(d.table.reason.as_deref(), Some("no_table_for_k"));
        assert_eq!(d.table.index_set, Some(vec![0, 1]));
        assert_eq!(d.stop_reason_share.len(), 2);
        assert_eq!(d.stop_reason_share[0].count, 3);
        assert_eq!(d.stop_reason_share[1].ppm, Some(571_429));
    }

    #[test]
    fn resolved_table_maps_codes_and_success_finish() {
        let mut counts = full(11, 0);
        counts[0] = (0, 246);
        counts[10] = (10, 286);
        counts[1] = (1, 5);
        counts[4] = (4, 17);
        let rows = [row("paired", 1, 1, 0, false, &counts)];
        let d =
            build_jbc_diagnostics(&rows, &summary_for(&rows), Some(11), "abc", Some(35)).unwrap();
        assert_eq!(d.table.state, "resolved");
        assert_eq!(d.table.table_id.as_deref(), Some("T12"));
        assert_eq!(d.table.reason, None);
        assert_eq!(d.table.index_set, Some((0..11).collect()));
        assert_eq!(d.stop_reason_share[0].code.as_deref(), Some("CANCELED"));
        assert_eq!(
            d.stop_reason_share[10].code.as_deref(),
            Some("SUCCESSFUL_FINISH")
        );
        assert_eq!(d.stop_reason_share[0].ppm, Some(444_043));
        assert_eq!(d.metrics["success_finish_share"].num, Some(286));
        assert_eq!(d.metrics["success_finish_share"].den, Some(554));
        assert_eq!(d.metrics["success_finish_share"].ppm, Some(516_245));
        assert_eq!(d.evidence_grade.code_table, "A");
        assert_eq!(d.evidence_grade.index_mapping, "B");
    }

    #[test]
    fn t12_t13_t21_outputs_stay_mapping_b() {
        for (k, sf_at, id) in [(11u64, 10u64, "T12"), (12, 11, "T13"), (14, 11, "T21")] {
            let mut counts = full(k, 0);
            counts[sf_at as usize] = (sf_at, 1);
            let rows = [row("paired", 1, 1, 0, false, &counts)];
            let d = build_jbc_diagnostics(&rows, &summary_for(&rows), Some(k), "abc", Some(35))
                .unwrap();
            assert_eq!(d.table.table_id.as_deref(), Some(id));
            assert_eq!(d.evidence_grade.code_table, "A");
            assert_eq!(d.evidence_grade.index_mapping, "B");
        }
    }

    #[test]
    fn multi_table_same_k_is_ambiguous() {
        static TA: &[&str] = &["A", "SUCCESSFUL_FINISH"];
        static TB: &[&str] = &["B", "SUCCESSFUL_FINISH"];
        static DUP: &[(&str, &[&str])] = &[("TA", TA), ("TB", TB)];
        let rows = [row("paired", 1, 1, 0, false, &[(0, 1), (1, 1)])];
        let d =
            build_with_tables(&rows, &summary_for(&rows), Some(2), "abc", Some(35), DUP).unwrap();
        assert_eq!(d.table.state, "ambiguous");
        assert_eq!(d.table.reason.as_deref(), Some("multi_table_same_k"));
        assert_eq!(d.table.index_set, Some(vec![0, 1]));
        assert!(d.stop_reason_share.iter().all(|s| s.code.is_none()));
    }

    #[test]
    fn unknown_state_key_and_negative_counts_are_corrupt() {
        let bad_state = [row("bogus", 0, 0, 0, false, &[])];
        assert!(matches!(
            build_jbc_diagnostics(&bad_state, &summary_for(&bad_state), None, "abc", None),
            Err(OutputError::InputCorrupt(_))
        ));
        let mut wrong_prefix = row("paired", 1, 1, 0, false, &[]);
        wrong_prefix
            .stop_reason_counts
            .insert("stop_count_0".to_string(), 1);
        assert!(matches!(
            build_jbc_diagnostics(
                std::slice::from_ref(&wrong_prefix),
                &summary_for(std::slice::from_ref(&wrong_prefix)),
                Some(1),
                "abc",
                None
            ),
            Err(OutputError::InputCorrupt(_))
        ));
        let mut non_numeric = row("paired", 1, 1, 0, false, &[]);
        non_numeric
            .stop_reason_counts
            .insert("stop_reason_count_x".to_string(), 1);
        assert!(matches!(
            build_jbc_diagnostics(
                std::slice::from_ref(&non_numeric),
                &summary_for(std::slice::from_ref(&non_numeric)),
                Some(1),
                "abc",
                None
            ),
            Err(OutputError::InputCorrupt(_))
        ));
        let negative = [row("paired", 1, 1, 0, false, &[(0, -1)])];
        assert!(matches!(
            build_jbc_diagnostics(&negative, &summary_for(&negative), Some(1), "abc", None),
            Err(OutputError::InputCorrupt(_))
        ));
    }

    #[test]
    fn k_obs_null_with_index_set_is_corrupt() {
        let rows = [row("paired", 1, 1, 0, false, &[(0, 1)])];
        assert!(matches!(
            build_jbc_diagnostics(&rows, &summary_for(&rows), None, "abc", None),
            Err(OutputError::InputCorrupt(_))
        ));
    }

    #[test]
    fn ppm_rounds_half_up_and_zero_denominator_is_null() {
        assert_eq!(ppm(0, 44), Some(0));
        assert_eq!(ppm(1, 3), Some(333_333));
        assert_eq!(ppm(2, 3), Some(666_667));
        assert_eq!(ppm(1, 2), Some(500_000));
        assert_eq!(ppm(286, 554), Some(516_245));
        assert_eq!(ppm(1, 0), None);
    }

    #[test]
    fn serialization_is_single_line_without_job_identity() {
        let rows = [row("paired", 1, 1, 0, false, &[(0, 1)])];
        let d =
            build_jbc_diagnostics(&rows, &summary_for(&rows), Some(1), "abc", Some(35)).unwrap();
        let json = crate::to_json_line(&d).unwrap();
        assert!(json.ends_with('\n'));
        assert_eq!(json.matches('\n').count(), 1);
        assert!(!json.contains("record_id"), "不得输出 record_id");
        assert!(!json.contains("app.job_pair["), "不得输出 job 名");
        assert!(json.contains("\"face\":\"jbc-diagnostics/v1\""));
        assert!(json.contains("\"calibration\":{\"state\":\"uncalibrated\"}"));
        let keys: Vec<&str> = d.metrics.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            vec![
                "completion_drop_ratio",
                "completion_validity",
                "pair_coverage",
                "stop_reason_share",
                "success_finish_share",
            ]
        );
        // 顶层字段顺序＝声明序。
        assert!(json.contains(
            "\"pair_summary\":{\"paired\":1,\"scheduled_only\":0,\"completion_only\":0,\"invalid_only\":0,\"merged_groups\":0,\"dropped_completion_groups\":0}"
        ));
        let order = [
            "\"face\"",
            "\"source_id\"",
            "\"report_version\"",
            "\"universe\"",
            "\"table\"",
            "\"metrics\"",
            "\"stop_reason_share\"",
            "\"evidence_grade\"",
            "\"calibration\"",
            "\"pair_summary\"",
        ];
        let mut last = 0;
        for key in order {
            let pos = json.find(key).expect(key);
            assert!(pos >= last, "{key} 顺序不符");
            last = pos;
        }
    }

    #[test]
    fn pair_summary_is_passed_through_not_recomputed() {
        let rows = [row("paired", 1, 1, 0, false, &[(0, 1)])];
        let summary = JobPairsSummary {
            completion_only: 1,
            ..JobPairsSummary::default()
        };
        let d = build_jbc_diagnostics(&rows, &summary, Some(1), "abc", Some(35)).unwrap();
        assert_eq!(d.pair_summary, summary);
        assert_eq!(d.universe.pair_records, 1);
        assert_eq!(d.metrics["pair_coverage"].num, Some(1));
    }

    #[test]
    fn empty_rows_zero_summary_is_valid_boundary() {
        let summary = JobPairsSummary::default();
        let d = build_jbc_diagnostics(&[], &summary, None, "abc", None).unwrap();
        assert_eq!(d.pair_summary, summary);
        assert_eq!(d.universe.pair_records, 0);
        assert_eq!(d.universe.completion_valid_records, 0);
        assert_eq!(d.table.state, "unresolved");
    }

    fn assert_pair_summary_invariant(result: Result<JbcDiagnostics, OutputError>) {
        match result {
            Err(OutputError::InputCorrupt(msg)) => assert!(
                msg.starts_with("jbc-diagnostics: pair_summary invariant:"),
                "unexpected message {msg}"
            ),
            other => panic!("expected pair_summary InputCorrupt, got {other:?}"),
        }
    }

    #[test]
    fn distribution_total_is_not_misreported_as_a_ratio_or_zero_denominator() {
        let rows = [row("paired", 1, 1, 0, false, &[(0, 2), (1, 1)])];
        let d =
            build_jbc_diagnostics(&rows, &summary_for(&rows), Some(2), "abc", Some(36)).unwrap();
        let total = &d.metrics["stop_reason_share"];
        assert_eq!(total.metric_kind, "distribution_total");
        assert_eq!(total.den, Some(3));
        assert_eq!(total.ppm, None);
        assert_eq!(total.zero_denominator_reason, None);
        assert_eq!(
            total.not_applicable_reason.as_deref(),
            Some("distribution_total_not_ratio")
        );
        assert_eq!(d.stop_reason_share[0].ppm, Some(666_667));
    }

    #[test]
    fn pair_summary_invariants_reject_mismatch_and_overflow() {
        let rows = [
            row("paired", 1, 1, 0, true, &[(0, 1)]),
            row("scheduled_only", 0, 0, 0, false, &[]),
        ];
        let mut bad_sum = summary_for(&rows);
        bad_sum.invalid_only = 1;
        assert_pair_summary_invariant(build_jbc_diagnostics(&rows, &bad_sum, Some(1), "abc", None));

        let mut bad_valid = summary_for(&rows);
        bad_valid.paired = 0;
        bad_valid.scheduled_only = 2;
        assert_pair_summary_invariant(build_jbc_diagnostics(
            &rows,
            &bad_valid,
            Some(1),
            "abc",
            None,
        ));

        let mut bad_merged = summary_for(&rows);
        bad_merged.merged_groups = 0;
        assert_pair_summary_invariant(build_jbc_diagnostics(
            &rows,
            &bad_merged,
            Some(1),
            "abc",
            None,
        ));

        let dropped_rows = [row("paired", 1, 1, 2, false, &[(0, 1)])];
        let mut bad_dropped = summary_for(&dropped_rows);
        bad_dropped.dropped_completion_groups = 0;
        assert_pair_summary_invariant(build_jbc_diagnostics(
            &dropped_rows,
            &bad_dropped,
            Some(1),
            "abc",
            None,
        ));

        let mut overflow = summary_for(&rows);
        overflow.paired = u64::MAX;
        overflow.completion_only = 1;
        assert_pair_summary_invariant(build_jbc_diagnostics(
            &rows,
            &overflow,
            Some(1),
            "abc",
            None,
        ));
    }
}
