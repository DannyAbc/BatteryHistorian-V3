//! M1-7 时间线三合一挂接：普通文本 → `bh_source::scan_reader`（预算/SHA）→
//! `bh_timelines` 三提取（broadcasts/dmesg/wearable）。
//!
//! 错误出口（PLAN「错误出口」）：broadcasts/dmesg 任一 errors → `InputCorrupt`
//! （detail 按 wire 顺序拼接，不发布部分 CSV）；wearable errors 非空同上，
//! `valid=false` 且 errors 空 → `UnsupportedFormat`；I/O → `SourceError::Io`
//! （INPUT_IO）。时区由 `bh_timelines::btime` 经 chrono-tz 解析（非法 IANA 名 →
//! INPUT_CORRUPT）；输入支持 TXT 或 ZIP 主条目（`read_main_entry_bytes` 受控流式读取）。

use std::path::Path;

use bh_source::{scan_reader, SourceBudget, SourceError};

use crate::EngineError;

/// 时间线提取结果：canonical CSV（成功出口唯一 stdout 内容）、dmesg
/// StartMs、wearable valid。
#[derive(Debug)]
pub struct TimelinesOutcome {
    pub csv: String,
    pub start_ms: i64,
    pub valid: bool,
}

/// activity 提取结果：canonical CSV（唯一 stdout）、三段 raw 与 warnings
/// （warnings 以 JSON 写 stderr，不升级为错误）。
#[derive(Debug)]
pub struct ActivityOutcome {
    pub csv: String,
    pub logs: std::collections::BTreeMap<String, bh_timelines::ActivityLog>,
    pub warnings: Vec<String>,
}

fn read_text(input: &Path) -> Result<String, EngineError> {
    let main = bh_source::read_main_entry_bytes(input, &SourceBudget::default())
        .map_err(EngineError::Source)?;
    if main.is_zip {
        // ZIP 主报告可能含少量非 UTF-8 原始字节（与 read_history_input 同口径 lossy 解码）。
        Ok(String::from_utf8_lossy(&main.bytes).into_owned())
    } else {
        String::from_utf8(main.bytes).map_err(|e| {
            EngineError::Source(SourceError::InputCorrupt {
                detail: format!("{}: not valid UTF-8: {e}", input.display()),
            })
        })
    }
}

/// `broadcasts --input` 引擎入口。
pub fn extract_broadcasts(
    input: &Path,
    budget: &SourceBudget,
) -> Result<TimelinesOutcome, EngineError> {
    let text = read_text(input)?;
    let scan = scan_reader(text.as_bytes(), budget)?;
    let _ = &scan.sha256;
    let result = bh_timelines::parse_broadcasts(&text);
    if !result.errors.is_empty() {
        return Err(EngineError::Source(SourceError::InputCorrupt {
            detail: result.errors.join("\n"),
        }));
    }
    Ok(TimelinesOutcome {
        csv: result.csv,
        start_ms: result.start_ms,
        valid: true,
    })
}

/// `dmesg --input` 引擎入口（StartMs 随 Outcome 返回，不进 stdout）。
pub fn extract_dmesg(input: &Path, budget: &SourceBudget) -> Result<TimelinesOutcome, EngineError> {
    let text = read_text(input)?;
    let scan = scan_reader(text.as_bytes(), budget)?;
    let _ = &scan.sha256;
    let result = bh_timelines::parse_dmesg(&text);
    if !result.errors.is_empty() {
        return Err(EngineError::Source(SourceError::InputCorrupt {
            detail: result.errors.join("\n"),
        }));
    }
    Ok(TimelinesOutcome {
        csv: result.csv,
        start_ms: result.start_ms,
        valid: true,
    })
}

/// `wearable --input` 引擎入口（时区提取复刻 analyzer `TimeZone`→`loc.String()`）。
pub fn extract_wearable(
    input: &Path,
    budget: &SourceBudget,
) -> Result<TimelinesOutcome, EngineError> {
    let text = read_text(input)?;
    let scan = scan_reader(text.as_bytes(), budget)?;
    let _ = &scan.sha256;
    let loc = bh_timelines::btime::time_zone(&text)
        .map_err(|detail| EngineError::Source(SourceError::InputCorrupt { detail }))?;
    let result = bh_timelines::parse_wearable(&text, &loc);
    if !result.errors.is_empty() {
        return Err(EngineError::Source(SourceError::InputCorrupt {
            detail: result.errors.join("\n"),
        }));
    }
    if !result.valid {
        return Err(EngineError::Source(SourceError::UnsupportedFormat {
            detail: "no wearable service dump detected".to_string(),
        }));
    }
    Ok(TimelinesOutcome {
        csv: result.csv,
        start_ms: result.start_ms,
        valid: result.valid,
    })
}

fn parse_packages_json(
    path: &Path,
    bytes: &[u8],
) -> Result<Vec<bh_timelines::packages::PackageInfo>, EngineError> {
    let corrupt = |detail: String| EngineError::Source(SourceError::InputCorrupt { detail });
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| corrupt(format!("{}: invalid packages JSON: {e}", path.display())))?;
    let items = value
        .as_array()
        .ok_or_else(|| corrupt(format!("{}: packages JSON 必须是数组", path.display())))?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let pkg_name = item
            .get("pkg_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| corrupt(format!("{}: packages 条目缺 pkg_name", path.display())))?;
        let uid = item
            .get("uid")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| corrupt(format!("{}: packages 条目缺 uid", path.display())))?;
        out.push(bh_timelines::packages::PackageInfo {
            pkg_name: pkg_name.to_string(),
            uid: uid as i32,
        });
    }
    Ok(out)
}

/// `activity --input --packages` 引擎入口：两输入均过预算扫描，任一 Parse
/// errors → INPUT_CORRUPT（不发布部分 CSV）；warnings 随 Outcome 返回。
pub fn extract_activity(
    input: &Path,
    packages: &Path,
    budget: &SourceBudget,
) -> Result<ActivityOutcome, EngineError> {
    let text = read_text(input)?;
    let scan = scan_reader(text.as_bytes(), budget)?;
    let _ = &scan.sha256;
    let pkg_bytes = std::fs::read(packages).map_err(|e| {
        EngineError::Source(SourceError::Io {
            detail: format!("{}: {e}", packages.display()),
        })
    })?;
    let pkg_scan = scan_reader(&pkg_bytes[..], budget)?;
    let _ = &pkg_scan.sha256;
    let pkgs = parse_packages_json(packages, &pkg_bytes)?;
    let result = bh_timelines::parse_activity(&text, &pkgs);
    if !result.errors.is_empty() {
        return Err(EngineError::Source(SourceError::InputCorrupt {
            detail: result.errors.join("\n"),
        }));
    }
    Ok(ActivityOutcome {
        csv: result.canonical_csv,
        logs: result.logs,
        warnings: result.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BROADCASTS: &str = "[persist.sys.timezone]: [UTC]\n  Historical broadcasts summary [foreground]:\n  #0: act=android.intent.action.TIME_TICK flg=0x50000014 (has extras)\n    +379ms dispatch +43ms finish\n    enq=2016-09-27 16:28:54 disp=2016-09-27 16:28:54 fin=2016-09-27 16:28:54\n";
    const DMESG: &str = "------ KERNEL LOG (dmesg) ------\n<6>[24448.456280] PM: suspend exit 2015-08-28 01:32:45.111006517 UTC\n<6>[24450.470350] lowmemorykiller: Killing 'facebook.katana' (20003), adj 1000,\n";
    const WEARABLE: &str = "[persist.sys.timezone]: [UTC]\nSERVICE com.google.android.gms/.wearable.service.WearableService d7440b7 pid=744\n  2016-06-21 12:13:46.408+0000: inbound  [104:2853] 9bbd1b8c -> 691153a1 (via 9bbd1b8c) com.google.android.wearable.app /clockwork_proxy/proxy 237\n";

    fn temp_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "bh-engine-timelines-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn write_input(name: &str, body: &str) -> std::path::PathBuf {
        let dir = temp_dir(name);
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("synthetic.txt");
        std::fs::write(&input, body).unwrap();
        input
    }

    #[test]
    fn timelines_broadcasts_fixture_header_plus_rows() {
        let input = write_input("b", BROADCASTS);
        let out = extract_broadcasts(&input, &SourceBudget::default()).unwrap();
        assert!(out
            .csv
            .starts_with("metric,type,start_time,end_time,value,opt\n"));
        assert_eq!(out.csv.lines().count(), 3);
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn timelines_broadcasts_negative_offset_input_corrupt() {
        let input = write_input(
            "bn",
            "[persist.sys.timezone]: [UTC]\n  Historical broadcasts summary [foreground]:\n  #0: act=x\n    -5ms dispatch +5ms finish\n    enq=2016-09-27 16:28:54 disp=2016-09-27 16:28:54 fin=2016-09-27 16:28:54\n",
        );
        let err = extract_broadcasts(&input, &SourceBudget::default()).unwrap_err();
        match err {
            EngineError::Source(SourceError::InputCorrupt { detail }) => {
                assert_eq!(detail, "#0: negative offset")
            }
            other => panic!("必须是 InputCorrupt: {other}"),
        }
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn timelines_dmesg_fixture_start_ms() {
        let input = write_input("d", DMESG);
        let out = extract_dmesg(&input, &SourceBudget::default()).unwrap();
        assert_eq!(out.start_ms, 1440725565111);
        assert_eq!(out.csv.lines().count(), 2);
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn timelines_dmesg_suspend_event_input_corrupt() {
        let input = write_input(
            "dn",
            "<6>[24448.455350] lowmemorykiller: Killing 'facebook.katana' (20003), adj 1000,\n<6>[24448.456280] PM: suspend exit 2015-08-28 01:32:45.111006517 UTC\n",
        );
        let err = extract_dmesg(&input, &SourceBudget::default()).unwrap_err();
        match err {
            EngineError::Source(SourceError::InputCorrupt { detail }) => {
                assert_eq!(detail, "Low memory killer event during suspend")
            }
            other => panic!("必须是 InputCorrupt: {other}"),
        }
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn timelines_wearable_fixture_rows() {
        let input = write_input("w", WEARABLE);
        let out = extract_wearable(&input, &SourceBudget::default()).unwrap();
        assert!(out.valid);
        assert_eq!(out.csv.lines().count(), 2);
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn timelines_wearable_tz_invalid_input_corrupt() {
        let input = write_input(
            "wn",
            "[persist.sys.timezone]: [Invalid/NotAZone]\nSERVICE com.google.android.gms/.wearable.service.WearableService d7440b7 pid=744\n",
        );
        let err = extract_wearable(&input, &SourceBudget::default()).unwrap_err();
        match err {
            EngineError::Source(SourceError::InputCorrupt { detail }) => assert_eq!(
                detail,
                "timezone \"Invalid/NotAZone\" is not a valid IANA timezone"
            ),
            other => panic!("必须是 InputCorrupt: {other}"),
        }
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn timelines_wearable_non_utc_iana_accepted_and_zip_main_entry() {
        use std::io::Write as _;
        let body = "[persist.sys.timezone]: [Asia/Shanghai]\nSERVICE com.google.android.gms/.wearable.service.WearableService d7440b7 pid=744\n  2016-06-21 12:13:46.408+0000: inbound  [104:2853] 9bbd1b8c -> 691153a1 (via cloud) com.google.android.wearable.app /clockwork_proxy/proxy 237\n";
        let input = write_input("w_sh", body);
        let out = extract_wearable(&input, &SourceBudget::default()).unwrap();
        assert!(out.valid);
        let want_ts = bh_timelines::btime::time_stamp_to_ms("2016-06-21 04:13:46", "408").unwrap();
        assert!(out.csv.contains(&format!(",{want_ts},")), "{}", out.csv);
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();

        // ZIP 容器主条目读取：extract_broadcasts / extract_wearable 均支持 ZIP。
        let dir = temp_dir("zip-tl");
        std::fs::create_dir_all(&dir).unwrap();
        let zp = dir.join("sample.zip");
        let main_body = format!(
            "== dumpstate: 2016-09-27 16:00:00\nBuild fingerprint: 'google/cheetah/cheetah:13/TQ3A.230805.001/10316531:user/release-keys'\n[ro.build.version.sdk]: [33]\n[persist.sys.timezone]: [UTC]\n------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n9,0,i,vers,35\n------ BROADCASTS ------\n{BROADCASTS}"
        );
        {
            let f = std::fs::File::create(&zp).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("main_entry.txt", opts).unwrap();
            w.write_all(b"bugreport-test.txt\n").unwrap();
            w.start_file("bugreport-test.txt", opts).unwrap();
            w.write_all(main_body.as_bytes()).unwrap();
            w.finish().unwrap();
        }
        let bo = extract_broadcasts(&zp, &SourceBudget::default()).unwrap();
        assert_eq!(bo.csv.lines().count(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn timelines_wearable_no_section_unsupported_format() {
        let input = write_input("w3", "[persist.sys.timezone]: [UTC]\nnothing here\n");
        let err = extract_wearable(&input, &SourceBudget::default()).unwrap_err();
        assert!(
            matches!(
                err,
                EngineError::Source(SourceError::UnsupportedFormat { .. })
            ),
            "无 wearable 段必须是 UnsupportedFormat: {err}"
        );
        std::fs::remove_dir_all(input.parent().unwrap()).unwrap();
    }

    #[test]
    fn timelines_missing_input_is_input_io() {
        let dir = temp_dir("io");
        std::fs::create_dir_all(&dir).unwrap();
        let err =
            extract_broadcasts(&dir.join("no-such.txt"), &SourceBudget::default()).unwrap_err();
        assert!(
            matches!(err, EngineError::Source(SourceError::Io { .. })),
            "缺失输入必须是 INPUT_IO: {err}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn activity_fixture() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/activity/synthetic-activity.txt")
    }

    fn activity_packages() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/activity/synthetic-activity-packages.json")
    }

    #[test]
    fn activity_engine_fixture_canonical_rows() {
        let out = extract_activity(
            &activity_fixture(),
            &activity_packages(),
            &SourceBudget::default(),
        )
        .unwrap();
        assert!(out.warnings.is_empty(), "正例 warnings 必须为空");
        assert_eq!(out.logs.len(), 1);
        assert_eq!(out.logs["SYSTEM LOG"].start_ms, 1_451_594_699_609);
        assert!(out
            .csv
            .starts_with("metric,type,start_time,end_time,value,opt\n"));
        // 11 数据记录＋1 header＝12 CSV records；am_wtf 内嵌 LF → 13 物理行。
        assert_eq!(out.csv.lines().count(), 13);
        assert_eq!(out.csv.matches('\n').count(), 13);
        assert!(out.csv.contains("ANR,service,1451594699609,1451594699609,"));
        assert!(out
            .csv
            .contains("Activity Manager Proc,service,1451597365370,1451681099609,"));
    }

    #[test]
    fn activity_engine_negative_is_input_corrupt() {
        let negative = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/activity/synthetic-activity-am-wtf.txt");
        let err = extract_activity(&negative, &activity_packages(), &SourceBudget::default())
            .unwrap_err();
        match err {
            EngineError::Source(SourceError::InputCorrupt { detail }) => {
                assert_eq!(detail, "am_wtf event with non expected format: am_wtf")
            }
            other => panic!("必须是 InputCorrupt: {other}"),
        }
    }

    #[test]
    fn activity_engine_missing_packages_is_input_io() {
        let dir = temp_dir("activity-io");
        std::fs::create_dir_all(&dir).unwrap();
        let err = extract_activity(
            &activity_fixture(),
            &dir.join("no-such.json"),
            &SourceBudget::default(),
        )
        .unwrap_err();
        assert!(
            matches!(err, EngineError::Source(SourceError::Io { .. })),
            "缺失 packages 必须是 INPUT_IO: {err}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
