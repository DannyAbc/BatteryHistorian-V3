//! 生成 contracts/error-object.schema.json（R3-09）：
//! cargo run -p bh-source --example gen_error_schema > ../contracts/error-object.schema.json
use bh_source::ErrorObject;

fn main() {
    let schema = schemars::schema_for!(ErrorObject);
    println!("{}", serde_json::to_string_pretty(&schema).unwrap());
}
