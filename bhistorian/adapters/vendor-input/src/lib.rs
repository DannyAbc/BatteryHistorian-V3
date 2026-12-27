//! vendor-input —— 唯一可信厂商数据摄入适配器（ADR-D6 选项 3，P29／M4）。
//!
//! 厂商产物是**数据不是代码**：本适配器不加载、不执行任何厂商代码，无网络、
//! 无动态插件（Design §1/§8.2）；不可信数据按 §8.3 只读、有界预算、schema 校验、
//! 确定性拒绝。运行时使用编译后的 descriptor，不解析外部配置改变行为。
//!
//! 通道口径（P29 decision.md 裁决 1）：`RecordSink` 冻结为 `StandardRecord`
//! （records/v1），红线⑦禁止厂商值进入 records.jsonl——故 `parse_unit` 严格校验后
//! **zero-emit**（sink 输出 0 条 records/v1 记录），扩展文档经类型化 `ingest` 通道
//! （bh-extract 薄委托 → engine → CaseBuilder.set_vendor_extension）入 seal 旁路。
//! trait 链（probe/plan/parse_unit）经注册表集成测试证实（M4 验收项）。
//!
//! 依赖规则（设计 7.2）：bh-adapter-api / bh-vendor / bh-source / bh-domain；
//! **禁止依赖 engine / store / query / UI**。

use std::io::Read;
use std::path::Path;

use bh_adapter_api::{
    AdapterDescriptor, AdapterError, ParseContext, ParsePlan, ParseReport, ParseUnit, ProbeContext,
    ProbeResult, RecordSink, SourceAdapter, SourceView,
};
use bh_domain::ParseQuality;
use bh_source::{SourceBudget, SourceError};
use bh_vendor::{VendorError, VendorIngest, VENDOR_MAX_FILE_BYTES};

/// 适配器稳定标识。
pub const ADAPTER_ID: &str = "vendor-input";
/// 支持的来源类别：vendor-extension/v1 契约文档。
pub const SUPPORTS_VENDOR_EXTENSION: &str = "vendor-extension";
/// probe 有界头部字节数（设计 8.1：probe 只读有界头部/元数据）。
const PROBE_HEAD_BYTES: u64 = 4096;

static DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    adapter_id: ADAPTER_ID,
    version: "0.1.0",
    supports: &[SUPPORTS_VENDOR_EXTENSION],
};

/// 唯一可信厂商数据摄入适配器（无状态，可共享）。
#[derive(Debug, Default, Clone, Copy)]
pub struct VendorInputAdapter;

impl VendorInputAdapter {
    /// 类型化摄入通道（CLI/engine 实际消费路径）：有界读取→严格校验→canonical 身份。
    /// 错误携带精确登记码（SCHEMA_FINGERPRINT_MISMATCH/INPUT_CORRUPT/INPUT_LIMIT/INPUT_IO）。
    pub fn ingest(&self, path: &Path, budget: &SourceBudget) -> Result<VendorIngest, VendorError> {
        let bytes = std::fs::read(path)
            .map_err(|e| VendorError::Io(format!("vendor-extension read: {e}")))?;
        let max = budget.max_total_bytes.min(VENDOR_MAX_FILE_BYTES);
        bh_vendor::ingest_bytes(&bytes, max)
    }
}

/// VendorError → SourceError 最佳拟合（trait 路径 AdapterError 冻结为 Source/InvalidRecord；
/// 类型化路径经 EngineError::Vendor 给精确码；P29 decision.md 裁决 5）。
fn vendor_to_source(e: VendorError) -> SourceError {
    match e {
        VendorError::Io(m) => SourceError::Io { detail: m },
        VendorError::Corrupt(m) => SourceError::InputCorrupt { detail: m },
        VendorError::Limit(m) => SourceError::InputLimit { detail: m },
        VendorError::FingerprintMismatch(m) => SourceError::InputCorrupt {
            detail: format!("schema fingerprint mismatch: {m}"),
        },
        VendorError::UnsupportedFormat(m) => SourceError::UnsupportedFormat { detail: m },
    }
}

impl SourceAdapter for VendorInputAdapter {
    fn descriptor(&self) -> &AdapterDescriptor {
        &DESCRIPTOR
    }

    fn probe(&self, src: &SourceView, ctx: &ProbeContext) -> ProbeResult {
        // 只读有界探测：头部字节找 format 标记；最终可解析性以 parse_unit 为准。
        let limit = ctx.budget.max_total_bytes.min(PROBE_HEAD_BYTES);
        let mut head = Vec::new();
        let read_ok = std::fs::File::open(&src.path)
            .and_then(|mut f| f.by_ref().take(limit).read_to_end(&mut head))
            .is_ok();
        let marker = b"vendor-extension/v1";
        let hit = read_ok && head.windows(marker.len()).any(|w| w == marker);
        if hit {
            ProbeResult {
                supported: true,
                matched: Some(SUPPORTS_VENDOR_EXTENSION),
            }
        } else {
            ProbeResult {
                supported: false,
                matched: None,
            }
        }
    }

    fn plan(&self, src: &SourceView, plan: &mut ParsePlan) -> Result<(), AdapterError> {
        // 整份契约文档为一个解析单元。
        plan.units.push(ParseUnit {
            kind: SUPPORTS_VENDOR_EXTENSION,
            source: src.clone(),
        });
        Ok(())
    }

    fn parse_unit(
        &self,
        unit: &ParseUnit,
        _sink: &mut dyn RecordSink,
        ctx: &ParseContext,
    ) -> Result<ParseReport, AdapterError> {
        // 严格校验（schema/预算/provenance/指纹/登记码）；扩展数据非 records/v1 →
        // zero-emit（红线⑦：厂商值不得进入 records.jsonl；decision.md 裁决 1）。
        let ing = self
            .ingest(&unit.source.path, &ctx.budget)
            .map_err(|e| AdapterError::Source(vendor_to_source(e)))?;
        Ok(ParseReport {
            records_emitted: 0,
            parse: ParseQuality::Complete,
            issues: ing.document.total_gaps() as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_adapter_api::VecSink;

    fn valid_doc_json() -> String {
        format!(
            r#"{{"format":"vendor-extension/v1","schema_fingerprint":"{}","vendor_id":"synthetic-vendor","adapter_version":"0.1.0","provenance":{{"source_form":"sidecar_file","sample_origin":"synthetic_sanitized","collected_at":"2026-11-13","section_name":null}},"nature":"vendor_reported","calibrated":false,"series":[{{"metric_name":"battery.current_avg","entity_ref":"hardware:battery","unit":"uA","clock":"wall_clock","epoch":"unix_us","valid_from":1763000000000000,"valid_to":1763003600000000,"samples":[{{"t":1763000000000000,"value":-120000}},{{"t":1763003600000000,"value":-110000}}],"gaps":[],"reason_code":"VENDOR_EXTENSION"}}]}}"#,
            bh_vendor::vendor_extension_schema_fingerprint()
        )
    }

    fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vendor-input-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vendor.json");
        std::fs::write(&path, content).unwrap();
        path
    }

    /// 经 trait 对象走完整 probe→plan→parse_unit 链（M4：独立构建测试，不依赖 engine）。
    fn run_adapter(path: &Path) -> (ParseReport, Vec<bh_record::StandardRecord>) {
        let adapter: &dyn SourceAdapter = &VendorInputAdapter;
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
        assert!(probe.supported, "probe 必须命中 vendor-extension 来源");
        assert_eq!(probe.matched, Some(SUPPORTS_VENDOR_EXTENSION));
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
        let d = VendorInputAdapter.descriptor();
        assert_eq!(d.adapter_id, ADAPTER_ID);
        assert!(d.supports.contains(&SUPPORTS_VENDOR_EXTENSION));
    }

    #[test]
    fn trait_chain_zero_emit_and_idempotent() {
        let input = temp_file("happy", &valid_doc_json());
        let (report, records) = run_adapter(&input);
        assert_eq!(
            report.records_emitted, 0,
            "扩展数据非 records/v1 → zero-emit"
        );
        assert!(
            records.is_empty(),
            "厂商值不得经 sink 进入 records/v1（红线⑦）"
        );
        assert_eq!(report.parse, ParseQuality::Complete);
        assert_eq!(report.issues, 0);
        // 同一 unit 重试幂等（设计 8.1）
        let (report2, records2) = run_adapter(&input);
        assert_eq!(report, report2);
        assert_eq!(records, records2);
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn typed_ingest_happy_and_fingerprint_code() {
        let input = temp_file("ingest", &valid_doc_json());
        let ing = VendorInputAdapter
            .ingest(&input, &SourceBudget::default())
            .unwrap();
        assert_eq!(ing.source_id.len(), 64);
        assert_eq!(ing.document.series.len(), 1);
        // 错指纹 → 精确登记码（类型化路径）
        let bad = valid_doc_json().replace(
            &bh_vendor::vendor_extension_schema_fingerprint(),
            &"0".repeat(64),
        );
        let bad_path = temp_file("badfp", &bad);
        let e = VendorInputAdapter
            .ingest(&bad_path, &SourceBudget::default())
            .unwrap_err();
        assert_eq!(e.code(), "SCHEMA_FINGERPRINT_MISMATCH");
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
        std::fs::remove_dir_all(bad_path.parent().unwrap()).unwrap();
    }

    #[test]
    fn probe_misses_without_marker() {
        let input = temp_file("miss", "{\"format\":\"something-else\"}");
        let adapter = VendorInputAdapter;
        let probe = adapter.probe(
            &SourceView {
                path: input.clone(),
            },
            &ProbeContext {
                budget: SourceBudget::default(),
            },
        );
        assert!(!probe.supported);
        assert_eq!(probe.matched, None);
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn parse_unit_error_is_registered_code() {
        let bad = valid_doc_json().replace(
            &bh_vendor::vendor_extension_schema_fingerprint(),
            &"0".repeat(64),
        );
        let input = temp_file("badfp2", &bad);
        let adapter: &dyn SourceAdapter = &VendorInputAdapter;
        let mut plan = ParsePlan::default();
        let src = SourceView {
            path: input.clone(),
        };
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
        // trait 路径最佳拟合（decision.md 裁决 5）：登记码 INPUT_CORRUPT，失败不输出记录
        assert_eq!(err.code(), "INPUT_CORRUPT");
        assert!(sink.records.is_empty());
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn parse_unit_budget_enforced() {
        let input = temp_file("budget", &valid_doc_json());
        let adapter: &dyn SourceAdapter = &VendorInputAdapter;
        let mut plan = ParsePlan::default();
        let src = SourceView {
            path: input.clone(),
        };
        adapter.plan(&src, &mut plan).unwrap();
        let budget = SourceBudget {
            max_total_bytes: 10,
            ..Default::default()
        };
        let mut sink = VecSink::default();
        let err = adapter
            .parse_unit(&plan.units[0], &mut sink, &ParseContext { budget })
            .unwrap_err();
        assert_eq!(err.code(), "INPUT_LIMIT");
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }
}
