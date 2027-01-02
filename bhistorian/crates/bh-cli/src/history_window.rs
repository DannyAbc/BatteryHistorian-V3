//! `history-window`：从 history-events/v1 事件流重放状态，输出指定时间窗（或自动
//! 识别的最高放电速率窗）的 L1/L2 事实摘要。状态从历史起点重放，因此窗口起点
//! 不会丢 Bl/Bcc/screen/top 的初始状态；只做客观聚合，不下因果结论。

use std::collections::{BTreeMap, HashMap};

use bh_history_events::{HistoryEventsLine, Token};

pub const WINDOW_SCHEMA: &str = "history-window/v1";
pub const RUN_MAX_GAP_MS: i64 = 20 * 60 * 1000;
pub const MIN_DRAIN_WINDOW_MS: i64 = 5 * 60 * 1000;
pub const MIN_DRAIN_DROP_MAH: i64 = 10;

pub struct HistoryWindowOptions {
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub top_apps: usize,
    pub top_windows: usize,
}

#[derive(Default)]
struct Tracker {
    active: HashMap<String, i64>,
    intervals: Vec<(String, i64, i64)>,
}

impl Tracker {
    fn on(&mut self, key: &str, t: i64) {
        if let Some(prev) = self.active.get(key).copied() {
            if t > prev {
                self.intervals.push((key.to_string(), prev, t));
            }
        }
        self.active.insert(key.to_string(), t);
    }

    fn off(&mut self, key: &str, t: i64) {
        if let Some(prev) = self.active.remove(key) {
            if t > prev {
                self.intervals.push((key.to_string(), prev, t));
            }
        }
    }

    fn finish(&mut self, end: i64) {
        let mut keys: Vec<String> = self.active.keys().cloned().collect();
        keys.sort();
        for k in keys {
            if let Some(prev) = self.active.remove(&k) {
                if end > prev {
                    self.intervals.push((k, prev, end));
                }
            }
        }
    }

    fn totals_ms(&self, from: i64, to: i64) -> BTreeMap<String, i64> {
        let mut out = BTreeMap::new();
        for (key, a, b) in &self.intervals {
            let s = (*a).max(from);
            let e = (*b).min(to);
            if e > s {
                *out.entry(key.clone()).or_insert(0) += e - s;
            }
        }
        out
    }
}

#[derive(Clone)]
struct DrainWindow {
    from_ms: i64,
    to_ms: i64,
    duration_ms: i64,
    start_charge_mah: i64,
    end_charge_mah: i64,
    drop_mah: i64,
    avg_drain_ma: f64,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn looks_like_uid_label(s: &str) -> bool {
    s.contains('.') && !s.starts_with("sensor:") && !s.starts_with("wifi-data:") && !s.starts_with("get-stats")
}

fn dedup_samples(mut pts: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    pts.sort_by_key(|p| p.0);
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(pts.len());
    for p in pts {
        if let Some(last) = out.last_mut() {
            if last.0 == p.0 {
                *last = p;
                continue;
            }
        }
        out.push(p);
    }
    out
}

fn detect_drain_windows(bcc: &[(i64, i64)], top_n: usize) -> Vec<DrainWindow> {
    let mut runs: Vec<Vec<(i64, i64)>> = Vec::new();
    let mut cur: Vec<(i64, i64)> = Vec::new();
    for &(t, v) in bcc {
        if let Some(&(pt, pv)) = cur.last() {
            let dt = t - pt;
            if v <= pv && dt > 0 && dt <= RUN_MAX_GAP_MS {
                cur.push((t, v));
            } else {
                if cur.len() >= 2 {
                    runs.push(std::mem::take(&mut cur));
                }
                cur.clear();
                cur.push((t, v));
            }
        } else {
            cur.push((t, v));
        }
    }
    if cur.len() >= 2 {
        runs.push(cur);
    }
    let mut out: Vec<DrainWindow> = Vec::new();
    for run in runs {
        let (t0, v0) = run[0];
        let (t1, v1) = *run.last().unwrap();
        let duration_ms = t1 - t0;
        let drop_mah = v0 - v1;
        if duration_ms >= MIN_DRAIN_WINDOW_MS && drop_mah >= MIN_DRAIN_DROP_MAH {
            let hours = duration_ms as f64 / 3_600_000.0;
            out.push(DrainWindow {
                from_ms: t0,
                to_ms: t1,
                duration_ms,
                start_charge_mah: v0,
                end_charge_mah: v1,
                drop_mah,
                avg_drain_ma: drop_mah as f64 / hours,
            });
        }
    }
    out.sort_by(|a, b| {
        b.avg_drain_ma
            .total_cmp(&a.avg_drain_ma)
            .then_with(|| b.drop_mah.cmp(&a.drop_mah))
            .then_with(|| a.from_ms.cmp(&b.from_ms))
    });
    out.truncate(top_n);
    out
}

fn drain_window_json(w: &DrainWindow) -> serde_json::Value {
    serde_json::json!({
        "from_ms": w.from_ms,
        "to_ms": w.to_ms,
        "duration_ms": w.duration_ms,
        "start_charge_mah": w.start_charge_mah,
        "end_charge_mah": w.end_charge_mah,
        "drop_mah": w.drop_mah,
        "avg_drain_ma": round2(w.avg_drain_ma),
    })
}

pub fn derive_history_window(
    lines: &[HistoryEventsLine],
    source_id: &str,
    opts: &HistoryWindowOptions,
) -> serde_json::Value {
    let mut report_version = 0i64;
    let mut uid_names: HashMap<i64, String> = HashMap::new();
    let mut top_uid: HashMap<String, i64> = HashMap::new();
    let mut screen = Tracker::default();
    let mut top = Tracker::default();
    let mut video = Tracker::default();
    let mut camera = Tracker::default();
    let mut camera_state = Tracker::default();
    let mut bcc: Vec<(i64, i64)> = Vec::new();
    let mut bl: Vec<(i64, i64)> = Vec::new();
    let mut first_ms: Option<i64> = None;
    let mut last_ms: Option<i64> = None;

    for line in lines {
        match line {
            HistoryEventsLine::Header(h) => report_version = h.report_version,
            HistoryEventsLine::Summary(_) => {}
            HistoryEventsLine::PoolEntry(pe) => {
                if looks_like_uid_label(&pe.string) {
                    uid_names
                        .entry(pe.uid)
                        .and_modify(|cur| {
                            if pe.string.len() < cur.len() {
                                *cur = pe.string.clone();
                            }
                        })
                        .or_insert_with(|| pe.string.clone());
                }
            }
            HistoryEventsLine::Event(e) => {
                let Some(t) = e.time_ms else { continue };
                first_ms = Some(first_ms.map_or(t, |v| v.min(t)));
                last_ms = Some(last_ms.map_or(t, |v| v.max(t)));
                for tok in &e.tokens {
                    collect_token(
                        tok,
                        t,
                        &mut uid_names,
                        &mut top_uid,
                        &mut screen,
                        &mut top,
                        &mut video,
                        &mut camera,
                        &mut camera_state,
                        &mut bcc,
                        &mut bl,
                    );
                }
            }
        }
    }

    let end_ms = last_ms.unwrap_or(0);
    screen.finish(end_ms);
    top.finish(end_ms);
    video.finish(end_ms);
    camera.finish(end_ms);
    camera_state.finish(end_ms);

    let bcc = dedup_samples(bcc);
    let bl = dedup_samples(bl);
    let drain_windows = detect_drain_windows(&bcc, opts.top_windows);

    let explicit = match (opts.from_ms, opts.to_ms) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    };
    let (kind, from_ms, to_ms) = if let Some((a, b)) = explicit {
        ("explicit", a, b)
    } else if let Some(w) = drain_windows.first() {
        ("auto_top_drain", w.from_ms, w.to_ms)
    } else if let (Some(a), Some(b)) = (first_ms, last_ms) {
        ("full_history", a, b.max(a + 1))
    } else {
        ("empty", 0, 0)
    };
    let window_ms = (to_ms - from_ms).max(0);

    let charge_in: Vec<(i64, i64)> = bcc
        .iter()
        .copied()
        .filter(|(t, _)| *t >= from_ms && *t <= to_ms)
        .collect();
    let charge_start = bcc
        .iter()
        .rev()
        .find(|(t, _)| *t <= from_ms)
        .copied()
        .or_else(|| charge_in.first().copied());
    let charge_end = bcc
        .iter()
        .rev()
        .find(|(t, _)| *t <= to_ms)
        .copied()
        .or(charge_start);

    let level_start = bl.iter().rev().find(|(t, _)| *t <= from_ms).copied().or_else(|| {
        bl.iter().find(|(t, _)| *t >= from_ms && *t <= to_ms).copied()
    });
    let level_end = bl
        .iter()
        .rev()
        .find(|(t, _)| *t <= to_ms)
        .copied()
        .or(level_start);

    let screen_totals = screen.totals_ms(from_ms, to_ms);
    let screen_on_ms = if screen.intervals.is_empty() {
        None
    } else {
        Some(*screen_totals.get("screen").unwrap_or(&0))
    };

    let top_totals = top.totals_ms(from_ms, to_ms);
    let mut top_rows: Vec<(String, i64)> = top_totals.into_iter().collect();
    top_rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let foreground_top: Vec<serde_json::Value> = top_rows
        .into_iter()
        .take(opts.top_apps)
        .map(|(name, ms)| {
            serde_json::json!({
                "name": name,
                "uid": top_uid.get(&name).copied(),
                "foreground_ms": ms,
                "share_pct": if window_ms > 0 { round2(ms as f64 * 100.0 / window_ms as f64) } else { 0.0 },
            })
        })
        .collect();

    let video_totals = video.totals_ms(from_ms, to_ms);
    let mut video_rows: Vec<(i64, i64)> = video_totals
        .into_iter()
        .filter_map(|(uid, ms)| uid.parse::<i64>().ok().map(|u| (u, ms)))
        .collect();
    video_rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let video_state_top: Vec<serde_json::Value> = video_rows
        .into_iter()
        .take(opts.top_apps)
        .map(|(uid, ms)| {
            let name = uid_names
                .get(&uid)
                .cloned()
                .unwrap_or_else(|| format!("uid:{uid}"));
            serde_json::json!({
                "uid": uid,
                "name": name,
                "video_ms": ms,
                "share_pct": if window_ms > 0 { round2(ms as f64 * 100.0 / window_ms as f64) } else { 0.0 },
            })
        })
        .collect();

    let camera_totals = camera.totals_ms(from_ms, to_ms);
    let camera_ms = if camera.intervals.is_empty() {
        None
    } else {
        Some(*camera_totals.get("camera").unwrap_or(&0))
    };
    let camera_state_totals = camera_state.totals_ms(from_ms, to_ms);
    let mut camera_rows: Vec<(i64, i64)> = camera_state_totals
        .into_iter()
        .filter_map(|(uid, ms)| uid.parse::<i64>().ok().map(|u| (u, ms)))
        .collect();
    camera_rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let camera_by_uid: Vec<serde_json::Value> = camera_rows
        .into_iter()
        .take(3)
        .map(|(uid, ms)| {
            let name = uid_names
                .get(&uid)
                .cloned()
                .unwrap_or_else(|| format!("uid:{uid}"));
            serde_json::json!({"uid": uid, "name": name, "camera_ms": ms})
        })
        .collect();

    let mut notes: Vec<String> = Vec::new();
    if explicit.is_none() && kind == "auto_top_drain" {
        notes.push(format!(
            "window auto-selected from Bcc discharge runs (gap<={}ms, duration>={}ms, drop>={}mAh; ranked by avg_drain_ma)",
            RUN_MAX_GAP_MS, MIN_DRAIN_WINDOW_MS, MIN_DRAIN_DROP_MAH
        ));
    }
    if kind == "empty" {
        notes.push("no timed history events".to_string());
    }
    if charge_in.is_empty() {
        notes.push("no Bcc sample inside window".to_string());
    }
    if level_start.is_none() {
        notes.push("no battery_level sample at or before window".to_string());
    }
    if screen_on_ms.is_none() {
        notes.push("no screen state transitions in history".to_string());
    }

    serde_json::json!({
        "schema_version": WINDOW_SCHEMA,
        "history_face": "history-events/v1",
        "source_id": source_id,
        "report_version": report_version,
        "window": {
            "kind": kind,
            "from_ms": from_ms,
            "to_ms": to_ms,
            "duration_ms": window_ms,
        },
        "event_time_span": {
            "from_ms": first_ms,
            "to_ms": last_ms,
        },
        "battery": {
            "charge_start_mah": charge_start.map(|(_, v)| v),
            "charge_start_ms": charge_start.map(|(t, _)| t),
            "charge_end_mah": charge_end.map(|(_, v)| v),
            "charge_end_ms": charge_end.map(|(t, _)| t),
            "charge_delta_mah": match (charge_start, charge_end) {
                (Some((_, a)), Some((_, b))) => Some(b - a),
                _ => None,
            },
            "charge_samples_in_window": charge_in.len(),
            "level_start_pct": level_start.map(|(_, v)| v),
            "level_start_ms": level_start.map(|(t, _)| t),
            "level_end_pct": level_end.map(|(_, v)| v),
            "level_end_ms": level_end.map(|(t, _)| t),
            "level_delta_pct": match (level_start, level_end) {
                (Some((_, a)), Some((_, b))) => Some(b - a),
                _ => None,
            },
            "level_samples_in_window": bl.iter().filter(|(t, _)| *t >= from_ms && *t <= to_ms).count(),
        },
        "screen": {
            "on_ms": screen_on_ms,
            "window_ms": window_ms,
            "on_ratio_pct": match screen_on_ms {
                Some(on) if window_ms > 0 => Some(round2(on as f64 * 100.0 / window_ms as f64)),
                _ => None,
            },
        },
        "foreground_top": foreground_top,
        "activity": {
            "video_state_top": video_state_top,
            "camera_ms": camera_ms,
            "camera_by_uid": camera_by_uid,
        },
        "drain_windows": drain_windows
            .iter()
            .map(drain_window_json)
            .collect::<Vec<_>>(),
        "notes": notes,
    })
}

#[allow(clippy::too_many_arguments)]
fn collect_token(
    tok: &Token,
    t: i64,
    uid_names: &mut HashMap<i64, String>,
    top_uid: &mut HashMap<String, i64>,
    screen: &mut Tracker,
    top: &mut Tracker,
    video: &mut Tracker,
    camera: &mut Tracker,
    camera_state: &mut Tracker,
    bcc: &mut Vec<(i64, i64)>,
    bl: &mut Vec<(i64, i64)>,
) {
    match tok.name.as_str() {
        "battery_charge_mah" => {
            if let Some(v) = tok.num {
                bcc.push((t, v));
            }
        }
        "battery_level" => {
            if let Some(v) = tok.num {
                bl.push((t, v));
            }
        }
        "screen" => match tok.tr.as_str() {
            "+" => screen.on("screen", t),
            "-" => screen.off("screen", t),
            _ => {}
        },
        "top" => {
            if let Some(pool) = &tok.pool {
                let name = pool.string.clone();
                if looks_like_uid_label(&name) {
                    top_uid.insert(name.clone(), pool.uid);
                    uid_names
                        .entry(pool.uid)
                        .and_modify(|cur| {
                            if name.len() < cur.len() {
                                *cur = name.clone();
                            }
                        })
                        .or_insert_with(|| name.clone());
                }
                match tok.tr.as_str() {
                    "+" => top.on(&name, t),
                    "-" => top.off(&name, t),
                    _ => {}
                }
            }
        }
        "state" => {
            if let Some(pool) = &tok.pool {
                match pool.string.as_str() {
                    "video" => {
                        let key = pool.uid.to_string();
                        match tok.tr.as_str() {
                            "+" => video.on(&key, t),
                            "-" => video.off(&key, t),
                            _ => {}
                        }
                    }
                    "camera" => {
                        let key = pool.uid.to_string();
                        match tok.tr.as_str() {
                            "+" => camera_state.on(&key, t),
                            "-" => camera_state.off(&key, t),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        "camera" => match tok.tr.as_str() {
            "+" => camera.on("camera", t),
            "-" => camera.off("camera", t),
            _ => {}
        },
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hline(t: i64, tokens: Vec<Token>) -> HistoryEventsLine {
        HistoryEventsLine::Event(bh_history_events::Event {
            seq: 0,
            line_no: 1,
            kind: bh_history_events::EventKind::Data,
            delta_ms: 0,
            time_ms: Some(t),
            tokens,
            notices: Vec::new(),
        })
    }

    fn tok(name: &str, tr: &str, num: Option<i64>, pool: Option<(i64, &str)>) -> Token {
        Token {
            raw: format!("{tr}{name}"),
            tr: tr.to_string(),
            key: name.to_string(),
            name: name.to_string(),
            cat: bh_history_events::TokenCat::StateFlag,
            val: None,
            num,
            pool_idx: None,
            pool: pool.map(|(uid, s)| bh_history_events::PoolRef {
                uid,
                string: s.to_string(),
            }),
            pool_inline: None,
            step_cpu: None,
            step_power: None,
        }
    }

    fn sample_lines() -> Vec<HistoryEventsLine> {
        let minute = 60_000i64;
        let t0 = 1_800_000_000_000i64;
        vec![
            HistoryEventsLine::Header(bh_history_events::Header {
                contract: "history-events/v1".into(),
                source_id: "s".into(),
                report_version: 36,
                version_gate: bh_history_events::VersionGate {
                    min: 35,
                    max: 36,
                    passed: true,
                },
            }),
            HistoryEventsLine::PoolEntry(bh_history_events::PoolEntry {
                line_no: 1,
                index: 0,
                uid: 10327,
                string: "com.ss.android.ugc.aweme".into(),
                replaced: false,
            }),
            hline(
                t0,
                vec![
                    tok("battery_level", "", Some(90), None),
                    tok("battery_charge_mah", "", Some(5000), None),
                    tok("screen", "+", None, None),
                    tok("top", "+", None, Some((10327, "com.ss.android.ugc.aweme"))),
                    tok("state", "+", None, Some((10327, "video"))),
                ],
            ),
            hline(
                t0 + 10 * minute,
                vec![
                    tok("battery_level", "", Some(88), None),
                    tok("battery_charge_mah", "", Some(4900), None),
                    tok("screen", "-", None, None),
                    tok("camera", "+", None, None),
                ],
            ),
            hline(
                t0 + 15 * minute,
                vec![
                    tok("battery_charge_mah", "", Some(4850), None),
                    tok("camera", "-", None, None),
                    tok("top", "-", None, Some((10327, "com.ss.android.ugc.aweme"))),
                    tok("state", "-", None, Some((10327, "video"))),
                ],
            ),
        ]
    }

    #[test]
    fn auto_window_replays_state_and_uses_bcc_drain() {
        let lines = sample_lines();
        let v = derive_history_window(
            &lines,
            "s",
            &HistoryWindowOptions {
                from_ms: None,
                to_ms: None,
                top_apps: 5,
                top_windows: 3,
            },
        );
        assert_eq!(v["schema_version"], "history-window/v1");
        assert_eq!(v["window"]["kind"], "auto_top_drain");
        let t0 = 1_800_000_000_000i64;
        assert_eq!(v["window"]["from_ms"], t0);
        assert_eq!(v["window"]["to_ms"], t0 + 15 * 60_000);
        assert_eq!(v["battery"]["charge_delta_mah"], -150);
        assert_eq!(v["battery"]["level_start_pct"], 90);
        assert_eq!(v["battery"]["level_end_pct"], 88);
        assert_eq!(v["screen"]["on_ms"], 10 * 60_000);
        assert_eq!(v["foreground_top"][0]["name"], "com.ss.android.ugc.aweme");
        assert_eq!(v["foreground_top"][0]["foreground_ms"], 15 * 60_000);
        assert_eq!(v["activity"]["video_state_top"][0]["uid"], 10327);
        assert_eq!(v["activity"]["video_state_top"][0]["video_ms"], 15 * 60_000);
        assert_eq!(v["activity"]["camera_ms"], 5 * 60_000);
    }

    #[test]
    fn explicit_window_keeps_initial_level_state_from_before_window() {
        let lines = sample_lines();
        let t0 = 1_800_000_000_000i64;
        let v = derive_history_window(
            &lines,
            "s",
            &HistoryWindowOptions {
                from_ms: Some(t0 + 5 * 60_000),
                to_ms: Some(t0 + 12 * 60_000),
                top_apps: 5,
                top_windows: 3,
            },
        );
        assert_eq!(v["window"]["kind"], "explicit");
        assert_eq!(v["battery"]["level_start_pct"], 90);
        assert_eq!(v["battery"]["level_end_pct"], 88);
        assert_eq!(v["battery"]["charge_start_mah"], 5000);
        assert_eq!(v["battery"]["charge_end_mah"], 4900);
        assert_eq!(v["battery"]["charge_delta_mah"], -100);
        assert_eq!(v["battery"]["charge_samples_in_window"], 1);
        assert_eq!(v["screen"]["on_ms"], 5 * 60_000);
        assert_eq!(v["activity"]["camera_ms"], 2 * 60_000);
    }
}
