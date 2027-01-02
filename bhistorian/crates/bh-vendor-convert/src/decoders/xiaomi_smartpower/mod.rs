//! MIUI `smartpower` dumpsys 段（主 bugreport 文本内，输入装载时流式截取为
//! `<txt 名>/smartpower` 成员）：UsageStats 每应用窗口聚合
//! `#<pkg> dur:66H vis=17410ms top=16153ms launch=8`。
//!
//! 单位在源内显式标注（ms / 次数 / 小时），无需推断。聚合值按单采样 series
//! 投影在窗口结束时刻（段尾 `dumpsys smartpower, ending at: <本地时刻>`），
//! 非时序；每应用 vis/top/launch 三条，聚合窗口 dur:NH 只在警告中登记范围
//! （避免应用数多时突破契约 series 预算）。Local Log 环形缓冲（仅覆盖抓取前
//! 约 28 min）与白名单/配置不投影。

use crate::clock::Zone;
use crate::decoders::xiaomi_board::thermal::parse_full_ts;
use crate::decoders::{numbered_lines, text};
use crate::error::ConvertError;
use crate::input::{InputBundle, SourceFile, SMARTPOWER_SECTION};
use crate::ir::{IrBundle, IrSeries, NotEmitted, SignConvention, UnitStatus};
use crate::probe::{FamilyHit, FamilyStatus, SourceEvidence};
use crate::registry::Decoder;

pub const FAMILY: &str = "xiaomi.smartpower";
pub const VENDOR_ID: &str = "xiaomi";
pub const KIND: &str = "smartpower";

const SIGNATURE: &str = "smart power (smartpower):";
const DURATION_MARKER: &str = "was the duration of dumpsys smartpower, ending at: ";

pub struct XiaomiSmartpower;

pub fn find(bundle: &InputBundle) -> Vec<&SourceFile> {
    bundle
        .files
        .iter()
        .filter(|f| f.basename() == SMARTPOWER_SECTION)
        .collect()
}

struct Usage {
    pkg: String,
    window_h: i64,
    vis_ms: i64,
    top_ms: i64,
    launch: i64,
}

/// `#<pkg> dur:<N>H vis=<N>ms top=<N>ms launch=<N>`。
fn parse_usage(line: &str) -> Option<Usage> {
    let rest = line.strip_prefix('#')?;
    let mut it = rest.split_whitespace();
    let pkg = it.next()?.to_string();
    let mut window_h = None;
    let mut vis_ms = None;
    let mut top_ms = None;
    let mut launch = None;
    for tok in it {
        if let Some(v) = tok.strip_prefix("dur:").and_then(|v| v.strip_suffix('H')) {
            window_h = v.parse().ok();
        } else if let Some(v) = tok.strip_prefix("vis=").and_then(|v| v.strip_suffix("ms")) {
            vis_ms = v.parse().ok();
        } else if let Some(v) = tok.strip_prefix("top=").and_then(|v| v.strip_suffix("ms")) {
            top_ms = v.parse().ok();
        } else if let Some(v) = tok.strip_prefix("launch=") {
            launch = v.parse().ok();
        }
    }
    Some(Usage {
        pkg,
        window_h: window_h?,
        vis_ms: vis_ms?,
        top_ms: top_ms?,
        launch: launch?,
    })
}

fn section_end_ts(file: &SourceFile) -> Option<crate::clock::Civil> {
    let t = text(&file.bytes);
    for (_, line) in numbered_lines(&t) {
        if let Some(pos) = line.find(DURATION_MARKER) {
            let ts = line[pos + DURATION_MARKER.len()..].trim();
            return parse_full_ts(ts);
        }
    }
    None
}

pub fn evidence(file: &SourceFile) -> SourceEvidence {
    let t = text(&file.bytes);
    let rows = t.lines().filter(|l| parse_usage(l).is_some()).count();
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
    let usages: Vec<Usage> = t.lines().filter_map(parse_usage).collect();
    if usages.is_empty() {
        return Ok(());
    }
    let Some(end) = section_end_ts(file) else {
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: "UsageStats".into(),
            reason: "time_anchor_unknown",
            detail: "段尾无 dumpsys smartpower ending at 时刻，聚合窗口无法锚定".into(),
            evidence: format!("{} 个应用", usages.len()),
        });
        return Ok(());
    };
    let t_us = zone.local_to_utc_us(&end)?.0;
    let mut series: Vec<IrSeries> = Vec::new();
    let window_min = usages.iter().map(|u| u.window_h).min().unwrap_or(0);
    let window_max = usages.iter().map(|u| u.window_h).max().unwrap_or(0);
    for u in &usages {
        let entity = format!("package:{}", u.pkg);
        // 每应用 3 条（vis/top/launch）；window（dur:NH）不单独成 series，
        // 避免应用数多时突破契约 series 预算，窗口范围在警告中登记。
        for (metric, value) in [("vis", u.vis_ms), ("top", u.top_ms), ("launch", u.launch)] {
            let unit = if metric == "launch" { "count" } else { "ms" };
            // 契约要求 metric_name 全文件唯一：每应用一条，名字内嵌包名。
            let mut s = IrSeries::new(
                &format!("smartpower.{metric}.{}", u.pkg),
                entity.clone(),
                unit,
                1,
                60,
                KIND,
                UnitStatus::Confirmed,
                SignConvention::NotApplicable,
            );
            s.push(t_us, value);
            series.push(s);
        }
    }
    if !out.not_emitted.iter().any(|n| n.source == KIND) {
        let local_log_rows = t.lines().filter(|l| l.contains("Local Log:")).count();
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: "Local Log（APP_VISIBLE_TRACE / working state 等）".into(),
            reason: "event",
            detail: format!(
                "{local_log_rows} 个环形缓冲块标记；仅覆盖抓取前短窗口的事件流，契约无事件形态"
            ),
            evidence: file.name.clone(),
        });
        out.not_emitted.push(NotEmitted {
            source: KIND,
            field: "PackageWhiteList/ProcessWhiteList/UidWhiteList/PidWhiteList/InterceptPackageList 等".into(),
            reason: "identifier",
            detail: "白名单/拦截配置（包名/进程/uid/pid 列表），非数值观测".into(),
            evidence: file.name.clone(),
        });
        out.warnings.push(format!(
            "{}: UsageStats 为 {} 个应用的窗口聚合（非时序），按单采样投影在段尾时刻 {end}；聚合窗口 dur:{window_min}–{window_max}H 未单独成 series",
            file.name,
            usages.len()
        ));
    }
    out.merge_series(series);
    Ok(())
}

impl Decoder for XiaomiSmartpower {
    fn family(&self) -> &'static str {
        FAMILY
    }

    fn vendor_id(&self) -> &'static str {
        VENDOR_ID
    }

    fn section_name(&self) -> &'static str {
        "DUMP OF SERVICE smartpower"
    }

    fn probe(&self, bundle: &InputBundle) -> FamilyHit {
        let sources: Vec<SourceEvidence> = find(bundle).into_iter().map(evidence).collect();
        let evidence = sources
            .iter()
            .map(|s| {
                format!(
                    "{}: smartpower 签名{}，{} 个应用 UsageStats",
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
                "输入含本地时间源（smartpower dumpsys），必须用 --timezone 指定 IANA 时区，如 Asia/Shanghai",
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
                "{FAMILY} 命中，但没有可解码的数据（无 UsageStats 或无时间锚点）"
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

    const BODY: &str = "DUMP OF SERVICE smartpower:\nService host process PID: 3125\nsmart power (smartpower):\nsmartpower config:\n  appstate(true) fz(false) intercept(false)\nUsageStats:\n#com.miui.home dur:66H vis=3157140ms top=3106604ms launch=47\n#com.xiaomi.subscreencenter dur:65H vis=29626880ms top=29625719ms launch=27\nLocal Log:\n[01-02 11:20:00] App working state change\n--------- 0.262s was the duration of dumpsys smartpower, ending at: 2027-01-02 11:21:26\n";

    fn file() -> SourceFile {
        SourceFile {
            name: "bugreport-x.txt/smartpower".into(),
            bytes: BODY.as_bytes().to_vec(),
        }
    }

    #[test]
    fn usage_aggregates_project_at_section_end() {
        let f = file();
        let ev = evidence(&f);
        assert!(ev.header_ok);
        assert_eq!(ev.rows, 2);
        let mut out = IrBundle::new(FAMILY);
        decode(&f, &zone(), &mut out).unwrap();
        let vis = out
            .series
            .iter()
            .find(|s| s.metric_name == "smartpower.vis.com.miui.home")
            .unwrap();
        assert_eq!(vis.entity_ref, "package:com.miui.home");
        assert_eq!(vis.unit, "ms");
        assert_eq!(vis.samples.len(), 1);
        assert_eq!(vis.samples[0].v, 3157140);
        let expected_t = zone()
            .local_to_utc_us(&parse_full_ts("2027-01-02 11:21:26").unwrap())
            .unwrap()
            .0;
        assert_eq!(vis.samples[0].t_us, expected_t);
        assert!(out
            .warnings
            .iter()
            .any(|w| w.contains("dur:65–66H")));
        let launch = out
            .series
            .iter()
            .find(|s| s.metric_name == "smartpower.launch.com.miui.home")
            .unwrap();
        assert_eq!(launch.unit, "count");
        assert_eq!(launch.samples[0].v, 47);
        assert!(out.not_emitted.iter().any(|n| n.reason == "event"));
        assert!(out.not_emitted.iter().any(|n| n.reason == "identifier"));
    }

    #[test]
    fn missing_end_timestamp_is_not_emitted() {
        let body = BODY.replace(
            "--------- 0.262s was the duration of dumpsys smartpower, ending at: 2027-01-02 11:21:26\n",
            "",
        );
        let f = SourceFile {
            name: "bugreport-x.txt/smartpower".into(),
            bytes: body.into_bytes(),
        };
        let mut out = IrBundle::new(FAMILY);
        decode(&f, &zone(), &mut out).unwrap();
        assert!(out.series.is_empty());
        assert!(out
            .not_emitted
            .iter()
            .any(|n| n.reason == "time_anchor_unknown"));
    }
}
