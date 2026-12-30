//! 生成 contracts/manifest-v1.schema.json、capabilities-v1.schema.json（M0-2）
//! 与 capability-detail-v1.schema.json（P26／ADR-D7 决定二）：
//! cargo run -p bh-store --example gen_case_schemas
//!
//! 输出以实际 Rust 类型（CaseManifest / CaseCapabilities / CapabilityDetail）为源，
//! 经 schemars 生成；与签入文件逐字节防漂移测试见 bh-store
//! `*_schema_generation_is_stable`。
//! （example 名避开 bh-record 的 gen_schema，防止 target 产物名冲突。）
use bh_store::{CapabilityDetail, CapabilityDetailV2, CaseCapabilities, CaseManifest};

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
    for (name, schema) in [
        (
            "manifest-v1.schema.json",
            schemars::schema_for!(CaseManifest),
        ),
        (
            "capabilities-v1.schema.json",
            schemars::schema_for!(CaseCapabilities),
        ),
        (
            "capability-detail-v1.schema.json",
            schemars::schema_for!(CapabilityDetail),
        ),
        (
            "capability-detail-v2.schema.json",
            schemars::schema_for!(CapabilityDetailV2),
        ),
    ] {
        let json = serde_json::to_string_pretty(&schema).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, format!("{json}\n")).unwrap();
        println!("wrote {}", path.display());
    }
}
