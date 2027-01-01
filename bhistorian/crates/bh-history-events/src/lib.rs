//! bh-history-events（P61/B2：history-events/v1 独立加性面）。
//!
//! 独立 history-events/v1 只读投影面：只读复用 `bh-history` 词法 pub API
//! （classify_line/parse_history_line/parse_string_pool_line/parse_version_line/
//! parse_data_token），不修改既有投影输出。
//!
//! 面口径（PLAN-P61）：
//! - NDJSON 四行型 header/pool_entry/event/summary；成功 stderr 空（CLI 层）。
//! - 版本门 35..=36（D2 保守＋P26 上界；V2 官方 tag 实证 12/13 CHECKIN_VERSION=35）。
//! - 池顺序消解（冻结 idx_map 口径：后定义覆盖；RESET 池保留）。
//! - Dpst 6 int 逗号续值结构消费＋subsystem 尾串；续值整 part i64（含负号，wire
//!   保真；冻结状态机 key-parse 符号码属冻结 lane，registry 登记分歧）。
//! - 未登记 token→UNKNOWN_TOKEN notice＋skip（不猜语义）。
//! - `9,h,`/`9,hsp,` 前缀但冻结词法不匹配（负 delta 等）→SKIPPED_HISTORY_LINE
//!   notice＋skip（P61 V4 根因：Mi10 行 26194 `9,h,-2,di=off,+Chtp`）。
//! - time_ms＝首 RESET:TIME/TIME 锚定＋delta 累加（start/overflow 不加；data/shutdown
//!   wrapping_add——冻结 analyze_data 口径）；简锚点语义，非 fix_timeline 重放。

pub mod model;
pub mod projection;
pub mod tokens;

use std::collections::{BTreeMap, HashMap};

use bh_history::{
    classify_line, parse_data_token, parse_history_line, parse_string_pool_line,
    parse_version_line, HistoryEvent, LineClass,
};

pub use model::{
    Counts, Event, EventKind, Header, HistoryEventsLine, Notice, NoticeSample, NoticeSummary,
    PoolEntry, PoolInline, PoolRef, StepCpu, StepCpuApp, StepPower, Summary, Token, VersionGate,
};
pub use projection::{project_history_events, HistoryProjection};
pub use tokens::{is_known_token, is_known_token_only_error, lookup, TokenCat};

/// 面契约标识。
pub const CONTRACT: &str = "history-events/v1";
/// 版本门下界（D2 保守政策；Android 12+ 基线，P59/P61 V2）。
pub const VERSION_GATE_MIN: i64 = 35;
/// 版本门上界（P26 登记上界；v37+ 未登记拒）。
pub const VERSION_GATE_MAX: i64 = 36;
/// summary notice samples 上界（extract-records 有界先例）。
pub const NOTICE_SAMPLE_LIMIT: usize = 20;
/// 池溢出哨兵索引（AOSP HISTORY_TAG_INDEX_LIMIT=0x7ffe；android-13.0.0_r1
/// BatteryStatsImpl.java:721/:4000-4002 溢出路径返回该值作 wire 索引且无 hsp 条目；
/// lineage-21.0 BatteryStatsHistory.java:185/:2219-2221 同值。Mi10 实证 677 引用全＝32766）。
pub const POOL_OVERFLOW_INDEX: i64 = 0x7ffe;

/// 错误类别（CLI 映射既有注册出口码：零新码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// 版本门外（缺失/<35/>36）→UNSUPPORTED_VERSION exit 3。
    UnsupportedVersion,
    /// 输入损坏（vers 词素溢出等）→INPUT_CORRUPT exit 2。
    InputCorrupt,
}

/// 面错误。
#[derive(Debug, Clone)]
pub struct HistoryEventsError {
    pub kind: ErrorKind,
    pub detail: String,
}

/// notice 注册码（非错误出口；行内＋summary 汇总）。
pub mod notice_codes {
    pub const UNKNOWN_TOKEN: &str = "UNKNOWN_TOKEN";
    pub const UNRESOLVED_POOL: &str = "UNRESOLVED_POOL";
    pub const POOL_OVERFLOW_SENTINEL: &str = "POOL_OVERFLOW_SENTINEL";
    pub const POOL_DUPLICATE: &str = "POOL_DUPLICATE";
    pub const POOL_PARSE: &str = "POOL_PARSE";
    pub const SKIPPED_HISTORY_LINE: &str = "SKIPPED_HISTORY_LINE";
    pub const INT_PARSE: &str = "INT_PARSE";
    pub const FLAG_VALUE: &str = "FLAG_VALUE";
    pub const FLAG_TRANSITION: &str = "FLAG_TRANSITION";
    pub const VALUE_MISSING: &str = "VALUE_MISSING";
    pub const VALUE_UNEXPECTED: &str = "VALUE_UNEXPECTED";
    pub const MISSING_POOL_IDX: &str = "MISSING_POOL_IDX";
    pub const DPST_PARSE: &str = "DPST_PARSE";
    pub const DPST_TRUNCATED: &str = "DPST_TRUNCATED";
    pub const DCPU_PARSE: &str = "DCPU_PARSE";
    pub const TOKEN_PARSE: &str = "TOKEN_PARSE";
    pub const TIME_PARSE: &str = "TIME_PARSE";
}
use notice_codes as nc;

#[derive(Default)]
struct NoticeAgg {
    counts: BTreeMap<String, u64>,
    samples: Vec<NoticeSample>,
    total: u64,
}

impl NoticeAgg {
    fn add(&mut self, line_no: u64, code: &str, detail: String, ev: &mut Vec<Notice>) {
        ev.push(Notice {
            code: code.to_string(),
            detail: detail.clone(),
        });
        *self.counts.entry(code.to_string()).or_default() += 1;
        self.total += 1;
        if self.samples.len() < NOTICE_SAMPLE_LIMIT {
            self.samples.push(NoticeSample {
                line_no,
                code: code.to_string(),
                detail,
            });
        }
    }
}

/// 构建 history-events/v1 全部 NDJSON 行（header 首＋summary 末；确定序）。
///
/// `source_id` 由调用方按 extract-records 同口径计算（主报告内容域分离哈希）。
pub fn build_history_events(
    text: &str,
    source_id: &str,
) -> Result<Vec<HistoryEventsLine>, HistoryEventsError> {
    // 版本门：首条 vers 行（checkin 全局 `9,0,i,vers,…`；首匹配口径登记）。
    let mut version: Option<i64> = None;
    for line in text.lines() {
        if let Some(v) = parse_version_line(line) {
            version = Some(v.version.parse::<i64>().map_err(|_| HistoryEventsError {
                kind: ErrorKind::InputCorrupt,
                detail: format!("vers lexeme overflow: {}", v.version),
            })?);
            break;
        }
    }
    let report_version = match version {
        Some(v) if (VERSION_GATE_MIN..=VERSION_GATE_MAX).contains(&v) => v,
        other => {
            return Err(HistoryEventsError {
                kind: ErrorKind::UnsupportedVersion,
                detail: format!(
                    "report version {other:?} outside registered {VERSION_GATE_MIN}..{VERSION_GATE_MAX} (history-events/v1, Android 12+ baseline)"
                ),
            });
        }
    };

    let mut lines: Vec<HistoryEventsLine> = vec![HistoryEventsLine::Header(Header {
        contract: CONTRACT.to_string(),
        source_id: source_id.to_string(),
        report_version,
        version_gate: VersionGate {
            min: VERSION_GATE_MIN,
            max: VERSION_GATE_MAX,
            passed: true,
        },
    })];

    let mut pool: HashMap<String, PoolRef> = HashMap::new();
    let mut agg = NoticeAgg::default();
    let mut counts = Counts {
        h_lines: 0,
        hsp_lines: 0,
        events: 0,
        pool_entries: 0,
        tokens_emitted: 0,
        skipped_history_lines: 0,
    };
    let mut cur: Option<i64> = None;
    let mut anchor: Option<i64> = None;
    let mut seq: u64 = 0;

    for (idx, line) in text.lines().enumerate() {
        let line_no = (idx + 1) as u64;
        match classify_line(line) {
            LineClass::StringPool => {
                let p = parse_string_pool_line(line).expect("classify guarantees pool parse");
                let (Ok(index), Ok(uid)) = (p.index.parse::<i64>(), p.uid.parse::<i64>()) else {
                    let mut ev = Vec::new();
                    agg.add(line_no, nc::POOL_PARSE, line.to_string(), &mut ev);
                    counts.skipped_history_lines += 1;
                    continue;
                };
                let string = unquote_pool_string(p.service);
                let replaced = pool
                    .insert(
                        p.index.to_string(),
                        PoolRef {
                            uid,
                            string: string.clone(),
                        },
                    )
                    .is_some();
                if replaced {
                    let mut ev = Vec::new();
                    agg.add(
                        line_no,
                        nc::POOL_DUPLICATE,
                        format!("index {} redefined", p.index),
                        &mut ev,
                    );
                }
                counts.hsp_lines += 1;
                counts.pool_entries += 1;
                lines.push(HistoryEventsLine::PoolEntry(PoolEntry {
                    line_no,
                    index,
                    uid,
                    string,
                    replaced,
                }));
            }
            LineClass::History => {
                let parsed = parse_history_line(line).expect("classify guarantees history parse");
                let Ok(delta) = parsed.delta_msec.parse::<i64>() else {
                    let mut ev = Vec::new();
                    agg.add(line_no, nc::SKIPPED_HISTORY_LINE, line.to_string(), &mut ev);
                    counts.skipped_history_lines += 1;
                    continue;
                };
                counts.h_lines += 1;
                let mut notices: Vec<Notice> = Vec::new();
                let mut tokens: Vec<Token> = Vec::new();
                let kind = match parsed.event {
                    HistoryEvent::ResetTime { time_stamp } => {
                        match time_stamp.parse::<i64>() {
                            Ok(ts) => {
                                cur = Some(ts);
                                if anchor.is_none() {
                                    anchor = Some(ts);
                                }
                            }
                            Err(_) => agg.add(
                                line_no,
                                nc::TIME_PARSE,
                                time_stamp.to_string(),
                                &mut notices,
                            ),
                        }
                        EventKind::ResetTime
                    }
                    HistoryEvent::Time { time_stamp } => {
                        match time_stamp.parse::<i64>() {
                            Ok(ts) => {
                                cur = Some(ts);
                                if anchor.is_none() {
                                    anchor = Some(ts);
                                }
                            }
                            Err(_) => agg.add(
                                line_no,
                                nc::TIME_PARSE,
                                time_stamp.to_string(),
                                &mut notices,
                            ),
                        }
                        EventKind::Time
                    }
                    HistoryEvent::Start => EventKind::Start,
                    HistoryEvent::Shutdown => {
                        cur = cur.map(|t| t.wrapping_add(delta));
                        EventKind::Shutdown
                    }
                    HistoryEvent::Overflow => EventKind::Overflow,
                    HistoryEvent::Other => {
                        cur = cur.map(|t| t.wrapping_add(delta));
                        tokenize_data_line(
                            line,
                            line_no,
                            &pool,
                            &mut tokens,
                            &mut notices,
                            &mut agg,
                        );
                        EventKind::Data
                    }
                };
                counts.events += 1;
                counts.tokens_emitted += tokens.len() as u64;
                lines.push(HistoryEventsLine::Event(Event {
                    seq,
                    line_no,
                    kind,
                    delta_ms: delta,
                    time_ms: cur,
                    tokens,
                    notices,
                }));
                seq += 1;
            }
            LineClass::Version | LineClass::Other => {
                // 面只消费 history 段；`9,h,`/`9,hsp,` 前缀但词法不匹配＝显式
                // skip notice（负 delta/畸形；V4 根因口径），其余行静默忽略。
                if line.starts_with("9,h,") || line.starts_with("9,hsp,") {
                    let mut ev = Vec::new();
                    agg.add(line_no, nc::SKIPPED_HISTORY_LINE, line.to_string(), &mut ev);
                    counts.skipped_history_lines += 1;
                }
            }
        }
    }

    lines.push(HistoryEventsLine::Summary(Summary {
        counts,
        notices: NoticeSummary {
            counts: agg.counts,
            omitted: agg.total - agg.samples.len() as u64,
            samples: agg.samples,
        },
        time_anchor_ms: anchor,
        time_end_ms: cur,
    }));
    Ok(lines)
}

/// hsp 字符串引号剥离（AOSP 写出 `"…"`；`""` 逃逸还原；未引号原样——冻结
/// `(.+)` 口径允许）。
fn unquote_pool_string(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].replace("\"\"", "\"")
    } else {
        s.to_string()
    }
}

/// data 行 token 分派（冻结 DataRE 最左匹配逐 part；Dpst 结构消费续值）。
fn tokenize_data_line(
    line: &str,
    line_no: u64,
    pool: &HashMap<String, PoolRef>,
    tokens: &mut Vec<Token>,
    notices: &mut Vec<Notice>,
    agg: &mut NoticeAgg,
) {
    let parts: Vec<&str> = line.split(',').collect();
    let mut i = 3;
    while i < parts.len() {
        let part = parts[i];
        if part.is_empty() {
            i += 1;
            continue;
        }
        let Some((tr, key, value)) = parse_data_token(part) else {
            agg.add(line_no, nc::TOKEN_PARSE, part.to_string(), notices);
            i += 1;
            continue;
        };
        let Some(spec) = tokens::lookup(key) else {
            agg.add(line_no, nc::UNKNOWN_TOKEN, format!("{tr}{key}"), notices);
            i += 1;
            continue;
        };
        let mut tok = Token {
            raw: part.to_string(),
            tr: tr.to_string(),
            key: key.to_string(),
            name: spec.name.to_string(),
            cat: spec.cat,
            val: None,
            num: None,
            pool_idx: None,
            pool: None,
            pool_inline: None,
            step_cpu: None,
            step_power: None,
        };
        match spec.cat {
            TokenCat::StepPower => {
                tok.step_power = parse_dpst(value, &parts, &mut i, line_no, notices, agg);
                if tok.step_power.is_none() {
                    tok.val = Some(value.to_string());
                }
            }
            TokenCat::StepCpu => {
                tok.step_cpu = parse_dcpu(value);
                if tok.step_cpu.is_none() {
                    tok.val = Some(value.to_string());
                    agg.add(line_no, nc::DCPU_PARSE, value.to_string(), notices);
                }
            }
            TokenCat::IntDetail => {
                if value.is_empty() {
                    agg.add(line_no, nc::VALUE_MISSING, key.to_string(), notices);
                } else {
                    tok.val = Some(value.to_string());
                    tok.num = value.parse::<i64>().ok();
                    if tok.num.is_none() {
                        agg.add(line_no, nc::INT_PARSE, value.to_string(), notices);
                    }
                }
            }
            TokenCat::DecimalDetail => {
                // Mrc/Wrc：DecimalFormat("#.##") wire 词素保真（不做 float 往返）。
                if value.is_empty() {
                    agg.add(line_no, nc::VALUE_MISSING, key.to_string(), notices);
                } else {
                    tok.val = Some(value.to_string());
                }
            }
            TokenCat::PoolEvent | TokenCat::WakeReason => {
                // 池值取 key= 后整段（A14+ 内联标签含空格，DataRE \S+ 会截断；
                // 整数索引与整段同值，口径无损）。
                let full = part.split_once('=').map(|(_, v)| v).unwrap_or("");
                attach_pool(full, pool, &mut tok, line_no, notices, agg);
            }
            TokenCat::StateFlag | TokenCat::State2Flag => {
                if tr.is_empty() {
                    agg.add(line_no, nc::FLAG_TRANSITION, part.to_string(), notices);
                }
                if !value.is_empty() {
                    if key == "w" {
                        // wakelock tag＝poolIdx（printBitDescriptions 主源口径）。
                        let full = part.split_once('=').map(|(_, v)| v).unwrap_or("");
                        attach_pool(full, pool, &mut tok, line_no, notices, agg);
                    } else {
                        tok.val = Some(value.to_string());
                        agg.add(line_no, nc::FLAG_VALUE, part.to_string(), notices);
                    }
                }
            }
            TokenCat::StateValue | TokenCat::State2Value | TokenCat::BatteryEnum => {
                if value.is_empty() {
                    agg.add(line_no, nc::VALUE_MISSING, key.to_string(), notices);
                } else {
                    tok.val = Some(value.to_string());
                }
            }
            TokenCat::SubsystemEmpty | TokenCat::NullEvent | TokenCat::LegacyEvent => {
                if !value.is_empty() {
                    tok.val = Some(value.to_string());
                    agg.add(line_no, nc::VALUE_UNEXPECTED, part.to_string(), notices);
                }
            }
            TokenCat::PowerStateFragment => {
                // 冻结口径：state_1 值取整 part（DataRE 不跨空格）。
                tok.val = Some(part.to_string());
            }
        }
        tokens.push(tok);
        i += 1;
    }
}

/// 池索引附加＋消解（pool_event/wake_reason/w 带值共用）。
/// 三态：①整数索引→池查表（32766 哨兵→POOL_OVERFLOW_SENTINEL；其余未解析→
/// UNRESOLVED_POOL）；②A14+ 溢出内联 `<uid_raw>:"<string>"`（"" 逃逸）→
/// pool_inline 完整消解（uid_raw 保留 wire 词素，不反推 formatUid 整数）；
/// ③其余→INT_PARSE notice。
fn attach_pool(
    value: &str,
    pool: &HashMap<String, PoolRef>,
    tok: &mut Token,
    line_no: u64,
    notices: &mut Vec<Notice>,
    agg: &mut NoticeAgg,
) {
    if value.is_empty() {
        agg.add(line_no, nc::MISSING_POOL_IDX, tok.key.clone(), notices);
        return;
    }
    if let Ok(idx) = value.parse::<i64>() {
        tok.pool_idx = Some(idx);
        match pool.get(value) {
            Some(r) => tok.pool = Some(r.clone()),
            None => {
                let code = if idx == POOL_OVERFLOW_INDEX {
                    nc::POOL_OVERFLOW_SENTINEL
                } else {
                    nc::UNRESOLVED_POOL
                };
                agg.add(line_no, code, value.to_string(), notices);
            }
        }
        return;
    }
    if let Some(inline) = parse_pool_inline(value) {
        tok.pool_inline = Some(inline);
        return;
    }
    agg.add(line_no, nc::INT_PARSE, value.to_string(), notices);
}

/// A14+ 池溢出内联标签解析：`<uid_raw>:"<string>"`（首冒号分隔；串内 `""` 逃逸；
/// BatteryStats-lineage21 :6856-6864/:7122-7126 主源）。
fn parse_pool_inline(value: &str) -> Option<PoolInline> {
    let (uid_raw, rest) = value.split_once(':')?;
    if uid_raw.is_empty() || rest.len() < 2 || !rest.starts_with('"') || !rest.ends_with('"') {
        return None;
    }
    Some(PoolInline {
        uid_raw: uid_raw.to_string(),
        string: rest[1..rest.len() - 1].replace("\"\"", "\""),
    })
}

/// Dpst 结构消费：value=首 int；后续最多 5 个逗号续值（整 part i64 含负号，
/// wire 保真）；剩余 parts 逗号重建＝subsystem 尾串 raw（AOSP 写出 Dpst 居行尾，
/// master:7297-7314）。失败/不足→notice＋unparsed_tail（显式安全分歧）。
/// `i` 推进到最后消费的 part（外层循环再 +1）。
fn parse_dpst(
    value: &str,
    parts: &[&str],
    i: &mut usize,
    line_no: u64,
    notices: &mut Vec<Notice>,
    agg: &mut NoticeAgg,
) -> Option<StepPower> {
    let mut nums: Vec<i64> = Vec::new();
    let mut parse_ok = true;
    match value.parse::<i64>() {
        Ok(v) => nums.push(v),
        Err(_) => parse_ok = false,
    }
    let mut j = *i + 1;
    if parse_ok {
        while nums.len() < 6 && j < parts.len() {
            match parts[j].parse::<i64>() {
                Ok(v) => {
                    nums.push(v);
                    j += 1;
                }
                Err(_) => {
                    parse_ok = false;
                    break;
                }
            }
        }
    }
    if !parse_ok || nums.len() < 6 {
        let code = if parse_ok {
            nc::DPST_TRUNCATED
        } else {
            nc::DPST_PARSE
        };
        agg.add(line_no, code, parts[*i..].join(","), notices);
        // 失败路径仍结构消费剩余（避免续值被当独立 token 发射）。
        *i = parts.len() - 1;
        return None;
    }
    let tail: Option<String> = if j < parts.len() {
        let t = parts[j..].join(",");
        if t.is_empty() {
            None
        } else {
            Some(t)
        }
    } else {
        None
    };
    *i = if tail.is_some() {
        parts.len() - 1
    } else {
        j - 1
    };
    Some(StepPower {
        user_time: nums[0],
        system_time: nums[1],
        io_wait_time: nums[2],
        irq_time: nums[3],
        soft_irq_time: nums[4],
        idle_time: nums[5],
        subsystem: tail,
        unparsed_tail: None,
    })
}

/// Dcpu 结构解析：`user:system[/uid:u:s]*`（最多 3 app 项，冻结 update_dcpu 口径）。
fn parse_dcpu(value: &str) -> Option<StepCpu> {
    let segs: Vec<&str> = value.split('/').collect();
    if segs.len() > 4 {
        return None;
    }
    let first: Vec<&str> = segs[0].split(':').collect();
    if first.len() != 2 {
        return None;
    }
    let user_time = first[0].parse::<i64>().ok()?;
    let system_time = first[1].parse::<i64>().ok()?;
    let mut apps = Vec::new();
    for seg in &segs[1..] {
        let f: Vec<&str> = seg.split(':').collect();
        if f.len() != 3 {
            return None;
        }
        apps.push(StepCpuApp {
            uid: f[0].parse::<i64>().ok()?,
            user_time: f[1].parse::<i64>().ok()?,
            system_time: f[2].parse::<i64>().ok()?,
        });
    }
    Some(StepCpu {
        user_time,
        system_time,
        apps,
    })
}

/// 序列化为 NDJSON（每行 UTF-8＋LF；确定）。
pub fn to_ndjson(lines: &[HistoryEventsLine]) -> Result<String, HistoryEventsError> {
    let mut out = String::new();
    for line in lines {
        let json = serde_json::to_string(line).map_err(|e| HistoryEventsError {
            kind: ErrorKind::InputCorrupt,
            detail: format!("json serialize: {e}"),
        })?;
        out.push_str(&json);
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERS: &str = "9,0,i,vers,35,200,X,Y\n";

    fn build(text: &str) -> Vec<HistoryEventsLine> {
        build_history_events(text, "test-source").expect("build")
    }

    fn events(lines: &[HistoryEventsLine]) -> Vec<&Event> {
        lines
            .iter()
            .filter_map(|l| match l {
                HistoryEventsLine::Event(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    fn summary(lines: &[HistoryEventsLine]) -> &Summary {
        match lines.last().unwrap() {
            HistoryEventsLine::Summary(s) => s,
            _ => panic!("last line must be summary"),
        }
    }

    #[test]
    fn version_gate_rejects_below_baseline_and_above_ceiling() {
        for v in ["34", "21", "37", "99"] {
            let text = format!("9,0,i,vers,{v},200,X,Y\n9,h,0,+r\n");
            let err = build_history_events(&text, "s").unwrap_err();
            assert_eq!(err.kind, ErrorKind::UnsupportedVersion, "vers {v}");
        }
        let err = build_history_events("9,h,0,+r\n", "s").unwrap_err();
        assert_eq!(err.kind, ErrorKind::UnsupportedVersion);
        for v in ["35", "36"] {
            let text = format!("9,0,i,vers,{v},200,X,Y\n9,h,0,+r\n");
            assert!(build_history_events(&text, "s").is_ok(), "vers {v}");
        }
    }

    #[test]
    fn pool_resolution_and_reset_retention() {
        let text = format!(
            "{VERS}9,hsp,0,10173,\"com.milink.service\"\n\
             9,h,0:RESET:TIME:1000\n\
             9,h,5,+w=0,wr=0,Ewa=0\n\
             9,h,0:RESET:TIME:2000\n\
             9,h,1,Ewa=0\n"
        );
        let lines = build(&text);
        let evs = events(&lines);
        assert_eq!(evs.len(), 4);
        let t = &evs[1].tokens;
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].key, "w");
        assert_eq!(t[0].pool_idx, Some(0));
        assert_eq!(t[0].pool.as_ref().unwrap().string, "com.milink.service");
        assert_eq!(t[0].pool.as_ref().unwrap().uid, 10173);
        assert_eq!(t[1].name, "wake_reason");
        assert_eq!(t[2].name, "wakeupap");
        // RESET 后池保留（冻结口径）。
        assert!(evs[3].tokens[0].pool.is_some());
        assert_eq!(evs[1].time_ms, Some(1005));
        assert_eq!(evs[3].time_ms, Some(2001));
        assert_eq!(summary(&lines).time_anchor_ms, Some(1000));
    }

    #[test]
    fn dpst_structural_consumption_with_signed_wire_values() {
        let text = format!(
            "{VERS}9,h,0:RESET:TIME:1000\n\
             9,h,0,Dpst=44910,64710,-600,14430,2810,-10874470,Empty\n\
             9,h,1,+r\n"
        );
        let lines = build(&text);
        let evs = events(&lines);
        assert_eq!(evs.len(), 3);
        assert_eq!(evs[1].tokens.len(), 1);
        let sp = evs[1].tokens[0].step_power.as_ref().unwrap();
        assert_eq!(sp.user_time, 44910);
        assert_eq!(sp.io_wait_time, -600);
        assert_eq!(sp.idle_time, -10874470);
        assert_eq!(sp.subsystem.as_deref(), Some("Empty"));
        // 续值不被当独立 token；下一行正常分派。
        assert_eq!(evs[2].tokens[0].key, "r");
        assert!(summary(&lines).notices.counts.is_empty());
    }

    #[test]
    fn dpst_without_subsystem_tail_and_truncated() {
        let text =
            format!("{VERS}9,h,0,Dpst=1,2,3,4,5,6\n9,h,0,Dpst=1,2\n9,h,0,Dpst=1,x,3,4,5,6,Empty\n");
        let lines = build(&text);
        let evs = events(&lines);
        let sp = evs[0].tokens[0].step_power.as_ref().unwrap();
        assert_eq!(sp.idle_time, 6);
        assert!(sp.subsystem.is_none());
        assert!(evs[1].tokens[0].step_power.is_none());
        assert!(evs[2].tokens[0].step_power.is_none());
        let s = summary(&lines);
        assert_eq!(s.notices.counts.get("DPST_TRUNCATED"), Some(&1));
        assert_eq!(s.notices.counts.get("DPST_PARSE"), Some(&1));
        // 失败续值不泄漏为独立 token。
        assert_eq!(evs[1].tokens.len(), 1);
        assert_eq!(evs[2].tokens.len(), 1);
    }

    #[test]
    fn dcpu_structure() {
        let text = format!("{VERS}9,h,0,Dcpu=100:200/10173:10:20/1000:5:6\n");
        let lines = build(&text);
        let sc = events(&lines)[0].tokens[0].step_cpu.as_ref().unwrap();
        assert_eq!(sc.user_time, 100);
        assert_eq!(sc.system_time, 200);
        assert_eq!(sc.apps.len(), 2);
        assert_eq!(sc.apps[0].uid, 10173);
        assert_eq!(sc.apps[1].system_time, 6);
    }

    #[test]
    fn negative_delta_line_skipped_with_notice() {
        // P61 V4 根因向量（Mi10 行 26194 同形）。
        let text = format!("{VERS}9,h,-2,di=off,+Chtp\n9,h,0,+Chtp\n");
        let lines = build(&text);
        let evs = events(&lines);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].tokens[0].name, "cellular_high_tx_power");
        let s = summary(&lines);
        assert_eq!(s.counts.skipped_history_lines, 1);
        assert_eq!(s.notices.counts.get("SKIPPED_HISTORY_LINE"), Some(&1));
    }

    #[test]
    fn unknown_token_notice_and_skip() {
        let text = format!("{VERS}9,h,0,+Ev99=3,+r\n");
        let lines = build(&text);
        let evs = events(&lines);
        assert_eq!(evs[0].tokens.len(), 1);
        assert_eq!(evs[0].tokens[0].key, "r");
        assert_eq!(evs[0].notices[0].code, "UNKNOWN_TOKEN");
        assert_eq!(
            summary(&lines).notices.counts.get("UNKNOWN_TOKEN"),
            Some(&1)
        );
    }

    #[test]
    fn unresolved_pool_and_duplicate() {
        let text = format!("{VERS}9,hsp,0,1000,\"a\"\n9,hsp,0,1001,\"b\"\n9,h,0,Ewa=0,Ejb=9\n");
        let lines = build(&text);
        let pools: Vec<&PoolEntry> = lines
            .iter()
            .filter_map(|l| match l {
                HistoryEventsLine::PoolEntry(p) => Some(p),
                _ => None,
            })
            .collect();
        assert!(!pools[0].replaced);
        assert!(pools[1].replaced);
        let t = &events(&lines)[0].tokens;
        assert_eq!(t[0].pool.as_ref().unwrap().string, "b");
        assert!(t[1].pool.is_none());
        let s = summary(&lines);
        assert_eq!(s.notices.counts.get("UNRESOLVED_POOL"), Some(&1));
        assert_eq!(s.notices.counts.get("POOL_DUPLICATE"), Some(&1));
    }

    #[test]
    fn pool_overflow_sentinel_and_inline_tag() {
        let text = format!(
            "{VERS}9,hsp,0,1000,\"a\"\n\
             9,h,0,wr=32766,Ewa=32766\n\
             9,h,0,Ejb=1000:\"job \"\"x\"\" y\",+w=u0a123:\"wl\"\n\
             9,h,0,wr=bad\n"
        );
        let lines = build(&text);
        let evs = events(&lines);
        // 哨兵：pool_idx 保留＋pool 省略＋专用 notice（非 generic UNRESOLVED_POOL）。
        assert_eq!(evs[0].tokens[0].pool_idx, Some(32766));
        assert!(evs[0].tokens[0].pool.is_none());
        assert_eq!(evs[0].notices[0].code, "POOL_OVERFLOW_SENTINEL");
        assert_eq!(evs[0].notices[1].code, "POOL_OVERFLOW_SENTINEL");
        // A14+ 内联：含空格＋"" 逃逸＋formatUid 形 uid_raw 保真。
        let inline = evs[1].tokens[0].pool_inline.as_ref().unwrap();
        assert_eq!(inline.uid_raw, "1000");
        assert_eq!(inline.string, "job \"x\" y");
        let inline_w = evs[1].tokens[1].pool_inline.as_ref().unwrap();
        assert_eq!(inline_w.uid_raw, "u0a123");
        assert_eq!(inline_w.string, "wl");
        assert!(evs[1].notices.is_empty());
        // 非整数非内联→INT_PARSE。
        assert_eq!(evs[2].notices[0].code, "INT_PARSE");
        let s = summary(&lines);
        assert_eq!(s.notices.counts.get("POOL_OVERFLOW_SENTINEL"), Some(&2));
        assert_eq!(s.notices.counts.get("INT_PARSE"), Some(&1));
        assert!(!s.notices.counts.contains_key("UNRESOLVED_POOL"));
    }

    #[test]
    fn empty_history_is_valid_face() {
        let lines = build(VERS);
        assert_eq!(lines.len(), 2);
        let s = summary(&lines);
        assert_eq!(s.counts.h_lines, 0);
        assert_eq!(s.counts.events, 0);
        assert!(s.time_anchor_ms.is_none());
    }

    #[test]
    fn time_reconstruction_start_overflow_no_delta() {
        let text = format!(
            "{VERS}9,h,0:RESET:TIME:1000\n9,h,10,+r\n9,h,5:START\n9,h,7:*OVERFLOW*\n9,h,3:SHUTDOWN\n9,h,2,-r\n"
        );
        let lines = build(&text);
        let evs = events(&lines);
        let times: Vec<Option<i64>> = evs.iter().map(|e| e.time_ms).collect();
        assert_eq!(
            times,
            vec![
                Some(1000),
                Some(1010),
                Some(1010),
                Some(1010),
                Some(1013),
                Some(1015)
            ]
        );
    }

    #[test]
    fn unanchored_time_is_null() {
        let text = format!("{VERS}9,h,10,+r\n");
        let lines = build(&text);
        assert!(events(&lines)[0].time_ms.is_none());
    }

    #[test]
    fn decimal_detail_keeps_wire_lexeme() {
        let text = format!("{VERS}9,h,0,Mrc=12.34,Wrc=0.5,Bcc=2870\n");
        let lines = build(&text);
        let t = &events(&lines)[0].tokens;
        assert_eq!(t[0].val.as_deref(), Some("12.34"));
        assert!(t[0].num.is_none());
        assert_eq!(t[1].val.as_deref(), Some("0.5"));
        assert_eq!(t[2].num, Some(2870));
    }

    #[test]
    fn determinism_double_run_bytes_equal() {
        let text = format!(
            "{VERS}9,hsp,0,1000,\"a\"\n9,h,0:RESET:TIME:1000\n9,h,5,+w=0,Mrc=1.5,Dpst=1,2,3,4,5,6,Empty\n"
        );
        let a = to_ndjson(&build(&text)).unwrap();
        let b = to_ndjson(&build(&text)).unwrap();
        assert_eq!(a, b);
        assert!(a.starts_with("{\"type\":\"header\""));
        assert!(a.ends_with("}\n"));
    }

    #[test]
    fn notice_samples_bounded() {
        let mut text = String::from(VERS);
        for _ in 0..30 {
            text.push_str("9,h,0,+ZZZ\n");
        }
        let lines = build(&text);
        let s = summary(&lines);
        assert_eq!(s.notices.samples.len(), NOTICE_SAMPLE_LIMIT);
        assert_eq!(s.notices.omitted, 10);
        assert_eq!(s.notices.counts.get("UNKNOWN_TOKEN"), Some(&30));
    }

    #[test]
    fn history_events_schema_generation_is_stable() {
        let generated =
            serde_json::to_string_pretty(&schemars::schema_for!(HistoryEventsLine)).unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/history-events-v1.schema.json");
        let checked = std::fs::read_to_string(path).unwrap();
        assert_eq!(
            generated.trim_end(),
            checked.trim_end(),
            "history-events schema 漂移"
        );
    }
}
