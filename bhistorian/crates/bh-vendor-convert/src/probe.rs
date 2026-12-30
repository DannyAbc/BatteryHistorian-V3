//! 内容签名探测结果。

/// 格式族探测状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FamilyStatus {
    /// 至少一个来源的签名与表头匹配。
    Matched,
    /// 命中了文件名签名，但全部命中文件的表头与已知版本不符（不支持的格式版本）。
    HeaderMismatch,
    /// 发现资产，但当前没有登记的解码器。
    Unsupported,
    /// 未命中。
    Absent,
}

impl FamilyStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            FamilyStatus::Matched => "matched",
            FamilyStatus::HeaderMismatch => "header_mismatch",
            FamilyStatus::Unsupported => "unsupported",
            FamilyStatus::Absent => "absent",
        }
    }
}

/// 探测到的一个来源文件。
#[derive(Debug, Clone)]
pub struct SourceEvidence {
    pub name: String,
    /// 来源类别：`csv` / `charge_log` / `mca_log`。
    pub kind: &'static str,
    pub bytes: usize,
    /// 数据行数（不含表头）或匹配行数。
    pub rows: usize,
    /// SHA-256 前 16 位。
    pub sha256_16: String,
    /// 表头/签名是否与已知版本一致。
    pub header_ok: bool,
}

/// 一个格式族的探测结果。
#[derive(Debug, Clone)]
pub struct FamilyHit {
    pub family: &'static str,
    pub status: FamilyStatus,
    pub evidence: Vec<String>,
    pub sources: Vec<SourceEvidence>,
}

impl FamilyHit {
    pub fn absent(family: &'static str) -> Self {
        Self {
            family,
            status: FamilyStatus::Absent,
            evidence: Vec::new(),
            sources: Vec::new(),
        }
    }
}

/// 由来源证据推出族状态：无来源 → Absent；全部表头不符 → HeaderMismatch；否则 Matched。
pub fn status_from_sources(sources: &[SourceEvidence]) -> FamilyStatus {
    if sources.is_empty() {
        FamilyStatus::Absent
    } else if sources.iter().all(|s| !s.header_ok) {
        FamilyStatus::HeaderMismatch
    } else {
        FamilyStatus::Matched
    }
}
