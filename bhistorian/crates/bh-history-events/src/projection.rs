//! records/v1 history 投影（P62/B2；PLAN-P62 设计裁定）。
//!
//! 独立车道：history-events/v1 面 → records/v1 StandardRecord（仅 history 记录），
//! 不并入 extract-records 默认输出（cheetah vers 36 既有真实 golden 车道零漂移）。
//! 冻结复用：record_id_v1（bh-provenance）＋app_id（bh-history 冻结 packageutils
//! 归一）＋EntityRef::Uid sort_key（bh-domain）；bh-checkin/bh-record 零改动。
//!
//! metric 族（D3 命名已批）：system.history.event／app.history.event／
//! system.history.step／app.history.step。逐 token 记录；身份＝record_id_v1
//! （line_no＋semantic[path/name/token_index/transition/value]，token_index 保证
//! 同行同 token 多次出现身份唯一）；source_event_seq/token_index 保留原始顺序；
//! time_us＝time_ms×1000（未锚定 None 不猜 0）；
//! scope since_charged／kind Sample／quality measured（checkin 投影先例）；
//! 缺失池＝RecordValue::Missing＋warning（P61 notice 码转写）。

use std::collections::{BTreeMap, HashSet};

use bh_domain::entity::{EntityRef, UserId};
use bh_domain::ids::{Id32, RecordKind, SourceId};
use bh_domain::order::CanonicalOrderKey;
use bh_domain::quality::Quality;
use bh_domain::scope::AggregationScope;
use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};
use bh_provenance::derive::{record_id_v1, RecordIdInputs};
use bh_record::{RecordValue, StandardRecord};

use crate::model::{Event, HistoryEventsLine, Token};
use crate::tokens::TokenCat;
use crate::{ErrorKind, HistoryEventsError, POOL_OVERFLOW_INDEX};

/// 投影产物（记录已按规范全序排序）。
pub struct HistoryProjection {
    pub records: Vec<StandardRecord>,
    /// metric → 记录数（确定序）。
    pub per_metric: BTreeMap<String, u64>,
    /// 携 warning 记录数。
    pub records_with_warnings: u64,
    /// 身份去重计数（token_index 设计下应为 0）。
    pub duplicates: u64,
}

/// 投影入口：lines＝build_history_events 产物（header 首/summary 末）。
pub fn project_history_events(
    lines: &[HistoryEventsLine],
    entry_name: &str,
) -> Result<HistoryProjection, HistoryEventsError> {
    let header = match lines.first() {
        Some(HistoryEventsLine::Header(h)) => h,
        _ => {
            return Err(HistoryEventsError {
                kind: ErrorKind::InputCorrupt,
                detail: "history-events lines must start with header".to_string(),
            });
        }
    };
    let source_id: SourceId =
        Id32::from_hex(&header.source_id).ok_or_else(|| HistoryEventsError {
            kind: ErrorKind::InputCorrupt,
            detail: format!("invalid source_id hex: {}", header.source_id),
        })?;
    let scope = AggregationScope::since_charged();
    let scope_key = scope.scope_key();
    let mut records: Vec<StandardRecord> = Vec::new();
    let mut seen: HashSet<[u8; 32]> = HashSet::new();
    let mut per_metric: BTreeMap<String, u64> = BTreeMap::new();
    let mut records_with_warnings = 0u64;
    let mut duplicates = 0u64;

    for line in lines {
        let ev = match line {
            HistoryEventsLine::Event(e) => e,
            _ => continue,
        };
        if ev.tokens.is_empty() {
            continue;
        }
        let time = ev.time_ms.map(|ms| {
            TimePoint::new(
                Clock::WallClock,
                ms.wrapping_mul(1000),
                SegmentId(0),
                TimeQuality::Exact,
            )
        });
        for (idx, tok) in ev.tokens.iter().enumerate() {
            let built = project_token(ev, idx, tok, &source_id, entry_name, &scope_key, time);
            for rec in built {
                if seen.insert(rec.id.0) {
                    *per_metric
                        .entry(rec.order_key.metric_name.clone())
                        .or_default() += 1;
                    if !rec.warnings.is_empty() {
                        records_with_warnings += 1;
                    }
                    records.push(rec);
                } else {
                    duplicates += 1;
                }
            }
        }
    }
    records.sort_by(|a, b| a.order_key.cmp(&b.order_key));
    Ok(HistoryProjection {
        records,
        per_metric,
        records_with_warnings,
        duplicates,
    })
}

/// uid → entity key（冻结归一：app_id 剥离 user 位＋shared GID 映射；user=uid/100000）。
/// uid=0/负值/越界 → 系统级空键（忠实，不猜）。
fn uid_entity(uid: i64) -> String {
    if uid <= 0 || uid > u32::MAX as i64 {
        return String::new();
    }
    let u = uid as i32;
    EntityRef::Uid {
        uid: bh_history::app_id(u) as u32,
        user: UserId((uid / 100_000) as u32),
    }
    .sort_key()
    .0
}

/// 内联 uid_raw → entity：十进制走 uid_entity；formatUid 形（u<N>[ias]<M>）→
/// user=N＋app_id_from_string；其余→空键（调用方加 warning）。
fn inline_entity(uid_raw: &str) -> Option<String> {
    if let Ok(uid) = uid_raw.parse::<i64>() {
        return Some(uid_entity(uid));
    }
    let rest = uid_raw.strip_prefix('u')?;
    let digits_end = rest.find(|c: char| !c.is_ascii_digit())?;
    let user: u32 = rest[..digits_end].parse().ok()?;
    let app = bh_history::app_id_from_string(uid_raw).ok()?;
    if app < 0 {
        return Some(String::new());
    }
    Some(
        EntityRef::Uid {
            uid: app as u32,
            user: UserId(user),
        }
        .sort_key()
        .0,
    )
}

/// 单 token → 1+ 记录（Dcpu 聚合＋per-app）。
fn project_token(
    ev: &Event,
    idx: usize,
    tok: &Token,
    source_id: &SourceId,
    entry_name: &str,
    scope_key: &str,
    time: Option<TimePoint>,
) -> Vec<StandardRecord> {
    let mut out = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let tr = tok.tr.as_str();
    let raw_val = tok.val.clone().unwrap_or_default();

    // 池归属判定（pool_event/wake_reason/w 带池/内联）。
    let pool_uid: Option<i64> = tok.pool.as_ref().map(|p| p.uid);
    let is_pool_token = matches!(tok.cat, TokenCat::PoolEvent | TokenCat::WakeReason)
        || (tok.key == "w" && (tok.pool_idx.is_some() || tok.pool_inline.is_some()));

    let (metric, entity) = if is_pool_token {
        if let Some(uid) = pool_uid {
            if uid == 0 {
                ("system.history.event", String::new())
            } else {
                ("app.history.event", uid_entity(uid))
            }
        } else if let Some(inline) = &tok.pool_inline {
            match inline_entity(&inline.uid_raw) {
                Some(e) if !e.is_empty() => ("app.history.event", e),
                Some(_) => ("system.history.event", String::new()),
                None => {
                    warnings.push("POOL_UID_UNPARSED".to_string());
                    ("system.history.event", String::new())
                }
            }
        } else {
            // 未解析池：哨兵/越界/缺值→system 面＋Missing＋warning。
            if tok.pool_idx == Some(POOL_OVERFLOW_INDEX) {
                warnings.push("POOL_OVERFLOW_SENTINEL".to_string());
            } else if tok.pool_idx.is_some() {
                warnings.push("UNRESOLVED_POOL".to_string());
            } else {
                warnings.push("POOL_MISSING".to_string());
            }
            ("system.history.event", String::new())
        }
    } else {
        match tok.cat {
            TokenCat::StepPower | TokenCat::StepCpu => ("system.history.step", String::new()),
            _ => ("system.history.event", String::new()),
        }
    };

    let mut values: BTreeMap<String, RecordValue> = BTreeMap::new();
    values.insert("source_event_seq".into(), RecordValue::Int(ev.seq as i64));
    values.insert("token_index".into(), RecordValue::Int(idx as i64));
    values.insert("name".into(), RecordValue::Str(tok.name.clone()));
    values.insert("token".into(), RecordValue::Str(tok.key.clone()));
    if !tr.is_empty() {
        values.insert("transition".into(), RecordValue::Str(tr.to_string()));
    }

    match tok.cat {
        TokenCat::StepPower => {
            if let Some(sp) = &tok.step_power {
                for (k, v) in [
                    ("user_time", sp.user_time),
                    ("system_time", sp.system_time),
                    ("io_wait_time", sp.io_wait_time),
                    ("irq_time", sp.irq_time),
                    ("soft_irq_time", sp.soft_irq_time),
                    ("idle_time", sp.idle_time),
                ] {
                    values.insert(k.into(), RecordValue::Int(v));
                }
                if let Some(sub) = &sp.subsystem {
                    values.insert("subsystem".into(), RecordValue::Str(sub.clone()));
                }
            } else {
                values.insert("raw".into(), RecordValue::Str(tok.raw.clone()));
                warnings.push("STEP_PARSE".to_string());
            }
        }
        TokenCat::StepCpu => {
            if let Some(sc) = &tok.step_cpu {
                values.insert("user_time".into(), RecordValue::Int(sc.user_time));
                values.insert("system_time".into(), RecordValue::Int(sc.system_time));
                // per-app 项→app.history.step（uid entity；聚合记录仍 system）。
                for (ai, app) in sc.apps.iter().enumerate() {
                    let mut av: BTreeMap<String, RecordValue> = BTreeMap::new();
                    av.insert("name".into(), RecordValue::Str(tok.name.clone()));
                    av.insert("token".into(), RecordValue::Str(tok.key.clone()));
                    av.insert("user_time".into(), RecordValue::Int(app.user_time));
                    av.insert("system_time".into(), RecordValue::Int(app.system_time));
                    av.insert("uid".into(), RecordValue::Int(app.uid));
                    let ae = uid_entity(app.uid);
                    let mut aw = Vec::new();
                    if app.uid < 0 {
                        aw.push("UID_NEGATIVE".to_string());
                    }
                    let arec = build(
                        source_id,
                        entry_name,
                        ev.line_no,
                        "app.history.step",
                        &ae,
                        av,
                        &[
                            ("path", "app.history.step"),
                            ("name", tok.name.as_str()),
                            ("token_index", &format!("{idx}.{ai}")),
                            ("uid", &app.uid.to_string()),
                        ],
                        scope_key,
                        time,
                        aw,
                    );
                    out.push(arec);
                }
            } else {
                values.insert("raw".into(), RecordValue::Str(tok.raw.clone()));
                warnings.push("STEP_PARSE".to_string());
            }
        }
        _ => {
            if let Some(v) = &tok.val {
                values.insert("value".into(), RecordValue::Str(v.clone()));
            }
            if let Some(n) = tok.num {
                values.insert("num".into(), RecordValue::Int(n));
            }
            if let Some(pi) = tok.pool_idx {
                values.insert("pool_index".into(), RecordValue::Int(pi));
            }
            if let Some(p) = &tok.pool {
                values.insert("pool_string".into(), RecordValue::Str(p.string.clone()));
                values.insert("pool_uid".into(), RecordValue::Int(p.uid));
            } else if is_pool_token && tok.pool_inline.is_none() {
                values.insert("pool_string".into(), RecordValue::Missing);
            }
            if let Some(inline) = &tok.pool_inline {
                values.insert(
                    "pool_string".into(),
                    RecordValue::Str(inline.string.clone()),
                );
                values.insert(
                    "pool_uid_raw".into(),
                    RecordValue::Str(inline.uid_raw.clone()),
                );
            }
        }
    }

    let semantic = [
        ("path", metric),
        ("name", tok.name.as_str()),
        ("token_index", &idx.to_string()),
        ("transition", tr),
        ("value", raw_val.as_str()),
    ];
    out.push(build(
        source_id, entry_name, ev.line_no, metric, &entity, values, &semantic, scope_key, time,
        warnings,
    ));
    out
}

#[allow(clippy::too_many_arguments)]
fn build(
    source_id: &SourceId,
    entry_name: &str,
    line_no: u64,
    metric: &str,
    entity: &str,
    values: BTreeMap<String, RecordValue>,
    semantic: &[(&str, &str)],
    scope_key: &str,
    time: Option<TimePoint>,
    warnings: Vec<String>,
) -> StandardRecord {
    let record_id = record_id_v1(&RecordIdInputs {
        source_id,
        entry_name: Some(entry_name),
        byte_offset: None,
        line_no: Some(line_no),
        record_kind: RecordKind::Sample,
        entity_key: entity,
        metric_name: metric,
        scope_key,
        semantic,
    });
    StandardRecord {
        id: record_id,
        order_key: CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: time.map(|t| t.value_us),
            entity_key: bh_domain::entity::EntityKey(entity.to_string()),
            record_kind: RecordKind::Sample,
            metric_name: metric.to_string(),
            scope_key: scope_key.to_string(),
            source_id: *source_id,
            record_id,
        },
        scope: AggregationScope::since_charged(),
        time,
        values,
        quality: Quality::measured(),
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_history_events, to_ndjson};

    const VERS: &str = "9,0,i,vers,35,200,X,Y\n";
    const SID_HEX: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    fn project(text: &str) -> HistoryProjection {
        let lines = build_history_events(text, SID_HEX).expect("build");
        project_history_events(&lines, "test.txt").expect("project")
    }

    fn metric_recs<'a>(p: &'a HistoryProjection, m: &str) -> Vec<&'a StandardRecord> {
        p.records
            .iter()
            .filter(|r| r.order_key.metric_name == m)
            .collect()
    }

    #[test]
    fn state_flag_and_detail_mapping() {
        let p = project(&format!(
            "{VERS}9,h,0:RESET:TIME:1000\n9,h,5,+Sd,Bl=90,Mrc=1.5,Bv=4200\n"
        ));
        let evs = metric_recs(&p, "system.history.event");
        assert_eq!(evs.len(), 4);
        let sd = evs
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("Sd".into()))
            .unwrap();
        assert_eq!(sd.values["name"], RecordValue::Str("screen_doze".into()));
        assert_eq!(sd.values["transition"], RecordValue::Str("+".into()));
        assert_eq!(sd.order_key.optional_time, Some(1005 * 1000));
        assert_eq!(sd.time.unwrap().value_us, 1005 * 1000);
        assert_eq!(sd.order_key.entity_key.0, "");
        assert_eq!(sd.order_key.record_kind, RecordKind::Sample);
        let bl = evs
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("Bl".into()))
            .unwrap();
        assert_eq!(bl.values["num"], RecordValue::Int(90));
        let mrc = evs
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("Mrc".into()))
            .unwrap();
        assert_eq!(mrc.values["value"], RecordValue::Str("1.5".into()));
        assert!(!mrc.values.contains_key("num"));
    }

    #[test]
    fn pool_event_uid_entity_and_zero_routing() {
        let p = project(&format!(
            "{VERS}9,hsp,0,1010025,\"com.example.app\"\n9,hsp,1,0,\"android\"\n\
             9,h,0:RESET:TIME:1000\n9,h,0,Ewa=0,Ejb=1\n"
        ));
        let app = metric_recs(&p, "app.history.event");
        assert_eq!(app.len(), 1);
        // 1010025 → app_id 10025 / user 10（冻结归一）。
        assert_eq!(app[0].order_key.entity_key.0, "uid|10025|10");
        assert_eq!(
            app[0].values["pool_string"],
            RecordValue::Str("com.example.app".into())
        );
        let sys = metric_recs(&p, "system.history.event");
        assert_eq!(sys.len(), 1); // uid=0 池事件路由 system
        assert_eq!(sys[0].values["token"], RecordValue::Str("Ejb".into()));
    }

    #[test]
    fn shared_gid_normalization() {
        let p = project(&format!(
            "{VERS}9,hsp,0,50025,\"shared\"\n9,h,0:RESET:TIME:1000\n9,h,0,Ewa=0\n"
        ));
        let app = metric_recs(&p, "app.history.event");
        assert_eq!(app[0].order_key.entity_key.0, "uid|10025|0");
    }

    #[test]
    fn unresolved_pool_missing_and_warning() {
        let p = project(&format!(
            "{VERS}9,h,0:RESET:TIME:1000\n9,h,0,wr=32766,Ewa=7\n"
        ));
        let evs = metric_recs(&p, "system.history.event");
        assert_eq!(evs.len(), 2);
        let wr = evs
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("wr".into()))
            .unwrap();
        assert_eq!(wr.values["pool_string"], RecordValue::Missing);
        assert_eq!(wr.values["pool_index"], RecordValue::Int(32766));
        assert_eq!(wr.warnings, vec!["POOL_OVERFLOW_SENTINEL"]);
        let ewa = evs
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("Ewa".into()))
            .unwrap();
        assert_eq!(ewa.warnings, vec!["UNRESOLVED_POOL"]);
        assert_eq!(p.records_with_warnings, 2);
    }

    #[test]
    fn inline_tag_entity_and_values() {
        let p = project(&format!(
            "{VERS}9,h,0:RESET:TIME:1000\n9,h,0,Ejb=1000:\"job x\",+w=u0a123:\"wl\"\n"
        ));
        let app = metric_recs(&p, "app.history.event");
        assert_eq!(app.len(), 2);
        let jb = app
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("Ejb".into()))
            .unwrap();
        assert_eq!(jb.order_key.entity_key.0, "uid|1000|0");
        assert_eq!(jb.values["pool_uid_raw"], RecordValue::Str("1000".into()));
        let w = app
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("w".into()))
            .unwrap();
        assert_eq!(w.order_key.entity_key.0, "uid|10123|0");
        assert_eq!(w.values["pool_string"], RecordValue::Str("wl".into()));
    }

    #[test]
    fn step_records_dpst_dcpu() {
        let p = project(&format!(
            "{VERS}9,h,0:RESET:TIME:1000\n\
             9,h,0,Dpst=1,2,-3,4,5,6,Empty\n\
             9,h,0,Dcpu=100:200/10173:10:20\n"
        ));
        let steps = metric_recs(&p, "system.history.step");
        assert_eq!(steps.len(), 2);
        let dpst = steps
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("Dpst".into()))
            .unwrap();
        assert_eq!(dpst.values["io_wait_time"], RecordValue::Int(-3));
        assert_eq!(dpst.values["subsystem"], RecordValue::Str("Empty".into()));
        let dcpu = steps
            .iter()
            .find(|r| r.values["token"] == RecordValue::Str("Dcpu".into()))
            .unwrap();
        assert_eq!(dcpu.values["user_time"], RecordValue::Int(100));
        let app = metric_recs(&p, "app.history.step");
        assert_eq!(app.len(), 1);
        assert_eq!(app[0].order_key.entity_key.0, "uid|10173|0");
        assert_eq!(app[0].values["system_time"], RecordValue::Int(20));
    }

    #[test]
    fn identity_unique_per_occurrence_and_deterministic() {
        let text = format!("{VERS}9,h,0:RESET:TIME:1000\n9,h,0,+r,+r\n9,h,1,+r\n");
        let p1 = project(&text);
        let p2 = project(&text);
        assert_eq!(p1.duplicates, 0);
        assert_eq!(p1.records.len(), 3);
        let ids: Vec<_> = p1.records.iter().map(|r| r.id).collect();
        let mut uniq = ids.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), 3);
        assert_eq!(
            p1.records.iter().map(|r| r.id).collect::<Vec<_>>(),
            p2.records.iter().map(|r| r.id).collect::<Vec<_>>()
        );
        // 规范全序。
        let mut sorted = p1.records.clone();
        sorted.sort_by(|a, b| a.order_key.cmp(&b.order_key));
        assert_eq!(p1.records, sorted);
    }

    #[test]
    fn unanchored_time_none() {
        let p = project(&format!("{VERS}9,h,5,+r\n"));
        assert_eq!(p.records.len(), 1);
        assert!(p.records[0].time.is_none());
        assert_eq!(p.records[0].order_key.optional_time, None);
    }

    #[test]
    fn anchor_lines_no_records_empty_face() {
        let p = project(&format!(
            "{VERS}9,h,0:RESET:TIME:1000\n9,h,5:START\n9,h,7:*OVERFLOW*\n9,h,3:SHUTDOWN\n"
        ));
        assert!(p.records.is_empty());
        let p2 = project(VERS);
        assert!(p2.records.is_empty());
    }

    #[test]
    fn malformed_step_raw_warning() {
        let p = project(&format!("{VERS}9,h,0,Dpst=1,x\n9,h,0,Dcpu=bad\n"));
        let steps = metric_recs(&p, "system.history.step");
        assert_eq!(steps.len(), 2);
        for r in steps {
            assert_eq!(r.warnings, vec!["STEP_PARSE"]);
            assert!(matches!(r.values["raw"], RecordValue::Str(_)));
        }
    }

    #[test]
    fn ndjson_roundtrip_projection() {
        // 投影消费 build 产物（与 CLI 同链）；序列化面不影响投影。
        let text = format!("{VERS}9,hsp,0,1000,\"a\"\n9,h,0:RESET:TIME:1000\n9,h,0,Ewa=0\n");
        let lines = build_history_events(&text, SID_HEX).unwrap();
        let _ = to_ndjson(&lines).unwrap();
        let p = project_history_events(&lines, "t.txt").unwrap();
        assert_eq!(p.records.len(), 1);
    }
}
