//! 解码器产出的中间表示（IR）。解码器只负责「读懂格式」并把时间锚定到 UTC 微秒；
//! 单位换算、排序、去重、缺口与契约合规由组装器统一处理（03 §3.2）。

/// 单位的证据等级：经独立来源交叉确认为 [`UnitStatus::Confirmed`]，仅推断为
/// [`UnitStatus::Inferred`]（随转换报告输出，契约本身无此字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitStatus {
    Confirmed,
    Inferred,
}

impl UnitStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            UnitStatus::Confirmed => "confirmed",
            UnitStatus::Inferred => "inferred",
        }
    }
}

/// 观测到的电流符号约定（只声明，不翻转厂商原值；07 §3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignConvention {
    /// 电池电流：充电为负、放电为正（与 Linux power_supply `current_now` 同号）。
    ChargingNegative,
    /// 输入侧电流：从充电器流入为正，无非负值。
    InputPositive,
    NotApplicable,
}

impl SignConvention {
    pub fn as_str(&self) -> &'static str {
        match self {
            SignConvention::ChargingNegative => "charging_negative",
            SignConvention::InputPositive => "input_positive",
            SignConvention::NotApplicable => "n/a",
        }
    }
}

/// 一个采样点：UTC 微秒 + 厂商原值（未乘比例）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IrSample {
    pub t_us: i64,
    pub v: i64,
}

/// 一条候选 series。
#[derive(Debug, Clone)]
pub struct IrSeries {
    pub metric_name: String,
    /// 实体引用（`hardware:battery`／`package:<name>`／`uid:<n>` 等）。
    pub entity_ref: String,
    /// 契约单位（`VENDOR_UNITS` 之一）。
    pub unit: &'static str,
    pub samples: Vec<IrSample>,
    /// 正整数比例：契约值 = 原值 × scale。
    pub scale: i64,
    /// 缺口阈值（秒）；相邻采样间隔超过它即登记一条缺口。
    pub gap_threshold_s: u64,
    /// 来源类别：`csv` / `charge_log` / `mca_log`。
    pub source: &'static str,
    pub unit_status: UnitStatus,
    pub sign_convention: SignConvention,
}

impl IrSeries {
    // 发射规格是平铺的固定字段，引入参数结构体反而让 30 余处调用更难对读（同 bh-domain::time 先例）。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        metric_name: &str,
        entity_ref: impl Into<String>,
        unit: &'static str,
        scale: i64,
        gap_threshold_s: u64,
        source: &'static str,
        unit_status: UnitStatus,
        sign_convention: SignConvention,
    ) -> Self {
        Self {
            metric_name: metric_name.to_string(),
            entity_ref: entity_ref.into(),
            unit,
            samples: Vec::new(),
            scale,
            gap_threshold_s,
            source,
            unit_status,
            sign_convention,
        }
    }

    pub fn push(&mut self, t_us: i64, v: i64) {
        self.samples.push(IrSample { t_us, v });
    }
}

/// 一个未发射的字段及其理由。
#[derive(Debug, Clone)]
pub struct NotEmitted {
    /// 来源类别。
    pub source: &'static str,
    pub field: String,
    /// 理由码：`string_value` / `event` / `invalid_sensor` / `unit_unknown` /
    /// `constant` / `identifier` / `duplicate_column` / `code_table_unknown` / `header_mismatch` /
    /// `unit_not_registered`（单位已取证但不在契约词表）/ `time_anchor_unknown` /
    /// `out_of_scope`（如上次开机段）。
    pub reason: &'static str,
    pub detail: String,
    /// 证据锚点（文件内行号或样本值）。
    pub evidence: String,
}

/// 一批被跳过的行（解析失败）。
#[derive(Debug, Clone)]
pub struct SkippedLines {
    /// 文件（成员名）。
    pub file: String,
    pub count: u64,
    /// 首个被跳过的行：`<成员名>:<行号>`。
    pub first: Option<String>,
}

impl SkippedLines {
    pub fn new(file: &str) -> Self {
        Self {
            file: file.to_string(),
            count: 0,
            first: None,
        }
    }

    pub fn add(&mut self, line_no: usize) {
        if self.first.is_none() {
            self.first = Some(format!("{}:{line_no}", self.file));
        }
        self.count += 1;
    }
}

/// 一个格式族的解码结果。
#[derive(Debug, Clone, Default)]
pub struct IrBundle {
    pub family: &'static str,
    pub series: Vec<IrSeries>,
    pub not_emitted: Vec<NotEmitted>,
    pub skipped: Vec<SkippedLines>,
    pub warnings: Vec<String>,
}

impl IrBundle {
    pub fn new(family: &'static str) -> Self {
        Self {
            family,
            ..Default::default()
        }
    }

    pub fn with_samples(&self) -> impl Iterator<Item = &IrSeries> {
        self.series.iter().filter(|s| !s.samples.is_empty())
    }

    /// 合并同一来源多个文件的 series：同名 metric 拼接采样点（排序去重由组装器负责），
    /// 新名字追加。契约要求 `metric_name` 全文件唯一（`lib.rs:355`），所以多文件必须走这里。
    pub fn merge_series(&mut self, series: Vec<IrSeries>) {
        for s in series {
            if let Some(existing) = self
                .series
                .iter_mut()
                .find(|e| e.metric_name == s.metric_name)
            {
                existing.samples.extend(s.samples);
            } else {
                self.series.push(s);
            }
        }
    }
}
