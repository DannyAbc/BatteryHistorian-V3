use std::collections::BTreeMap;

use bh_history::{PackageInfo, PackageUIDMapping};
use bh_output::bh_app_stats::build_app_data;
use bh_output::bh_checkin_model::{parse_checkin_model, BhCheckinModelInput, BhSensorInfo};
use bh_output::bh_history_stats::build_history_data;
use bh_output::bh_report_model::BhReportData;
use bh_output::bh_system_stats::build_system_data;

pub fn build_bh_report_data(
    text: &str,
    pkgs: &[PackageInfo],
    upm: &PackageUIDMapping,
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
    let history = build_history_data(&rep.summaries, crate::go_time_string_ms);
    let system = build_system_data(&model, true);
    let app = build_app_data(&model);
    BhReportData {
        system,
        history,
        app,
        notes: Vec::new(),
    }
}
