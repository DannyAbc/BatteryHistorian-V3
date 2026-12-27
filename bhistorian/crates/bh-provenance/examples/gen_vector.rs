//! 生成跨语言身份测试向量（R3-01）：输出固定输入的 source_id 和 record_id。
//! 与 tools/oracle/project_records.py 的 checkin.meta 记录输入一致。
use bh_domain::ids::RecordKind;
use bh_provenance::derive::{record_id_v1, RecordIdInputs};
use bh_provenance::source::source_id_from_content;

fn main() {
    let content = [0xabu8; 32];
    let source_id = source_id_from_content(&content);
    println!("content_sha256={}", hex(&content));
    println!("source_id={}", hex(&source_id.0));

    // 与 Python project_records.py 的 meta 记录一致：annotation / checkin.meta / sv1|c|~|~|~ / [("path","")]
    let inputs = RecordIdInputs {
        source_id: &source_id,
        entry_name: None,
        byte_offset: None,
        line_no: None,
        record_kind: RecordKind::Annotation,
        entity_key: "",
        metric_name: "checkin.meta",
        scope_key: "sv1|c|~|~|~",
        semantic: &[("path", "")],
    };
    let rid = record_id_v1(&inputs);
    println!("record_id={}", hex(&rid.0));

    let scope_charged = bh_domain::scope::AggregationScope::since_charged();
    println!("scope_since_charged={}", scope_charged.scope_key());
}

fn hex(b: &[u8; 32]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}
