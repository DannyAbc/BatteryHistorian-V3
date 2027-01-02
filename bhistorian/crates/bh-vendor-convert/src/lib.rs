//! 契约外参考转换器：独立于主引擎，通过子进程调用。
//!
//! 把厂商私有数据转换为 `vendor-extension/v1` sidecar。已实现格式族：
//! 小米 MCA `charge_logger`（CSV + charge_log + mca_log，输入 `charge_logger.tar`）、
//! 板级日志 `xiaomi.board`（`dumpstate_board.txt` 内 THERMAL DUMP LOG 时序＋
//! Charger 电源快照）、`thermal_log.tar` 内热日志 CSV（`xiaomi.thermal_csv`）、
//! 主 bugreport 文本内 smartpower UsageStats 与 greezer 冻结历史
//! （`xiaomi.smartpower` / `xiaomi.greezer`，输入装载时流式截取 dumpsys 段）。
//! 独立二进制：不被 `bh` 内核链接；产物只是一份不可信数据，
//! 写盘前经 [`bh_vendor::ingest_bytes`] 自检，进入 case 时仍由通用 `vendor-input`
//! 适配器按既有规则重新校验。
//!
//! - 按内容签名识别格式族，不按机型；
//! - 同一输入逐字节确定：不读当前时间、不用随机数、输出顺序全部由排序决定；
//! - 输入视为不可信：归档成员只驻内存、不解包落盘、有大小上限。

pub mod assembler;
pub mod clock;
pub mod decoders;
pub mod error;
pub mod input;
pub mod ir;
pub mod probe;
pub mod registry;
pub mod report;

/// 转换器版本（workspace 版本；sidecar 的 `adapter_version` 取同一值）。
pub const CONVERTER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 退出码约定（07 §8）。
pub mod exit_code {
    /// 成功写出 sidecar，或未发现任何格式族。
    pub const OK: i32 = 0;
    /// 用法 / IO / 缺少必需参数 / 输入超限。
    pub const USAGE: i32 = 2;
    /// 发现格式族但无任何可解码数据（表头不匹配、零样本）。
    pub const UNDECODABLE: i32 = 3;
    /// 契约自检失败（内部错误）。
    pub const SELF_CHECK: i32 = 4;
}
