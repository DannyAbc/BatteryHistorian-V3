//! 双报告 checkin 比较闭包编排（M1-4，`checkin-comparison/v1`）。
//!
//! `compare_checkin(first, second)` 按 analyzer 锚点确定 earlier/later（dumpstate
//! 序；同秒按 totalRealtime 较长者为 later；完全并列 first 为 later），随后按
//! 设备身份与起点分派三种模式：
//! - 同设备＋同起点 → `delta`（bh-delta 同起点入口：数值差＋锚点＋step 后缀；
//!   PowerUseItem 差为 nil → 无 power.use.* 记录，对齐 subtractRepeatedMessage）；
//! - 同设备＋不同起点 → `normalized_pair`（两侧各自 NormalizeStats 语义归一化后
//!   并列，later,early）；
//! - 不同设备或身份不可验证 → `independent_pair`（两侧原始并列）。
//!
//! 两报告均须 raw parse 成功且 report version 11..21，否则 `UNSUPPORTED_VERSION`
//! 或既有输入错误；归一化分母为 0 → `NORMALIZATION_ZERO_DURATION`（CLI rc=2）。
//! 变换后的 raw 记录经既有 `bh_checkin::project_records` 回 records/v1；每个结果
//! 使用其 later/early 自身 source_id，单一 delta 使用 later 的 source_id/envelope_id。

use std::path::Path;

use bh_checkin::{project_records, CheckinParseOutput, ProjectionContext};
use bh_delta::{
    battery_hours, delta_records, normalize_records, ComparisonMode, ComparisonWarning, Role,
    SameStartAnchors,
};
use bh_record::Envelope;

use crate::extract::ExtractOutcome;
use crate::{EngineError, SourceBudget};

/// 比较结果项（role + 既有 Envelope；results 固定 delta 或 later,early）。
#[derive(Debug)]
pub struct ComparisonResultItem {
    pub role: Role,
    pub envelope: Envelope,
}

/// `checkin-comparison/v1` 外层结果。
#[derive(Debug)]
pub struct ComparisonReport {
    pub contract: &'static str,
    pub mode: ComparisonMode,
    pub results: Vec<ComparisonResultItem>,
    pub warnings: Vec<ComparisonWarning>,
    /// delta 专有：`timeline_source=later`（其他时间线不进入本批输出）。
    pub timeline_source: Option<&'static str>,
    /// delta 专有：同起点锚点四写（start_clock/start_time_usec/end/capacity，
    /// 从 later/earlier 原始数据计算并已应用到 delta 输出）。
    pub anchors: Option<SameStartAnchors>,
}

/// 比较闭包错误（映射现有 `UNSUPPORTED_VERSION`/输入错误与稳定
/// `NORMALIZATION_ZERO_DURATION`）。
#[derive(Debug)]
pub enum CompareError {
    /// 输入/解析错误（既有错误码）。
    Engine(EngineError),
    /// report version 未登记（不在 11..21）。
    UnsupportedVersion { detail: String },
    /// 归一化分母为 0（稳定码 `NORMALIZATION_ZERO_DURATION`）。
    NormalizationZeroDuration,
}

impl std::fmt::Display for CompareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompareError::Engine(e) => write!(f, "{e}"),
            CompareError::UnsupportedVersion { detail } => write!(f, "{detail}"),
            CompareError::NormalizationZeroDuration => {
                write!(f, "battery real time cannot be 0")
            }
        }
    }
}

impl CompareError {
    pub fn code(&self) -> &'static str {
        match self {
            CompareError::Engine(e) => e.code(),
            CompareError::UnsupportedVersion { .. } => "UNSUPPORTED_VERSION",
            CompareError::NormalizationZeroDuration => "NORMALIZATION_ZERO_DURATION",
        }
    }
}

impl From<EngineError> for CompareError {
    fn from(e: EngineError) -> Self {
        CompareError::Engine(e)
    }
}

/// raw bt 行的数值字段（time 排序与起点判定用）。
fn bt_number(out: &ExtractOutcome, field: &str) -> Option<f64> {
    out.raw
        .records
        .iter()
        .find(|r| r.order_key.metric_name == "checkin.bt")
        .and_then(|r| r.values.get(field))
        .and_then(|v| match v {
            bh_record::RecordValue::Int(i) => Some(*i as f64),
            bh_record::RecordValue::Float(f) => Some(*f),
            _ => None,
        })
}

/// earlier/later（analyzer 锚点：dumpstate 排序；同秒 totalRealtime 较长者为
/// later；完全并列 first 为 later）。
fn pick_earlier_later<'a>(
    first: &'a ExtractOutcome,
    second: &'a ExtractOutcome,
) -> (&'a ExtractOutcome, &'a ExtractOutcome) {
    let sec_a = first.dumpstate_utc_us.unwrap_or(0) / 1_000_000;
    let sec_b = second.dumpstate_utc_us.unwrap_or(0) / 1_000_000;
    if sec_a == sec_b {
        if bt_number(second, "total_realtime_msec") > bt_number(first, "total_realtime_msec") {
            (first, second)
        } else {
            (second, first)
        }
    } else if sec_b < sec_a {
        (second, first)
    } else {
        (first, second)
    }
}

/// 设备身份可验证（两侧存在、非空、非 `not available` 且精确相等）。
fn same_device(a: &ExtractOutcome, b: &ExtractOutcome) -> bool {
    let ok = |d: &Option<String>| {
        d.as_deref()
            .is_some_and(|s| !s.is_empty() && s != "not available")
    };
    ok(&a.device_id) && ok(&b.device_id) && a.device_id == b.device_id
}

/// 投影上下文（每个结果用自身 later/early 身份）。
fn project_side(
    out: &ExtractOutcome,
    records: Vec<bh_record::StandardRecord>,
) -> Result<Envelope, EngineError> {
    let parsed = CheckinParseOutput {
        records,
        notices: Default::default(),
        stats: Default::default(),
    };
    let shared = &out.entity_mapping.shared_labels;
    let projected = project_records(
        &parsed,
        &ProjectionContext {
            source_id: &out.source,
            entry_name: "checkin-comparison",
            build_fingerprint: out.build_fingerprint.as_deref(),
            session_sdk_version: None,
            shared_uid_labels: if shared.is_empty() {
                None
            } else {
                Some(shared)
            },
        },
    );
    let mut projected = projected;
    projected.sort_by(|a, b| a.order_key.cmp(&b.order_key));
    let envelope = Envelope::new(out.envelope.envelope_id.clone(), projected);
    envelope
        .validate()
        .map_err(bh_store::StoreError::InvalidRecord)?;
    Ok(envelope)
}

/// 双报告比较闭包入口。
pub fn compare_checkin(
    first: &Path,
    second: &Path,
    budget: &SourceBudget,
) -> Result<ComparisonReport, CompareError> {
    let a = crate::extract_checkin_records_with_package_metadata(first, budget)?;
    let b = crate::extract_checkin_records_with_package_metadata(second, budget)?;

    // 版本门：两报告均须 report version 11..21（本批仅 11..21 关闭）。
    for (name, out) in [("first", &a), ("second", &b)] {
        match out.stats.report_version {
            Some(v) if (11..=21).contains(&v) => {}
            other => {
                return Err(CompareError::UnsupportedVersion {
                    detail: format!(
                        "{name}: report version {other:?} outside registered 11..21 (checkin-comparison/v1); for modern v35/v36 use power-window"
                    ),
                })
            }
        }
    }

    let (earlier, later) = pick_earlier_later(&a, &b);
    let start_a = bt_number(&a, "start_clock_time_msec");
    let start_b = bt_number(&b, "start_clock_time_msec");
    let same_start = start_a.is_some() && start_a == start_b;

    let mode = if !same_device(&a, &b) {
        ComparisonMode::IndependentPair
    } else if same_start {
        ComparisonMode::Delta
    } else {
        ComparisonMode::NormalizedPair
    };

    let mut warnings: Vec<ComparisonWarning> = Vec::new();
    let mut anchors: Option<SameStartAnchors> = None;
    let results = match mode {
        ComparisonMode::Delta => {
            // 同起点入口（普通 ComputeDelta 不得代替）：锚点四写由 bh-delta 从
            // later/earlier 原始数据计算并应用（start_clock/start_time_usec/
            // end=later.end/capacity=later，checkin_delta.go:87-95）。
            let out = delta_records(
                &later.raw.records,
                &earlier.raw.records,
                true,
                &later.source,
            );
            warnings.extend(out.warnings.iter().cloned());
            anchors = Some(out.anchors.clone());
            // PowerUseItem 差为 nil → 无 power.use.* 记录（对齐 changed 规则；
            // power.use.* 为投影合成项，须在投影后按存活名过滤）。
            let keep = |r: &bh_record::StandardRecord| {
                let metric = &r.order_key.metric_name;
                if !metric.starts_with("power.use.") {
                    return true;
                }
                out.power_item_names
                    .iter()
                    .any(|n| format!("power.use.{}", n.to_lowercase()) == *metric)
            };
            // App 名称载体（Go subtractApp :314-321：App 输出时 Name/Uid 恒保留，
            // 名称 = processAppInfo 对输入 App.Child 集的派生；subtractAppChild
            // :469-487 的 changed 门只滤 Child 条目、不影响 Name）。raw 域名称
            // 载体 = `checkin.uid` 载体（投影 uid_children → app_display_name）：
            // delta 输出的载体已按 Child diff 门过滤，故投影前改喂名称载体——
            // later 侧 appID 取 later 载体（`a1.GetName()`），earlier 独有 appID
            // 取 earlier 载体（`a2.GetName()` 回退）；仅作命名源，`checkin.uid`
            // 不产投影记录，golden 实体命名逐字节不变。
            fn is_uid(r: &bh_record::StandardRecord) -> bool {
                r.order_key.metric_name == "checkin.uid"
            }
            fn app_id_of(r: &bh_record::StandardRecord) -> Option<i64> {
                match r.values.get("app_id") {
                    Some(bh_record::RecordValue::Int(i)) => Some(*i),
                    _ => None,
                }
            }
            let later_ids: std::collections::BTreeSet<i64> = later
                .raw
                .records
                .iter()
                .filter(|r| is_uid(r))
                .filter_map(app_id_of)
                .collect();
            let mut project_input: Vec<bh_record::StandardRecord> =
                out.records.iter().filter(|r| !is_uid(r)).cloned().collect();
            project_input.extend(
                later
                    .raw
                    .records
                    .iter()
                    .filter(|r| is_uid(r))
                    .chain(earlier.raw.records.iter().filter(|r| {
                        is_uid(r) && !app_id_of(r).is_some_and(|id| later_ids.contains(&id))
                    }))
                    .cloned(),
            );
            let mut envelope = project_side(later, project_input)?;
            envelope.records.retain(keep);
            envelope.validate().map_err(|e| {
                CompareError::Engine(EngineError::Store(bh_store::StoreError::InvalidRecord(e)))
            })?;
            vec![ComparisonResultItem {
                role: Role::Delta,
                envelope,
            }]
        }
        ComparisonMode::NormalizedPair => {
            let mut side =
                |out: &ExtractOutcome| -> Result<Vec<bh_record::StandardRecord>, CompareError> {
                    let hours =
                        battery_hours(bt_number(out, "battery_realtime_msec").unwrap_or(0.0))
                            .map_err(|_| CompareError::NormalizationZeroDuration)?;
                    Ok(normalize_records(&out.raw.records, hours, &mut warnings))
                };
            let later_records = side(later)?;
            let earlier_records = side(earlier)?;
            vec![
                ComparisonResultItem {
                    role: Role::Later,
                    envelope: project_side(later, later_records)?,
                },
                ComparisonResultItem {
                    role: Role::Early,
                    envelope: project_side(earlier, earlier_records)?,
                },
            ]
        }
        ComparisonMode::IndependentPair => {
            vec![
                ComparisonResultItem {
                    role: Role::Later,
                    envelope: project_side(later, later.raw.records.clone())?,
                },
                ComparisonResultItem {
                    role: Role::Early,
                    envelope: project_side(earlier, earlier.raw.records.clone())?,
                },
            ]
        }
    };

    Ok(ComparisonReport {
        contract: "checkin-comparison/v1",
        mode,
        results,
        warnings,
        timeline_source: if mode == ComparisonMode::Delta {
            Some("later")
        } else {
            None
        },
        anchors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAME_LATE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/bugreport/synthetic-delta-same-start-late.txt"
    );
    const SAME_EARLY: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/bugreport/synthetic-delta-same-start-early.txt"
    );
    const ROLLBACK_LATE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/bugreport/synthetic-delta-rollback-late.txt"
    );
    const ROLLBACK_EARLY: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/bugreport/synthetic-delta-rollback-early.txt"
    );

    fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bh-engine-compare-{}-{}-{}",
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

    fn report(device: &str, start: &str, version: &str) -> String {
        format!(
            "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
[persist.sys.timezone]: [Asia/Shanghai]\n\
[ro.build.version.sdk]: [23]\n\
[ro.product.model]: [Nexus 5]\n\
{device}\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,{version},21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,0,l,bt,0,7200000,100,8000000,200,{start},300,400,500,600,700\n\
9,0,l,dc,10,20,5,15,100,200\n\
9,10001,l,ua,5,8,0\n\
------ SECTION DUMPSYS (batterystats) ------\n\
x\n"
        )
    }

    /// 同起点 delta：模式/记录数/序与 golden 形状一致（8 条，timeline_source=later）。
    #[test]
    fn checkin_comparison_delta_same_start_shape() {
        let report = compare_checkin(
            std::path::Path::new(SAME_LATE),
            std::path::Path::new(SAME_EARLY),
            &SourceBudget::default(),
        )
        .unwrap();
        assert_eq!(report.contract, "checkin-comparison/v1");
        assert_eq!(report.mode, ComparisonMode::Delta);
        assert_eq!(report.timeline_source, Some("later"));
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].role, Role::Delta);
        let metrics: Vec<&str> = report.results[0]
            .envelope
            .records
            .iter()
            .map(|r| r.order_key.metric_name.as_str())
            .collect();
        assert_eq!(
            metrics,
            vec![
                "battery.discharge",
                "battery.time",
                // P15 起 delta 输出含 power.summary（pws raw 经 project_records 投影）。
                "power.summary",
                "system.charge_step",
                "system.discharge_step",
                "checkin.meta",
                "app.user_activity.button",
                "app.user_activity.other",
            ],
            "记录集与序必须与 golden 一致（无 power.use.*）"
        );
    }

    /// 同起点锚点四写端到端（修订 1）：真实 fixture（含 pws 行）经 engine compare
    /// 计算并进入比较报告——start 非零来自 earlier bt；capacity 为非零 later
    /// `pws.battery_capacity_mah`（same-start=4200、rollback=4100，回退不做差减/钳制）；
    /// end_time_usec=0 为冻结忠实（TXT 车道 BucketSnapshotMsec 缺省 → EndTimeUsec=0，
    /// 非待修缺口）。
    #[test]
    fn checkin_comparison_delta_anchors_flow_to_report() {
        let out = compare_checkin(
            std::path::Path::new(SAME_LATE),
            std::path::Path::new(SAME_EARLY),
            &SourceBudget::default(),
        )
        .unwrap();
        let anchors = out.anchors.expect("delta 必须携带同起点锚点");
        assert_eq!(anchors.start_clock_msec, 1411399763148 + 8000000);
        assert_eq!(anchors.start_time_usec, 1411407763148000);
        assert_eq!(anchors.end_time_usec, 0, "end=0 冻结忠实（选项 a）");
        assert_eq!(
            anchors.battery_capacity_mah, 4200.0,
            "capacity=非零 later pws 值（不取 early/差值/bt estimated）"
        );
        // rollback：capacity 也不做差减或钳制，恒 later 自身值 4100。
        let rb = compare_checkin(
            std::path::Path::new(ROLLBACK_LATE),
            std::path::Path::new(ROLLBACK_EARLY),
            &SourceBudget::default(),
        )
        .unwrap();
        let rb_anchors = rb.anchors.expect("rollback delta 必须携带同起点锚点");
        assert_eq!(rb_anchors.end_time_usec, 0);
        assert_eq!(rb_anchors.battery_capacity_mah, 4100.0);
        // 非 delta 模式无锚点。
        let a = temp_file(
            "anchor-a",
            &report("DeviceID: 123456789012345\n", "1411399763999", "21"),
        );
        let b = temp_file(
            "anchor-b",
            &report("DeviceID: 123456789012345\n", "1411399763148", "21"),
        );
        let pair = compare_checkin(&a, &b, &SourceBudget::default()).unwrap();
        assert!(pair.anchors.is_none(), "normalized_pair 无同起点锚点");
        std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
    }

    /// 缺失/`not available` DeviceID → IndependentPair（不猜同设备）。
    #[test]
    fn checkin_comparison_missing_device_id_enters_independent_pair() {
        for device in ["", "DeviceID: not available\n"] {
            let a = temp_file("dev-a", &report(device, "1411399763148", "21"));
            let b = temp_file("dev-b", &report(device, "1411399763148", "21"));
            let out = compare_checkin(&a, &b, &SourceBudget::default()).unwrap();
            assert_eq!(
                out.mode,
                ComparisonMode::IndependentPair,
                "device={device:?}"
            );
            assert_eq!(out.results.len(), 2);
            assert_eq!(out.results[0].role, Role::Later);
            assert_eq!(out.results[1].role, Role::Early);
            std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
        }
        // 同设备同起点 → Delta；同设备不同起点 → NormalizedPair。
        let a = temp_file(
            "dev-c",
            &report("DeviceID: 123456789012345\n", "1411399763148", "21"),
        );
        let b = temp_file(
            "dev-d",
            &report("DeviceID: 123456789012345\n", "1411399763999", "21"),
        );
        let out = compare_checkin(&a, &b, &SourceBudget::default()).unwrap();
        assert_eq!(out.mode, ComparisonMode::NormalizedPair);
        std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
    }

    /// 输入反序等价：first/second 换序后结果一致（earlier/later 由时间锚判定）。
    #[test]
    fn checkin_comparison_input_order_equivalence() {
        let a = compare_checkin(
            std::path::Path::new(SAME_LATE),
            std::path::Path::new(SAME_EARLY),
            &SourceBudget::default(),
        )
        .unwrap();
        let b = compare_checkin(
            std::path::Path::new(SAME_EARLY),
            std::path::Path::new(SAME_LATE),
            &SourceBudget::default(),
        )
        .unwrap();
        assert_eq!(a.mode, b.mode);
        assert_eq!(a.timeline_source, b.timeline_source);
        for (x, y) in a.results.iter().zip(b.results.iter()) {
            assert_eq!(x.role, y.role);
            assert_eq!(
                x.envelope.to_json().unwrap(),
                y.envelope.to_json().unwrap(),
                "反序输入必须产生同一 envelope"
            );
        }
    }

    /// 重复运行字节确定。
    #[test]
    fn checkin_comparison_repeated_runs_byte_deterministic() {
        let json = || {
            let out = compare_checkin(
                std::path::Path::new(SAME_LATE),
                std::path::Path::new(SAME_EARLY),
                &SourceBudget::default(),
            )
            .unwrap();
            out.results[0].envelope.to_json().unwrap()
        };
        assert_eq!(json(), json(), "重复运行 JSON 字节必须一致");
    }

    /// 版本门：report version 不在 11..21 → UNSUPPORTED_VERSION，不产部分结果。
    #[test]
    fn checkin_comparison_unsupported_version_mapped() {
        let a = temp_file(
            "ver-a",
            &report("DeviceID: 123456789012345\n", "1411399763148", "22"),
        );
        let b = temp_file(
            "ver-b",
            &report("DeviceID: 123456789012345\n", "1411399763148", "21"),
        );
        let err = compare_checkin(&a, &b, &SourceBudget::default()).unwrap_err();
        assert_eq!(err.code(), "UNSUPPORTED_VERSION");
        std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
    }
}
