//! aosp-bugreport —— 内置 AOSP bugreport 适配器（设计 8.2：随应用构建的可信代码）。
//!
//! ADR-D6 M1 收尾批：把现有 AOSP checkin 解析包装为**第 1 个适配器**。
//! 编排单一事实源 = `bh-extract`（与 engine 同一份代码 → 零语义漂移，等价性由构造保证）。
//! 本适配器不改语义、不动 golden；使「集成不修改 engine/query/UI」在 M1 即可测试。
//!
//! 依赖规则（设计 7.2）：bh-adapter-api / bh-extract / bh-source / bh-record / bh-domain /
//! bh-provenance；**禁止依赖 engine / store / query / UI**。

use std::path::Path;

use bh_adapter_api::{
    AdapterDescriptor, AdapterError, ParseContext, ParsePlan, ParseReport, ParseUnit, ProbeContext,
    ProbeResult, RecordSink, SourceAdapter, SourceView,
};
use bh_source::{ContainerKind, SourceBudget};

/// 适配器稳定标识。
pub const ADAPTER_ID: &str = "aosp-bugreport";
/// 支持的来源类别：AOSP bugreport / 裸 checkin 的 records/v1 投影。
pub const SUPPORTS_CHECKIN: &str = "aosp-bugreport-checkin";

static DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    adapter_id: ADAPTER_ID,
    version: "0.1.0",
    supports: &[SUPPORTS_CHECKIN],
};

/// 内置 AOSP bugreport 适配器（无状态，可共享）。
#[derive(Debug, Default, Clone, Copy)]
pub struct AospBugreportAdapter;

impl SourceAdapter for AospBugreportAdapter {
    fn descriptor(&self) -> &AdapterDescriptor {
        &DESCRIPTOR
    }

    fn probe(&self, src: &SourceView, ctx: &ProbeContext) -> ProbeResult {
        // 只读有界探测（设计 8.1）：sniff 容器 + 定位 CHECKIN BATTERYSTATS 段。
        // probe 是有界提示，最终可解析性以 parse_unit 为准（与 extract_records 同口径）。
        if probe_checkin(&src.path, &ctx.budget) {
            ProbeResult {
                supported: true,
                matched: Some(SUPPORTS_CHECKIN),
            }
        } else {
            ProbeResult {
                supported: false,
                matched: None,
            }
        }
    }

    fn plan(&self, src: &SourceView, plan: &mut ParsePlan) -> Result<(), AdapterError> {
        // 骨架：整份 checkin 投影为一个解析单元。
        plan.units.push(ParseUnit {
            kind: SUPPORTS_CHECKIN,
            source: src.clone(),
        });
        Ok(())
    }

    fn parse_unit(
        &self,
        unit: &ParseUnit,
        sink: &mut dyn RecordSink,
        ctx: &ParseContext,
    ) -> Result<ParseReport, AdapterError> {
        // 委托单一事实源 bh-extract（与 engine 同一份编排）；只通过 sink 输出。
        let outcome =
            bh_extract::extract_records(&unit.source.path, &ctx.budget).map_err(|e| match e {
                bh_extract::ExtractError::Source(s) => AdapterError::Source(s),
                bh_extract::ExtractError::InvalidRecord(m) => AdapterError::InvalidRecord(m),
            })?;
        let records_emitted = outcome.envelope.records.len() as u64;
        let issues = outcome.stats.skipped as u64 + outcome.package_errors.len() as u64;
        let parse = outcome.parse;
        for record in outcome.envelope.records {
            sink.push(record);
        }
        Ok(ParseReport {
            records_emitted,
            parse,
            issues,
        })
    }
}

/// 有界探测：容器 sniff + CHECKIN BATTERYSTATS 段定位（不做投影）。
fn probe_checkin(path: &Path, budget: &SourceBudget) -> bool {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => return false,
    };
    if bytes.is_empty() || bytes.len() as u64 > budget.max_total_bytes {
        return false;
    }
    let name = bh_source::source_display_name(path);
    match bh_source::sniff_kind(&bytes[..4.min(bytes.len())]) {
        Ok(ContainerKind::Zip) => {
            match bh_source::read_zip_main_entry(std::io::Cursor::new(&bytes[..]), &name, budget) {
                Ok(main) => text_has_checkin(&main.bytes, &main.name, budget),
                Err(_) => false,
            }
        }
        Ok(ContainerKind::Text) => text_has_checkin(&bytes, &name, budget),
        Err(_) => false,
    }
}

/// 文本来源是否含 checkin 段：bugreport 走段定位；裸 checkin 回退 scan（有界提示）。
fn text_has_checkin(bytes: &[u8], name: &str, budget: &SourceBudget) -> bool {
    match bh_source::open_text(bytes, name, budget) {
        Ok(opened) => bh_source::checkin_byte_range(&opened.scan).is_some(),
        // 裸 checkin（无 dumpstate 头）：scan 成功为有界提示，精确判定交由 parse_unit。
        Err(_) => bh_source::scan_reader(bytes, budget).is_ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_adapter_api::VecSink;
    use bh_domain::ParseQuality;

    const MINI_REPORT: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,36,216,DP11.261016.003,DP11.261016.003\n\
9,0,l,bt,0,32135904,1848142,35165931,4878169,1793685561228,31683239,1395478,4598,4580000,4588000,0\n\
9,0,l,zzz,1,2,3\n\
------ SECTION DUMPSYS ------\n\
some dump content\n";

    const BARE_CHECKIN: &str = "9,0,i,vers,35,200,X,Y\n\
9,1000,l,ble,0,1181534,0.0,0.0,173276\n";

    const NO_CHECKIN_REPORT: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ SECTION DUMPSYS (batterystats) ------\n\
x\n";

    fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aosp-adapter-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("input.txt");
        std::fs::write(&path, content).unwrap();
        path
    }

    /// 经 trait 对象走完整 probe→plan→parse_unit 链，收集 sink 记录。
    fn run_adapter(path: &Path) -> (ParseReport, Vec<bh_record::StandardRecord>) {
        let adapter: &dyn SourceAdapter = &AospBugreportAdapter;
        let budget = SourceBudget::default();
        let src = SourceView {
            path: path.to_path_buf(),
        };
        let probe = adapter.probe(
            &src,
            &ProbeContext {
                budget: budget.clone(),
            },
        );
        assert!(probe.supported, "probe 必须命中 checkin 来源");
        let mut plan = ParsePlan::default();
        adapter.plan(&src, &mut plan).unwrap();
        assert_eq!(plan.units.len(), 1);
        let mut sink = VecSink::default();
        let report = adapter
            .parse_unit(&plan.units[0], &mut sink, &ParseContext { budget })
            .unwrap();
        (report, sink.records)
    }

    #[test]
    fn descriptor_identity_and_supports() {
        let d = AospBugreportAdapter.descriptor();
        assert_eq!(d.adapter_id, ADAPTER_ID);
        assert!(d.supports.contains(&SUPPORTS_CHECKIN));
    }

    /// 等价性（构造性）：适配器 sink 输出 == bh-extract 信封记录（逐记录一致）。
    #[test]
    fn parse_unit_matches_extract_on_mini_report() {
        let input = temp_file("mini", MINI_REPORT);
        let (report, records) = run_adapter(&input);
        let reference = bh_extract::extract_records(&input, &SourceBudget::default()).unwrap();
        assert_eq!(
            records, reference.envelope.records,
            "适配器输出必须与编排逐记录一致"
        );
        assert_eq!(report.records_emitted, records.len() as u64);
        assert_eq!(report.parse, reference.parse);
        assert_eq!(report.parse, ParseQuality::Partial, "zzz 跳过行 → Partial");
        assert!(report.issues > 0, "跳过行计入 issues");
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn parse_unit_matches_extract_on_bare_checkin() {
        let input = temp_file("bare", BARE_CHECKIN);
        let (report, records) = run_adapter(&input);
        let reference = bh_extract::extract_records(&input, &SourceBudget::default()).unwrap();
        assert_eq!(records, reference.envelope.records);
        assert_eq!(report.parse, reference.parse);
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    /// 真实脱敏 fixture 等价（mate40p-a12）：适配器与编排逐记录一致。
    #[test]
    fn parse_unit_matches_extract_on_real_fixture() {
        const MATE40P: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testdata/bugreport/mate40p-a12.checkin.scrubbed.txt"
        );
        let path = Path::new(MATE40P);
        let (report, records) = run_adapter(path);
        let reference = bh_extract::extract_records(path, &SourceBudget::default()).unwrap();
        assert_eq!(records, reference.envelope.records);
        assert_eq!(report.parse, reference.parse);
        assert_eq!(report.parse, ParseQuality::Partial);
    }

    /// 同一 unit 重试幂等（设计 8.1）：两次 parse_unit 输出逐记录一致。
    #[test]
    fn parse_unit_retry_is_idempotent() {
        let input = temp_file("idem", MINI_REPORT);
        let (_, first) = run_adapter(&input);
        let (_, second) = run_adapter(&input);
        assert_eq!(first, second, "同一 unit 重试必须幂等");
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn probe_detects_checkin_section() {
        let adapter = AospBugreportAdapter;
        let budget = SourceBudget::default();
        let with = temp_file("with", MINI_REPORT);
        let without = temp_file("without", NO_CHECKIN_REPORT);
        let ctx = ProbeContext { budget };
        let hit = adapter.probe(&SourceView { path: with.clone() }, &ctx);
        assert!(hit.supported);
        assert_eq!(hit.matched, Some(SUPPORTS_CHECKIN));
        let miss = adapter.probe(
            &SourceView {
                path: without.clone(),
            },
            &ctx,
        );
        assert!(!miss.supported, "缺 CHECKIN 段的 bugreport 不得命中");
        assert_eq!(miss.matched, None);
        std::fs::remove_dir_all(with.parent().unwrap()).unwrap();
        std::fs::remove_dir_all(without.parent().unwrap()).unwrap();
    }

    /// 缺 CHECKIN 段：parse_unit 报 UNSUPPORTED_FORMAT（不虚构记录、不静默成功）。
    #[test]
    fn parse_unit_rejects_report_without_checkin() {
        let input = temp_file("nocheckin", NO_CHECKIN_REPORT);
        let adapter = AospBugreportAdapter;
        let src = SourceView {
            path: input.clone(),
        };
        let mut plan = ParsePlan::default();
        adapter.plan(&src, &mut plan).unwrap();
        let mut sink = VecSink::default();
        let err = adapter
            .parse_unit(
                &plan.units[0],
                &mut sink,
                &ParseContext {
                    budget: SourceBudget::default(),
                },
            )
            .unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        assert!(sink.records.is_empty(), "失败不得输出记录");
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }
}
