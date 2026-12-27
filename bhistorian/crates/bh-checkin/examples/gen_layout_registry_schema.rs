//! 生成 contracts/layout-registry-v1.schema.json（P25／M1.6-A，ADR-D7 决定三）：
//! cargo run -p bh-checkin --example gen_layout_registry_schema
//!
//! 输出以实际 Rust 契约类型（bh_checkin::layout::LayoutRegistry）为源，经 schemars
//! 生成；与签入文件逐字节防漂移测试见 bh-checkin layout
//! `layout_registry_schema_generation_is_stable`。
//! 注意：本 example 只生成 schema；Rust 只读查表由
//! tools/oracle/generate-layout-registry.py 从 source-registry.yaml layouts 段产出。
use bh_checkin::layout::LayoutRegistry;

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
    let schema = schemars::schema_for!(LayoutRegistry);
    let json = serde_json::to_string_pretty(&schema).unwrap();
    let path = dir.join("layout-registry-v1.schema.json");
    std::fs::write(&path, format!("{json}\n")).unwrap();
    println!("wrote {}", path.display());
}
