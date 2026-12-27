//! layout-registry/v1 契约类型与只读查表消费（P25／M1.6-A，ADR-D7 决定三）。
//!
//! 事实源 = `contracts/source-registry.yaml` 的 `layouts:` 段（手写登记，
//! 每窗口有 AOSP 锚点或显式 unverified）。生成链：
//! - schema：本模块契约类型经 schemars 生成 `contracts/layout-registry-v1.schema.json`
//!   （`cargo run -p bh-checkin --example gen_layout_registry_schema`），防漂移测试
//!   `layout_registry_schema_generation_is_stable`。
//! - Rust 只读查表：`tools/oracle/generate-layout-registry.py` 消费 YAML layouts 段
//!   产出 `layout_registry_gen.rs`（纯静态数据＋查表函数，禁手写/从 Rust 反推），
//!   防漂移 = `tools/oracle/test_layout_registry.py` 重生成逐字节比对。
//!
//! 查表语义：未登记版本返回 None（bt/st/wl/gble）或显式 C0 fallback（控制器五类，
//! 兼容现状、不登记支持）；unverified 窗口不得进入 aosp-current。解析行为
//! （未登记版本跳过、v17 消歧、投影门）不在本模块——布局数据与行为规则分离。

use schemars::JsonSchema;
use serde::Deserialize;

/// `layouts:` 段顶层契约。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutRegistry {
    /// 契约标识，恒 `layout-registry/v1`。
    pub schema: String,
    /// 逐类别布局登记（bt/st/wl/gble/控制器五类）。
    pub categories: Vec<LayoutCategory>,
}

/// 单类别布局登记。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutCategory {
    /// checkin 类别标签（bt/st/wl/gble/ble/mcd/wfcd/gmcd/gwfcd）。
    pub category: String,
    /// raw metric 名（checkin.<类别>）。
    pub metric: String,
    /// 布局版本来源：streaming_stats=流式 stats.report_version（bt）；
    /// prescan=整文件预扫描首个结构有效整数 vers（其余类别）。
    pub version_source: VersionSource,
    /// 仅控制器五类：未登记版本（含无有效 vers/<11/>36）的显式回退布局（C0）。
    /// 回退只是兼容现状，不登记支持、不进 records/v1 投影、不发 RestrictedVersion。
    #[serde(default)]
    pub unregistered_fallback: Option<String>,
    /// 版本窗口列表（按 report_version_range 升序、互不重叠）。
    pub windows: Vec<LayoutWindow>,
}

/// 布局版本来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VersionSource {
    /// 流式 stats.report_version（bt 专用）。
    StreamingStats,
    /// 整文件预扫描首个结构有效整数 vers。
    Prescan,
}

/// 单个版本窗口的布局数据。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutWindow {
    /// 版本范围："11..17"（闭区间）或 "21"（单版本）。
    pub report_version_range: String,
    /// 窗口布局标签（控制器 C0/C1；gble fixed4/prefix_tx；定长类别可省略）。
    #[serde(default)]
    pub layout: Option<String>,
    /// 定长布局的期望列数（bt/st/wl/gble fixed4）。
    #[serde(default)]
    pub expected_columns: Option<usize>,
    /// 变长布局的最少列数（gble prefix_tx/控制器 C0/C1）。
    #[serde(default)]
    pub min_columns: Option<usize>,
    /// 变长 tx 尾部起始列位（tx_i = 列位 tx_index_base+i）。
    #[serde(default)]
    pub tx_index_base: Option<usize>,
    /// 固定列序（定长=全部列；变长=固定前缀列，tx 尾部由 tx_index_base 表达）。
    /// wl 的标记列（kind=marker）与 name 列（kind=name）也在列序中登记。
    pub columns: Vec<LayoutColumn>,
    /// 该窗口布局引入版本（变更点）。
    pub introduced_in_vers: i64,
    /// AOSP 锚点（tag+commit+写出点）；unverified 窗口显式 null。
    pub aosp_source: Option<AospSource>,
    /// verified=窗口列形态有已登记 AOSP 写出点锚点；unverified=写出点未取证
    /// （语义锚点为冻结 BH/proto），不得进入 aosp-current。
    pub evidence_status: EvidenceStatus,
    /// 插值/出现性/已知限制等边界说明。
    #[serde(default)]
    pub notes: Option<String>,
}

/// 单列登记（列序、类型、单位）。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutColumn {
    /// 0 基列位。
    pub index: usize,
    /// raw 键名（标记列为 <token>_marker 登记名，不入值）。
    pub name: String,
    /// 声明类型（int/str/marker）——AOSP 写出形态证据，不构成解析约束
    /// （raw 数值一律走 parse_field 宽容口径）。
    #[serde(rename = "type")]
    pub ty: String,
    /// 单位（ms/mAh/uAh/count/name/none）。
    pub unit: String,
    /// 列角色：value=入值；marker=只验证不入值（wl f/p/w）；name=名称列。
    pub kind: ColumnKind,
    /// 标记列词素（仅 kind=marker：f/p/w）。
    #[serde(default)]
    pub token: Option<String>,
}

/// 列角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ColumnKind {
    /// 入值列。
    Value,
    /// 标记列（只验证不入值）。
    Marker,
    /// 名称列（wl name）。
    Name,
}

/// 证据状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStatus {
    /// 有 AOSP 写出点锚点。
    Verified,
    /// 写出点未取证（显式声明，不冒充已取证）。
    Unverified,
}

/// AOSP 源码锚点。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AospSource {
    /// 仓库（platform/frameworks/base）。
    pub repo: String,
    /// 文件路径。
    pub path: String,
    /// release tag（android-7.1.2_r36 等；master=当前基线）。
    pub tag: String,
    /// commit hash（已锁定基线；tag commit 未联网复核时沿用已锁定 commit，见 notes）。
    pub commit: String,
    /// 写出点描述（函数/行号/本地副本位置）。
    pub anchor: String,
}

/// 解析版本范围词素："11..17" → (11, 17)；"21" → (21, 21)。
/// 供生成链一致性测试与查表回归使用；非法词素返回 None。
pub fn parse_version_range(s: &str) -> Option<(i64, i64)> {
    if let Some((lo, hi)) = s.split_once("..") {
        let lo = lo.parse::<i64>().ok()?;
        let hi = hi.parse::<i64>().ok()?;
        if lo <= hi {
            Some((lo, hi))
        } else {
            None
        }
    } else {
        let v = s.parse::<i64>().ok()?;
        Some((v, v))
    }
}

// ── 生成查表（layout_registry_gen.rs 由 generate-layout-registry.py 产出）──
#[path = "layout_registry_gen.rs"]
mod layout_registry_gen;
pub use layout_registry_gen::{
    bt_layout, controller_layout, gble_layout, st_layout_gen, wl_layout_gen,
    wl_registered_fields_gen, BtLayout, ControllerLayout, GbleLayout, GbleOrder, WlLayout,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_registry_schema_generation_is_stable() {
        // 签入 schema 与代码生成结果一致（防漂移；trim_end 口径与 bh-store 一致）。
        let schema = serde_json::to_string_pretty(&schemars::schema_for!(LayoutRegistry)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/layout-registry-v1.schema.json"
        );
        let checked_in =
            std::fs::read_to_string(path).expect("contracts/layout-registry-v1.schema.json 已签入");
        assert_eq!(
            schema.trim_end(),
            checked_in.trim_end(),
            "contracts/layout-registry-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn version_range_parsing() {
        assert_eq!(parse_version_range("11..17"), Some((11, 17)));
        assert_eq!(parse_version_range("21"), Some((21, 21)));
        assert_eq!(parse_version_range("17..11"), None);
        assert_eq!(parse_version_range("x..3"), None);
        assert_eq!(parse_version_range(""), None);
    }

    /// 查表一致性门禁（ADR-D7 #3）：每窗口有 aosp_source 锚点或显式 unverified；
    /// unverified 不得进入 aosp-current（22..36）；窗口升序互不重叠。
    /// 数据侧同等检查在 test_layout_registry.py（生成链门禁），此处对生成表回读。
    #[test]
    fn generated_windows_evidence_and_ranges() {
        // bt/st/wl/gble：未登记版本必须 None（不猜测）。
        for v in [None, Some(-1), Some(0), Some(10), Some(37), Some(99)] {
            assert!(bt_layout(v).is_none(), "bt {v:?}");
            assert!(st_layout_gen(v).is_none(), "st {v:?}");
            assert!(wl_layout_gen(v).is_none(), "wl {v:?}");
            assert!(gble_layout(v).is_none(), "gble {v:?}");
        }
        // st/wl 登记覆盖到 36；gble 登记止于 21，22..36 不得套用。
        for v in 22..=36 {
            assert!(st_layout_gen(Some(v)).is_some(), "st v{v}");
            assert!(wl_layout_gen(Some(v)).is_some(), "wl v{v}");
            assert!(gble_layout(Some(v)).is_none(), "gble v{v}");
        }
        // bt 11..36 全域有登记。
        for v in 11..=36 {
            assert!(bt_layout(Some(v)).is_some(), "bt v{v}");
        }
        // 控制器：34..36=C1，其余（含未登记）=C0 fallback。
        for v in 34..=36 {
            assert_eq!(controller_layout(Some(v)).kind, "C1", "ctl v{v}");
        }
        for v in [
            None,
            Some(0),
            Some(10),
            Some(11),
            Some(33),
            Some(37),
            Some(99),
        ] {
            assert_eq!(controller_layout(v).kind, "C0", "ctl {v:?}");
        }
    }
}
