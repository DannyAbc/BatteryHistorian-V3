//! M1-3 实体映射（engine 公共入口）。
//!
//! ADR-D6 M1 收尾批：实现与测试已下沉 `bh-extract::entity`（单一事实源）。
//! 本模块仅重导出，保持 `bh_engine::entity::*` 与 `bh_engine::{build_entity_mapping, RawUidDecl}`
//! 公共路径不变。

pub use bh_extract::entity::{build_entity_mapping, RawUidDecl};
