//! 小米 MCA `charge_logger` 族：CSV + charge_log + mca_log，输入是 bugreport 内的
//! `charge_logger.tar`（06 §2、07 §1–§3）。按内容签名识别，不按机型。

pub mod charge_log;
pub mod csv;
pub mod mca_log;

use crate::clock::Zone;
use crate::error::ConvertError;
use crate::input::{InputBundle, SourceFile};
use crate::ir::{IrBundle, NotEmitted};
use crate::probe::{status_from_sources, FamilyHit, FamilyStatus};
use crate::registry::Decoder;

pub const FAMILY: &str = "xiaomi.mca";
pub const VENDOR_ID: &str = "xiaomi";

pub struct XiaomiMca;

impl Decoder for XiaomiMca {
    fn family(&self) -> &'static str {
        FAMILY
    }

    fn vendor_id(&self) -> &'static str {
        VENDOR_ID
    }

    fn section_name(&self) -> &'static str {
        crate::input::TAR_MEMBER
    }

    fn probe(&self, bundle: &InputBundle) -> FamilyHit {
        let mut sources = Vec::new();
        let mut evidence = Vec::new();
        if let Some(f) = csv::find(bundle) {
            let e = csv::evidence(f);
            evidence.push(format!(
                "{}: 17 列表头{}",
                e.name,
                if e.header_ok { "匹配" } else { "不符" }
            ));
            sources.push(e);
        }
        for f in charge_log::find(bundle) {
            let e = charge_log::evidence(f);
            evidence.push(format!(
                "{}: 40 列表头{}，{} 行",
                e.name,
                if e.header_ok { "匹配" } else { "不符" },
                e.rows
            ));
            sources.push(e);
        }
        for f in mca_log::find(bundle) {
            let e = mca_log::evidence(f);
            evidence.push(format!(
                "{}: {} 行 fg_update_status:3151/3375",
                e.name, e.rows
            ));
            sources.push(e);
        }
        FamilyHit {
            family: FAMILY,
            status: status_from_sources(&sources),
            evidence,
            sources,
        }
    }

    fn decode(&self, bundle: &InputBundle, zone: Option<&Zone>) -> Result<IrBundle, ConvertError> {
        let hit = self.probe(bundle);
        if hit.status == FamilyStatus::Absent {
            return Err(ConvertError::undecodable(format!(
                "未发现 {FAMILY} 的任何内容签名"
            )));
        }
        let decodable = |name: &str| hit.sources.iter().any(|s| s.name == name && s.header_ok);
        let csv_file = csv::find(bundle).filter(|f| decodable(&f.name));
        let charge_files: Vec<&SourceFile> = charge_log::find(bundle)
            .into_iter()
            .filter(|f| decodable(&f.name))
            .collect();
        let mca_files: Vec<&SourceFile> = mca_log::find(bundle)
            .into_iter()
            .filter(|f| decodable(&f.name))
            .collect();
        // CSV 与 mca_log 是本地时间；charge_log 行内是 UTC。只按可解码的来源判定是否需要时区。
        let needs_zone = csv_file.is_some() || !mca_files.is_empty();
        let zone: Option<&Zone> = if needs_zone {
            Some(zone.ok_or_else(|| {
                ConvertError::usage(
                    "输入含本地时间源（CSV / mca_log），必须用 --timezone 指定 IANA 时区，如 Asia/Shanghai",
                )
            })?)
        } else {
            None
        };
        let mut out = IrBundle::new(FAMILY);
        // 表头不符的来源不产出数据，逐个记入报告（不支持的格式版本）。
        for s in hit
            .sources
            .iter()
            .filter(|s| !s.header_ok && s.kind != mca_log::KIND)
        {
            out.not_emitted.push(NotEmitted {
                source: s.kind,
                field: s.name.clone(),
                reason: "header_mismatch",
                detail: "表头与已知版本不符（不支持的格式版本）".into(),
                evidence: format!("{}:1", s.name),
            });
            out.warnings.push(format!(
                "{}: 表头不匹配，已跳过（不支持的格式版本）",
                s.name
            ));
        }
        let all_csvs = csv::find_all(bundle);
        if all_csvs.len() >= 2 {
            let names: Vec<&str> = all_csvs.iter().map(|f| f.name.as_str()).collect();
            match csv_file {
                Some(sel) => {
                    let skipped: Vec<&str> = all_csvs
                        .iter()
                        .map(|f| f.name.as_str())
                        .filter(|n| *n != sel.name)
                        .collect();
                    out.warnings.push(format!(
                        "检测到 {} 个 charge_logger_a*.csv，仅解码 {}，未解码 {}（多段日志可能漏采；全部 CSV：{}）",
                        all_csvs.len(),
                        sel.name,
                        skipped.join("、"),
                        names.join("、")
                    ));
                }
                None => {
                    out.warnings.push(format!(
                        "检测到 {} 个 charge_logger_a*.csv（{}），首个 CSV 表头不符或不可解码，其余 CSV 亦未解码（可能漏采）",
                        all_csvs.len(),
                        names.join("、")
                    ));
                }
            }
        }
        if let Some(f) = csv_file {
            csv::decode(f, zone.expect("CSV 存在时必有时区"), &mut out)?;
        }
        for f in charge_files {
            charge_log::decode(f, zone, &mut out)?;
        }
        for f in mca_files {
            mca_log::decode(f, zone.expect("mca_log 存在时必有时区"), &mut out)?;
        }
        if out.series.iter().all(|s| s.samples.is_empty()) {
            return Err(ConvertError::undecodable(format!(
                "{FAMILY} 命中，但没有可解码的数据（表头不匹配或无采样）"
            )));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembler::{assemble, ProvenanceSpec};
    use crate::input::{
        bundle_from_tar, load_input, test_support::tar_end, test_support::tar_member, InputBundle,
        InputKind, SourceFile,
    };
    use crate::ir::SignConvention;
    use std::path::PathBuf;

    const BASE: i64 = 1_767_315_600_000_000; // 2026-01-02T01:00:00Z

    fn fixture_dir() -> PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/vendor/convert/mca-synthetic")
    }

    fn read_fixture(rel: &str) -> Vec<u8> {
        std::fs::read(fixture_dir().join(rel)).unwrap()
    }

    fn zone() -> Zone {
        Zone::parse("Asia/Shanghai").unwrap()
    }

    fn prov() -> ProvenanceSpec<'static> {
        ProvenanceSpec {
            vendor_id: VENDOR_ID,
            sample_origin: "synthetic_sanitized",
            collected_at: None,
            section_name: crate::input::TAR_MEMBER,
        }
    }

    fn tar_bytes(mutate_csv: Option<&[u8]>, skip: &[&str]) -> Vec<u8> {
        let mut bytes = tar_member("./", b'5', b"");
        let csv = mutate_csv.map_or_else(|| read_fixture("charge_logger_a.csv"), <[u8]>::to_vec);
        if !skip.contains(&"csv") {
            bytes.extend(tar_member("./charge_logger_a.csv", b'0', &csv));
        }
        bytes.extend(tar_member("./charge_log", b'5', b""));
        if !skip.contains(&"charge_log") {
            let log = read_fixture("charge_log/charge_log_260102_090000.log");
            bytes.extend(tar_member(
                "./charge_log/charge_log_260102_090000.log",
                b'0',
                &log,
            ));
        }
        if !skip.contains(&"mca_log") {
            let log = read_fixture("mca_log/mca_log_00_260102_090000.log");
            bytes.extend(tar_member(
                "./mca_log/mca_log_00_260102_090000.log",
                b'0',
                &log,
            ));
        }
        bytes.extend(tar_end());
        bytes
    }

    fn tar_bundle(bytes: &[u8]) -> InputBundle {
        bundle_from_tar(bytes, InputKind::ChargeLoggerTar, "charge_logger.tar").unwrap()
    }

    #[test]
    fn multiple_csv_files_emit_explicit_partial_coverage_warning() {
        let csv = read_fixture("charge_logger_a.csv");
        let single = tar_bundle(&tar_bytes(None, &["charge_log", "mca_log"]));
        let single_out = XiaomiMca.decode(&single, Some(&zone())).unwrap();
        assert!(!single_out
            .warnings
            .iter()
            .any(|w| w.contains("多段日志可能漏采")));

        let mut bytes = tar_member("./", b'5', b"");
        bytes.extend(tar_member("./charge_logger_a.csv", b'0', &csv));
        bytes.extend(tar_member("./charge_logger_a_2.csv", b'0', &csv));
        bytes.extend(tar_end());
        let double = tar_bundle(&bytes);
        let out = XiaomiMca.decode(&double, Some(&zone())).unwrap();
        let warn = out
            .warnings
            .iter()
            .find(|w| w.contains("多段日志可能漏采"))
            .expect("多 CSV 必须给出漏采警告");
        assert!(warn.contains("仅解码 charge_logger_a.csv"), "{warn}");
        assert!(warn.contains("未解码 charge_logger_a_2.csv"), "{warn}");
        assert_eq!(
            format!("{:?}", out.series),
            format!("{:?}", single_out.series),
            "多 CSV 提示只加警告，解码数据与单 CSV 保持一致"
        );
    }

    fn expected_names() -> Vec<String> {
        let mut n: Vec<String> = [
            "capacity",
            "temp",
            "voltage_now",
            "current_now",
            "bms_chg_full",
            "bms_resistance",
            "bms_cycle_count",
            "battery_soh",
            "screen_state",
            "thermal_level",
        ]
        .iter()
        .map(|c| format!("mca.csv.{c}"))
        .collect();
        n.extend(
            [
                "vbus", "ibus", "uisoc", "volt", "curr", "rm", "fcc", "qmax", "temp", "rsoc",
                "soh", "cp_vusb", "cp_vbus", "cp_ibus", "cp_vbat", "cp_vout",
            ]
            .iter()
            .map(|c| format!("mca.charge_log.{c}")),
        );
        n.extend(
            [
                "ui_soc",
                "current",
                "rsoc",
                "voltage",
                "temp",
                "cc",
                "rm",
                "raw_soc",
                "mapped_soc",
            ]
            .iter()
            .map(|c| format!("mca.fg.{c}")),
        );
        n.push(bh_vendor::VENDOR_CURRENT_CHARGING_NEGATIVE_METRIC.to_string());
        n.sort();
        n
    }

    #[test]
    fn fixture_directory_and_tar_probe_matched_and_decode_36_series() {
        let dir = load_input(&fixture_dir()).unwrap();
        let tar = tar_bundle(&tar_bytes(None, &[]));
        assert_eq!(dir.kind, InputKind::Directory);
        assert_eq!(dir.files.len(), 3);
        assert_eq!(
            dir.sha256, tar.sha256,
            "目录布局与 tar 装载得到同一内容身份"
        );
        for bundle in [&dir, &tar] {
            let hit = XiaomiMca.probe(bundle);
            assert_eq!(hit.status, FamilyStatus::Matched);
            assert_eq!(hit.sources.len(), 3);
            let ir = XiaomiMca.decode(bundle, Some(&zone())).unwrap();
            // IR 保持解码顺序（csv → charge_log → fg）；字典序由组装器负责。
            let mut names: Vec<&str> = ir.with_samples().map(|s| s.metric_name.as_str()).collect();
            names.sort_unstable();
            assert_eq!(names, expected_names());
            assert_eq!(ir.series.len(), 36, "不应有空的候选 series");
            let total: usize = ir.with_samples().map(|s| s.samples.len()).sum();
            assert_eq!(total, 156);
        }
    }

    #[test]
    fn sidecar_values_units_and_clock_anchoring() {
        let ir = XiaomiMca
            .decode(&tar_bundle(&tar_bytes(None, &[])), Some(&zone()))
            .unwrap();
        let got = assemble(&ir, &prov()).unwrap();
        let doc = got.document;
        let names: Vec<&str> = doc.series.iter().map(|s| s.metric_name.as_str()).collect();
        assert_eq!(names, expected_names());
        let s = |name: &str| doc.series.iter().find(|s| s.metric_name == name).unwrap();
        let samples = |name: &str| -> Vec<(i64, i64)> {
            s(name).samples.iter().map(|p| (p.t, p.value)).collect()
        };
        // AC5：CSV 本地 09:00:00 = 01:00:00Z；charge_log（UTC）与 mca（本地）首行为同一时刻。
        assert_eq!(samples("mca.csv.voltage_now")[0], (BASE, 4100));
        assert_eq!(samples("mca.charge_log.volt")[0], (BASE + 5_000_000, 4100));
        assert_eq!(samples("mca.fg.voltage")[0], (BASE + 5_000_000, 4100));
        // AC4：单位、比例与精确值。
        assert_eq!(samples("mca.csv.temp")[0], (BASE, 250));
        assert_eq!(s("mca.csv.temp").unit, "deci_celsius");
        assert_eq!(s("mca.csv.bms_resistance").unit, "mOhm");
        assert_eq!(s("mca.fg.raw_soc").unit, "centi_percent");
        assert_eq!(s("mca.fg.current").unit, "uA");
        assert_eq!(s("mca.charge_log.rm").unit, "mAh");
        assert_eq!(s("mca.fg.rm").unit, "uAh");
        let mapped: Vec<i64> = s("mca.fg.mapped_soc")
            .samples
            .iter()
            .map(|p| p.value)
            .collect();
        assert_eq!(mapped, [4921, 4925]);
        let mapped_t: Vec<i64> = s("mca.fg.mapped_soc").samples.iter().map(|p| p.t).collect();
        assert_eq!(mapped_t, [BASE + 5_005_000, BASE + 15_005_000]);
        // 符号保留原值：三处电池电流同号（充电为负），输入侧 Ibus 为正。
        assert_eq!(samples("mca.charge_log.curr")[0].1, -500);
        assert_eq!(samples("mca.fg.current")[0].1, -500_000);
        assert_eq!(samples("mca.csv.current_now")[0].1, -500);
        assert_eq!(samples("mca.charge_log.ibus")[0].1, 500);
        let conv = |name: &str| {
            ir.with_samples()
                .find(|s| s.metric_name == name)
                .unwrap()
                .sign_convention
        };
        assert_eq!(
            conv("mca.charge_log.curr"),
            SignConvention::ChargingNegative
        );
        assert_eq!(conv("mca.charge_log.ibus"), SignConvention::InputPositive);
        assert_eq!(
            conv("mca.charge_log.cp_ibus"),
            SignConvention::InputPositive
        );
        assert_eq!(conv("mca.fg.current"), SignConvention::ChargingNegative);
        // 报告标出常量 series（真机样本中电荷泵 5 列恒为 0）。
        let reps = crate::report::series_reports(&ir, &got.outcomes);
        let constant = |name: &str| {
            reps.iter()
                .find(|r| r.metric_name == name)
                .unwrap()
                .constant_value
        };
        assert_eq!(constant("mca.charge_log.fcc"), Some(4400));
        assert_eq!(constant("mca.charge_log.cp_ibus"), Some(0));
        assert_eq!(constant("mca.charge_log.volt"), None);
        // entity_ref 词表。
        assert_eq!(s("mca.charge_log.vbus").entity_ref, "hardware:charger");
        assert_eq!(s("mca.charge_log.cp_ibus").entity_ref, "hardware:charger");
        assert_eq!(s("mca.charge_log.volt").entity_ref, "hardware:battery");
        assert_eq!(s("mca.csv.capacity").entity_ref, "hardware:battery");
        // provenance（07 §5）与 collected_at = 最大采样时刻。
        let p = &doc.provenance;
        assert_eq!(doc.vendor_id, "xiaomi");
        assert_eq!(p.sample_origin, "synthetic_sanitized");
        assert_eq!(p.section_name.as_deref(), Some("charge_logger.tar"));
        assert_eq!(
            (p.collected_at.as_str(), got.collected_at_origin),
            ("2026-01-02T01:01:00Z", "max_sample")
        );
        assert!(!doc.calibrated);
        assert_eq!(doc.adapter_version, crate::CONVERTER_VERSION);
        assert_eq!(
            doc.schema_fingerprint,
            bh_vendor::vendor_extension_schema_fingerprint()
        );
        assert!(doc
            .series
            .iter()
            .all(|s| s.reason_code == "VENDOR_EXTENSION" && s.gaps.is_empty()));
    }

    #[test]
    fn deterministic_bytes_and_source_id() {
        let run = || {
            let ir = XiaomiMca
                .decode(&tar_bundle(&tar_bytes(None, &[])), Some(&zone()))
                .unwrap();
            let doc = assemble(&ir, &prov()).unwrap().document;
            let bytes = serde_json::to_vec(&doc).unwrap();
            let ingest = bh_vendor::ingest_bytes(&bytes, bh_vendor::VENDOR_MAX_FILE_BYTES).unwrap();
            (bytes, ingest.source_id)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn missing_timezone_is_usage_error_but_charge_log_alone_is_not() {
        let tar = tar_bundle(&tar_bytes(None, &[]));
        let e = XiaomiMca.decode(&tar, None).unwrap_err();
        assert_eq!(e.code, crate::exit_code::USAGE);
        assert!(e.message.contains("--timezone"));
        let only = tar_bundle(&tar_bytes(None, &["csv", "mca_log"]));
        let ir = XiaomiMca.decode(&only, None).unwrap();
        assert_eq!(ir.with_samples().count(), 16);
    }

    #[test]
    fn header_mismatch_skips_that_source_and_reports_it() {
        let mut csv = read_fixture("charge_logger_a.csv");
        csv[0] = b'D';
        let tar = tar_bundle(&tar_bytes(Some(&csv), &[]));
        let hit = XiaomiMca.probe(&tar);
        assert_eq!(hit.status, FamilyStatus::Matched, "其余来源仍可解码");
        let ir = XiaomiMca.decode(&tar, Some(&zone())).unwrap();
        assert_eq!(ir.with_samples().count(), 25);
        let m = ir
            .not_emitted
            .iter()
            .find(|n| n.reason == "header_mismatch")
            .expect("应报告表头不符的来源");
        assert_eq!(m.source, "csv");
        assert!(ir
            .warnings
            .iter()
            .any(|w| w.contains("charge_logger_a.csv")));
    }

    #[test]
    fn all_headers_mismatched_is_undecodable() {
        let mut csv = read_fixture("charge_logger_a.csv");
        csv[0] = b'D';
        let tar = tar_bundle(&tar_bytes(Some(&csv), &["charge_log", "mca_log"]));
        assert_eq!(XiaomiMca.probe(&tar).status, FamilyStatus::HeaderMismatch);
        assert_eq!(
            XiaomiMca.decode(&tar, Some(&zone())).err().map(|e| e.code),
            Some(3)
        );
    }

    #[test]
    fn absent_input_has_no_family() {
        let empty = bundle_from_tar(&tar_end(), InputKind::ChargeLoggerTar, "empty.tar").unwrap();
        assert_eq!(XiaomiMca.probe(&empty).status, FamilyStatus::Absent);
        let unrelated = SourceFile {
            name: "bugreport.txt".into(),
            bytes: b"nothing here".to_vec(),
        };
        let bundle = crate::input::InputBundle {
            kind: InputKind::Directory,
            label: "d".into(),
            files: vec![unrelated],
            total_bytes: 12,
            sha256: "0".repeat(64),
            budget: crate::input::LoadBudget::default(),
            truncated: Vec::new(),
        };
        assert_eq!(XiaomiMca.probe(&bundle).status, FamilyStatus::Absent);
        assert!(crate::registry::probe_all(&bundle).is_empty());
    }

    #[test]
    fn multiple_files_of_one_source_merge_into_unique_series() {
        // 真实 bugreport 一次开机一个 charge_log 文件（madrid 的 tar 里有 6 个），轮转也会产生多个
        // mca_log。回归：首版逐文件各建一组 series，写盘前契约自检报 duplicate metric_name
        // （P109 真机验收发现，合成样本只有一个文件所以单测没覆盖）。
        let second = String::from_utf8(read_fixture("charge_log/charge_log_260102_090000.log"))
            .unwrap()
            .replace("01-02 01:00:", "01-02 02:00:");
        let mut bytes = tar_bytes(None, &[]);
        let end = bytes.len() - 1024;
        bytes.truncate(end);
        bytes.extend(tar_member(
            "./charge_log/charge_log_260102_100000.log",
            b'0',
            second.as_bytes(),
        ));
        bytes.extend(tar_end());
        let tar = tar_bundle(&bytes);
        assert_eq!(XiaomiMca.probe(&tar).sources.len(), 4);

        let single = XiaomiMca
            .decode(&tar_bundle(&tar_bytes(None, &[])), Some(&zone()))
            .unwrap();
        let ir = XiaomiMca.decode(&tar, Some(&zone())).unwrap();
        assert_eq!(ir.series.len(), 36, "多文件不得产生重名 series");
        let skips = |b: &IrBundle| {
            b.not_emitted
                .iter()
                .filter(|n| n.source == "charge_log")
                .count()
        };
        assert_eq!(skips(&ir), skips(&single), "静态不发射清单每个来源只记一次");

        let doc = assemble(&ir, &prov()).unwrap().document;
        assert_eq!(doc.series.len(), 36);
        let volt = doc
            .series
            .iter()
            .find(|s| s.metric_name == "mca.charge_log.volt")
            .unwrap();
        assert_eq!(volt.samples.len(), 8);
        assert!(
            volt.samples.windows(2).all(|w| w[0].t < w[1].t),
            "拼接后按时排序"
        );
        // 01:00:20Z（文件 1 末行）→ 02:00:05Z（文件 2 首行）。
        assert_eq!(volt.samples[4].t - volt.samples[3].t, 3_585_000_000);
    }

    #[test]
    fn skipped_rows_are_counted_not_silently_dropped() {
        let mut csv = read_fixture("charge_logger_a.csv");
        csv.extend_from_slice(b"2026/01/02,09:02:00,broken\n");
        let ir = XiaomiMca
            .decode(&tar_bundle(&tar_bytes(Some(&csv), &[])), Some(&zone()))
            .unwrap();
        assert_eq!(ir.skipped.len(), 1);
        assert_eq!(
            ir.skipped[0].first.as_deref(),
            Some("charge_logger_a.csv:8")
        );
        assert_eq!(ir.skipped[0].count, 1);
    }
}
