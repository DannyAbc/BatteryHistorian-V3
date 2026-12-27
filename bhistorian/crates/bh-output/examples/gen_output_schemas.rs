//! 生成 M1-9 五份版本化 JSON Schema（设计 §10）＋ ai-context-v1（P27／M2）
//! ＋ findings-v1（P32／价值层最小面）。
//! cargo run -p bh-output --example gen_output_schemas
//!
//! 输出以实际 Rust 类型（ValidationReport / EvidenceFrame / DiffReport /
//! NdjsonRecord / ExportManifest / AiContext / FindingsReport）为源，经 schemars 生成；
//! 与签入文件逐字节防漂移测试见 bh-output `*_schema_generation_is_stable`。

use bh_output::{
    AiContext, AttributionReport, DiffReport, EvidenceFrame, ExportManifest, FindingsReport,
    JbcDiagnostics, NdjsonRecord, PowerUseReport, PowerWindowReport, ValidationReport,
};

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
    for (name, schema) in [
        (
            "validation-report-v1.schema.json",
            schemars::schema_for!(ValidationReport),
        ),
        (
            "evidence-frame-v1.schema.json",
            schemars::schema_for!(EvidenceFrame),
        ),
        (
            "diff-report-v1.schema.json",
            schemars::schema_for!(DiffReport),
        ),
        (
            "ndjson-record-v1.schema.json",
            schemars::schema_for!(NdjsonRecord),
        ),
        (
            "export-manifest-v1.schema.json",
            schemars::schema_for!(ExportManifest),
        ),
        (
            "ai-context-v1.schema.json",
            schemars::schema_for!(AiContext),
        ),
        (
            "findings-v1.schema.json",
            schemars::schema_for!(FindingsReport),
        ),
        (
            "attribution-v1.schema.json",
            schemars::schema_for!(AttributionReport),
        ),
        (
            "power-use-v1.schema.json",
            schemars::schema_for!(PowerUseReport),
        ),
        (
            "power-window-v1.schema.json",
            schemars::schema_for!(PowerWindowReport),
        ),
        (
            "jbc-diagnostics-v1.schema.json",
            schemars::schema_for!(JbcDiagnostics),
        ),
    ] {
        let json = serde_json::to_string_pretty(&schema).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, format!("{json}\n")).unwrap();
        println!("wrote {}", path.display());
    }
}
