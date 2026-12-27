//! 生成 history-events/v1 版本化 JSON Schema（P61/B2）。
//! cargo run -p bh-history-events --example gen_history_events_schema
//!
//! 输出以实际 Rust 类型（HistoryEventsLine NDJSON 行联合）为源，经 schemars 生成；
//! 与签入文件逐字节防漂移测试见 lib.rs `history_events_schema_generation_is_stable`。

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
    let schema = schemars::schema_for!(bh_history_events::HistoryEventsLine);
    let json = serde_json::to_string_pretty(&schema).unwrap();
    let path = dir.join("history-events-v1.schema.json");
    std::fs::write(&path, format!("{json}\n")).unwrap();
    println!("wrote {}", path.display());
}
