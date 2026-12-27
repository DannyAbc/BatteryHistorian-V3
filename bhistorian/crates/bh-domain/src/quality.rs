//! 数据性质与质量（设计 4.3）。
//!
//! 不同 DataNature 可以并列或按明确规则协调，不得在无分类的情况下直接求和。
//! 证据强度必须有原因代码，不使用不可复现的自由置信度分数。
//!
//! R-10 修复：落实登记制——
//! - `ReasonCode` 只接受预定义登记值，拒绝任意字符串；
//! - `Quality` 构造时强制"非 High 必须有原因"不变量。

/// 数据性质。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DataNature {
    /// 设备计数器、硬件或外部仪器直接观测（不自动代表已校准）。
    Measured,
    /// AOSP/BH 功耗模型等估算。
    Estimated,
    /// 厂商提供、尚未独立校准。
    VendorReported,
    /// 由本工具确定性算法计算。
    Derived,
}

/// 证据强度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EvidenceStrength {
    High,
    Medium,
    Low,
    Unknown,
}

/// 解析质量。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ParseQuality {
    Complete,
    Partial,
    Unsupported,
}

/// 预定义原因代码（R-10 登记制）。
///
/// 只允许使用这里登记的值；新增原因代码需要先在此登记。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegisteredReason {
    /// 字段部分缺失。
    PartialData,
    /// 时间戳估算。
    EstimatedTimestamp,
    /// 时区缺失，默认 UTC。
    TimezoneDefaulted,
    /// 格式不受支持。
    UnsupportedFormat,
    /// 数据截断。
    Truncated,
    /// 厂商扩展字段。
    VendorExtension,
    /// 推导计算。
    DerivedComputation,
    /// 样本不足。
    InsufficientSamples,
    /// 校准缺失。
    Uncalibrated,
    /// 版本兼容推断。
    VersionInferred,
    /// 版本未登记（P26／ADR-D7）：reportVersion 超出登记域，或该类别在此版本无登记布局。
    VersionUnregistered,
    /// 布局未取证（P26／ADR-D7）：布局窗口 AOSP 写出点未取证（evidence_status=unverified）。
    LayoutUnverified,
}

impl RegisteredReason {
    /// 稳定字符串代码。
    pub fn code(&self) -> &'static str {
        match self {
            RegisteredReason::PartialData => "PARTIAL_DATA",
            RegisteredReason::EstimatedTimestamp => "ESTIMATED_TIMESTAMP",
            RegisteredReason::TimezoneDefaulted => "TIMEZONE_DEFAULTED",
            RegisteredReason::UnsupportedFormat => "UNSUPPORTED_FORMAT",
            RegisteredReason::Truncated => "TRUNCATED",
            RegisteredReason::VendorExtension => "VENDOR_EXTENSION",
            RegisteredReason::DerivedComputation => "DERIVED_COMPUTATION",
            RegisteredReason::InsufficientSamples => "INSUFFICIENT_SAMPLES",
            RegisteredReason::Uncalibrated => "UNCALIBRATED",
            RegisteredReason::VersionInferred => "VERSION_INFERRED",
            RegisteredReason::VersionUnregistered => "VERSION_UNREGISTERED",
            RegisteredReason::LayoutUnverified => "LAYOUT_UNVERIFIED",
        }
    }

    /// 从字符串代码解析（登记制：不接受未登记的值）。
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "PARTIAL_DATA" => Some(RegisteredReason::PartialData),
            "ESTIMATED_TIMESTAMP" => Some(RegisteredReason::EstimatedTimestamp),
            "TIMEZONE_DEFAULTED" => Some(RegisteredReason::TimezoneDefaulted),
            "UNSUPPORTED_FORMAT" => Some(RegisteredReason::UnsupportedFormat),
            "TRUNCATED" => Some(RegisteredReason::Truncated),
            "VENDOR_EXTENSION" => Some(RegisteredReason::VendorExtension),
            "DERIVED_COMPUTATION" => Some(RegisteredReason::DerivedComputation),
            "INSUFFICIENT_SAMPLES" => Some(RegisteredReason::InsufficientSamples),
            "UNCALIBRATED" => Some(RegisteredReason::Uncalibrated),
            "VERSION_INFERRED" => Some(RegisteredReason::VersionInferred),
            "VERSION_UNREGISTERED" => Some(RegisteredReason::VersionUnregistered),
            "LAYOUT_UNVERIFIED" => Some(RegisteredReason::LayoutUnverified),
            _ => None,
        }
    }

    /// 所有登记值。
    pub fn all() -> &'static [RegisteredReason] {
        &[
            RegisteredReason::PartialData,
            RegisteredReason::EstimatedTimestamp,
            RegisteredReason::TimezoneDefaulted,
            RegisteredReason::UnsupportedFormat,
            RegisteredReason::Truncated,
            RegisteredReason::VendorExtension,
            RegisteredReason::DerivedComputation,
            RegisteredReason::InsufficientSamples,
            RegisteredReason::Uncalibrated,
            RegisteredReason::VersionInferred,
            RegisteredReason::VersionUnregistered,
            RegisteredReason::LayoutUnverified,
        ]
    }
}

impl core::fmt::Display for RegisteredReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.code())
    }
}

/// 原因代码（R-10 登记制：只接受预定义值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReasonCode(pub RegisteredReason);

impl ReasonCode {
    /// 构造原因代码（只能使用登记值）。
    pub fn new(reason: RegisteredReason) -> Self {
        Self(reason)
    }

    /// 从字符串解析（不接受未登记的值）。
    pub fn from_code(code: &str) -> Option<Self> {
        RegisteredReason::from_code(code).map(Self)
    }

    pub fn code(&self) -> &'static str {
        self.0.code()
    }
}

impl core::fmt::Display for ReasonCode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.0.code())
    }
}

/// 记录级质量标记。
///
/// R2-08（2026-11-04）：字段私有化，统一经受验构造入口（`try_new` 与
/// `measured`/`partial`/`low`/`unknown`），不保留公开构造旁路。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quality {
    evidence: EvidenceStrength,
    /// 证据强度原因代码。非 High 必填；High 可选携带登记制解释性 reason
    /// （N1=2，2026-11-04）。登记制：只能是 `RegisteredReason` 登记值。
    evidence_reason: Option<ReasonCode>,
    parse: ParseQuality,
}

/// Quality 校验错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QualityError {
    /// evidence != High 但缺少原因代码。
    MissingReasonForNonHigh { evidence: EvidenceStrength },
}

impl core::fmt::Display for QualityError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            QualityError::MissingReasonForNonHigh { evidence } => {
                write!(f, "evidence={evidence:?} requires a reason code")
            }
        }
    }
}

impl Quality {
    /// 只读访问（R2-08：字段私有化）。
    pub fn evidence(&self) -> EvidenceStrength {
        self.evidence
    }

    pub fn evidence_reason(&self) -> Option<ReasonCode> {
        self.evidence_reason
    }

    pub fn parse(&self) -> ParseQuality {
        self.parse
    }

    /// 统一受验构造（N1=2）：High 无 reason 或 High+已登记 reason 均合法；
    /// 非 High 必须携带 reason；未登记 reason 由 `ReasonCode` 登记制排除。
    pub fn try_new(
        evidence: EvidenceStrength,
        evidence_reason: Option<ReasonCode>,
        parse: ParseQuality,
    ) -> Result<Self, QualityError> {
        let q = Self {
            evidence,
            evidence_reason,
            parse,
        };
        q.validate()?;
        Ok(q)
    }

    /// 高置信直接观测（无原因）。
    pub fn measured() -> Self {
        Self {
            evidence: EvidenceStrength::High,
            evidence_reason: None,
            parse: ParseQuality::Complete,
        }
    }

    /// 中等置信 + 部分解析（需指定登记原因）。
    pub fn partial(reason: RegisteredReason) -> Self {
        Self {
            evidence: EvidenceStrength::Medium,
            evidence_reason: Some(ReasonCode::new(reason)),
            parse: ParseQuality::Partial,
        }
    }

    /// 低置信（需指定登记原因）。
    pub fn low(reason: RegisteredReason) -> Self {
        Self {
            evidence: EvidenceStrength::Low,
            evidence_reason: Some(ReasonCode::new(reason)),
            parse: ParseQuality::Complete,
        }
    }

    /// 未知强度（需指定登记原因）。
    pub fn unknown(reason: RegisteredReason) -> Self {
        Self {
            evidence: EvidenceStrength::Unknown,
            evidence_reason: Some(ReasonCode::new(reason)),
            parse: ParseQuality::Complete,
        }
    }

    /// 验证不变量（R-10 / N1=2，2026-11-04）：
    /// - evidence != High → 必须有登记 reason；
    /// - evidence == High → reason 可选（无 reason，或携带登记制解释性 reason）。
    ///
    /// 登记制边界（未登记 reason 拒绝）由 `ReasonCode`/DTO 层保证。
    pub fn validate(&self) -> Result<(), QualityError> {
        if self.evidence != EvidenceStrength::High && self.evidence_reason.is_none() {
            return Err(QualityError::MissingReasonForNonHigh {
                evidence: self.evidence,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_has_no_reason() {
        let q = Quality::measured();
        assert!(q.validate().is_ok());
    }

    #[test]
    fn non_high_requires_reason() {
        // 构造边界负例（R2-08）：非 High 无 reason 直接拒绝
        let err = Quality::try_new(EvidenceStrength::Medium, None, ParseQuality::Complete);
        assert!(matches!(
            err,
            Err(QualityError::MissingReasonForNonHigh { .. })
        ));
    }

    #[test]
    fn high_with_registered_reason_ok() {
        // N1=2（2026-11-04）：High 可选携带登记制解释性 reason（真实登记值）
        for reason in [
            RegisteredReason::DerivedComputation,
            RegisteredReason::VendorExtension,
        ] {
            let q = Quality::try_new(
                EvidenceStrength::High,
                Some(ReasonCode::new(reason)),
                ParseQuality::Complete,
            )
            .expect("High+登记 reason 必须接受");
            assert_eq!(q.evidence_reason().map(|r| r.code()), Some(reason.code()));
        }
    }

    #[test]
    fn high_without_reason_ok() {
        let q = Quality::try_new(EvidenceStrength::High, None, ParseQuality::Complete).unwrap();
        assert!(q.validate().is_ok());
    }

    #[test]
    fn partial_with_reason_ok() {
        let q = Quality::partial(RegisteredReason::PartialData);
        assert!(q.validate().is_ok());
    }

    #[test]
    fn low_with_reason_ok() {
        let q = Quality::low(RegisteredReason::Uncalibrated);
        assert!(q.validate().is_ok());
    }

    #[test]
    fn unknown_with_reason_ok() {
        let q = Quality::unknown(RegisteredReason::InsufficientSamples);
        assert!(q.validate().is_ok());
    }

    #[test]
    fn reason_code_registry() {
        // 登记制：只有预定义值可用
        assert!(ReasonCode::from_code("PARTIAL_DATA").is_some());
        assert!(ReasonCode::from_code("MADE_UP_CODE").is_none());
        assert_eq!(
            ReasonCode::new(RegisteredReason::Truncated).code(),
            "TRUNCATED"
        );
    }

    #[test]
    fn all_reasons_roundtrip() {
        for reason in RegisteredReason::all() {
            let code = reason.code();
            assert_eq!(RegisteredReason::from_code(code), Some(*reason));
        }
    }
}
