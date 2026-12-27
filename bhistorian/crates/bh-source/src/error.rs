//! 来源层错误（稳定错误码见 contracts/error-codes.json，设计 §11）。

use std::fmt;

#[derive(Debug)]
pub enum SourceError {
    /// INPUT_CORRUPT：容器或内容损坏。
    InputCorrupt { detail: String },
    /// INPUT_LIMIT：超出文件、条目、行或解压预算。
    InputLimit { detail: String },
    /// UNSUPPORTED_FORMAT：输入类型未实现（含无可分析 bugreport）。
    UnsupportedFormat { detail: String },
    /// UNSUPPORTED_VERSION：版本未登记或高于支持范围（R2-07）。
    UnsupportedVersion { detail: String },
    /// 设计 2.3：多个高置信主报告候选必须报告，不得静默选择。
    AmbiguousMainEntry { candidates: Vec<String> },
    /// I/O 失败（退出码 2）。
    Io { detail: String },
}

impl SourceError {
    /// 稳定错误码字符串。
    pub fn code(&self) -> &'static str {
        match self {
            SourceError::InputCorrupt { .. } => "INPUT_CORRUPT",
            SourceError::InputLimit { .. } => "INPUT_LIMIT",
            SourceError::UnsupportedFormat { .. } => "UNSUPPORTED_FORMAT",
            SourceError::UnsupportedVersion { .. } => "UNSUPPORTED_VERSION",
            SourceError::AmbiguousMainEntry { .. } => "AMBIGUOUS_MAIN_ENTRY",
            SourceError::Io { .. } => "INPUT_IO",
        }
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceError::InputCorrupt { detail } => write!(f, "input corrupt: {detail}"),
            SourceError::InputLimit { detail } => write!(f, "input limit exceeded: {detail}"),
            SourceError::UnsupportedFormat { detail } => write!(f, "unsupported format: {detail}"),
            SourceError::UnsupportedVersion { detail } => {
                write!(f, "unsupported version: {detail}")
            }
            SourceError::AmbiguousMainEntry { candidates } => {
                write!(
                    f,
                    "ambiguous main bugreport entry: {}",
                    candidates.join(", ")
                )
            }
            SourceError::Io { detail } => write!(f, "io error: {detail}"),
        }
    }
}

impl std::error::Error for SourceError {}

/// 统一错误对象（设计 §11 / R3-09）：CLI 与 API 的错误输出形态。
/// code 必须为 contracts/error-codes.json 登记值；severity 与登记一致。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct ErrorObject {
    /// 登记错误码（如 "INPUT_CORRUPT"）。
    pub code: String,
    /// 错误级别（error / warning），与 registry 一致。
    pub severity: String,
    /// 人类可读消息。
    pub message: String,
    /// 来源子系统（如 "bh-source"）。
    pub source: String,
    /// 定位（文件/条目/行），可缺失。
    pub locator: Option<String>,
    /// 附加细节。
    pub details: Option<String>,
}

impl ErrorObject {
    /// 从 SourceError 构造统一错误对象。
    pub fn from_source_error(e: &SourceError) -> Self {
        let (severity, details) = registry_entry(e.code());
        Self {
            code: e.code().to_string(),
            severity: severity.to_string(),
            message: e.to_string(),
            source: "bh-source".to_string(),
            locator: None,
            details,
        }
    }
}

/// 登记表中各码的级别与细节提取（与 contracts/error-codes.json 同步维护）。
/// 返回 (severity, details)。未在 Rust 侧构造细节的码 details 为 None。
fn registry_entry(code: &str) -> (&'static str, Option<String>) {
    match code {
        "INPUT_CORRUPT" => ("error", None),
        "INPUT_LIMIT" => ("error", None),
        "INPUT_IO" => ("error", None),
        "UNSUPPORTED_FORMAT" => ("error", None),
        "UNSUPPORTED_VERSION" => ("error", None),
        "AMBIGUOUS_MAIN_ENTRY" => ("error", None),
        _ => ("error", None),
    }
}

impl From<std::io::Error> for SourceError {
    fn from(e: std::io::Error) -> Self {
        SourceError::Io {
            detail: e.to_string(),
        }
    }
}

/// 非致命问题（进入 ParseReport.issues / capabilities，设计 8.1）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanNotice {
    pub line_no: Option<u64>,
    pub kind: NoticeKind,
}

impl ScanNotice {
    /// 对外隐私投影（R3-12）：字段白名单——只保留类别、位置和字段名，
    /// 不携带 kept/dropped/detail 等原始值（本地 case 保留全量）。
    pub fn privacy_projection(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "kind": self.kind.kind_name(),
            "line_no": self.line_no,
        });
        if let NoticeKind::MetadataConflict { field, .. } = &self.kind {
            v["field"] = serde_json::Value::String(field.clone());
        }
        v
    }
}

impl NoticeKind {
    /// 稳定的类别名（用于按类别计数）。
    pub fn kind_name(&self) -> &'static str {
        match self {
            NoticeKind::BomStripped => "BomStripped",
            NoticeKind::CrlfNormalized => "CrlfNormalized",
            NoticeKind::NulByte => "NulByte",
            NoticeKind::LineTruncated { .. } => "LineTruncated",
            NoticeKind::InvalidUtf8 => "InvalidUtf8",
            NoticeKind::TimezoneMissingDefaultUtc => "TimezoneMissingDefaultUtc",
            NoticeKind::TimezoneUnresolved { .. } => "TimezoneUnresolved",
            NoticeKind::InvalidDumpstateTime { .. } => "InvalidDumpstateTime",
            NoticeKind::LayoutNoticed { .. } => "LayoutNoticed",
            NoticeKind::MetadataConflict { .. } => "MetadataConflict",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeKind {
    /// 文件以 BOM 开头，已跳过 BOM 字节。
    BomStripped,
    /// 行使用 CRLF 终止符，已规范化为 \n。
    CrlfNormalized,
    /// 行内出现 NUL 字节（保留原始位置，文本投影使用 U+FFFD）。
    NulByte,
    /// 行超过 max_line_len，解析视图截断（原始字节范围仍完整记录）。
    LineTruncated { full_len: usize },
    /// 非法 UTF-8 序列，文本投影使用 U+FFFD。
    InvalidUtf8,
    /// 缺失时区；按 bh-compat（SRC-006）以 UTC 解释，质量标记降级。
    TimezoneMissingDefaultUtc,
    /// 时区名称无法解析或墙上时间存在 DST 歧义。
    TimezoneUnresolved { detail: String },
    /// R3-11：dumpstate 时间戳非法（如 2015-02-31、时分秒越界）或畸形/截断。
    /// 保留行号，不静默变缺失。
    InvalidDumpstateTime { detail: String },
    /// 容器布局识别信息（如 v1 的 version.txt）。
    LayoutNoticed { detail: String },
    /// 元数据冲突：同一字段出现不同值（旧 BH 取最后值，本实现保留冲突记录）。
    MetadataConflict {
        field: String,
        kept: String,
        dropped: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rust 侧全部 SourceError 码（R3-09 一致性：新码只存在一侧时测试失败）。
    fn rust_codes() -> Vec<&'static str> {
        vec![
            "INPUT_CORRUPT",
            "INPUT_LIMIT",
            "UNSUPPORTED_FORMAT",
            "UNSUPPORTED_VERSION",
            "AMBIGUOUS_MAIN_ENTRY",
            "INPUT_IO",
        ]
    }

    fn registry() -> serde_json::Value {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/error-codes.json"
        );
        let text = std::fs::read_to_string(path).expect("contracts/error-codes.json 已签入");
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn all_rust_codes_registered() {
        let reg = registry();
        let codes: Vec<&str> = reg["codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["code"].as_str().unwrap())
            .collect();
        for code in rust_codes() {
            assert!(
                codes.contains(&code),
                "Rust 错误码 {code} 未在 registry 登记"
            );
        }
        // 显式登记 R3-09 新增码（只存在一侧即失败）
        assert!(codes.contains(&"AMBIGUOUS_MAIN_ENTRY"));
        assert!(codes.contains(&"INPUT_IO"));
    }

    #[test]
    fn registry_severity_matches_rust_table() {
        let reg = registry();
        for code in rust_codes() {
            let entry = reg["codes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["code"].as_str() == Some(code))
                .unwrap_or_else(|| panic!("{code} 未登记"));
            let (severity, _) = registry_entry(code);
            assert_eq!(
                entry["severity"].as_str().unwrap(),
                severity,
                "{code} severity 漂移"
            );
        }
    }

    #[test]
    fn error_object_uses_registered_code() {
        let e = SourceError::AmbiguousMainEntry {
            candidates: vec!["a.txt".into(), "b.txt".into()],
        };
        let obj = ErrorObject::from_source_error(&e);
        assert_eq!(obj.code, "AMBIGUOUS_MAIN_ENTRY");
        assert_eq!(obj.severity, "error");
        assert_eq!(obj.source, "bh-source");
        let json = serde_json::to_string(&obj).unwrap();
        assert!(json.contains("\"code\":\"AMBIGUOUS_MAIN_ENTRY\""));
    }

    /// D4=1（2026-11-04）定稿一致性：`INPUT_IO` 与 `AMBIGUOUS_MAIN_ENTRY`
    /// 的 registry 登记（含 meaning）、severity、Rust 错误映射与 ErrorObject
    /// 出口四处齐全。只改文档或只改映射任一侧都会使本测试失败。
    #[test]
    fn finalized_codes_have_full_registry_and_mapping_coverage() {
        let reg = registry();
        for code in ["INPUT_IO", "AMBIGUOUS_MAIN_ENTRY"] {
            let entry = reg["codes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["code"].as_str() == Some(code))
                .unwrap_or_else(|| panic!("定稿码 {code} 未在 registry 登记"));
            assert_eq!(
                entry["severity"].as_str().unwrap(),
                "error",
                "{code} severity 必须与登记一致"
            );
            assert!(
                !entry["meaning"].as_str().unwrap_or_default().is_empty(),
                "{code} 必须有非空 meaning（登记语义）"
            );
        }
        // Rust 映射不得漂移
        assert_eq!(SourceError::Io { detail: "x".into() }.code(), "INPUT_IO");
        assert_eq!(
            SourceError::AmbiguousMainEntry {
                candidates: vec!["a".into()]
            }
            .code(),
            "AMBIGUOUS_MAIN_ENTRY"
        );
        // ErrorObject 出口使用登记码
        let io_obj = ErrorObject::from_source_error(&SourceError::Io { detail: "x".into() });
        assert_eq!(io_obj.code, "INPUT_IO");
        assert_eq!(io_obj.severity, "error");
    }

    #[test]
    fn error_object_schema_is_stable() {
        // 签入 schema 与代码生成结果一致（防漂移）。
        let schema = serde_json::to_string_pretty(&schemars::schema_for!(ErrorObject)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/error-object.schema.json"
        );
        let checked_in =
            std::fs::read_to_string(path).expect("contracts/error-object.schema.json 已签入");
        assert_eq!(
            schema.trim_end(),
            checked_in.trim_end(),
            "contracts/error-object.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }
}
