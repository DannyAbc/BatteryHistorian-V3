//! 生成 M1-8 三份版本化 JSON Schema（PLAN-P22）＋ series-metadata-v1（P27／ADR-D6）。
//! cargo run -p bh-query --example gen_query_schemas
//!
//! 输出以实际 Rust 类型（TimelineQuery / TimelineFrame / TileCache / SeriesMetadata）
//! 为源，经 schemars 生成；与签入文件逐字节防漂移测试见 bh-query
//! `*_schema_generation_is_stable`。禁止手写或从 JSON 输出反推。

use bh_query::{SeriesMetadata, TileCache, TimelineFrame, TimelineQuery};

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
    for (name, schema) in [
        (
            "timeline-query-v1.schema.json",
            schemars::schema_for!(TimelineQuery),
        ),
        (
            "timeline-frame-v1.schema.json",
            schemars::schema_for!(TimelineFrame),
        ),
        (
            "timeline-tile-v1.schema.json",
            schemars::schema_for!(TileCache),
        ),
        (
            "series-metadata-v1.schema.json",
            schemars::schema_for!(SeriesMetadata),
        ),
    ] {
        let json = serde_json::to_string_pretty(&schema).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, format!("{json}\n")).unwrap();
        println!("wrote {}", path.display());
    }
}
