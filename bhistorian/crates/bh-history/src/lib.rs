//! bh-history（设计 7.2 / 实施文档 §2）
//!
//! 状态：M1-2-d 已落地——在 M1-2-a（`lex`/`timeline`）与 M1-2-b（`types`/`state`/`update`/
//! `analyze`/`power`/`appid`）之上补齐：`csv_state`（真实 CSV 状态机与 Go csv.Writer 引号语义）、
//! `csv_parse`（Go csv.Reader 语义与 `ExtractEvents`）、`delta`（`deltaMapping`/`formatDelta`）、
//! `report`（`AnalyzeHistory` 驱动、OVERFLOW `extractLevel` 重放、电平摘要 CSV）、
//! `uidmap`（`UIDAndPackageNameMapping`/`matchServiceWithPackageInfo`/KnownUIDs）、
//! `scrub`（`ScrubPII` 手工复刻）与 `packages`（`ExtractAppsFromBugReport`，M1-2-d）。
//! registry 仍无 h/hsp 条目；端到端 golden 已与冻结 history-parse oracle 对拍签入
//! （`testdata/golden/*history*-golden.csv`，对拍工具 `tools/oracle/compare-history.py`）。

pub mod analyze;
pub mod appid;
pub mod csv_parse;
pub mod csv_sink;
pub mod csv_state;
pub mod delta;
pub mod lex;
pub mod packages;
pub mod power;
pub mod report;
pub mod scrub;
pub mod state;
pub mod timeline;
pub mod types;
pub mod uidmap;
pub mod update;

pub use analyze::{analyze_data, analyze_history_line, parse_data_token, CUT_TIME_MS};
pub use appid::{app_id, app_id_from_string};
pub use csv_parse::{extract_events, parse_csv, Event};
pub use csv_sink::{CsvCall, CsvEntry, CsvEvent, CsvSink, PowerStateTimer, RecordingCsv};
pub use csv_state::{CsvRecord, CsvState, CPU_RUNNING, FILE_HEADER, REBOOT, UNKNOWN_WAKEUP};
pub use delta::{format_delta, DeltaMapping};
pub use lex::{
    classify_line, parse_history_line, parse_string_pool_line, parse_version_line, HistoryEvent,
    HistoryLine, LineClass, StringPoolLine, VersionLine,
};
pub use packages::{
    extract_apps_from_app_ops_dump, extract_apps_from_bug_report, extract_apps_from_package_dump,
};
pub use power::{parse_power_states, subtract_power_states};
pub use report::{
    analyze_history, battery_level_summaries_to_csv, extract_level, AnalysisReport, BATTERY_LEVEL,
};
pub use scrub::scrub_pii;
pub use state::{
    cal_total_sync, conclude_active_from_state, summarize_active_state, ActivitySummary,
    DeviceState, FORMAT_BATTERY_LEVEL, FORMAT_TOTAL_TIME,
};
pub use timeline::{fix_timeline, TimelineError};
pub use types::{
    AppCPUUsage, Dcpu, Dist, Dpst, PowerState, ServiceUID, TsBool, TsInt, TsString, Voter,
    TS_STRING_DEFAULT, UNKNOWN_SCREEN_ON_REASON,
};
pub use uidmap::{
    group_name, match_service_with_package_info, package_name, package_uid_group_name,
    uid_and_package_name_mapping, PackageInfo, PackageUIDMapping,
};
pub use update::update_state;
