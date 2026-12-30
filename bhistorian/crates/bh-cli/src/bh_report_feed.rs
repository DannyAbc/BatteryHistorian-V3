use std::collections::BTreeMap;

use bh_history::{PackageInfo, PackageUIDMapping};
use bh_output::bh_app_stats::build_app_data;
use bh_output::bh_checkin_model::{parse_checkin_model, BhCheckinModelInput, BhSensorInfo};
use bh_output::bh_history_stats::build_history_data;
use bh_output::bh_report_model::BhReportData;
use bh_output::bh_system_stats::{build_system_data, build_system_data_corrected};

pub fn build_bh_report_data(
    text: &str,
    pkgs: &[PackageInfo],
    upm: &PackageUIDMapping,
    log_timezone: Option<&str>,
    presentation: Option<&crate::ReportPresentation>,
) -> BhReportData {
    let sensors: BTreeMap<i32, BhSensorInfo> = BTreeMap::new();
    let model = parse_checkin_model(&BhCheckinModelInput {
        report_text: text,
        report_version_hint: 0,
        pkgs,
        sensors: &sensors,
        device: String::new(),
    });
    let mut csv_buf = String::new();
    let rep = bh_history::analyze_history(
        &mut csv_buf,
        text,
        bh_history::FORMAT_TOTAL_TIME,
        upm,
        false,
    );
    let has_checkin_stats = model.system.battery.is_some()
        || model.system.misc.is_some()
        || model.system.power_use_summary.is_some()
        || !model.apps.is_empty();
    let (history, mut system) = if let Some(presentation) = presentation {
        let timezone = presentation
            .display_timezone
            .as_deref()
            .or(log_timezone)
            .and_then(|name| name.parse::<chrono_tz::Tz>().ok())
            .unwrap_or(chrono_tz::UTC);
        (
            build_history_data(&rep.summaries, |ms| go_time_string_in_zone(ms, timezone)),
            build_system_data_corrected(&model, true),
        )
    } else {
        (
            build_history_data(&rep.summaries, crate::go_time_string_ms),
            build_system_data(&model, true),
        )
    };
    if !has_checkin_stats {
        system.realtime_text = "N/A".to_string();
        system.sections.clear();
        system.sidebar.clear();
    }
    let app = build_app_data(&model);
    BhReportData {
        system,
        history,
        app,
        notes: if has_checkin_stats {
            Vec::new()
        } else {
            vec!["CHECKIN aggregate statistics unavailable; values are not evaluated".to_string()]
        },
    }
}

fn go_time_string_in_zone(ms: i64, timezone: chrono_tz::Tz) -> String {
    use chrono::TimeZone;
    let Some(utc) = chrono::Utc.timestamp_millis_opt(ms).single() else {
        return crate::go_time_string_ms(ms);
    };
    let local = utc.with_timezone(&timezone);
    let mut fraction = format!("{:03}", ms.rem_euclid(1_000));
    while fraction.ends_with('0') {
        fraction.pop();
    }
    if !fraction.is_empty() {
        fraction.insert(0, '.');
    }
    format!(
        "{}{} {} {}",
        local.format("%Y-%m-%d %H:%M:%S"),
        fraction,
        local.format("%z"),
        local.format("%Z")
    )
}

#[cfg(test)]
mod tests {
    use super::go_time_string_in_zone;

    #[test]
    fn display_timezone_changes_only_the_timestamp_representation() {
        assert_eq!(
            go_time_string_in_zone(0, chrono_tz::Asia::Shanghai),
            "1970-01-01 08:00:00 +0800 CST"
        );
        assert_eq!(
            go_time_string_in_zone(1_234, chrono_tz::UTC),
            "1970-01-01 00:00:01.234 +0000 UTC"
        );
    }
    #[test]
    fn history_only_input_does_not_fabricate_checkin_aggregates() {
        let upm = bh_history::PackageUIDMapping::default();
        let report = super::build_bh_report_data(
            "9,0,i,vers,35,200,X,Y\n9,h,0:RESET:TIME:1000\n",
            &[],
            &upm,
            Some("Asia/Shanghai"),
            None,
        );
        assert_eq!(report.system.realtime_text, "N/A");
        assert!(report.system.sections.is_empty());
        assert!(report.app.apps.is_empty());
        assert_eq!(report.notes.len(), 1);
    }
}
