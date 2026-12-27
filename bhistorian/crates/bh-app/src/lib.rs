//! bh-app（设计 7.2）：内置适配器注册与应用组装骨架。
//!
//! ADR-D6 M1 收尾批：立适配器注册骨架。新增适配器只需在 `builtin_adapters` 注册，
//! 经 `bh-adapter-api` 的 `SourceAdapter` trait 被应用组装消费——
//! **集成不修改 engine/query/UI**（设计 7.2 / M4 验收项，在 M1 即可测试）。

use bh_adapter_api::SourceAdapter;

/// 内置适配器注册表（设计 8.2：随应用构建、经审核的可信代码）。
///
/// P29／M4（ADR-D6）：第 2 适配器 vendor-input 已注册（厂商产物是数据不是代码，
/// 经唯一可信适配器摄入；集成不修改 engine/query/UI）。
pub fn builtin_adapters() -> Vec<Box<dyn SourceAdapter>> {
    vec![
        Box::new(aosp_bugreport::AospBugreportAdapter),
        Box::new(vendor_input::VendorInputAdapter),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_adapter_api::{ParseContext, ParsePlan, ProbeContext, SourceView, VecSink};
    use bh_source::SourceBudget;
    use std::path::Path;

    const MINI_REPORT: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,36,216,DP11.261016.003,DP11.261016.003\n\
9,0,l,bt,0,32135904,1848142,35165931,4878169,1793685561228,31683239,1395478,4598,4580000,4588000,0\n\
9,0,l,zzz,1,2,3\n\
------ SECTION DUMPSYS ------\n\
some dump content\n";

    fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bh-app-integ-{}-{}-{}",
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

    #[test]
    fn registry_contains_aosp_adapter() {
        let adapters = builtin_adapters();
        assert_eq!(adapters.len(), 2);
        assert_eq!(adapters[0].descriptor().adapter_id, "aosp-bugreport");
        assert_eq!(adapters[1].descriptor().adapter_id, "vendor-input");
    }

    /// P29／M4：vendor-input 经注册表 trait 集成（probe→plan→parse_unit，zero-emit；
    /// 证实「集成不修改 engine/query/UI」——适配器独立构建测试）。
    #[test]
    fn registry_vendor_adapter_trait_chain() {
        let doc = format!(
            r#"{{"format":"vendor-extension/v1","schema_fingerprint":"{}","vendor_id":"synthetic-vendor","adapter_version":"0.1.0","provenance":{{"source_form":"sidecar_file","sample_origin":"synthetic_sanitized","collected_at":"2026-11-13","section_name":null}},"nature":"vendor_reported","calibrated":false,"series":[{{"metric_name":"battery.current_avg","entity_ref":"hardware:battery","unit":"uA","clock":"wall_clock","epoch":"unix_us","valid_from":1763000000000000,"valid_to":1763003600000000,"samples":[{{"t":1763000000000000,"value":-120000}}],"gaps":[],"reason_code":"VENDOR_EXTENSION"}}]}}"#,
            bh_vendor::vendor_extension_schema_fingerprint()
        );
        let input = temp_file("vendor", &doc);
        let adapters = builtin_adapters();
        let adapter = adapters
            .iter()
            .find(|a| a.descriptor().adapter_id == "vendor-input")
            .expect("vendor-input 必须已注册");
        let budget = SourceBudget::default();
        let src = SourceView {
            path: input.clone(),
        };
        let probe = adapter.probe(
            &src,
            &ProbeContext {
                budget: budget.clone(),
            },
        );
        assert!(probe.supported);
        let mut plan = ParsePlan::default();
        adapter.plan(&src, &mut plan).unwrap();
        let mut sink = VecSink::default();
        let report = adapter
            .parse_unit(&plan.units[0], &mut sink, &ParseContext { budget })
            .unwrap();
        assert_eq!(report.records_emitted, 0, "扩展数据非 records/v1");
        assert!(sink.records.is_empty());
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    /// 经注册表 + trait 对象集成适配器，与 engine 公共出口逐记录等价。
    /// engine 仅作黑盒消费（公共 API），集成过程不修改 engine/query/UI。
    fn assert_adapter_matches_engine(path: &Path) {
        let adapters = builtin_adapters();
        let adapter = adapters
            .iter()
            .find(|a| a.descriptor().adapter_id == "aosp-bugreport")
            .expect("注册表必须含 aosp-bugreport");
        let budget = SourceBudget::default();
        let src = SourceView {
            path: path.to_path_buf(),
        };
        assert!(
            adapter
                .probe(
                    &src,
                    &ProbeContext {
                        budget: budget.clone()
                    }
                )
                .supported
        );
        let mut plan = ParsePlan::default();
        adapter.plan(&src, &mut plan).unwrap();
        let mut sink = VecSink::default();
        let report = adapter
            .parse_unit(
                &plan.units[0],
                &mut sink,
                &ParseContext {
                    budget: budget.clone(),
                },
            )
            .unwrap();

        let engine_out = bh_engine::extract_records(path, &budget).unwrap();
        assert_eq!(
            sink.records, engine_out.envelope.records,
            "适配器集成输出必须与 engine 公共出口逐记录一致（零语义漂移）"
        );
        assert_eq!(report.parse, engine_out.parse);
        assert_eq!(
            report.records_emitted,
            engine_out.envelope.records.len() as u64
        );
    }

    #[test]
    fn integration_matches_engine_on_mini_report() {
        let input = temp_file("mini", MINI_REPORT);
        assert_adapter_matches_engine(&input);
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn integration_matches_engine_on_real_fixture() {
        const MATE40P: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testdata/bugreport/mate40p-a12.checkin.scrubbed.txt"
        );
        assert_adapter_matches_engine(Path::new(MATE40P));
    }
}
