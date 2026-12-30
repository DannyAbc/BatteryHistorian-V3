//! history-findings（P63／B2 规则消费 history 投影；owner D1＝甲2 独立车道）。
//!
//! 车道＝CLI `history-findings`（每批新 CLI）消费 P62 history 投影记录，
//! stdout＝findings/v1 JSON（**schema 复用零改动**）；不入共享 `derive_findings`
//! /seal/extract-records/HTML/ai-context（既有面零漂移；P61/P62 独立车道哲学＋
//! P65 D7 教训）。
//!
//! 规则（D3＝4 规则全量；阈值＝登记候选常量，启发式·事实比较·非因果断言）：
//! - B-SCREEN-OFF-DRAIN：灭屏会话（-S→+S）Bl 掉电率；
//! - B-KWL-SESSION：全局 wakelock 位连续持有（首次 holder 标签归因＋证据门）；
//! - B-DOZE-INTRUSION：doze 会话（+Sd→-Sd）内 wakelock 侵入持有；
//! - B-WAKEUP-STORM：wr/Ewa 事件时间聚簇。
//!
//! D2 政策（P66 V3 证据闭合；owner 2026-11-25 晚批复）：
//! - `+w=val` 且 held＝隐式释放＋取得（holder 转移，闭旧开新同时间戳）＋
//!   `transition_artifact_count` 注解；**证据门**＝文件级
//!   `skipped_history_lines > 0`（P61 行级解析跳过计数，含负 delta；口径登记
//!   registry）；零跳过文件该形态→保守丢弃歧义区间＋显式 skip 登记；
//! - 裸 `w=val`（tr 空）＝AOSP held 期 tag 更新（BatteryStats:6715-6724）→
//!   holder 替换、区间闭旧开新、**无** artifact 注解（合法语义，不受证据门）；
//! - `-w` 无 held＝取得行被丢弃/缺失，起点不可知不猜→skip 登记；
//! - `+w` 空值＝汇总开始态报告（holder 未知）→不建区间（P62 POOL_MISSING 面）。
//!
//! 时间域红线（P36 §4.1）：全部比较在 time_us 同域；未锚定（time None）记录
//! 不入区间/会话/聚簇＋PARTIAL_DATA 显式登记。缺失不填 0、不猜值（ADR-D7）。
//! 确定性：无当前时间/随机 ID；事件序＝(time_us, record_id hex)；finding_id＝
//! `<rule_id>-<NNN>`（稳定序内每规则 001 起，findings.rs 先例）。

use std::collections::BTreeMap;

use bh_query::AggNumber;
use bh_record::{RecordValue, StandardRecord};

use crate::findings::{
    derived_num, num_value, skip, Finding, FindingsCase, FindingsReport, RuleDecl, SkippedRule,
    FINDINGS_SCHEMA_VERSION, FINDING_EVIDENCE_LIMIT, MAX_FINDINGS,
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

const M_SYS: &str = "system.history.event";
const M_APP: &str = "app.history.event";

/// token 事件视图（time_us 同域；未锚定记录不入流）。
struct Ev<'a> {
    t_us: i64,
    tr: String,
    /// holder 在场＝投影 pool_index 键（P62 池 token raw value 消费为 pool_index，
    /// values 无 "value" 键；未解析池哨兵亦带 pool_index）。
    has_pool: bool,
    rec: &'a StandardRecord,
}

fn str_value(rec: &StandardRecord, key: &str) -> String {
    match rec.values.get(key) {
        Some(RecordValue::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

/// 收集指定 token 的带时间事件，(time_us, record_id hex) 确定序。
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
                    has_pool: matches!(r.values.get("pool_index"), Some(RecordValue::Int(_))),
                    rec: r,
                })
        })
        .collect();
    out.sort_by_key(|a| (a.t_us, a.rec.id.to_hex()));
    out
}

/// wakelock 区间（D2＝B 重建；entity＝投影冻结归一 uid 键）。
struct WInterval<'a> {
    entity: String,
    metric: String,
    start_us: i64,
    end_us: i64,
    start_rec: &'a StandardRecord,
    end_rec: &'a StandardRecord,
    artifacts: u64,
    censored: bool,
    /// 归因白名单：pool_uid Int ≥0（uid 0 系统/root 保留）；负 uid（screen
    /// 仪表 wakelock，AOSP Impl:6009）/未解析池（哨兵/缺值）→不可归因排除。
    eligible: bool,
}

/// holder 归因 eligibility（预演裁定：screen uid -1 70h 伪影排除）。
fn holder_eligible(rec: &StandardRecord) -> bool {
    matches!(rec.values.get("pool_uid"), Some(RecordValue::Int(u)) if *u >= 0)
}

/// D2＝B 区间重建（全局 held 单态＝AOSP STATE_WAKE_LOCK_FLAG 语义）。
/// RESET/START 清态边界（冻结 newDeviceState）：边界时刻闭旧区间（右删失）、
/// held 清空；区间不跨边界（投影无锚点记录，边界由 CLI 自 P61 事件流提取）。
fn build_w_intervals<'a>(
    w: &[Ev<'a>],
    window_end_us: Option<i64>,
    evidence_gate: bool,
    clear_times_us: &[i64],
    skipped: &mut Vec<SkippedRule>,
) -> Vec<WInterval<'a>> {
    let mut out: Vec<WInterval<'a>> = Vec::new();
    // held＝(entity, metric, start_us, start_rec, artifacts)
    let mut held: Option<(String, String, i64, &'a StandardRecord, u64)> = None;
    let mut gate_discards = 0u64;
    let mut orphan_releases = 0u64;
    let mut clears: Vec<i64> = clear_times_us.to_vec();
    clears.sort_unstable();
    let mut ci = 0usize;
    let mut last_rec: Option<&'a StandardRecord> = None;
    let close = |held: &mut Option<(String, String, i64, &'a StandardRecord, u64)>,
                 end_us: i64,
                 end_rec: &'a StandardRecord,
                 censored: bool,
                 out: &mut Vec<WInterval<'a>>| {
        if let Some((entity, metric, start_us, start_rec, artifacts)) = held.take() {
            out.push(WInterval {
                entity,
                metric,
                start_us,
                end_us,
                start_rec,
                end_rec,
                artifacts,
                censored,
                eligible: holder_eligible(start_rec),
            });
        }
    };
    for ev in w {
        while ci < clears.len() && clears[ci] <= ev.t_us {
            if held.is_some() {
                let end_rec = last_rec.unwrap_or(ev.rec);
                close(&mut held, clears[ci], end_rec, true, &mut out);
            }
            ci += 1;
        }
        let tr = ev.tr.as_str();
        if tr == "+" || tr.is_empty() {
            if !ev.has_pool {
                // 汇总开始态报告（holder 未知）：held 时忽略（冻结语义）；
                // 非 held 不建区间（不可归因，P62 POOL_MISSING 面）。
                continue;
            }
            let entity = ev.rec.order_key.entity_key.0.clone();
            let metric = ev.rec.order_key.metric_name.clone();
            if held.is_some() {
                if tr.is_empty() {
                    // 裸 w=val＝AOSP tag 更新（合法）：holder 替换，无 artifact。
                    close(&mut held, ev.t_us, ev.rec, false, &mut out);
                    held = Some((entity, metric, ev.t_us, ev.rec, 0));
                } else if evidence_gate {
                    // +w=val 持中＋跳过证据＝隐式释放＋取得（P66 因果实证）。
                    close(&mut held, ev.t_us, ev.rec, false, &mut out);
                    held = Some((entity, metric, ev.t_us, ev.rec, 1));
                } else {
                    // 零跳过文件：保守丢弃歧义区间（不猜），新开观测区间。
                    close(&mut held, ev.t_us, ev.rec, false, &mut out);
                    out.pop(); // close 必推入一条（held Some）；丢弃＝不入 findings。
                    gate_discards += 1;
                    held = Some((entity, metric, ev.t_us, ev.rec, 0));
                }
            } else {
                held = Some((entity, metric, ev.t_us, ev.rec, 0));
            }
        } else if tr == "-" {
            if held.is_some() {
                close(&mut held, ev.t_us, ev.rec, false, &mut out);
            } else {
                orphan_releases += 1;
            }
        }
        // 未知 transition：投影面不产（P61 FLAG_TRANSITION notice），不猜。
        last_rec = Some(ev.rec);
    }
    while ci < clears.len() {
        if held.is_some() {
            let end_rec = last_rec.expect("held implies prior w event");
            close(&mut held, clears[ci], end_rec, true, &mut out);
        }
        ci += 1;
    }
    if held.is_some() {
        if let Some(end) = window_end_us {
            let end_rec = last_rec.expect("held implies prior w event");
            close(&mut held, end, end_rec, true, &mut out);
        }
    }
    if gate_discards > 0 {
        skipped.push(skip(
            RULE_B2_KWL,
            "PARTIAL_DATA",
            "wakelock acquire while held without parse-skip evidence; ambiguous interval discarded"
                .to_string(),
        ));
    }
    if orphan_releases > 0 {
        skipped.push(skip(
            RULE_B2_KWL,
            "PARTIAL_DATA",
            "wakelock release without matching acquire; interval start unknown".to_string(),
        ));
    }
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
        "min_hold_msec".to_string(),
        AggNumber::Int(config.kwl_min_hold),
    );
    let mut doze = BTreeMap::new();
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
    vec![
        RuleDecl {
            rule_id: RULE_B2_DOZE.to_string(),
            description: "Sd 或 di=full/light 会话内全局 wakelock 区间与首次取得者标签重叠≥阈值；doze_source 分源，启发式·非因果断言".to_string(),
            thresholds: doze,
        },
        RuleDecl {
            rule_id: RULE_B2_KWL.to_string(),
            description: "全局 wakelock 位连续区间≥阈值，并按首次取得者标签归因；非 per-pool/per-UID 锁会话，含歧义与删失标记".to_string(),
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
            let mut per_entity: BTreeMap<&str, usize> = BTreeMap::new();
            for ev in &events[i..=j] {
                *per_entity
                    .entry(ev.rec.order_key.entity_key.0.as_str())
                    .or_insert(0) += 1;
            }
            let (top_entity, top_count) = per_entity
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
                .map(|(k, v)| (k.to_string(), *v))
                .unwrap();
            let top_rec = events[i..=j]
                .iter()
                .find(|ev| ev.rec.order_key.entity_key.0 == top_entity)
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
            let top_reason = if source == "kernel_wr" {
                let value = str_value(top_rec, "pool_string");
                (!value.is_empty()).then_some(value)
            } else {
                None
            };
            let mut dimensions = vec![("source", source)];
            if let Some(reason) = top_reason.as_deref() {
                dimensions.push(("top_reason", reason));
            }
            let mut threshold = BTreeMap::new();
            threshold.insert("min_count".to_string(), AggNumber::Int(min_count as i64));
            threshold.insert("window_msec".to_string(), AggNumber::Int(window_msec));
            let metric = if top_entity.is_empty() { M_SYS } else { M_APP };
            findings.push(with_dimensions(
                mk_finding(
                    RULE_B2_WAKE,
                    top_entity,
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
    let window = summary_window(records);
    let mut findings: Vec<Finding> = Vec::new();
    let mut skipped: Vec<SkippedRule> = Vec::new();

    let s = token_events(records, &["S"], overflow_time_us);
    let sd = token_events(records, &["Sd"], overflow_time_us);
    let di = token_events(records, &["di"], overflow_time_us);
    let w = token_events(records, &["w"], overflow_time_us);
    let bl = token_events(records, &["Bl"], overflow_time_us);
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
        for rule in [RULE_B2_DOZE, RULE_B2_KWL, RULE_B2_SCREEN, RULE_B2_WAKE] {
            skipped.push(skip(
                rule,
                "PARTIAL_DATA",
                "history records unanchored (time_us null)".to_string(),
            ));
        }
        return assemble(records, records_sha256, window, findings, skipped, config);
    }

    // ── B-KWL-SESSION（D2=B 区间重建）──
    let intervals = build_w_intervals(
        &w,
        eff_end,
        skipped_history_lines > 0,
        clear_times_us,
        &mut skipped,
    );
    if w.is_empty() {
        skipped.push(skip(
            RULE_B2_KWL,
            "INSUFFICIENT_SAMPLES",
            "token w absent in history projection".to_string(),
        ));
    }
    let mut ineligible = 0u64;
    for iv in &intervals {
        if !iv.eligible {
            ineligible += 1;
            continue;
        }
        let hold_ms = (iv.end_us - iv.start_us) / 1000;
        if hold_ms < config.kwl_min_hold {
            continue;
        }
        let mut observed = BTreeMap::new();
        observed.insert("hold_msec".to_string(), AggNumber::Int(hold_ms));
        observed.insert(
            "transition_artifact_count".to_string(),
            AggNumber::Int(iv.artifacts as i64),
        );
        observed.insert(
            "censored".to_string(),
            AggNumber::Int(if iv.censored { 1 } else { 0 }),
        );
        if let Some(pool) = num_value(iv.start_rec, "pool_index") {
            observed.insert("start_pool_index".to_string(), derived_num(pool));
        }
        if let Some(pool) = num_value(iv.end_rec, "pool_index") {
            observed.insert("end_pool_index".to_string(), derived_num(pool));
        }
        let mut threshold = BTreeMap::new();
        threshold.insert(
            "min_hold_msec".to_string(),
            AggNumber::Int(config.kwl_min_hold),
        );
        findings.push(with_dimensions(
            mk_finding(
                RULE_B2_KWL,
                iv.entity.clone(),
                iv.metric.clone(),
                observed,
                threshold,
                vec![iv.start_rec, iv.end_rec],
            ),
            &[("attribution_scope", "global_flag_initial_holder")],
        ));
    }

    if ineligible > 0 {
        skipped.push(skip(
            RULE_B2_KWL,
            "PARTIAL_DATA",
            "wakelock holder uid negative or unresolved; interval not attributable to app uid"
                .to_string(),
        ));
    }

    // ── B-SCREEN-OFF-DRAIN ──
    if s.is_empty() {
        skipped.push(skip(
            RULE_B2_SCREEN,
            "INSUFFICIENT_SAMPLES",
            "token S absent in history projection".to_string(),
        ));
    }
    let screen_sessions = build_sessions(&s, "-", "+", eff_end, clear_times_us);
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
        let (Some(l0), Some(l1)) = (num_value(first.rec, "num"), num_value(last.rec, "num")) else {
            continue;
        };
        let drop = l0 - l1;
        let rate = drop / (dur_ms as f64 / 3.6e6);
        let standard = dur_ms >= config.screen_min_session
            && drop >= config.screen_min_drop
            && rate >= config.screen_min_rate;
        let mild = rate >= config.screen_mild_min_rate
            && (dur_ms >= config.screen_mild_min_session || drop >= config.screen_mild_min_drop);
        if !standard && !mild {
            continue;
        }
        let severity = if standard { "standard" } else { "mild" };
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
            &[("severity", severity)],
        ));
    }

    // ── B-DOZE-INTRUSION：screen doze 与 device idle 分源建会话 ──
    if sd.is_empty() && di.is_empty() {
        skipped.push(skip(
            RULE_B2_DOZE,
            "INSUFFICIENT_SAMPLES",
            "tokens Sd/di absent in history projection".to_string(),
        ));
    }
    if w.is_empty() && (!sd.is_empty() || !di.is_empty()) {
        skipped.push(skip(
            RULE_B2_DOZE,
            "INSUFFICIENT_SAMPLES",
            "token w absent in history projection".to_string(),
        ));
    }
    let mut doze_sessions: Vec<DozeSession> =
        build_sessions(&sd, "+", "-", eff_end, clear_times_us)
            .into_iter()
            .map(|session| DozeSession {
                session,
                source: "screen_doze",
            })
            .collect();
    let (di_sessions, unknown_di) = build_di_sessions(&di, eff_end, clear_times_us);
    doze_sessions.extend(di_sessions);
    doze_sessions.sort_by_key(|s| (s.session.start_us, s.session.end_us, s.source));
    if unknown_di > 0 {
        skipped.push(skip(
            RULE_B2_DOZE,
            "PARTIAL_DATA",
            format!("{unknown_di} di events with unknown state value"),
        ));
    }
    for doze in &doze_sessions {
        let ses = &doze.session;
        let ses_ms = (ses.end_us - ses.start_us) / 1000;
        for iv in &intervals {
            if !iv.eligible {
                continue;
            }
            let overlap_us = ses.end_us.min(iv.end_us) - ses.start_us.max(iv.start_us);
            let overlap_ms = overlap_us / 1000;
            if overlap_ms < config.doze_min_hold {
                continue;
            }
            let mut observed = BTreeMap::new();
            observed.insert(
                "intrusion_hold_msec".to_string(),
                AggNumber::Int(overlap_ms),
            );
            observed.insert("doze_session_msec".to_string(), AggNumber::Int(ses_ms));
            let mut threshold = BTreeMap::new();
            threshold.insert(
                "min_intrusion_hold_msec".to_string(),
                AggNumber::Int(config.doze_min_hold),
            );
            findings.push(with_dimensions(
                mk_finding(
                    RULE_B2_DOZE,
                    iv.entity.clone(),
                    iv.metric.clone(),
                    observed,
                    threshold,
                    vec![ses.start_rec, ses.end_rec, iv.start_rec, iv.end_rec],
                ),
                &[("doze_source", doze.source)],
            ));
        }
    }

    // ── B-WAKEUP-STORM：内核唤醒原因与应用 wakeup 分源建簇 ──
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

    assemble(records, records_sha256, window, findings, skipped, config)
}

fn assemble(
    records: &[StandardRecord],
    records_sha256: &str,
    window: crate::SummaryWindow,
    mut findings: Vec<Finding>,
    mut skipped: Vec<SkippedRule>,
    config: &HistoryRuleConfig,
) -> FindingsReport {
    findings.sort_by(|a, b| {
        (
            &a.rule_id,
            &a.entity_key,
            &a.metric_name,
            a.evidence_record_ids.first(),
        )
            .cmp(&(
                &b.rule_id,
                &b.entity_key,
                &b.metric_name,
                b.evidence_record_ids.first(),
            ))
    });
    let mut counter: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &mut findings {
        let n = counter.entry(f.rule_id.as_str()).or_insert(0);
        *n += 1;
        f.finding_id = format!("{}-{:03}", f.rule_id, n);
    }
    let truncated = findings.len() > MAX_FINDINGS;
    findings.truncate(MAX_FINDINGS);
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
        truncated,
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

    #[test]
    fn empty_records_all_skipped() {
        let r = derive(&[], 0);
        assert!(r.findings.is_empty());
        assert_eq!(r.skipped.len(), 4);
        assert_eq!(r.schema_version, "findings/v1");
        assert_eq!(r.rules.len(), 4);
    }

    #[test]
    fn unanchored_all_partial_data() {
        let mut rec = hrec(1, "", "w", "+", "1", 0, None);
        rec.time = None;
        rec.order_key.optional_time = None;
        let r = derive(&[rec], 0);
        assert!(r.findings.is_empty());
        assert_eq!(r.skipped.len(), 4);
        assert!(r.skipped.iter().all(|s| s.reason_code == "PARTIAL_DATA"));
    }

    #[test]
    fn kwl_normal_hold_finding() {
        // uid 10173 持有 40min（0→2_400_000ms）。
        let recs = vec![
            hrec(1, "uid|10173|0", "w", "+", "1", 0, None),
            hrec(2, "uid|10173|0", "w", "-", "", 2_400_000, None),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].observed["hold_msec"], AggNumber::Int(2_400_000));
        assert_eq!(
            f[0].observed["transition_artifact_count"],
            AggNumber::Int(0)
        );
        assert_eq!(f[0].observed["censored"], AggNumber::Int(0));
        assert_eq!(f[0].finding_id, "B-KWL-SESSION-001");
        assert_eq!(f[0].evidence_record_ids.len(), 2);
    }

    #[test]
    fn kwl_short_hold_no_finding() {
        let recs = vec![
            hrec(1, "uid|10173|0", "w", "+", "1", 0, None),
            hrec(2, "uid|10173|0", "w", "-", "", 60_000, None),
        ];
        let r = derive(&recs, 0);
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
    }

    #[test]
    fn kwl_artifact_transition_gate_open() {
        // A 持 20min，+w=B（artifact 转移），B 持 20min → 两区间各 20min <30min
        // 不产 finding；延长 B 到 40min 总窗验证 artifact 注解。
        let recs = vec![
            hrec(1, "uid|1000|0", "w", "+", "1", 0, None),
            hrec(2, "uid|2000|0", "w", "+", "2", 1_200_000, None),
            hrec(3, "uid|2000|0", "w", "-", "", 3_600_000, None),
        ];
        let r = derive(&recs, 1686);
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1); // B 区间 2_400_000ms ≥30min
        assert_eq!(f[0].entity_key, "uid|2000|0");
        assert_eq!(
            f[0].observed["transition_artifact_count"],
            AggNumber::Int(1)
        );
        assert!(r.skipped.iter().all(|s| s.reason_code != "PARTIAL_DATA"));
    }

    #[test]
    fn kwl_artifact_gate_zero_discard() {
        // 零跳过文件：A 区间保守丢弃＋skip 登记；B 区间正常。
        let recs = vec![
            hrec(1, "uid|1000|0", "w", "+", "1", 0, None),
            hrec(2, "uid|2000|0", "w", "+", "2", 1_200_000, None),
            hrec(3, "uid|2000|0", "w", "-", "", 3_600_000, None),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].entity_key, "uid|2000|0");
        assert_eq!(
            f[0].observed["transition_artifact_count"],
            AggNumber::Int(0)
        );
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_B2_KWL && s.detail.contains("without parse-skip evidence")));
    }

    #[test]
    fn kwl_tag_update_bare_w_no_artifact() {
        // 裸 w=val（tr 空）＝AOSP tag 更新：holder 替换无 artifact，不受证据门。
        let recs = vec![
            hrec(1, "uid|1000|0", "w", "+", "1", 0, None),
            hrec(2, "uid|2000|0", "w", "", "2", 1_200_000, None),
            hrec(3, "uid|2000|0", "w", "-", "", 3_600_000, None),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].entity_key, "uid|2000|0");
        assert_eq!(
            f[0].observed["transition_artifact_count"],
            AggNumber::Int(0)
        );
        assert!(r.skipped.iter().all(|s| s.reason_code != "PARTIAL_DATA"));
    }

    #[test]
    fn kwl_orphan_release_skip() {
        let recs = vec![hrec(1, "", "w", "-", "", 1000, None)];
        let r = derive(&recs, 0);
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(r
            .skipped
            .iter()
            .any(|s| s.detail.contains("release without matching acquire")));
    }

    #[test]
    fn kwl_censored_end() {
        // 无 -w：右删失到窗末（末事件时刻），censored=1。
        let recs = vec![
            hrec(1, "uid|1000|0", "w", "+", "1", 0, None),
            hrec(2, "", "Bl", "", "", 2_400_000, Some(90)),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].observed["censored"], AggNumber::Int(1));
        assert_eq!(f[0].observed["hold_msec"], AggNumber::Int(2_400_000));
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
    fn doze_intrusion_trigger() {
        // doze 0→3_600_000；w 持有 600_000→1_200_000（10min ≥60s）。
        let recs = vec![
            hrec(1, "", "Sd", "+", "", 0, None),
            hrec(2, "uid|1000|0", "w", "+", "1", 600_000, None),
            hrec(3, "uid|1000|0", "w", "-", "", 1_200_000, None),
            hrec(4, "", "Sd", "-", "", 3_600_000, None),
        ];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_DOZE);
        assert_eq!(f.len(), 1);
        assert_eq!(
            f[0].observed["intrusion_hold_msec"],
            AggNumber::Int(600_000)
        );
        assert_eq!(f[0].entity_key, "uid|1000|0");
    }

    #[test]
    fn doze_no_overlap_no_finding() {
        let recs = vec![
            hrec(1, "", "Sd", "+", "", 0, None),
            hrec(2, "", "Sd", "-", "", 60_000, None),
            hrec(3, "uid|1000|0", "w", "+", "1", 120_000, None),
            hrec(4, "uid|1000|0", "w", "-", "", 300_000, None),
        ];
        let r = derive(&recs, 0);
        assert!(by_rule(&r, RULE_B2_DOZE).is_empty());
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
                RecordValue::Str("test_wakeup_reason".to_string()),
            );
            recs.push(rec);
        }
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_WAKE);
        assert_eq!(f.len(), 1);
        assert!(!f[0].observed.contains_key("top_uid"));
        assert!(!f[0].observed.contains_key("top_uid_count"));
        assert!(!f[0].observed.contains_key("top_uid_share"));
        assert_eq!(f[0].observed["top_event_count"], AggNumber::Int(120));
        assert_eq!(f[0].observed["top_event_share"], AggNumber::Float(1.0));
        assert_eq!(
            f[0].dimensions.as_ref().unwrap()["top_reason"],
            "test_wakeup_reason"
        );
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
    fn kwl_screen_holder_excluded() {
        // screen 仪表 wakelock（uid -1，AOSP Impl:6009）→不可归因排除＋登记。
        let mut a = hrec(1, "", "w", "+", "195", 0, None);
        a.values
            .insert("pool_uid".to_string(), RecordValue::Int(-1));
        let b = hrec(2, "", "w", "-", "", 2_400_000, None);
        let r = derive(&[a, b], 0);
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(r
            .skipped
            .iter()
            .any(|s| s.detail.contains("not attributable")));
    }

    #[test]
    fn kwl_unresolved_pool_excluded() {
        // 未解析池（无 pool_uid，哨兵/缺值）→排除＋登记。
        let mut a = hrec(1, "", "w", "+", "32766", 0, None);
        a.values.remove("pool_uid");
        let b = hrec(2, "", "w", "-", "", 2_400_000, None);
        let r = derive(&[a, b], 0);
        assert!(by_rule(&r, RULE_B2_KWL).is_empty());
        assert!(r
            .skipped
            .iter()
            .any(|s| s.detail.contains("not attributable")));
    }

    #[test]
    fn reset_splits_intervals() {
        // RESET 1_000_000ms：前区间右删失（16.7min<30 不报）；后区间 40min 报。
        let recs = vec![
            hrec(1, "uid|1000|0", "w", "+", "1", 0, None),
            hrec(2, "uid|1000|0", "w", "+", "1", 1_500_000, None),
            hrec(3, "", "w", "-", "", 3_900_000, None),
        ];
        let r = derive_history_findings(&recs, &"0".repeat(64), 0, &[1_000_000_000], None);
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].observed["hold_msec"], AggNumber::Int(2_400_000));
        assert_eq!(f[0].observed["censored"], AggNumber::Int(0));
    }

    #[test]
    fn overflow_excludes_later_events() {
        // OVERFLOW 2_000_000ms：其后 -w 不入流→区间右删失到 overflow-1µs。
        let recs = vec![
            hrec(1, "uid|1000|0", "w", "+", "1", 0, None),
            hrec(2, "", "w", "-", "", 3_000_000, None),
        ];
        let r = derive_history_findings(&recs, &"0".repeat(64), 0, &[], Some(2_000_000_000));
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].observed["censored"], AggNumber::Int(1));
        assert_eq!(f[0].observed["hold_msec"], AggNumber::Int(1_999_999));
    }

    #[test]
    fn finding_id_stable_across_runs() {
        // 顺序区间（全局 held 单态＝AOSP flag 语义；同时 +w 属转移非并行）。
        let recs = vec![
            hrec(1, "uid|1000|0", "w", "+", "1", 0, None),
            hrec(2, "", "w", "-", "", 2_400_000, None),
            hrec(3, "uid|2000|0", "w", "+", "2", 2_400_000, None),
            hrec(4, "", "w", "-", "", 4_800_000, None),
        ];
        let a = derive(&recs, 0);
        let b = derive(&recs, 0);
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        let ids: Vec<&str> = a.findings.iter().map(|f| f.finding_id.as_str()).collect();
        assert_eq!(ids, vec!["B-KWL-SESSION-001", "B-KWL-SESSION-002"]);
    }

    #[test]
    fn di_full_doze_session_is_not_skipped() {
        let recs = vec![
            hrec(1, "", "di", "", "full", 0, None),
            hrec(2, "uid|1000|0", "w", "+", "1", 600_000, None),
            hrec(3, "uid|1000|0", "w", "-", "", 1_200_000, None),
            hrec(4, "", "di", "", "off", 3_600_000, None),
        ];
        let r = derive(&recs, 0);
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
        assert!(!r
            .skipped
            .iter()
            .any(|s| s.detail.contains("tokens Sd/di absent")));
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
    fn indexed_release_does_not_reattribute_global_wakelock_interval() {
        let mut end = hrec(2, "uid|2000|0", "w", "-", "", 2_400_000, None);
        end.values
            .insert("pool_index".to_string(), RecordValue::Int(2));
        let recs = vec![hrec(1, "uid|1000|0", "w", "+", "1", 0, None), end];
        let r = derive(&recs, 0);
        let f = by_rule(&r, RULE_B2_KWL);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].entity_key, "uid|1000|0");
        assert_eq!(f[0].observed["start_pool_index"], AggNumber::Int(1));
        assert_eq!(f[0].observed["end_pool_index"], AggNumber::Int(2));
        assert_eq!(
            f[0].dimensions.as_ref().unwrap()["attribution_scope"],
            "global_flag_initial_holder"
        );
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
}
