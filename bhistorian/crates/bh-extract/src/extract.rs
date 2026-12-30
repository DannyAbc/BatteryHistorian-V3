//! checkin 语义抽取编排（C1，交接任务 2）：输入 → bh-checkin 解析 → StandardRecord 信封。
//!
//! 口径（draft）：
//! - 文本容器：扫描定位 CHECKIN BATTERYSTATS 段 body，流式解析其中的 checkin 行；
//!   裸 checkin 文件（无 dumpstate 头）回退为整文件解析（fixture 3 实测要求）。
//! - ZIP 容器（M1-1）：按 open_zip 规则（R2-07/R2-10）定位唯一主报告，受控读取
//!   主条目（read_zip_main_entry：字节数 + SHA-256 对账），复用与 TXT 完全相同的
//!   checkin 解析/projection 路径；source_id/envelope_id 取主报告内容 SHA-256
//!   （不取 ZIP 容器哈希），checkin provenance entry_name 用主条目名。
//! - envelope_id = 输入内容 SHA-256（十六进制）；记录按规范排序键排序，输出确定。
//! - 跳过行（未登记类别/畸形行）> 0 时整体 parse=Partial。
//!
//! ADR-D6 M1 收尾：本编排为 engine 与 aosp-bugreport 适配器的单一事实源；
//! 错误以 `ExtractError` 表达，由 engine 映射回 `EngineError`（口径不变）。

use std::path::Path;

use bh_checkin::{parse_checkin_text, CheckinParseContext, CheckinParseOutput, CheckinStats};
use bh_domain::entity::EntityMapping;
use bh_domain::ids::SourceId;
use bh_domain::ParseQuality;
use bh_provenance::source::source_id_from_content;
use bh_record::Envelope;
use bh_source::{
    checkin_byte_range, open_text, read_zip_main_entry, scan_reader, sniff_kind, ContainerKind,
    SourceBudget, SourceError,
};

use crate::entity::{build_entity_mapping, RawUidDecl};
use crate::ExtractError;

/// 一次 checkin 抽取的结果。
#[derive(Debug)]
pub struct ExtractOutcome {
    /// records/v1 信封（记录已按规范排序键排序）。
    pub envelope: Envelope,
    /// 主报告来源 ID（内容哈希，十六进制）。
    pub source_id: String,
    /// 主报告来源 ID（二进制；M1-4 比较闭包投影身份）。
    pub source: SourceId,
    /// raw checkin 解析产物（M1-4 比较闭包输入：delta/normalize 的 raw 记录域）。
    pub raw: CheckinParseOutput,
    /// 头部 DeviceID（M1-4 设备身份判定；缺失/`not available` 不视同设备）。
    pub device_id: Option<String>,
    /// dumpstate 时间（M1-4 earlier/later 判定）。
    pub dumpstate_utc_us: Option<i64>,
    /// 头部 Build fingerprint（M1-4 比较闭包 meta 投影输入）。
    pub build_fingerprint: Option<String>,
    /// 解析统计（逐类别行数/记录数/跳过数）。
    pub stats: CheckinStats,
    /// 有界 notice（samples + counts + omitted）。
    pub notices: bh_checkin::CheckinNoticeTotals,
    /// 能力表达：任一跳过行 / package 提取 error / 映射冲突 → Partial。
    pub parse: ParseQuality,
    /// 包/UID 映射（排序稳定候选与冲突；M1-3）。
    pub entity_mapping: EntityMapping,
    /// package dump/appops 提取 error（逐条保真；M1-3）。
    pub package_errors: Vec<String>,
}

/// 抽取 checkin 语义记录（TXT/ZIP 容器 / 裸 checkin）。
pub fn extract_records(
    input: &Path,
    budget: &SourceBudget,
) -> Result<ExtractOutcome, ExtractError> {
    let bytes = std::fs::read(input).map_err(|e| SourceError::Io {
        detail: format!("{}: {e}", input.display()),
    })?;
    if bytes.len() as u64 > budget.max_total_bytes {
        return Err(SourceError::InputLimit {
            detail: format!(
                "input size {} exceeds budget {}",
                bytes.len(),
                budget.max_total_bytes
            ),
        }
        .into());
    }
    if bytes.is_empty() {
        return Err(SourceError::InputCorrupt {
            detail: "empty file".into(),
        }
        .into());
    }

    let display_name = bh_source::source_display_name(input);
    match sniff_kind(&bytes[..4.min(bytes.len())])? {
        ContainerKind::Zip => {
            // M1-1：受控读取主条目（open_zip 规则定位 + 字节数/SHA-256 对账），
            // 复用与 TXT 完全相同的 checkin 解析/projection 路径
            let main =
                read_zip_main_entry(std::io::Cursor::new(&bytes[..]), &display_name, budget)?;
            extract_from_text(&main.bytes, &main.name, budget)
        }
        ContainerKind::Text => extract_from_text(&bytes, &display_name, budget),
    }
}

fn extract_from_text(
    bytes: &[u8],
    display_name: &str,
    budget: &SourceBudget,
) -> Result<ExtractOutcome, ExtractError> {
    // 文本容器：bugreport 走 open_text（含 CHECKIN BATTERYSTATS 段定位）；
    // 非 bugreport 回退裸 checkin 整文件解析。
    enum Body<'a> {
        Report {
            body: &'a [u8],
            sha256: [u8; 32],
            fingerprint: Option<String>,
            device_id: Option<String>,
            dumpstate_utc_us: Option<i64>,
        },
        Bare {
            sha256: [u8; 32],
            fingerprint: Option<String>,
            device_id: Option<String>,
            dumpstate_utc_us: Option<i64>,
        },
    }
    let kind = match open_text(bytes, display_name, budget) {
        Ok(opened) => {
            let (start, end) =
                checkin_byte_range(&opened.scan).ok_or_else(|| SourceError::UnsupportedFormat {
                    detail: "bug report has no CHECKIN BATTERYSTATS section".into(),
                })?;
            Body::Report {
                body: &bytes[start as usize..end as usize],
                sha256: opened.scan.sha256,
                fingerprint: opened.scan.meta.build_fingerprint.clone(),
                device_id: opened.scan.meta.device_id.clone(),
                dumpstate_utc_us: opened.scan.meta.dumpstate_utc_us,
            }
        }
        Err(SourceError::UnsupportedFormat { .. }) => {
            // 裸 checkin（无 dumpstate 头）：整文件按 checkin 段解析
            let scan = scan_reader(bytes, budget)?;
            Body::Bare {
                sha256: scan.sha256,
                fingerprint: scan.meta.build_fingerprint.clone(),
                device_id: scan.meta.device_id.clone(),
                dumpstate_utc_us: scan.meta.dumpstate_utc_us,
            }
        }
        Err(e) => return Err(e.into()),
    };

    let (body, sha256, fingerprint, device_id, dumpstate_utc_us) = match &kind {
        Body::Report {
            body,
            sha256,
            fingerprint,
            device_id,
            dumpstate_utc_us,
        } => (
            *body,
            *sha256,
            fingerprint.as_deref(),
            device_id,
            dumpstate_utc_us,
        ),
        Body::Bare {
            sha256,
            fingerprint,
            device_id,
            dumpstate_utc_us,
        } => (
            bytes,
            *sha256,
            fingerprint.as_deref(),
            device_id,
            dumpstate_utc_us,
        ),
    };
    extract_from_parts(
        body,
        bytes,
        display_name,
        sha256,
        fingerprint,
        device_id.as_deref(),
        *dumpstate_utc_us,
    )
}

/// Fast checkin-only path for power/delta commands. The source hash still covers
/// the complete main entry; only the checkin body is materialized.
pub fn extract_checkin_records(
    input: &Path,
    budget: &SourceBudget,
) -> Result<ExtractOutcome, ExtractError> {
    let entry = bh_source::read_checkin_entry_bytes(input, budget)?;
    let meta = entry.meta.clone();
    let package_bytes = if entry.is_bare {
        entry.bytes.as_slice()
    } else {
        &[]
    };
    extract_from_parts(
        &entry.bytes,
        package_bytes,
        &entry.name,
        entry.sha256,
        meta.build_fingerprint.as_deref(),
        meta.device_id.as_deref(),
        meta.dumpstate_utc_us,
    )
}

#[allow(clippy::too_many_arguments)]
fn extract_from_parts(
    body: &[u8],
    package_bytes: &[u8],
    display_name: &str,
    sha256: [u8; 32],
    fingerprint: Option<&str>,
    device_id: Option<&str>,
    dumpstate_utc_us: Option<i64>,
) -> Result<ExtractOutcome, ExtractError> {
    let is_bare = body.len() == package_bytes.len();
    let source_id: SourceId = source_id_from_content(&sha256);
    let text = String::from_utf8_lossy(body);
    let ctx = CheckinParseContext {
        source_id: &source_id,
        entry_name: display_name,
    };
    let parsed: CheckinParseOutput = parse_checkin_text(&text, &ctx);

    if is_bare && parsed.stats.lines_total == 0 {
        return Err(SourceError::UnsupportedFormat {
            detail: format!(
                "{display_name} is neither a bug report nor a checkin dump (no checkin lines)"
            ),
        }
        .into());
    }

    // M1-3：package dump/appops 提取 + raw checkin.uid → 确定性包/UID 映射
    //（冲突/提取 error 可观察，不静默丢弃、不 fatal）
    let full_text = String::from_utf8_lossy(package_bytes);
    let (packages, package_errors) = bh_history::extract_apps_from_bug_report(&full_text);
    let raw_uids = RawUidDecl::from_checkin_records(&parsed.records);
    let entity_mapping = build_entity_mapping(&packages, &raw_uids);

    // C2 语义对齐：extract-records 出口 = records/v1 投影（projector 同口径）。
    // session_sdk_version=None：冻结 CLI 路径 SystemInfo 恒未赋值（见 projection 头注）。
    let projected = bh_checkin::project_records(
        &parsed,
        &bh_checkin::ProjectionContext {
            source_id: &source_id,
            entry_name: display_name,
            build_fingerprint: fingerprint,
            session_sdk_version: None,
            // 唯一 shared label 映射（冲突 appID 不入列，投影不择一）
            shared_uid_labels: if entity_mapping.shared_labels.is_empty() {
                None
            } else {
                Some(&entity_mapping.shared_labels)
            },
        },
    );
    let mut projected = projected;
    projected.sort_by(|a, b| a.order_key.cmp(&b.order_key));
    let parse =
        if parsed.stats.skipped > 0 || !package_errors.is_empty() || entity_mapping.has_conflicts()
        {
            ParseQuality::Partial
        } else {
            ParseQuality::Complete
        };
    let envelope = Envelope::new(hex32(&sha256), projected);
    envelope.validate().map_err(ExtractError::InvalidRecord)?;

    Ok(ExtractOutcome {
        envelope,
        source_id: source_id.to_hex(),
        source: source_id,
        stats: parsed.stats.clone(),
        notices: parsed.notices.clone(),
        raw: parsed,
        device_id: device_id.map(str::to_string),
        dumpstate_utc_us,
        build_fingerprint: fingerprint.map(str::to_string),
        parse,
        entity_mapping,
        package_errors,
    })
}

fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 最小 bugreport（含 checkin 段 + 反例行摘录），不复制整 fixture。
    const MINI_REPORT: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,36,216,DP11.261016.003,DP11.261016.003\n\
9,0,l,bt,0,32135904,1848142,35165931,4878169,1793685561228,31683239,1395478,4598,4580000,4588000,0\n\
9,0,l,gmcd,1029,10102370,493.58188777777775,221.0757397222222,0,0,0,0,0\n\
9,0,l,zzz,1,2,3\n\
------ SECTION DUMPSYS ------\n\
some dump content\n";

    /// 裸 checkin（无 dumpstate 头）。
    const BARE_CHECKIN: &str = "9,0,i,vers,35,200,X,Y\n\
9,1000,l,ble,0,1181534,0.0,0.0,173276\n";

    fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bh-extract-extract-{}-{}-{}",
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

    fn make_zip(dir: &std::path::Path, name: &str, files: &[(&str, &[u8])]) -> std::path::PathBuf {
        use std::io::Write;
        let path = dir.join(name);
        let file = std::fs::File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = Default::default();
        for (entry, content) in files {
            writer.start_file(*entry, opts).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
        path
    }

    #[test]
    fn extract_records_from_mini_report() {
        let input = temp_file("report", MINI_REPORT);
        let out = extract_records(&input, &SourceBudget::default()).unwrap();
        // raw 解析：vers + bt + gmcd 三条；投影出口 = records/v1 语义记录
        assert_eq!(out.stats.records, 3);
        let metrics: Vec<&str> = out
            .envelope
            .records
            .iter()
            .map(|r| r.order_key.metric_name.as_str())
            .collect();
        assert_eq!(
            metrics,
            vec![
                "battery.time",
                "power.use.app",
                "system.modem_controller",
                "checkin.meta"
            ],
            "extract-records 出口为投影记录（规范排序键序；gmcd v11..36 进入 records/v1）"
        );
        assert_eq!(out.stats.report_version, Some(36));
        assert_eq!(
            out.parse,
            ParseQuality::Partial,
            "未登记类别/跳过存在时为 Partial"
        );
        // 信封契约往返
        let json = out.envelope.to_json().unwrap();
        let back = bh_record::Envelope::from_json(&json).unwrap();
        assert_eq!(back, out.envelope);
        assert_eq!(out.envelope.projection, "records/v1");
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn extract_records_from_bare_checkin() {
        let input = temp_file("bare", BARE_CHECKIN);
        let out = extract_records(&input, &SourceBudget::default()).unwrap();
        assert_eq!(out.stats.records, 2);
        assert_eq!(out.stats.report_version, Some(35));
        let metrics: Vec<&str> = out
            .envelope
            .records
            .iter()
            .map(|r| r.order_key.metric_name.as_str())
            .collect();
        // 无 bt 行 → 无 battery.time；APP 汇总恒定存在（规范排序键序）
        assert_eq!(
            metrics,
            vec!["power.use.app", "checkin.meta", "app.bluetooth_controller"]
        );
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn fast_checkin_zip_preserves_main_source_id_without_materializing_large_entry() {
        let dir = std::env::temp_dir().join(format!("bh-fast-checkin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let full = format!("{MINI_REPORT}{}", "x".repeat(8192));
        let zip_path = make_zip(
            &dir,
            "large.zip",
            &[
                ("version.txt", b"1.0\n"),
                ("main_entry.txt", b"nested/main.txt\n"),
                ("nested/main.txt", full.as_bytes()),
            ],
        );
        let expected = extract_records(&zip_path, &SourceBudget::default()).unwrap();
        let mut budget = SourceBudget::default();
        budget.max_entry_uncompressed = 1024;
        budget.max_total_uncompressed = 16 * 1024;
        let actual = extract_checkin_records(&zip_path, &budget).unwrap();
        assert_eq!(actual.source_id, expected.source_id);
        assert_eq!(actual.raw.records, expected.raw.records);
        assert_eq!(actual.envelope.records, expected.envelope.records);
        assert_eq!(actual.build_fingerprint, expected.build_fingerprint);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extract_records_rejects_non_checkin_text() {
        let input = temp_file("junk", "hello world\nnot a bug report\n");
        let err = extract_records(&input, &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    // ── M1-1：ZIP checkin 抽取边界 ──

    /// 合法 bugreport（三特征齐备）但缺 CHECKIN BATTERYSTATS 段。
    const NO_CHECKIN_REPORT: &str = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ SECTION DUMPSYS (batterystats) ------\n\
x\n";

    /// M1-1 反例：ZIP 主报告缺 CHECKIN BATTERYSTATS 段时仍报
    /// UNSUPPORTED_FORMAT（不虚构记录、不静默成功）。
    #[test]
    fn zip_bugreport_without_checkin_section_unsupported_format() {
        let txt_input = temp_file("nocheckin", NO_CHECKIN_REPORT);
        let dir = txt_input.parent().unwrap().to_path_buf();
        let zip_path = make_zip(
            &dir,
            "nocheckin.zip",
            &[
                ("version.txt", b"1.0\n"),
                ("main-entry.txt", b"input.txt\n"),
                ("input.txt", NO_CHECKIN_REPORT.as_bytes()),
            ],
        );
        let err = extract_records(&zip_path, &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_FORMAT");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// TXT/ZIP 精确等价（M1-1 验收）：同一主报告内容、TXT 文件名与 ZIP
    /// 主条目名相同时，envelope JSON / stats / notices / parse 必须精确一致。
    #[test]
    fn txt_and_zip_extract_are_exactly_equivalent() {
        let txt_input = temp_file("equiv", MINI_REPORT);
        let dir = txt_input.parent().unwrap().to_path_buf();
        let zip_path = make_zip(
            &dir,
            "input.zip",
            &[
                ("main-entry.txt", b"input.txt\n"),
                ("input.txt", MINI_REPORT.as_bytes()),
            ],
        );

        let budget = SourceBudget::default();
        let txt = extract_records(&txt_input, &budget).unwrap();
        let zip = extract_records(&zip_path, &budget).unwrap();

        assert_eq!(
            txt.envelope.to_json().unwrap(),
            zip.envelope.to_json().unwrap(),
            "envelope JSON 字节必须精确一致"
        );
        assert_eq!(txt.envelope, zip.envelope);
        assert_eq!(txt.stats, zip.stats, "stats 必须精确一致");
        assert_eq!(txt.notices, zip.notices, "notices 必须精确一致");
        assert_eq!(txt.parse, zip.parse, "parse 必须精确一致");
        assert_eq!(
            txt.source_id, zip.source_id,
            "source_id 必须一致（内容哈希）"
        );
        assert_eq!(txt.parse, ParseQuality::Partial, "zzz 跳过行 → Partial");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// version.txt + main-entry.txt 显式主条目 ZIP：source_id/envelope_id 取
    /// 主报告内容 SHA-256（不取 ZIP 容器哈希），checkin provenance
    /// entry_name 用主条目名（与同名 TXT 对照逐字节一致）。
    #[test]
    fn zip_versioned_explicit_main_entry_projects_like_txt() {
        let txt_input = temp_file("explicit", MINI_REPORT);
        let dir = txt_input.parent().unwrap().to_path_buf();
        let txt_named = dir.join("real.txt");
        std::fs::rename(&txt_input, &txt_named).unwrap();
        let zip_path = make_zip(
            &dir,
            "explicit.zip",
            &[
                ("version.txt", b"1.0\n"),
                ("main-entry.txt", b"real.txt\n"),
                ("real.txt", MINI_REPORT.as_bytes()),
                ("other.txt", b"hello\n"),
            ],
        );

        let budget = SourceBudget::default();
        let txt = extract_records(&txt_named, &budget).unwrap();
        let zip = extract_records(&zip_path, &budget).unwrap();
        assert_eq!(txt.stats.report_version, Some(36));
        assert_eq!(
            txt.envelope.to_json().unwrap(),
            zip.envelope.to_json().unwrap(),
            "显式主条目 ZIP 与同名 TXT 的 envelope JSON 必须精确一致（entry_name = 主条目名）"
        );
        assert_eq!(txt.source_id, zip.source_id);

        // source_id 不得取 ZIP 容器哈希
        let opened = bh_source::open_path(&zip_path, &budget).unwrap();
        assert_ne!(
            zip.source_id,
            hex32(&opened.container_sha256),
            "source_id 必须取主报告内容哈希，不取容器哈希"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
