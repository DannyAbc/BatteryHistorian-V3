//! bh-adapter-api（设计 8.1）：`SourceAdapter` trait 与关联类型骨架。
//!
//! ADR-D6 M1 收尾批：**骨架先于冻结**——扩展点在对应契约冻结前立起来；内容可慢慢加，
//! 骨架不能后补（公共模型变更需 ADR + 版本策略，契约定型后再补扩展点成本高一个量级）。
//! 本 crate 只定义接口与最小关联类型，不含任何具体来源解析逻辑。
//!
//! 设计 8.1 约束（实现方必须遵守）：
//! - probe 只读有界头部或元数据；
//! - plan / parse 不依赖当前时间、网络、随机数或隐式环境；
//! - parse 只通过 sink 输出，背压、取消和预算通过 context 传递；
//! - 非致命字段问题进入 `ParseReport.issues`；
//! - 同一 unit 重试必须幂等，发布前临时数据不得成为可见事实；
//! - API 使用整数主版本，不兼容变化必须升级。
//!
//! 依赖规则（设计 7.2）：bh-domain / bh-provenance / bh-record / bh-source；
//! 禁止 engine / store / query / UI。

use std::path::PathBuf;

use bh_domain::ParseQuality;
use bh_record::StandardRecord;
use bh_source::SourceBudget;

/// 适配器自描述（设计 8.2：作者/许可证/支持范围/已知限制/资源预算/schema 指纹/脱敏 fixtures）。
///
/// 骨架先立身份与支持范围；其余字段随 M4 厂商契约（vendor-extension/v1）补全。
/// 运行时使用编译后的 descriptor，不解析外部配置改变行为（设计 8.2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterDescriptor {
    /// 适配器稳定标识（如 `aosp-bugreport`）。
    pub adapter_id: &'static str,
    /// 适配器版本（整数主版本语义；不兼容变化升主版本）。
    pub version: &'static str,
    /// 支持的来源类别（`ParseUnit.kind` 取值域）。
    pub supports: &'static [&'static str],
}

/// 来源视图（只读）：定位输入，不持有解析状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceView {
    /// 输入路径（容器或裸文件）。
    pub path: PathBuf,
}

/// probe 上下文：资源预算（设计 8.1：probe 只读有界头部/元数据）。
#[derive(Debug, Clone)]
pub struct ProbeContext {
    pub budget: SourceBudget,
}

/// probe 结果：是否可解析 + 命中的来源类别。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    /// 该适配器是否能解析此来源。
    pub supported: bool,
    /// 命中的来源类别（`descriptor.supports` 之一）；未命中为 `None`。
    pub matched: Option<&'static str>,
}

/// 解析计划：probe 后声明要解析的单元（骨架：单元列表；内容随批次扩展）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsePlan {
    pub units: Vec<ParseUnit>,
}

/// 解析单元：一个可独立解析的来源片段（骨架：整份 checkin 投影为一个单元）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseUnit {
    /// 单元类别（对应 `descriptor.supports`）。
    pub kind: &'static str,
    /// 单元来源。
    pub source: SourceView,
}

/// 记录汇（设计 8.1：parse 只通过 sink 输出；背压/取消/预算经 context）。
pub trait RecordSink {
    /// 输出一条标准记录。实现方可施加背压/预算；骨架不做缓冲限制。
    fn push(&mut self, record: StandardRecord);
}

/// 向量收集 sink（测试与最小组装用）：按 push 序保留记录。
#[derive(Debug, Default)]
pub struct VecSink {
    pub records: Vec<StandardRecord>,
}

impl RecordSink for VecSink {
    fn push(&mut self, record: StandardRecord) {
        self.records.push(record);
    }
}

/// parse 上下文：资源预算（骨架；背压/取消信号随后续批次扩展）。
#[derive(Debug, Clone)]
pub struct ParseContext {
    pub budget: SourceBudget,
}

/// 解析报告（设计 8.1：非致命字段问题进 issues；同一 unit 重试幂等）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseReport {
    /// 经 sink 输出的记录数。
    pub records_emitted: u64,
    /// 本单元解析质量（complete / partial / unsupported）。
    pub parse: ParseQuality,
    /// 非致命问题计数（跳过行/提取 error 等），骨架以计数表达，明细随后续批次扩展。
    pub issues: u64,
}

/// 适配器错误（骨架：来源错误 + 记录校验失败）。
#[derive(Debug)]
pub enum AdapterError {
    /// 容器/来源层错误。
    Source(bh_source::SourceError),
    /// records/v1 记录校验失败。
    InvalidRecord(String),
}

impl AdapterError {
    /// 稳定错误码（contracts/error-codes.json）。
    pub fn code(&self) -> &'static str {
        match self {
            AdapterError::Source(e) => e.code(),
            AdapterError::InvalidRecord(_) => "INTERNAL",
        }
    }
}

impl std::fmt::Display for AdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AdapterError::Source(e) => write!(f, "{e}"),
            AdapterError::InvalidRecord(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AdapterError {}

impl From<bh_source::SourceError> for AdapterError {
    fn from(e: bh_source::SourceError) -> Self {
        AdapterError::Source(e)
    }
}

/// 来源适配器（设计 8.1）。
///
/// 内置适配器随应用构建、经审核（设计 8.2）；厂商产物是数据而非代码，
/// 经唯一 `vendor-input` 适配器摄入（ADR-D6），不加载/执行厂商代码。
pub trait SourceAdapter: Send + Sync {
    /// 编译后的自描述。
    fn descriptor(&self) -> &AdapterDescriptor;
    /// 只读有界探测：是否可解析此来源。
    fn probe(&self, src: &SourceView, ctx: &ProbeContext) -> ProbeResult;
    /// 声明解析单元（不依赖当前时间/网络/随机数/隐式环境）。
    fn plan(&self, src: &SourceView, plan: &mut ParsePlan) -> Result<(), AdapterError>;
    /// 解析一个单元，只通过 sink 输出；非致命问题进 `ParseReport.issues`；重试幂等。
    fn parse_unit(
        &self,
        unit: &ParseUnit,
        sink: &mut dyn RecordSink,
        ctx: &ParseContext,
    ) -> Result<ParseReport, AdapterError>;
}
