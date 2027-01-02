//! 小米板级日志族 `xiaomi.board`：`dumpstate_board.txt` 内 THERMAL DUMP LOG
//! 事件时序（thermal）与 Charger 电源快照（power）。按内容签名识别，不按机型。

pub mod power;
pub mod thermal;

use crate::clock::{Civil, Zone};
use crate::decoders::{numbered_lines, text};
use crate::error::ConvertError;
use crate::input::{InputBundle, SourceFile, BOARD_MEMBER, DUMPSTATE_HEADER_SECTION};
use crate::ir::IrBundle;
use crate::probe::{FamilyHit, FamilyStatus, SourceEvidence};
use crate::registry::Decoder;

pub const FAMILY: &str = "xiaomi.board";
pub const VENDOR_ID: &str = "xiaomi";

pub struct XiaomiBoard;

pub fn find(bundle: &InputBundle) -> Vec<&SourceFile> {
    bundle
        .files
        .iter()
        .filter(|f| f.basename() == BOARD_MEMBER)
        .collect()
}

fn evidence(file: &SourceFile) -> SourceEvidence {
    let thermal_rows = thermal::common_rows(file);
    let power_attrs = power::attr_count(file);
    SourceEvidence {
        name: file.name.clone(),
        kind: "board",
        bytes: file.bytes.len(),
        rows: thermal_rows + power_attrs,
        sha256_16: bh_vendor::sha256_hex(&file.bytes)[..16].to_string(),
        header_ok: thermal_rows > 0 || power_attrs > 0,
    }
}

/// 主文本 dumpstate 头行（`== dumpstate: YYYY-MM-DD HH:MM:SS`）→ 抓取时刻。
fn dumpstate_header_anchor(bundle: &InputBundle) -> Option<Civil> {
    let f = bundle
        .files
        .iter()
        .find(|f| f.basename() == DUMPSTATE_HEADER_SECTION)?;
    let t = text(&f.bytes);
    for (_, line) in numbered_lines(&t) {
        if let Some(ts) = line.strip_prefix("== dumpstate: ") {
            return thermal::parse_full_ts(ts.trim());
        }
    }
    None
}

impl Decoder for XiaomiBoard {
    fn family(&self) -> &'static str {
        FAMILY
    }

    fn vendor_id(&self) -> &'static str {
        VENDOR_ID
    }

    fn section_name(&self) -> &'static str {
        BOARD_MEMBER
    }

    fn probe(&self, bundle: &InputBundle) -> FamilyHit {
        let sources: Vec<SourceEvidence> = find(bundle).into_iter().map(evidence).collect();
        if sources.is_empty() {
            return FamilyHit::absent(FAMILY);
        }
        let evidence = sources
            .iter()
            .map(|s| {
                format!(
                    "{}: THERMAL DUMP LOG/Charger 快照签名{}，{} 行/属性",
                    s.name,
                    if s.header_ok { "匹配" } else { "不符" },
                    s.rows
                )
            })
            .collect();
        let status = if sources.iter().all(|s| !s.header_ok) {
            FamilyStatus::HeaderMismatch
        } else {
            FamilyStatus::Matched
        };
        FamilyHit {
            family: FAMILY,
            status,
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
        let decodable: Vec<&SourceFile> = find(bundle)
            .into_iter()
            .filter(|f| {
                hit.sources
                    .iter()
                    .any(|s| s.name == f.name && s.header_ok)
            })
            .collect();
        let zone = zone.ok_or_else(|| {
            ConvertError::usage(
                "输入含本地时间源（板级 thermal.dump/电源快照），必须用 --timezone 指定 IANA 时区，如 Asia/Shanghai",
            )
        })?;
        let header_anchor = dumpstate_header_anchor(bundle);
        let mut out = IrBundle::new(FAMILY);
        for f in decodable {
            thermal::decode(f, zone, &mut out)?;
            let anchor = thermal::header_ts(f).or(header_anchor);
            power::decode(f, zone, anchor.as_ref(), &mut out)?;
        }
        if out.series.iter().all(|s| s.samples.is_empty()) {
            return Err(ConvertError::undecodable(format!(
                "{FAMILY} 命中，但没有可解码的数据（无 COMMON 行/快照属性或无时间锚点）"
            )));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembler::{assemble, ProvenanceSpec};
    use crate::input::{bundle_from_tar, test_support::tar_end, test_support::tar_member, InputKind};

    const BOARD: &str = "------ THERMAL DUMP LOG (/data/vendor/thermal/thermal.dump: 2027-01-02 11:20:26) ------\n01-02 11:20:26[COMMON][current 608000][brigntness 1435][battery 32900]\n------ Charger Battery current_now (/sys/class/power_supply/battery/current_now) ------\n1182000\n";

    fn bundle() -> InputBundle {
        let mut bytes = tar_member(BOARD_MEMBER, b'0', BOARD.as_bytes());
        bytes.extend(tar_end());
        bundle_from_tar(&bytes, InputKind::ChargeLoggerTar, "t").unwrap()
    }

    #[test]
    fn probe_and_decode_board_family() {
        let b = bundle();
        let hit = XiaomiBoard.probe(&b);
        assert_eq!(hit.status, FamilyStatus::Matched);
        assert_eq!(hit.sources[0].rows, 2);
        let zone = Zone::parse("Asia/Shanghai").unwrap();
        let ir = XiaomiBoard.decode(&b, Some(&zone)).unwrap();
        assert!(ir
            .series
            .iter()
            .any(|s| s.metric_name == "board.thermal.current"));
        assert!(ir
            .series
            .iter()
            .any(|s| s.metric_name == "board.power.current_now"));
        let doc = assemble(
            &ir,
            &ProvenanceSpec {
                vendor_id: VENDOR_ID,
                sample_origin: "synthetic_sanitized",
                collected_at: None,
                section_name: BOARD_MEMBER,
            },
        )
        .unwrap()
        .document;
        assert_eq!(doc.provenance.section_name.as_deref(), Some(BOARD_MEMBER));
        assert!(!doc.calibrated);
    }

    #[test]
    fn absent_without_board_file() {
        let bytes = tar_end();
        let b = bundle_from_tar(&bytes, InputKind::ChargeLoggerTar, "t").unwrap();
        assert_eq!(XiaomiBoard.probe(&b).status, FamilyStatus::Absent);
    }

    #[test]
    fn missing_timezone_is_usage_error() {
        let e = XiaomiBoard.decode(&bundle(), None).unwrap_err();
        assert_eq!(e.code, crate::exit_code::USAGE);
        assert!(e.message.contains("--timezone"));
    }
}
