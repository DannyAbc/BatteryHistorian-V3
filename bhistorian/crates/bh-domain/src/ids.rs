//! 确定性 ID 类型（设计 4.6）。
//!
//! - `source_id` 以来源内容哈希为主，路径只作展示和定位；
//! - `record_id` 使用版本化 ID 算法，对来源、原始位置、记录类别和稳定语义字段做域分离哈希；
//! - 哈希算法、截断长度和规范序列化必须固定，碰撞必须有检测策略。
//!
//! M0 决议（原实施文档 §8 未决问题）：
//! - 哈希算法：SHA-256；
//! - 截断长度：不截断（完整 32 字节），消除截断碰撞面；展示可用十六进制全量；
//! - 规范序列化：域分离前缀 + u64 大端长度前缀字段（见 bh-provenance::derive）。
//!
//! 若后续变更，必须升 ID 算法版本（v1 -> v2），不得静默改变同一证据的身份。

/// 32 字节内容寻址 ID。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id32(pub [u8; 32]);

impl Id32 {
    pub fn to_hex(&self) -> String {
        let mut s = String::with_capacity(64);
        for b in &self.0 {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        if s.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for i in 0..32 {
            out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Self(out))
    }
}

impl core::fmt::Display for Id32 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// 来源 ID（来源内容哈希为主）。
pub type SourceId = Id32;

/// 记录 ID（域分离哈希）。
pub type RecordId = Id32;

/// 标准记录类别（设计 4.4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RecordKind {
    Interval,
    Sample,
    Aggregate,
    Entity,
    Annotation,
}

impl RecordKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            RecordKind::Interval => "interval",
            RecordKind::Sample => "sample",
            RecordKind::Aggregate => "aggregate",
            RecordKind::Entity => "entity",
            RecordKind::Annotation => "annotation",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let id = Id32([0xab; 32]);
        let hex = id.to_hex();
        assert_eq!(hex.len(), 64);
        assert_eq!(Id32::from_hex(&hex), Some(id));
        assert_eq!(Id32::from_hex("zz"), None);
        assert_eq!(Id32::from_hex(&hex[..63]), None);
    }

    #[test]
    fn record_kind_ordering_is_stable() {
        // 规范排序依赖枚举顺序稳定
        assert!(RecordKind::Interval < RecordKind::Sample);
        assert!(RecordKind::Sample < RecordKind::Aggregate);
        assert!(RecordKind::Aggregate < RecordKind::Entity);
        assert!(RecordKind::Entity < RecordKind::Annotation);
    }
}
