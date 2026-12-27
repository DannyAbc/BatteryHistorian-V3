//! 设备与容器元数据（bugreportutils.go ParseMetaInfo/TimeZone/DumpState 语义迁移）。
//!
//! 有意差异（登记于设计 5.4 / 实施文档 §1.4）：
//! - SRC-017：缺失 Android ID 时旧 BH 填 `not available` 并可能被判同设备；
//!   本实现保持缺失（None），不填占位值。
//! - SRC-006：缺失时区时旧 BH 默认 UTC 并打印提示；本实现同样按 UTC 解释
//!   dumpstate 时间，但同时输出质量标记（NoticeKind::TimezoneMissingDefaultUtc）。

use bh_domain::time::{wall_time_to_unix_us, TimeQuality};

use crate::error::{NoticeKind, ScanNotice};
use crate::notice::{NoticeCollector, NoticeTotals};

/// bugreport 识别特征（bugreportutils.go IsBugReport）：
/// dumpstate 行、build fingerprint、section 标记三者齐备。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BugReportFeatures {
    pub has_dumpstate: bool,
    pub has_fingerprint: bool,
    pub has_section: bool,
}

impl BugReportFeatures {
    pub fn is_bug_report(&self) -> bool {
        self.has_dumpstate && self.has_fingerprint && self.has_section
    }
}

/// 设备与容器元数据。缺失保持缺失，不填 0 或占位值（设计 4.1 / SRC-017）。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BugReportMeta {
    /// DeviceID 行（可能缺失）。
    pub device_id: Option<String>,
    /// ro.build.version.sdk。
    pub sdk_version: Option<u32>,
    /// build fingerprint（只取第一处，旧 BH 语义）。
    pub build_fingerprint: Option<String>,
    /// ro.product.model。
    pub model_name: Option<String>,
    /// persist.sys.timezone。
    pub timezone: Option<String>,
    /// dumpstate 时间（墙上时间解析为 UTC 微秒；无法确定时保持 None）。
    pub dumpstate_utc_us: Option<i64>,
    /// dumpstate 时间质量。
    pub dumpstate_quality: TimeQuality,
}

/// dumpstate 墙上时间（解析中间态）。
#[derive(Debug, Clone, Copy)]
pub struct ParsedWallTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// 按行收集元数据（meta 链为旧 BH 的 else-if 语义；特征独立判定）。
pub struct MetaCollector {
    pub meta: BugReportMeta,
    pub features: BugReportFeatures,
    notices: NoticeCollector,
    /// dumpstate 行先于时区行出现时暂存，finish 时统一解析。
    pending_ts: Option<(u64, ParsedWallTime)>,
    /// R3-11：dumpstate 行存在但时间戳畸形/截断（首个，含行号）。
    pending_invalid_ts: Option<(u64, ())>,
}

impl Default for MetaCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl MetaCollector {
    pub fn new() -> Self {
        Self {
            meta: BugReportMeta {
                dumpstate_quality: TimeQuality::Unresolved,
                ..BugReportMeta::default()
            },
            features: BugReportFeatures::default(),
            notices: NoticeCollector::default(),
            pending_ts: None,
            pending_invalid_ts: None,
        }
    }

    /// 行级输入。`line` 为不含行终止符的原始字节。
    pub fn accept(&mut self, line_no: u64, line: &[u8]) {
        // 特征（IsBugReport）独立于 meta 链更新
        if !self.features.has_section && crate::section::match_section_header(line).is_some() {
            self.features.has_section = true;
        }
        if !self.features.has_dumpstate && find(line, b"== dumpstate:").is_some() {
            self.features.has_dumpstate = true;
        }
        // 特征（IsBugReport）与 meta 解析复用同一灵活 matcher（R3-07）
        if !self.features.has_fingerprint && match_fingerprint(line).is_some() {
            self.features.has_fingerprint = true;
        }

        // meta 链（一行最多命中一个模式，对齐旧 ParseMetaInfo else-if）。
        // 最后值优先（兼容旧 BH：同一字段多行匹配时取最后出现的值），
        // 值变化时记录冲突 notice（R-09）。
        if let Some(v) = match_after(line, b"DeviceID: ") {
            if !v.is_empty() && v.iter().all(|b| b.is_ascii_digit()) {
                let val = String::from_utf8_lossy(v).into_owned();
                if let Some(ref old) = self.meta.device_id {
                    if *old != val {
                        self.notices.push(ScanNotice {
                            line_no: Some(line_no),
                            kind: NoticeKind::MetadataConflict {
                                field: "device_id".into(),
                                kept: val.clone(),
                                dropped: old.clone(),
                            },
                        });
                    }
                }
                self.meta.device_id = Some(val);
                return;
            }
        }
        if let Some(v) = match_bracket_value(line, b"[ro.build.version.sdk]:") {
            if let Ok(n) = std::str::from_utf8(v)
                .map_err(|_| ())
                .and_then(|s| s.parse::<u32>().map_err(|_| ()))
            {
                if let Some(old) = self.meta.sdk_version {
                    if old != n {
                        self.notices.push(ScanNotice {
                            line_no: Some(line_no),
                            kind: NoticeKind::MetadataConflict {
                                field: "sdk_version".into(),
                                kept: n.to_string(),
                                dropped: old.to_string(),
                            },
                        });
                    }
                }
                self.meta.sdk_version = Some(n);
                return;
            }
        }
        if let Some(v) = match_fingerprint(line) {
            let val = String::from_utf8_lossy(v).into_owned();
            // 旧 BH 语义（bugreportutils.go buildFingerprintRE 注释）：
            // 只取第一处——后续实例可能错误，忽略之。
            if let Some(ref old) = self.meta.build_fingerprint {
                if *old != val {
                    self.notices.push(ScanNotice {
                        line_no: Some(line_no),
                        kind: NoticeKind::MetadataConflict {
                            field: "build_fingerprint".into(),
                            kept: old.clone(),
                            dropped: val.clone(),
                        },
                    });
                }
                return;
            }
            self.meta.build_fingerprint = Some(val);
            return;
        }
        if let Some(v) = match_bracket_value(line, b"[ro.product.model]:") {
            let val = String::from_utf8_lossy(v).into_owned();
            if let Some(ref old) = self.meta.model_name {
                if *old != val {
                    self.notices.push(ScanNotice {
                        line_no: Some(line_no),
                        kind: NoticeKind::MetadataConflict {
                            field: "model_name".into(),
                            kept: val.clone(),
                            dropped: old.clone(),
                        },
                    });
                }
            }
            self.meta.model_name = Some(val);
            return;
        }
        if line.starts_with(b"[persist.sys.timezone]:") {
            if let Some(v) = match_bracket_value(line, b"[persist.sys.timezone]:") {
                let val = String::from_utf8_lossy(v).into_owned();
                if let Some(ref old) = self.meta.timezone {
                    if *old != val {
                        self.notices.push(ScanNotice {
                            line_no: Some(line_no),
                            kind: NoticeKind::MetadataConflict {
                                field: "timezone".into(),
                                kept: val.clone(),
                                dropped: old.clone(),
                            },
                        });
                    }
                }
                self.meta.timezone = Some(val);
                return;
            }
        }
        if self.pending_ts.is_none()
            && self.meta.dumpstate_utc_us.is_none()
            && find(line, b"== dumpstate:").is_some()
        {
            match match_dumpstate(line) {
                Some(ts) => self.pending_ts = Some((line_no, ts)),
                None => {
                    // R3-11：dumpstate 行存在但时间戳畸形/截断，不得静默丢弃
                    if self.pending_invalid_ts.is_none() {
                        self.pending_invalid_ts = Some((line_no, ()));
                    }
                }
            }
        }
    }

    /// 解析 pending dumpstate 时间（时区行可能在其后出现，故延迟到此）。
    ///
    /// R3-11：非法日期（如 2015-02-31、时分秒越界）产生专用
    /// `InvalidDumpstateTime` notice 并保留行号，不静默变缺失；
    /// 畸形/截断时间戳同样 notice。时区问题仍由 TimezoneUnresolved /
    /// TimezoneMissingDefaultUtc 表达，两类告警可隔离。
    fn resolve_pending(&mut self) {
        if let Some((line_no, ())) = self.pending_invalid_ts.take() {
            self.notices.push(ScanNotice {
                line_no: Some(line_no),
                kind: NoticeKind::InvalidDumpstateTime {
                    detail: "malformed or truncated timestamp".to_string(),
                },
            });
        }
        let Some((line_no, ts)) = self.pending_ts.take() else {
            return;
        };
        // 日期合法性门禁：先按 UTC 偏移 0 校验历法字段，非法日期直接给专用
        // notice，避免被误报为时区问题（有效时区反例可隔离两类告警）。
        if wall_time_to_unix_us(
            ts.year, ts.month, ts.day, ts.hour, ts.minute, ts.second, 0, 0,
        )
        .is_err()
        {
            self.meta.dumpstate_utc_us = None;
            self.meta.dumpstate_quality = TimeQuality::Unresolved;
            self.notices.push(ScanNotice {
                line_no: Some(line_no),
                kind: NoticeKind::InvalidDumpstateTime {
                    detail: format!(
                        "wall time out of range: {:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                        ts.year, ts.month, ts.day, ts.hour, ts.minute, ts.second
                    ),
                },
            });
            return;
        }
        let (offset_secs, quality, notice) = match self.meta.timezone.as_deref() {
            None => (
                0,
                TimeQuality::Estimated,
                Some(NoticeKind::TimezoneMissingDefaultUtc),
            ),
            Some(tzname) => match resolve_tz_offset(tzname, &ts) {
                Ok(off) => (off, TimeQuality::Exact, None),
                Err(detail) => (
                    0,
                    TimeQuality::Unresolved,
                    Some(NoticeKind::TimezoneUnresolved { detail }),
                ),
            },
        };
        match wall_time_to_unix_us(
            ts.year,
            ts.month,
            ts.day,
            ts.hour,
            ts.minute,
            ts.second,
            0,
            offset_secs,
        ) {
            Ok(us) => {
                self.meta.dumpstate_utc_us = Some(us);
                self.meta.dumpstate_quality = quality;
            }
            Err(_) => {
                self.meta.dumpstate_utc_us = None;
                self.meta.dumpstate_quality = TimeQuality::Unresolved;
                self.notices.push(ScanNotice {
                    line_no: Some(line_no),
                    kind: NoticeKind::InvalidDumpstateTime {
                        detail: "wall time out of range after timezone offset".to_string(),
                    },
                });
            }
        }
        if let Some(kind) = notice {
            self.notices.push(ScanNotice {
                line_no: Some(line_no),
                kind,
            });
        }
    }

    /// 结束收集，返回元数据、特征与统一收尾的告警统计。
    pub fn finish(mut self) -> (BugReportMeta, BugReportFeatures, NoticeTotals) {
        self.resolve_pending();
        (self.meta, self.features, self.notices.finish())
    }
}

/// 解析时区名在给定墙上时间的 UTC 偏移（秒，东为正）。
/// DST 歧义或不存在的本地时间返回 Err（保持缺失，不猜测）。
pub fn resolve_tz_offset(tzname: &str, ts: &ParsedWallTime) -> Result<i32, String> {
    use chrono::offset::LocalResult;
    use chrono::{NaiveDate, Offset, TimeZone};
    use chrono_tz::Tz;
    use std::str::FromStr;

    let tz = Tz::from_str(tzname).map_err(|_| format!("unknown timezone name: {tzname}"))?;
    let ndt = NaiveDate::from_ymd_opt(ts.year as i32, ts.month, ts.day)
        .and_then(|d| d.and_hms_opt(ts.hour, ts.minute, ts.second))
        .ok_or_else(|| "invalid wall time".to_string())?;
    match tz.offset_from_local_datetime(&ndt) {
        LocalResult::Single(off) => Ok(off.fix().local_minus_utc()),
        LocalResult::Ambiguous(_, _) => Err(format!("ambiguous local time in {tzname}")),
        LocalResult::None => Err(format!("nonexistent local time in {tzname}")),
    }
}

// ---- 行模式匹配（对应 bugreportutils.go 各正则，按字节手写） ----

/// `Build\s+fingerprint:\s+'(?P<build>\S+)'`（R-09：灵活空白，对齐旧 BH 正则）。
/// 特征识别与字段解析共用此 matcher（R3-07），保证灵活空白输入不被
/// 误判为缺 fingerprint。
pub fn match_fingerprint(line: &[u8]) -> Option<&[u8]> {
    // 找 "Build" + 空白+ + "fingerprint:"
    let pos = find(line, b"Build")?;
    let after = &line[pos + 5..];
    let ws = after
        .iter()
        .take_while(|b| **b == b' ' || **b == b'\t')
        .count();
    if ws == 0 {
        return None;
    }
    let after = &after[ws..];
    if !after.starts_with(b"fingerprint:") {
        return None;
    }
    let colon_end = 12; // "fingerprint:".len()
    extract_quoted(&after[colon_end..])
}

/// 从 `rest` 中提取 `\s+'(\S+)'` 形式的引号内容。
fn extract_quoted(rest: &[u8]) -> Option<&[u8]> {
    let mut i = 0;
    while i < rest.len() && (rest[i] == b' ' || rest[i] == b'\t') {
        i += 1;
    }
    if i < rest.len() && rest[i] == b'\'' {
        let content_start = i + 1;
        if let Some(end) = find(&rest[content_start..], b"'") {
            let content = &rest[content_start..content_start + end];
            if !content.is_empty() && !content.contains(&b' ') {
                return Some(content);
            }
        }
    }
    None
}

/// `DeviceID: <digits>`（marker 后拼接；digits 由调用方校验）。
fn match_after<'a>(line: &'a [u8], marker: &[u8]) -> Option<&'a [u8]> {
    let rel = find(line, marker)?;
    Some(&line[rel + marker.len()..])
}

/// `[key]:  [value]`（`\s+\[` ... `]`，value 取到最后一个 `]` 之前，对齐贪婪 `.*`）。
fn match_bracket_value<'a>(line: &'a [u8], marker: &[u8]) -> Option<&'a [u8]> {
    let rel = find(line, marker)?;
    let after = &line[rel + marker.len()..];
    let ws = after
        .iter()
        .take_while(|b| **b == b' ' || **b == b'\t')
        .count();
    if ws == 0 {
        return None;
    }
    let after = &after[ws..];
    if !after.starts_with(b"[") {
        return None;
    }
    let end = find_last(after, b"]")?;
    if end <= 1 {
        return None;
    }
    Some(&after[1..end])
}

/// `==\sdumpstate:\s(?P<timestamp>\d+-\d+-\d+\s\d+:\d+:\d+)`
fn match_dumpstate(line: &[u8]) -> Option<ParsedWallTime> {
    let rel = find(line, b"== dumpstate:")?;
    let rest = &line[rel + 13..];
    let ws = rest.iter().take_while(|b| **b == b' ').count();
    if ws == 0 {
        return None;
    }
    parse_ts_layout(&rest[ws..])
}

/// `2006-01-02 15:04:05` 布局（bugreportutils.go TimeLayout）。
pub fn parse_ts_layout(bytes: &[u8]) -> Option<ParsedWallTime> {
    if bytes.len() < 19 {
        return None;
    }
    let b = bytes;
    if b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |s: &[u8]| -> Option<u32> { std::str::from_utf8(s).ok()?.parse::<u32>().ok() };
    let year = std::str::from_utf8(&b[0..4]).ok()?.parse::<i64>().ok()?;
    Some(ParsedWallTime {
        year,
        month: num(&b[5..7])?,
        day: num(&b[8..10])?,
        hour: num(&b[11..13])?,
        minute: num(&b[14..16])?,
        second: num(&b[17..19])?,
    })
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn find_last(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(collector: &mut MetaCollector, lines: &[&str]) {
        for (i, l) in lines.iter().enumerate() {
            collector.accept(i as u64 + 1, l.as_bytes());
        }
    }

    #[test]
    fn parses_meta_info() {
        let mut c = MetaCollector::new();
        feed(
            &mut c,
            &[
                "== dumpstate: 2015-05-28 19:50:27",
                "[persist.sys.timezone]: [Asia/Shanghai]",
                "Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'",
                "[ro.build.version.sdk]: [23]",
                "[ro.product.model]: [Nexus 5]",
                "DeviceID: 123456789012345",
                "------ CHECKIN BATTERYSTATS ------",
            ],
        );
        let (meta, features, _) = c.finish();
        assert_eq!(meta.sdk_version, Some(23));
        assert_eq!(meta.model_name.as_deref(), Some("Nexus 5"));
        assert_eq!(meta.device_id.as_deref(), Some("123456789012345"));
        assert!(meta
            .build_fingerprint
            .as_deref()
            .unwrap()
            .starts_with("google/hammerhead"));
        assert_eq!(meta.timezone.as_deref(), Some("Asia/Shanghai"));
        // 2015-05-28 19:50:27 +08:00 == 11:50:27 UTC
        assert_eq!(meta.dumpstate_utc_us, Some(1_432_813_827_000_000));
        assert_eq!(meta.dumpstate_quality, TimeQuality::Exact);
        assert!(features.is_bug_report());
    }

    #[test]
    fn first_fingerprint_wins() {
        // 旧 BH 语义（bugreportutils.go buildFingerprintRE 注释：Only the first
        // instance … is guaranteed to be correct）：fingerprint 取第一处，后续冲突记 notice。
        let mut c = MetaCollector::new();
        feed(
            &mut c,
            &[
                "Build fingerprint: 'first/one'",
                "Build fingerprint: 'second/two'",
            ],
        );
        let (meta, _, notices) = c.finish();
        assert_eq!(meta.build_fingerprint.as_deref(), Some("first/one"));
        assert!(notices.iter().any(|n| matches!(
            &n.kind,
            NoticeKind::MetadataConflict { field, kept, .. }
                if field == "build_fingerprint" && kept == "first/one"
        )));
    }

    #[test]
    fn missing_device_id_stays_missing() {
        // SRC-017 有意修复：不填 "not available"
        let mut c = MetaCollector::new();
        feed(&mut c, &["[ro.build.version.sdk]: [21]"]);
        let (meta, _, _) = c.finish();
        assert_eq!(meta.device_id, None);
    }

    #[test]
    fn missing_timezone_defaults_utc_with_notice() {
        // SRC-006：默认 UTC + 质量标记
        let mut c = MetaCollector::new();
        feed(&mut c, &["== dumpstate: 2015-05-28 19:50:27"]);
        let (meta, _, notices) = c.finish();
        assert_eq!(meta.dumpstate_utc_us, Some(1_432_842_627_000_000));
        assert_eq!(meta.dumpstate_quality, TimeQuality::Estimated);
        assert!(notices
            .iter()
            .any(|n| matches!(n.kind, NoticeKind::TimezoneMissingDefaultUtc)));
    }

    #[test]
    fn tz_line_after_dumpstate_still_applies() {
        let mut c = MetaCollector::new();
        feed(
            &mut c,
            &[
                "== dumpstate: 2015-05-28 19:50:27",
                "[persist.sys.timezone]: [UTC]",
            ],
        );
        let (meta, _, _) = c.finish();
        assert_eq!(meta.dumpstate_utc_us, Some(1_432_842_627_000_000));
        assert_eq!(meta.dumpstate_quality, TimeQuality::Exact);
    }

    #[test]
    fn ts_layout_parsing() {
        let t = parse_ts_layout(b"2015-05-28 19:50:27").unwrap();
        assert_eq!(
            (t.year, t.month, t.day, t.hour, t.minute, t.second),
            (2015, 5, 28, 19, 50, 27)
        );
        assert!(parse_ts_layout(b"2015-05-28T19:50:27").is_none());
    }

    #[test]
    fn fingerprint_flexible_whitespace() {
        // R-09：`Build\s+fingerprint:` 对齐旧 BH 正则
        let mut c = MetaCollector::new();
        feed(&mut c, &["Build   fingerprint: 'a/b/c'"]);
        let (meta, _, _) = c.finish();
        assert_eq!(meta.build_fingerprint.as_deref(), Some("a/b/c"));
    }

    #[test]
    fn last_value_wins_with_conflict_notice() {
        // R-09：最后值优先（兼容旧 BH），值变化时记录冲突
        let mut c = MetaCollector::new();
        feed(&mut c, &["DeviceID: 111", "DeviceID: 222"]);
        let (meta, _, notices) = c.finish();
        assert_eq!(meta.device_id.as_deref(), Some("222"), "最后值优先");
        assert!(notices.iter().any(|n| matches!(
            &n.kind,
            NoticeKind::MetadataConflict { field, .. } if field == "device_id"
        )));
    }

    #[test]
    fn same_value_no_conflict_notice() {
        let mut c = MetaCollector::new();
        feed(&mut c, &["DeviceID: 111", "DeviceID: 111"]);
        let (meta, _, notices) = c.finish();
        assert_eq!(meta.device_id.as_deref(), Some("111"));
        assert!(!notices
            .iter()
            .any(|n| matches!(n.kind, NoticeKind::MetadataConflict { .. })));
    }

    // ── R3-07：matcher 统一反例 ──

    #[test]
    fn feature_uses_flexible_matcher() {
        // 灵活空白仍判定 has_fingerprint（与字段解析同一 matcher）
        let mut c = MetaCollector::new();
        feed(&mut c, &["Build   fingerprint: 'a/b/c'"]);
        let (_, features, _) = c.finish();
        assert!(features.has_fingerprint);
    }

    #[test]
    fn empty_fingerprint_not_a_feature() {
        // 空引号 '' 不算 fingerprint 特征（无引号内容）
        let mut c = MetaCollector::new();
        feed(&mut c, &["Build fingerprint: ''"]);
        let (meta, features, _) = c.finish();
        assert!(!features.has_fingerprint);
        assert_eq!(meta.build_fingerprint, None);
    }

    #[test]
    fn unquoted_fingerprint_not_a_feature() {
        // 缺引号不算 fingerprint 特征（对齐旧 BH 正则 '\S+'）
        let mut c = MetaCollector::new();
        feed(&mut c, &["Build fingerprint: google/hammerhead"]);
        let (meta, features, _) = c.finish();
        assert!(!features.has_fingerprint);
        assert_eq!(meta.build_fingerprint, None);
    }

    #[test]
    fn whitespace_only_fingerprint_not_a_feature() {
        let mut c = MetaCollector::new();
        feed(&mut c, &["Build    fingerprint:    '   '"]);
        let (meta, features, _) = c.finish();
        assert!(!features.has_fingerprint);
        assert_eq!(meta.build_fingerprint, None);
    }

    // ── R3-11：非法 dumpstate 时间可观察 ──

    fn has_invalid_dumpstate_notice(notices: &NoticeTotals) -> bool {
        notices
            .iter()
            .any(|n| matches!(n.kind, NoticeKind::InvalidDumpstateTime { .. }))
    }

    #[test]
    fn invalid_date_feb_31_produces_notice_with_line() {
        // 有效时区 + 非法日期 → InvalidDumpstateTime（与缺时区告警隔离）
        let mut c = MetaCollector::new();
        feed(
            &mut c,
            &[
                "== dumpstate: 2015-02-31 19:50:27",
                "[persist.sys.timezone]: [Asia/Shanghai]",
            ],
        );
        let (meta, _, notices) = c.finish();
        assert_eq!(meta.dumpstate_utc_us, None);
        let notice = notices
            .iter()
            .find(|n| matches!(n.kind, NoticeKind::InvalidDumpstateTime { .. }))
            .expect("非法日期必须产生专用 notice");
        assert_eq!(notice.line_no, Some(1));
        assert!(!notices
            .iter()
            .any(|n| matches!(n.kind, NoticeKind::TimezoneUnresolved { .. })));
    }

    #[test]
    fn out_of_range_time_produces_notice() {
        let mut c = MetaCollector::new();
        feed(&mut c, &["== dumpstate: 2015-05-28 24:00:00"]);
        let (meta, _, notices) = c.finish();
        assert_eq!(meta.dumpstate_utc_us, None);
        assert!(has_invalid_dumpstate_notice(&notices));
    }

    #[test]
    fn truncated_timestamp_produces_notice() {
        // 截断时间：dumpstate 行存在但时间戳不完整
        let mut c = MetaCollector::new();
        feed(&mut c, &["== dumpstate: 2015-05-28 19:50"]);
        let (meta, _, notices) = c.finish();
        assert_eq!(meta.dumpstate_utc_us, None);
        let notice = notices
            .iter()
            .find(|n| matches!(n.kind, NoticeKind::InvalidDumpstateTime { .. }))
            .expect("截断时间必须产生专用 notice");
        assert_eq!(notice.line_no, Some(1));
    }

    #[test]
    fn valid_date_with_timezone_no_invalid_notice() {
        let mut c = MetaCollector::new();
        feed(
            &mut c,
            &[
                "== dumpstate: 2015-05-28 19:50:27",
                "[persist.sys.timezone]: [Asia/Shanghai]",
            ],
        );
        let (meta, _, notices) = c.finish();
        assert_eq!(meta.dumpstate_utc_us, Some(1_432_813_827_000_000));
        assert!(!has_invalid_dumpstate_notice(&notices));
    }

    #[test]
    fn missing_timezone_is_not_invalid_date_notice() {
        // 缺时区告警与非法日期告警隔离
        let mut c = MetaCollector::new();
        feed(&mut c, &["== dumpstate: 2015-05-28 19:50:27"]);
        let (_, _, notices) = c.finish();
        assert!(notices
            .iter()
            .any(|n| matches!(n.kind, NoticeKind::TimezoneMissingDefaultUtc)));
        assert!(!has_invalid_dumpstate_notice(&notices));
    }
}
