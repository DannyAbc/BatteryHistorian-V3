//! dmesg/dmesg.go:31-197 语义迁移。段门 quirk 忠实保留：`inSection` 只控制
//! 离开 KERNEL LOG (dmesg) 段即 break，段外/段前 entryRE 行照样解析；`avc:
//! denied` 为精确单空格子串；空输入 header-only、StartMs=0、无错误。
//! i64 运算按 Go 语义环绕。

use std::sync::LazyLock;

use crate::btime::{parse_int, sec_fraction_as_ms, time_stamp_to_ms};
use crate::csvline::{CsvState, Entry};
use crate::subexp::{subexp_names, Regex};

static ENTRY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^",
        r"<\d+>",
        r"\s*\[\s*",
        r"(?P<secondsSinceBoot>[^.]+)",
        r"[.]",
        r"(?P<remainder>\d+)",
        r"\s*\]\s*",
        r"(?P<details>.*)"
    ))
});
static TIME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"PM: suspend ",
        r"(?P<transition>(exit|entry))",
        r"\s+",
        r"(?P<timeStamp>[\d-\s:]+)",
        r"[.]",
        r"(?P<remainder>\d+)",
        r"\s+UTC"
    ))
});
static BUGREPORT_SECTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"------\s+(?P<section>.*)\s+-----"));

const SECTION: &str = "KERNEL LOG (dmesg)";

pub struct Data {
    pub csv: String,
    pub start_ms: i64,
    pub errors: Vec<String>,
}

#[derive(Default, Clone, Copy)]
struct TimeMapping {
    since_boot_ms: i64,
    unix_ms: i64,
}

fn secs_to_ms(secs: &str, remainder: &str) -> Result<i64, String> {
    let parsed = parse_int(secs)?;
    let ms = sec_fraction_as_ms(remainder)?;
    Ok(parsed.wrapping_mul(1000).wrapping_add(ms))
}

fn boot_to_unix_ms(boot_ms: i64, tm: TimeMapping) -> i64 {
    if tm.unix_ms == 0 {
        return boot_ms;
    }
    tm.unix_ms
        .wrapping_add(boot_ms)
        .wrapping_sub(tm.since_boot_ms)
}

fn parse_event(cur: TimeMapping, boot_ms: i64, details: &str) -> Option<Entry> {
    if let Some(rest) = details.strip_prefix("lowmemorykiller:") {
        return Some(Entry {
            desc: "Low memory killer".to_string(),
            start: boot_to_unix_ms(boot_ms, cur),
            metric_type: "service".to_string(),
            value: rest.trim().to_string(),
            opt: String::new(),
        });
    }
    if details.contains("avc: denied") {
        return Some(Entry {
            desc: "SELinux denial".to_string(),
            start: boot_to_unix_ms(boot_ms, cur),
            metric_type: "service".to_string(),
            value: details.to_string(),
            opt: String::new(),
        });
    }
    None
}

pub fn parse(f: &str) -> Data {
    let mut in_section = false;
    let mut in_suspend = false;
    let mut first = TimeMapping::default();
    let mut cur = TimeMapping::default();
    let mut csv = CsvState::new();
    let mut pending: Vec<Entry> = Vec::new();
    let mut errs: Vec<String> = Vec::new();

    for line in f.split('\n') {
        if let Some(result) = subexp_names(&BUGREPORT_SECTION_RE, line) {
            if result.get("section").trim() == SECTION {
                in_section = true;
                continue;
            } else if in_section {
                break;
            }
            continue;
        }
        let result = match subexp_names(&ENTRY_RE, line) {
            Some(r) => r,
            None => continue,
        };
        let boot_ms = match secs_to_ms(result.get("secondsSinceBoot"), result.get("remainder")) {
            Ok(v) => v,
            Err(e) => {
                errs.push(e);
                continue;
            }
        };
        if first.since_boot_ms == 0 {
            first.since_boot_ms = boot_ms;
        }
        let details = result.get("details").trim().to_string();

        if let Some(t) = subexp_names(&TIME_RE, &details) {
            let unix_ms = match time_stamp_to_ms(t.get("timeStamp"), t.get("remainder")) {
                Ok(v) => v,
                Err(e) => {
                    errs.push(e);
                    continue;
                }
            };
            in_suspend = t.get("transition") == "entry";
            cur.unix_ms = unix_ms;
            cur.since_boot_ms = boot_ms;
            if first.unix_ms == 0 {
                first.unix_ms = boot_to_unix_ms(first.since_boot_ms, cur);
                for p in &mut pending {
                    if in_suspend {
                        p.start = boot_to_unix_ms(p.start, cur);
                        csv.print_instant_event(p);
                    } else {
                        errs.push(format!("{} event during suspend", p.desc));
                    }
                }
            }
            pending.clear();
            continue;
        }
        if in_suspend {
            continue;
        }
        let e = match parse_event(cur, boot_ms, &details) {
            Some(e) => e,
            None => continue,
        };
        if cur.unix_ms == 0 {
            pending.push(e);
        } else {
            csv.print_instant_event(&e);
        }
    }
    Data {
        csv: csv.into_string(),
        start_ms: first.unix_ms,
        errors: errs,
    }
}
