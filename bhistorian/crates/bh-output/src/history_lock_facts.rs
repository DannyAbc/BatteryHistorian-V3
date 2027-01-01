//! v36 history 唤醒锁共享事实对象（SSOT；纯函数、零 IO、零原始文本重解析）。
//!
//! 输入只消费已解析/已封装的 canonical 对象：
//! - `history_records`：P62 history 投影记录（`system/app.history.event`）；
//! - `checkin_records`：checkin 投影 canonical 记录（`app.wakelock` 聚合真值）；
//! - `clear_times_us` / `overflow_time_us` / `skipped_history_lines`：CLI 在 P61
//!   `history-events/v1` 已解析事件流上提取的边界与跳过计数。
//!
//! v36 wire 语义（AOSP 主源锚点）：
//! - `w`＝`STATE_WAKE_LOCK_FLAG`（`mWakeLockNesting == 0` 翻转的系统全局布尔位，
//!   `BatteryStatsImpl` noteStart/StopWakeLocked；非单锁获取/释放配对）；
//!   `printBitDescriptions` 在 `!didWake && wakelockTag != null` 时于任意历史行追加
//!   裸 `,w=<idx>` → 裸 `w` 是 tag 观察，**不**开区间、**不**闭区间、**不**重置起点；
//!   `-w=<idx>` 的 tag 也不保证等于某次 acquire 的 tag。`w` 区间只代表系统全局位，
//!   实体恒为系统级，绝不按 tag 归属到单锁。
//! - `Ewl`（`wake_lock_in` PoolEvent）：`tr` 为 `+`/`-` 的迁移仅在 `mRecordAllHistory`
//!   开启时发射；裸 `Ewl=<idx>`（`tr` 空）＝summary 起始 active-event tracker 快照
//!   （表示该锁在汇总开始前已活跃，**起点未知**，不是快照时刻 acquire）。因此：
//!   快照期间出现 `-` 属「快照在持锁释放、起点未知」→ 不产出区间也不计 orphan；
//!   快照在 `Held` 期间出现不重启起点。锁身份用事件时刻已解析的 `(pool_uid, pool_string)`
//!   而非 `pool_idx`（`hsp` 索引可重定义/复用）；同一锁重复 `+`、无法解释的 `-`、
//!   池未解析或 `skipped_history_lines > 0` 均记为流状态不一致。
//! - 未闭合 `w`/`Ewl` 会话一律不向后投影到窗末/OVERFLOW 前；RESET/START 清态边界
//!   处未闭合段只记 `censored`/boundary 计数，不进入闭合持锁区间集合。

use std::collections::BTreeMap;

use bh_record::{RecordValue, StandardRecord};

/// 默认停用原因码：锁状态机未通过一致性/对账门验证前，规则默认不评估出区间 finding。
pub const REASON_RULE_PENDING_VALIDATION: &str = "RULE_PENDING_VALIDATION";
/// 事件流状态机一致性验证失败（跳行/重复 acquire/孤儿释放/未解析池身份/重叠区间）。
pub const REASON_LOCK_STATE_INCONSISTENT: &str = "LOCK_STATE_INCONSISTENT";
/// checkin 对账真值缺失或对应字段版本/跟踪不可用（fail-closed）。
pub const REASON_RECONCILIATION_UNAVAILABLE: &str = "RECONCILIATION_UNAVAILABLE";
/// 重建会话与 checkin 单次最长/累计/次数或物理窗口上界矛盾。
pub const REASON_RECONCILIATION_MISMATCH: &str = "RECONCILIATION_MISMATCH";

const M_SYS: &str = "system.history.event";
const M_APP: &str = "app.history.event";
const APP_WL_METRIC: &str = "app.wakelock";

/// 对账容差下限（ms）：吸收 wire/checkin 微秒四舍五入到 ms 及窗口边界舍入。
pub const RECONCILE_MIN_TOLERANCE_MSEC: i64 = 1_000;

/// 对账相对容差分母（1/50＝2%）。
pub const RECONCILE_TOLERANCE_DIVISOR: i64 = 50;

pub fn reconcile_tolerance_ms(base_ms: i64) -> i64 {
    RECONCILE_MIN_TOLERANCE_MSEC.max(base_ms / RECONCILE_TOLERANCE_DIVISOR)
}

/// 系统全局 `w` 位的闭合区间（`entity` 语义恒为系统全局，不归属单锁）。
#[derive(Debug, Clone, PartialEq)]
pub struct GlobalWakelockInterval {
    pub start_us: i64,
    pub end_us: i64,
    pub start_record_id: String,
    pub end_record_id: String,
    pub start_pool_index: Option<i64>,
    pub end_pool_index: Option<i64>,
    /// 仅 RESET/START 清态边界右截断为 true；流末未闭合不会入列。
    pub censored: bool,
}

/// 窗内 tag 观察分段（仅供 Power Insights Top5/应用榜观察展示，非独占单锁持有区间）。
#[derive(Debug, Clone, PartialEq)]
pub struct WakelockTagSegment {
    pub pool_uid: Option<i64>,
    pub tag: String,
    pub start_us: i64,
    pub end_us: i64,
    pub eligible: bool,
}

/// `Ewl` 显式 `+`→`-` 闭合锁会话（非删失、按 `(full_uid, lock_name)` 不重叠）。
#[derive(Debug, Clone, PartialEq)]
pub struct EwlLockInterval {
    pub entity_key: String,
    pub metric_name: String,
    pub full_uid: i64,
    pub lock_name: String,
    pub pool_index: i64,
    pub start_us: i64,
    pub end_us: i64,
    pub start_record_id: String,
    pub end_record_id: String,
}

/// checkin `app.wakelock` 单锁聚合真值（保留 apportioned 与 actual 两列差异）。
#[derive(Debug, Clone, PartialEq)]
pub struct CheckinLockAggregate {
    pub uid: i64,
    pub lock_name: String,
    /// `partial_max_duration_msec`（-1 未跟踪哨兵已滤为 None）。
    pub max_single_msec: Option<i64>,
    /// `partial_total_duration_msec` 原值（0/-1 可能为未跟踪或 OEM 占位）。
    pub total_actual_msec: Option<i64>,
    /// `partial_time_msec`（pooled/apportioned 分摊时间，非实际独占时长）。
    pub total_apportioned_msec: Option<f64>,
    /// `partial_count`。
    pub count: Option<i64>,
}

impl CheckinLockAggregate {
    /// 物理不变量过滤后的非分摊实际总时长上界：`>0` 且不小于单次最长持有。
    pub fn usable_actual_total_msec(&self) -> Option<i64> {
        self.total_actual_msec
            .filter(|t| *t > 0 && *t >= self.max_single_msec.unwrap_or(0))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReconcileError {
    pub reason_code: &'static str,
    pub detail: String,
}

/// 已封存 history + checkin 唤醒锁事实（规则、Power 卡片、Timeline 外置口径面板共用）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HistoryLockFacts {
    pub window_start_us: Option<i64>,
    pub window_end_us: Option<i64>,
    pub global_flag_intervals: Vec<GlobalWakelockInterval>,
    pub window_tag_segments: Vec<WakelockTagSegment>,
    pub ewl_closed_intervals: Vec<EwlLockInterval>,
    pub ewl_event_count: u64,
    pub ewl_snapshot_count: u64,
    pub ewl_unclosed_acquire_count: u64,
    pub ewl_boundary_censored_count: u64,
    pub ewl_orphan_release_count: u64,
    pub ewl_duplicate_acquire_count: u64,
    pub ewl_unresolved_event_count: u64,
    pub w_orphan_release_count: u64,
    pub skipped_history_lines: u64,
    pub checkin_locks: Vec<CheckinLockAggregate>,
    pub checkin_apportioned_total_msec: Option<f64>,
    pub checkin_actual_total_msec: Option<i64>,
}

impl HistoryLockFacts {
    pub fn global_flag_non_censored_total_ms(&self) -> i64 {
        self.global_flag_intervals
            .iter()
            .filter(|iv| !iv.censored)
            .map(|iv| (iv.end_us - iv.start_us).max(0) / 1_000)
            .sum()
    }

    /// `Ewl` 事件流状态机一致性门（规则级预检；未过门整规则 skip，不出部分区间）。
    pub fn ewl_consistency_error(&self) -> Option<String> {
        if self.skipped_history_lines > 0 {
            return Some(format!(
                "history stream skipped {} line(s); wakelock transitions may be missing",
                self.skipped_history_lines
            ));
        }
        if self.ewl_orphan_release_count > 0 {
            return Some(format!(
                "{} Ewl releases have no matching acquire or prior active snapshot",
                self.ewl_orphan_release_count
            ));
        }
        if self.ewl_duplicate_acquire_count > 0 {
            return Some(format!(
                "{} duplicate Ewl acquire transitions observed while lock already active",
                self.ewl_duplicate_acquire_count
            ));
        }
        if self.ewl_unresolved_event_count > 0 {
            return Some(format!(
                "{} Ewl transitions lack a resolved pool index, uid, or lock name",
                self.ewl_unresolved_event_count
            ));
        }
        None
    }

    pub fn checkin_stat(&self, uid: i64, lock_name: &str) -> Option<&CheckinLockAggregate> {
        self.checkin_locks
            .iter()
            .find(|s| s.uid == uid && s.lock_name == lock_name)
    }

    /// checkin 对账门：对参与候选结论的闭合会话逐把锁做必要物理条件核验。
    ///
    /// `sessions` 可以是全部相关闭合会话或其中候选子集；由于子集时长和/次数不超过
    /// 全集，子集和 `<=` checkin 全窗（或更大 since-charged 域）上界是必要不变量，
    /// 不会因为只验证候选子集而误杀真持有。任一不满足即返回 Err（调用方整规则 skip）。
    pub fn reconcile_ewl_sessions(
        &self,
        sessions: &[EwlLockInterval],
    ) -> Result<(), ReconcileError> {
        if let Some(detail) = self.ewl_consistency_error() {
            return Err(ReconcileError {
                reason_code: REASON_LOCK_STATE_INCONSISTENT,
                detail,
            });
        }

        let mut by_lock: BTreeMap<(i64, &str), Vec<&EwlLockInterval>> = BTreeMap::new();
        for iv in sessions {
            if iv.end_us <= iv.start_us {
                return Err(ReconcileError {
                    reason_code: REASON_LOCK_STATE_INCONSISTENT,
                    detail: "non-positive reconstructed Ewl session interval".to_string(),
                });
            }
            by_lock
                .entry((iv.full_uid, iv.lock_name.as_str()))
                .or_default()
                .push(iv);
        }

        let window_span_ms = match (self.window_start_us, self.window_end_us) {
            (Some(a), Some(b)) if b >= a => Some((b - a) / 1_000),
            _ => None,
        };

        for ((uid, name), mut group) in by_lock {
            group.sort_by_key(|iv| (iv.start_us, iv.end_us, &iv.start_record_id));
            for pair in group.windows(2) {
                if pair[1].start_us < pair[0].end_us {
                    return Err(ReconcileError {
                        reason_code: REASON_LOCK_STATE_INCONSISTENT,
                        detail: format!(
                            "overlapping reconstructed sessions for lock uid={uid} name=\"{name}\""
                        ),
                    });
                }
            }

            if self.checkin_locks.is_empty()
                || !self
                    .checkin_locks
                    .iter()
                    .any(|s| s.max_single_msec.is_some())
            {
                return Err(ReconcileError {
                    reason_code: REASON_RECONCILIATION_UNAVAILABLE,
                    detail: "canonical checkin app.wakelock max duration ground truth unavailable"
                        .to_string(),
                });
            }
            let Some(stat) = self.checkin_stat(uid, name) else {
                return Err(ReconcileError {
                    reason_code: REASON_RECONCILIATION_MISMATCH,
                    detail: format!(
                        "reconstructed lock uid={uid} name=\"{name}\" has no matching checkin app.wakelock record"
                    ),
                });
            };
            let Some(max_ms) = stat.max_single_msec else {
                return Err(ReconcileError {
                    reason_code: REASON_RECONCILIATION_UNAVAILABLE,
                    detail: format!(
                        "checkin app.wakelock partial_max_duration_msec unavailable for uid={uid} name=\"{name}\""
                    ),
                });
            };
            let tol = reconcile_tolerance_ms(max_ms);
            let mut group_hold_ms: i128 = 0;
            for iv in &group {
                let hold_ms = (iv.end_us - iv.start_us) / 1_000;
                group_hold_ms += hold_ms as i128;
                if hold_ms > max_ms.saturating_add(tol) {
                    return Err(ReconcileError {
                        reason_code: REASON_RECONCILIATION_MISMATCH,
                        detail: format!(
                            "lock uid={uid} name=\"{name}\" session hold {hold_ms}ms exceeds checkin partial_max_duration_msec {max_ms}ms (tolerance {tol}ms)"
                        ),
                    });
                }
                if let Some(span_ms) = window_span_ms {
                    let span_tol = reconcile_tolerance_ms(span_ms.max(1));
                    if hold_ms > span_ms.saturating_add(span_tol) {
                        return Err(ReconcileError {
                            reason_code: REASON_RECONCILIATION_MISMATCH,
                            detail: format!(
                                "lock uid={uid} name=\"{name}\" session hold {hold_ms}ms exceeds physical observed window span {span_ms}ms"
                            ),
                        });
                    }
                }
            }

            if let Some(total_ms) = stat.usable_actual_total_msec() {
                let total_tol = reconcile_tolerance_ms(total_ms);
                let limit = (total_ms + total_tol) as i128;
                if group_hold_ms > limit {
                    return Err(ReconcileError {
                        reason_code: REASON_RECONCILIATION_MISMATCH,
                        detail: format!(
                            "lock uid={uid} name=\"{name}\" reconstructed hold sum {}ms exceeds checkin partial_total_duration_msec {total_ms}ms (tolerance {total_tol}ms)",
                            group_hold_ms
                        ),
                    });
                }
            }
            if let Some(count) = stat.count {
                if group.len() as i64 > count {
                    return Err(ReconcileError {
                        reason_code: REASON_RECONCILIATION_MISMATCH,
                        detail: format!(
                            "lock uid={uid} name=\"{name}\" reconstructed session count {} exceeds checkin partial_count {count}",
                            group.len()
                        ),
                    });
                }
            }
        }
        Ok(())
    }
}

struct TokenEv<'a> {
    t_us: i64,
    tr: String,
    seq: i64,
    token_idx: i64,
    rec: &'a StandardRecord,
}

fn num_value(rec: &StandardRecord, key: &str) -> Option<f64> {
    crate::findings::num_value(rec, key)
}

fn int_value(rec: &StandardRecord, key: &str) -> Option<i64> {
    match rec.values.get(key) {
        Some(RecordValue::Int(v)) => Some(*v),
        _ => num_value(rec, key)
            .filter(|v| v.fract() == 0.0)
            .map(|v| v as i64),
    }
}

fn pool_index_of(rec: &StandardRecord) -> Option<i64> {
    int_value(rec, "pool_index")
}

fn pool_uid_of(rec: &StandardRecord) -> Option<i64> {
    if let Some(u) = match rec.values.get("pool_uid") {
        Some(RecordValue::Int(u)) => Some(*u),
        _ => None,
    } {
        return Some(u);
    }
    let raw = match rec.values.get("pool_uid_raw") {
        Some(RecordValue::Str(s)) => s.as_str(),
        _ => return None,
    };
    if let Ok(uid) = raw.parse::<i64>() {
        return Some(uid);
    }
    let rest = raw.strip_prefix('u')?;
    let digits_end = rest.find(|c: char| !c.is_ascii_digit())?;
    let user: i64 = rest[..digits_end].parse().ok()?;
    let app = bh_history::app_id_from_string(raw).ok()? as i64;
    if user < 0 || app < 0 {
        return None;
    }
    user.checked_mul(100_000)?.checked_add(app)
}

fn pool_name_of(rec: &StandardRecord) -> Option<String> {
    match rec.values.get("pool_string") {
        Some(RecordValue::Str(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn token_str(rec: &StandardRecord) -> String {
    match rec.values.get("token") {
        Some(RecordValue::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

fn transition_of(rec: &StandardRecord) -> String {
    match rec.values.get("transition") {
        Some(RecordValue::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

fn collect_token_events<'a>(
    records: &'a [StandardRecord],
    token: &str,
    overflow_time_us: Option<i64>,
) -> Vec<TokenEv<'a>> {
    let mut out: Vec<TokenEv<'a>> = records
        .iter()
        .filter(|r| r.order_key.metric_name == M_SYS || r.order_key.metric_name == M_APP)
        .filter(|r| token_str(r) == token)
        .filter_map(|r| {
            r.time
                .filter(|tp| overflow_time_us.is_none_or(|o| tp.value_us < o))
                .map(|tp| TokenEv {
                    t_us: tp.value_us,
                    tr: transition_of(r),
                    seq: num_value(r, "source_event_seq").unwrap_or(f64::MAX) as i64,
                    token_idx: num_value(r, "token_index").unwrap_or(f64::MAX) as i64,
                    rec: r,
                })
        })
        .collect();
    out.sort_by(|a, b| {
        (a.t_us, a.seq, a.token_idx, a.rec.id.to_hex()).cmp(&(
            b.t_us,
            b.seq,
            b.token_idx,
            b.rec.id.to_hex(),
        ))
    });
    out
}

fn sorted_clears(clear_times_us: &[i64]) -> Vec<i64> {
    let mut clears = clear_times_us.to_vec();
    clears.sort_unstable();
    clears.dedup();
    clears
}

/// 窗内 tag 观察分段（Power 观察口径专用；未闭合不投影到窗末；同刻按原始 token 序）。
pub fn build_window_tag_segments(
    records: &[StandardRecord],
    window_end_us: Option<i64>,
    evidence_gate: bool,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
) -> Vec<WakelockTagSegment> {
    struct Held {
        pool_uid: Option<i64>,
        tag: String,
        start_us: i64,
    }
    let evs = collect_token_events(records, "w", overflow_time_us);
    let clears = sorted_clears(clear_times_us);
    let mut out = Vec::new();
    let mut held: Option<Held> = None;
    let close = |held: &mut Option<Held>, end_us: i64, out: &mut Vec<WakelockTagSegment>| {
        if let Some(h) = held.take() {
            let end = window_end_us.map_or(end_us, |w| end_us.min(w));
            if end > h.start_us {
                let pool_uid = h.pool_uid;
                out.push(WakelockTagSegment {
                    pool_uid,
                    tag: h.tag,
                    start_us: h.start_us,
                    end_us: end,
                    eligible: pool_uid.is_some_and(|u| u >= 0),
                });
            }
        }
    };
    let mut ci = 0usize;
    for ev in &evs {
        while ci < clears.len() && clears[ci] <= ev.t_us {
            close(&mut held, clears[ci], &mut out);
            ci += 1;
        }
        if ev.tr == "+" || ev.tr.is_empty() {
            if pool_index_of(ev.rec).is_none() {
                continue;
            }
            if held.is_some() {
                if ev.tr.is_empty() || evidence_gate {
                    close(&mut held, ev.t_us, &mut out);
                } else {
                    held.take();
                }
            }
            held = Some(Held {
                pool_uid: pool_uid_of(ev.rec),
                tag: pool_name_of(ev.rec).unwrap_or_default(),
                start_us: ev.t_us,
            });
        } else if ev.tr == "-" {
            close(&mut held, ev.t_us, &mut out);
        }
    }
    while ci < clears.len() {
        close(&mut held, clears[ci], &mut out);
        ci += 1;
    }
    out
}

enum EwlOpen<'a> {
    Snapshot,
    Held {
        start_us: i64,
        rec: &'a StandardRecord,
        pool_index: i64,
    },
}

/// 从 canonical 记录一次性构建已封存锁事实对象。
pub fn build_history_lock_facts(
    history_records: &[StandardRecord],
    checkin_records: &[StandardRecord],
    skipped_history_lines: u64,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
) -> HistoryLockFacts {
    let window = crate::summary_window(history_records);
    let eff_end = match overflow_time_us {
        Some(t) => Some(t - 1),
        None => window.to,
    };
    let clears = sorted_clears(clear_times_us);
    let w_evs = collect_token_events(history_records, "w", overflow_time_us);

    // 1. 全局 `w` 布尔位区间（+ 开、- 闭；裸 w 不动状态；流末未闭合不外推）。
    let mut global_flag_intervals = Vec::new();
    let mut w_held: Option<(i64, &StandardRecord, Option<i64>)> = None;
    let mut w_orphan_release_count = 0u64;
    let mut ci = 0usize;
    for ev in &w_evs {
        while ci < clears.len() && clears[ci] <= ev.t_us {
            if let Some((start_us, start_rec, start_pool)) = w_held.take() {
                if clears[ci] > start_us {
                    global_flag_intervals.push(GlobalWakelockInterval {
                        start_us,
                        end_us: clears[ci],
                        start_record_id: start_rec.id.to_hex(),
                        end_record_id: start_rec.id.to_hex(),
                        start_pool_index: start_pool,
                        end_pool_index: None,
                        censored: true,
                    });
                }
            }
            ci += 1;
        }
        match ev.tr.as_str() {
            "+" => {
                if w_held.is_none() {
                    w_held = Some((ev.t_us, ev.rec, pool_index_of(ev.rec)));
                }
            }
            "-" => {
                if let Some((start_us, start_rec, start_pool)) = w_held.take() {
                    if ev.t_us > start_us {
                        global_flag_intervals.push(GlobalWakelockInterval {
                            start_us,
                            end_us: ev.t_us,
                            start_record_id: start_rec.id.to_hex(),
                            end_record_id: ev.rec.id.to_hex(),
                            start_pool_index: start_pool,
                            end_pool_index: pool_index_of(ev.rec),
                            censored: false,
                        });
                    }
                } else {
                    w_orphan_release_count += 1;
                }
            }
            _ => {}
        }
    }
    while ci < clears.len() {
        if let Some((start_us, start_rec, start_pool)) = w_held.take() {
            if clears[ci] > start_us {
                global_flag_intervals.push(GlobalWakelockInterval {
                    start_us,
                    end_us: clears[ci],
                    start_record_id: start_rec.id.to_hex(),
                    end_record_id: start_rec.id.to_hex(),
                    start_pool_index: start_pool,
                    end_pool_index: None,
                    censored: true,
                });
            }
        }
        ci += 1;
    }
    global_flag_intervals.sort_by_key(|iv| (iv.start_us, iv.end_us));

    // 2. 窗内 tag 观察分段（共享给 Power 观察口径，与全局位区间显式分字段命名）。
    let window_tag_segments = build_window_tag_segments(
        history_records,
        eff_end,
        skipped_history_lines > 0,
        &clears,
        overflow_time_us,
    );

    // 3. `Ewl` 每锁状态机（键＝事件时刻解析的 (full_uid, lock_name)，不用 pool_idx）。
    let ewl_evs = collect_token_events(history_records, "Ewl", overflow_time_us);
    let ewl_event_count = ewl_evs.len() as u64;
    let mut open: BTreeMap<(i64, String), EwlOpen<'_>> = BTreeMap::new();
    let mut ewl_closed_intervals = Vec::new();
    let mut ewl_snapshot_count = 0u64;
    let mut ewl_boundary_censored_count = 0u64;
    let mut ewl_orphan_release_count = 0u64;
    let mut ewl_duplicate_acquire_count = 0u64;
    let mut ewl_unresolved_event_count = 0u64;

    let identity_of = |rec: &StandardRecord| -> Option<(i64, String, i64)> {
        Some((pool_uid_of(rec)?, pool_name_of(rec)?, pool_index_of(rec)?))
    };

    let mut ci = 0usize;
    for ev in &ewl_evs {
        while ci < clears.len() && clears[ci] <= ev.t_us {
            ewl_boundary_censored_count += open
                .values()
                .filter(|v| matches!(v, EwlOpen::Held { .. }))
                .count() as u64;
            open.clear();
            ci += 1;
        }
        match ev.tr.as_str() {
            "" => {
                ewl_snapshot_count += 1;
                if let Some((uid, name, _)) = identity_of(ev.rec) {
                    open.entry((uid, name)).or_insert(EwlOpen::Snapshot);
                }
            }
            "+" => {
                let Some((uid, name, idx)) = identity_of(ev.rec) else {
                    ewl_unresolved_event_count += 1;
                    continue;
                };
                match open.entry((uid, name)) {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert(EwlOpen::Held {
                            start_us: ev.t_us,
                            rec: ev.rec,
                            pool_index: idx,
                        });
                    }
                    std::collections::btree_map::Entry::Occupied(_) => {
                        ewl_duplicate_acquire_count += 1;
                    }
                }
            }
            "-" => {
                let Some((uid, name, _)) = identity_of(ev.rec) else {
                    ewl_unresolved_event_count += 1;
                    continue;
                };
                match open.remove(&(uid, name.clone())) {
                    Some(EwlOpen::Held {
                        start_us,
                        rec,
                        pool_index,
                    }) => {
                        if ev.t_us > start_us {
                            ewl_closed_intervals.push(EwlLockInterval {
                                entity_key: rec.order_key.entity_key.0.clone(),
                                metric_name: rec.order_key.metric_name.clone(),
                                full_uid: uid,
                                lock_name: name,
                                pool_index,
                                start_us,
                                end_us: ev.t_us,
                                start_record_id: rec.id.to_hex(),
                                end_record_id: ev.rec.id.to_hex(),
                            });
                        }
                    }
                    Some(EwlOpen::Snapshot) => {}
                    None => ewl_orphan_release_count += 1,
                }
            }
            _ => {}
        }
    }
    while ci < clears.len() {
        ewl_boundary_censored_count += open
            .values()
            .filter(|v| matches!(v, EwlOpen::Held { .. }))
            .count() as u64;
        open.clear();
        ci += 1;
    }
    let ewl_unclosed_acquire_count = open
        .values()
        .filter(|v| matches!(v, EwlOpen::Held { .. }))
        .count() as u64;
    ewl_closed_intervals
        .sort_by_key(|iv| (iv.full_uid, iv.lock_name.clone(), iv.start_us, iv.end_us));

    // 4. checkin `app.wakelock` 聚合真值（只读 canonical 投影记录）。
    let mut checkin_locks: Vec<CheckinLockAggregate> = checkin_records
        .iter()
        .filter(|r| r.order_key.metric_name == APP_WL_METRIC)
        .filter_map(|r| {
            let uid = r
                .order_key
                .entity_key
                .0
                .split('|')
                .nth(2)?
                .parse::<i64>()
                .ok()?;
            let lock_name = pool_name_of(r).or_else(|| match r.values.get("name") {
                Some(RecordValue::Str(s)) if !s.is_empty() => Some(s.clone()),
                _ => None,
            })?;
            Some(CheckinLockAggregate {
                uid,
                lock_name,
                max_single_msec: num_value(r, "partial_max_duration_msec")
                    .filter(|v| v.is_finite() && *v >= 0.0 && *v <= i64::MAX as f64)
                    .map(|v| v as i64),
                total_actual_msec: num_value(r, "partial_total_duration_msec")
                    .filter(|v| v.is_finite() && *v >= 0.0 && *v <= i64::MAX as f64)
                    .map(|v| v as i64),
                total_apportioned_msec: num_value(r, "partial_time_msec")
                    .filter(|v| v.is_finite() && *v >= 0.0),
                count: num_value(r, "partial_count")
                    .filter(|v| v.is_finite() && *v >= 0.0 && *v <= i64::MAX as f64)
                    .map(|v| v as i64),
            })
        })
        .collect();
    checkin_locks.sort_by_key(|s| (s.uid, s.lock_name.clone()));
    checkin_locks.dedup_by(|a, b| a.uid == b.uid && a.lock_name == b.lock_name);

    let checkin_apportioned_total_msec = if checkin_locks.is_empty()
        || !checkin_locks
            .iter()
            .any(|s| s.total_apportioned_msec.is_some())
    {
        None
    } else {
        Some(
            checkin_locks
                .iter()
                .filter_map(|s| s.total_apportioned_msec)
                .sum(),
        )
    };
    let actual_sum: Vec<i64> = checkin_locks
        .iter()
        .filter_map(CheckinLockAggregate::usable_actual_total_msec)
        .collect();
    let checkin_actual_total_msec = if actual_sum.is_empty() {
        None
    } else {
        Some(actual_sum.iter().sum())
    };

    HistoryLockFacts {
        window_start_us: window.from,
        window_end_us: eff_end,
        global_flag_intervals,
        window_tag_segments,
        ewl_closed_intervals,
        ewl_event_count,
        ewl_snapshot_count,
        ewl_unclosed_acquire_count,
        ewl_boundary_censored_count,
        ewl_orphan_release_count,
        ewl_duplicate_acquire_count,
        ewl_unresolved_event_count,
        w_orphan_release_count,
        skipped_history_lines,
        checkin_locks,
        checkin_apportioned_total_msec,
        checkin_actual_total_msec,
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
    use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};

    #[allow(clippy::too_many_arguments)]
    fn rec(
        id: u8,
        seq: i64,
        metric: &str,
        entity: &str,
        token: &str,
        tr: &str,
        t_ms: i64,
        extra: Vec<(&str, RecordValue)>,
    ) -> StandardRecord {
        let scope = AggregationScope::since_charged();
        let t_us = t_ms * 1000;
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: Some(t_us),
            entity_key: EntityKey(entity.to_string()),
            record_kind: RecordKind::Sample,
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([9; 32]),
            record_id: Id32([id; 32]),
        };
        let mut values = BTreeMap::new();
        values.insert("token".into(), RecordValue::Str(token.to_string()));
        if !tr.is_empty() {
            values.insert("transition".into(), RecordValue::Str(tr.to_string()));
        }
        values.insert("source_event_seq".into(), RecordValue::Int(seq));
        values.insert("token_index".into(), RecordValue::Int(0));
        for (k, v) in extra {
            values.insert(k.to_string(), v);
        }
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: Some(TimePoint::new(
                Clock::WallClock,
                t_us,
                SegmentId(0),
                TimeQuality::Exact,
            )),
            values,
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    fn ewl(
        id: u8,
        seq: i64,
        uid: i64,
        tr: &str,
        name: &str,
        pool_idx: i64,
        t_ms: i64,
    ) -> StandardRecord {
        rec(
            id,
            seq,
            "app.history.event",
            &format!("uid|{uid}|0"),
            "Ewl",
            tr,
            t_ms,
            vec![
                ("pool_uid", RecordValue::Int(uid)),
                ("pool_string", RecordValue::Str(name.to_string())),
                ("pool_index", RecordValue::Int(pool_idx)),
            ],
        )
    }

    fn checkin_wl(
        uid: i64,
        name: &str,
        max_ms: i64,
        total_ms: i64,
        ptime_ms: f64,
        count: i64,
    ) -> StandardRecord {
        rec(
            200,
            0,
            APP_WL_METRIC,
            &format!("package|com.example|{uid}|{name}"),
            "",
            "",
            0,
            vec![
                ("name", RecordValue::Str(name.to_string())),
                ("partial_max_duration_msec", RecordValue::Int(max_ms)),
                ("partial_total_duration_msec", RecordValue::Int(total_ms)),
                ("partial_time_msec", RecordValue::Float(ptime_ms)),
                ("partial_count", RecordValue::Float(count as f64)),
            ],
        )
    }

    #[test]
    fn global_w_flag_ignores_bare_w_and_unclosed_not_projected() {
        let recs = vec![
            rec(
                1,
                0,
                M_SYS,
                "",
                "w",
                "+",
                0,
                vec![("pool_index", RecordValue::Int(1))],
            ),
            // 裸 w= 不是新 acquire，也不重启全局位起点
            rec(
                2,
                1,
                M_SYS,
                "",
                "w",
                "",
                1_000,
                vec![("pool_index", RecordValue::Int(2))],
            ),
            rec(
                3,
                2,
                M_SYS,
                "",
                "w",
                "-",
                2_000,
                vec![("pool_index", RecordValue::Int(9))],
            ),
            // 第二个 +w 到结束无 -w：不投影到窗末
            rec(
                4,
                3,
                M_SYS,
                "",
                "w",
                "+",
                2_500,
                vec![("pool_index", RecordValue::Int(3))],
            ),
            rec(
                5,
                4,
                M_SYS,
                "",
                "Bl",
                "",
                9_000,
                vec![("num", RecordValue::Int(90))],
            ),
        ];
        let facts = build_history_lock_facts(&recs, &[], 0, &[], None);
        assert_eq!(facts.global_flag_intervals.len(), 1);
        assert_eq!(facts.global_flag_intervals[0].start_us, 0);
        assert_eq!(facts.global_flag_intervals[0].end_us, 2_000_000);
        assert!(!facts.global_flag_intervals[0].censored);
        assert_eq!(facts.global_flag_non_censored_total_ms(), 2_000);
        // tag 分段有 2 段闭合（+w→bare w、bare w→-w），未闭合 +w 不投影
        assert_eq!(facts.window_tag_segments.len(), 2);
    }

    #[test]
    fn same_timestamp_follows_source_event_seq_not_canonical_order() {
        let mut close = rec(1, 1, M_SYS, "", "w", "-", 0, vec![]);
        close.order_key.record_id = Id32([1; 32]);
        close.id = close.order_key.record_id;
        let open = rec(
            200,
            0,
            M_SYS,
            "",
            "w",
            "+",
            0,
            vec![("pool_index", RecordValue::Int(1))],
        );
        // canonical 数组序把 close 排前面；正确顺序应看 source_event_seq：open(seq 0) 在 close(seq 1) 前
        let recs = vec![close, open];
        let facts = build_history_lock_facts(&recs, &[], 0, &[], None);
        assert!(
            facts.global_flag_intervals.is_empty(),
            "0ms 区间不产出持锁时长"
        );
        assert_eq!(
            facts.w_orphan_release_count, 0,
            "release 在 open 之后到达，非孤儿释放"
        );
    }

    #[test]
    fn ewl_snapshot_is_not_acquire_and_does_not_restart_held_start() {
        let recs = vec![
            // 汇总开始前的活跃快照：起点未知，后续释放不产区间也不计孤儿
            ewl(1, 0, 10127, "", "preheld", 10, 0),
            ewl(2, 1, 10127, "-", "preheld", 10, 3_600_000),
            // 显式 + 后中间出现裸快照：起点保持原始 acquire 时间
            ewl(3, 2, 1000, "+", "WxLock", 11, 10_000),
            ewl(4, 3, 1000, "", "WxLock", 11, 1_200_000),
            ewl(5, 4, 1000, "-", "WxLock", 11, 2_000_000),
        ];
        let facts = build_history_lock_facts(&recs, &[], 0, &[], None);
        assert_eq!(facts.ewl_closed_intervals.len(), 1);
        assert_eq!(facts.ewl_closed_intervals[0].start_us, 10_000_000);
        assert_eq!(facts.ewl_closed_intervals[0].end_us, 2_000_000_000);
        assert_eq!(facts.ewl_snapshot_count, 2);
        assert_eq!(facts.ewl_orphan_release_count, 0);
        assert!(facts.ewl_consistency_error().is_none());
    }

    #[test]
    fn ewl_pool_index_reuse_does_not_cross_pair_locks() {
        // pool_idx=7 先属于 uid 1000 的 LockA，后被重定义给 uid 2000 的 LockB；
        // 若按 pool_idx 配对会把 LockA 的起点接到 LockB 的释放上。
        let recs = vec![
            ewl(1, 0, 1000, "+", "LockA", 7, 0),
            ewl(2, 1, 2000, "+", "LockB", 7, 1_000),
            ewl(3, 2, 2000, "-", "LockB", 7, 2_000),
        ];
        let facts = build_history_lock_facts(&recs, &[], 0, &[], None);
        assert_eq!(facts.ewl_closed_intervals.len(), 1);
        assert_eq!(facts.ewl_closed_intervals[0].lock_name, "LockB");
        assert_eq!(facts.ewl_closed_intervals[0].full_uid, 2000);
        assert_eq!(
            facts.ewl_unclosed_acquire_count, 1,
            "LockA 未闭合，不向后外推"
        );
        assert_eq!(facts.ewl_orphan_release_count, 0);
    }

    #[test]
    fn ewl_duplicate_acquire_and_skipped_lines_fail_consistency() {
        let recs = vec![
            ewl(1, 0, 1000, "+", "L", 1, 0),
            ewl(2, 1, 1000, "+", "L", 1, 1_000),
            ewl(3, 2, 1000, "-", "L", 1, 2_000),
        ];
        let f = build_history_lock_facts(&recs, &[], 0, &[], None);
        assert_eq!(f.ewl_closed_intervals.len(), 1);
        assert_eq!(f.ewl_duplicate_acquire_count, 1);
        assert!(f.ewl_consistency_error().is_some());

        let clean = vec![
            ewl(1, 0, 1000, "+", "L", 1, 0),
            ewl(2, 1, 1000, "-", "L", 1, 2_000),
        ];
        let f2 = build_history_lock_facts(&clean, &[], 5, &[], None);
        assert!(f2.ewl_consistency_error().unwrap().contains("skipped 5"));
    }

    #[test]
    fn reconcile_blocks_wechat_two_hour_against_500ms_checkin_max() {
        let history = vec![
            ewl(1, 0, 10123, "+", "WeChatLock", 5, 0),
            ewl(2, 1, 10123, "-", "WeChatLock", 5, 7_200_000),
        ];
        let checkin = vec![checkin_wl(10123, "WeChatLock", 500, 3_650, 3_650.0, 4)];
        let facts = build_history_lock_facts(&history, &checkin, 0, &[], None);
        assert_eq!(facts.ewl_closed_intervals.len(), 1);
        let err = facts
            .reconcile_ewl_sessions(&facts.ewl_closed_intervals)
            .unwrap_err();
        assert_eq!(err.reason_code, REASON_RECONCILIATION_MISMATCH);
        assert!(err.detail.contains("partial_max_duration_msec 500ms"));

        // 真实短会话（≤ max + 容差）则通过对账门
        let short_hist = vec![
            ewl(1, 0, 10123, "+", "WeChatLock", 5, 0),
            ewl(2, 1, 10123, "-", "WeChatLock", 5, 450),
        ];
        let f2 = build_history_lock_facts(&short_hist, &checkin, 0, &[], None);
        assert!(f2.reconcile_ewl_sessions(&f2.ewl_closed_intervals).is_ok());
    }

    #[test]
    fn reconcile_requires_ground_truth_and_checks_total_and_count() {
        let history = vec![
            ewl(1, 0, 10123, "+", "L", 5, 0),
            ewl(2, 1, 10123, "-", "L", 5, 900_000),
        ];
        let no_checkin = build_history_lock_facts(&history, &[], 0, &[], None);
        assert_eq!(
            no_checkin
                .reconcile_ewl_sessions(&no_checkin.ewl_closed_intervals)
                .unwrap_err()
                .reason_code,
            REASON_RECONCILIATION_UNAVAILABLE
        );

        // 两段各 900s（均 ≤ max=1000s），但合计 1800s 超过可信非分摊 total=1100s → MISMATCH
        let two_sessions = vec![
            ewl(1, 0, 10123, "+", "L", 5, 0),
            ewl(2, 1, 10123, "-", "L", 5, 900_000),
            ewl(3, 2, 10123, "+", "L", 5, 1_000_000),
            ewl(4, 3, 10123, "-", "L", 5, 1_900_000),
        ];
        let low_total = vec![checkin_wl(10123, "L", 1_000_000, 1_100_000, 10_000.0, 5)];
        let f = build_history_lock_facts(&two_sessions, &low_total, 0, &[], None);
        assert_eq!(
            f.reconcile_ewl_sessions(&f.ewl_closed_intervals)
                .unwrap_err()
                .reason_code,
            REASON_RECONCILIATION_MISMATCH
        );

        // 次数上界：2 段会话但 checkin partial_count=1 → MISMATCH
        let count_one = vec![checkin_wl(10123, "L", 1_000_000, 3_000_000, 10_000.0, 1)];
        let f_count = build_history_lock_facts(&two_sessions, &count_one, 0, &[], None);
        assert_eq!(
            f_count
                .reconcile_ewl_sessions(&f_count.ewl_closed_intervals)
                .unwrap_err()
                .reason_code,
            REASON_RECONCILIATION_MISMATCH
        );

        // total=0（OEM 未跟踪占位）时不把 0 当硬上限，仍可仅凭 max/count 通过
        let zero_total = vec![checkin_wl(10123, "L", 1_000_000, 0, 400_000.0, 5)];
        let f2 = build_history_lock_facts(&history, &zero_total, 0, &[], None);
        assert_eq!(f2.checkin_actual_total_msec, None);
        assert!(f2.reconcile_ewl_sessions(&f2.ewl_closed_intervals).is_ok());
    }
}
