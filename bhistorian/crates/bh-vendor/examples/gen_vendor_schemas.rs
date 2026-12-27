//! 生成 vendor-extension/v1 JSON Schema（P29／M4，ADR-D6）。
//! cargo run -p bh-vendor --example gen_vendor_schemas
//!
//! 输出以实际 Rust 类型（VendorExtension）为源，经 schemars 生成；与签入文件
//! 逐字节防漂移测试见 bh-vendor `vendor_extension_schema_generation_is_stable`。
//! 禁止手写或从 JSON 输出反推。

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
    let schema = schemars::schema_for!(bh_vendor::VendorExtension);
    let json = serde_json::to_string_pretty(&schema).unwrap();
    let path = dir.join("vendor-extension-v1.schema.json");
    std::fs::write(&path, format!("{json}\n")).unwrap();
    println!("wrote {}", path.display());
}
