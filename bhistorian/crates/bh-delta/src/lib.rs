//! bh-delta（设计 7.2 / 实施文档 §2；M1-4 checkin delta 与归一化，SRC-011/012/013）。
//!
//! 双报告 System/App 比较闭包的数值内核：
//! - `delta`：同设备同起点 delta（冻结 `ComputeDeltaFromSameDevice` 语义迁移：
//!   数值差、app/repeated 匹配合并、nil/changed 规则、同起点时间锚、
//!   charge/discharge step 后缀、回退保留负值并另发警告）；
//! - `normalize`：同设备不同起点归一化（冻结 `NormalizeStats` 语义迁移：
//!   分母先舍入 2 位、float 商舍入 2 位、int 商向零截断、IDMap 原样保留）。
//!
//! 语义锚点：compat-oracle test-apply tree 的 checkindelta/checkin_delta.go、
//! checkin_normalize.go、checkinparse/checkin_parse.go（BatteryStatsIDMap）、
//! 以及 Go stdlib math.Floor/Ceil、strconv.Itoa（详见 contracts/source-registry.yaml
//! comparison_contracts）。compat 树 ComputeDelta*（float64 槽位不受支持）与
//! normalized-delta 不在本闭包内（registry 登记禁用原因）。
//!
//! 输出值在投影值口径内按 projector 语义编码（bt/dc 为 int 系——与
//! project_records.py 的 `_as_int` 一致；computed_power_mah 恒 float；ua count
//! 保留计算值由投影 `_as_int` 截断），保证变换后 raw 记录经既有
//! `bh_checkin::project_records` 得到与 golden 逐字段一致的 records/v1。

pub mod delta;
pub mod model;
pub mod normalize;

pub use delta::{delta_records, DeltaOutput};
pub use model::{
    field_slot, is_id_field, round_to_two_decimal, ComparisonMode, ComparisonWarning, Role,
    SameStartAnchors, Slot,
};
pub use normalize::{battery_hours, normalize_records, normalize_value, NormalizeError};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta::build_raw_record;
    use bh_domain::ids::{Id32, SourceId};
    use bh_record::RecordValue;

    fn sid() -> SourceId {
        Id32([7; 32])
    }

    fn i(v: i64) -> RecordValue {
        RecordValue::Int(v)
    }
    fn f(v: f64) -> RecordValue {
        RecordValue::Float(v)
    }

    fn rec(
        metric: &str,
        entity: &str,
        values: Vec<(&str, RecordValue)>,
    ) -> bh_record::StandardRecord {
        let map = values
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        build_raw_record(&sid(), entity, metric, map)
    }

    /// 同起点 fixture 的 bt 向量（PLAN 预演表）。
    fn bt_early() -> Vec<(&'static str, RecordValue)> {
        vec![
            ("start_count", i(0)),
            ("battery_realtime_msec", i(7200000)),
            ("battery_uptime_msec", i(100)),
            ("total_realtime_msec", i(8000000)),
            ("total_uptime_msec", i(200)),
            ("start_clock_time_msec", i(1411399763148)),
            ("screen_off_realtime_msec", i(300)),
            ("screen_off_uptime_msec", i(400)),
            ("estimated_battery_capacity_mah", i(500)),
            ("min_learned_battery_capacity_uah", i(600)),
            ("max_learned_battery_capacity_uah", i(700)),
        ]
    }

    fn bt_late() -> Vec<(&'static str, RecordValue)> {
        vec![
            ("start_count", i(0)),
            ("battery_realtime_msec", i(10800000)),
            ("battery_uptime_msec", i(100)),
            ("total_realtime_msec", i(14000000)),
            ("total_uptime_msec", i(200)),
            ("start_clock_time_msec", i(1411399763148)),
            ("screen_off_realtime_msec", i(300)),
            ("screen_off_uptime_msec", i(400)),
            ("estimated_battery_capacity_mah", i(500)),
            ("min_learned_battery_capacity_uah", i(600)),
            ("max_learned_battery_capacity_uah", i(700)),
        ]
    }

    /// 半值正负舍入 + 近零抑制（对照 Go math.Floor/Ceil 原文，非 half-even）。
    #[test]
    fn round_half_away_from_zero_not_half_even() {
        assert_eq!(round_to_two_decimal(0.005), 0.01);
        assert_eq!(round_to_two_decimal(-0.005), -0.01);
        assert_eq!(round_to_two_decimal(0.004), 0.0);
        assert_eq!(round_to_two_decimal(2.5), 2.5);
        assert_eq!(round_to_two_decimal(11.0 / 3.0), 3.67);
    }

    /// 浮点差近零抑制、非零输出未舍入差（subtractValue Float 分支）。
    #[test]
    fn float_diff_near_zero_suppressed_unrounded_kept() {
        let later = vec![rec(
            "checkin.ua",
            "uid|10001|0",
            vec![("uid", i(10001)), ("other", f(0.104)), ("button", f(0.3))],
        )];
        let earlier = vec![rec(
            "checkin.ua",
            "uid|10001|0",
            vec![("uid", i(10001)), ("other", f(0.1)), ("button", f(0.1))],
        )];
        let out = delta_records(&later, &earlier, false, &sid());
        let got = &out.records[0].values;
        // 0.104-0.1 → roundToTwoDecimal==0 → 抑制不输出。
        assert!(!got.contains_key("other"), "近零浮点差必须抑制: {got:?}");
        // 0.3-0.1 → 未舍入差原样输出。
        match got.get("button") {
            Some(RecordValue::Float(x)) => assert_eq!(*x, 0.3 - 0.1),
            other => panic!("button 应为未舍入 Float 差: {other:?}"),
        }
    }

    /// 整数槽位向零截断；float 槽位舍入 2 位（对照 Go normalizeValue 原文）。
    #[test]
    fn integer_normalize_truncates_toward_zero() {
        assert_eq!(normalize_value("dc", "total_mah", &i(5), 2.0).0, i(2));
        assert_eq!(normalize_value("dc", "total_mah", &i(-5), 2.0).0, i(-2));
        // ua count 为 float32 槽位：5/2→2.5、11/3→3.67（对照 Go 原文 2.5/3.67）。
        assert_eq!(normalize_value("ua", "count", &i(5), 2.0).0, f(2.5));
        assert_eq!(normalize_value("ua", "count", &i(11), 3.0).0, f(3.67));
    }

    /// 零分母稳定错误码。
    #[test]
    fn zero_denominator_reports_stable_code() {
        assert_eq!(
            battery_hours(0.0).unwrap_err(),
            NormalizeError::ZeroDuration
        );
        assert_eq!(
            battery_hours(0.0).unwrap_err().code(),
            "NORMALIZATION_ZERO_DURATION"
        );
        assert_eq!(battery_hours(7200000.0).unwrap(), 2.0);
        assert_eq!(battery_hours(10800000.0).unwrap(), 3.0);
    }

    /// ID 字段取 first 非零/非空值，否则 second（subtractValue id 分支）；
    /// 无 changed 的消息不输出（ID 不构成 changed）。
    #[test]
    fn id_fields_take_first_nonzero_else_second() {
        let later = vec![rec(
            "checkin.bt",
            "",
            vec![
                ("start_clock_time_msec", i(0)),
                ("battery_realtime_msec", i(10)),
            ],
        )];
        let earlier = vec![rec(
            "checkin.bt",
            "",
            vec![
                ("start_clock_time_msec", i(123)),
                ("battery_realtime_msec", i(4)),
            ],
        )];
        let out = delta_records(&later, &earlier, false, &sid());
        assert_eq!(
            out.records[0].values.get("start_clock_time_msec"),
            Some(&i(123)),
            "first 为 0 时取 second"
        );

        let later = vec![rec(
            "checkin.bt",
            "",
            vec![
                ("start_clock_time_msec", i(456)),
                ("battery_realtime_msec", i(10)),
            ],
        )];
        let earlier = vec![rec(
            "checkin.bt",
            "",
            vec![
                ("start_clock_time_msec", i(123)),
                ("battery_realtime_msec", i(4)),
            ],
        )];
        let out = delta_records(&later, &earlier, false, &sid());
        assert_eq!(
            out.records[0].values.get("start_clock_time_msec"),
            Some(&i(456)),
            "first 非零时保留 first"
        );

        // 仅 ID 无变化：消息不输出（nil/changed 规则）。
        let later = vec![rec(
            "checkin.bt",
            "",
            vec![("start_clock_time_msec", i(456))],
        )];
        let earlier = vec![rec(
            "checkin.bt",
            "",
            vec![("start_clock_time_msec", i(123))],
        )];
        let out = delta_records(&later, &earlier, false, &sid());
        assert!(
            out.records.is_empty(),
            "无 changed 的消息不输出: {:?}",
            out.records
        );
    }

    /// 回退保留有符号负值、不钳零，并精确发出 COUNTER_REGRESSION（对照 Go 原文）。
    #[test]
    fn rollback_keeps_negative_values_and_warns() {
        let later = vec![
            rec(
                "checkin.dc",
                "",
                vec![
                    ("lower_bound", i(10)),
                    ("upper_bound", i(20)),
                    ("screen_on", i(5)),
                    ("screen_off", i(15)),
                    ("total_mah", i(100)),
                    ("total_mah_screen_off", i(200)),
                ],
            ),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![
                    ("uid", i(10001)),
                    ("other", i(5)),
                    ("button", i(8)),
                    ("touch", i(0)),
                ],
            ),
        ];
        let earlier = vec![
            rec(
                "checkin.dc",
                "",
                vec![
                    ("lower_bound", i(30)),
                    ("upper_bound", i(50)),
                    ("screen_on", i(15)),
                    ("screen_off", i(35)),
                    ("total_mah", i(300)),
                    ("total_mah_screen_off", i(500)),
                ],
            ),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![
                    ("uid", i(10001)),
                    ("other", i(11)),
                    ("button", i(14)),
                    ("touch", i(0)),
                ],
            ),
        ];
        let out = delta_records(&later, &earlier, false, &sid());
        let dc = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        // 逐字段负值（PLAN 回退向量 dc=-20/-30/-10/-20/-200/-300）。
        for (k, want) in [
            ("lower_bound", -20),
            ("upper_bound", -30),
            ("screen_on", -10),
            ("screen_off", -20),
            ("total_mah", -200),
            ("total_mah_screen_off", -300),
        ] {
            assert_eq!(dc.values.get(k), Some(&i(want)), "{k}");
        }
        let ua = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ua")
            .unwrap();
        assert_eq!(ua.values.get("other"), Some(&i(-6)), "ua=-6");
        assert_eq!(ua.values.get("button"), Some(&i(-6)), "ua=-6");
        assert!(!ua.values.contains_key("touch"), "unchanged 条目不输出");
        // 警告：dc 6 项 + ua 2 项 = 8（touch 0==0 不算回退）。
        let regressions: Vec<_> = out
            .warnings
            .iter()
            .filter(|w| w.code() == "COUNTER_REGRESSION")
            .collect();
        assert_eq!(regressions.len(), 8);
    }

    /// 仅 earlier 存在的条目做零减出负值，但不得误报回退。
    #[test]
    fn only_earlier_entry_negates_without_regression_warning() {
        let later = vec![rec("checkin.ua", "uid|10001|0", vec![("uid", i(10001))])];
        let earlier = vec![rec(
            "checkin.ua",
            "uid|10001|0",
            vec![("uid", i(10001)), ("other", i(8))],
        )];
        let out = delta_records(&later, &earlier, false, &sid());
        let ua = &out.records[0];
        assert_eq!(ua.values.get("other"), Some(&i(-8)), "零减保留负值");
        assert!(
            out.warnings.is_empty(),
            "仅 earlier 条目不得误报回退: {:?}",
            out.warnings
        );
    }

    /// step 边界：wire 反转为 Go 序后取较长者 [较短长度:]；等长无输出；earlier
    /// 较长也不取负。
    #[test]
    fn step_suffix_longer_later_earlier_and_equal() {
        let step = |t: i64| {
            rec(
                "checkin.csd",
                "",
                vec![
                    ("time_msec", i(t)),
                    ("level", i(t)),
                    ("display_state", RecordValue::Str("sd".into())),
                ],
            )
        };
        // later 较长：wire 1000/2000/3000 vs 1000/2000 → 反转后 [3000,2000,1000][2:]=[1000]。
        let out = delta_records(
            &[step(1000), step(2000), step(3000)],
            &[step(1000), step(2000)],
            true,
            &sid(),
        );
        let steps: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.csd")
            .collect();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].values.get("time_msec"), Some(&i(1000)));

        // earlier 较长：同样取较长者后缀（元素原样，不做数值减）。
        let out = delta_records(
            &[step(1000), step(2000)],
            &[step(1000), step(2000), step(3000)],
            true,
            &sid(),
        );
        let steps: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.csd")
            .collect();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].values.get("time_msec"), Some(&i(1000)));

        // 等长：无输出。
        let out = delta_records(
            &[step(1000), step(2000)],
            &[step(1000), step(2000)],
            true,
            &sid(),
        );
        assert!(
            !out.records
                .iter()
                .any(|r| r.order_key.metric_name == "checkin.csd"),
            "等长 step 不输出"
        );
    }

    /// 同起点锚点四写与冻结一致（start=1411407763148 对照 golden time_us）。
    #[test]
    fn same_start_anchors_match_frozen() {
        let later = vec![rec("checkin.bt", "", bt_late())];
        let earlier = vec![rec("checkin.bt", "", bt_early())];
        let out = delta_records(&later, &earlier, true, &sid());
        // start_clock = earlier.start_clock + int64(earlier.total_realtime)。
        assert_eq!(out.anchors.start_clock_msec, 1411399763148 + 8000000);
        assert_eq!(
            out.anchors.start_time_usec,
            out.anchors.start_clock_msec * 1000
        );
        // end=later.end、battery capacity=later（本地 lane 零值透传）。
        assert_eq!(out.anchors.end_time_usec, 0);
        assert_eq!(out.anchors.battery_capacity_mah, 0.0);
        let bt = &out.records[0];
        assert_eq!(
            bt.values.get("start_clock_time_msec"),
            Some(&i(out.anchors.start_clock_msec)),
            "bt 记录覆写 start_clock"
        );
    }

    /// 同起点数值向量对照 Go 原文（ua=6/6，touch 0 不输出；dc 正差 6 项）。
    #[test]
    fn delta_fixture_vectors_match_go() {
        let later = vec![
            rec(
                "checkin.dc",
                "",
                vec![
                    ("lower_bound", i(30)),
                    ("upper_bound", i(50)),
                    ("screen_on", i(15)),
                    ("screen_off", i(35)),
                    ("total_mah", i(300)),
                    ("total_mah_screen_off", i(500)),
                ],
            ),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![
                    ("uid", i(10001)),
                    ("other", i(11)),
                    ("button", i(14)),
                    ("touch", i(0)),
                ],
            ),
        ];
        let earlier = vec![
            rec(
                "checkin.dc",
                "",
                vec![
                    ("lower_bound", i(10)),
                    ("upper_bound", i(20)),
                    ("screen_on", i(5)),
                    ("screen_off", i(15)),
                    ("total_mah", i(100)),
                    ("total_mah_screen_off", i(200)),
                ],
            ),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![
                    ("uid", i(10001)),
                    ("other", i(5)),
                    ("button", i(8)),
                    ("touch", i(0)),
                ],
            ),
        ];
        let out = delta_records(&later, &earlier, true, &sid());
        let dc = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        for (k, want) in [
            ("lower_bound", 20),
            ("upper_bound", 30),
            ("screen_on", 10),
            ("screen_off", 20),
            ("total_mah", 200),
            ("total_mah_screen_off", 300),
        ] {
            assert_eq!(dc.values.get(k), Some(&i(want)), "{k}");
        }
        let ua = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ua")
            .unwrap();
        assert_eq!(ua.values.get("other"), Some(&i(6)));
        assert_eq!(ua.values.get("button"), Some(&i(6)));
        assert!(!ua.values.contains_key("touch"));
    }

    /// 归一化 fixture 向量对照 Go 原文（hours=2/3；ua=2.5/4 与 3.67/4.67）。
    #[test]
    fn normalize_fixture_vectors_match_go() {
        let earlier = vec![
            rec("checkin.bt", "", bt_early()),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![
                    ("uid", i(10001)),
                    ("other", i(5)),
                    ("button", i(8)),
                    ("touch", i(0)),
                ],
            ),
        ];
        let later = vec![
            rec("checkin.bt", "", bt_late()),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![
                    ("uid", i(10001)),
                    ("other", i(11)),
                    ("button", i(14)),
                    ("touch", i(0)),
                ],
            ),
        ];
        let mut warnings = Vec::new();
        let hours_e = battery_hours(7200000.0).unwrap();
        let hours_l = battery_hours(10800000.0).unwrap();
        assert_eq!(hours_e, 2.0);
        assert_eq!(hours_l, 3.0);
        let norm_e = normalize_records(&earlier, hours_e, &mut warnings);
        let norm_l = normalize_records(&later, hours_l, &mut warnings);
        fn values_of<'a>(
            recs: &'a [bh_record::StandardRecord],
            metric: &str,
        ) -> &'a std::collections::BTreeMap<String, RecordValue> {
            &recs
                .iter()
                .find(|r| r.order_key.metric_name == metric)
                .unwrap()
                .values
        }
        // early hours=2：ua=2.5/4（对照 Go 归一化原值）。
        assert_eq!(values_of(&norm_e, "checkin.ua").get("other"), Some(&f(2.5)));
        assert_eq!(
            values_of(&norm_e, "checkin.ua").get("button"),
            Some(&f(4.0))
        );
        // later hours=3：ua=3.67/4.67。
        assert_eq!(
            values_of(&norm_l, "checkin.ua").get("other"),
            Some(&f(3.67))
        );
        assert_eq!(
            values_of(&norm_l, "checkin.ua").get("button"),
            Some(&f(4.67))
        );
        // bt 为 int 系投影口径：battery_realtime 3600000（Int 编码）。
        assert_eq!(
            values_of(&norm_e, "checkin.bt").get("battery_realtime_msec"),
            Some(&i(3600000))
        );
        // ID 原样保留。
        assert_eq!(
            values_of(&norm_e, "checkin.bt").get("start_clock_time_msec"),
            Some(&i(1411399763148))
        );
    }

    // ── 返修第 1 轮：5 项缺口向量 ──

    /// 整数差精度：>2^53 的 Int 值直接 i64 差（不经 f64 中转），差为 1 且不被抑制
    /// （checkin_delta.go:677-691 `in1.Int()-in2.Int()`；f64 中转会把
    /// 9007199254740993 舍成 9007199254740992 → 差 0 误判无变化）。
    #[test]
    fn int_diff_beyond_two_pow53_not_suppressed() {
        let later = vec![rec(
            "checkin.bt",
            "",
            vec![("total_realtime_msec", i(9007199254740993))],
        )];
        let earlier = vec![rec(
            "checkin.bt",
            "",
            vec![("total_realtime_msec", i(9007199254740992))],
        )];
        let out = delta_records(&later, &earlier, false, &sid());
        assert_eq!(out.records.len(), 1);
        assert_eq!(
            out.records[0].values.get("total_realtime_msec"),
            Some(&i(1)),
            "差为 1 且不被抑制"
        );
    }

    /// 冻结 app 匹配键（checkin_delta.go:50-64,112-139）：uid<10000 十进制 uid、
    /// 否则优先非空 name、再 UNKNOWN_<uid>；同 UID 不同 name 不匹配，异 UID 同名
    /// 匹配；多包 name 升序拼接不择一（M1-3 投影冲突不择一口径一致）。
    #[test]
    fn app_match_key_follows_frozen_app_id() {
        assert_eq!(crate::delta::app_match_key(1000, "ANDROID_SYSTEM"), "1000");
        assert_eq!(crate::delta::app_match_key(10001, "com.a"), "com.a");
        assert_eq!(crate::delta::app_match_key(10001, ""), "UNKNOWN_10001");

        let carrier = |uid: i64, pkg: &str| {
            rec(
                "checkin.uid",
                &format!("package|{pkg}|0"),
                vec![
                    ("uid", i(uid)),
                    ("app_id", i(uid)),
                    ("user_id", i(0)),
                    ("package", RecordValue::Str(pkg.into())),
                ],
            )
        };
        // 同 UID 不同 name：匹配键不同 → 不配对（later 保留、earlier 零减）。
        let later = vec![
            carrier(10001, "com.a"),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![("uid", i(10001)), ("other", i(5))],
            ),
        ];
        let earlier = vec![
            carrier(10001, "com.b"),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![("uid", i(10001)), ("other", i(8))],
            ),
        ];
        let out = delta_records(&later, &earlier, false, &sid());
        let uas: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.ua")
            .collect();
        assert_eq!(uas.len(), 2, "同 UID 不同 name 不匹配: {uas:?}");
        assert_eq!(uas[0].values.get("other"), Some(&i(5)), "later 原样保留");
        assert_eq!(uas[1].values.get("other"), Some(&i(-8)), "earlier 零减");

        // 异 UID 同名：匹配键同为 name → 配对相减。
        let later = vec![
            carrier(10001, "com.a"),
            rec(
                "checkin.ua",
                "uid|10001|0",
                vec![("uid", i(10001)), ("other", i(11))],
            ),
        ];
        let earlier = vec![
            carrier(10002, "com.a"),
            rec(
                "checkin.ua",
                "uid|10002|0",
                vec![("uid", i(10002)), ("other", i(5))],
            ),
        ];
        let out = delta_records(&later, &earlier, false, &sid());
        let uas: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.ua")
            .collect();
        assert_eq!(uas.len(), 1, "异 UID 同名必须匹配: {uas:?}");
        assert_eq!(uas[0].values.get("other"), Some(&i(6)));

        // uid<10000：十进制 uid 为键（name 不同仍匹配）；无 name 落 UNKNOWN_<uid>。
        let later = vec![
            carrier(1000, "pkg.one"),
            rec(
                "checkin.ua",
                "uid|1000|0",
                vec![("uid", i(1000)), ("other", i(9))],
            ),
        ];
        let earlier = vec![
            carrier(1000, "pkg.two"),
            rec(
                "checkin.ua",
                "uid|1000|0",
                vec![("uid", i(1000)), ("other", i(4))],
            ),
        ];
        let out = delta_records(&later, &earlier, false, &sid());
        let uas: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.ua")
            .collect();
        assert_eq!(uas.len(), 1, "uid<10000 按十进制 uid 匹配");
        assert_eq!(uas[0].values.get("other"), Some(&i(5)));

        // 多包 name 升序拼接（不择一）：两侧同一包集合 → 同键匹配。
        let mut names =
            crate::delta::side_app_names(&[carrier(10025, "com.b"), carrier(10025, "com.a")]);
        assert_eq!(names.remove(&10025).as_deref(), Some("com.a|com.b"));
    }

    /// 同起点四写（checkin_delta.go:87-95）从 later/earlier 原始数据计算并应用：
    /// 非零 end/capacity 全链路（raw 载体 → anchors → 输出记录）。
    #[test]
    fn same_start_anchors_nonzero_end_capacity_applied_from_raw() {
        let later = vec![
            rec(
                "checkin.vers",
                "",
                vec![
                    ("report_version", i(21)),
                    ("end_time_usec", i(1411405000000000)),
                ],
            ),
            rec("checkin.bt", "", bt_late()),
            rec("checkin.pws", "", vec![("battery_capacity_mah", f(2900.5))]),
        ];
        let earlier = vec![rec("checkin.bt", "", bt_early())];
        let out = delta_records(&later, &earlier, true, &sid());
        // 计算：start_clock/start_time ← earlier bt；end/capacity ← later 原始数据。
        assert_eq!(out.anchors.start_clock_msec, 1411399763148 + 8000000);
        assert_eq!(
            out.anchors.start_time_usec,
            out.anchors.start_clock_msec * 1000
        );
        assert_eq!(out.anchors.end_time_usec, 1411405000000000);
        assert_eq!(out.anchors.battery_capacity_mah, 2900.5);
        // 应用：bt 覆写 start_clock；meta 载体写 start/end；pws 写 capacity。
        let bt = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .unwrap();
        assert_eq!(
            bt.values.get("start_clock_time_msec"),
            Some(&i(out.anchors.start_clock_msec))
        );
        let vers = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.vers")
            .unwrap();
        assert_eq!(
            vers.values.get("start_time_usec"),
            Some(&i(out.anchors.start_time_usec))
        );
        assert_eq!(
            vers.values.get("end_time_usec"),
            Some(&i(1411405000000000)),
            "end=later.end 不得固定为 0"
        );
        let pws = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.pws")
            .unwrap();
        assert_eq!(
            pws.values.get("battery_capacity_mah"),
            Some(&f(2900.5)),
            "capacity=later 不得固定为 0"
        );
    }

    /// child/head 双侧 changed 门（subtractApp :407-441、subtractAppChild
    /// :469-488、subtractAppApk :449-465）：双侧 version_code/version_name/Apk
    /// 均无变化 → Go 返回 nil **不输出**、不置 changed；有变化输出合并值
    /// （version_name combineProtoStrings、version_code 保留 first 原值）；仅
    /// 单侧原样保留（:414-423 child、:429-434 head；earlier-only 不取负）。
    /// Apk 差含 earlier-only Service 浮点零减的 roundToTwoDecimal changed 门
    /// （:617-621 → :719-724/:652-655：0.001 抑制、0.01 产生差）与 paired
    /// Service 两位小数差规则。
    #[test]
    fn child_head_delta_matches_frozen_rules() {
        let carrier = |pkg: &str, vn: Option<&str>, vc: Option<i64>, head: bool| {
            let mut values: Vec<(&str, RecordValue)> = vec![
                ("uid", i(10001)),
                ("app_id", i(10001)),
                ("user_id", i(0)),
                ("package", RecordValue::Str(pkg.into())),
            ];
            if let Some(v) = vn {
                values.push(("version_name", RecordValue::Str(v.into())));
            }
            if let Some(v) = vc {
                values.push(("version_code", i(v)));
            }
            if head {
                values.push(("head", i(1)));
            }
            rec("checkin.uid", &format!("package|{pkg}|0"), values)
        };
        let apk = |pkg: &str, wake: f64| {
            rec(
                "checkin.apk",
                "uid|10001|0",
                vec![
                    ("name", RecordValue::Str(pkg.into())),
                    ("service_name", RecordValue::Str("svc".into())),
                    ("wakeups", f(wake)),
                ],
            )
        };
        let find =
            |out: &DeltaOutput, head: bool| -> std::collections::BTreeMap<String, RecordValue> {
                out.records
                    .iter()
                    .find(|r| {
                        r.order_key.metric_name == "checkin.uid"
                            && (r.values.get("head") == Some(&i(1))) == head
                    })
                    .unwrap_or_else(|| panic!("carrier not found (head={head})"))
                    .values
                    .clone()
            };
        let no_child = |out: &DeltaOutput, head: bool| {
            assert!(
                !out.records.iter().any(|r| {
                    r.order_key.metric_name == "checkin.uid"
                        && (r.values.get("head") == Some(&i(1))) == head
                }),
                "双侧无变化不得输出 child/head 载体（subtractAppChild 返回 nil）: {:?}",
                out.records
            );
        };

        // child 双侧无变化（version_code/version_name 同、无 Apk）：Go
        // subtractAppChild :469-487 返回 nil → :407-412 不 append → 不输出。
        let out = delta_records(
            &[carrier("com.a", Some("1.0"), Some(1), false)],
            &[carrier("com.a", Some("1.0"), Some(1), false)],
            false,
            &sid(),
        );
        no_child(&out, false);

        // child 双侧有变化：version_name combineProtoStrings、version_code 保留
        // first 原值（d.VersionCode = p1.VersionCode）。
        let out = delta_records(
            &[carrier("com.a", Some("2.0"), Some(2), false)],
            &[carrier("com.a", Some("1.0"), Some(1), false)],
            false,
            &sid(),
        );
        let v = find(&out, false);
        assert_eq!(
            v.get("version_name"),
            Some(&RecordValue::Str("2.0 - 1.0".into()))
        );
        assert_eq!(v.get("version_code"), Some(&i(2)));

        // child 仅单侧：later/earlier 均原样保留（earlier-only 不零减、不取负）。
        let out = delta_records(
            &[carrier("com.b", Some("2.0"), Some(2), false)],
            &[carrier("com.c", Some("1.0"), Some(1), false)],
            false,
            &sid(),
        );
        let pkgs: Vec<_> = out
            .records
            .iter()
            .filter_map(|r| r.values.get("package"))
            .collect();
        assert_eq!(
            pkgs,
            vec![
                &RecordValue::Str("com.b".into()),
                &RecordValue::Str("com.c".into())
            ],
            "单侧 child 双向原样保留"
        );

        // head 双侧有变化（subtractApp :436-439）。
        let out = delta_records(
            &[carrier("com.a", Some("2.0"), Some(2), true)],
            &[carrier("com.a", Some("1.0"), Some(1), true)],
            false,
            &sid(),
        );
        let v = find(&out, true);
        assert_eq!(
            v.get("version_name"),
            Some(&RecordValue::Str("2.0 - 1.0".into()))
        );

        // head 双侧无变化：返回 nil → 不输出（旧断言“仍保留”与 Go 相反，已修正）。
        let out = delta_records(
            &[carrier("com.a", None, None, true)],
            &[carrier("com.a", None, None, true)],
            false,
            &sid(),
        );
        no_child(&out, true);

        // head 仅单侧（subtractApp :429-434 原样保留）。
        let out = delta_records(
            &[carrier("com.a", Some("2.0"), Some(2), true)],
            &[],
            false,
            &sid(),
        );
        let v = find(&out, true);
        assert_eq!(v.get("version_name"), Some(&RecordValue::Str("2.0".into())));

        // Apk 差计入 changed 门（subtractAppApk :449-465）：version 无变化但
        // Apk wakeups 差非零 → diff 非 nil → 输出；Apk 亦无变化 → 不输出。
        let out = delta_records(
            &[
                carrier("com.a", Some("1.0"), Some(1), false),
                apk("com.a", 5.0),
            ],
            &[
                carrier("com.a", Some("1.0"), Some(1), false),
                apk("com.a", 3.0),
            ],
            false,
            &sid(),
        );
        assert_eq!(
            out.records
                .iter()
                .filter(|r| r.order_key.metric_name == "checkin.uid")
                .count(),
            1,
            "Apk 差非 nil 时 child 输出: {:?}",
            out.records
        );
        let out = delta_records(
            &[
                carrier("com.a", Some("1.0"), Some(1), false),
                apk("com.a", 5.0),
            ],
            &[
                carrier("com.a", Some("1.0"), Some(1), false),
                apk("com.a", 5.0),
            ],
            false,
            &sid(),
        );
        no_child(&out, false);

        // earlier-only Service 浮点零减的 roundToTwoDecimal changed 门
        // （subtractRepeatedMessage :617-621 → subtractMessage(nil, p2) →
        // :719-724 零减＋:652-655 抑制）：双侧 version/wakeups 同、later 无
        // 对应 Service 时，earlier-only 仅 starts=0.001（roundToTwoDecimal
        // (0-0.001)==0）→ Go Apk diff 为 nil、child/head 不输出；
        // starts=0.01（零减 -0.01 非零）→ 产生差、child 输出。
        let svc = |pkg: &str, name: &str, starts: f64| {
            rec(
                "checkin.apk",
                "uid|10001|0",
                vec![
                    ("name", RecordValue::Str(pkg.into())),
                    ("service_name", RecordValue::Str(name.into())),
                    ("starts", f(starts)),
                ],
            )
        };
        let later = vec![
            carrier("com.a", Some("1.0"), Some(1), false),
            apk("com.a", 2.0),
        ];
        let mut earlier = later.clone();
        earlier.push(svc("com.a", "svc1", 0.001));
        let out = delta_records(&later, &earlier, false, &sid());
        no_child(&out, false);
        assert!(
            !out.records
                .iter()
                .any(|r| r.order_key.metric_name == "checkin.apk"),
            "earlier-only starts=0.001 零减 roundToTwoDecimal==0 必须抑制: {:?}",
            out.records
        );
        let mut earlier = later.clone();
        earlier.push(svc("com.a", "svc1", 0.01));
        let out = delta_records(&later, &earlier, false, &sid());
        assert_eq!(
            out.records
                .iter()
                .filter(|r| r.order_key.metric_name == "checkin.uid")
                .count(),
            1,
            "earlier-only starts=0.01 零减非零 → Apk diff 非 nil → child 输出: {:?}",
            out.records
        );
        let row = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.apk")
            .unwrap();
        assert_eq!(row.values.get("starts"), Some(&f(0.0 - 0.01)));

        // paired Service 两位小数差规则（subtractValue :652-655）：
        // roundToTwoDecimal(0.004-0)==0 抑制不输出；0.02-0.01→0.01 产生差。
        let out = delta_records(
            &[
                carrier("com.a", Some("1.0"), Some(1), false),
                svc("com.a", "svc", 0.004),
            ],
            &[
                carrier("com.a", Some("1.0"), Some(1), false),
                svc("com.a", "svc", 0.0),
            ],
            false,
            &sid(),
        );
        assert!(
            out.records.is_empty(),
            "配对 roundToTwoDecimal 差==0 不得输出: {:?}",
            out.records
        );
        let out = delta_records(
            &[
                carrier("com.a", Some("1.0"), Some(1), false),
                svc("com.a", "svc", 0.02),
            ],
            &[
                carrier("com.a", Some("1.0"), Some(1), false),
                svc("com.a", "svc", 0.01),
            ],
            false,
            &sid(),
        );
        assert_eq!(
            out.records
                .iter()
                .filter(|r| r.order_key.metric_name == "checkin.uid")
                .count(),
            1,
            "配对两位小数非零差 → child 输出: {:?}",
            out.records
        );
        let row = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.apk")
            .unwrap();
        assert_eq!(row.values.get("starts"), Some(&f(0.02 - 0.01)));
    }

    /// controller 特判（subtractController :511-533）：Idle/Rx/Power/rail
    /// （monitored_rail_charge_consumed_mah 扩展键）int64 直接差、Tx repeated
    /// changed 规则、无变化 nil、仅 later 整体保留/仅 earlier 零减。
    #[test]
    fn controller_delta_matches_frozen_rules() {
        let ctl = |vals: Vec<(&str, i64)>| {
            rec(
                "checkin.gmcd",
                "",
                vals.into_iter().map(|(k, v)| (k, i(v))).collect(),
            )
        };
        let full = |idle: i64, rx: i64, pwr: i64, tx: &[i64]| {
            let mut vals = vec![
                ("idle_time_msec", idle),
                ("rx_time_msec", rx),
                ("power_mah", pwr),
            ];
            for (n, t) in tx.iter().enumerate() {
                vals.push((Box::leak(format!("tx_{n}_time_msec").into_boxed_str()), *t));
            }
            ctl(vals)
        };

        // 无变化 → nil（消息不输出）。
        let out = delta_records(
            &[full(100, 200, 30, &[10, 20])],
            &[full(100, 200, 30, &[10, 20])],
            false,
            &sid(),
        );
        assert!(out.records.is_empty(), "无变化 controller 不输出");

        // 有变化：idle/power/tx 差；零差字段不输出（changed 门）。
        let out = delta_records(
            &[full(100, 200, 30, &[10, 25])],
            &[full(60, 200, 30, &[10, 5])],
            false,
            &sid(),
        );
        let c = &out.records[0];
        assert_eq!(c.values.get("idle_time_msec"), Some(&i(40)));
        assert_eq!(c.values.get("power_mah"), None);
        assert_eq!(c.values.get("tx_0_time_msec"), None);
        assert_eq!(c.values.get("tx_1_time_msec"), Some(&i(20)));

        // Tx 条目仅 later 存在：原样保留（含零值条目，list 非 nil → changed）；
        // 仅 earlier 存在：零减取负。
        let out = delta_records(
            &[full(100, 200, 30, &[10, 20, 0])],
            &[full(100, 200, 30, &[10, 20])],
            false,
            &sid(),
        );
        let c = &out.records[0];
        assert_eq!(
            c.values.get("tx_2_time_msec"),
            Some(&i(0)),
            "list1-only 原样"
        );
        let out = delta_records(
            &[full(100, 200, 30, &[10, 20])],
            &[full(100, 200, 30, &[10, 20, 7])],
            false,
            &sid(),
        );
        assert_eq!(out.records[0].values.get("tx_2_time_msec"), Some(&i(-7)));

        // 仅单侧记录：later 整体保留、earlier 零减取负。
        let out = delta_records(&[full(100, 200, 30, &[10, 20])], &[], false, &sid());
        assert_eq!(out.records[0].values.get("idle_time_msec"), Some(&i(100)));
        let out = delta_records(&[], &[full(100, 200, 30, &[10, 20])], false, &sid());
        assert_eq!(out.records[0].values.get("idle_time_msec"), Some(&i(-100)));
        assert_eq!(out.records[0].values.get("tx_1_time_msec"), Some(&i(-20)));

        // rail（monitored_rail_charge_consumed_mah，C1 扩展键）同普通 int64
        // 标量差：有符号差、零差不输出、rail 不累进 tx。
        let with_rail = |rail: i64, tx: &[i64]| {
            let mut vals = vec![
                ("idle_time_msec", 100),
                ("rx_time_msec", 200),
                ("power_mah", 30),
                ("monitored_rail_charge_consumed_mah", rail),
            ];
            for (n, t) in tx.iter().enumerate() {
                vals.push((Box::leak(format!("tx_{n}_time_msec").into_boxed_str()), *t));
            }
            ctl(vals)
        };
        let out = delta_records(
            &[with_rail(50, &[10])],
            &[with_rail(20, &[12])],
            false,
            &sid(),
        );
        let c = &out.records[0];
        assert_eq!(
            c.values.get("monitored_rail_charge_consumed_mah"),
            Some(&i(30)),
            "rail 标量差"
        );
        assert_eq!(c.values.get("tx_0_time_msec"), Some(&i(-2)));
        assert!(!c.values.contains_key("idle_time_msec"), "零差不输出");
    }

    /// NormalizeStats 全枚举（checkin_normalize.go:58-108,114-160）：System
    /// Misc/PowerUseSummary/ScreenBrightness/SignalScanningTime、App Apk/
    /// Process/Sensor/Wifi 等逐族归一化向量；BatteryLevel 原样、App clone/
    /// children 语义、step 不进入 normalized 输出。
    #[test]
    fn normalize_stats_enumeration_matches_frozen() {
        let mut warnings = Vec::new();
        let hours = 2.0;
        let vecs: Vec<(&str, &str, RecordValue, RecordValue)> = vec![
            // System 枚举（每族至少一向量；bt/dc 为 int 系投影口径）。
            ("bt", "battery_realtime_msec", i(60), i(30)),
            ("dc", "total_mah", i(5), i(2)),
            ("bst", "screen_on", i(60), f(30.0)),
            ("bsc", "screen_on", i(60), f(30.0)),
            ("dct", "lte", i(60), f(30.0)),
            ("dcc", "lte", i(60), f(30.0)),
            ("gn", "mobile_bytes_rx", i(60), f(30.0)),
            ("gn", "bt_bytes_rx", i(61), i(30)),
            ("kwl", "time_msec", i(60), f(30.0)),
            ("kwl", "max_duration_msec", i(61), i(30)),
            ("m", "screen_on_time_msec", i(60), f(30.0)),
            ("m", "device_light_idling_count", i(61), i(30)),
            ("pwi", "computed_power_mah", i(60), f(30.0)),
            ("pws", "computed_power_mah", i(60), f(30.0)),
            ("br", "time_msec", i(60), f(30.0)),
            ("sst", "time_msec", i(60), f(30.0)),
            ("sgt", "poor", i(60), f(30.0)),
            ("sgc", "poor", i(60), f(30.0)),
            ("wr", "time_msec", i(60), f(30.0)),
            ("wst", "wifi_on", i(60), f(30.0)),
            ("wsc", "wifi_on", i(60), f(30.0)),
            ("wsst", "completed", i(60), f(30.0)),
            ("wssc", "completed", i(60), f(30.0)),
            // App 枚举（每族至少一向量）。
            ("fg", "total_time_msec", i(60), f(30.0)),
            ("apk", "wakeups", i(60), f(30.0)),
            ("nt", "mobile_bytes_rx", i(60), f(30.0)),
            ("nt", "bt_bytes_rx", i(61), i(30)),
            ("pr", "user_time_msec", i(60), f(30.0)),
            ("sr", "total_time_msec", i(60), f(30.0)),
            ("sr", "background_count", i(61), i(30)),
            ("st", "foreground_time_msec", i(60), f(30.0)),
            ("st", "top_time_msec", i(61), i(30)),
            ("vib", "total_time_msec", i(60), f(30.0)),
            ("wl", "full_time_msec", i(60), f(30.0)),
            ("wl", "full_max_duration_msec", i(61), i(30)),
            ("wua", "count", i(61), i(30)),
            ("wfl", "running_time_msec", i(60), f(30.0)),
            ("wfl", "scan_count_bg", i(61), i(30)),
            ("ua", "other", i(60), f(30.0)),
            ("jb", "total_time_msec", i(60), f(30.0)),
            ("jb", "background_count", i(61), i(30)),
        ];
        for (family, field, input, want) in vecs {
            let (got, _) = normalize_value(family, field, &input, hours);
            assert_eq!(got, want, "{family}.{field}");
        }
        // BatteryLevel 原样（不换算）；ID 原样；非 ID string 只警告。
        assert_eq!(
            normalize_records(
                &[rec("checkin.lv", "", vec![("start_level", f(0.8))])],
                hours,
                &mut warnings
            ),
            vec![rec("checkin.lv", "", vec![("start_level", f(0.8))])],
            "BatteryLevel 原样"
        );
        assert_eq!(
            normalize_value("pws", "battery_capacity_mah", &i(2900), hours).0,
            i(2900),
            "ID 原样"
        );
        assert_eq!(
            normalize_value("apk", "name", &RecordValue::Str("com.a".into()), hours).0,
            RecordValue::Str("com.a".into())
        );
        // App clone/children 语义：未枚举字段 clone 保持；children 载体保留、
        // child Apk（checkin.apk）归一化。
        let kept = rec(
            "checkin.cpu",
            "uid|10001|0",
            vec![("user_time_msec", i(60))],
        );
        let carrier = rec(
            "checkin.uid",
            "package|com.a|0",
            vec![
                ("app_id", i(10001)),
                ("package", RecordValue::Str("com.a".into())),
            ],
        );
        let apk = rec(
            "checkin.apk",
            "uid|10001|0",
            vec![
                ("name", RecordValue::Str("com.a".into())),
                ("wakeups", i(60)),
            ],
        );
        let norm = normalize_records(&[kept.clone(), carrier.clone(), apk], hours, &mut warnings);
        assert!(norm.contains(&kept), "App 未枚举 clone 保持");
        assert!(norm.contains(&carrier), "children 身份载体保留");
        let got_apk = norm
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.apk")
            .unwrap();
        assert_eq!(
            got_apk.values.get("wakeups"),
            Some(&f(30.0)),
            "child Apk 归一化"
        );
        // step 不进入 normalized 输出（csd/dsd 及 System 未枚举同口径）。
        let norm = normalize_records(
            &[
                rec("checkin.csd", "", vec![("time_msec", i(1000))]),
                rec("checkin.dsd", "", vec![("time_msec", i(1000))]),
                rec("checkin.gwfl", "", vec![("wifi_on_time_msec", i(60))]),
            ],
            hours,
            &mut warnings,
        );
        assert!(
            norm.is_empty(),
            "step/System 未枚举不得进入 normalized 输出"
        );
    }
}
