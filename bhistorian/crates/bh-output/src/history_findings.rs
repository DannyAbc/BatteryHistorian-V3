//! history-findings（P63／B2 规则消费 history 投影；owner D1＝甲2 独立车道）。
//!
//! 车道＝CLI `history-findings`（每批新 CLI）消费 P62 history 投影记录，
//! stdout＝findings/v1 JSON（**schema 复用零改动**）；不入共享 `derive_findings`
//! /seal/extract-records/HTML/ai-context（既有面零漂移；P61/P62 独立车道哲学＋
//! P65 D7 教训）。
//!
//! 规则（Bl 时序 2 项＋B2 4 项声明；阈值＝登记候选常量，启发式·事实比较·非因果断言）：
//! - B-CHG-ANOMALY：充电状态恒定的相邻 Bl 电平回落；
//! - B-DSG-RAPID：放电状态恒定的相邻 Bl 快速掉电；
//! - B-SCREEN-OFF-DRAIN：灭屏会话（-S→+S）Bl 掉电率；
//! - B-KWL-SESSION：默认跳过（`RULE_PENDING_VALIDATION`）；opt-in 后仅用共享
//!   `history_lock_facts` 的 `Ewl` 显式闭合、每锁不重叠会话，并强制过流一致性门＋
//!   checkin `app.wakelock` 对账门（原子 skip，不输出部分结论）；
//! - B-DOZE-INTRUSION：默认跳过（`RULE_PENDING_VALIDATION`）；opt-in 后仅用
//!   `Sd`/`di` Doze 会话的不相交并集与 `Ewl` 闭合锁会话求重叠，同样强制对账门；
//! - B-WAKEUP-STORM：wr/Ewa 事件时间聚簇。
//!
//! v36 wire 语义红线（取代旧 D2=B tag 配对假设）：
//! - `w` 是 `mWakeLockNesting>0` 的系统全局布尔位；裸 `w=val`（`!didWake && wakelockTag != null`
//!   时打印）不是新 acquire 也不是可靠的锁切换信号，绝不据此重启持锁起点或归属单锁；
//! - 裸 `Ewl=val`（tr 空）是 summary 起始 active-event 快照（起点未知），不是 acquire；
//! - 未闭合锁会话一律不向后投影到窗末/OVERFLOW 前，也不生成满段 Doze intrusion；
//! - 全部对外锁结论与锁区间消费 `history_lock_facts` 单一事实对象。
//!
//! 时间域红线（P36 §4.1）：全部比较在 time_us 同域；未锚定（time None）记录
//! 不入区间/会话/聚簇＋PARTIAL_DATA 显式登记。缺失不填 0、不猜值（ADR-D7）。
//! 确定性：无当前时间/随机 ID；事件序＝(time_us, source_event_seq, token_index)；
//! finding_id＝`<rule_id>-<NNN>`（稳定序内每规则 001 起，findings.rs 先例）。

use std::collections::BTreeMap;

use bh_query::AggNumber;
use bh_record::{RecordValue, StandardRecord};

use crate::findings::{
    cap_findings, derived_num, finding_severity, normalize_finding_severity, num_value,
    rule_disabled_detail, severity_rank, skip, Finding, FindingsCase, FindingsReport, RuleDecl,
    SkippedRule, FINDINGS_SCHEMA_VERSION, FINDING_EVIDENCE_LIMIT, MAX_FINDINGS, RULE_B_CHG,
    RULE_B_DSG, RULE_DISABLED,
};
use crate::history_lock_facts::{
    EwlLockInterval, HistoryLockFacts, REASON_LOCK_STATE_INCONSISTENT,
    REASON_RULE_PENDING_VALIDATION,
};
use crate::rule_config::HistoryRuleConfig;
use crate::summary_window;

/// 规则 ID（登记常量）。
pub const RULE_B2_SCREEN: &str = "B-SCREEN-OFF-DRAIN";
/// 规则 ID（登记常量）。
pub const RULE_B2_KWL: &str = "B-KWL-SESSION";
/// 规则 ID（登记常量）。
pub const RULE_B2_DOZE: &str = "B-DOZE-INTRUSION";
/// 规则 ID（登记常量）。
pub const RULE_B2_WAKE: &str = "B-WAKEUP-STORM";

/// B-SCREEN-OFF-DRAIN：灭屏会话最小掉电率（百分点/小时；候选常量，预演校准）。
pub const SCREEN_OFF_MIN_RATE_PCT_PER_HOUR: f64 = 3.0;
/// B-SCREEN-OFF-DRAIN：灭屏会话最小时长（ms；噪声门）。
pub const SCREEN_OFF_MIN_SESSION_MSEC: i64 = 600_000;
/// B-SCREEN-OFF-DRAIN：灭屏会话最小掉幅（百分点；DSG 噪声门先例）。
pub const SCREEN_OFF_MIN_DROP_PCT: f64 = 2.0;
/// B-KWL-SESSION：单 uid 连续持有最小 ms（KWL_MIN_WAKELOCK_MSEC 先例）。
pub const KWL_SESSION_MIN_HOLD_MSEC: i64 = 1_800_000;
/// B-DOZE-INTRUSION：doze 会话内 wakelock 侵入最小持有（ms；候选常量）。
pub const DOZE_INTRUSION_MIN_HOLD_MSEC: i64 = 60_000;
/// B-WAKEUP-STORM：聚簇最小事件数（真机预演校准：cheetah standby 最大簇 40、
/// mate40p-d0 最大 39 → 100/10min 待机零误报；Mi10 重度多日使用保留极端簇）。
pub const WAKEUP_STORM_MIN_COUNT: usize = 100;
/// B-WAKEUP-STORM：聚簇滑窗（ms；候选常量）。
pub const WAKEUP_STORM_WINDOW_MSEC: i64 = 600_000;
/// Bl 相邻点物理合理性上限：满电量 10 分钟；超过时只登记数据异常。
pub const STEP_MAX_RATE_PCT_PER_HOUR: f64 = 600.0;

const M_SYS: &str = "system.history.event";
const M_APP: &str = "app.history.event";

/// token 事件视图（time_us 同域；未锚定记录不入流）。
struct Ev<'a> {
    t_us: i64,
    tr: String,
    rec: &'a StandardRecord,
}

fn str_value(rec: &StandardRecord, key: &str) -> String {
    match rec.values.get(key) {
        Some(RecordValue::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

/// 收集指定 token 的带时间事件，按原始事件序与行内 token 序排列。
/// 老记录缺少排序字段时以 record_id 兜底；新记录不再以来源哈希重排同刻事件。
/// OVERFLOW 后事件不入流（冻结 AnalyzeHistory 在首个 OVERFLOW 停止分析）。
fn token_events<'a>(
    records: &'a [StandardRecord],
    tokens: &[&str],
    overflow_time_us: Option<i64>,
) -> Vec<Ev<'a>> {
    let mut out: Vec<Ev<'a>> = records
        .iter()
        .filter(|r| r.order_key.metric_name == M_SYS || r.order_key.metric_name == M_APP)
        .filter(|r| {
            let t = str_value(r, "token");
            tokens.iter().any(|k| *k == t)
        })
        .filter_map(|r| {
            r.time
                .filter(|tp| overflow_time_us.is_none_or(|o| tp.value_us < o))
                .map(|tp| Ev {
                    t_us: tp.value_us,
                    tr: str_value(r, "transition"),
                    rec: r,
                })
        })
        .collect();
    out.sort_by(|a, b| {
        let seq = |ev: &Ev| num_value(ev.rec, "source_event_seq").unwrap_or(f64::MAX) as i64;
        let token = |ev: &Ev| num_value(ev.rec, "token_index").unwrap_or(f64::MAX) as i64;
        (a.t_us, seq(a), token(a), a.rec.id.to_hex()).cmp(&(
            b.t_us,
            seq(b),
            token(b),
            b.rec.id.to_hex(),
        ))
    });
    out
}

/// 状态旗会话（-S→+S 灭屏／+Sd→-Sd doze；enter/exit 由极性定义）。
struct Session<'a> {
    start_us: i64,
    end_us: i64,
    start_rec: &'a StandardRecord,
    end_rec: &'a StandardRecord,
    censored: bool,
}

/// 会话配对：off_tr 开始、on_tr 结束；重复同态忽略；RESET/START 边界闭会话
/// （右删失）＋态清空；末会话右删失到窗末。
fn build_sessions<'a>(
    evs: &[Ev<'a>],
    off_tr: &str,
    on_tr: &str,
    window_end_us: Option<i64>,
    clear_times_us: &[i64],
) -> Vec<Session<'a>> {
    let mut out = Vec::new();
    let mut open: Option<(&'a StandardRecord, i64)> = None;
    let mut state: Option<bool> = None; // true＝on/active
    let mut clears: Vec<i64> = clear_times_us.to_vec();
    clears.sort_unstable();
    let mut ci = 0usize;
    let mut last_rec: Option<&'a StandardRecord> = None;
    for ev in evs {
        while ci < clears.len() && clears[ci] <= ev.t_us {
            if let Some((srec, st)) = open.take() {
                out.push(Session {
                    start_us: st,
                    end_us: clears[ci],
                    start_rec: srec,
                    end_rec: last_rec.unwrap_or(srec),
                    censored: true,
                });
            }
            state = None;
            ci += 1;
        }
        let is_on = ev.tr == on_tr;
        let is_off = ev.tr == off_tr;
        if !is_on && !is_off {
            continue;
        }
        if state == Some(is_on) {
            continue; // 重复同态
        }
        state = Some(is_on);
        if is_off {
            open = Some((ev.rec, ev.t_us));
        } else if let Some((srec, st)) = open.take() {
            out.push(Session {
                start_us: st,
                end_us: ev.t_us,
                start_rec: srec,
                end_rec: ev.rec,
                censored: false,
            });
        }
        last_rec = Some(ev.rec);
    }
    while ci < clears.len() {
        if let Some((srec, st)) = open.take() {
            out.push(Session {
                start_us: st,
                end_us: clears[ci],
                start_rec: srec,
                end_rec: last_rec.unwrap_or(srec),
                censored: true,
            });
        }
        ci += 1;
    }
    if let (Some((srec, st)), Some(end)) = (open, window_end_us) {
        let end_rec = last_rec.expect("open implies prior event");
        out.push(Session {
            start_us: st,
            end_us: end,
            start_rec: srec,
            end_rec,
            censored: true,
        });
    }
    out
}

struct DozeSession<'a> {
    session: Session<'a>,
    source: &'static str,
}

fn build_di_sessions<'a>(
    evs: &[Ev<'a>],
    window_end_us: Option<i64>,
    clear_times_us: &[i64],
) -> (Vec<DozeSession<'a>>, u64) {
    let mut out = Vec::new();
    let mut open: Option<(&'a StandardRecord, i64, &'static str)> = None;
    let mut current: Option<&'static str> = None;
    let mut clears = clear_times_us.to_vec();
    clears.sort_unstable();
    let mut ci = 0usize;
    let mut last_rec: Option<&'a StandardRecord> = None;
    let mut unknown = 0u64;
    for ev in evs {
        while ci < clears.len() && clears[ci] <= ev.t_us {
            if let Some((rec, start, source)) = open.take() {
                out.push(DozeSession {
                    session: Session {
                        start_us: start,
                        end_us: clears[ci],
                        start_rec: rec,
                        end_rec: last_rec.unwrap_or(rec),
                        censored: true,
                    },
                    source,
                });
            }
            current = None;
            ci += 1;
        }
        let raw = str_value(ev.rec, "value");
        let mode = match (raw.as_str(), ev.tr.as_str()) {
            ("full", _) | ("deep", _) => Some("device_idle_full"),
            ("light", _) => Some("device_idle_light"),
            ("off", _) => Some("device_idle_off"),
            ("", "+") => Some("device_idle_full"),
            ("", "-") => Some("device_idle_off"),
            _ => None,
        };
        let Some(mode) = mode else {
            unknown += 1;
            continue;
        };
        if current == Some(mode) {
            last_rec = Some(ev.rec);
            continue;
        }
        if let Some((rec, start, source)) = open.take() {
            out.push(DozeSession {
                session: Session {
                    start_us: start,
                    end_us: ev.t_us,
                    start_rec: rec,
                    end_rec: ev.rec,
                    censored: false,
                },
                source,
            });
        }
        current = Some(mode);
        open = match mode {
            "device_idle_full" | "device_idle_light" => Some((ev.rec, ev.t_us, mode)),
            _ => None,
        };
        last_rec = Some(ev.rec);
    }
    while ci < clears.len() {
        if let Some((rec, start, source)) = open.take() {
            out.push(DozeSession {
                session: Session {
                    start_us: start,
                    end_us: clears[ci],
                    start_rec: rec,
                    end_rec: last_rec.unwrap_or(rec),
                    censored: true,
                },
                source,
            });
        }
        ci += 1;
    }
    if let (Some((rec, start, source)), Some(end)) = (open, window_end_us) {
        out.push(DozeSession {
            session: Session {
                start_us: start,
                end_us: end,
                start_rec: rec,
                end_rec: last_rec.unwrap_or(rec),
                censored: true,
            },
            source,
        });
    }
    (out, unknown)
}

struct MergedDoze<'a> {
    start_us: i64,
    end_us: i64,
    start_rec: &'a StandardRecord,
    end_rec: &'a StandardRecord,
    sources: std::collections::BTreeSet<&'static str>,
    censored: bool,
}

/// `Sd` 与 `di` Doze 会话取并集并合并成两两不相交区间，避免同一持锁时段因
/// screen_doze/device_idle 重叠而重复输出 intrusion。
fn merged_doze_sessions<'a>(
    sd: &[Ev<'a>],
    di: &[Ev<'a>],
    window_end_us: Option<i64>,
    clear_times_us: &[i64],
) -> (Vec<MergedDoze<'a>>, u64) {
    let mut raw: Vec<(
        i64,
        i64,
        &'a StandardRecord,
        &'a StandardRecord,
        &'static str,
        bool,
    )> = Vec::new();
    for ses in build_sessions(sd, "+", "-", window_end_us, clear_times_us) {
        raw.push((
            ses.start_us,
            ses.end_us,
            ses.start_rec,
            ses.end_rec,
            "screen_doze",
            ses.censored,
        ));
    }
    let (di_sessions, unknown_di) = build_di_sessions(di, window_end_us, clear_times_us);
    for d in di_sessions {
        raw.push((
            d.session.start_us,
            d.session.end_us,
            d.session.start_rec,
            d.session.end_rec,
            d.source,
            d.session.censored,
        ));
    }
    raw.sort_by_key(|r| (r.0, r.1, r.4));
    let mut merged: Vec<MergedDoze<'a>> = Vec::new();
    for (s, e, srec, erec, src, cen) in raw {
        if e <= s {
            continue;
        }
        if let Some(last) = merged.last_mut() {
            if s <= last.end_us {
                if e > last.end_us {
                    last.end_us = e;
                    last.end_rec = erec;
                }
                last.sources.insert(src);
                last.censored |= cen;
                continue;
            }
        }
        let mut sources = std::collections::BTreeSet::new();
        sources.insert(src);
        merged.push(MergedDoze {
            start_us: s,
            end_us: e,
            start_rec: srec,
            end_rec: erec,
            sources,
            censored: cen,
        });
    }
    (merged, unknown_di)
}

fn record_lookup(records: &[StandardRecord]) -> BTreeMap<String, &StandardRecord> {
    records.iter().map(|r| (r.id.to_hex(), r)).collect()
}

fn lock_rule_default_skip_detail(rule: &str) -> String {
    format!(
        "{rule} skipped by default pending v36 lock state-source validation; w is a global nesting flag (bare w is tag observation) and Ewl mixes summary snapshots with mRecordAllHistory-gated transitions; enable explicitly via rules-config rules.{rule}.enabled=1 to run stream consistency + checkin app.wakelock reconciliation gates"
    )
}

fn lock_rule_skip(
    rule: &str,
    reason_code: &str,
    detail: String,
) -> (Vec<Finding>, Vec<SkippedRule>) {
    (Vec::new(), vec![skip(rule, reason_code, detail)])
}

/// B-KWL-SESSION opt-in 路径：Ewl 闭合不重叠会话 → 一致性预检 → checkin 对账门 → findings。
fn eval_kwlock_rule(
    records: &[StandardRecord],
    facts: &HistoryLockFacts,
    config: &HistoryRuleConfig,
) -> (Vec<Finding>, Vec<SkippedRule>) {
    if facts.ewl_event_count == 0 {
        return lock_rule_skip(
            RULE_B2_KWL,
            "INSUFFICIENT_SAMPLES",
            "tokens Ewl absent in history projection (global w flag is not a per-lock acquire/release source)"
                .to_string(),
        );
    }
    let candidates: Vec<EwlLockInterval> = facts
        .ewl_closed_intervals
        .iter()
        .filter(|iv| (iv.end_us - iv.start_us) / 1_000 >= config.kwl_min_hold)
        .cloned()
        .collect();
    if let Err(err) = facts.reconcile_ewl_sessions(&candidates) {
        return lock_rule_skip(RULE_B2_KWL, err.reason_code, err.detail);
    }
    let lookup = record_lookup(records);
    let mut out = Vec::new();
    for iv in &candidates {
        let (Some(srec), Some(erec)) = (
            lookup.get(&iv.start_record_id),
            lookup.get(&iv.end_record_id),
        ) else {
            continue;
        };
        let hold_ms = (iv.end_us - iv.start_us) / 1_000;
        let mut observed = BTreeMap::new();
        observed.insert("hold_msec".to_string(), AggNumber::Int(hold_ms));
        observed.insert("pool_index".to_string(), AggNumber::Int(iv.pool_index));
        observed.insert("censored".to_string(), AggNumber::Int(0));
        if let Some(max_ms) = facts
            .checkin_stat(iv.full_uid, &iv.lock_name)
            .and_then(|s| s.max_single_msec)
        {
            observed.insert(
                "checkin_max_duration_msec".to_string(),
                AggNumber::Int(max_ms),
            );
        }
        let mut threshold = BTreeMap::new();
        threshold.insert(
            "min_hold_msec".to_string(),
            AggNumber::Int(config.kwl_min_hold),
        );
        out.push(with_dimensions(
            mk_finding(
                RULE_B2_KWL,
                iv.entity_key.clone(),
                iv.metric_name.clone(),
                observed,
                threshold,
                vec![*srec, *erec],
            ),
            &[
                ("attribution_scope", "per_lock_closed_reconciled"),
                ("lock_name", &iv.lock_name),
                ("ground_truth", "app.wakelock.partial_max_duration_msec"),
            ],
        ));
    }
    (out, Vec::new())
}

/// B-DOZE-INTRUSION opt-in 路径：不相交 Doze 并集 × Ewl 闭合会话；同锁 intrusion 不重叠且过对账门。
fn eval_doze_rule(
    records: &[StandardRecord],
    facts: &HistoryLockFacts,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
    eff_end: Option<i64>,
    config: &HistoryRuleConfig,
) -> (Vec<Finding>, Vec<SkippedRule>) {
    let sd = token_events(records, &["Sd"], overflow_time_us);
    let di = token_events(records, &["di"], overflow_time_us);
    if sd.is_empty() && di.is_empty() {
        return lock_rule_skip(
            RULE_B2_DOZE,
            "INSUFFICIENT_SAMPLES",
            "tokens Sd/di absent in history projection".to_string(),
        );
    }
    if facts.ewl_event_count == 0 {
        return lock_rule_skip(
            RULE_B2_DOZE,
            "INSUFFICIENT_SAMPLES",
            "tokens Ewl absent in history projection (per-lock intrusion requires per-lock sessions)"
                .to_string(),
        );
    }
    let (doze_sessions, unknown_di) = merged_doze_sessions(&sd, &di, eff_end, clear_times_us);
    if unknown_di > 0 {
        return lock_rule_skip(
            RULE_B2_DOZE,
            "PARTIAL_DATA",
            format!("{unknown_di} di events with unknown state value; doze boundaries ambiguous"),
        );
    }
    let mut underlying_idx: Vec<usize> = Vec::new();
    // (lock 下标, doze 下标, overlap_ms, overlap_start_us)
    let mut overlaps: Vec<(usize, usize, i64, i64)> = Vec::new();
    for (di_idx, ses) in doze_sessions.iter().enumerate() {
        let ses_ms = (ses.end_us - ses.start_us) / 1_000;
        for (iv_idx, iv) in facts.ewl_closed_intervals.iter().enumerate() {
            let overlap_us = ses.end_us.min(iv.end_us) - ses.start_us.max(iv.start_us);
            let overlap_ms = overlap_us / 1_000;
            if overlap_ms < config.doze_min_hold || overlap_ms <= 0 || overlap_ms > ses_ms {
                continue;
            }
            if overlap_ms > (iv.end_us - iv.start_us) / 1_000 {
                return lock_rule_skip(
                    RULE_B2_DOZE,
                    REASON_LOCK_STATE_INCONSISTENT,
                    "intrusion overlap exceeds reconstructed lock session".to_string(),
                );
            }
            underlying_idx.push(iv_idx);
            overlaps.push((iv_idx, di_idx, overlap_ms, ses.start_us.max(iv.start_us)));
        }
    }
    underlying_idx.sort_unstable();
    underlying_idx.dedup();
    let underlying: Vec<EwlLockInterval> = underlying_idx
        .iter()
        .map(|i| facts.ewl_closed_intervals[*i].clone())
        .collect();
    if let Err(err) = facts.reconcile_ewl_sessions(&underlying) {
        return lock_rule_skip(RULE_B2_DOZE, err.reason_code, err.detail);
    }

    // 不变量复核：同一锁输出的 intrusion 子区间互不重叠（按真实子区间端点）。
    let mut by_lock: BTreeMap<(i64, &str), Vec<(i64, i64)>> = BTreeMap::new();
    for (iv_idx, di_idx, _, _) in &overlaps {
        let iv = &facts.ewl_closed_intervals[*iv_idx];
        let ses = &doze_sessions[*di_idx];
        by_lock
            .entry((iv.full_uid, iv.lock_name.as_str()))
            .or_default()
            .push((ses.start_us.max(iv.start_us), ses.end_us.min(iv.end_us)));
    }
    for (lock_key, mut spans) in by_lock {
        spans.sort_unstable();
        for pair in spans.windows(2) {
            if pair[1].0 < pair[0].1 {
                return lock_rule_skip(
                    RULE_B2_DOZE,
                    REASON_LOCK_STATE_INCONSISTENT,
                    format!(
                        "overlapping intrusion intervals for lock uid={} name=\"{}\"",
                        lock_key.0, lock_key.1
                    ),
                );
            }
        }
    }

    let lookup = record_lookup(records);
    let mut out = Vec::new();
    for (iv_idx, di_idx, overlap_ms, _) in overlaps {
        let iv = &facts.ewl_closed_intervals[iv_idx];
        let ses = &doze_sessions[di_idx];
        let (Some(lsrec), Some(lerec)) = (
            lookup.get(&iv.start_record_id),
            lookup.get(&iv.end_record_id),
        ) else {
            continue;
        };
        let ses_ms = (ses.end_us - ses.start_us) / 1_000;
        let sources: Vec<&str> = ses.sources.iter().copied().collect();
        let doze_source = sources.join("+");
        let mut observed = BTreeMap::new();
        observed.insert(
            "intrusion_hold_msec".to_string(),
            AggNumber::Int(overlap_ms),
        );
        observed.insert("pool_index".to_string(), AggNumber::Int(iv.pool_index));
        observed.insert("doze_session_msec".to_string(), AggNumber::Int(ses_ms));
        observed.insert("censored".to_string(), AggNumber::Int(0));
        observed.insert(
            "doze_censored".to_string(),
            AggNumber::Int(if ses.censored { 1 } else { 0 }),
        );
        if let Some(max_ms) = facts
            .checkin_stat(iv.full_uid, &iv.lock_name)
            .and_then(|s| s.max_single_msec)
        {
            observed.insert(
                "checkin_max_duration_msec".to_string(),
                AggNumber::Int(max_ms),
            );
        }
        let mut threshold = BTreeMap::new();
        threshold.insert(
            "min_intrusion_hold_msec".to_string(),
            AggNumber::Int(config.doze_min_hold),
        );
        out.push(with_dimensions(
            mk_finding(
                RULE_B2_DOZE,
                iv.entity_key.clone(),
                iv.metric_name.clone(),
                observed,
                threshold,
                vec![ses.start_rec, ses.end_rec, *lsrec, *lerec],
            ),
            &[
                ("doze_source", doze_source.as_str()),
                ("attribution_scope", "per_lock_closed_reconciled"),
                ("lock_name", &iv.lock_name),
            ],
        ));
    }
    (out, Vec::new())
}

fn evidence_ids(mut recs: Vec<&StandardRecord>) -> Vec<String> {
    recs.sort_by(|a, b| a.order_key.cmp(&b.order_key));
    recs.dedup_by(|a, b| a.id == b.id);
    recs.iter()
        .map(|r| r.id.to_hex())
        .take(FINDING_EVIDENCE_LIMIT)
        .collect()
}

fn mk_finding(
    rule_id: &str,
    entity_key: String,
    metric_name: String,
    observed: BTreeMap<String, AggNumber>,
    threshold: BTreeMap<String, AggNumber>,
    evidence: Vec<&StandardRecord>,
) -> Finding {
    Finding {
        finding_id: String::new(),
        rule_id: rule_id.to_string(),
        nature: "derived".to_string(),
        entity_key,
        metric_name,
        observed,
        threshold,
        evidence_record_ids: evidence_ids(evidence),
        reason_code: "DERIVED_COMPUTATION".to_string(),
        dimensions: None,
        severity: None,
    }
}

fn with_dimensions(mut finding: Finding, entries: &[(&str, &str)]) -> Finding {
    let mut dimensions = BTreeMap::new();
    for (key, value) in entries {
        dimensions.insert((*key).to_string(), (*value).to_string());
    }
    finding.dimensions = Some(dimensions);
    finding
}

/// N-3：B-SCREEN-OFF-DRAIN 双口径严重度维度（Bl 整数电平差口径＋窗口 mAh 口径，
/// 最终 severity 取更严者；mah 口径范围＝整窗灭屏，非单会话）。
fn screen_severity_dims<'a>(
    bl_severity: &'a str,
    final_severity: &'a str,
    mah_severity: Option<&'a str>,
    mah_basis_note: Option<&'a str>,
) -> Vec<(&'a str, &'a str)> {
    let mut dims = vec![
        ("severity", final_severity),
        ("severity_bl_basis", bl_severity),
    ];
    if let Some(ms) = mah_severity {
        dims.push(("severity_mah_basis", ms));
        dims.push(("mah_basis_scope", "window_screen_off"));
    } else if let Some(note) = mah_basis_note {
        dims.push(("mah_basis", note));
    }
    dims
}

/// N-3：把窗口 mAh 口径数值并入 observed（便于与 Summary/窗口 mAh 速率对账）。
fn add_window_mah_observed(
    observed: &mut BTreeMap<String, AggNumber>,
    window_mah: Option<(f64, f64, Option<f64>, Option<f64>)>,
) {
    if let Some((rate_mah, duration_ms, rate_pct, discharge_mah)) = window_mah {
        observed.insert(
            "drain_rate_mah_per_hour".to_string(),
            AggNumber::Float(rate_mah),
        );
        observed.insert(
            "window_screen_off_msec".to_string(),
            derived_num(duration_ms),
        );
        if let Some(p) = rate_pct {
            observed.insert(
                "drain_rate_pct_per_hour_mah_basis".to_string(),
                AggNumber::Float(p),
            );
        }
        if let Some(m) = discharge_mah {
            observed.insert("screen_off_discharge_mah".to_string(), derived_num(m));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PowerState {
    Charging,
    Discharging,
}

impl PowerState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Charging => "charging",
            Self::Discharging => "discharging",
        }
    }
}

struct PowerEvent<'a> {
    t_us: i64,
    state: PowerState,
    rec: &'a StandardRecord,
}

fn power_events<'a>(events: &[Ev<'a>]) -> Vec<PowerEvent<'a>> {
    events
        .iter()
        .filter_map(|ev| {
            let token = str_value(ev.rec, "token");
            let value = str_value(ev.rec, "value").to_ascii_lowercase();
            let state = match (token.as_str(), ev.tr.as_str(), value.as_str()) {
                ("BP", "+", _) => Some(PowerState::Charging),
                ("BP", "-", _) => Some(PowerState::Discharging),
                ("Bp", _, "ac" | "usb" | "wireless" | "dock" | "1" | "2" | "4" | "8") => {
                    Some(PowerState::Charging)
                }
                ("Bp", _, "none" | "unplugged" | "0") => Some(PowerState::Discharging),
                ("Bs", _, "charging" | "full") => Some(PowerState::Charging),
                ("Bs", _, "discharging" | "not-charging" | "not_charging") => {
                    Some(PowerState::Discharging)
                }
                _ => None,
            }?;
            Some(PowerEvent {
                t_us: ev.t_us,
                state,
                rec: ev.rec,
            })
        })
        .collect()
}

fn has_clear(clears: &[i64], start_us: i64, end_us: i64) -> bool {
    clears.iter().any(|t| *t > start_us && *t <= end_us)
}

fn interval_power_state<'a>(
    events: &[PowerEvent<'a>],
    clears: &[i64],
    start_us: i64,
    end_us: i64,
) -> Option<(PowerState, &'a StandardRecord)> {
    let next = events.partition_point(|ev| ev.t_us <= start_us);
    let previous = events.get(next.checked_sub(1)?)?;
    if has_clear(clears, previous.t_us, start_us) {
        return None;
    }
    if events[next..].iter().any(|ev| ev.t_us <= end_us) {
        return None;
    }
    Some((previous.state, previous.rec))
}

#[allow(clippy::too_many_arguments)]
fn derive_bl_step_rules(
    bl: &[Ev<'_>],
    power: &[PowerEvent<'_>],
    clear_times_us: &[i64],
    config: &HistoryRuleConfig,
    findings: &mut Vec<Finding>,
    skipped: &mut Vec<SkippedRule>,
) {
    if !config.chg_enabled {
        skipped.push(skip(
            RULE_B_CHG,
            RULE_DISABLED,
            rule_disabled_detail(RULE_B_CHG),
        ));
    }
    if !config.dsg_enabled {
        skipped.push(skip(
            RULE_B_DSG,
            RULE_DISABLED,
            rule_disabled_detail(RULE_B_DSG),
        ));
    }
    if bl.len() < 2 {
        for (rule, enabled) in [
            (RULE_B_CHG, config.chg_enabled),
            (RULE_B_DSG, config.dsg_enabled),
        ] {
            if enabled {
                skipped.push(skip(
                    rule,
                    "INSUFFICIENT_SAMPLES",
                    "fewer than two timed Bl records in history projection".to_string(),
                ));
            }
        }
        return;
    }
    let mut invalid = 0u64;
    let mut unknown_state = 0u64;
    let mut nonphysical_chg = 0u64;
    let mut nonphysical_dsg = 0u64;
    for pair in bl.windows(2) {
        let [first, last] = pair else { continue };
        let interval_ms = (last.t_us - first.t_us) / 1000;
        let (Some(l0), Some(l1)) = (num_value(first.rec, "num"), num_value(last.rec, "num")) else {
            invalid += 1;
            continue;
        };
        if interval_ms <= 0
            || !(0.0..=100.0).contains(&l0)
            || !(0.0..=100.0).contains(&l1)
            || has_clear(clear_times_us, first.t_us, last.t_us)
        {
            invalid += 1;
            continue;
        }
        let drop = l0 - l1;
        if drop <= 0.0 {
            continue;
        }
        let rate = drop / (interval_ms as f64 / 3_600_000.0);
        let Some((state, state_rec)) =
            interval_power_state(power, clear_times_us, first.t_us, last.t_us)
        else {
            unknown_state += 1;
            continue;
        };
        let max_rate = match state {
            PowerState::Charging => config.chg_max_rate,
            PowerState::Discharging => config.dsg_max_rate,
        };
        if !rate.is_finite() || rate > max_rate {
            match state {
                PowerState::Charging => nonphysical_chg += 1,
                PowerState::Discharging => nonphysical_dsg += 1,
            }
            continue;
        }
        let matched = match state {
            PowerState::Charging => drop >= config.chg_min_drop,
            PowerState::Discharging => {
                interval_ms >= config.dsg_min_interval
                    && drop >= config.dsg_min_drop
                    && rate >= config.dsg_min_rate
            }
        };
        if !matched {
            continue;
        }
        let rule = match state {
            PowerState::Charging => RULE_B_CHG,
            PowerState::Discharging => RULE_B_DSG,
        };
        let enabled = match state {
            PowerState::Charging => config.chg_enabled,
            PowerState::Discharging => config.dsg_enabled,
        };
        if !enabled {
            continue;
        }
        let mut observed = BTreeMap::new();
        observed.insert("level_from_pct".to_string(), derived_num(l0));
        observed.insert("level_to_pct".to_string(), derived_num(l1));
        observed.insert("drop_pct".to_string(), derived_num(drop));
        observed.insert("interval_msec".to_string(), AggNumber::Int(interval_ms));
        observed.insert(
            "drain_rate_pct_per_hour".to_string(),
            AggNumber::Float(rate),
        );
        let mut threshold = BTreeMap::new();
        threshold.insert(
            "min_drop_pct".to_string(),
            derived_num(match state {
                PowerState::Charging => config.chg_min_drop,
                PowerState::Discharging => config.dsg_min_drop,
            }),
        );
        threshold.insert(
            "max_rate_pct_per_hour".to_string(),
            AggNumber::Float(max_rate),
        );
        if state == PowerState::Discharging {
            threshold.insert(
                "min_interval_msec".to_string(),
                AggNumber::Int(config.dsg_min_interval),
            );
            threshold.insert(
                "min_rate_pct_per_hour".to_string(),
                AggNumber::Float(config.dsg_min_rate),
            );
        }
        findings.push(with_dimensions(
            mk_finding(
                rule,
                String::new(),
                M_SYS.to_string(),
                observed,
                threshold,
                vec![first.rec, last.rec, state_rec],
            ),
            &[("source", "history_bl"), ("power_state", state.as_str())],
        ));
    }
    if invalid > 0 {
        for (rule, enabled) in [
            (RULE_B_CHG, config.chg_enabled),
            (RULE_B_DSG, config.dsg_enabled),
        ] {
            if enabled {
                skipped.push(skip(
                    rule,
                    "PARTIAL_DATA",
                    format!("{invalid} Bl intervals have invalid levels/time or cross RESET/START"),
                ));
            }
        }
    }
    if unknown_state > 0 {
        for (rule, enabled) in [
            (RULE_B_CHG, config.chg_enabled),
            (RULE_B_DSG, config.dsg_enabled),
        ] {
            if enabled {
                skipped.push(skip(
                    rule,
                    "PARTIAL_DATA",
                    format!(
                        "{unknown_state} Bl drop intervals lack a constant known BP/Bp/Bs state"
                    ),
                ));
            }
        }
    }
    for (rule, count, enabled) in [
        (RULE_B_CHG, nonphysical_chg, config.chg_enabled),
        (RULE_B_DSG, nonphysical_dsg, config.dsg_enabled),
    ] {
        if count > 0 && enabled {
            skipped.push(skip(
                rule,
                "PARTIAL_DATA",
                format!("{count} Bl intervals exceed the physical rate sanity limit"),
            ));
        }
    }
}

fn history_rule_decls(config: &HistoryRuleConfig) -> Vec<RuleDecl> {
    let mut screen = BTreeMap::new();
    screen.insert(
        "min_rate_pct_per_hour".to_string(),
        AggNumber::Float(config.screen_min_rate),
    );
    screen.insert(
        "min_session_msec".to_string(),
        AggNumber::Int(config.screen_min_session),
    );
    screen.insert(
        "min_drop_pct".to_string(),
        AggNumber::Float(config.screen_min_drop),
    );
    screen.insert(
        "mild_min_rate_pct_per_hour".to_string(),
        AggNumber::Float(config.screen_mild_min_rate),
    );
    screen.insert(
        "mild_min_session_msec".to_string(),
        AggNumber::Int(config.screen_mild_min_session),
    );
    screen.insert(
        "mild_min_drop_pct".to_string(),
        AggNumber::Float(config.screen_mild_min_drop),
    );
    let mut kwl = BTreeMap::new();
    kwl.insert(
        "enabled".to_string(),
        AggNumber::Int(if config.kwl_enabled { 1 } else { 0 }),
    );
    kwl.insert(
        "min_hold_msec".to_string(),
        AggNumber::Int(config.kwl_min_hold),
    );
    let mut doze = BTreeMap::new();
    doze.insert(
        "enabled".to_string(),
        AggNumber::Int(if config.doze_enabled { 1 } else { 0 }),
    );
    doze.insert(
        "min_intrusion_hold_msec".to_string(),
        AggNumber::Int(config.doze_min_hold),
    );
    let mut wake = BTreeMap::new();
    wake.insert(
        "min_count".to_string(),
        AggNumber::Int(config.wake_min_count as i64),
    );
    wake.insert(
        "window_msec".to_string(),
        AggNumber::Int(config.wake_window),
    );
    let mut chg = BTreeMap::new();
    chg.insert(
        "min_drop_pct".to_string(),
        AggNumber::Float(config.chg_min_drop),
    );
    chg.insert(
        "max_rate_pct_per_hour".to_string(),
        AggNumber::Float(config.chg_max_rate),
    );
    let mut dsg = BTreeMap::new();
    dsg.insert(
        "min_drop_pct".to_string(),
        AggNumber::Float(config.dsg_min_drop),
    );
    dsg.insert(
        "min_interval_msec".to_string(),
        AggNumber::Int(config.dsg_min_interval),
    );
    dsg.insert(
        "min_rate_pct_per_hour".to_string(),
        AggNumber::Float(config.dsg_min_rate),
    );
    dsg.insert(
        "max_rate_pct_per_hour".to_string(),
        AggNumber::Float(config.dsg_max_rate),
    );
    vec![
        RuleDecl {
            rule_id: RULE_B_CHG.to_string(),
            description: "充电状态保持不变的相邻 Bl 电平回落≥阈值；仅使用 history 时序，拒绝非物理速率，不使用 csd 停留时长".to_string(),
            thresholds: chg,
        },
        RuleDecl {
            rule_id: RULE_B_DSG.to_string(),
            description: "放电状态保持不变的相邻 Bl 快速掉电达到掉幅/时距/速率阈值；仅使用 history 时序，拒绝非物理速率，不使用 dsd 停留时长".to_string(),
            thresholds: dsg,
        },
        RuleDecl {
            rule_id: RULE_B2_DOZE.to_string(),
            description: "默认 enabled=0 跳过（RULE_PENDING_VALIDATION）；开启后取 Sd/di Doze 不相交并集与 Ewl 显式闭合会话重叠（同锁不重叠），须先过 Ewl 流一致性门与 checkin app.wakelock 单次最长/累计对账门，不一致整规则 skip".to_string(),
            thresholds: doze,
        },
        RuleDecl {
            rule_id: RULE_B2_KWL.to_string(),
            description: "默认 enabled=0 跳过（RULE_PENDING_VALIDATION）；开启后仅用 Ewl 显式 +/- 闭合会话（裸快照不当 acquire、未闭合不外推、按 uid+锁名配对），须过流一致性与 checkin app.wakelock 对账门，不一致整规则 skip".to_string(),
            thresholds: kwl,
        },
        RuleDecl {
            rule_id: RULE_B2_SCREEN.to_string(),
            description: "灭屏会话（-S→+S）电平掉电率≥阈值且掉幅/时长达标（启发式·事实比较·非因果断言）".to_string(),
            thresholds: screen,
        },
        RuleDecl {
            rule_id: RULE_B2_WAKE.to_string(),
            description: "wr 与 Ewa 分源滑窗聚簇≥阈值；输出 source、top_event_count/share、分源计数和窗口起止；Ewa 另含 top_uid/count/share，wr 另含 top_reason；启发式·非因果断言".to_string(),
            thresholds: wake,
        },
    ]
}

fn full_uid_of(rec: &StandardRecord) -> Option<i64> {
    if let Some(RecordValue::Int(uid)) = rec.values.get("pool_uid") {
        if *uid >= 0 {
            return Some(*uid);
        }
    }
    let mut parts = rec.order_key.entity_key.0.split('|');
    if parts.next() != Some("uid") {
        return None;
    }
    let app = parts.next()?.parse::<i64>().ok()?;
    let user = parts.next()?.parse::<i64>().ok()?;
    user.checked_mul(100_000)?.checked_add(app)
}

fn derive_wakeup_storms_for_source(
    events: &[Ev<'_>],
    wr: &[Ev<'_>],
    ewa: &[Ev<'_>],
    source: &str,
    min_count: usize,
    window_msec: i64,
    findings: &mut Vec<Finding>,
) {
    let win_us = window_msec * 1000;
    let mut i = 0usize;
    while i < events.len() {
        let t0 = events[i].t_us;
        let mut j = i;
        while j + 1 < events.len() && events[j + 1].t_us < t0 + win_us {
            j += 1;
        }
        let count = j - i + 1;
        if count >= min_count {
            let end_us = events[j].t_us;
            let mut per_group: BTreeMap<String, usize> = BTreeMap::new();
            for ev in &events[i..=j] {
                let group = if source == "kernel_wr" {
                    str_value(ev.rec, "pool_string")
                } else {
                    ev.rec.order_key.entity_key.0.clone()
                };
                *per_group.entry(group).or_insert(0) += 1;
            }
            let (top_group, top_count) = per_group
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
                .map(|(k, v)| (k.clone(), *v))
                .unwrap();
            let top_rec = events[i..=j]
                .iter()
                .find(|ev| {
                    if source == "kernel_wr" {
                        str_value(ev.rec, "pool_string") == top_group
                    } else {
                        ev.rec.order_key.entity_key.0 == top_group
                    }
                })
                .unwrap()
                .rec;
            let mut observed = BTreeMap::new();
            observed.insert("count".to_string(), AggNumber::Int(count as i64));
            observed.insert(
                "window_msec".to_string(),
                AggNumber::Int((end_us - t0) / 1000),
            );
            observed.insert("window_start_ms".to_string(), AggNumber::Int(t0 / 1000));
            observed.insert("window_end_ms".to_string(), AggNumber::Int(end_us / 1000));
            observed.insert(
                "wr_count".to_string(),
                AggNumber::Int(
                    wr.iter()
                        .filter(|ev| ev.t_us >= t0 && ev.t_us <= end_us)
                        .count() as i64,
                ),
            );
            observed.insert(
                "ewa_count".to_string(),
                AggNumber::Int(
                    ewa.iter()
                        .filter(|ev| ev.t_us >= t0 && ev.t_us <= end_us)
                        .count() as i64,
                ),
            );
            observed.insert(
                "top_event_count".to_string(),
                AggNumber::Int(top_count as i64),
            );
            observed.insert(
                "top_event_share".to_string(),
                AggNumber::Float(top_count as f64 / count as f64),
            );
            if source == "app_ewa" {
                if let Some(uid) = full_uid_of(top_rec) {
                    observed.insert("top_uid".to_string(), AggNumber::Int(uid));
                    observed.insert(
                        "top_uid_count".to_string(),
                        AggNumber::Int(top_count as i64),
                    );
                    observed.insert(
                        "top_uid_share".to_string(),
                        AggNumber::Float(top_count as f64 / count as f64),
                    );
                }
            }
            let top_reason =
                (source == "kernel_wr" && !top_group.is_empty()).then_some(top_group.clone());
            let mut dimensions = vec![("source", source)];
            if let Some(reason) = top_reason.as_deref() {
                dimensions.push(("top_reason", reason));
            }
            let mut threshold = BTreeMap::new();
            threshold.insert("min_count".to_string(), AggNumber::Int(min_count as i64));
            threshold.insert("window_msec".to_string(), AggNumber::Int(window_msec));
            let entity = if source == "kernel_wr" {
                String::new()
            } else {
                top_group.clone()
            };
            let metric = if entity.is_empty() { M_SYS } else { M_APP };
            findings.push(with_dimensions(
                mk_finding(
                    RULE_B2_WAKE,
                    entity,
                    metric.to_string(),
                    observed,
                    threshold,
                    vec![events[i].rec, events[j].rec, top_rec],
                ),
                &dimensions,
            ));
            i = j + 1;
        } else {
            i += 1;
        }
    }
}

/// P63 派生器：history 投影记录 → findings/v1 报告（独立车道；schema 复用）。
///
/// `records_sha256`＝history records/v1 信封 JSON 的 SHA-256（CLI 计算；
/// 确定性身份，registry 登记口径）；`skipped_history_lines`＝P61 summary
/// 行级解析跳过计数（D2 证据门输入）；`clear_times_us`＝RESET/START 锚点
/// 时刻（冻结清态边界，CLI 自 P61 事件流提取）；`overflow_time_us`＝首个
/// OVERFLOW 时刻（冻结分析停止点，其后事件不入流）。
pub fn derive_history_findings(
    records: &[StandardRecord],
    records_sha256: &str,
    skipped_history_lines: u64,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
) -> FindingsReport {
    derive_history_findings_with_config(
        records,
        records_sha256,
        skipped_history_lines,
        clear_times_us,
        overflow_time_us,
        &HistoryRuleConfig::default(),
    )
}

pub fn derive_history_findings_with_config(
    records: &[StandardRecord],
    records_sha256: &str,
    skipped_history_lines: u64,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
    config: &HistoryRuleConfig,
) -> FindingsReport {
    derive_history_findings_with_config_and_limit(
        records,
        records_sha256,
        skipped_history_lines,
        clear_times_us,
        overflow_time_us,
        config,
        MAX_FINDINGS,
    )
}

pub fn derive_history_findings_with_config_and_limit(
    records: &[StandardRecord],
    records_sha256: &str,
    skipped_history_lines: u64,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
    config: &HistoryRuleConfig,
    max_findings: usize,
) -> FindingsReport {
    derive_history_findings_with_power_facts(
        records,
        records_sha256,
        skipped_history_lines,
        clear_times_us,
        overflow_time_us,
        config,
        max_findings,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn derive_history_findings_with_power_facts(
    records: &[StandardRecord],
    records_sha256: &str,
    skipped_history_lines: u64,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
    config: &HistoryRuleConfig,
    max_findings: usize,
    power_facts: Option<&crate::ai_context::PowerFacts>,
) -> FindingsReport {
    derive_history_findings_with_lock_facts(
        records,
        records_sha256,
        skipped_history_lines,
        clear_times_us,
        overflow_time_us,
        config,
        max_findings,
        power_facts,
        None,
    )
}

/// P63 派生器完整入口：接收 CLI 在唯一 read-time 链路上封存共享的 `HistoryLockFacts`。
/// 直接库调用方未传 `lock_facts` 时，仅在锁规则被显式开启后才临时从同一投影记录构建
/// （无 checkin 对账真值 → 开启的锁规则 fail-closed `RECONCILIATION_UNAVAILABLE`）。
#[allow(clippy::too_many_arguments)]
pub fn derive_history_findings_with_lock_facts(
    records: &[StandardRecord],
    records_sha256: &str,
    skipped_history_lines: u64,
    clear_times_us: &[i64],
    overflow_time_us: Option<i64>,
    config: &HistoryRuleConfig,
    max_findings: usize,
    power_facts: Option<&crate::ai_context::PowerFacts>,
    lock_facts: Option<&HistoryLockFacts>,
) -> FindingsReport {
    let window = summary_window(records);
    let mut findings: Vec<Finding> = Vec::new();
    let mut skipped: Vec<SkippedRule> = Vec::new();

    let owned_facts = if lock_facts.is_none() && (config.kwl_enabled || config.doze_enabled) {
        Some(crate::history_lock_facts::build_history_lock_facts(
            records,
            &[],
            skipped_history_lines,
            clear_times_us,
            overflow_time_us,
        ))
    } else {
        None
    };
    let lock_facts = lock_facts.or(owned_facts.as_ref());

    let s = token_events(records, &["S"], overflow_time_us);
    let bl = token_events(records, &["Bl"], overflow_time_us);
    let power = power_events(&token_events(
        records,
        &["BP", "Bp", "Bs"],
        overflow_time_us,
    ));
    let wake = token_events(records, &["wr", "Ewa"], overflow_time_us);
    // 有效分析窗末＝OVERFLOW 前一刻（冻结停止点）或记录窗末。
    let eff_end = match overflow_time_us {
        Some(t) => Some(t - 1),
        None => window.to,
    };

    let any_timed = records.iter().any(|r| {
        (r.order_key.metric_name == M_SYS || r.order_key.metric_name == M_APP) && r.time.is_some()
    });
    if !any_timed {
        for rule in [
            RULE_B_CHG,
            RULE_B_DSG,
            RULE_B2_DOZE,
            RULE_B2_KWL,
            RULE_B2_SCREEN,
            RULE_B2_WAKE,
        ] {
            if (rule == RULE_B2_KWL && !config.kwl_enabled)
                || (rule == RULE_B2_DOZE && !config.doze_enabled)
            {
                skipped.push(skip(
                    rule,
                    REASON_RULE_PENDING_VALIDATION,
                    lock_rule_default_skip_detail(rule),
                ));
                continue;
            }
            let enabled = match rule {
                RULE_B_CHG => config.chg_enabled,
                RULE_B_DSG => config.dsg_enabled,
                RULE_B2_SCREEN => config.screen_enabled,
                RULE_B2_WAKE => config.wake_enabled,
                _ => true,
            };
            if !enabled {
                skipped.push(skip(rule, RULE_DISABLED, rule_disabled_detail(rule)));
                continue;
            }
            skipped.push(skip(
                rule,
                "PARTIAL_DATA",
                "history records unanchored (time_us null)".to_string(),
            ));
        }
        return assemble(
            records,
            records_sha256,
            window,
            findings,
            skipped,
            config,
            max_findings,
        );
    }

    derive_bl_step_rules(
        &bl,
        &power,
        clear_times_us,
        config,
        &mut findings,
        &mut skipped,
    );

    // ── B-KWL-SESSION：默认跳过止血；开启后过一致性＋checkin 对账门 ──
    if !config.kwl_enabled {
        skipped.push(skip(
            RULE_B2_KWL,
            REASON_RULE_PENDING_VALIDATION,
            lock_rule_default_skip_detail(RULE_B2_KWL),
        ));
    } else if let Some(facts) = lock_facts {
        let (mut kwl_findings, kwl_skipped) = eval_kwlock_rule(records, facts, config);
        findings.append(&mut kwl_findings);
        skipped.extend(kwl_skipped);
    } else {
        skipped.push(skip(
            RULE_B2_KWL,
            crate::history_lock_facts::REASON_RECONCILIATION_UNAVAILABLE,
            "lock facts object unavailable".to_string(),
        ));
    }

    // ── B-SCREEN-OFF-DRAIN ──
    'screen_off: {
        if !config.screen_enabled {
            skipped.push(skip(
                RULE_B2_SCREEN,
                RULE_DISABLED,
                rule_disabled_detail(RULE_B2_SCREEN),
            ));
            break 'screen_off;
        }
        if s.is_empty() {
            skipped.push(skip(
                RULE_B2_SCREEN,
                "INSUFFICIENT_SAMPLES",
                "token S absent in history projection".to_string(),
            ));
        }
        // N-3：窗口 mAh 主口径（PowerFacts 与 Summary 同源：battery.time 灭屏时长＋
        // battery.discharge 灭屏放电 mAh；满充容量取已解析 battery_capacity_mah）。
        // 整数 Bl 电平差粗舍入可能把速率压低数倍：两口径独立判档，最终 severity 取更严者。
        let window_mah = power_facts.and_then(|facts| {
            let rate_mah = facts
                .screen_off_drain_rate_mah_per_hour
                .filter(|v| v.is_finite() && *v >= 0.0)?;
            let duration_ms = facts
                .screen_off_realtime_msec
                .filter(|v| v.is_finite() && *v >= config.screen_min_session as f64)?;
            Some((
                rate_mah,
                duration_ms,
                facts
                    .screen_off_drain_rate_pct_per_hour
                    .filter(|v| v.is_finite() && *v >= 0.0),
                facts
                    .screen_off_discharge_mah
                    .filter(|v| v.is_finite() && *v >= 0.0),
            ))
        });
        // mAh 口径判档：速率经已解析满充容量折算 %/h；容量缺失不造假折算。
        // mAh 连续测量无整数量化噪声，standard 档不适用 Bl 的 min_drop 噪声门。
        let mah_severity: Option<&str> = window_mah.and_then(|(_, duration_ms, rate_pct, _)| {
            let rate_pct = rate_pct?;
            let drop_pct = rate_pct * (duration_ms / 3.6e6);
            if rate_pct >= config.screen_min_rate {
                Some("standard")
            } else if rate_pct >= config.screen_mild_min_rate
                && (duration_ms >= config.screen_mild_min_session as f64
                    || drop_pct >= config.screen_mild_min_drop)
            {
                Some("mild")
            } else {
                None
            }
        });
        let mah_basis_note: Option<&str> = match (power_facts, mah_severity) {
            (None, _) | (Some(_), Some(_)) => None,
            (Some(facts), None) => {
                if facts.screen_off_drain_rate_mah_per_hour.is_none() {
                    Some("unavailable: window screen-off mAh rate missing")
                } else if facts.screen_off_drain_rate_pct_per_hour.is_none() {
                    Some("unavailable: full-charge capacity missing for pct conversion")
                } else {
                    Some("evaluated: below mild tier or window too short")
                }
            }
        };
        let screen_findings_start = findings.len();
        let screen_sessions = build_sessions(&s, "-", "+", eff_end, clear_times_us);
        let mut aggregate_session_count = 0usize;
        let mut aggregate_duration_ms = 0i64;
        let mut aggregate_drop = 0.0f64;
        let mut aggregate_censored = false;
        let mut aggregate_evidence: Vec<&StandardRecord> = Vec::new();
        for ses in &screen_sessions {
            let dur_ms = (ses.end_us - ses.start_us) / 1000;
            if dur_ms <= 0 {
                continue;
            }
            let in_ses: Vec<&Ev> = bl
                .iter()
                .filter(|b| b.t_us >= ses.start_us && b.t_us <= ses.end_us)
                .collect();
            if in_ses.len() < 2 {
                continue;
            }
            let first = in_ses.first().unwrap();
            let last = in_ses.last().unwrap();
            let (Some(l0), Some(l1)) = (num_value(first.rec, "num"), num_value(last.rec, "num"))
            else {
                continue;
            };
            let drop = l0 - l1;
            aggregate_session_count += 1;
            aggregate_duration_ms += dur_ms;
            aggregate_drop += drop;
            aggregate_censored |= ses.censored;
            aggregate_evidence.extend([ses.start_rec, ses.end_rec, first.rec, last.rec]);
            let rate = drop / (dur_ms as f64 / 3.6e6);
            let standard = dur_ms >= config.screen_min_session
                && drop >= config.screen_min_drop
                && rate >= config.screen_min_rate;
            let mild = rate >= config.screen_mild_min_rate
                && (dur_ms >= config.screen_mild_min_session
                    || drop >= config.screen_mild_min_drop);
            if !standard && !mild {
                continue;
            }
            let bl_severity = if standard { "standard" } else { "mild" };
            let severity = if severity_rank(mah_severity) > severity_rank(Some(bl_severity)) {
                mah_severity.unwrap()
            } else {
                bl_severity
            };
            let mut observed = BTreeMap::new();
            observed.insert(
                "drain_rate_pct_per_hour".to_string(),
                AggNumber::Float(rate),
            );
            observed.insert("drop_pct".to_string(), derived_num(drop));
            observed.insert("session_msec".to_string(), AggNumber::Int(dur_ms));
            observed.insert(
                "censored".to_string(),
                AggNumber::Int(if ses.censored { 1 } else { 0 }),
            );
            add_window_mah_observed(&mut observed, window_mah);
            let mut threshold = BTreeMap::new();
            threshold.insert(
                "min_rate_pct_per_hour".to_string(),
                AggNumber::Float(config.screen_min_rate),
            );
            threshold.insert(
                "min_session_msec".to_string(),
                AggNumber::Int(config.screen_min_session),
            );
            threshold.insert(
                "min_drop_pct".to_string(),
                AggNumber::Float(config.screen_min_drop),
            );
            threshold.insert(
                "mild_min_rate_pct_per_hour".to_string(),
                AggNumber::Float(config.screen_mild_min_rate),
            );
            threshold.insert(
                "mild_min_session_msec".to_string(),
                AggNumber::Int(config.screen_mild_min_session),
            );
            threshold.insert(
                "mild_min_drop_pct".to_string(),
                AggNumber::Float(config.screen_mild_min_drop),
            );
            findings.push(with_dimensions(
                mk_finding(
                    RULE_B2_SCREEN,
                    String::new(),
                    M_SYS.to_string(),
                    observed,
                    threshold,
                    vec![ses.start_rec, ses.end_rec, first.rec, last.rec],
                ),
                &screen_severity_dims(bl_severity, severity, mah_severity, mah_basis_note),
            ));
        }

        if aggregate_session_count >= 2 && aggregate_duration_ms > 0 {
            let rate = aggregate_drop / (aggregate_duration_ms as f64 / 3.6e6);
            let standard = aggregate_duration_ms >= config.screen_min_session
                && aggregate_drop >= config.screen_min_drop
                && rate >= config.screen_min_rate;
            let mild = rate >= config.screen_mild_min_rate
                && (aggregate_duration_ms >= config.screen_mild_min_session
                    || aggregate_drop >= config.screen_mild_min_drop);
            if standard || mild {
                let bl_severity = if standard { "standard" } else { "mild" };
                let severity = if severity_rank(mah_severity) > severity_rank(Some(bl_severity)) {
                    mah_severity.unwrap()
                } else {
                    bl_severity
                };
                let mut observed = BTreeMap::new();
                observed.insert(
                    "drain_rate_pct_per_hour".to_string(),
                    AggNumber::Float(rate),
                );
                observed.insert("drop_pct".to_string(), derived_num(aggregate_drop));
                observed.insert(
                    "session_msec".to_string(),
                    AggNumber::Int(aggregate_duration_ms),
                );
                observed.insert(
                    "session_count".to_string(),
                    AggNumber::Int(aggregate_session_count as i64),
                );
                observed.insert(
                    "censored".to_string(),
                    AggNumber::Int(if aggregate_censored { 1 } else { 0 }),
                );
                add_window_mah_observed(&mut observed, window_mah);
                let mut threshold = BTreeMap::new();
                threshold.insert(
                    "min_rate_pct_per_hour".to_string(),
                    AggNumber::Float(config.screen_min_rate),
                );
                threshold.insert(
                    "min_session_msec".to_string(),
                    AggNumber::Int(config.screen_min_session),
                );
                threshold.insert(
                    "min_drop_pct".to_string(),
                    AggNumber::Float(config.screen_min_drop),
                );
                threshold.insert(
                    "mild_min_rate_pct_per_hour".to_string(),
                    AggNumber::Float(config.screen_mild_min_rate),
                );
                threshold.insert(
                    "mild_min_session_msec".to_string(),
                    AggNumber::Int(config.screen_mild_min_session),
                );
                threshold.insert(
                    "mild_min_drop_pct".to_string(),
                    AggNumber::Float(config.screen_mild_min_drop),
                );
                findings.push(with_dimensions(
                    mk_finding(
                        RULE_B2_SCREEN,
                        String::new(),
                        M_SYS.to_string(),
                        observed,
                        threshold,
                        aggregate_evidence,
                    ),
                    &{
                        let mut dims = screen_severity_dims(
                            bl_severity,
                            severity,
                            mah_severity,
                            mah_basis_note,
                        );
                        dims.push(("aggregation", "all_valid_screen_off_sessions"));
                        dims
                    },
                ));
            }
        }

        // N-3：窗口 mAh 口径比任何已出 Bl finding 更严（或无 Bl finding）→ 按 mAh 口径出窗级 finding；
        // 不再只在「无合格长段」时才兜底，避免高 mAh 速率被整数 Bl 粗舍入压成 mild/漏报。
        let best_screen_rank = findings[screen_findings_start..]
            .iter()
            .filter(|f| f.rule_id == RULE_B2_SCREEN)
            .map(|f| severity_rank(finding_severity(f)))
            .max()
            .unwrap_or(0);
        if severity_rank(mah_severity) > best_screen_rank {
            let (rate_mah, duration_ms, rate_pct, discharge_mah) = window_mah.unwrap();
            let rate_pct = rate_pct.unwrap();
            let severity = mah_severity.unwrap();
            let mut observed = BTreeMap::new();
            observed.insert(
                "drain_rate_pct_per_hour".to_string(),
                AggNumber::Float(rate_pct),
            );
            observed.insert(
                "drain_rate_mah_per_hour".to_string(),
                AggNumber::Float(rate_mah),
            );
            observed.insert(
                "drain_rate_pct_per_hour_mah_basis".to_string(),
                AggNumber::Float(rate_pct),
            );
            if let Some(mah) = discharge_mah {
                observed.insert("discharge_mah".to_string(), derived_num(mah));
            }
            observed.insert("window_msec".to_string(), derived_num(duration_ms));
            observed.insert(
                "drop_pct".to_string(),
                derived_num(rate_pct * (duration_ms / 3.6e6)),
            );
            let mut threshold = BTreeMap::new();
            threshold.insert(
                "min_rate_pct_per_hour".to_string(),
                AggNumber::Float(config.screen_min_rate),
            );
            threshold.insert(
                "min_session_msec".to_string(),
                AggNumber::Int(config.screen_min_session),
            );
            threshold.insert(
                "mild_min_rate_pct_per_hour".to_string(),
                AggNumber::Float(config.screen_mild_min_rate),
            );
            // 证据指向输入中的 battery.time/battery.discharge 记录（存在时）；不补造。
            let evidence: Vec<&StandardRecord> = records
                .iter()
                .filter(|r| {
                    r.order_key.metric_name == "battery.time"
                        || r.order_key.metric_name == "battery.discharge"
                })
                .collect();
            findings.push(with_dimensions(
                mk_finding(
                    RULE_B2_SCREEN,
                    String::new(),
                    M_SYS.to_string(),
                    observed,
                    threshold,
                    evidence,
                ),
                &[
                    ("severity", severity),
                    ("severity_mah_basis", severity),
                    ("evaluation_mode", "window_mah"),
                    ("source", "battery.time+battery.discharge"),
                    ("mah_basis_scope", "window_screen_off"),
                ],
            ));
        } else {
            let bl_insufficient = aggregate_session_count == 0
                || aggregate_duration_ms < config.screen_min_session
                || aggregate_drop < config.screen_min_drop;
            let window_duration_ok = power_facts
                .and_then(|f| f.screen_off_realtime_msec)
                .is_some_and(|ms| ms.is_finite() && ms >= config.screen_min_session as f64);
            if bl_insufficient && best_screen_rank == 0 && window_duration_ok {
                skipped.push(skip(
                RULE_B2_SCREEN,
                "INSUFFICIENT_SAMPLES",
                "Bl screen-off intervals lack usable resolution; window mAh rate is unavailable or below threshold".to_string(),
            ));
            }
        }
    }

    // ── B-DOZE-INTRUSION：默认跳过止血；开启后取不相交 Doze 并集过对账门 ──
    if !config.doze_enabled {
        skipped.push(skip(
            RULE_B2_DOZE,
            REASON_RULE_PENDING_VALIDATION,
            lock_rule_default_skip_detail(RULE_B2_DOZE),
        ));
    } else if let Some(facts) = lock_facts {
        let (mut doze_findings, doze_skipped) = eval_doze_rule(
            records,
            facts,
            clear_times_us,
            overflow_time_us,
            eff_end,
            config,
        );
        findings.append(&mut doze_findings);
        skipped.extend(doze_skipped);
    } else {
        skipped.push(skip(
            RULE_B2_DOZE,
            crate::history_lock_facts::REASON_RECONCILIATION_UNAVAILABLE,
            "lock facts object unavailable".to_string(),
        ));
    }

    // ── B-WAKEUP-STORM：内核唤醒原因与应用 wakeup 分源建簇 ──
    'wakeup_storm: {
        if !config.wake_enabled {
            skipped.push(skip(
                RULE_B2_WAKE,
                RULE_DISABLED,
                rule_disabled_detail(RULE_B2_WAKE),
            ));
            break 'wakeup_storm;
        }
        if wake.is_empty() {
            skipped.push(skip(
                RULE_B2_WAKE,
                "INSUFFICIENT_SAMPLES",
                "tokens wr/Ewa absent in history projection".to_string(),
            ));
        }
        let wr = token_events(records, &["wr"], overflow_time_us);
        let ewa = token_events(records, &["Ewa"], overflow_time_us);
        derive_wakeup_storms_for_source(
            &wr,
            &wr,
            &ewa,
            "kernel_wr",
            config.wake_min_count,
            config.wake_window,
            &mut findings,
        );
        derive_wakeup_storms_for_source(
            &ewa,
            &wr,
            &ewa,
            "app_ewa",
            config.wake_min_count,
            config.wake_window,
            &mut findings,
        );
    }

    assemble(
        records,
        records_sha256,
        window,
        findings,
        skipped,
        config,
        max_findings,
    )
}

fn assemble(
    records: &[StandardRecord],
    records_sha256: &str,
    window: crate::SummaryWindow,
    mut findings: Vec<Finding>,
    mut skipped: Vec<SkippedRule>,
    config: &HistoryRuleConfig,
    max_findings: usize,
) -> FindingsReport {
    for f in &mut findings {
        normalize_finding_severity(f);
    }
    let (matched_count, emitted_count, truncated) = cap_findings(&mut findings, max_findings);
    skipped.sort_by(|a, b| {
        (&a.rule_id, &a.reason_code, &a.detail).cmp(&(&b.rule_id, &b.reason_code, &b.detail))
    });
    FindingsReport {
        schema_version: FINDINGS_SCHEMA_VERSION.to_string(),
        case: FindingsCase {
            records_sha256: records_sha256.to_string(),
            record_count: records.len() as u64,
        },
        window,
        window_kind: Some(crate::summary_window_kind(records).to_string()),
        discharge_window: crate::discharge_window(records),
        rules: history_rule_decls(config),
        findings,
        skipped,
        matched_count,
        emitted_count,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history_lock_facts::{
        build_history_lock_facts, REASON_LOCK_STATE_INCONSISTENT, REASON_RECONCILIATION_UNAVAILABLE,
    };
    use bh_domain::entity::EntityKey;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::quality::Quality;
    use bh_domain::scope::AggregationScope;
    use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};

    /// 带时间 history 记录（time_us＝ms×1000；optional_time 同步，R3-10）。
    fn hrec(
        id: u8,
        entity: &str,
        token: &str,
        tr: &str,
        val: &str,
        t_ms: i64,
        num: Option<i64>,
    ) -> StandardRecord {
        let metric = if entity.is_empty() { M_SYS } else { M_APP };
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
        let mut values: BTreeMap<String, RecordValue> = BTreeMap::new();
        values.insert("source_event_seq".to_string(), RecordValue::Int(id as i64));
        values.insert("token_index".to_string(), RecordValue::Int(0));
        values.insert("token".to_string(), RecordValue::Str(token.to_string()));
        if !tr.is_empty() {
            values.insert("transition".to_string(), RecordValue::Str(tr.to_string()));
        }
        if !val.is_empty() {
            values.insert("value".to_string(), RecordValue::Str(val.to_string()));
            if token == "w" {
                // P62 投影面：池 token raw value 消费为 pool_index（holder 在场判定）；
                // pool_uid 测试默认≥0（eligible）；负 uid/未解析用例显式覆盖。
                let idx = val.parse::<i64>().unwrap_or(0);
                values.insert("pool_index".to_string(), RecordValue::Int(idx));
                values.insert("pool_uid".to_string(), RecordValue::Int(10000 + idx));
            }
        }
        if let Some(n) = num {
            values.insert("num".to_string(), RecordValue::Int(n));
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

    fn derive(recs: &[StandardRecord], gate: u64) -> FindingsReport {
        derive_history_findings(recs, "0".repeat(64).as_str(), gate, &[], None)
    }

    fn by_rule<'a>(r: &'a FindingsReport, rule: &str) -> Vec<&'a Finding> {
        r.findings.iter().filter(|f| f.rule_id == rule).collect()
    }

    fn ewl_u(id: u8, uid: i64, tr: &str, name: &str, pool_idx: i64, t_ms: i64) -> StandardRecord {
        let entity = format!("uid|{uid}|0");
        let mut rec = hrec(id, &entity, "Ewl", tr, "", t_ms, None);
        rec.values
            .insert("pool_index".to_string(), RecordValue::Int(pool_idx));
        rec.values
            .insert("pool_uid".to_string(), RecordValue::Int(uid));
        if name.is_empty() {
            rec.values
                .insert("pool_string".to_string(), RecordValue::Missing);
        } else {
            rec.values.insert(
                "pool_string".to_string(),
                RecordValue::Str(name.to_string()),
            );
        }
        rec
    }

    fn checkin_wl(
        id: u8,
        uid: i64,
        name: &str,
        max_ms: i64,
        total_ms: i64,
        count: i64,
    ) -> StandardRecord {
        let entity = format!("package|com.example|{uid}|{name}");
        let mut rec = hrec(id, &entity, "", "", "", 0, None);
        rec.order_key.metric_name = "app.wakelock".to_string();
        rec.values
            .insert("name".to_string(), RecordValue::Str(name.to_string()));
        rec.values.insert(
            "partial_max_duration_msec".to_string(),
            RecordValue::Int(max_ms),
        );
        rec.values.insert(
            "partial_total_duration_msec".to_string(),
            RecordValue::Int(total_ms),
        );
        rec.values.insert(
            "partial_time_msec".to_string(),
            RecordValue::Float(total_ms as f64),
        );
        rec.values.insert(
            "partial_count".to_string(),
            RecordValue::Float(count as f64),
        );
        rec
    }

    #[allow(clippy::too_many_arguments)]
    fn derive_lock_full(
        hist: &[StandardRecord],
        wl: &[StandardRecord],
        config: &HistoryRuleConfig,
        gate: u64,
        clears: &[i64],
        overflow: Option<i64>,
    ) -> FindingsReport {
        let facts = build_history_lock_facts(hist, wl, gate, clears, overflow);
        derive_history_findings_with_lock_facts(
            hist,
            &"0".repeat(64),
            gate,
            clears,
            overflow,
            config,
            MAX_FINDINGS,
            None,
            Some(&facts),
        )
    }

    fn derive_lock(
        hist: &[StandardRecord],
        wl: &[StandardRecord],
        config: &HistoryRuleConfig,
    ) -> FindingsReport {
        derive_lock_full(hist, wl, config, 0, &[], None)
    }

    fn kwl_cfg() -> HistoryRuleConfig {
        HistoryRuleConfig {
            kwl_enabled: true,
            ..HistoryRuleConfig::default()
        }
    }

    fn all_lock_cfg() -> HistoryRuleConfig {
        HistoryRuleConfig {
            kwl_enabled: true,
            doze_enabled: true,
            ..HistoryRuleConfig::default()
        }
    }

    #[test]
    fn empty_records_all_skipped() {
        let r = derive(&[], 0);
        assert!(r.findings.is_empty());
        assert_eq!(r.skipped.len(), 6);
        assert_eq!(r.schema_version, "findings/v1");
        assert_eq!(r.rules.len(), 6);
    }

    #[test]
    fn unanchored_lock_rules_report_pending_validation_and_others_partial() {
        let mut rec = hrec(1, "", "w", "+", "1", 0, None);
        rec.time = None;
        rec.order_key.optional_time = None;
        let r = derive(&[rec], 0);
        assert!(r.findings.is_empty());
        assert_eq!(r.skipped.len(), 6);
        assert_eq!(
            r.skipped
                .iter()
                .filter(|s| s.reason_code == "PARTIAL_DATA")
                .count(),
            4
        );
        assert_eq!(
            r.skipped
                .iter()
                .filter(|s| s.reason_code == REASON_RULE_PENDING_VALIDATION)
                .count(),
            2
        );
    }

    #[test]
    fn default_report_skips_both_lock_rules_with_explicit_reason_code() {
        // 模拟 N-1：未闭合 Ewl + Doze + 大量 w 事件 + 跳行；默认配置绝不出长锁/Doze 入侵。
        let recs = vec![
            hrec(1, "", "Sd", "+", "", 0, None),
            ewl_u(2, 10123, "+", "WeChatLock", 11, 0),
            ewl_u(3, 10123, "", "WeChatLock", 11, 600_000),
            ewl_u(4, 1000, "+", "AnotherLock", 12, 1_000_000),
            hrec(5, "uid|10123|0", "w", "+", "11", 0, None),
            hrec(6, "uid|1000|0", "w", "-", "12", 1_800_000, None),
            hrec(7, "", "Bl", "", "", 7_200_000, Some(90)),
        ];
        let r = derive(&recs, 1686);
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(by_rule(&r, RULE_B2_DOZE).is_empty());
        for rule in [RULE_B2_KWL, RULE_B2_DOZE] {
            let sk: Vec<_> = r.skipped.iter().filter(|s| s.rule_id == rule).collect();
            assert_eq!(
                sk.len(),
                1,
                "default skip 每规则恰一条原因，不叠加 token 缺失噪声"
            );
            assert_eq!(sk[0].reason_code, REASON_RULE_PENDING_VALIDATION);
            assert!(sk[0].detail.contains("enabled=1"));
        }
        let decl = r.rules.iter().find(|d| d.rule_id == RULE_B2_KWL).unwrap();
        assert_eq!(decl.thresholds["enabled"], AggNumber::Int(0));
    }

    #[test]
    fn kwl_normal_hold_finding_requires_and_passes_checkin_reconcile() {
        let recs = vec![
            ewl_u(1, 10173, "+", "JobLock", 1, 0),
            ewl_u(2, 10173, "-", "JobLock", 1, 2_400_000),
        ];
        let wl = vec![checkin_wl(201, 10173, "JobLock", 2_400_000, 2_400_000, 1)];
        let r = derive_lock(&recs, &wl, &kwl_cfg());
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1, "skipped={:?}", r.skipped);
        assert_eq!(f[0].observed["hold_msec"], AggNumber::Int(2_400_000));
        assert_eq!(
            f[0].observed["checkin_max_duration_msec"],
            AggNumber::Int(2_400_000)
        );
        assert_eq!(f[0].observed["censored"], AggNumber::Int(0));
        assert_eq!(f[0].entity_key, "uid|10173|0");
        assert_eq!(f[0].finding_id, "B-KWL-SESSION-001");
        assert_eq!(f[0].evidence_record_ids.len(), 2);
        assert_eq!(
            f[0].dimensions.as_ref().unwrap()["attribution_scope"],
            "per_lock_closed_reconciled"
        );
    }

    #[test]
    fn kwl_short_hold_no_finding() {
        let recs = vec![
            ewl_u(1, 10173, "+", "JobLock", 1, 0),
            ewl_u(2, 10173, "-", "JobLock", 1, 60_000),
        ];
        let wl = vec![checkin_wl(201, 10173, "JobLock", 60_000, 60_000, 1)];
        let r = derive_lock(&recs, &wl, &kwl_cfg());
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(!r.skipped.iter().any(|s| s.rule_id == RULE_B2_KWL));
    }

    #[test]
    fn kwl_reconcile_mismatch_is_atomic_skip_even_when_other_lock_valid() {
        let recs = vec![
            ewl_u(1, 1000, "+", "ValidLong", 1, 0),
            ewl_u(2, 1000, "-", "ValidLong", 1, 2_400_000),
            ewl_u(3, 10123, "+", "WeChatLock", 2, 10_000_000),
            ewl_u(4, 10123, "-", "WeChatLock", 2, 17_200_000),
        ];
        let wl = vec![
            checkin_wl(201, 1000, "ValidLong", 2_400_000, 2_400_000, 1),
            checkin_wl(202, 10123, "WeChatLock", 500, 3_650, 4),
        ];
        let r = derive_lock(&recs, &wl, &kwl_cfg());
        assert!(
            by_rule(&r, RULE_B2_KWL).is_empty(),
            "任一锁对账失败必须整规则零 finding"
        );
        let sk: Vec<_> = r
            .skipped
            .iter()
            .filter(|s| s.rule_id == RULE_B2_KWL)
            .collect();
        assert_eq!(sk.len(), 1);
        assert_eq!(sk[0].reason_code, "RECONCILIATION_MISMATCH");
        assert!(sk[0].detail.contains("partial_max_duration_msec 500ms"));

        // 没有 checkin 真值时开启锁规则 → fail-closed skip
        let r_no = derive_lock(&recs, &[], &kwl_cfg());
        assert!(by_rule(&r_no, RULE_B2_KWL).is_empty());
        assert!(r_no.skipped.iter().any(
            |s| s.rule_id == RULE_B2_KWL && s.reason_code == REASON_RECONCILIATION_UNAVAILABLE
        ));
    }

    #[test]
    fn kwl_state_machine_anomalies_and_skipped_lines_fail_closed() {
        let orphan = vec![ewl_u(1, 1000, "-", "L", 1, 1_000)];
        let wl = vec![checkin_wl(201, 1000, "L", 10_000, 10_000, 5)];
        let r = derive_lock(&orphan, &wl, &kwl_cfg());
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_B2_KWL && s.reason_code == REASON_LOCK_STATE_INCONSISTENT));

        let dup = vec![
            ewl_u(1, 1000, "+", "L", 1, 0),
            ewl_u(2, 1000, "+", "L", 1, 1_000),
            ewl_u(3, 1000, "-", "L", 1, 2_400_000),
        ];
        let r2 = derive_lock(&dup, &wl, &kwl_cfg());
        assert!(by_rule(&r2, RULE_B2_KWL).is_empty());
        assert!(r2
            .skipped
            .iter()
            .any(|s| s.reason_code == REASON_LOCK_STATE_INCONSISTENT));

        // 文件级跳行使释放不可信：即使形态上有完整 +/- 也跳过
        let closed = vec![
            ewl_u(1, 1000, "+", "L", 1, 0),
            ewl_u(2, 1000, "-", "L", 1, 2_400_000),
        ];
        let r3 = derive_lock_full(&closed, &wl, &kwl_cfg(), 3, &[], None);
        assert!(by_rule(&r3, RULE_B2_KWL).is_empty());
        assert!(r3
            .skipped
            .iter()
            .any(|s| s.reason_code == REASON_LOCK_STATE_INCONSISTENT));
    }

    #[test]
    fn unclosed_lock_is_never_projected_into_long_hold_or_full_doze() {
        // Ewl + 后无释放；窗口延长到 2h；Doze 全程开启。旧代码会投影成满 2h 长锁并穿透 Doze。
        let recs = vec![
            hrec(1, "", "Sd", "+", "", 0, None),
            ewl_u(2, 10123, "+", "StuckLock", 1, 0),
            hrec(3, "", "Bl", "", "", 7_200_000, Some(90)),
        ];
        let wl = vec![checkin_wl(201, 10123, "StuckLock", 7_200_000, 7_200_000, 1)];
        let r = derive_lock(&recs, &wl, &all_lock_cfg());
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(by_rule(&r, RULE_B2_DOZE).is_empty());
        assert!(!r.skipped.iter().any(|s| s.rule_id == RULE_B2_KWL));
        assert!(!r.skipped.iter().any(|s| s.rule_id == RULE_B2_DOZE));
    }

    #[test]
    fn ew_lock_identity_and_doze_union_no_overlap() {
        // Sd 与 di=full 覆盖同一时段；两并发锁各持 10min 后释放 → 每锁恰 1 条 intrusion（不是 4 条）。
        let recs = vec![
            hrec(1, "", "Sd", "+", "", 0, None),
            hrec(2, "", "di", "", "full", 0, None),
            ewl_u(3, 1000, "+", "lock-a", 1, 600_000),
            ewl_u(4, 2000, "+", "lock-b", 2, 700_000),
            ewl_u(5, 1000, "-", "lock-a", 1, 1_200_000),
            ewl_u(6, 2000, "-", "lock-b", 2, 1_300_000),
            hrec(7, "", "di", "", "off", 3_600_000, None),
            hrec(8, "", "Sd", "-", "", 3_600_000, None),
        ];
        let wl = vec![
            checkin_wl(201, 1000, "lock-a", 600_000, 600_000, 1),
            checkin_wl(202, 2000, "lock-b", 600_000, 600_000, 1),
        ];
        let r = derive_lock(&recs, &wl, &all_lock_cfg());
        let doze = by_rule(&r, RULE_B2_DOZE);
        assert_eq!(doze.len(), 2, "Sd/di 并集去重后每锁恰一条：{doze:?}");
        let a = doze.iter().find(|f| f.entity_key == "uid|1000|0").unwrap();
        let b = doze.iter().find(|f| f.entity_key == "uid|2000|0").unwrap();
        assert_eq!(a.observed["intrusion_hold_msec"], AggNumber::Int(600_000));
        assert_eq!(b.observed["intrusion_hold_msec"], AggNumber::Int(600_000));
        assert_eq!(a.dimensions.as_ref().unwrap()["lock_name"], "lock-a");
        assert_eq!(b.dimensions.as_ref().unwrap()["lock_name"], "lock-b");
        assert!(
            by_rule(&r, RULE_B2_KWL).is_empty(),
            "10min<30min 不产长锁会话"
        );
    }

    #[test]
    fn di_full_doze_session_is_not_skipped() {
        let recs = vec![
            hrec(1, "", "di", "", "full", 0, None),
            ewl_u(2, 1000, "+", "lock-a", 1, 600_000),
            ewl_u(3, 1000, "-", "lock-a", 1, 1_200_000),
            hrec(4, "", "di", "", "off", 3_600_000, None),
        ];
        let wl = vec![checkin_wl(201, 1000, "lock-a", 600_000, 600_000, 1)];
        let r = derive_lock(&recs, &wl, &all_lock_cfg());
        let f = by_rule(&r, RULE_B2_DOZE);
        assert_eq!(f.len(), 1);
        assert_eq!(
            f[0].observed["intrusion_hold_msec"],
            AggNumber::Int(600_000)
        );
        assert_eq!(
            f[0].dimensions.as_ref().unwrap()["doze_source"],
            "device_idle_full"
        );
    }

    #[test]
    fn doze_no_overlap_no_finding() {
        let recs = vec![
            hrec(1, "", "Sd", "+", "", 0, None),
            hrec(2, "", "Sd", "-", "", 60_000, None),
            ewl_u(3, 1000, "+", "lock-a", 1, 120_000),
            ewl_u(4, 1000, "-", "lock-a", 1, 300_000),
        ];
        let wl = vec![checkin_wl(201, 1000, "lock-a", 180_000, 180_000, 1)];
        let r = derive_lock(&recs, &wl, &all_lock_cfg());
        assert!(by_rule(&r, RULE_B2_DOZE).is_empty());
    }

    #[test]
    fn reset_boundary_and_overflow_never_fabricate_closed_or_projected_holds() {
        // RESET 1_000_000ms：前段在边界截断不计入闭合长锁；后段显式闭合 40min 正常报。
        let recs = vec![
            ewl_u(1, 1000, "+", "JobLock", 1, 0),
            ewl_u(2, 1000, "+", "JobLock", 1, 1_000_000),
            ewl_u(3, 1000, "-", "JobLock", 1, 3_400_000),
        ];
        let wl = vec![checkin_wl(201, 1000, "JobLock", 2_400_000, 2_400_000, 1)];
        let r = derive_lock_full(&recs, &wl, &kwl_cfg(), 0, &[1_000_000_000], None);
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1, "skipped={:?}", r.skipped);
        assert_eq!(f[0].observed["hold_msec"], AggNumber::Int(2_400_000));
        assert_eq!(f[0].observed["censored"], AggNumber::Int(0));

        // OVERFLOW 2_000_000ms：-Ewl 在 OVERFLOW 后不入流 → 起点悬空不外推到 overflow-1
        let ov = vec![
            ewl_u(1, 1000, "+", "JobLock", 1, 0),
            ewl_u(2, 1000, "-", "JobLock", 1, 3_000_000),
        ];
        let r2 = derive_lock_full(&ov, &wl, &kwl_cfg(), 0, &[], Some(2_000_000_000));
        assert!(by_rule(&r2, RULE_B2_KWL).is_empty());
    }

    #[test]
    fn w_global_flag_never_produces_per_lock_findings_even_opt_in() {
        let recs = vec![
            hrec(1, "", "Sd", "+", "", 0, None),
            hrec(2, "uid|1000|0", "w", "+", "1", 0, None),
            hrec(3, "uid|2000|0", "w", "-", "2", 2_400_000, None),
            hrec(4, "", "Sd", "-", "", 3_600_000, None),
        ];
        let r = derive_lock(&recs, &[], &all_lock_cfg());
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(by_rule(&r, RULE_B2_DOZE).is_empty());
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B2_KWL
            && s.reason_code == "INSUFFICIENT_SAMPLES"
            && s.detail.contains("Ewl")));
    }

    #[test]
    fn bare_ewl_snapshot_does_not_restart_lock_session() {
        let recs = vec![
            ewl_u(1, 1000, "+", "TIME_TICK", 292, 0),
            ewl_u(2, 1000, "", "TIME_TICK", 292, 600_000),
            ewl_u(3, 1000, "-", "TIME_TICK", 292, 1_800_000),
        ];
        let wl = vec![checkin_wl(201, 1000, "TIME_TICK", 1_800_000, 1_800_000, 1)];
        let r = derive_lock(&recs, &wl, &kwl_cfg());
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1, "skipped={:?}", r.skipped);
        assert_eq!(f[0].observed["hold_msec"], AggNumber::Int(1_800_000));
        assert_eq!(f[0].observed["censored"], AggNumber::Int(0));
    }

    #[test]
    fn unresolved_ewl_identity_fails_closed_rule_without_cross_closing_others() {
        let recs = vec![
            ewl_u(1, 10242, "+", "LiveService", 439, 0),
            ewl_u(2, 1041, "+", "", 337, 1_000),
            ewl_u(3, 1041, "-", "", 337, 1_002),
            ewl_u(4, 10242, "-", "LiveService", 439, 1_800_000),
        ];
        // 共享事实层本身不跨锁关闭（LiveService 仍闭合于 1_800_000）
        let facts = build_history_lock_facts(&recs, &[], 0, &[], None);
        assert_eq!(facts.ewl_closed_intervals.len(), 1);
        assert_eq!(facts.ewl_closed_intervals[0].lock_name, "LiveService");
        assert_eq!(facts.ewl_closed_intervals[0].end_us, 1_800_000_000);
        // 规则层 fail-closed：存在未解析锁身份事件时不输出部分结论
        let wl = vec![checkin_wl(
            201,
            10242,
            "LiveService",
            1_800_000,
            1_800_000,
            1,
        )];
        let r = derive_lock(&recs, &wl, &kwl_cfg());
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_B2_KWL && s.reason_code == REASON_LOCK_STATE_INCONSISTENT));
    }

    #[test]
    fn finding_id_stable_across_runs() {
        let recs = vec![
            ewl_u(1, 1000, "+", "L1", 1, 0),
            ewl_u(2, 1000, "-", "L1", 1, 2_400_000),
            ewl_u(3, 2000, "+", "L2", 2, 2_400_000),
            ewl_u(4, 2000, "-", "L2", 2, 4_800_000),
        ];
        let wl = vec![
            checkin_wl(201, 1000, "L1", 2_400_000, 2_400_000, 1),
            checkin_wl(202, 2000, "L2", 2_400_000, 2_400_000, 1),
        ];
        let a = derive_lock(&recs, &wl, &kwl_cfg());
        let b = derive_lock(&recs, &wl, &kwl_cfg());
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        let ids: Vec<&str> = a.findings.iter().map(|f| f.finding_id.as_str()).collect();
        assert_eq!(ids, vec!["B-KWL-SESSION-001", "B-KWL-SESSION-002"]);
    }

    #[test]
    fn same_time_events_follow_source_sequence_not_record_hash() {
        let mut acquire = ewl_u(200, 1000, "+", "L", 1, 0);
        acquire
            .values
            .insert("source_event_seq".to_string(), RecordValue::Int(0));
        acquire
            .values
            .insert("token_index".to_string(), RecordValue::Int(0));
        let mut release = ewl_u(1, 1000, "-", "L", 1, 0);
        release
            .values
            .insert("source_event_seq".to_string(), RecordValue::Int(0));
        release
            .values
            .insert("token_index".to_string(), RecordValue::Int(1));
        let wl = vec![checkin_wl(201, 1000, "L", 10_000, 10_000, 1)];
        let r = derive_lock(&[release, acquire], &wl, &kwl_cfg());
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(!r
            .skipped
            .iter()
            .any(|s| s.reason_code == REASON_LOCK_STATE_INCONSISTENT));
    }

    #[test]
    fn bl_discharge_step_uses_chronology_and_constant_power_state() {
        let recs = vec![
            hrec(1, "", "BP", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 1_800_000, Some(90)),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B_DSG);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].observed["interval_msec"], AggNumber::Int(1_800_000));
        assert_eq!(f[0].observed["drop_pct"], AggNumber::Int(10));
        assert_eq!(
            f[0].observed["drain_rate_pct_per_hour"],
            AggNumber::Float(20.0)
        );
        assert_eq!(f[0].dimensions.as_ref().unwrap()["source"], "history_bl");
        assert!(by_rule(&r, RULE_B_CHG).is_empty());
    }

    #[test]
    fn bl_interval_may_start_at_reset_anchor() {
        let recs = vec![
            hrec(1, "", "BP", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 1_800_000, Some(90)),
        ];
        let r = derive_history_findings(&recs, "0".repeat(64).as_str(), 0, &[0], None);
        assert_eq!(by_rule(&r, RULE_B_DSG).len(), 1);
        assert!(!r
            .skipped
            .iter()
            .any(|s| { s.rule_id == RULE_B_DSG && s.detail.contains("cross RESET/START") }));
    }

    #[test]
    fn bl_charging_drop_is_not_reported_as_discharge() {
        let recs = vec![
            hrec(1, "", "BP", "+", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(50)),
            hrec(3, "", "Bl", "", "", 3_600_000, Some(49)),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B_CHG);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].observed["drop_pct"], AggNumber::Int(1));
        assert_eq!(f[0].dimensions.as_ref().unwrap()["power_state"], "charging");
        assert!(by_rule(&r, RULE_B_DSG).is_empty());
    }

    #[test]
    fn bl_nonphysical_short_drop_is_data_error_not_finding() {
        let recs = vec![
            hrec(1, "", "BP", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 13, Some(42)),
        ];
        let r = derive(&recs, 0);
        assert!(by_rule(&r, RULE_B_DSG).is_empty());
        assert!(r.skipped.iter().any(|s| {
            s.rule_id == RULE_B_DSG && s.detail.contains("physical rate sanity limit")
        }));
    }

    #[test]
    fn bl_drop_without_power_state_is_explicitly_partial() {
        let recs = vec![
            hrec(1, "", "Bl", "", "", 0, Some(100)),
            hrec(2, "", "Bl", "", "", 3_600_000, Some(90)),
        ];
        let r = derive(&recs, 0);
        assert!(by_rule(&r, RULE_B_DSG).is_empty());
        assert!(r.skipped.iter().any(|s| {
            s.rule_id == RULE_B_DSG && s.detail.contains("constant known BP/Bp/Bs state")
        }));
    }

    #[test]
    fn screen_off_drain_trigger() {
        // 灭屏 1h（0→3_600_000ms），Bl 100→95（5pct/h ≥3）。
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 3_600_000, Some(95)),
            hrec(4, "", "S", "+", "", 3_600_000, None),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_SCREEN);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].observed["drop_pct"], AggNumber::Int(5));
        assert_eq!(f[0].observed["session_msec"], AggNumber::Int(3_600_000));
        assert_eq!(
            f[0].observed["drain_rate_pct_per_hour"],
            AggNumber::Float(5.0)
        );
        assert_eq!(f[0].entity_key, "");
    }

    #[test]
    fn screen_off_aggregate_detects_fragmented_heavy_drain() {
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 300_000, Some(94)),
            hrec(4, "", "S", "+", "", 300_000, None),
            hrec(5, "", "S", "-", "", 600_000, None),
            hrec(6, "", "Bl", "", "", 600_000, Some(90)),
            hrec(7, "", "Bl", "", "", 900_000, Some(84)),
            hrec(8, "", "S", "+", "", 900_000, None),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_SCREEN);
        assert_eq!(f.len(), 3);
        let aggregate = f
            .iter()
            .find(|finding| {
                finding
                    .dimensions
                    .as_ref()
                    .and_then(|d| d.get("aggregation"))
                    == Some(&"all_valid_screen_off_sessions".to_string())
            })
            .unwrap();
        assert_eq!(aggregate.observed["session_count"], AggNumber::Int(2));
        assert_eq!(aggregate.observed["drop_pct"], AggNumber::Int(12));
        assert_eq!(
            aggregate.observed["drain_rate_pct_per_hour"],
            AggNumber::Float(72.0)
        );
        assert_eq!(
            aggregate.dimensions.as_ref().unwrap()["severity"],
            "standard"
        );
    }

    #[test]
    fn screen_off_below_threshold_no_finding() {
        // 1h 掉 1pct（<2pct 噪声门）。
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 3_600_000, Some(99)),
            hrec(4, "", "S", "+", "", 3_600_000, None),
        ];
        let r = derive(&recs, 0);
        assert!(by_rule(&r, RULE_B2_SCREEN).is_empty());
    }

    #[test]
    fn screen_off_uses_window_mah_when_bl_is_insufficient() {
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(30)),
            hrec(3, "", "Bl", "", "", 300_000, Some(30)),
            hrec(4, "", "S", "+", "", 300_000, None),
        ];
        let facts = crate::ai_context::PowerFacts {
            screen_off_realtime_msec: Some(1_200_000.0),
            screen_off_discharge_mah: Some(60.0),
            screen_off_drain_rate_mah_per_hour: Some(180.0),
            screen_off_drain_rate_pct_per_hour: Some(3.6),
            ..Default::default()
        };
        let report = derive_history_findings_with_power_facts(
            &recs,
            &"0".repeat(64),
            0,
            &[],
            None,
            &HistoryRuleConfig::default(),
            MAX_FINDINGS,
            Some(&facts),
        );
        let findings = by_rule(&report, RULE_B2_SCREEN);
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0].dimensions.as_ref().unwrap()["evaluation_mode"],
            "window_mah"
        );
        assert_eq!(
            findings[0].observed["drain_rate_mah_per_hour"],
            AggNumber::Float(180.0)
        );
    }

    #[test]
    fn wakeup_storm_trigger_and_top_share() {
        // 120 事件 476s 内（≥100/10min 校准阈值）：uid A×80、B×40 → share 80/120。
        let mut recs = Vec::new();
        for k in 0..120u8 {
            let entity = if k < 80 { "uid|1000|0" } else { "uid|2000|0" };
            recs.push(hrec(k + 1, entity, "Ewa", "", "1", (k as i64) * 4000, None));
        }
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_WAKE);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].observed["count"], AggNumber::Int(120));
        assert_eq!(f[0].entity_key, "uid|1000|0");
        assert_eq!(
            f[0].observed["top_uid_share"],
            AggNumber::Float(80.0 / 120.0)
        );
        assert_eq!(f[0].observed["top_event_count"], AggNumber::Int(80));
        assert_eq!(f[0].observed["top_uid"], AggNumber::Int(1000));
        assert_eq!(f[0].observed["wr_count"], AggNumber::Int(0));
        assert_eq!(f[0].observed["ewa_count"], AggNumber::Int(120));
        assert_eq!(f[0].observed["window_start_ms"], AggNumber::Int(0));
        assert_eq!(f[0].observed["window_end_ms"], AggNumber::Int(476_000));
        assert_eq!(f[0].dimensions.as_ref().unwrap()["source"], "app_ewa");
    }

    #[test]
    fn kernel_wakeup_storm_uses_reason_without_uid_attribution() {
        let mut recs = Vec::new();
        for k in 0..120u8 {
            let mut rec = hrec(k + 1, "", "wr", "", "1", (k as i64) * 1000, None);
            rec.values
                .insert("pool_uid".to_string(), RecordValue::Int(0));
            rec.values.insert(
                "pool_string".to_string(),
                RecordValue::Str(if k < 40 { "minority" } else { "majority" }.to_string()),
            );
            recs.push(rec);
        }
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_WAKE);
        assert_eq!(f.len(), 1);
        assert!(!f[0].observed.contains_key("top_uid"));
        assert!(!f[0].observed.contains_key("top_uid_count"));
        assert!(!f[0].observed.contains_key("top_uid_share"));
        assert_eq!(f[0].observed["top_event_count"], AggNumber::Int(80));
        assert_eq!(
            f[0].observed["top_event_share"],
            AggNumber::Float(80.0 / 120.0)
        );
        assert_eq!(f[0].dimensions.as_ref().unwrap()["top_reason"], "majority");
        assert_eq!(f[0].dimensions.as_ref().unwrap()["source"], "kernel_wr");
    }

    #[test]
    fn wakeup_below_count_no_finding() {
        // 99 事件（阈值 100 边界外）→不报。
        let mut recs = Vec::new();
        for k in 0..99u8 {
            recs.push(hrec(k + 1, "", "Ewa", "", "1", (k as i64) * 1000, None));
        }
        let r = derive(&recs, 0);
        assert!(by_rule(&r, RULE_B2_WAKE).is_empty());
    }

    #[test]
    fn mixed_wr_and_ewa_do_not_share_threshold_budget() {
        let mut recs = Vec::new();
        for k in 0..60u8 {
            recs.push(hrec(
                k + 1,
                "uid|1000|0",
                "wr",
                "",
                "1",
                (k as i64) * 1000,
                None,
            ));
            recs.push(hrec(
                k + 61,
                "uid|2000|0",
                "Ewa",
                "",
                "2",
                (k as i64) * 1000,
                None,
            ));
        }
        let r = derive(&recs, 0);
        assert!(by_rule(&r, RULE_B2_WAKE).is_empty(), "60+60 不得合成 100");
    }

    #[test]
    fn screen_off_mild_tier_is_explicit_and_configurable() {
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 14_400_000, Some(96)),
            hrec(4, "", "S", "+", "", 14_400_000, None),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_SCREEN);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].dimensions.as_ref().unwrap()["severity"], "mild");
        assert_eq!(
            f[0].threshold["mild_min_rate_pct_per_hour"],
            AggNumber::Float(0.8)
        );
    }

    /// N-3 反例：整数 Bl 差只够 mild，但窗口 mAh 速率 380.34 mAh/h（满充 3780 →
    /// ≈10.06%/h）达 standard；最终 severity 不得弱于 mAh 口径，且数值可对账。
    #[test]
    fn screen_off_high_window_mah_upgrades_mild_to_standard() {
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 14_400_000, Some(96)),
            hrec(4, "", "S", "+", "", 14_400_000, None),
        ];
        let facts = crate::ai_context::PowerFacts {
            battery_capacity_mah: Some(3780.0),
            screen_off_realtime_msec: Some(14_400_000.0),
            screen_off_discharge_mah: Some(1521.36),
            screen_off_drain_rate_mah_per_hour: Some(380.34),
            screen_off_drain_rate_pct_per_hour: Some(380.34 * 100.0 / 3780.0),
            ..Default::default()
        };
        let r = derive_history_findings_with_power_facts(
            &recs,
            &"0".repeat(64),
            0,
            &[],
            None,
            &HistoryRuleConfig::default(),
            MAX_FINDINGS,
            Some(&facts),
        );
        let f = by_rule(&r, RULE_B2_SCREEN);
        assert_eq!(f.len(), 1);
        assert_eq!(
            f[0].severity.as_deref(),
            Some("standard"),
            "高 mAh 不得判 mild"
        );
        let dims = f[0].dimensions.as_ref().unwrap();
        assert_eq!(dims["severity_bl_basis"], "mild");
        assert_eq!(dims["severity_mah_basis"], "standard");
        assert_eq!(dims["severity"], "standard");
        assert_eq!(
            f[0].observed["drain_rate_mah_per_hour"],
            AggNumber::Float(380.34),
            "与窗口 mAh 速率对账"
        );
        assert_eq!(
            f[0].observed["drain_rate_pct_per_hour"],
            AggNumber::Float(1.0),
            "Bl 整数差口径原值保留"
        );
        assert!(!f[0].evidence_record_ids.is_empty(), "证据指向输入记录");
    }

    /// 原则6：mAh 速率在但满充容量缺失 → 不造假折算，保留 Bl 口径并显式注明。
    #[test]
    fn screen_off_mah_missing_capacity_keeps_bl_and_notes() {
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 14_400_000, Some(96)),
            hrec(4, "", "S", "+", "", 14_400_000, None),
        ];
        let facts = crate::ai_context::PowerFacts {
            screen_off_realtime_msec: Some(14_400_000.0),
            screen_off_drain_rate_mah_per_hour: Some(380.34),
            screen_off_drain_rate_pct_per_hour: None,
            ..Default::default()
        };
        let r = derive_history_findings_with_power_facts(
            &recs,
            &"0".repeat(64),
            0,
            &[],
            None,
            &HistoryRuleConfig::default(),
            MAX_FINDINGS,
            Some(&facts),
        );
        let f = by_rule(&r, RULE_B2_SCREEN);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].severity.as_deref(), Some("mild"));
        assert!(f[0].dimensions.as_ref().unwrap()["mah_basis"].contains("capacity missing"));
    }

    /// 正例：真实轻度待机（窗口 mAh 速率低）仍报 mild，不被误升级。
    #[test]
    fn screen_off_low_window_mah_stays_mild() {
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 14_400_000, Some(96)),
            hrec(4, "", "S", "+", "", 14_400_000, None),
        ];
        let facts = crate::ai_context::PowerFacts {
            battery_capacity_mah: Some(3780.0),
            screen_off_realtime_msec: Some(14_400_000.0),
            screen_off_drain_rate_mah_per_hour: Some(20.0),
            screen_off_drain_rate_pct_per_hour: Some(20.0 * 100.0 / 3780.0),
            ..Default::default()
        };
        let r = derive_history_findings_with_power_facts(
            &recs,
            &"0".repeat(64),
            0,
            &[],
            None,
            &HistoryRuleConfig::default(),
            MAX_FINDINGS,
            Some(&facts),
        );
        let f = by_rule(&r, RULE_B2_SCREEN);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].severity.as_deref(), Some("mild"));
    }

    /// 原则5：显式 enabled=0 熔断目标规则（RULE_DISABLED），其他规则不受影响。
    #[test]
    fn screen_off_disabled_rule_skips_with_reason() {
        let recs = vec![
            hrec(1, "", "S", "-", "", 0, None),
            hrec(2, "", "Bl", "", "", 0, Some(100)),
            hrec(3, "", "Bl", "", "", 3_600_000, Some(95)),
            hrec(4, "", "S", "+", "", 3_600_000, None),
        ];
        let config = HistoryRuleConfig {
            screen_enabled: false,
            ..HistoryRuleConfig::default()
        };
        let r = derive_history_findings_with_power_facts(
            &recs,
            &"0".repeat(64),
            0,
            &[],
            None,
            &config,
            MAX_FINDINGS,
            None,
        );
        assert!(by_rule(&r, RULE_B2_SCREEN).is_empty());
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B2_SCREEN
            && s.reason_code == "RULE_DISABLED"
            && s.detail.contains("enabled=0")));
        assert!(!r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_B2_WAKE && s.reason_code == "RULE_DISABLED"));
        // 默认开启照常命中（正例）。
        let d = derive(&recs, 0);
        assert_eq!(by_rule(&d, RULE_B2_SCREEN).len(), 1);
    }

    #[test]
    fn wakeup_storm_disabled_rule_skips_with_reason() {
        let mut recs = Vec::new();
        for k in 0..120u8 {
            recs.push(hrec(
                k + 1,
                "uid|1000|0",
                "Ewa",
                "",
                "1",
                (k as i64) * 4000,
                None,
            ));
        }
        let config = HistoryRuleConfig {
            wake_enabled: false,
            ..HistoryRuleConfig::default()
        };
        let r = derive_history_findings_with_power_facts(
            &recs,
            &"0".repeat(64),
            0,
            &[],
            None,
            &config,
            MAX_FINDINGS,
            None,
        );
        assert!(by_rule(&r, RULE_B2_WAKE).is_empty());
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_B2_WAKE && s.reason_code == "RULE_DISABLED"));
        let d = derive(&recs, 0);
        assert_eq!(by_rule(&d, RULE_B2_WAKE).len(), 1, "默认开启正常命中");
    }

    #[test]
    fn dsg_disabled_rule_skips_without_affecting_chg() {
        let recs = vec![
            hrec(1, "", "Bl", "", "", 0, Some(90)),
            hrec(2, "", "Bl", "", "", 600_000, Some(80)),
        ];
        let config = HistoryRuleConfig {
            dsg_enabled: false,
            ..HistoryRuleConfig::default()
        };
        let r = derive_history_findings_with_power_facts(
            &recs,
            &"0".repeat(64),
            0,
            &[],
            None,
            &config,
            MAX_FINDINGS,
            None,
        );
        assert!(by_rule(&r, RULE_B_DSG).is_empty());
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_B_DSG && s.reason_code == "RULE_DISABLED"));
        assert!(!r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_B_CHG && s.reason_code == "RULE_DISABLED"));
    }
}
