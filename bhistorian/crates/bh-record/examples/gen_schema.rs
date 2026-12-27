//! 生成 contracts/records-v1.schema.json（R3-06）：
//! cargo run -p bh-record --example gen_schema > ../contracts/records-v1.schema.json
use bh_record::json::EnvelopeDto;

fn main() {
    let schema = schemars::schema_for!(EnvelopeDto);
    println!("{}", serde_json::to_string_pretty(&schema).unwrap());
}
