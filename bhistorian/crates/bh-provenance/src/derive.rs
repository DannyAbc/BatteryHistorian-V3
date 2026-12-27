//! record_id 版本化派生（设计 4.6）。
//!
//! 算法 v1：SHA-256 域分离哈希，字段为 u64 大端长度前缀序列：
//!
//! ```text
//! H("bh-record-id/v1"
//!   || lp(source_id_bytes)
//!   || lp(entry_name)
//!   || lp(position)          // "offset:<n>" 或 "line:<n>" 或 ""
//!   || lp(record_kind)
//!   || lp(entity_key)
//!   || lp(metric_name)
//!   || lp(scope_key)
//!   || for (k, v) in semantic_sorted: lp(k) || lp(v))
//! ```
//!
//! `lp(x)` = x.len() u64 BE || x。语义字段按 key 排序后参与哈希，
//! 适配器版本不参与（适配器版本属于 provenance，不改变同一证据的身份）。

use bh_domain::ids::{Id32, RecordId, RecordKind, SourceId};
use sha2::{Digest, Sha256};

/// record_id 输入。语义字段为 (key, value) 对。
#[derive(Debug, Clone)]
pub struct RecordIdInputs<'a> {
    pub source_id: &'a SourceId,
    pub entry_name: Option<&'a str>,
    /// 原始位置：解压后字节偏移与行号（可缺省）。
    pub byte_offset: Option<u64>,
    pub line_no: Option<u64>,
    pub record_kind: RecordKind,
    pub entity_key: &'a str,
    pub metric_name: &'a str,
    pub scope_key: &'a str,
    /// 稳定语义字段（不含展示字段、不含适配器版本）。
    pub semantic: &'a [(&'a str, &'a str)],
}

fn lp(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    out.extend_from_slice(bytes);
}

/// 派生 record_id（算法 v1）。
pub fn record_id_v1(inputs: &RecordIdInputs<'_>) -> RecordId {
    let mut buf = Vec::with_capacity(256);
    buf.extend_from_slice(b"bh-record-id/v1");
    lp(&mut buf, &inputs.source_id.0);
    lp(&mut buf, inputs.entry_name.unwrap_or("").as_bytes());
    let position = match (inputs.byte_offset, inputs.line_no) {
        (Some(off), Some(line)) => format!("offset:{off};line:{line}"),
        (Some(off), None) => format!("offset:{off}"),
        (None, Some(line)) => format!("line:{line}"),
        (None, None) => String::new(),
    };
    lp(&mut buf, position.as_bytes());
    lp(&mut buf, inputs.record_kind.as_str().as_bytes());
    lp(&mut buf, inputs.entity_key.as_bytes());
    lp(&mut buf, inputs.metric_name.as_bytes());
    lp(&mut buf, inputs.scope_key.as_bytes());
    let mut semantic: Vec<_> = inputs.semantic.to_vec();
    semantic.sort_unstable();
    for (k, v) in semantic {
        lp(&mut buf, k.as_bytes());
        lp(&mut buf, v.as_bytes());
    }
    let digest = Sha256::digest(&buf);
    Id32(digest.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base<'a>(sid: &'a SourceId) -> RecordIdInputs<'a> {
        RecordIdInputs {
            source_id: sid,
            entry_name: Some("main.txt"),
            byte_offset: Some(100),
            line_no: Some(10),
            record_kind: RecordKind::Interval,
            entity_key: "package|com.example|0",
            metric_name: "screen.on",
            scope_key: "since_charged",
            semantic: &[("start_us", "1000"), ("end_us", "2000")],
        }
    }

    #[test]
    fn deterministic() {
        let sid = Id32([9; 32]);
        assert_eq!(record_id_v1(&base(&sid)), record_id_v1(&base(&sid)));
    }

    #[test]
    fn sensitive_to_identity_inputs() {
        let sid = Id32([9; 32]);
        let id = record_id_v1(&base(&sid));

        let mut x = base(&sid);
        x.record_kind = RecordKind::Sample;
        assert_ne!(record_id_v1(&x), id);

        let mut x = base(&sid);
        x.line_no = Some(11);
        assert_ne!(record_id_v1(&x), id);

        let mut x = base(&sid);
        x.metric_name = "screen.off";
        assert_ne!(record_id_v1(&x), id);

        let mut x = base(&sid);
        x.semantic = &[("start_us", "1000"), ("end_us", "2001")];
        assert_ne!(record_id_v1(&x), id);
    }

    #[test]
    fn semantic_field_order_does_not_matter() {
        let sid = Id32([9; 32]);
        let mut a = base(&sid);
        a.semantic = &[("b", "2"), ("a", "1")];
        let mut b = base(&sid);
        b.semantic = &[("a", "1"), ("b", "2")];
        assert_eq!(record_id_v1(&a), record_id_v1(&b));
    }

    #[test]
    fn domain_separation_between_kinds_of_fields() {
        // 长度前缀防止拼接歧义：("ab","c") 与 ("a","bc") 不同
        let sid = Id32([9; 32]);
        let mut a = base(&sid);
        a.semantic = &[("ab", "c")];
        let mut b = base(&sid);
        b.semantic = &[("a", "bc")];
        assert_ne!(record_id_v1(&a), record_id_v1(&b));
    }

    /// D3-F=1（2026-11-05 冻结）固定向量：position 四态。
    ///
    /// 向量由独立 Python hashlib 按本模块公开算法计算，不能用 Rust 自身输出
    /// 回填；输入、脚本与结果见
    /// `target/d3-freeze-v1-2026-11-05/{vectors.py,vectors.log}`。
    #[test]
    fn record_id_v1_frozen_vectors() {
        let sid = Id32([9; 32]);
        let cases: [(Option<u64>, Option<u64>, &str); 4] = [
            (
                Some(100),
                Some(10),
                "8dde2ed216adfa6b7f6927e2209ee81fb77baa93b2ea9ef563f2e41f4fb2cdff",
            ),
            (
                Some(100),
                None,
                "2c5363315fa8308b7ed98f4c0920d310ff136953e150f44b8ef72953f2422253",
            ),
            (
                None,
                Some(10),
                "1a011e61e64ef1e0a86278b4ac3a2c123878f5a0a6caa84bd220b4501f793888",
            ),
            (
                None,
                None,
                "be5b7517631cad90e45e8bc4c3bf2ce0185600c4f462082e6205c8919495215e",
            ),
        ];
        for (byte_offset, line_no, expected) in cases {
            let mut inputs = base(&sid);
            inputs.byte_offset = byte_offset;
            inputs.line_no = line_no;
            assert_eq!(
                record_id_v1(&inputs).to_hex(),
                expected,
                "position offset={byte_offset:?} line={line_no:?} 漂移"
            );
        }
    }
}
