//! bh-cli（设计 7.2 / 实施文档 §2）
//!
//! M0 最小 CLI（R3-06）：`bhistorian` binary 提供 analyze / summary，
//! 见 src/main.rs。库部分保留给 M1 的命令组装与测试。

pub use bh_domain;
pub use bh_engine;
pub use bh_record;
pub use bh_store;
