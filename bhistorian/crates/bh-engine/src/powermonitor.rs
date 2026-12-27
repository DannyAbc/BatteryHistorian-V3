//! M1-6 power monitor 挂接：普通文本 → `bh_source::scan_reader`（预算/SHA）→
//! `bh_powermonitor::parse`（PLAN「实现挂接与影响面」）。
//!
//! 错误出口（PLAN「错误出口」）：任一 errors → `InputCorrupt`（detail 按 wire
//! 顺序拼接），无 errors 且 matched=false → `UnsupportedFormat`；I/O →
//! `SourceError::Io`（INPUT_IO）。不支持 ZIP。

use std::path::Path;

use bh_domain::ids::SourceId;
use bh_provenance::source::source_id_from_content;
use bh_record::StandardRecord;
use bh_source::{scan_reader, SourceBudget, SourceError};

use crate::EngineError;

/// power-monitor 提取结果：raw 区间记录 + canonical CSV（power-monitor-csv/v1）。
#[derive(Debug)]
pub struct PowerMonitorOutcome {
    /// raw 区间记录（wire 顺序，每行 current 在 power 前）。
    pub records: Vec<StandardRecord>,
    /// canonical CSV（成功出口唯一 stdout 内容）。
    pub csv: String,
}

/// `power-monitor --input` 引擎入口。
pub fn extract_power_monitor(
    input: &Path,
    budget: &SourceBudget,
) -> Result<PowerMonitorOutcome, EngineError> {
    // 读取普通文本（power monitor 输入为纯文本，不支持 ZIP）。
    let bytes = std::fs::read(input).map_err(|e| {
        EngineError::Source(SourceError::Io {
            detail: format!("{}: {e}", input.display()),
        })
    })?;
    // 预算/SHA 流式扫描后取内容哈希来源 ID。
    let scan = scan_reader(&bytes[..], budget)?;
    let source_id: SourceId = source_id_from_content(&scan.sha256);
    // entry = 规范化文件名（basename）。
    let entry_name = input
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let result = bh_powermonitor::parse(
        &bytes,
        &bh_powermonitor::Provenance {
            source_id: &source_id,
            entry_name: &entry_name,
        },
    );
    // 非法/溢出/混合/歧义等错误优先（INPUT_CORRUPT）；无错误且无有效识别行
    // 为 UNSUPPORTED_FORMAT。CLI 不发布部分 CSV。
    if !result.errors.is_empty() {
        return Err(EngineError::Source(SourceError::InputCorrupt {
            detail: result.errors.join("\n"),
        }));
    }
    if !result.matched {
        return Err(EngineError::Source(SourceError::UnsupportedFormat {
            detail: "no valid power monitor format detected".to_string(),
        }));
    }
    Ok(PowerMonitorOutcome {
        records: result.records,
        csv: result.csv,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECONDS: &str = "1433786060 0.004262\n1433786060 0.004737\n1433786061 4";

    fn temp_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "bh-engine-powermonitor-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn powermonitor_extract_seconds_fixture() {
        let dir = temp_dir("ok");
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("synthetic-seconds.txt");
        std::fs::write(&input, SECONDS).unwrap();
        let out = extract_power_monitor(&input, &SourceBudget::default()).unwrap();
        assert_eq!(out.records.len(), 3);
        assert!(out
            .csv
            .starts_with("metric,type,start_time,end_time,value,opt\n"));
        assert_eq!(out.csv.lines().count(), 4);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn powermonitor_ambiguous_maps_to_input_corrupt() {
        let dir = temp_dir("ambig");
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("synthetic-ambiguous-timestamp.txt");
        std::fs::write(&input, "1000 1").unwrap();
        let err = extract_power_monitor(&input, &SourceBudget::default()).unwrap_err();
        match err {
            EngineError::Source(SourceError::InputCorrupt { detail }) => assert_eq!(
                detail,
                "ambiguous integer timestamp \"1000\": cannot determine seconds or milliseconds"
            ),
            other => panic!("必须是 InputCorrupt: {other}"),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn powermonitor_no_valid_line_unsupported_format() {
        let dir = temp_dir("none");
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("garbage.txt");
        std::fs::write(&input, "not a power monitor file\n").unwrap();
        let err = extract_power_monitor(&input, &SourceBudget::default()).unwrap_err();
        assert!(
            matches!(
                err,
                EngineError::Source(SourceError::UnsupportedFormat { .. })
            ),
            "无有效识别行必须是 UnsupportedFormat: {err}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn powermonitor_missing_input_is_input_io() {
        let dir = temp_dir("io");
        std::fs::create_dir_all(&dir).unwrap();
        let err =
            extract_power_monitor(&dir.join("no-such.txt"), &SourceBudget::default()).unwrap_err();
        assert!(
            matches!(err, EngineError::Source(SourceError::Io { .. })),
            "缺失输入必须是 INPUT_IO: {err}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
