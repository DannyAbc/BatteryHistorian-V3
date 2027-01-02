//! MIUI `greezer` dumpsys 段（主 bugreport 文本内，输入装载时流式截取为
//! `<txt 名>/greezer` 成员）：FZ/THAW 冻结历史
//! `2026-12-30T17:13:28.225492 - FZ uid = 10295 pid = [ 6915 ]  reason : screen_off caller : 1 resCtrl:SENSOR|NET_SOCKET|NET_CHAIN|NET_WAKELOCK`。
//!
//! 投影为每 uid 的冻结状态 series（FZ=1、THAW=0）与 SCREEN ON/OFF 状态 series；
//! 事件时刻为本地 ISO 微秒（截断到毫秒）。reason 字符串与 resCtrl 位组合的
//! 位值定义未取证，只登记观察词表、不投影码值。AppStatsInfoData 聚合
//! （totalFrozen/totalBg/totalLive）窗口语义未取证，不投影。

use crate::clock::{Civil, Zone};
use crate::decoders::{numbered_lines, text};
use crate::error::ConvertError;
use crate::input::{InputBundle, SourceFile, GREEZER_SECTION};
use crate::ir::{IrBundle, IrSeries, NotEmitted, SignConvention, SkippedLines, UnitStatus};
use crate::probe::{FamilyHit, FamilyStatus, SourceEvidence};
use crate::registry::Decoder;

pub const FAMILY: &str = "xiaomi.greezer";
pub const VENDOR_ID: &str = "xiaomi";
pub const KIND: &str = "greezer";

const SIGNATURE: &str = "Greezer History :";

pub struct XiaomiGreezer;

pub fn find(bundle: &InputBundle) -> Vec<&SourceFile> {
    bundle
        .files
        .iter()
        .filter(|f| f.basename() == GREEZER_SECTION)
        .collect()
}

/// `YYYY-MM-DDTHH:MM:SS.ffffff` → Civil（微秒截断到毫秒）。
fn parse_event_ts(ts: &str) -> Option<Civil> {
    let (date, rest) = ts.split_once('T')?;
    let (hms, frac) = rest.split_once('.')?;
    let d: Vec<&str> = date.split('-').collect();
    let t: Vec<&str> = hms.split(':').collect();
    if d.len() != 3 || t.len() != 3 || frac.len() < 3 {
        return None;
    }
    Some(Civil::new(
        d[0].parse().ok()?,
        d[1].parse().ok()?,
        d[2].parse().ok()?,
        t[0].parse().ok()?,
        t[1].parse().ok()?,
        t[2].parse().ok()?,
        frac[..3].parse().ok()?,
    ))
}

enum Event {
    Freeze { uid: u32 },
    Thaw { uid: u32 },
    Screen { on: bool },
}

fn parse_event(line: &str) -> Option<(Civil, Event)> {
    let (ts, rest) = line.split_once(" - ")?;
    let civil = parse_event_ts(ts)?;
    if rest.starts_with("SCREEN ON!") {
        return Some((civil, Event::Screen { on: true }));
    }
    if rest.starts_with("SCREEN OFF!") {
        return Some((civil, Event::Screen { on: false }));
    }
    let (kind, rest) = rest.split_once(' ')?;
    let uid = rest
        .strip_prefix("uid = ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    match kind {
        "FZ" => Some((civil, Event::Freeze { uid })),
        "THAW" => Some((civil, Event::Thaw { uid })),
        _ => None,
    }
}

pub fn evidence(file: &SourceFile) -> SourceEvidence {
    let t = text(&file.bytes);
    let rows = t.lines().filter(|l| parse_event(l).is_some()).count();
    SourceEvidence {
        name: file.name.clone(),
        kind: KIND,
        bytes: file.bytes.len(),
        rows,
        sha256_16: bh_vendor::sha256_hex(&file.bytes)[..16].to_string(),
        header_ok: t.contains(SIGNATURE) && rows > 0,
    }
}

pub fn decode(file: &SourceFile, zone: &Zone, out: &mut IrBundle) -> Result<(), ConvertError> {
    let t = text(&file.bytes);
    let mut frozen: std::collections::BTreeMap<u32, IrSeries> = std::collections::BTreeMap::new();
    let mut screen = IrSeries::new(
        "greezer.screen_state",
        "hardware:display",
        "count",
        1,
        600,
        KIND,
        UnitStatus::Confirmed,
        SignConvention::NotApplicable,
    );
    let mut skipped = SkippedLines::new(&file.name);
    let mut reasons: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut resctrl: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut app_stats_rows = 0usize;
    let mut events = 0usize;
    let mut dst_notes = 0usize;
    for (idx, line) in numbered_lines(&t) {
        let line_no = idx + 1;
        if line.starts_with("AppStatsInfoData{") {
            app_stats_rows += 1;
            continue;
        }
        let Some((civil, event)) = parse_event(line) else {
            if line.contains(" - FZ ") || line.contains(" - THAW ") {
                skipped.add(line_no);
            }
            continue;
        };
        let (t_us, note) = zone.local_to_utc_us(&civil)?;
        if note.is_some() {
            dst_notes += 1;
        }
        events += 1;
        match event {
            Event::Freeze { uid } | Event::Thaw { uid } => {
                let value = if matches!(event, Event::Freeze { .. }) { 1 } else { 0 };
                let s = frozen.entry(uid).or_insert_with(|| {
                    IrSeries::new(
                        &format!("greezer.frozen.{uid}"),
                        format!("uid:{uid}"),
                        "count",
                        1,
                        600,
                        KIND,
                        UnitStatus::Confirmed,
                        SignConvention::NotApplicable,
                    )
                });
                s.push(t_us, value);
                if let Some(r) = line.split("reason : ").nth(1) {
                    let r = r.split(" caller").next().unwrap_or(r).trim();
                    reasons.insert(r.to_string());
                }
                if let Some(r) = line.split("resCtrl:").nth(1) {
                    resctrl.insert(r.trim().to_string());
                }
            }
            Event::Screen { on } => screen.push(t_us, i64::from(on)),
        }
    }
    if events == 0 {
        return Ok(());
    }
    if skipped.count > 0 {
        out.skipped.push(skipped);
    }
    if dst_notes > 0 {
        out.warnings.push(format!(
            "{}: {dst_notes} 行落在夏令时切换处（按 07 §6 规则处理）",
            file.name
        ));
    }
    if !out.not_emitted.iter().any(|n| n.source == KIND) {
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: "FZ/THAW reason".into(),
            reason: "string_value",
            detail: format!(
                "观察词表（{} 种）：{}；分类字符串不投影码值",
                reasons.len(),
                reasons.iter().cloned().collect::<Vec<_>>().join("、")
            ),
            evidence: file.name.clone(),
        });
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: "FZ resCtrl".into(),
            reason: "code_table_unknown",
            detail: format!(
                "观察组合：{}；位名自描述但位值定义未取证，不投影掩码",
                resctrl.iter().cloned().collect::<Vec<_>>().join("；")
            ),
            evidence: file.name.clone(),
        });
        if app_stats_rows > 0 {
            out.not_emitted.push(NotEmitted {
                source: KIND,
                field: "AppStatsInfoData（totalFrozen/totalBg/totalLive/mHistoryRecord）".into(),
                reason: "event",
                detail: format!("{app_stats_rows} 行；每应用存活/冻结/后台聚合窗口语义未取证"),
                evidence: file.name.clone(),
            });
        }
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: "Settings/CpuLimit Config/Frozen processes".into(),
            reason: "identifier",
            detail: "冻结器配置与当前冻结 pid 列表，非数值观测".into(),
            evidence: file.name.clone(),
        });
    }
    let mut series: Vec<IrSeries> = frozen.into_values().collect();
    if !screen.samples.is_empty() {
        series.push(screen);
    }
    out.merge_series(series);
    Ok(())
}

impl Decoder for XiaomiGreezer {
    fn family(&self) -> &'static str {
        FAMILY
    }

    fn vendor_id(&self) -> &'static str {
        VENDOR_ID
    }

    fn section_name(&self) -> &'static str {
        "DUMP OF SERVICE greezer"
    }

    fn probe(&self, bundle: &InputBundle) -> FamilyHit {
        let sources: Vec<SourceEvidence> = find(bundle).into_iter().map(evidence).collect();
        let evidence = sources
            .iter()
            .map(|s| {
                format!(
                    "{}: greezer 历史签名{}，{} 个 FZ/THAW/SCREEN 事件",
                    s.name,
                    if s.header_ok { "匹配" } else { "不符" },
                    s.rows
                )
            })
            .collect();
        let status = if sources.is_empty() {
            FamilyStatus::Absent
        } else if sources.iter().all(|s| !s.header_ok) {
            FamilyStatus::HeaderMismatch
        } else {
            FamilyStatus::Matched
        };
        FamilyHit {
            family: FAMILY,
            status,
            evidence,
            sources,
        }
    }

    fn decode(&self, bundle: &InputBundle, zone: Option<&Zone>) -> Result<IrBundle, ConvertError> {
        let hit = self.probe(bundle);
        if hit.status == FamilyStatus::Absent {
            return Err(ConvertError::undecodable(format!(
                "未发现 {FAMILY} 的任何内容签名"
            )));
        }
        let zone = zone.ok_or_else(|| {
            ConvertError::usage(
                "输入含本地时间源（greezer 冻结历史），必须用 --timezone 指定 IANA 时区，如 Asia/Shanghai",
            )
        })?;
        let mut out = IrBundle::new(FAMILY);
        for f in find(bundle) {
            if hit.sources.iter().any(|s| s.name == f.name && s.header_ok) {
                decode(f, zone, &mut out)?;
            }
        }
        if out.series.iter().all(|s| s.samples.is_empty()) {
            return Err(ConvertError::undecodable(format!(
                "{FAMILY} 命中，但没有可解码的数据（无 FZ/THAW/SCREEN 事件）"
            )));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> Zone {
        Zone::parse("Asia/Shanghai").unwrap()
    }

    const BODY: &str = "DUMP OF SERVICE greezer:\nSettings:\n  enable=true (persist.sys.powmillet.enable)\nFrozen processes:[3816, 3857]\nGreezer History : \n2026-12-30T17:13:23.211305 - SCREEN OFF!\n2026-12-30T17:13:28.225492 - FZ uid = 10295 pid = [ 6915 ]  reason : screen_off caller : 1 resCtrl:SENSOR|NET_SOCKET|NET_CHAIN|NET_WAKELOCK\n2026-12-30T17:13:35.235104 - SCREEN ON!\n2026-12-30T17:13:35.236748 - THAW uid = 10295 pid = [ 6915 ]  reason : screen_on caller : 1\n2026-12-30T17:46:57.909634 - THAW uid = 10319 pid = [ 13994 ]  reason : provider caller=com.android.quicksearchbox(10137) caller : 1000\nAppStatsInfoData{mAppUid=10327, totalFrozen=119s}\n";

    fn file() -> SourceFile {
        SourceFile {
            name: "bugreport-x.txt/greezer".into(),
            bytes: BODY.as_bytes().to_vec(),
        }
    }

    #[test]
    fn freeze_state_series_per_uid_and_screen() {
        let f = file();
        let ev = evidence(&f);
        assert!(ev.header_ok);
        assert_eq!(ev.rows, 5);
        let mut out = IrBundle::new(FAMILY);
        decode(&f, &zone(), &mut out).unwrap();
        let frozen = out
            .series
            .iter()
            .find(|s| s.metric_name == "greezer.frozen.10295")
            .unwrap();
        assert_eq!(frozen.entity_ref, "uid:10295");
        assert_eq!(frozen.unit, "count");
        let vals: Vec<i64> = frozen.samples.iter().map(|p| p.v).collect();
        assert_eq!(vals, [1, 0]);
        let t0 = zone()
            .local_to_utc_us(&parse_event_ts("2026-12-30T17:13:28.225492").unwrap())
            .unwrap()
            .0;
        assert_eq!(frozen.samples[0].t_us, t0);
        let screen = out
            .series
            .iter()
            .find(|s| s.metric_name == "greezer.screen_state")
            .unwrap();
        let vals: Vec<i64> = screen.samples.iter().map(|p| p.v).collect();
        assert_eq!(vals, [0, 1]);
        // reason/resCtrl 词表登记但不投影码值。
        let reason = out
            .not_emitted
            .iter()
            .find(|n| n.field == "FZ/THAW reason")
            .unwrap();
        assert!(reason.detail.contains("screen_off"));
        assert!(reason.detail.contains("provider"));
        let resctrl = out
            .not_emitted
            .iter()
            .find(|n| n.field == "FZ resCtrl")
            .unwrap();
        assert!(resctrl.detail.contains("SENSOR|NET_SOCKET|NET_CHAIN|NET_WAKELOCK"));
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.field.starts_with("AppStatsInfoData") && n.detail.contains("1 行")));
    }

    #[test]
    fn reason_with_spaces_kept_whole() {
        let line = "2026-12-30T17:46:55.387270 - FZ uid = 10294 pid = [ 13913 ]  reason : from system caller : 1 resCtrl:SENSOR|NET_WAKELOCK|BINDER_PROXY";
        let (c, e) = parse_event(line).unwrap();
        assert_eq!(c.milli, 387);
        assert!(matches!(e, Event::Freeze { uid: 10294 }));
    }
}
