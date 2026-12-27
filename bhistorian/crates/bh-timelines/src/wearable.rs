//! wearable/wearable.go:33-164 语义迁移。`timeZone` 捕获组被冻结 Parse 忽略
//! （偏移由 loc 决定，忠实保留）；reason 缺席时值含尾部空格；段 break 只在
//! 再次命中非 wearable SERVICE 头发生。i64 运算按 Go 语义环绕。

use std::sync::LazyLock;

use crate::btime::{parse_int, parse_tz_location, time_stamp_to_ms_in};
use crate::csvline::{CsvState, Entry};
use crate::subexp::{subexp_names, Regex};

static RPC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?P<timeStamp>[\d-]+\s\d\d:\d\d:\d\d)",
        r"[\.\:]",
        r"(?P<remainder>\d+)",
        r"(?P<timeZone>[+-]?\d+)?",
        r":\s",
        r"(?P<action>[\w\*]+)",
        r"\s*\[.*\]\s",
        r"(?P<source>\w+)",
        r"\s(->\s(?P<destination>\w+)\s\(via\s+(?P<via>\w+)\)\s)?",
        r"(?P<detail>.+)$"
    ))
});
static TRANSPORT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^\w+:\s",
        r"(?P<timeStamp>[\d-]+\s\d\d:\d\d:\d\d)",
        r",\s",
        r"(?P<detail>writes/reads\s\(\d+/\d+\),\sbytes\s\(\d+/\d+\))",
        r",\sduration\s",
        r"(?P<duration>[\d\:]+)",
        r"(,\s(?P<reason>.*))?$"
    ))
});
static SERVICE_DUMP_SECTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^SERVICE\s(?P<service>\S+)\s\w+\spid=\d+$"));

const WEARABLE_SERVICE: &str = "com.google.android.gms/.wearable.service.WearableService";

pub fn parse(f: &str, loc: &str) -> (bool, String, Vec<String>) {
    if let Err(e) = parse_tz_location(loc) {
        return (false, String::new(), vec![e]);
    }
    let mut csv = CsvState::new();
    let mut errs: Vec<String> = Vec::new();
    let mut matched = false;

    let section = extract_wearable_service_dump(f);
    for l in section.split('\n') {
        if let Some(result) = subexp_names(&RPC_RE, l) {
            let timestamp =
                match time_stamp_to_ms_in(result.get("timeStamp"), result.get("remainder"), loc) {
                    Ok(v) => v,
                    Err(e) => {
                        errs.push(e);
                        continue;
                    }
                };
            matched = true;
            let a = result.get("action");
            let s = result.get("source");
            let d = result.get("destination");
            let v = result.get("via");
            let dt = result.get("detail");

            let mut event_type = "direct";
            if a.is_empty() {
                errs.push("Invalid action string.".to_string());
                continue;
            }
            if a.ends_with('*') {
                event_type = "exception";
            } else if v == "cloud" {
                event_type = "cloud";
            }

            let value = format!("{event_type}: {a} from {s} to {d} via {v} {dt}").replace(',', " ");
            csv.print_instant_event(&Entry {
                desc: "Wearable RPC".to_string(),
                start: timestamp,
                metric_type: event_type.to_string(),
                value,
                opt: String::new(),
            });
        }
        if let Some(result) = subexp_names(&TRANSPORT_RE, l) {
            let timestamp = match time_stamp_to_ms_in(result.get("timeStamp"), "000", loc) {
                Ok(v) => v,
                Err(e) => {
                    errs.push(e);
                    continue;
                }
            };
            let duration = match parse_duration_ms(result.get("duration")) {
                Ok(v) => v,
                Err(e) => {
                    errs.push(e);
                    continue;
                }
            };
            matched = true;
            let dt = result.get("detail");
            let rs = result.get("reason");
            let value = format!("{dt}, {rs}").replace(',', " ");
            csv.print(
                "Wearable Transport",
                "transport",
                timestamp,
                timestamp.wrapping_add(duration),
                &value,
                "",
            );
        }
    }
    (matched, csv.into_string(), errs)
}

fn extract_wearable_service_dump(input: &str) -> String {
    let mut in_wearable_section = false;
    let mut wearable: Vec<&str> = Vec::new();
    'outer: for line in input.split('\n') {
        let line = line.trim();
        if let Some(result) = subexp_names(&SERVICE_DUMP_SECTION_RE, line) {
            let in_ = result.get("service").contains(WEARABLE_SERVICE);
            if in_wearable_section && !in_ {
                break 'outer;
            }
            if in_ {
                in_wearable_section = true;
                continue 'outer;
            }
            continue 'outer;
        }
        if in_wearable_section {
            wearable.push(line);
        }
    }
    wearable.join("\n")
}

fn parse_duration_ms(duration: &str) -> Result<i64, String> {
    let mut return_value: i64 = 0;
    for value in duration.split(':') {
        return_value = return_value.wrapping_mul(60);
        let v = parse_int(value)?;
        return_value = return_value.wrapping_add(v);
    }
    Ok(return_value.wrapping_mul(1000))
}
