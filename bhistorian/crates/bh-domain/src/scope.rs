//! 统计范围（设计 4.4：AggregationScope）。
//!
//! 至少表达 since-reset、since-charged、since-unplugged、自定义范围及对应起止锚点。
//! 不同统计范围的值不得直接做差或相加。
//!
//! R-06 修复：`scope_key` 包含两端锚点的 presence、clock、segment、时间值和 quality，
//! 避免同名不同窗口的范围碰撞。构造时验证 custom 标签非空和锚点不变量。

use crate::time::{Clock, SegmentId, TimePoint, TimeQuality};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AggregationScopeKind {
    /// since-reset。
    SinceReset,
    /// since-charged（旧 BH `l` 类别，唯一可靠值）。
    SinceCharged,
    /// since-unplugged（旧 BH `u` 类别，已废弃但保留语义）。
    SinceUnplugged,
    /// 自定义范围。
    Custom,
}

/// 范围构造/验证错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeError {
    /// 自定义标签缺失、为空或纯空白。
    EmptyCustomLabel,
    /// 非 custom 范围不得携带标签。
    UnexpectedCustomLabel,
    /// 非 custom 范围不得携带锚点（M0：用 custom 表达窗口）。
    UnexpectedAnchorsForNonCustom,
    /// 起止锚点时间域不同。
    AnchorClockMismatch { start: Clock, end: Clock },
    /// 起止锚点 segment 不同。
    AnchorSegmentMismatch { start: SegmentId, end: SegmentId },
    /// 起锚点晚于止锚点。
    AnchorReversed { start_us: i64, end_us: i64 },
}

impl core::fmt::Display for ScopeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ScopeError::EmptyCustomLabel => write!(f, "custom scope label must not be empty"),
            ScopeError::UnexpectedCustomLabel => {
                write!(f, "non-custom scope must not carry a label")
            }
            ScopeError::UnexpectedAnchorsForNonCustom => {
                write!(f, "non-custom scope must not carry anchors (use custom)")
            }
            ScopeError::AnchorClockMismatch { start, end } => {
                write!(f, "anchor clock mismatch: {start:?} vs {end:?}")
            }
            ScopeError::AnchorSegmentMismatch { start, end } => {
                write!(f, "anchor segment mismatch: {start:?} vs {end:?}")
            }
            ScopeError::AnchorReversed { start_us, end_us } => {
                write!(f, "anchor reversed: start={start_us} > end={end_us}")
            }
        }
    }
}

/// 聚合统计范围。
///
/// R2-08（2026-11-04）：字段私有化，统一经受验构造（`try_new`/`try_custom`/
/// `custom`/since-* 构造器），不保留公开构造旁路。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggregationScope {
    kind: AggregationScopeKind,
    /// 自定义范围的稳定标签（kind == Custom 时必填且非空）。
    label: Option<String>,
    /// 范围起锚点（可缺失：缺失保持缺失，不填 0）。
    start_anchor: Option<TimePoint>,
    /// 范围止锚点。
    end_anchor: Option<TimePoint>,
}

impl AggregationScope {
    /// 只读访问（R2-08：字段私有化）。
    pub fn kind(&self) -> AggregationScopeKind {
        self.kind
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub fn start_anchor(&self) -> Option<TimePoint> {
        self.start_anchor
    }

    pub fn end_anchor(&self) -> Option<TimePoint> {
        self.end_anchor
    }

    /// 统一受验构造（R2-08）：**不过滤、不修正输入**——空白标签直接拒绝，
    /// 不得静默滤成 None；非 custom 携带 label/anchors 拒绝；锚点不变量全量验证。
    pub fn try_new(
        kind: AggregationScopeKind,
        label: Option<String>,
        start_anchor: Option<TimePoint>,
        end_anchor: Option<TimePoint>,
    ) -> Result<Self, ScopeError> {
        match kind {
            AggregationScopeKind::Custom => {
                let label = label.ok_or(ScopeError::EmptyCustomLabel)?;
                if label.trim().is_empty() {
                    return Err(ScopeError::EmptyCustomLabel);
                }
                Self::validate_anchors(&start_anchor, &end_anchor)?;
                Ok(Self {
                    kind,
                    label: Some(label),
                    start_anchor,
                    end_anchor,
                })
            }
            _ => {
                if label.is_some() {
                    return Err(ScopeError::UnexpectedCustomLabel);
                }
                if start_anchor.is_some() || end_anchor.is_some() {
                    return Err(ScopeError::UnexpectedAnchorsForNonCustom);
                }
                Ok(Self {
                    kind,
                    label: None,
                    start_anchor: None,
                    end_anchor: None,
                })
            }
        }
    }

    /// 统一领域校验（防御性复核不变量；受验构造产出的状态恒通过）。
    pub fn validate(&self) -> Result<(), ScopeError> {
        match self.kind {
            AggregationScopeKind::Custom => match &self.label {
                Some(l) if !l.trim().is_empty() => {}
                _ => return Err(ScopeError::EmptyCustomLabel),
            },
            _ => {
                if self.label.is_some() {
                    return Err(ScopeError::UnexpectedCustomLabel);
                }
                if self.start_anchor.is_some() || self.end_anchor.is_some() {
                    return Err(ScopeError::UnexpectedAnchorsForNonCustom);
                }
            }
        }
        Self::validate_anchors(&self.start_anchor, &self.end_anchor)
    }

    pub fn since_reset() -> Self {
        Self {
            kind: AggregationScopeKind::SinceReset,
            label: None,
            start_anchor: None,
            end_anchor: None,
        }
    }

    pub fn since_charged() -> Self {
        Self {
            kind: AggregationScopeKind::SinceCharged,
            label: None,
            start_anchor: None,
            end_anchor: None,
        }
    }

    pub fn since_unplugged() -> Self {
        Self {
            kind: AggregationScopeKind::SinceUnplugged,
            label: None,
            start_anchor: None,
            end_anchor: None,
        }
    }

    /// 构造自定义范围（无锚点）。标签必须非空。
    ///
    /// R3-10：返回 `Result`，空标签是数据错误而非编程错误；
    /// 不可信输入路径一律使用 `try_custom`。
    pub fn custom(label: impl Into<String>) -> Result<Self, ScopeError> {
        Self::try_custom(label, None, None)
    }

    /// 构造自定义范围（可带锚点），验证标签和锚点不变量。
    pub fn try_custom(
        label: impl Into<String>,
        start_anchor: Option<TimePoint>,
        end_anchor: Option<TimePoint>,
    ) -> Result<Self, ScopeError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(ScopeError::EmptyCustomLabel);
        }
        Self::validate_anchors(&start_anchor, &end_anchor)?;
        Ok(Self {
            kind: AggregationScopeKind::Custom,
            label: Some(label),
            start_anchor,
            end_anchor,
        })
    }

    /// 验证锚点不变量：若两端均存在，要求同 clock、同 segment、start <= end。
    fn validate_anchors(
        start: &Option<TimePoint>,
        end: &Option<TimePoint>,
    ) -> Result<(), ScopeError> {
        if let (Some(s), Some(e)) = (start, end) {
            if s.clock != e.clock {
                return Err(ScopeError::AnchorClockMismatch {
                    start: s.clock,
                    end: e.clock,
                });
            }
            if s.segment_id != e.segment_id {
                return Err(ScopeError::AnchorSegmentMismatch {
                    start: s.segment_id,
                    end: e.segment_id,
                });
            }
            if s.value_us > e.value_us {
                return Err(ScopeError::AnchorReversed {
                    start_us: s.value_us,
                    end_us: e.value_us,
                });
            }
        }
        Ok(())
    }

    /// 结构化范围兼容性判断（R-06：不依赖字符串 key）。
    ///
    /// 两个范围兼容当且仅当 kind、label、两端锚点（clock、segment、value_us、quality）完全相同。
    pub fn is_compatible_with(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.label == other.label
            && anchor_signature(&self.start_anchor) == anchor_signature(&other.start_anchor)
            && anchor_signature(&self.end_anchor) == anchor_signature(&other.end_anchor)
    }

    /// 规范排序 / record_id 用范围键。
    ///
    /// 格式：`sv1|<kind_code>|<label_escaped>|<start_anchor>|<end_anchor>`
    /// - kind_code: `r`=SinceReset, `c`=SinceCharged, `u`=SinceUnplugged, `x`=Custom
    /// - label_escaped: `\` → `\\`, `|` → `\|`; 缺失为 `~`
    /// - anchor: 缺失为 `~`; 存在为 `<clock>.<segment>.<value_us>.<quality>`
    ///   clock: `W`/`E`/`U`/`K`; quality: `x`/`a`/`e`/`u`
    pub fn scope_key(&self) -> String {
        let kind_code = match self.kind {
            AggregationScopeKind::SinceReset => 'r',
            AggregationScopeKind::SinceCharged => 'c',
            AggregationScopeKind::SinceUnplugged => 'u',
            AggregationScopeKind::Custom => 'x',
        };
        let label = match &self.label {
            Some(l) => escape_key_component(l),
            None => "~".to_string(),
        };
        let start = encode_anchor(&self.start_anchor);
        let end = encode_anchor(&self.end_anchor);
        format!("sv1|{kind_code}|{label}|{start}|{end}")
    }
}

/// 锚点签名：用于结构化比较（不含 quality 时也可用）。
fn anchor_signature(a: &Option<TimePoint>) -> Option<(Clock, SegmentId, i64, TimeQuality)> {
    a.map(|tp| (tp.clock, tp.segment_id, tp.value_us, tp.quality))
}

/// 编码锚点为 scope_key 片段。
fn encode_anchor(a: &Option<TimePoint>) -> String {
    match a {
        None => "~".to_string(),
        Some(tp) => {
            let clock_code = match tp.clock {
                Clock::WallClock => 'W',
                Clock::ElapsedRealtime => 'E',
                Clock::Uptime => 'U',
                Clock::KernelMonotonic => 'K',
            };
            let quality_code = match tp.quality {
                TimeQuality::Exact => 'x',
                TimeQuality::Anchored => 'a',
                TimeQuality::Estimated => 'e',
                TimeQuality::Unresolved => 'u',
            };
            format!(
                "{}.{}.{}.{}",
                clock_code, tp.segment_id.0, tp.value_us, quality_code
            )
        }
    }
}

/// 转义 scope_key 中的标签分量：`\` → `\\`, `|` → `\|`。
fn escape_key_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '|' => out.push_str("\\|"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tp(clock: Clock, seg: u32, us: i64) -> TimePoint {
        TimePoint::new(clock, us, SegmentId(seg), TimeQuality::Exact)
    }

    #[test]
    fn scope_keys_are_distinct() {
        let keys: Vec<String> = [
            AggregationScope::since_charged(),
            AggregationScope::since_reset(),
            AggregationScope::custom("window-a").unwrap(),
        ]
        .iter()
        .map(|s| s.scope_key())
        .collect();
        assert_eq!(
            keys,
            vec!["sv1|c|~|~|~", "sv1|r|~|~|~", "sv1|x|window-a|~|~"]
        );
    }

    /// D3-F=1（2026-11-05 冻结）固定向量：`sv1` 版本、kind 码、标签转义与
    /// 锚点（clock/segment/value_us/quality）编码。推导记录见
    /// `target/d3-freeze-v1-2026-11-05/vectors.log`。
    #[test]
    fn scope_key_v1_frozen_vectors() {
        assert_eq!(AggregationScope::since_charged().scope_key(), "sv1|c|~|~|~");
        // 标签同时含 '|' 与 '\'：'|' 转义为 \|，'\' 转义为 \\
        let escaped = AggregationScope::custom("a|b\\c").unwrap();
        assert_eq!(escaped.scope_key(), "sv1|x|a\\|b\\\\c|~|~");
        // 带锚点：WallClock + Exact，segment 1，两端 value_us 1000/2000
        let anchored = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 1000)),
            Some(tp(Clock::WallClock, 1, 2000)),
        )
        .unwrap();
        assert_eq!(anchored.scope_key(), "sv1|x|win|W.1.1000.x|W.1.2000.x");
    }

    #[test]
    fn same_label_different_window_different_key() {
        let a = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 1000)),
            Some(tp(Clock::WallClock, 1, 2000)),
        )
        .unwrap();
        let b = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 1000)),
            Some(tp(Clock::WallClock, 1, 3000)),
        )
        .unwrap();
        assert_ne!(a.scope_key(), b.scope_key());
        assert!(!a.is_compatible_with(&b));
    }

    #[test]
    fn same_window_different_clock_different_key() {
        let a = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 1000)),
            Some(tp(Clock::WallClock, 1, 2000)),
        )
        .unwrap();
        let b = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::ElapsedRealtime, 1, 1000)),
            Some(tp(Clock::ElapsedRealtime, 1, 2000)),
        )
        .unwrap();
        assert_ne!(a.scope_key(), b.scope_key());
        assert!(!a.is_compatible_with(&b));
    }

    #[test]
    fn same_window_different_segment_different_key() {
        let a = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 1000)),
            Some(tp(Clock::WallClock, 1, 2000)),
        )
        .unwrap();
        let b = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 2, 1000)),
            Some(tp(Clock::WallClock, 2, 2000)),
        )
        .unwrap();
        assert_ne!(a.scope_key(), b.scope_key());
        assert!(!a.is_compatible_with(&b));
    }

    #[test]
    fn missing_anchor_differs_from_present() {
        let a =
            AggregationScope::try_custom("win", None, Some(tp(Clock::WallClock, 1, 2000))).unwrap();
        let b = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 1000)),
            Some(tp(Clock::WallClock, 1, 2000)),
        )
        .unwrap();
        assert_ne!(a.scope_key(), b.scope_key());
        assert!(!a.is_compatible_with(&b));
    }

    #[test]
    fn quality_affects_key() {
        let a = AggregationScope::try_custom(
            "win",
            Some(TimePoint::new(
                Clock::WallClock,
                100,
                SegmentId(1),
                TimeQuality::Exact,
            )),
            None,
        )
        .unwrap();
        let b = AggregationScope::try_custom(
            "win",
            Some(TimePoint::new(
                Clock::WallClock,
                100,
                SegmentId(1),
                TimeQuality::Estimated,
            )),
            None,
        )
        .unwrap();
        assert_ne!(a.scope_key(), b.scope_key());
    }

    #[test]
    fn empty_label_rejected() {
        assert_eq!(
            AggregationScope::try_custom("", None, None),
            Err(ScopeError::EmptyCustomLabel)
        );
        assert_eq!(
            AggregationScope::try_custom("   ", None, None),
            Err(ScopeError::EmptyCustomLabel)
        );
    }

    #[test]
    fn custom_rejects_empty_label() {
        // R3-10：custom 返回 Result，不再 panic
        assert_eq!(
            AggregationScope::custom(""),
            Err(ScopeError::EmptyCustomLabel)
        );
    }

    #[test]
    fn anchor_clock_mismatch_rejected() {
        let r = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 100)),
            Some(tp(Clock::Uptime, 1, 200)),
        );
        assert!(matches!(r, Err(ScopeError::AnchorClockMismatch { .. })));
    }

    #[test]
    fn anchor_segment_mismatch_rejected() {
        let r = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 100)),
            Some(tp(Clock::WallClock, 2, 200)),
        );
        assert!(matches!(r, Err(ScopeError::AnchorSegmentMismatch { .. })));
    }

    #[test]
    fn anchor_reversed_rejected() {
        let r = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 500)),
            Some(tp(Clock::WallClock, 1, 200)),
        );
        assert!(matches!(r, Err(ScopeError::AnchorReversed { .. })));
    }

    #[test]
    fn label_escaping_is_injective() {
        let a = AggregationScope::custom("a|b").unwrap();
        let b = AggregationScope::custom("a\\|b").unwrap();
        assert_ne!(a.scope_key(), b.scope_key());
    }

    #[test]
    fn same_scope_compatible() {
        let a = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 100)),
            Some(tp(Clock::WallClock, 1, 200)),
        )
        .unwrap();
        let b = AggregationScope::try_custom(
            "win",
            Some(tp(Clock::WallClock, 1, 100)),
            Some(tp(Clock::WallClock, 1, 200)),
        )
        .unwrap();
        assert!(a.is_compatible_with(&b));
        assert_eq!(a.scope_key(), b.scope_key());
    }

    #[test]
    fn kind_affects_key() {
        let a = AggregationScope::since_charged();
        let b = AggregationScope::since_reset();
        assert_ne!(a.scope_key(), b.scope_key());
    }

    // ── R2-08：统一受验构造与领域校验边界 ──

    #[test]
    fn try_new_rejects_non_custom_with_label() {
        let r = AggregationScope::try_new(
            AggregationScopeKind::SinceCharged,
            Some("oops".into()),
            None,
            None,
        );
        assert_eq!(r, Err(ScopeError::UnexpectedCustomLabel));
    }

    #[test]
    fn try_new_rejects_non_custom_with_anchors() {
        let r = AggregationScope::try_new(
            AggregationScopeKind::SinceReset,
            None,
            Some(tp(Clock::WallClock, 1, 100)),
            None,
        );
        assert_eq!(r, Err(ScopeError::UnexpectedAnchorsForNonCustom));
    }

    #[test]
    fn try_new_rejects_custom_without_or_blank_label() {
        // 不静默过滤：缺失/空/纯空白标签一律拒绝（而非滤成 None）
        assert_eq!(
            AggregationScope::try_new(AggregationScopeKind::Custom, None, None, None),
            Err(ScopeError::EmptyCustomLabel)
        );
        assert_eq!(
            AggregationScope::try_new(AggregationScopeKind::Custom, Some("   ".into()), None, None),
            Err(ScopeError::EmptyCustomLabel)
        );
        assert_eq!(
            AggregationScope::try_new(AggregationScopeKind::Custom, Some("".into()), None, None),
            Err(ScopeError::EmptyCustomLabel)
        );
    }

    #[test]
    fn try_new_validates_anchor_invariants() {
        let r = AggregationScope::try_new(
            AggregationScopeKind::Custom,
            Some("win".into()),
            Some(tp(Clock::WallClock, 1, 500)),
            Some(tp(Clock::WallClock, 1, 200)),
        );
        assert!(matches!(r, Err(ScopeError::AnchorReversed { .. })));
    }

    #[test]
    fn validate_passes_for_constructed_states() {
        for s in [
            AggregationScope::since_charged(),
            AggregationScope::since_reset(),
            AggregationScope::since_unplugged(),
            AggregationScope::custom("win").unwrap(),
            AggregationScope::try_custom(
                "win",
                Some(tp(Clock::WallClock, 1, 100)),
                Some(tp(Clock::WallClock, 1, 200)),
            )
            .unwrap(),
        ] {
            assert!(s.validate().is_ok());
        }
        // getters 与构造一致
        let s = AggregationScope::custom("win").unwrap();
        assert_eq!(s.kind(), AggregationScopeKind::Custom);
        assert_eq!(s.label(), Some("win"));
        assert!(s.start_anchor().is_none() && s.end_anchor().is_none());
    }
}
