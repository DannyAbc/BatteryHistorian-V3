//! records/v1 投影（C2 语义对齐）：checkin 解析产物 → `StandardRecord`。
//!
//! 与 `tools/oracle/project_records.py` 的 pb→records/v1 映射**同一投影口径**，
//! 每条规则的证据来源（frozen pb/json、frozen Go 源码、签入 golden）见各构造点注释。
//! 口径要点（frozen CLI 链）：
//! - `extractCSV`（checkin_parse.go）只保留 type∈{i,l} 的行（"we only use since
//!   charged data"），聚合类型恒为 SINCE_CHARGED（Go 零值枚举）→ scope=since_charged；
//! - `local_checkin_parse.go:78-81` 只把 BuildFingerprint 放入 sessionpb.Checkin，
//!   SystemInfo 从不赋值 → `CreateBatteryReport` 的 SDKVersion 恒 0
//!   （pb 证据 sdk_version=0）→ 投影 `sdk_version=0` + `SDK_VERSION_UNKNOWN` 警告；
//! - `start_time_usec = bt.start_clock_time_msec * 1000`（checkin_parse.go:638）；
//! - `power.use.app` 为**恒定**系统项（checkin_parse.go:624-629：APP 汇总
//!   `allAppComputedPowerMah`=Σ pwi "uid" 行功耗，append 于所有具名 pwi 项之后）；
//! - `checkin.pws`（System.PowerUseSummary 单例，raw 首个成功行保留）→
//!   `power.summary`（无版本门）：entity 空串、kind=Aggregate、semantic 仅
//!   path=system.power_use_summary；四字段（proto 序）battery_capacity_mah/
//!   computed_power_mah/min_drained_power_mah/max_drained_power_mah 统一 Float
//!   （整数词素与 0 同样保留），Missing/非数值/非有限跳过不补 0，无有效值
//!   不输出、不累加不覆盖；
//! - ua 计数按位映射枚举 OTHER/BUTTON/TOUCH/ACCESSIBILITY（parseAppUserActivity），
//!   count 经 projector `_as_int`（int() 截断）输出 int；
//! - st/wl/pr → records/v1 新投影（app.state_time / app.wakelock / app.process_cpu）在已登记
//!   report_version 11..36 输出：st 同 uid 多行累加，float 字段
//!   （foreground/active/cached）输出 Float，int 字段含 heavy_weight；wl 聚合键
//!   uid+name，v23+ 包含 background_partial 字段，time/count 累加
//!   输出 Float、current/max 取最大输出 Int、total 首行初值（含 -1）后仅非 -1
//!   新值累加输出 Int，wl 版本未登记字段显式 Int(0)（proto 指针兼容默认，
//!   checkin_parse.go:1869-1881），已登记但 Missing/非数值跳过不补 0；
//! - gble → records/v1 新投影（system.bluetooth_controller）仅 report_version
//!   11..21 输出（v22+ 含 v36 不输出）：取最后一条完整有效 checkin.gble raw
//!   记录（旧 BH >=17 为替换 system controller 语义），不跨行累加；values =
//!   idle_time_msec/rx_time_msec/power_mah/tx_0_time_msec…tx_N_time_msec 全部
//!   Int（val_int 向零截断，proto ControllerActivity int64 兼容边界），tx 按
//!   编号顺序展开不带 level、不重排；字段缺失/非数值跳过不补 0，没有有效
//!   values 不输出；entity 空串、semantic 只放
//!   path=system.global_bluetooth_controller，time/scope/warnings 与
//!   system.battery 一致。
//! - gmcd → records/v1 新投影（system.modem_controller）report_version
//!   11..36 输出（v37+ 不输出）：raw 现状无版本门（C0/C1 布局由整文件
//!   预扫描 vers 选择，见 parse.rs），投影在此 gate；取最后一条完整有效
//!   checkin.gmcd raw 记录（旧 BH 对重复 gmcd 行整行替换、不累加），忽略行
//!   uid 对实体归属的影响（BH 对 gmcd 一律写 system 级，entity 恒空串）；
//!   values 口径与 gble 完全一致（idle/rx/power/monitored_rail_charge_
//!   consumed_mah/tx_<i> 全 Int 向零截断、tx 按编号顺序、缺失/非数值跳过
//!   不补 0、无有效 values 不输出；rail 仅 raw 存在且数值可转时输出）；
//!   semantic 只放 path=system.global_modem_controller，time/scope/warnings
//!   与 system.battery 一致。gwfcd/gwfl 不因 gmcd 进入投影（ble/mcd/wfcd 走
//!   app.*_controller 投影，见下）。
//! - ble/mcd/wfcd → records/v1 新投影（app.bluetooth_controller/
//!   app.modem_controller/app.wifi_controller）report_version 11..36 输出：
//!   按 (uid,类别) 分组跨行累加，每行 idle/rx/power/monitored_rail_charge_
//!   consumed_mah 与各 tx_<level> 先 val_int（向零截断）再累加（1.9+2.5→3
//!   非 4），全值 Int；rail 与普通标量一样求和、不累进 tx；缺失/非数值
//!   跳过不补 0，无有效值不输出；每行 tx level 集合（tx_<i>_time_msec 键
//!   存在性）必须逐行一致，否则该 (uid,类别) 整组不输出——保守无输出边界，
//!   不宣称复刻 Go 整链报错，不做部分合并。entity=package|<name>|<uid>、
//!   semantic 只放 path=app[<name>].<bluetooth_controller|modem_controller|
//!   wifi_controller>，time/scope/warnings 与 app.state_time 一致；
//!   wfcd 不额外生成 app.wifi；gmcd/gwfcd 等其余 controller 不进本投影。
//! - sgt/sgc/wsgt/wsgc/bst/bsc/dct/dcc/wst/wsc/wsst/wssc（system time/count
//!   六对 12 标签，旧 BH parseSystemTimeCountPair 同一分支）→ records/v1 新
//!   投影（system.signal_strength/system.wifi_signal_strength/
//!   system.bluetooth_state/system.data_connection/system.wifi_state/
//!   system.wifi_supplicant_state）在已登记 report_version 11..36 输出：每族取首条
//!   time 侧 raw 与首条 count 侧 raw 按等级名配对（不累加；BH 对同侧重复行
//!   整链报错，Rust 保守取首条），values=<等级名>_time_msec/<等级名>_count 均
//!   Float，单侧缺失只出另一侧键、缺失/非数值跳过不补 0、无有效值不输出；
//!   entity 恒空串（system 级，行 uid 不参与实体归属）、semantic 只放
//!   path=system.<族名>；raw 层无版本门，本 gate 是唯一版本边界。
//! - csd/dsd（充放电步，旧 BH parseStepData 同一分支）→ records/v1 新投影
//!   （system.charge_step/system.discharge_step）在已登记 report_version 11..36
//!   输出：各自 tag raw 按 wire 序收集后**整体反序**（对齐 postProcessSystem
//!   整表反转 checkin_parse.go:1019-1030），每条 step 一条 record，反序后
//!   位置 i 进 semantic path（system.charge_step[i]，与 power_use_item[i]
//!   同先例——compare 重复键硬约束）；values：time_msec/level 恒 Float
//!   （proto 槽位恒置语义，raw 无该键按 0.0——本批明确的补 0 例外，与
//!   P5/P6 缺失不补 0 不冲突：彼处 proto 槽位 optional 未置）、time/level
//!   为非数值 Str 的 step 跳过（对齐 BH 整行 error 不入 pb，反序索引位置
//!   保持不重排）、三枚举恒 Str（wire 已知 token 映射枚举名，未知/缺失 →
//!   默认名 display_state=MIXED、power_save_mode=MIXED、idle_mode=NO_DATA）；
//!   entity 恒空串、kind=Aggregate、semantic 仅 path；raw 层无版本门。
//! - kwl/wr/wua/sy/jb（name 键控五类，旧 BH parseSystemKernelWakelock/
//!   parseSystemWakeupReason/parseAppWakeupAlarm/parseAppSync/
//!   parseAppScheduledJob）→ records/v1 新投影（system.kernel_wakelock/
//!   system.wakeup_reason/app.sync/app.scheduled_job/app.wakeup_alarm）在已登记
//!   report_version 11..36 输出：kwl 同名合并（time/count Float 累加、
//!   current/max Int 取最大，-1 哨兵原样），每 name 一条、//!   entity=kernel_wakelock|<name>、path=system.kernel_wakelock[<name>]；wr **不合并**，每行一条、按 wire
//!   append 序下标进 path（system.wakeup_reason[i]），values=name Str +
//!   time/count Float；wua/sy/jb 同 uid 同名合并（sy/jb total_time_msec/
//!   count Float 累加、background_time_msec/background_count Int 累加；
//!   wua count Int 累加），entity=package|<display_name>|<uid>、
//!   path=app.<家族>[<scrub 后 name>]，每 (uid,name) 一条；名称写入 values.name，
//!   数值字段缺失/非数值跳过不补 0、无有效数值不输出（wr 例外：每行
//!   恒出 name）；raw 层无版本门，本 gate 是唯一版本边界。jb 另有加性现代
//!   窗 35..=36（P70，独立块；同一累加口径，仅版本门不同）。
//! - nt/gn（网络流量两类，旧 BH parseAppNetwork checkin_parse.go:1914-1942、
//!   parseGlobalNetwork 2162-2175）→ records/v1 新投影（app.network/
//!   system.global_network）在已登记 report_version 11..36 输出：nt 同 uid 多行仅
//!   数值字段累加（BH accumulate；usec→msec 换算已在 raw 层完成，先换算后
//!   累加），每 uid 一条、输出序=uid 首次出现序、entity=package|
//!   <display_name>|<uid>、path=app.network；gn 单例一条（raw 层已忽略
//!   第二条）、entity 空串、path=system.global_network；f32 槽位恒 Float、
//!   i64/i32 槽位恒 Int，缺失/非数值跳过不补 0、无有效数值不输出。
//! - record_id 语义字段与 projector 完全一致（meta `("path","")`、
//!   battery.time `("path","system.battery")` 等），经 derive.rs/derive_record_id
//!   同一算法派生——不照抄 golden ID。
//!
//! 表达边界（登记）：raw 层 Float 保真值（D5=2）在投影值口径内按 projector 语义
//! 输出（bt/dc 为 int 系、computed_power_mah 恒 float）；oracle 对浮点 int 字段
//!   本身解析失败，无对应 golden 语义。gble/gmcd 投影值为 int64 向零截断的
//!   **有损兼容**边界（非 raw Float 保真）：仅 v11..21 gble、v11..36 gmcd
//!   规范化值进入 records/v1；gwfcd 仅 v17..36 进入，gwfl 不进入；ble/mcd/wfcd
//!   仅 v11..36 经 app.*_controller 进入；新 gble/gmcd golden 只用整数词素。

use std::collections::{BTreeMap, BTreeSet};

use bh_domain::entity::EntityKey;
use bh_domain::ids::{RecordKind, SourceId};
use bh_domain::order::CanonicalOrderKey;
use bh_domain::quality::Quality;
use bh_domain::scope::AggregationScope;
use bh_domain::time::{Clock, SegmentId, TimePoint, TimeQuality};
use bh_provenance::derive::{record_id_v1, RecordIdInputs};
use bh_record::{RecordValue, StandardRecord};

use crate::names::{known_uid_name, package_group_name, shared_label_group_name};
use crate::parse::{time_count_levels, user_activity_name, CheckinParseOutput};

/// 投影上下文（身份派生 + meta 来源字段）。
pub struct ProjectionContext<'a> {
    pub source_id: &'a SourceId,
    pub entry_name: &'a str,
    /// 头部 build fingerprint（ParseMetaInfo 语义：只取第一处）。
    pub build_fingerprint: Option<&'a str>,
    /// sessionpb.SystemInfo.sdk_version：冻结 CLI 路径恒未赋值（None → 0）。
    pub session_sdk_version: Option<i64>,
    /// 唯一 shared label 映射（appID → label，M1-3）：仅无冲突 label 入列；
    /// 冲突 appID 缺席（不择一，命名退到无 suid 规则）；整体无映射时为 None。
    pub shared_uid_labels: Option<&'a BTreeMap<u32, String>>,
}

/// projector 的 powerUseItemNameMap（checkin_parse.go:121-132）。
fn power_item_enum_name(raw: &str, report_version: i64) -> &'static str {
    match raw {
        "idle" => "IDLE",
        "cell" => "CELL",
        "phone" => "PHONE",
        "wifi" => "WIFI",
        "blue" => "BLUETOOTH",
        "scrn" => "SCREEN",
        "user" => "USER",
        "unacc" => "UNACCOUNTED",
        "over" => "OVERCOUNTED",
        "???" if report_version <= 21 => "DEFAULT",
        "???" => "UNKNOWN",
        "flashlight" => "FLASHLIGHT",
        "cpu" => "CPU",
        "camera" => "CAMERA",
        "audio" => "AUDIO",
        "video" => "VIDEO",
        "sensors" => "SENSORS",
        "gnss" => "GNSS",
        "memory" => "MEMORY",
        "ambi" => "AMBIENT",
        // 新名称不能静默消失；raw_name 与原行序另行保留。
        _ => "UNKNOWN",
    }
}

/// app 展示名（frozen processAppInfo 名称派生，checkin_parse.go:1284-1350）。
///
/// 规则序（逐行复刻）：已知 shared label 组名（`GroupName(suid)`）→
/// 包名组（`packageNameToSharedUIDMap`，仅尚未 known）→ `KnownUIDs[uid]`
/// **最终覆盖** → 未知 shared label 且 child 数≠1 时 `SharedUserID(<label>)` →
/// child 名升序 `|` 拼接回退。与 projector `app.get("name", "")` 的
/// entity/path 语义字段对齐。
///
/// 登记边界：child 多命中不同组名时旧 BH 追加 error 并按 Go map 随机序取
/// 首个命中（本身不确定），此处按 child 名升序取首个命中以保可复现；
/// `process:` 前缀分支需要 App.Process（未建模，无 child 且无 process 时
/// 回退空串）。
fn app_display_name(uid: u32, children: Option<&BTreeSet<String>>, suid: Option<&str>) -> String {
    let empty = BTreeSet::new();
    let children = children.unwrap_or(&empty);
    let mut known = false;
    let mut name = String::new();
    // 1. 已知 shared label 组名（GroupName(suid)，未知 label 不算 known）
    if let Some(val) = suid.and_then(shared_label_group_name) {
        name = val.to_string();
        known = true;
    }
    // 2. 包名组（仅尚未 known；known 后不同组名命中为旧 BH error 项，
    //    此处不改名——确定性偏差登记）
    for child in children {
        if let Some(val) = package_group_name(child) {
            if !known {
                name = val.to_string();
                known = true;
            }
        }
    }
    // 3. KnownUID 最终覆盖
    if let Some(val) = known_uid_name(uid) {
        name = val.to_string();
        known = true;
    }
    if !known {
        // 4. 未知 shared label 且 child 数≠1 → SharedUserID(<label>)
        if let Some(label) = suid {
            if !label.is_empty() && children.len() != 1 {
                return format!("SharedUserID({label})");
            }
        }
        // 5. child 名排序拼接（process: 未建模）
        return children.iter().cloned().collect::<Vec<_>>().join("|");
    }
    name
}

/// appID → 展示名：suid 取唯一 shared label 映射（冲突/缺失 appID 即
/// 无 suid 回退到规则 2/3/5，不向投影择一）。
fn app_display_name_of(
    ctx: &ProjectionContext<'_>,
    app_id: i64,
    children: Option<&BTreeSet<String>>,
) -> String {
    let suid = ctx
        .shared_uid_labels
        .and_then(|m| m.get(&(app_id as u32)))
        .map(String::as_str);
    app_display_name(app_id as u32, children, suid)
}

/// 数值 → f64（pwi 功耗/ua 计数聚合用；仅数值词素）。
fn as_f64(v: &RecordValue) -> Option<f64> {
    match v {
        RecordValue::Int(i) => Some(*i as f64),
        RecordValue::Float(f) => Some(*f),
        _ => None,
    }
}

/// projector `_as_int` 语义：int() 截断（ua count 用）。
fn trunc_i64(f: f64) -> i64 {
    f.trunc() as i64
}

fn val_int(v: &RecordValue) -> Option<i64> {
    match v {
        RecordValue::Int(i) => Some(*i),
        RecordValue::Float(f) => Some(trunc_i64(*f)),
        _ => None,
    }
}

/// raw 层 uid 归属实体键（parse.rs uid_entity_key：`uid|<app_id>|<user_id>`，
/// uid=0 为空串）→ **appID**（投影聚合键，多 user 合流同一 App）；
/// 结构不符返回 None（该行不参与投影）。
fn raw_uid(entity: &str) -> Option<i64> {
    if entity.is_empty() {
        return Some(0);
    }
    let mut parts = entity.split('|');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("uid"), Some(app_id), Some(_)) => app_id.parse().ok(),
        _ => None,
    }
}

/// raw 行 tx 字段键（`tx_<i>_time_msec`）→ level 序号；其余键 None。
/// level 按 raw 键编号取值（build_controller 列位 tx_i）。
fn tx_level_of(key: &str) -> Option<u64> {
    key.strip_prefix("tx_")?
        .strip_suffix("_time_msec")?
        .parse()
        .ok()
}

/// ctf raw 行频率索引键（`total_time_msec_<i>`/`screen_off_time_msec_<i>`，
/// P68）→ 索引序号（wire 0-based；proto FREQUENCY_INDEX 1-based 偏移登记
/// registry）；其余键 None。守卫按两族键存在性取索引集（controller 先例）。
fn ctf_freq_index_of(key: &str) -> Option<u64> {
    key.strip_prefix("total_time_msec_")
        .or_else(|| key.strip_prefix("screen_off_time_msec_"))?
        .parse()
        .ok()
}

/// jbc raw 行停止原因计数键（`stop_reason_count_<i>`，P69）→ 索引序号
/// （wire 0-based；K 跨版不同 11/12/14/16 观测，索引→停止原因码映射依赖版本
/// 码表，registry 登记）；其余键 None。守卫按键存在性取索引集（ctf 先例）。
fn jbc_count_index_of(key: &str) -> Option<u64> {
    key.strip_prefix("stop_reason_count_")?.parse().ok()
}

/// system 级 controller raw 行 → records/v1 values（gble/gmcd/gwfcd 共用）。
///
/// idle/rx/power/monitored_rail_charge_consumed_mah 与各 `tx_<i>_time_msec`
/// 全值 Int（val_int 向零截断，proto ControllerActivity int64 兼容边界）；
/// rail 仅 raw 存在且数值可转时输出（不补 0）；tx 按编号顺序展开不带 level、
/// 不重排；字段缺失/非数值跳过不补 0；没有有效 values 返回空 map（调用方不输出）。
fn system_controller_values(raw: &BTreeMap<String, RecordValue>) -> BTreeMap<String, RecordValue> {
    let mut values = BTreeMap::new();
    for name in [
        "idle_time_msec",
        "rx_time_msec",
        "power_mah",
        "monitored_rail_charge_consumed_mah",
    ] {
        if let Some(x) = raw.get(name).and_then(val_int) {
            values.insert(name.to_string(), RecordValue::Int(x));
        }
    }
    let mut tx_fields: Vec<(u64, &RecordValue)> = raw
        .iter()
        .filter_map(|(k, v)| Some((tx_level_of(k)?, v)))
        .collect();
    tx_fields.sort_by_key(|(i, _)| *i);
    for (i, v) in tx_fields {
        if let Some(x) = val_int(v) {
            values.insert(format!("tx_{i}_time_msec"), RecordValue::Int(x));
        }
    }
    values
}

/// app controller raw 类别 → records/v1 metric/path 尾段（既定决策）：
/// ble/mcd/wfcd 三类别；gmcd/gwfcd 等其余 controller 不进本投影。
const APP_CONTROLLER_KINDS: [(&str, &str); 3] = [
    ("ble", "bluetooth_controller"),
    ("mcd", "modem_controller"),
    ("wfcd", "wifi_controller"),
];

/// 六类简单 App 累计项 raw 类别 → records/v1 metric/path 尾段（proto 字段名；
/// fg/vib/fla/cam/vid/aud，parseAndAccumulate 双字段类别）。
const APP_SIMPLE_COUNTER_KINDS: [(&str, &str); 6] = [
    ("aud", "audio"),
    ("cam", "camera"),
    ("fla", "flashlight"),
    ("fg", "foreground"),
    ("vib", "vibrator"),
    ("vid", "video"),
];

/// 六类简单 App 累计项投影字段（proto 两字段均 float → 两值均输出 Float，
/// count 不输出 Int）。
const APP_SIMPLE_COUNTER_VALUE_FIELDS: [&str; 2] = ["total_time_msec", "count"];

/// cpu 类别投影字段（proto App.Cpu 三字段均 float → 三值均输出 Float；
/// power_ma_ms 原样投影，不做 mAh 派生；P34）。
const APP_CPU_VALUE_FIELDS: [&str; 3] = ["user_time_ms", "system_time_ms", "power_ma_ms"];

/// awl 投影消费字段（P67；与 raw APP_AWL_FIELDS 同序）。
const APP_AWL_VALUE_FIELDS: [&str; 2] = ["total_time_msec", "bg_time_msec"];
/// fgs 投影消费字段（P69；dumpTimer totalTime/count，Int 口径 awl 先例）。
const APP_FGS_VALUE_FIELDS: [&str; 2] = ["total_time_msec", "count"];

/// system time/count 六对 12 标签 → records/v1 metric 族尾段（time 侧标签,
/// count 侧标签, 族尾段；等级表经 parse::time_count_levels 取，列位 i = 等级 i）。
/// 旧 BH parseSystemTimeCountPair 同一分支（checkin_parse.go:988-993 分派、
/// 2242-2441 实现），proto 子消息 time_msec/count 均 float。
const TIME_COUNT_FAMILIES: [(&str, &str, &str); 6] = [
    ("sgt", "sgc", "signal_strength"),
    ("wsgt", "wsgc", "wifi_signal_strength"),
    ("bst", "bsc", "bluetooth_state"),
    ("dct", "dcc", "data_connection"),
    ("wst", "wsc", "wifi_state"),
    ("wsst", "wssc", "wifi_supplicant_state"),
];

/// raw 类别尾段 → 静态 time/count 标签（12 标签之一）；非本族返回 None。
fn time_count_static_tag(tag: &str) -> Option<&'static str> {
    for (t, c, _) in TIME_COUNT_FAMILIES {
        if tag == t {
            return Some(t);
        }
        if tag == c {
            return Some(c);
        }
    }
    None
}

/// csd/dsd 充放电步 raw 类别尾段 → records/v1 metric 族（旧 BH parseStepData
/// 同一分支 + postProcessSystem 整表反序 checkin_parse.go:1019-1030；proto
/// ChargeStep/DischargeStep 两子消息 time_msec/level float + 三枚举，
/// batterystats.proto:623-634/675-686）。
const STEP_FAMILIES: [(&str, &str); 2] = [
    ("csd", "system.charge_step"),
    ("dsd", "system.discharge_step"),
];

/// 枚举槽位（0 基槽位号 2/3/4）wire token → proto 枚举名（parseStepData
/// switch 词表 checkin_parse.go:1222-1273）。未知/缺失 → None（调用方取
/// 默认名）；BH 的 slot3 i+/i- bug 槽位语义不复刻（登记差异）。
fn step_enum_projection_name(slot: usize, token: &str) -> Option<&'static str> {
    Some(match (slot, token) {
        (2, "s+") => "ON",
        (2, "s-") => "OFF",
        (2, "sd") => "DOZE",
        (2, "sds") => "DOZE_SUSPEND",
        (3, "p+") => "ON",
        (3, "p-") => "OFF",
        (4, "i+") => "ON",
        (4, "i-") => "OFF",
        _ => return None,
    })
}

/// 三枚举槽位默认名（display_state/power_save_mode=MIXED、idle_mode=NO_DATA；
/// parseStepData 初值与空串分支 checkin_parse.go:1222/1242-1243）。
const STEP_ENUM_DEFAULTS: [&str; 3] = ["MIXED", "MIXED", "NO_DATA"];
/// 三枚举槽位值键（槽位 2..4，与 STEP_ENUM_DEFAULTS 同序）。
const STEP_ENUM_FIELDS: [&str; 3] = ["display_state", "power_save_mode", "idle_mode"];

/// kwl/wr 两类的 records/v1 metric（System 级；kwl 实体含锁名）。
const KERNEL_WAKELOCK_METRIC: &str = "system.kernel_wakelock";
const WAKEUP_REASON_METRIC: &str = "system.wakeup_reason";

/// kwl 同名合并字段口径：time/count Float 累加；current/max Int 取最大
/// （旧 BH parseSystemKernelWakelock checkin_parse.go:2054-2061，MaxInt64）。
const KWL_SUM_FIELDS: [&str; 2] = ["time_msec", "count"];
const KWL_MAX_FIELDS: [&str; 2] = ["current_duration_msec", "max_duration_msec"];

/// wr 每行数值字段（proto float32 → Float；name 恒 Str；不合并）。
const WAKEUP_REASON_NUMERIC_FIELDS: [&str; 2] = ["time_msec", "count"];

/// App name 键控三类：raw 类别尾段 → records/v1 metric 尾段（proto 字段名；
/// sy=Sync、jb=ScheduledJob、wua=WakeupAlarm，旧 BH 各自 accumulate 进同名条目）。
const APP_KEYED_FAMILIES: [(&str, &str); 3] = [
    ("sy", "sync"),
    ("jb", "scheduled_job"),
    ("wua", "wakeup_alarm"),
];

/// sy/jb 合并字段口径：total_time_msec/count Float 累加；
/// background_time_msec(int64)/background_count(int32) Int 累加。
const SYNC_JOB_SUM_FLOAT_FIELDS: [&str; 2] = ["total_time_msec", "count"];
const SYNC_JOB_SUM_INT_FIELDS: [&str; 2] = ["background_time_msec", "background_count"];
/// wua 合并字段口径（proto int32 count → Int 累加）。
const WAKEUP_ALARM_SUM_INT_FIELDS: [&str; 1] = ["count"];
/// 空字段集（wua 无 Float 累加字段 / 家族判定的公共占位）。
const NO_FIELDS: [&str; 0] = [];

/// 网络流量两类的 records/v1 metric：nt=App 级（每 uid 一条）、
/// gn=System 级（单例一条，entity 恒空串）。
const APP_NETWORK_METRIC: &str = "app.network";
const GLOBAL_NETWORK_METRIC: &str = "system.global_network";

/// nt 投影 float32 输出字段（proto App.Network 字段 1..10 恒 Float）。
const APP_NETWORK_FLOAT_FIELDS: [&str; 10] = [
    "mobile_bytes_rx",
    "mobile_bytes_tx",
    "wifi_bytes_rx",
    "wifi_bytes_tx",
    "mobile_packets_rx",
    "mobile_packets_tx",
    "wifi_packets_rx",
    "wifi_packets_tx",
    "mobile_active_time_msec",
    "mobile_active_count",
];

/// nt 投影 int64/int32 输出字段（字段 11/12、13/14、15..22 恒 Int）。
const APP_NETWORK_INT_FIELDS: [&str; 12] = [
    "bt_bytes_rx",
    "bt_bytes_tx",
    "mobile_wakeup_count",
    "wifi_wakeup_count",
    "mobile_bytes_bg_rx",
    "mobile_bytes_bg_tx",
    "wifi_bytes_bg_rx",
    "wifi_bytes_bg_tx",
    "mobile_packets_bg_rx",
    "mobile_packets_bg_tx",
    "wifi_packets_bg_rx",
    "wifi_packets_bg_tx",
];

/// gn 投影 float32 输出字段（proto System.GlobalNetwork 字段 1..8 恒 Float）。
const GLOBAL_NETWORK_FLOAT_FIELDS: [&str; 8] = [
    "mobile_bytes_rx",
    "mobile_bytes_tx",
    "wifi_bytes_rx",
    "wifi_bytes_tx",
    "mobile_packets_rx",
    "mobile_packets_tx",
    "wifi_packets_rx",
    "wifi_packets_tx",
];

/// gn 投影 int64 输出字段（字段 9/10 恒 Int）。
const GLOBAL_NETWORK_INT_FIELDS: [&str; 2] = ["bt_bytes_rx", "bt_bytes_tx"];

/// st 投影 float 输出字段（records/v1）。语义锚点：parseAppStateTime <17
/// parseAndAccumulate 3 字段 float32 系（checkin_parse.go:1723-1725）+ >=17
/// fore/cached float32（checkin_parse.go:1727-1747）；累加后输出 Float。
const ST_FLOAT_FIELDS: [&str; 3] = [
    "foreground_time_msec",
    "active_time_msec",
    "cached_time_msec",
];

/// st 投影 int 输出字段（records/v1）。语义锚点：parseAppStateTime >=17
/// top/foreServ/topSleep/back int64（checkin_parse.go:1727-1747）；
/// 累加后输出 Int。
const ST_INT_FIELDS: [&str; 5] = [
    "top_time_msec",
    "foreground_service_time_msec",
    "top_sleeping_time_msec",
    "heavy_weight_time_msec",
    "background_time_msec",
];

/// wl 数值字段聚合口径（records/v1；锁名同时保留在 values.name）。
/// 语义锚点：parseAppWakelock 同名合并段（checkin_parse.go:1831-1867）：
/// time/count 累加（float32）、current/max 取最大（int64）、total 累加且
/// 新值 -1 不参与（首行初值含 -1）。
#[derive(Clone, Copy)]
enum WlAgg {
    Sum,
    Max,
    Total,
}

/// wl 投影 15 个数值字段（raw/proto snake_case 同名）→ 聚合口径。
const WL_FIELDS: [(&str, WlAgg); 20] = [
    ("full_time_msec", WlAgg::Sum),
    ("full_count", WlAgg::Sum),
    ("full_current_duration_msec", WlAgg::Max),
    ("full_max_duration_msec", WlAgg::Max),
    ("full_total_duration_msec", WlAgg::Total),
    ("partial_time_msec", WlAgg::Sum),
    ("partial_count", WlAgg::Sum),
    ("partial_current_duration_msec", WlAgg::Max),
    ("partial_max_duration_msec", WlAgg::Max),
    ("partial_total_duration_msec", WlAgg::Total),
    ("background_partial_time_msec", WlAgg::Sum),
    ("background_partial_count", WlAgg::Sum),
    ("background_partial_current_duration_msec", WlAgg::Max),
    ("background_partial_max_duration_msec", WlAgg::Max),
    ("background_partial_total_duration_msec", WlAgg::Total),
    ("window_time_msec", WlAgg::Sum),
    ("window_count", WlAgg::Sum),
    ("window_current_duration_msec", WlAgg::Max),
    ("window_max_duration_msec", WlAgg::Max),
    ("window_total_duration_msec", WlAgg::Total),
];

/// wl 版本登记字段窗口（P25 数据驱动：crate::layout::wl_registered_fields_gen，
/// 由 source-registry.yaml layouts.wl 窗口值列派生）：
/// v11..18 time/count、v19..20 起增 current/max、v21 起增 total。
/// 版本**未登记**字段在投影中显式 Int(0)——旧 BH 新建 proto Wakelock 时
/// 全部 15 个数值字段都设指针（checkin_parse.go:1869-1881），未解析字段
/// 留 Go 零值 → pb JSON 显式 0，是 proto 兼容默认值而非 raw 补值；
/// 版本已登记但 raw Missing/非数值 → 跳过该值字段，不补 0。
fn wl_registered_fields(report_version: i64) -> BTreeSet<&'static str> {
    crate::layout::wl_registered_fields_gen(report_version)
}

/// 投影：raw 解析记录（checkin.*）→ records/v1 语义记录。
pub fn project_records(
    parsed: &CheckinParseOutput,
    ctx: &ProjectionContext<'_>,
) -> Vec<StandardRecord> {
    // ── 分拣 raw 记录 ──
    let mut report_version: i64 = 0;
    let mut battery: Option<&BTreeMap<String, RecordValue>> = None;
    let mut discharge: Option<&BTreeMap<String, RecordValue>> = None;
    // pws 单例 raw（raw 已保证首个成功行保留；防御性取首条，不累加、不覆盖）
    let mut pws: Option<&BTreeMap<String, RecordValue>> = None;
    let mut named_pwi: Vec<(String, f64)> = Vec::new();
    let mut app_power_sum: f64 = 0.0;
    let mut uid_children: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
    // uid → 按位累加的 user activity 计数（parseAppUserActivity 累加语义）
    let mut ua_acc: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    // uid → 出现过非数值计数的位（保守：该位整位跳过，不虚构 0；
    // 其余位保持原索引编号——审计返修 2026-11-04）
    let mut ua_invalid: BTreeMap<i64, BTreeSet<usize>> = BTreeMap::new();
    // st/wl raw 行（按行序暂存；版本 gate 与 wl 默认值口径在报告版本确定后应用）
    let mut st_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    let mut wl_rows: Vec<(i64, String, &BTreeMap<String, RecordValue>)> = Vec::new();
    let mut process_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    // app controller raw 行（ble/mcd/wfcd 按行序暂存为 (uid,类别尾段,values)；
    // 版本 gate 与 (uid,类别) 分组累加在报告版本确定后应用）
    let mut ctl_rows: Vec<(i64, &'static str, &BTreeMap<String, RecordValue>)> = Vec::new();
    // gble raw 行：完整有效行取最后一条（旧 BH >=17 替换 system controller 语义），
    // 不跨行累加
    let mut gble: Option<&BTreeMap<String, RecordValue>> = None;
    // gmcd raw 行：同上取最后一条（BH 重复成功行整体替换；忽略行 uid，system 级）
    let mut gmcd: Option<&BTreeMap<String, RecordValue>> = None;
    let mut gwfcd: Option<&BTreeMap<String, RecordValue>> = None;
    // 六类简单 App 累计项 raw 行（fg/vib/fla/cam/vid/aud，按行序暂存为
    // (uid,类别尾段,values)；版本 gate 与 (uid,类别) 分组累加在报告版本确定后应用）
    let mut simple_rows: Vec<(i64, &'static str, &BTreeMap<String, RecordValue>)> = Vec::new();
    // cpu raw 行（P34：按行序暂存为 (uid,values)；版本 gate 与 uid 分组累加
    // 在报告版本确定后应用；三字段布局与六类不同，独立收集不混入 simple_rows）
    let mut cpu_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    let mut awl_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    // ctf raw 行（P68：按行序暂存为 (uid,values)；版本 gate/type A 过滤/
    // 索引集守卫累加在报告版本确定后应用；procState 行 raw-only 不入投影）
    let mut ctf_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    // gcf raw 行：取最后一条（P68；替换语义，system controller 先例；单行
    // 类别，行 uid 不参与 system 级实体归属）
    let mut gcf_last: Option<&BTreeMap<String, RecordValue>> = None;
    // jbc raw 行（P69：按行序暂存为 (uid,values)；版本 gate/索引集守卫/
    // per-(uid,name) 累加在报告版本确定后应用）
    let mut jbc_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    // fgs raw 行（P69：按行序暂存为 (uid,values)；版本 gate 与 per-uid 累加
    // 在报告版本确定后应用）
    let mut fgs_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    // wmct raw 行：取最后一条（P69；替换语义，gcf 先例；单行类别，uid 恒 0，
    // 行 uid 不参与 system 级实体归属）
    let mut wmct_last: Option<&BTreeMap<String, RecordValue>> = None;
    // system time/count 六对 raw 行（sgt/sgc…：每标签取首条 raw——dc 取首条
    // 先例；不累加；BH 对同侧重复行整链报错 checkin_parse.go:2423-2426，
    // Rust 保守取首条不报错；行 uid 不参与 system 级实体归属）
    let mut tc_first: BTreeMap<&'static str, &BTreeMap<String, RecordValue>> = BTreeMap::new();
    // csd/dsd 充放电步 raw 行（按行序暂存为 (tag,values)；版本 gate 与整体
    // 反序在报告版本确定后应用）
    let mut step_rows: Vec<(&'static str, &BTreeMap<String, RecordValue>)> = Vec::new();
    // name 键控五类 raw 行（按 wire 行序暂存；kwl/wr 为 system 级，wua/sy/jb
    // 带行 uid 归属；合并/取最大在 11..36 投影门内按族应用）
    let mut kwl_rows: Vec<&BTreeMap<String, RecordValue>> = Vec::new();
    let mut wr_rows: Vec<&BTreeMap<String, RecordValue>> = Vec::new();
    let mut app_keyed_rows: Vec<(&'static str, i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    // 网络流量两类 raw 行：nt 按 wire 行序暂存 (uid,values)（同 uid 累加在
    // 11..36 投影门内）；gn 单例（raw 层已忽略第二条，取首条）
    let mut nt_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    let mut gn: Option<&BTreeMap<String, RecordValue>> = None;

    for rec in &parsed.records {
        match rec.order_key.metric_name.as_str() {
            "checkin.vers" => {
                if let Some(RecordValue::Int(v)) = rec.values.get("report_version") {
                    if report_version == 0 {
                        report_version = *v;
                    }
                }
            }
            "checkin.bt" => {
                battery.get_or_insert(&rec.values);
            }
            "checkin.dc" => {
                discharge.get_or_insert(&rec.values);
            }
            "checkin.pws" => {
                pws.get_or_insert(&rec.values);
            }
            "checkin.uid" => {
                if let (Some(RecordValue::Int(app_id)), Some(RecordValue::Str(pkg))) =
                    (rec.values.get("app_id"), rec.values.get("package"))
                {
                    // parsePackageManager：同一 appID 的全部包都进 child 集
                    //（M1-3 按 appID 合并、BTreeSet 按包名排序；processAppInfo
                    // 名称派生按 child 集取组名/拼接）
                    uid_children.entry(*app_id).or_default().insert(pkg.clone());
                }
            }
            "checkin.pwi" => {
                let raw_name = match rec.values.get("name") {
                    Some(RecordValue::Str(s)) => s.as_str(),
                    _ => continue,
                };
                let power = match rec.values.get("computed_power_mah").and_then(as_f64) {
                    Some(p) => p,
                    None => continue,
                };
                if raw_name == "uid" {
                    // 旧 BH：uid 行功耗累加进 APP 汇总（checkin_parse.go:1664-1669）
                    app_power_sum += power;
                } else {
                    named_pwi.push((raw_name.to_string(), power));
                }
            }
            "checkin.ua" => {
                // M1-3：按 appID 聚合（raw_uid 取实体键 appID；多 user 不再
                // 形成不同 App 投影）
                let Some(uid) = raw_uid(&rec.order_key.entity_key.0) else {
                    continue;
                };
                let acc = ua_acc.entry(uid).or_default();
                let invalid = ua_invalid.entry(uid).or_default();
                let mut j = 0;
                while let Some(v) = rec.values.get(&user_activity_name(j)) {
                    match as_f64(v) {
                        Some(c) => {
                            while acc.len() <= j {
                                acc.push(0.0);
                            }
                            acc[j] += c;
                        }
                        // 非数值计数（parse 层已记 NonNumericField）：该位整位跳过，
                        // 不得补 0（旧 BH 对此类输入整链报错，无可接受成功输出）
                        None => {
                            invalid.insert(j);
                        }
                    }
                    j += 1;
                }
            }
            "checkin.st" => {
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    st_rows.push((uid, &rec.values));
                }
            }
            "checkin.wl" => {
                let name = match rec.values.get("name") {
                    Some(RecordValue::Str(s)) if !s.is_empty() => s.clone(),
                    _ => continue,
                };
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    wl_rows.push((uid, name, &rec.values));
                }
            }
            "checkin.pr" => {
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    process_rows.push((uid, &rec.values));
                }
            }
            "checkin.ble" | "checkin.mcd" | "checkin.wfcd" => {
                // app 级 controller raw 行按 (uid,类别) 分组暂存；
                // gmcd/gwfcd 等其余 controller 不进 app.*_controller 投影
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    let kind = rec
                        .order_key
                        .metric_name
                        .strip_prefix("checkin.")
                        .unwrap_or_default();
                    if let Some((_, suffix)) = APP_CONTROLLER_KINDS.iter().find(|(k, _)| *k == kind)
                    {
                        ctl_rows.push((uid, *suffix, &rec.values));
                    }
                }
            }
            "checkin.gble" => {
                // 最后一条 raw 记录覆盖先前（替换语义，不跨行累加）
                gble = Some(&rec.values);
            }
            "checkin.gmcd" => {
                // BH 对重复 gmcd 行为后一个成功行整体替换，不累加；行 uid 不参与
                // system 级实体归属（投影 entity 恒空串）
                gmcd = Some(&rec.values);
            }
            "checkin.gwfcd" => {
                gwfcd = Some(&rec.values);
            }
            "checkin.csd" => step_rows.push(("csd", &rec.values)),
            "checkin.dsd" => step_rows.push(("dsd", &rec.values)),
            "checkin.kwl" => kwl_rows.push(&rec.values),
            "checkin.wr" => wr_rows.push(&rec.values),
            "checkin.wua" => {
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    app_keyed_rows.push(("wakeup_alarm", uid, &rec.values));
                }
            }
            "checkin.sy" => {
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    app_keyed_rows.push(("sync", uid, &rec.values));
                }
            }
            "checkin.jb" => {
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    app_keyed_rows.push(("scheduled_job", uid, &rec.values));
                }
            }
            "checkin.nt" => {
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    nt_rows.push((uid, &rec.values));
                }
            }
            "checkin.gn" => {
                // 单例：raw 层已对第二条 gn 行 notice + 忽略；此处取首条
                gn.get_or_insert(&rec.values);
            }
            l if time_count_static_tag(l.strip_prefix("checkin.").unwrap_or(l)).is_some() => {
                // system time/count 对 raw 行：每标签取首条（见 tc_first 声明注释）；
                // 守卫只命中 12 标签，不得遮蔽后方 fg 等专用臂
                let tag = time_count_static_tag(l.strip_prefix("checkin.").unwrap_or(l))
                    .expect("guard guarantees known tag");
                tc_first.entry(tag).or_insert(&rec.values);
            }
            "checkin.fg" | "checkin.vib" | "checkin.fla" | "checkin.cam" | "checkin.vid"
            | "checkin.aud" => {
                // 六类简单 App 累计项 raw 行按 (uid,类别) 分组暂存；
                // 版本 gate 与累加在报告版本确定后应用
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    let kind = rec
                        .order_key
                        .metric_name
                        .strip_prefix("checkin.")
                        .unwrap_or_default();
                    if let Some((_, suffix)) =
                        APP_SIMPLE_COUNTER_KINDS.iter().find(|(k, _)| *k == kind)
                    {
                        simple_rows.push((uid, *suffix, &rec.values));
                    }
                }
            }
            "checkin.cpu" => {
                // cpu raw 行按 uid 暂存（P34）；版本 gate 与累加在报告版本确定后应用
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    cpu_rows.push((uid, &rec.values));
                }
            }
            "checkin.awl" => {
                // awl raw 行按 uid 暂存（P67）；版本 gate 与累加在报告版本确定后应用
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    awl_rows.push((uid, &rec.values));
                }
            }
            "checkin.ctf" => {
                // ctf raw 行按 uid 暂存（P68）；版本 gate/type A 过滤/守卫累加
                // 在报告版本确定后应用
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    ctf_rows.push((uid, &rec.values));
                }
            }
            "checkin.gcf" => {
                // gcf raw 取最后一条（P68；替换语义，system controller 先例）
                gcf_last = Some(&rec.values);
            }
            "checkin.jbc" => {
                // jbc raw 行按 uid 暂存（P69）；版本 gate/索引集守卫/
                // per-(uid,name) 累加在报告版本确定后应用
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    jbc_rows.push((uid, &rec.values));
                }
            }
            "checkin.fgs" => {
                // fgs raw 行按 uid 暂存（P69）；版本 gate 与 per-uid 累加
                // 在报告版本确定后应用
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    fgs_rows.push((uid, &rec.values));
                }
            }
            "checkin.wmct" => {
                // wmct raw 取最后一条（P69；替换语义，gcf 先例）
                wmct_last = Some(&rec.values);
            }
            _ => {}
        }
    }

    // ── time_us = start_time_usec = bt.start_clock_time_msec * 1000（checkin_parse.go:638）──
    let start_clock_ms: i64 = battery
        .and_then(|b| b.get("start_clock_time_msec"))
        .and_then(val_int)
        .unwrap_or(0);
    let time = start_clock_ms
        .checked_mul(1000)
        .map(|time_us| TimePoint::new(Clock::WallClock, time_us, SegmentId(0), TimeQuality::Exact));

    // ── scope：extractCSV 只保留 l 类行 + Go 零值枚举 → 恒 SINCE_CHARGED ──
    let scope = AggregationScope::since_charged();
    let scope_key = scope.scope_key();

    let mut records: Vec<StandardRecord> = Vec::new();

    // ── checkin.meta（projector meta 映射；sdk_version=0 + SDK_VERSION_UNKNOWN 证据见头注）──
    {
        let sdk_version = ctx.session_sdk_version.unwrap_or(0);
        let mut values = BTreeMap::new();
        values.insert("report_version".into(), RecordValue::Int(report_version));
        values.insert(
            "aggregation_type".into(),
            RecordValue::Str("SINCE_CHARGED".into()),
        );
        values.insert(
            "build_fingerprint".into(),
            RecordValue::Str(ctx.build_fingerprint.unwrap_or("").to_string()),
        );
        values.insert("sdk_version".into(), RecordValue::Int(sdk_version));
        let warnings = if sdk_version == 0 {
            vec!["SDK_VERSION_UNKNOWN".to_string()]
        } else {
            Vec::new()
        };
        records.push(build_projected(
            ctx,
            RecordKind::Annotation,
            "",
            "checkin.meta",
            values,
            &[("path", "")],
            time,
            &scope_key,
            warnings,
        ));
    }

    // ── battery.time（projector：逐字段 in-则输出；start_clock_time_msec 不入值）──
    if let Some(bat) = battery {
        const BATTERY_FIELDS: [&str; 11] = [
            "start_count",
            "battery_realtime_msec",
            "battery_uptime_msec",
            "total_realtime_msec",
            "total_uptime_msec",
            "screen_off_realtime_msec",
            "screen_off_uptime_msec",
            "screen_doze_time_msec",
            "estimated_battery_capacity_mah",
            "min_learned_battery_capacity_uah",
            "max_learned_battery_capacity_uah",
        ];
        let mut values = BTreeMap::new();
        for name in BATTERY_FIELDS {
            if let Some(v) = bat.get(name) {
                if !matches!(v, RecordValue::Missing) {
                    values.insert(name.to_string(), v.clone());
                }
            }
        }
        if !values.is_empty() {
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                "",
                "battery.time",
                values,
                &[("path", "system.battery")],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── battery.discharge（projector 重命名 *_pct；第 7–10 列为 AOSP v27+/v32+
    //    doze 扩展，raw 键 screen_doze 重命名 screen_doze_pct，其余同名 mAh）──
    if let Some(dis) = discharge {
        let mapping = [
            ("lower_bound", "lower_bound_pct"),
            ("upper_bound", "upper_bound_pct"),
            ("screen_on", "screen_on_pct"),
            ("screen_off", "screen_off_pct"),
            ("total_mah", "total_mah"),
            ("total_mah_screen_off", "total_mah_screen_off"),
            ("screen_doze", "screen_doze_pct"),
            ("total_mah_screen_doze", "total_mah_screen_doze"),
            ("total_mah_light_doze", "total_mah_light_doze"),
            ("total_mah_deep_doze", "total_mah_deep_doze"),
        ];
        let mut values = BTreeMap::new();
        for (src, dst) in mapping {
            if let Some(v) = dis.get(src) {
                if !matches!(v, RecordValue::Missing) {
                    values.insert(dst.to_string(), v.clone());
                }
            }
        }
        if !values.is_empty() {
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                "",
                "battery.discharge",
                values,
                &[("path", "system.battery_discharge")],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── power.summary（System.PowerUseSummary，checkin.pws 单例取首条；四值
    //    统一 Float，Missing/非数值/非有限跳过不补 0，无有效值不输出；无版本门）──
    if let Some(p) = pws {
        const PWS_FIELDS: [&str; 4] = [
            "battery_capacity_mah",
            "computed_power_mah",
            "min_drained_power_mah",
            "max_drained_power_mah",
        ];
        let mut values = BTreeMap::new();
        for name in PWS_FIELDS {
            if let Some(f) = p.get(name).and_then(as_f64).filter(|f| f.is_finite()) {
                values.insert(name.to_string(), RecordValue::Float(f));
            }
        }
        if !values.is_empty() {
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                "",
                "power.summary",
                values,
                &[("path", "system.power_use_summary")],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── power.use.*（具名项按行序，APP 汇总恒定 append 于最后；异常原值保留并降级）──
    {
        let audit = crate::power::build_power_model_audit(&parsed.records, app_power_sum);
        let mut items: Vec<(String, String, f64)> = named_pwi
            .iter()
            .map(|(raw, power)| {
                (
                    raw.clone(),
                    power_item_enum_name(raw, report_version).to_string(),
                    *power,
                )
            })
            .collect();
        items.push(("uid".to_string(), "APP".to_string(), app_power_sum));
        let mut occurrences: BTreeMap<&str, u64> = BTreeMap::new();
        for (i, (raw_name, enum_name, power)) in items.iter().enumerate() {
            let occurrence = occurrences.entry(raw_name.as_str()).or_default();
            let current_occurrence = *occurrence;
            *occurrence += 1;
            let mut values = BTreeMap::new();
            values.insert("computed_power_mah".to_string(), RecordValue::Float(*power));
            if enum_name != "APP" {
                values.insert("raw_name".to_string(), RecordValue::Str(raw_name.clone()));
                values.insert(
                    "raw_occurrence".to_string(),
                    RecordValue::Int(current_occurrence as i64),
                );
            }
            let metric = format!("power.use.{}", enum_name.to_lowercase());
            let mut warnings = Vec::new();
            if enum_name == "UNKNOWN" {
                warnings.push(crate::power::POWER_COMPONENT_UNKNOWN.to_string());
            }
            warnings.extend(
                audit
                    .component_issues
                    .iter()
                    .filter(|issue| {
                        issue.raw_name == *raw_name && issue.occurrence == current_occurrence
                    })
                    .map(|issue| issue.code.clone()),
            );
            if enum_name == "APP"
                && audit
                    .warnings
                    .iter()
                    .any(|w| w.code == crate::power::POWER_MODEL_APP_SUM_EXCEEDS_REFERENCE)
            {
                warnings.push(crate::power::POWER_MODEL_APP_SUM_EXCEEDS_REFERENCE.to_string());
            }
            let mut record = build_projected(
                ctx,
                RecordKind::Aggregate,
                "",
                &metric,
                values,
                &[
                    ("path", &format!("system.power_use_item[{i}]")),
                    ("name", enum_name.as_str()),
                ],
                time,
                &scope_key,
                warnings.clone(),
            );
            if !warnings.is_empty() {
                record.quality = Quality::low(bh_domain::quality::RegisteredReason::PartialData);
            }
            records.push(record);
        }
    }

    // ── system.bluetooth_controller / system.modem_controller
    //    （gble/gmcd → records/v1 新投影）：gble 仅 report_version 11..21
    //    （v22+ 含 v36 不输出——gble 另有 raw 层 restricted 跳过 + 此 gate
    //    双保险）；gmcd 11..36（v37+ 不输出，raw 现状无版本门、仅此 gate）。
    //    两者均取最后一条完整有效 raw 记录（替换语义，不跨行累加），values
    //    口径共用 system_controller_values：全值 Int（val_int 向零截断，proto
    //    ControllerActivity int64 兼容边界），rail 仅 raw 存在且可转时输出，
    //    tx 按编号顺序展开不带 level、不重排；字段缺失/非数值跳过不补 0；
    //    没有有效 values 不输出。gmcd 忽略行 uid（BH 一律写 system 级），
    //    entity 恒空串。ble/mcd/wfcd 走下方 app.*_controller；gwfcd 走下方
    //    独立 v17..36 gate，gwfl 不进入投影。──
    for (raw, metric, path, window) in [
        (
            gble,
            "system.bluetooth_controller",
            "system.global_bluetooth_controller",
            11..=21,
        ),
        (
            gmcd,
            "system.modem_controller",
            "system.global_modem_controller",
            11..=36,
        ),
    ] {
        if !window.contains(&report_version) {
            continue;
        }
        let Some(raw) = raw else { continue };
        let values = system_controller_values(raw);
        if values.is_empty() {
            continue;
        }
        records.push(build_projected(
            ctx,
            RecordKind::Aggregate,
            "",
            metric,
            values,
            &[("path", path)],
            time,
            &scope_key,
            Vec::new(),
        ));
    }

    if (17..=36).contains(&report_version) {
        if let Some(raw) = gwfcd {
            let values = system_controller_values(raw);
            if !values.is_empty() {
                records.push(build_projected(
                    ctx,
                    RecordKind::Aggregate,
                    "",
                    "system.wifi_controller",
                    values,
                    &[("path", "system.global_wifi_controller")],
                    time,
                    &scope_key,
                    Vec::new(),
                ));
            }
        }
    }

    // ── system.signal_strength/system.data_connection/system.wifi_state/
    //    system.wifi_supplicant_state/system.wifi_signal_strength/
    //    system.bluetooth_state（sgt/sgc 等 12 标签 raw → records/v1 新投影，
    //    已登记 report_version 11..36 输出；raw 层无版本门，本 gate 是投影边界）。每族取首条 time 侧 raw（*t）与
    //    首条 count 侧 raw（*c）按等级名配对（不累加；BH 对同侧重复行整链
    //    报错，Rust 保守取首条）；values=<等级名>_time_msec/<等级名>_count
    //    均 Float（proto time_msec/count 均 float），单侧缺失只出另一侧键、
    //    缺失/非数值跳过不补 0；两侧均无有效值不输出；entity 恒空串
    //    （system 级，行 uid 不参与实体归属）、kind=Aggregate、semantic 仅
    //    path=system.<族名>。──
    if (11..=36).contains(&report_version) {
        for (time_tag, count_tag, suffix) in TIME_COUNT_FAMILIES {
            let levels = time_count_levels(time_tag).unwrap_or_default();
            let mut values = BTreeMap::new();
            if let Some(tv) = tc_first.get(time_tag) {
                for level in levels {
                    if let Some(x) = tv.get(*level).and_then(as_f64) {
                        values.insert(format!("{level}_time_msec"), RecordValue::Float(x));
                    }
                }
            }
            if let Some(cv) = tc_first.get(count_tag) {
                for level in levels {
                    if let Some(x) = cv.get(*level).and_then(as_f64) {
                        values.insert(format!("{level}_count"), RecordValue::Float(x));
                    }
                }
            }
            if values.is_empty() {
                continue;
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                "",
                &format!("system.{suffix}"),
                values,
                &[("path", &format!("system.{suffix}"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── system.charge_step / system.discharge_step（csd/dsd 充放电步 raw →
    //    records/v1 新投影，已登记 report_version 11..36 输出；
    //    raw 层无版本门，本 gate 是投影边界）。每条 step
    //    一条 record：各自 tag raw 按 wire 序收集后整体反序（对齐
    //    postProcessSystem 整表反转 checkin_parse.go:1019-1030；wire 打印序
    //    与语义序相反），反序后位置 i 即 pb repeated 数组下标，semantic
    //    path 带下标（compare 重复键硬约束，与 power_use_item[i] 同先例）。
    //    values：time_msec/level 恒 Float（proto 槽位恒置语义——raw 无该
    //    键按 0.0，本批明确的补 0 例外，理由：pb 指针默认；与 P5/P6 缺失
    //    不补 0 不冲突，因彼处 proto 槽位 optional 未置）；time/level 为
    //    非数值 Str 的 step 跳过（对齐 BH 整行 error 不入 pb，反序索引
    //    位置保持不重排）；三枚举恒 Str（wire 已知 token 映射枚举名，
    //    未知/缺失 → 默认名 display_state=MIXED、power_save_mode=MIXED、
    //    idle_mode=NO_DATA）；entity 恒空串（system 级）、kind=Aggregate、
    //    semantic 仅 path。──
    if (11..=36).contains(&report_version) {
        for (tag, metric) in STEP_FAMILIES {
            let rows: Vec<&BTreeMap<String, RecordValue>> = step_rows
                .iter()
                .filter(|(t, _)| *t == tag)
                .map(|(_, v)| *v)
                .collect();
            for (i, values) in rows.iter().rev().enumerate() {
                // time/level 非数值 Str → 跳过该 step（索引位置保持，与 pb
                // 数组下标对齐；oracle 侧 NaN 等非有限值同位跳过）
                let time_msec = match values.get("time_msec") {
                    Some(RecordValue::Str(_)) => continue,
                    v => v.and_then(as_f64).unwrap_or(0.0),
                };
                let level = match values.get("level") {
                    Some(RecordValue::Str(_)) => continue,
                    v => v.and_then(as_f64).unwrap_or(0.0),
                };
                let mut out = BTreeMap::new();
                out.insert("time_msec".to_string(), RecordValue::Float(time_msec));
                out.insert("level".to_string(), RecordValue::Float(level));
                for (j, field) in STEP_ENUM_FIELDS.iter().enumerate() {
                    let name = match values.get(*field) {
                        Some(RecordValue::Str(token)) => {
                            step_enum_projection_name(j + 2, token).unwrap_or(STEP_ENUM_DEFAULTS[j])
                        }
                        _ => STEP_ENUM_DEFAULTS[j],
                    };
                    out.insert(field.to_string(), RecordValue::Str(name.to_string()));
                }
                records.push(build_projected(
                    ctx,
                    RecordKind::Aggregate,
                    "",
                    metric,
                    out,
                    &[("path", &format!("{metric}[{i}]"))],
                    time,
                    &scope_key,
                    Vec::new(),
                ));
            }
        }
    }

    // ── system.kernel_wakelock / system.wakeup_reason / app.sync /
    //    app.scheduled_job / app.wakeup_alarm（kwl/wr/wua/sy/jb name 键控
    //    五类 raw → records/v1 新投影，report_version 11..36；raw 层无
    //    版本门，本 gate 是唯一版本边界）。口径：
    //    · kwl：同名合并（time/count Float 累加、current/max Int 取最大，
    //      -1 哨兵原样保留），每 name 一条、    //      entity=kernel_wakelock|<name>、path=system.kernel_wakelock[<name>]；
    //    · wr：**不合并**（BH 每行 append），每行一条、wire append 序下标 i
    //      进 path（system.wakeup_reason[i]，不反序），values=name Str +
    //      time/count Float；
    //    · wua/sy/jb：同 (uid, scrub 后 name) 合并（sy/jb total_time_msec/
    //      count Float 累加、background_time_msec/background_count Int 累加；
    //      wua count Int 累加），entity=package|<display_name>|<uid>、
    //      path=app.<家族>[<name>]，每 (uid,name) 一条，名称写入 values.name；
    //    · 数值字段缺失/非数值跳过不补 0；无有效数值不输出
    //      （wr 例外：每行恒出 name）。──
    if (11..=36).contains(&report_version) {
        #[derive(Default)]
        struct KwlAcc {
            sums: BTreeMap<&'static str, f64>,
            maxes: BTreeMap<&'static str, i64>,
        }
        let mut kwl_acc: BTreeMap<String, KwlAcc> = BTreeMap::new();
        let mut kwl_order: Vec<String> = Vec::new();
        for values in &kwl_rows {
            let name = match values.get("name") {
                Some(RecordValue::Str(s)) => s.clone(),
                _ => continue,
            };
            if !kwl_acc.contains_key(&name) {
                kwl_order.push(name.clone());
            }
            let acc = kwl_acc.entry(name).or_default();
            for fname in KWL_SUM_FIELDS {
                if let Some(x) = values.get(fname).and_then(as_f64) {
                    *acc.sums.entry(fname).or_insert(0.0) += x;
                }
            }
            for fname in KWL_MAX_FIELDS {
                if let Some(x) = values.get(fname).and_then(val_int) {
                    acc.maxes
                        .entry(fname)
                        .and_modify(|m| *m = (*m).max(x))
                        .or_insert(x);
                }
            }
        }
        for name in &kwl_order {
            let acc = &kwl_acc[name];
            let mut out = BTreeMap::new();
            out.insert("name".to_string(), RecordValue::Str(name.clone()));
            for (fname, v) in &acc.sums {
                out.insert(fname.to_string(), RecordValue::Float(*v));
            }
            for (fname, v) in &acc.maxes {
                out.insert(fname.to_string(), RecordValue::Int(*v));
            }
            if out.is_empty() {
                continue;
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("kernel_wakelock|{name}"),
                KERNEL_WAKELOCK_METRIC,
                out,
                &[("path", &format!("{KERNEL_WAKELOCK_METRIC}[{name}]"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }

        for (i, values) in wr_rows.iter().enumerate() {
            let name = match values.get("name") {
                Some(RecordValue::Str(s)) => s.clone(),
                _ => continue,
            };
            let mut out = BTreeMap::new();
            out.insert("name".to_string(), RecordValue::Str(name));
            for fname in WAKEUP_REASON_NUMERIC_FIELDS {
                if let Some(x) = values.get(fname).and_then(as_f64) {
                    out.insert(fname.to_string(), RecordValue::Float(x));
                }
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                "",
                WAKEUP_REASON_METRIC,
                out,
                &[("path", &format!("{WAKEUP_REASON_METRIC}[{i}]"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }

        #[derive(Default)]
        struct KeyedAcc {
            floats: BTreeMap<&'static str, f64>,
            ints: BTreeMap<&'static str, i64>,
        }
        for (_, suffix) in APP_KEYED_FAMILIES {
            let float_fields: &[&str] = match suffix {
                "sync" | "scheduled_job" => &SYNC_JOB_SUM_FLOAT_FIELDS,
                _ => &NO_FIELDS,
            };
            let int_fields: &[&str] = match suffix {
                "sync" | "scheduled_job" => &SYNC_JOB_SUM_INT_FIELDS,
                _ => &WAKEUP_ALARM_SUM_INT_FIELDS,
            };
            let mut acc: BTreeMap<(i64, String), KeyedAcc> = BTreeMap::new();
            let mut order: Vec<(i64, String)> = Vec::new();
            for (kind, uid, values) in &app_keyed_rows {
                if *kind != suffix
                    || (*kind == "scheduled_job" && (35..=36).contains(&report_version))
                {
                    continue;
                }
                let name = match values.get("name") {
                    Some(RecordValue::Str(s)) => s.clone(),
                    _ => continue,
                };
                let key = (*uid, name);
                if !acc.contains_key(&key) {
                    order.push(key.clone());
                }
                let a = acc.entry(key).or_default();
                for fname in float_fields {
                    if let Some(x) = values.get(*fname).and_then(as_f64) {
                        *a.floats.entry(fname).or_insert(0.0) += x;
                    }
                }
                for fname in int_fields {
                    if let Some(x) = values.get(*fname).and_then(val_int) {
                        *a.ints.entry(fname).or_insert(0) += x;
                    }
                }
            }
            let metric = format!("app.{suffix}");
            for (uid, name) in order {
                let a = &acc[&(uid, name.clone())];
                let mut out = BTreeMap::new();
                out.insert("name".to_string(), RecordValue::Str(name.clone()));
                for (fname, v) in &a.floats {
                    out.insert(fname.to_string(), RecordValue::Float(*v));
                }
                for (fname, v) in &a.ints {
                    out.insert(fname.to_string(), RecordValue::Int(*v));
                }
                if out.is_empty() {
                    continue;
                }
                let pkg = app_display_name_of(ctx, uid, uid_children.get(&uid));
                records.push(build_projected(
                    ctx,
                    RecordKind::Aggregate,
                    &format!("package|{pkg}|{uid}"),
                    &metric,
                    out,
                    &[("path", &format!("app.{suffix}[{name}]"))],
                    time,
                    &scope_key,
                    Vec::new(),
                ));
            }
        }
    }

    // ── app.scheduled_job（jb raw → records/v1 加性现代窗，P70，仅
    //    report_version 35..=36〔android-12 :4428-4442＋android-13
    //    :4790-4803 同布局确证〕；11..21 仍由上方冻结 keyed 车道输出，两门
    //    互斥）。语义＝冻结 jb 口径镜像：同 (uid, scrub 后 name) 跨行合并，
    //    total_time_msec/count Float 累加、background_time_msec/
    //    background_count 逐字段 val_int 向零截断后 i64 累加；缺失/非数值
    //    跳过不补 0（0 值保留）；-1 哨兵（AOSP :4435-4437 bgTimer null 直写）
    //    忠实累加不解释不丢弃；无有效值不输出；每 (uid,name) 最多一条。
    //    entity=package|<display_name>|<uid>（uid_children 派生）、
    //    path=app.scheduled_job[<name>]、kind Aggregate。──
    if (35..=36).contains(&report_version) {
        #[derive(Default)]
        struct JbAcc {
            floats: BTreeMap<&'static str, f64>,
            ints: BTreeMap<&'static str, i64>,
        }
        let mut jb_acc: BTreeMap<(i64, String), JbAcc> = BTreeMap::new();
        let mut jb_order: Vec<(i64, String)> = Vec::new();
        for (kind, uid, values) in &app_keyed_rows {
            if *kind != "scheduled_job" {
                continue;
            }
            let name = match values.get("name") {
                Some(RecordValue::Str(s)) => s.clone(),
                _ => continue,
            };
            let key = (*uid, name);
            if !jb_acc.contains_key(&key) {
                jb_order.push(key.clone());
            }
            let a = jb_acc.entry(key).or_default();
            for fname in SYNC_JOB_SUM_FLOAT_FIELDS {
                if let Some(x) = values.get(fname).and_then(as_f64) {
                    *a.floats.entry(fname).or_insert(0.0) += x;
                }
            }
            for fname in SYNC_JOB_SUM_INT_FIELDS {
                if let Some(x) = values.get(fname).and_then(val_int) {
                    *a.ints.entry(fname).or_insert(0) += x;
                }
            }
        }
        for (uid, name) in jb_order {
            let a = &jb_acc[&(uid, name.clone())];
            let mut out = BTreeMap::new();
            out.insert("name".to_string(), RecordValue::Str(name.clone()));
            for (fname, v) in &a.floats {
                out.insert(fname.to_string(), RecordValue::Float(*v));
            }
            for (fname, v) in &a.ints {
                out.insert(fname.to_string(), RecordValue::Int(*v));
            }
            if out.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, uid, uid_children.get(&uid));
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                "app.scheduled_job",
                out,
                &[("path", &format!("app.scheduled_job[{name}]"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── app.user_activity.*（count 经 _as_int 截断；语义 activity 名：枚举名大写 / act<j> 回退）──
    let mut ua_uids: Vec<&i64> = ua_acc.keys().collect();
    ua_uids.sort();
    for uid in ua_uids {
        let counts = &ua_acc[uid];
        let invalid = ua_invalid.get(uid);
        let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
        let entity = format!("package|{pkg}|{uid}");
        for (j, c) in counts.iter().enumerate() {
            // 该位出现过非数值计数 → 整位跳过（不产出 count=0 之类的伪造值）；
            // 其余位保持原索引 j（语义 path/activity 编号不被重排）
            if invalid.is_some_and(|s| s.contains(&j)) {
                continue;
            }
            let name = user_activity_name(j);
            let activity = match j {
                0 => "OTHER",
                1 => "BUTTON",
                2 => "TOUCH",
                3 => "ACCESSIBILITY",
                _ => name.as_str(),
            };
            let mut values = BTreeMap::new();
            values.insert("count".to_string(), RecordValue::Int(trunc_i64(*c)));
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &entity,
                &format!("app.user_activity.{name}"),
                values,
                &[
                    ("path", &format!("app[{pkg}].user_activity[{j}]")),
                    ("activity", activity),
                ],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── app.state_time / app.wakelock（records/v1 投影，report_version 11..36；
    //    现代字段按已登记布局投影，pre-v23 默认字段保持不变）──
    if (11..=36).contains(&report_version) {
        // app.state_time：同 uid 多行累加；float 字段输出 Float、int 字段输出 Int。
        // 只消费实际数值字段（Missing/非数值跳过，不补 0）。
        struct StAcc {
            floats: BTreeMap<String, f64>,
            ints: BTreeMap<String, i64>,
        }
        let mut st_acc: BTreeMap<i64, StAcc> = BTreeMap::new();
        for (uid, values) in &st_rows {
            let acc = st_acc.entry(*uid).or_insert_with(|| StAcc {
                floats: BTreeMap::new(),
                ints: BTreeMap::new(),
            });
            for (fname, v) in values.iter() {
                if ST_FLOAT_FIELDS.contains(&fname.as_str()) {
                    if let Some(x) = as_f64(v) {
                        *acc.floats.entry(fname.clone()).or_insert(0.0) += x;
                    }
                } else if ST_INT_FIELDS.contains(&fname.as_str()) {
                    if let Some(x) = val_int(v) {
                        *acc.ints.entry(fname.clone()).or_insert(0) += x;
                    }
                }
            }
        }
        for (uid, acc) in &st_acc {
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            for (fname, v) in &acc.floats {
                values.insert(fname.clone(), RecordValue::Float(*v));
            }
            for (fname, v) in &acc.ints {
                values.insert(fname.clone(), RecordValue::Int(*v));
            }
            if values.is_empty() {
                continue;
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                "app.state_time",
                values,
                &[("path", &format!("app[{pkg}].state_time"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }

        // app.wakelock：聚合键 uid+name（不同 name/uid 不合并）；time/count 累加
        // 输出 Float、current/max 取最大输出 Int、total 首行初值（含 -1）后仅
        // 非 -1 新值累加输出 Int。锁名同时写入 values.name 与语义字段。
        struct WlAcc {
            sums: BTreeMap<String, f64>,
            maxes: BTreeMap<String, i64>,
            totals: BTreeMap<String, i64>,
        }
        let mut wl_acc: BTreeMap<(i64, String), WlAcc> = BTreeMap::new();
        for (uid, name, values) in &wl_rows {
            let acc = wl_acc.entry((*uid, name.clone())).or_insert_with(|| WlAcc {
                sums: BTreeMap::new(),
                maxes: BTreeMap::new(),
                totals: BTreeMap::new(),
            });
            for (fname, v) in values.iter() {
                if fname == "name" {
                    continue;
                }
                let kind = match WL_FIELDS.iter().find(|(f, _)| f == fname) {
                    Some((_, k)) => *k,
                    None => continue,
                };
                match kind {
                    WlAgg::Sum => {
                        if let Some(x) = as_f64(v) {
                            *acc.sums.entry(fname.clone()).or_insert(0.0) += x;
                        }
                    }
                    WlAgg::Max => {
                        if let Some(x) = val_int(v) {
                            acc.maxes
                                .entry(fname.clone())
                                .and_modify(|m| *m = (*m).max(x))
                                .or_insert(x);
                        }
                    }
                    WlAgg::Total => {
                        if let Some(x) = val_int(v) {
                            match acc.totals.get_mut(fname) {
                                // 首行（含 -1）定初值；后续仅新值 != -1 累加
                                // （首个 -1 后接正数 → 正数-1，与旧 BH 一致）
                                Some(t) => {
                                    if x != -1 {
                                        *t += x;
                                    }
                                }
                                None => {
                                    acc.totals.insert(fname.clone(), x);
                                }
                            }
                        }
                    }
                }
            }
        }
        let wl_registered = wl_registered_fields(report_version);
        for ((uid, name), acc) in &wl_acc {
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            values.insert("name".to_string(), RecordValue::Str(name.clone()));
            for (fname, v) in &acc.sums {
                values.insert(fname.clone(), RecordValue::Float(*v));
            }
            for (fname, v) in &acc.maxes {
                values.insert(fname.clone(), RecordValue::Int(*v));
            }
            for (fname, v) in &acc.totals {
                values.insert(fname.clone(), RecordValue::Int(*v));
            }
            // 版本未登记字段 → 投影默认 Int(0)（proto 指针兼容默认，非 raw 补值）；
            // 版本已登记但未见有效值的字段保持缺失（上方循环只收有效值，不补 0）
            for (fname, _) in WL_FIELDS {
                if fname.starts_with("background_partial_") && report_version < 23 {
                    continue;
                }
                if !wl_registered.contains(fname) {
                    values.insert(fname.to_string(), RecordValue::Int(0));
                }
            }
            if values.is_empty() {
                continue;
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}|{name}"),
                "app.wakelock",
                values,
                &[
                    ("path", &format!("app[{pkg}].wakelock[{name}]")),
                    ("name", name),
                ],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    if (11..=36).contains(&report_version) {
        const PROCESS_FIELDS: [&str; 6] = [
            "user_time_msec",
            "system_time_msec",
            "foreground_time_msec",
            "starts",
            "anrs",
            "crashes",
        ];
        let mut process_acc: BTreeMap<(i64, String), BTreeMap<&'static str, f64>> = BTreeMap::new();
        for (uid, values) in &process_rows {
            let name = match values.get("name") {
                Some(RecordValue::Str(name)) if !name.is_empty() => name.clone(),
                _ => continue,
            };
            let acc = process_acc.entry((*uid, name)).or_default();
            for field in PROCESS_FIELDS {
                if let Some(value) = values.get(field).and_then(as_f64) {
                    *acc.entry(field).or_insert(0.0) += value;
                }
            }
        }
        for ((uid, name), sums) in process_acc {
            if sums.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, uid, uid_children.get(&uid));
            let mut values = BTreeMap::new();
            values.insert("name".to_string(), RecordValue::Str(name.clone()));
            for (field, value) in sums {
                values.insert(field.to_string(), RecordValue::Float(value));
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                // P2-5a：entity 追加进程名，与 values.name 同源（非空已守卫），
                // 使同 (pkg,uid) 下多进程各自独立成键（对齐 app.wakelock 口径）。
                &format!("package|{pkg}|{uid}|{name}"),
                "app.process_cpu",
                values,
                &[
                    ("path", &format!("app[{pkg}].process[{name}]")),
                    ("name", &name),
                ],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── app.foreground/app.vibrator/app.flashlight/app.camera/app.video/app.audio
    //    （fg/vib/fla/cam/vid/aud raw → records/v1 投影，report_version
    //    11..36。按 (uid,类别) 分组跨行
    //    累加（wire 行序无关）：total_time_msec/count 逐字段求和，proto 两字段
    //    均 float → 两值均输出 Float（count 不输出 Int）；只消费数值字段，
    //    缺失/非数值跳过不补 0，无有效值不输出；每 uid 每类最多一条。
    //    entity=package|<display_name>|<uid>、semantic 仅 path；display_name
    //    沿用 app.state_time 的 uid_children 派生。──
    if (11..=36).contains(&report_version) {
        let mut simple_acc: BTreeMap<(i64, &'static str), BTreeMap<String, f64>> = BTreeMap::new();
        for (uid, suffix, values) in &simple_rows {
            let acc = simple_acc.entry((*uid, *suffix)).or_default();
            for fname in APP_SIMPLE_COUNTER_VALUE_FIELDS {
                if let Some(x) = values.get(fname).and_then(as_f64) {
                    *acc.entry(fname.to_string()).or_insert(0.0) += x;
                }
            }
        }
        for ((uid, suffix), sums) in &simple_acc {
            if sums.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            for (fname, x) in sums {
                values.insert(fname.clone(), RecordValue::Float(*x));
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                &format!("app.{suffix}"),
                values,
                &[("path", &format!("app[{pkg}].{suffix}"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── app.cpu（cpu raw → records/v1 投影，report_version 11..36；
    //    按 uid 分组跨行累加（wire 行序
    //    无关）：user_time_ms/system_time_ms/power_ma_ms 逐字段求和，proto 三
    //    字段均 float → 三值均输出 Float；只消费数值字段，缺失/非数值跳过
    //    不补 0（0 值保留），无有效值不输出；每 uid 最多一条。
    //    entity=package|<display_name>|<uid>、semantic 仅 path；display_name
    //    沿用 app.state_time 的 uid_children 派生。power_ma_ms 原样投影
    //    （毫安·毫秒），不做 mAh 派生（per-app 耗电派生属后续批）。──
    if (11..=36).contains(&report_version) {
        let mut cpu_acc: BTreeMap<i64, BTreeMap<String, f64>> = BTreeMap::new();
        for (uid, values) in &cpu_rows {
            let acc = cpu_acc.entry(*uid).or_default();
            for fname in APP_CPU_VALUE_FIELDS {
                if let Some(x) = values.get(fname).and_then(as_f64) {
                    *acc.entry(fname.to_string()).or_insert(0.0) += x;
                }
            }
        }
        for (uid, sums) in &cpu_acc {
            if sums.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            for (fname, x) in sums {
                values.insert(fname.clone(), RecordValue::Float(*x));
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                "app.cpu",
                values,
                &[("path", &format!("app[{pkg}].cpu"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── app.aggregated_wakelock（awl raw → records/v1 新投影，P67，仅
    //    report_version 35..=36〔Android 12+ 基线；android-12 :337/:4366＋
    //    android-13 :344/:4720-4727 tag 确证，14 M3 确证，15/16 常量连续性
    //    推定登记〕；v11..21 冻结车道即使有 raw 也不输出）。按 uid 分组跨行
    //    累加（wire 行序无关）：total_time_msec/bg_time_msec 逐字段 val_int
    //    向零截断后 i64 求和（controller 先例；wire 整数→Int 精确）；缺失/
    //    非数值跳过不补 0（0 值保留），无有效值不输出；每 uid 最多一条。
    //    entity=package|<display_name>|<uid>、semantic 仅 path；display_name
    //    沿用 app.state_time 的 uid_children 派生。语义＝since reset 不论
    //    which（AOSP :4722），聚合非逐 wakelock（registry 自描述）。──
    if (35..=36).contains(&report_version) {
        let mut awl_acc: BTreeMap<i64, BTreeMap<String, i64>> = BTreeMap::new();
        for (uid, values) in &awl_rows {
            let acc = awl_acc.entry(*uid).or_default();
            for fname in APP_AWL_VALUE_FIELDS {
                if let Some(x) = values.get(fname).and_then(val_int) {
                    *acc.entry(fname.to_string()).or_insert(0) += x;
                }
            }
        }
        for (uid, sums) in &awl_acc {
            if sums.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            for (fname, x) in sums {
                values.insert(fname.clone(), RecordValue::Int(*x));
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                "app.aggregated_wakelock",
                values,
                &[("path", &format!("app[{pkg}].aggregated_wakelock"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── app.cpu_freq_time（ctf raw → records/v1 新投影，P68，M3 次切；仅
    //    report_version 35..=36〔Android 12+ 基线；android-12 :313/:4527-4573＋
    //    android-13 :320/:4888-4933 tag 确证，14 lineage-21 特征化确证，15/16
    //    常量连续性推定登记〕；v11..21 冻结车道即使有 raw 也不输出）。仅消费
    //    type=="A" 行（ALL 主面，proto Cpu.ByFrequency；procState 分解行
    //    T/FS/F/B/TS/HW/C raw-only，消费属后续批）。按 uid 分组跨行累加：
    //    频率索引集一致性守卫（controller 先例：键存在性集合逐行比对，不一致
    //    → 该 uid 整组不输出，不部分合并）；逐键 val_int 向零截断 i64 求和；
    //    缺失/非数值跳过不补 0（0 值保留）；无有效值不输出；每 uid 最多一条。
    //    values Int：total_time_msec_<i>/screen_off_time_msec_<i>＋freq_count
    //    （守卫一致的 N）。entity=package|<display_name>|<uid>、semantic 仅
    //    path。语义＝since reset（checkin 仅 STATS_SINCE_CHARGED，android-13
    //    :4279-4284）。频率索引键与 gcf kHz 表独立车道，消费方经
    //    system.cpu_freq_table 联接（投影不做 kHz 联接）。──
    if (35..=36).contains(&report_version) {
        struct CtfAcc {
            /// 字段 → 行级 val_int 后的整数累加和
            sums: BTreeMap<String, i64>,
            /// 组内首行的频率索引集合（后续行逐行比对）
            freq_indices: Option<BTreeSet<u64>>,
            /// 任一行索引集合与首行不一致 → 整组不输出
            freq_mismatch: bool,
            /// 守卫一致的 freqCount（wire 值）
            freq_count: i64,
        }
        let mut ctf_acc: BTreeMap<i64, CtfAcc> = BTreeMap::new();
        for (uid, values) in &ctf_rows {
            // 仅 type A 行入投影（Str 精确匹配；procState 行 raw-only）
            if values.get("type") != Some(&RecordValue::Str("A".to_string())) {
                continue;
            }
            let acc = ctf_acc.entry(*uid).or_insert_with(|| CtfAcc {
                sums: BTreeMap::new(),
                freq_indices: None,
                freq_mismatch: false,
                freq_count: 0,
            });
            // 索引集合按行内 total/screen_off 键存在性判定（值缺失/非数值
            // 不改变集合，只跳过累加；raw 短行缺失键以 Missing 占位仍在集合）
            let indices: BTreeSet<u64> =
                values.keys().filter_map(|k| ctf_freq_index_of(k)).collect();
            if let Some(prev) = &acc.freq_indices {
                if *prev != indices {
                    // 该 uid 整组不输出（保守无输出边界，不部分合并）
                    acc.freq_mismatch = true;
                }
            } else {
                acc.freq_indices = Some(indices);
            }
            if let Some(n) = values.get("freq_count").and_then(val_int) {
                acc.freq_count = n;
            }
            for (k, v) in values.iter() {
                if ctf_freq_index_of(k).is_some() {
                    if let Some(x) = val_int(v) {
                        *acc.sums.entry(k.clone()).or_insert(0) += x;
                    }
                }
            }
        }
        for (uid, acc) in &ctf_acc {
            if acc.freq_mismatch || acc.sums.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            for (k, x) in &acc.sums {
                values.insert(k.clone(), RecordValue::Int(*x));
            }
            values.insert("freq_count".to_string(), RecordValue::Int(acc.freq_count));
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                "app.cpu_freq_time",
                values,
                &[("path", &format!("app[{pkg}].cpu_freq_time"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── system.cpu_freq_table（gcf raw → records/v1 新投影，P68；仅
    //    report_version 35..=36；取最后一条 raw gcf〔替换语义，system
    //    controller 先例；单行类别，uid 恒 0〕）。values Int：freq_khz_<i>
    //    （val_int 向零截断；缺失/非数值跳过不补 0）＋freq_count（输出频率
    //    键数）；无有效值不输出；entity 恒空串（system 级，行 uid 不参与实体
    //    归属）；semantic 仅 path=system.global_cpu_freq_table。kHz 表与 ctf
    //    频率索引独立车道（索引键），消费方经本面联接。──
    if (35..=36).contains(&report_version) {
        if let Some(raw) = gcf_last {
            let mut values = BTreeMap::new();
            for (k, v) in raw.iter() {
                if k.starts_with("freq_khz_") {
                    if let Some(x) = val_int(v) {
                        values.insert(k.clone(), RecordValue::Int(x));
                    }
                }
            }
            if !values.is_empty() {
                let n = values.len() as i64;
                values.insert("freq_count".to_string(), RecordValue::Int(n));
                records.push(build_projected(
                    ctx,
                    RecordKind::Aggregate,
                    "",
                    "system.cpu_freq_table",
                    values,
                    &[("path", "system.global_cpu_freq_table")],
                    time,
                    &scope_key,
                    Vec::new(),
                ));
            }
        }
    }

    // ── app.job_completion（jbc raw → records/v1 新投影，P69，M3 收官切；仅
    //    report_version 35..=36〔Android 12+ 基线；android-12 :340/:4444-4458＋
    //    android-13 :347/:4805-4819 tag 确证，14 lineage-21 K=14 确证，cheetah
    //    17DP K=16 观测，15/16 连续性推定登记〕；v11..21 冻结车道即使有 raw 也
    //    不输出）。按 (uid,name) 分组跨行累加（keyed 族先例）：stop_reason_count_<i>
    //    索引集一致性守卫（ctf 先例：键存在性集合逐行比对，不一致→该 (uid,name)
    //    整组不输出，不部分合并）；逐键 val_int 向零截断 i64 求和；缺失/非数值
    //    跳过不补 0（0 值保留）；无有效值不输出；每 (uid,name) 最多一条。
    //    values Int stop_reason_count_<i>（K 跨版不同 11/12/14/16 观测，索引键
    //    解释依赖版本码表，registry 登记；不产衍生计数键——wire 无 count 列）。
    //    entity=package|<display_name>|<uid>（uid_children 派生，不解析 job 名
    //    package）；semantic path=app.job_completion[<name>]（name 原样，keyed
    //    族 path[name] 先例；semantic 参与 record_id→同 uid 多 job 身份唯一）。──
    if (35..=36).contains(&report_version) {
        struct JbcAcc {
            /// 字段 → 行级 val_int 后的整数累加和
            sums: BTreeMap<String, i64>,
            /// 组内首行的计数索引集合（后续行逐行比对）
            indices: Option<BTreeSet<u64>>,
            /// 任一行索引集合与首行不一致 → 整组不输出
            mismatch: bool,
        }
        let mut jbc_acc: BTreeMap<(i64, String), JbcAcc> = BTreeMap::new();
        for (uid, values) in &jbc_rows {
            let name = match values.get("name") {
                Some(RecordValue::Str(s)) if !s.is_empty() => s.clone(),
                _ => continue,
            };
            let acc = jbc_acc.entry((*uid, name)).or_insert_with(|| JbcAcc {
                sums: BTreeMap::new(),
                indices: None,
                mismatch: false,
            });
            // 索引集合按行内 stop_reason_count_<i> 键存在性判定（值缺失/非
            // 数值不改变集合，只跳过累加）
            let indices: BTreeSet<u64> = values
                .keys()
                .filter_map(|k| jbc_count_index_of(k))
                .collect();
            if let Some(prev) = &acc.indices {
                if *prev != indices {
                    acc.mismatch = true;
                }
            } else {
                acc.indices = Some(indices);
            }
            for (k, v) in values.iter() {
                if jbc_count_index_of(k).is_some() {
                    if let Some(x) = val_int(v) {
                        *acc.sums.entry(k.clone()).or_insert(0) += x;
                    }
                }
            }
        }
        for ((uid, name), acc) in &jbc_acc {
            if acc.mismatch || acc.sums.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            for (k, x) in &acc.sums {
                values.insert(k.clone(), RecordValue::Int(*x));
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                "app.job_completion",
                values,
                &[("path", &format!("app.job_completion[{name}]"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── app.foreground_service（fgs raw → records/v1 新投影，P69；仅
    //    report_version 35..=36〔android-12 :324/:4505-4506＋android-13
    //    :331/:4866-4867 dumpTimer 确证，14 lineage-21 确证，15/16 连续性推定〕；
    //    v11..21 冻结车道即使有 raw 也不输出）。按 uid 分组跨行累加（awl 先例）：
    //    total_time_msec/count 逐字段 val_int 向零截断 i64 求和（新车道无冻结
    //    proto float 约束→Int 非 Float）；缺失/非数值跳过不补 0（0 值保留），
    //    无有效值不输出；每 uid 最多一条。entity=package|<display_name>|<uid>、
    //    semantic 仅 path=app[<pkg>].foreground_service。与 st 类别
    //    foreground_service_time_msec（procState 分解）不同源，registry 区分。──
    if (35..=36).contains(&report_version) {
        let mut fgs_acc: BTreeMap<i64, BTreeMap<String, i64>> = BTreeMap::new();
        for (uid, values) in &fgs_rows {
            let acc = fgs_acc.entry(*uid).or_default();
            for fname in APP_FGS_VALUE_FIELDS {
                if let Some(x) = values.get(fname).and_then(val_int) {
                    *acc.entry(fname.to_string()).or_insert(0) += x;
                }
            }
        }
        for (uid, sums) in &fgs_acc {
            if sums.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            for (fname, x) in sums {
                values.insert(fname.clone(), RecordValue::Int(*x));
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                "app.foreground_service",
                values,
                &[("path", &format!("app[{pkg}].foreground_service"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── system.wifi_multicast（wmct raw → records/v1 新投影，P69；仅
    //    report_version 35..=36；取最后一条 raw wmct〔替换语义，gcf/system
    //    controller 先例；单行类别，uid 恒 0〕）。values Int：total_time_msec/
    //    count（val_int 向零截断；缺失/非数值跳过不补 0；0 值保留——Mi10 wire
    //    0,0 有效）；无有效值不输出；entity 恒空串（system 级，行 uid 不参与
    //    实体归属）；semantic 仅 path=system.wifi_multicast_total。──
    if (35..=36).contains(&report_version) {
        if let Some(raw) = wmct_last {
            let mut values = BTreeMap::new();
            for fname in ["total_time_msec", "count"] {
                if let Some(x) = raw.get(fname).and_then(val_int) {
                    values.insert(fname.to_string(), RecordValue::Int(x));
                }
            }
            if !values.is_empty() {
                records.push(build_projected(
                    ctx,
                    RecordKind::Aggregate,
                    "",
                    "system.wifi_multicast",
                    values,
                    &[("path", "system.wifi_multicast_total")],
                    time,
                    &scope_key,
                    Vec::new(),
                ));
            }
        }
    }

    // ── app.bluetooth_controller/app.modem_controller/app.wifi_controller
    //    （ble/mcd/wfcd raw → records/v1 新投影，report_version 11..36）：
    //    按 (uid,类别) 分组跨行累加：每行 idle/rx/power/monitored_rail_charge_
    //    consumed_mah 与各 tx_<level> 先 val_int 向零截断再累加（1.9+2.5→3
    //    非 4），全值 Int；rail 与普通标量一样求和、不累进 tx；缺失/非数值
    //    跳过不补 0，无有效值不输出。每行 tx level 集合（tx_<i>_time_msec 键
    //    存在性）必须逐行一致，否则该 (uid,类别) 整组不输出——保守无输出
    //    边界，不宣称复刻 Go 整链报错，不做部分合并。wfcd 不额外生成
    //    app.wifi；gmcd/gwfcd 等其余 controller 不进本投影。──
    if (11..=36).contains(&report_version) {
        struct CtlAcc {
            /// 字段 → 行级 val_int 后的整数累加和
            sums: BTreeMap<String, i64>,
            /// 组内首个行的 tx level 集合（后续行逐行比对）
            tx_levels: Option<BTreeSet<u64>>,
            /// 任一行 tx level 集合与首行不一致 → 整组不输出
            tx_mismatch: bool,
        }
        let mut ctl_acc: BTreeMap<(i64, &'static str), CtlAcc> = BTreeMap::new();
        for (uid, suffix, values) in &ctl_rows {
            let acc = ctl_acc.entry((*uid, *suffix)).or_insert_with(|| CtlAcc {
                sums: BTreeMap::new(),
                tx_levels: None,
                tx_mismatch: false,
            });
            // tx level 集合按行内 tx_<i>_time_msec 键存在性判定（值缺失/非
            // 数值不改变集合，只跳过累加）
            let levels: BTreeSet<u64> = values.keys().filter_map(|k| tx_level_of(k)).collect();
            if let Some(prev) = &acc.tx_levels {
                if *prev != levels {
                    // 该 (uid,类别) 整组不输出（保守无输出边界，不宣称复刻
                    // Go 整链报错；不得部分合并）
                    acc.tx_mismatch = true;
                }
            } else {
                acc.tx_levels = Some(levels);
            }
            for name in [
                "idle_time_msec",
                "rx_time_msec",
                "power_mah",
                "monitored_rail_charge_consumed_mah",
            ] {
                // 每行先 val_int（向零截断）再累加：1.9+2.5→3 非 4；
                // rail 与普通标量一样求和（tx 由下方独立循环累加，不混入）
                if let Some(x) = values.get(name).and_then(val_int) {
                    *acc.sums.entry(name.to_string()).or_insert(0) += x;
                }
            }
            for (k, v) in values.iter() {
                if tx_level_of(k).is_some() {
                    if let Some(x) = val_int(v) {
                        *acc.sums.entry(k.clone()).or_insert(0) += x;
                    }
                }
            }
        }
        for ((uid, suffix), acc) in &ctl_acc {
            if acc.tx_mismatch {
                continue;
            }
            if acc.sums.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, *uid, uid_children.get(uid));
            let mut values = BTreeMap::new();
            for (name, x) in &acc.sums {
                values.insert(name.clone(), RecordValue::Int(*x));
            }
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                &format!("app.{suffix}"),
                values,
                &[("path", &format!("app[{pkg}].{suffix}"))],
                time,
                &scope_key,
                Vec::new(),
            ));
        }
    }

    // ── app.network / system.global_network（nt／gn 网络流量两类 raw →
    //    records/v1 新投影，report_version 11..36；raw 层无版本门，本 gate
    //    是唯一版本边界）。口径：
    //    · nt：同 uid 多行仅数值字段累加（BH parseAppNetwork accumulate：
    //      float32 槽位相加、int64/int32 槽位相加），每 uid 一条、输出序为
    //      uid 首次出现序；f32 槽位恒 Float、i64/i32 槽位恒 Int；缺失/非数值
    //      跳过不补 0，无有效数值不输出该 uid；entity=package|<display_name>|
    //      <uid>、path=app.network（无 name 后缀）；
    //    · gn：单例一条（raw 层已忽略第二条 gn 行），entity 空串、
    //      path=system.global_network；f32 槽位恒 Float、i64 槽位恒 Int。
    //    nt 的 usec→msec 换算已在 raw 层完成（先换算后累加，对齐 Go）。──
    if (11..=36).contains(&report_version) {
        struct NetworkAcc {
            floats: BTreeMap<&'static str, f64>,
            ints: BTreeMap<&'static str, i64>,
        }
        let mut nt_acc: BTreeMap<i64, NetworkAcc> = BTreeMap::new();
        let mut nt_order: Vec<i64> = Vec::new();
        for (uid, values) in &nt_rows {
            if !nt_acc.contains_key(uid) {
                nt_order.push(*uid);
            }
            let acc = nt_acc.entry(*uid).or_insert_with(|| NetworkAcc {
                floats: BTreeMap::new(),
                ints: BTreeMap::new(),
            });
            for fname in APP_NETWORK_FLOAT_FIELDS {
                if let Some(x) = values.get(fname).and_then(as_f64) {
                    *acc.floats.entry(fname).or_insert(0.0) += x;
                }
            }
            for fname in APP_NETWORK_INT_FIELDS {
                if let Some(x) = values.get(fname).and_then(val_int) {
                    *acc.ints.entry(fname).or_insert(0) += x;
                }
            }
        }
        for uid in nt_order {
            let acc = &nt_acc[&uid];
            let mut values = BTreeMap::new();
            for (fname, v) in &acc.floats {
                values.insert(fname.to_string(), RecordValue::Float(*v));
            }
            for (fname, v) in &acc.ints {
                values.insert(fname.to_string(), RecordValue::Int(*v));
            }
            if values.is_empty() {
                continue;
            }
            let pkg = app_display_name_of(ctx, uid, uid_children.get(&uid));
            records.push(build_projected(
                ctx,
                RecordKind::Aggregate,
                &format!("package|{pkg}|{uid}"),
                APP_NETWORK_METRIC,
                values,
                &[("path", APP_NETWORK_METRIC)],
                time,
                &scope_key,
                Vec::new(),
            ));
        }

        if let Some(raw) = gn {
            let mut values = BTreeMap::new();
            for fname in GLOBAL_NETWORK_FLOAT_FIELDS {
                if let Some(x) = raw.get(fname).and_then(as_f64) {
                    values.insert(fname.to_string(), RecordValue::Float(x));
                }
            }
            for fname in GLOBAL_NETWORK_INT_FIELDS {
                if let Some(x) = raw.get(fname).and_then(val_int) {
                    values.insert(fname.to_string(), RecordValue::Int(x));
                }
            }
            if !values.is_empty() {
                records.push(build_projected(
                    ctx,
                    RecordKind::Aggregate,
                    "",
                    GLOBAL_NETWORK_METRIC,
                    values,
                    &[("path", GLOBAL_NETWORK_METRIC)],
                    time,
                    &scope_key,
                    Vec::new(),
                ));
            }
        }
    }

    records
}

/// 类别级 raw/投影观测计数。聚合适配多行到一条记录，因此发射数不是逐行保留数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProjectionCoverage {
    pub raw_count: u64,
    pub emitted_count: u64,
}

fn projected_metric_matches(category: &str, metric: &str) -> bool {
    match category {
        "bt" => metric == "battery.time",
        "dc" => metric == "battery.discharge",
        "pws" => metric == "power.summary",
        "pwi" => metric.starts_with("power.use."),
        "ua" => metric.starts_with("app.user_activity."),
        "st" => metric == "app.state_time",
        "wl" => metric == "app.wakelock",
        "pr" => metric == "app.process_cpu",
        "gble" => metric == "system.bluetooth_controller",
        "gmcd" => metric == "system.modem_controller",
        "gwfcd" => metric == "system.wifi_controller",
        "ble" => metric == "app.bluetooth_controller",
        "mcd" => metric == "app.modem_controller",
        "wfcd" => metric == "app.wifi_controller",
        "fg" => metric == "app.foreground",
        "vib" => metric == "app.vibrator",
        "fla" => metric == "app.flashlight",
        "cam" => metric == "app.camera",
        "vid" => metric == "app.video",
        "aud" => metric == "app.audio",
        "cpu" => metric == "app.cpu",
        "awl" => metric == "app.aggregated_wakelock",
        "ctf" => metric == "app.cpu_freq_time",
        "gcf" => metric == "system.cpu_freq_table",
        "jbc" => metric == "app.job_completion",
        "fgs" => metric == "app.foreground_service",
        "wmct" => metric == "system.wifi_multicast",
        "csd" => metric == "system.charge_step",
        "dsd" => metric == "system.discharge_step",
        "kwl" => metric == "system.kernel_wakelock",
        "wr" => metric == "system.wakeup_reason",
        "wua" => metric == "app.wakeup_alarm",
        "sy" => metric == "app.sync",
        "jb" => metric == "app.scheduled_job",
        "nt" => metric == "app.network",
        "gn" => metric == "system.global_network",
        "sgt" | "sgc" => metric == "system.signal_strength",
        "wsgt" | "wsgc" => metric == "system.wifi_signal_strength",
        "bst" | "bsc" => metric == "system.bluetooth_state",
        "dct" | "dcc" => metric == "system.data_connection",
        "wst" | "wsc" => metric == "system.wifi_state",
        "wsst" | "wssc" => metric == "system.wifi_supplicant_state",
        _ => false,
    }
}

/// 按 raw 类别统计实际投影发射；未知/未登记 raw 类别不会凭空出现在报告中。
pub fn projection_coverage(
    parsed: &CheckinParseOutput,
    projected: &[StandardRecord],
) -> BTreeMap<String, ProjectionCoverage> {
    let mut out: BTreeMap<String, ProjectionCoverage> = BTreeMap::new();
    for rec in &parsed.records {
        let Some(category) = rec.order_key.metric_name.strip_prefix("checkin.") else {
            continue;
        };
        if matches!(category, "vers" | "uid") {
            continue;
        }
        out.entry(category.to_string()).or_default().raw_count += 1;
    }
    for (category, coverage) in out.iter_mut() {
        coverage.emitted_count = projected
            .iter()
            .filter(|rec| projected_metric_matches(category, &rec.order_key.metric_name))
            .count() as u64;
    }
    out
}

/// P71 job-pairs 独立投影摘要（stderr 结构化摘要消费；records 仅 app.job_pair）。
pub struct JobPairProjection {
    pub records: Vec<StandardRecord>,
    /// scheduled 与 completion 双侧有效的键数。
    pub paired: usize,
    /// scheduled 有效、completion 缺席（含整侧无效丢弃）的键数。
    pub scheduled_only: usize,
    /// 仅 completion 有效的键数。
    pub completion_only: usize,
    /// 双侧皆无、仅存无效 completion 审计的键数。
    pub invalid_only: usize,
    /// completion_merged=true 的键数（多 valid raw 名合并）。
    pub merged_groups: usize,
    /// dropped_count>0 的 canonical completion 组数。
    pub dropped_completion_groups: usize,
    pub per_metric: BTreeMap<String, usize>,
    /// P74 R1 只读 path 元数据：record.id.to_hex() → 与 build_projected 完全
    /// 相同的 `app.job_pair[<canonical>]`。StandardRecord 无 semantic path，
    /// 呈现层按 record_id 取真实 canonical path；不入 records/envelope/stderr。
    pub job_paths: BTreeMap<String, String>,
}

/// P71：jb/jbc 按 (appID, ScrubPII 等价名) 确定性全外联接（独立车道，
/// 不并入 project_records；仅 report_version 35..=36，门外空投影）。
///
/// scheduled 键＝P70 口径 (uid, raw jb 名已是 scrub 后值) 聚合镜像：
/// total_time_msec/count Float 累加、background_* val_int 截断 i64 累加，
/// -1 哨兵忠实累加，缺失/非数值跳过不补 0，无有效值该侧缺席。
/// completion＝先按 P69 (uid, jbc 原名) 逐行索引集守卫建 raw 组，再以
/// 同一现有 scrub_pii(原名) 为 canonical 归并：任一 raw 组内部不一致或
/// 跨 raw 组索引集不兼容→该 canonical completion 整侧 fail-closed
/// （source=0、dropped=observed、无任何 stop 值）；兼容才逐索引累加，
/// source>1 时 completion_merged=true。observed=canonical 下 raw 名组数，
/// source=实际贡献的 valid raw 组数（内部一致且 sums 非空），
/// dropped=observed-source（内部一致但全非数值的 raw 组计入 dropped）。
/// 并集每键最多一条（scheduled-only/completion-only/invalid-only 均保留），
/// 缺失侧不补 0；entity/uid 归一与 time/scope/quality 沿 P69/P70 投影，
/// semantic 仅 path=app.job_pair[<canonical>]，record_id_v1 同 build_projected。
/// P74 R1：另以 job_paths[record_id_hex] 登记同一 canonical path 只读元数据
/// （供呈现层按 id 取值；不改 records/values/排序/envelope/stderr）。
pub fn project_job_pairs(
    parsed: &CheckinParseOutput,
    ctx: &ProjectionContext<'_>,
) -> JobPairProjection {
    let mut proj = JobPairProjection {
        records: Vec::new(),
        paired: 0,
        scheduled_only: 0,
        completion_only: 0,
        invalid_only: 0,
        merged_groups: 0,
        dropped_completion_groups: 0,
        per_metric: BTreeMap::new(),
        job_paths: BTreeMap::new(),
    };
    let mut report_version: i64 = 0;
    let mut battery: Option<&BTreeMap<String, RecordValue>> = None;
    let mut uid_children: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
    let mut jb_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    let mut jbc_rows: Vec<(i64, &BTreeMap<String, RecordValue>)> = Vec::new();
    for rec in &parsed.records {
        match rec.order_key.metric_name.as_str() {
            "checkin.vers" => {
                if let Some(RecordValue::Int(v)) = rec.values.get("report_version") {
                    if report_version == 0 {
                        report_version = *v;
                    }
                }
            }
            "checkin.bt" => {
                battery.get_or_insert(&rec.values);
            }
            "checkin.uid" => {
                if let (Some(RecordValue::Int(app_id)), Some(RecordValue::Str(pkg))) =
                    (rec.values.get("app_id"), rec.values.get("package"))
                {
                    uid_children.entry(*app_id).or_default().insert(pkg.clone());
                }
            }
            "checkin.jb" => {
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    jb_rows.push((uid, &rec.values));
                }
            }
            "checkin.jbc" => {
                if let Some(uid) = raw_uid(&rec.order_key.entity_key.0) {
                    jbc_rows.push((uid, &rec.values));
                }
            }
            _ => {}
        }
    }
    if !(35..=36).contains(&report_version) {
        return proj;
    }

    // time/scope 与 project_records 同口径（bt.start_clock_time_msec×1000）。
    let start_clock_ms: i64 = battery
        .and_then(|b| b.get("start_clock_time_msec"))
        .and_then(val_int)
        .unwrap_or(0);
    let time = Some(TimePoint::new(
        Clock::WallClock,
        start_clock_ms.wrapping_mul(1000),
        SegmentId(0),
        TimeQuality::Exact,
    ));
    let scope_key = AggregationScope::since_charged().scope_key();

    // ── scheduled 侧：P70 (uid, scrub 后 name) 聚合镜像 ──
    #[derive(Default)]
    struct JbAcc {
        floats: BTreeMap<&'static str, f64>,
        ints: BTreeMap<&'static str, i64>,
    }
    let mut jb_acc: BTreeMap<(i64, String), JbAcc> = BTreeMap::new();
    for (uid, values) in &jb_rows {
        let name = match values.get("name") {
            Some(RecordValue::Str(s)) => s.clone(),
            _ => continue,
        };
        let a = jb_acc.entry((*uid, name)).or_default();
        for fname in SYNC_JOB_SUM_FLOAT_FIELDS {
            if let Some(x) = values.get(fname).and_then(as_f64) {
                *a.floats.entry(fname).or_insert(0.0) += x;
            }
        }
        for fname in SYNC_JOB_SUM_INT_FIELDS {
            if let Some(x) = values.get(fname).and_then(val_int) {
                *a.ints.entry(fname).or_insert(0) += x;
            }
        }
    }
    // P70 无有效值不输出→该侧缺席（键仍可由 completion 侧保留）。
    jb_acc.retain(|_, a| !a.floats.is_empty() || !a.ints.is_empty());

    // ── completion raw 组：P69 (uid, 原名) 逐行索引集守卫镜像 ──
    struct JbcAcc {
        sums: BTreeMap<String, i64>,
        indices: Option<BTreeSet<u64>>,
        mismatch: bool,
    }
    let mut jbc_raw: BTreeMap<(i64, String), JbcAcc> = BTreeMap::new();
    for (uid, values) in &jbc_rows {
        let name = match values.get("name") {
            Some(RecordValue::Str(s)) if !s.is_empty() => s.clone(),
            _ => continue,
        };
        let acc = jbc_raw.entry((*uid, name)).or_insert_with(|| JbcAcc {
            sums: BTreeMap::new(),
            indices: None,
            mismatch: false,
        });
        let indices: BTreeSet<u64> = values
            .keys()
            .filter_map(|k| jbc_count_index_of(k))
            .collect();
        if let Some(prev) = &acc.indices {
            if *prev != indices {
                acc.mismatch = true;
            }
        } else {
            acc.indices = Some(indices);
        }
        for (k, v) in values.iter() {
            if jbc_count_index_of(k).is_some() {
                if let Some(x) = val_int(v) {
                    *acc.sums.entry(k.clone()).or_insert(0) += x;
                }
            }
        }
    }

    // ── canonical 归并：同一现有 scrub_pii；跨 raw 组索引集兼容才累加 ──
    #[derive(Default)]
    struct CanonAcc {
        observed: usize,
        source: usize,
        sums: BTreeMap<String, i64>,
        indices: Option<BTreeSet<u64>>,
        incompatible: bool,
        any_mismatch: bool,
    }
    let mut canon: BTreeMap<(i64, String), CanonAcc> = BTreeMap::new();
    for ((uid, raw_name), acc) in &jbc_raw {
        let c = canon
            .entry((*uid, crate::parse::scrub_job_name(raw_name)))
            .or_default();
        c.observed += 1;
        if acc.mismatch {
            c.any_mismatch = true;
        }
        let idx = acc.indices.clone().unwrap_or_default();
        if let Some(prev) = &c.indices {
            if *prev != idx {
                c.incompatible = true;
            }
        } else {
            c.indices = Some(idx);
        }
        if !acc.mismatch && !acc.sums.is_empty() {
            c.source += 1;
            for (k, v) in &acc.sums {
                *c.sums.entry(k.clone()).or_insert(0) += v;
            }
        }
    }

    // ── 全外联接：并集每键最多一条，缺失侧不补 0 ──
    let keys: BTreeSet<(i64, String)> = jb_acc.keys().chain(canon.keys()).cloned().collect();
    for (uid, name) in keys {
        let sched = jb_acc.get(&(uid, name.clone()));
        let c = canon.get(&(uid, name.clone()));
        let scheduled_present = sched.is_some();
        let (observed, source, comp_valid) = match c {
            Some(c) => {
                let valid = !c.any_mismatch && !c.incompatible && c.source > 0;
                (c.observed, if valid { c.source } else { 0 }, valid)
            }
            None => (0, 0, false),
        };
        let dropped = observed - source;
        let merged = comp_valid && source > 1;
        let mut values = BTreeMap::new();
        values.insert("name".to_string(), RecordValue::Str(name.clone()));
        values.insert(
            "match_policy".to_string(),
            RecordValue::Str("scrub_pii_v1".to_string()),
        );
        values.insert(
            "scheduled_present".to_string(),
            RecordValue::Bool(scheduled_present),
        );
        values.insert(
            "completion_present".to_string(),
            RecordValue::Bool(comp_valid),
        );
        values.insert(
            "completion_observed_count".to_string(),
            RecordValue::Int(observed as i64),
        );
        values.insert(
            "completion_source_count".to_string(),
            RecordValue::Int(source as i64),
        );
        values.insert(
            "completion_dropped_count".to_string(),
            RecordValue::Int(dropped as i64),
        );
        values.insert("completion_merged".to_string(), RecordValue::Bool(merged));
        if let Some(a) = sched {
            for (fname, v) in &a.floats {
                values.insert(fname.to_string(), RecordValue::Float(*v));
            }
            for (fname, v) in &a.ints {
                values.insert(fname.to_string(), RecordValue::Int(*v));
            }
        }
        if comp_valid {
            if let Some(c) = c {
                for (k, v) in &c.sums {
                    values.insert(k.clone(), RecordValue::Int(*v));
                }
            }
        }
        let pkg = app_display_name_of(ctx, uid, uid_children.get(&uid));
        let path = format!("app.job_pair[{name}]");
        let rec = build_projected(
            ctx,
            RecordKind::Aggregate,
            &format!("package|{pkg}|{uid}"),
            "app.job_pair",
            values,
            &[("path", &path)],
            time,
            &scope_key,
            Vec::new(),
        );
        proj.job_paths.insert(rec.id.to_hex(), path);
        proj.records.push(rec);
        match (scheduled_present, comp_valid) {
            (true, true) => proj.paired += 1,
            (true, false) => proj.scheduled_only += 1,
            (false, true) => proj.completion_only += 1,
            (false, false) => proj.invalid_only += 1,
        }
        if merged {
            proj.merged_groups += 1;
        }
        if dropped > 0 {
            proj.dropped_completion_groups += 1;
        }
    }
    proj.records.sort_by(|a, b| a.order_key.cmp(&b.order_key));
    proj.per_metric
        .insert("app.job_pair".to_string(), proj.records.len());
    proj
}

/// 投影记录构造：identity 语义字段 = projector derive 输入（entry/position 为空）。
#[allow(clippy::too_many_arguments)]
fn build_projected(
    ctx: &ProjectionContext<'_>,
    kind: RecordKind,
    entity: &str,
    metric: &str,
    values: BTreeMap<String, RecordValue>,
    semantic: &[(&str, &str)],
    time: Option<TimePoint>,
    scope_key: &str,
    warnings: Vec<String>,
) -> StandardRecord {
    let record_id = record_id_v1(&RecordIdInputs {
        source_id: ctx.source_id,
        entry_name: None,
        byte_offset: None,
        line_no: None,
        record_kind: kind,
        entity_key: entity,
        metric_name: metric,
        scope_key,
        semantic,
    });
    let value_us = time.map(|t| t.value_us).unwrap_or(0);
    StandardRecord {
        id: record_id,
        order_key: CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: Some(value_us),
            entity_key: EntityKey(entity.to_string()),
            record_kind: kind,
            metric_name: metric.to_string(),
            scope_key: scope_key.to_string(),
            source_id: *ctx.source_id,
            record_id,
        },
        scope: AggregationScope::since_charged(),
        time,
        values,
        quality: Quality::measured(),
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([7; 32])
    }

    const SYNTHETIC: &str = "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400,500,600,700\n\
9,0,l,dc,10,20,5,15\n\
9,10001,l,ua,1,2,0\n";

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "synthetic-minimal.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "synthetic-minimal.txt",
                build_fingerprint: Some(
                    "google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys",
                ),
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn metric<'a>(recs: &'a [StandardRecord], name: &str) -> &'a StandardRecord {
        recs.iter()
            .find(|r| r.order_key.metric_name == name)
            .unwrap_or_else(|| panic!("missing record {name}"))
    }

    #[test]
    fn wakelock_entities_include_the_lock_name() {
        let text = "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,wl,first,f,1,2,0,0,0,p,3,4,0,0,0,w,5,6,0,0,0\n\
9,10001,l,wl,second,f,2,3,0,0,0,p,4,5,0,0,0,w,6,7,0,0,0\n\
9,0,l,kwl,alpha,1,2,0,0\n\
9,0,l,kwl,beta,2,3,0,0\n";
        let records = project(text);
        let app: Vec<_> = records
            .iter()
            .filter(|r| r.order_key.metric_name == "app.wakelock")
            .collect();
        assert_eq!(app.len(), 2);
        assert_eq!(
            app[0].order_key.entity_key.0,
            "package|com.example.app|10001|first"
        );
        assert_eq!(
            app[1].order_key.entity_key.0,
            "package|com.example.app|10001|second"
        );
        let kernel: Vec<_> = records
            .iter()
            .filter(|r| r.order_key.metric_name == KERNEL_WAKELOCK_METRIC)
            .collect();
        assert_eq!(kernel.len(), 2);
        assert_eq!(kernel[0].order_key.entity_key.0, "kernel_wakelock|alpha");
        assert_eq!(kernel[1].order_key.entity_key.0, "kernel_wakelock|beta");
    }

    /// 7 条记录、指标/值/warnings/实体/时间/身份语义全部按投影规则。
    #[test]
    fn projects_synthetic_structure_per_projector_semantics() {
        let recs = project(SYNTHETIC);
        assert_eq!(recs.len(), 7);

        // checkin.meta：sdk_version=0（frozen CLI 语义）+ SDK_VERSION_UNKNOWN
        let meta = metric(&recs, "checkin.meta");
        assert_eq!(meta.order_key.record_kind, RecordKind::Annotation);
        assert_eq!(
            meta.values.get("report_version"),
            Some(&RecordValue::Int(21))
        );
        assert_eq!(
            meta.values.get("aggregation_type"),
            Some(&RecordValue::Str("SINCE_CHARGED".into()))
        );
        assert_eq!(
            meta.values.get("build_fingerprint"),
            Some(&RecordValue::Str(
                "google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys".into()
            ))
        );
        assert_eq!(meta.values.get("sdk_version"), Some(&RecordValue::Int(0)));
        assert_eq!(meta.warnings, vec!["SDK_VERSION_UNKNOWN".to_string()]);

        // battery.time：11 个投影字段（start_clock_time_msec 不入值）
        let bt = metric(&recs, "battery.time");
        assert_eq!(bt.values.len(), 11);
        assert_eq!(bt.values.get("start_count"), Some(&RecordValue::Int(0)));
        assert_eq!(
            bt.values.get("max_learned_battery_capacity_uah"),
            Some(&RecordValue::Int(700))
        );
        assert!(!bt.values.contains_key("start_clock_time_msec"));

        // battery.discharge：*_pct 重命名
        let dc = metric(&recs, "battery.discharge");
        assert_eq!(
            dc.values.get("lower_bound_pct"),
            Some(&RecordValue::Int(10))
        );
        assert_eq!(dc.values.get("screen_off_pct"), Some(&RecordValue::Int(15)));

        // power.use.app：恒定 APP 汇总（无 pwi 行 → 0.0 float）
        let app = metric(&recs, "power.use.app");
        assert_eq!(
            app.values.get("computed_power_mah"),
            Some(&RecordValue::Float(0.0))
        );

        // app.user_activity.*：ua,1,2,0 → OTHER=1, BUTTON=2, TOUCH=0（count 为 int）
        let other = metric(&recs, "app.user_activity.other");
        let button = metric(&recs, "app.user_activity.button");
        let touch = metric(&recs, "app.user_activity.touch");
        assert_eq!(other.values.get("count"), Some(&RecordValue::Int(1)));
        assert_eq!(button.values.get("count"), Some(&RecordValue::Int(2)));
        assert_eq!(touch.values.get("count"), Some(&RecordValue::Int(0)));
        for r in [other, button, touch] {
            assert_eq!(r.order_key.entity_key.0, "package|com.example.app|10001");
        }

        // 全记录：time_us = start_clock×1000、segment 0、since_charged scope
        for r in &recs {
            assert_eq!(
                r.time.map(|t| t.value_us),
                Some(1411399763148000),
                "{} time_us",
                r.order_key.metric_name
            );
            assert_eq!(r.order_key.segment_id.0, 0);
            assert_eq!(r.order_key.scope_key, "sv1|c|~|~|~");
            assert!(r.validate().is_ok());
        }
    }

    /// dc 六字段：前 4 列重命名 *_pct，后 2 列同名 mAh；取首条 dc、不累加。
    #[test]
    fn battery_discharge_six_fields() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,dc,10,20,5,15,1242,1240\n",
        );
        let dc = metric(&recs, "battery.discharge");
        assert_eq!(dc.values.len(), 6);
        assert_eq!(
            dc.values.get("lower_bound_pct"),
            Some(&RecordValue::Int(10))
        );
        assert_eq!(
            dc.values.get("upper_bound_pct"),
            Some(&RecordValue::Int(20))
        );
        assert_eq!(dc.values.get("screen_on_pct"), Some(&RecordValue::Int(5)));
        assert_eq!(dc.values.get("screen_off_pct"), Some(&RecordValue::Int(15)));
        assert_eq!(dc.values.get("total_mah"), Some(&RecordValue::Int(1242)));
        assert_eq!(
            dc.values.get("total_mah_screen_off"),
            Some(&RecordValue::Int(1240))
        );
        assert_eq!(dc.order_key.entity_key.0, "");
        assert_eq!(dc.order_key.record_kind, RecordKind::Aggregate);
        assert!(dc.validate().is_ok());
    }

    /// dc 5 列：缺 total_mah_screen_off 时不补键/不补 0。
    #[test]
    fn battery_discharge_five_fields_omits_missing_key() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,dc,10,20,5,15,1242\n",
        );
        let dc = metric(&recs, "battery.discharge");
        assert_eq!(dc.values.len(), 5);
        assert_eq!(dc.values.get("total_mah"), Some(&RecordValue::Int(1242)));
        assert!(!dc.values.contains_key("total_mah_screen_off"));
    }

    /// dc int64：-1 与 >32 位整数原样保留；v22 无版本门。
    #[test]
    fn battery_discharge_int64_preserved_without_version_gate() {
        let recs = project(
            "9,0,i,vers,22,22,22\n\
9,0,l,dc,10,20,5,15,-1,9223372036854775807\n",
        );
        let dc = metric(&recs, "battery.discharge");
        assert_eq!(dc.values.get("total_mah"), Some(&RecordValue::Int(-1)));
        assert_eq!(
            dc.values.get("total_mah_screen_off"),
            Some(&RecordValue::Int(i64::MAX))
        );
    }

    /// dc 投影：11..36（含 22..26）无版本门输出相同六值；
    /// P26 未登记版本（无 vers）raw 降级跳过 → 无投影。
    #[test]
    fn battery_discharge_ungated_across_version_states() {
        for vers in [Some(11), Some(21), Some(22), Some(26), Some(36)] {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},{v},{v}\n"));
            }
            text.push_str("9,0,l,dc,10,20,5,15,1242,1240\n");
            let recs = project(&text);
            let dc = metric(&recs, "battery.discharge");
            assert_eq!(dc.values.len(), 6, "vers={vers:?}");
            assert_eq!(
                dc.values.get("total_mah"),
                Some(&RecordValue::Int(1242)),
                "vers={vers:?}"
            );
            assert_eq!(
                dc.values.get("total_mah_screen_off"),
                Some(&RecordValue::Int(1240)),
                "vers={vers:?}"
            );
        }
        // P26：无 vers → dc raw restricted 跳过 → 无 battery.discharge（不猜值）。
        let recs = project("9,0,l,dc,10,20,5,15,1242,1240\n");
        assert!(
            !recs
                .iter()
                .any(|r| r.order_key.metric_name == "battery.discharge"),
            "未登记版本不得按 ≤36 布局产出 battery.discharge"
        );
    }

    /// dc doze 扩展（第 7–10 列）：screen_doze 重命名 screen_doze_pct，其余三列
    /// 同名 mAh；取首条、不累加、无版本门；缺列省略不补 0。
    #[test]
    fn battery_discharge_doze_extensions() {
        for vers in [Some(27), Some(32), Some(36)] {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},{v},{v}\n"));
            }
            text.push_str("9,0,l,dc,10,20,5,15,1242,1240,2,1200,700,500\n");
            let recs = project(&text);
            let dc = metric(&recs, "battery.discharge");
            assert_eq!(dc.values.len(), 10, "vers={vers:?}");
            assert_eq!(
                dc.values.get("screen_doze_pct"),
                Some(&RecordValue::Int(2)),
                "vers={vers:?}"
            );
            assert_eq!(
                dc.values.get("total_mah_screen_doze"),
                Some(&RecordValue::Int(1200)),
                "vers={vers:?}"
            );
            assert_eq!(
                dc.values.get("total_mah_light_doze"),
                Some(&RecordValue::Int(700)),
                "vers={vers:?}"
            );
            assert_eq!(
                dc.values.get("total_mah_deep_doze"),
                Some(&RecordValue::Int(500)),
                "vers={vers:?}"
            );
            assert!(!dc.values.contains_key("screen_doze"));
            assert_eq!(dc.order_key.entity_key.0, "");
        }
        // P26：无 vers → dc raw restricted 跳过 → 无投影（不猜值）。
        let recs = project("9,0,l,dc,10,20,5,15,1242,1240,2,1200,700,500\n");
        assert!(
            !recs
                .iter()
                .any(|r| r.order_key.metric_name == "battery.discharge"),
            "未登记版本不得产出 doze 扩展值"
        );
    }

    /// dc 8 列（v27 布局）：screen_doze/total_mah_screen_doze 入值，light/deep 缺列省略。
    #[test]
    fn battery_discharge_eight_fields_omits_light_deep() {
        let recs = project(
            "9,0,i,vers,27,27,27\n\
9,0,l,dc,10,20,5,15,1242,1240,2,1200\n",
        );
        let dc = metric(&recs, "battery.discharge");
        assert_eq!(dc.values.len(), 8);
        assert_eq!(dc.values.get("screen_doze_pct"), Some(&RecordValue::Int(2)));
        assert!(!dc.values.contains_key("total_mah_light_doze"));
        assert!(!dc.values.contains_key("total_mah_deep_doze"));
    }

    /// pwi 泛化规则：uid 行功耗累加进 APP 汇总（浮点和），具名项按登记名映射且位于 APP 之前。
    #[test]
    fn power_use_aggregation_generalizes() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,10001,l,pwi,uid,1.5\n\
9,10002,l,pwi,uid,2.25\n\
9,0,l,pwi,scrn,3\n\
9,0,l,dc,1,2,3,4\n",
        );
        let screen = metric(&recs, "power.use.screen");
        let app = metric(&recs, "power.use.app");
        assert_eq!(
            screen.values.get("computed_power_mah"),
            Some(&RecordValue::Float(3.0))
        );
        assert_eq!(
            app.values.get("computed_power_mah"),
            Some(&RecordValue::Float(3.75)),
            "APP = Σ uid 行功耗（1.5+2.25）"
        );
    }

    /// ua 计数浮点截断（projector _as_int=int() 语义）且多行按位累加。
    #[test]
    fn user_activity_accumulates_and_truncates() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,10001,i,uid,10001,com.example.app\n\
9,10001,l,ua,1.9,2\n\
9,10001,l,ua,0.5,1\n",
        );
        let other = metric(&recs, "app.user_activity.other");
        let button = metric(&recs, "app.user_activity.button");
        // (1.9+0.5).trunc() = 2；(2+1) = 3
        assert_eq!(other.values.get("count"), Some(&RecordValue::Int(2)));
        assert_eq!(button.values.get("count"), Some(&RecordValue::Int(3)));
    }

    /// pwi 名称表覆盖 flashlight（frozen powerUseItemNameMap 全量对齐回归）。
    #[test]
    fn power_use_name_map_covers_flashlight() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,pwi,flashlight,0.5\n\
9,0,l,dc,1,2,3,4\n",
        );
        let fl = metric(&recs, "power.use.flashlight");
        assert_eq!(
            fl.values.get("computed_power_mah"),
            Some(&RecordValue::Float(0.5))
        );
    }

    /// app 展示名派生（frozen processAppInfo 规则序，无 suid 路径）：child 组名 →
    /// KnownUIDs 覆盖 → child 名排序拼接回退。
    #[test]
    fn app_display_name_follows_process_app_info_rules() {
        let mut children: BTreeSet<String> = BTreeSet::new();
        children.insert("com.android.systemui".to_string());
        assert_eq!(app_display_name(10247, Some(&children), None), "SYSTEM_UI");

        // KnownUIDs 覆盖 child 组名（android → ANDROID_SYSTEM 同值，另取
        // 不同组名 child 验证覆盖优先级）
        let mut sys_children: BTreeSet<String> = BTreeSet::new();
        sys_children.insert("com.android.phone".to_string()); // → RADIO
        assert_eq!(
            app_display_name(1000, Some(&sys_children), None),
            "ANDROID_SYSTEM"
        );

        let mut plain: BTreeSet<String> = BTreeSet::new();
        plain.insert("com.b".to_string());
        plain.insert("com.a".to_string());
        assert_eq!(app_display_name(123456, Some(&plain), None), "com.a|com.b");
        assert_eq!(app_display_name(123456, None, None), "");
    }

    /// 名称优先级逐条（M1-3）：已知 shared label 组名 → 包名组（仅尚未
    /// known）→ KnownUID 最终覆盖 → 未知 shared label 且 child 数≠1 时
    /// `SharedUserID(<label>)` → child 名排序拼接。
    #[test]
    fn shared_uid_label_priority_follows_process_app_info() {
        // 1. 已知 shared label 组名先于包名组
        let mut children: BTreeSet<String> = BTreeSet::new();
        children.insert("com.android.systemui".to_string()); // → SYSTEM_UI
        assert_eq!(
            app_display_name(10247, Some(&children), Some("android.uid.phone")),
            "RADIO",
            "suid 组名先于包名组"
        );

        // 2. 已知 shared label 组名（10014 不在 KnownUIDs，组名生效；
        //    GOOGLE_SERVICES 对照预检 oracle 命名）
        let mut google: BTreeSet<String> = BTreeSet::new();
        google.insert("com.google.android.gms".to_string());
        google.insert("com.google.android.gsf".to_string());
        assert_eq!(
            app_display_name(10014, Some(&google), Some("com.google.uid.shared")),
            "GOOGLE_SERVICES",
            "已知 shared label 组名"
        );

        // 2b. KnownUID 最终覆盖先前结果（1000 ANDROID_SYSTEM 覆盖
        //     android.uid.phone → RADIO）
        assert_eq!(
            app_display_name(1000, Some(&children), Some("android.uid.phone")),
            "ANDROID_SYSTEM",
            "KnownUID 最终覆盖"
        );

        // 3. 未知 shared label 且 child 数≠1 → SharedUserID(<label>)
        let mut random: BTreeSet<String> = BTreeSet::new();
        random.insert("com.random.app.one".to_string());
        random.insert("com.random.app.two".to_string());
        assert_eq!(
            app_display_name(10025, Some(&random), Some("com.random.uid.shared")),
            "SharedUserID(com.random.uid.shared)"
        );

        // 4. 未知 shared label 且 child 数=1 → 单 child 名（child 数守卫）
        let mut one: BTreeSet<String> = BTreeSet::new();
        one.insert("com.random.app.one".to_string());
        assert_eq!(
            app_display_name(10025, Some(&one), Some("com.random.uid.shared")),
            "com.random.app.one"
        );
    }

    /// 带 shared label 映射的投影（M1-3 测试入口）。
    fn project_with_labels(
        text: &str,
        labels: Option<&BTreeMap<u32, String>>,
    ) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "synthetic-entity-uid.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "synthetic-entity-uid.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: labels,
            },
        )
    }

    /// label 冲突不得择一：冲突 appID 的命名退到无 suid 规则（child 拼接）；
    /// 唯一 label 映射时 `SharedUserID(<label>)` 生效（child 数≠1）；
    /// ProjectionContext 无映射同走无 suid 回退。
    #[test]
    fn shared_uid_label_conflict_never_picks_first_label() {
        let text = "9,0,i,vers,21,21,21\n\
9,0,i,uid,10040,com.label.one\n\
9,0,i,uid,10040,com.label.two\n\
9,10040,l,ua,1,1,1\n";
        // 唯一映射（对照）：SharedUserID(<label>)
        let mut labels = BTreeMap::new();
        labels.insert(10040u32, "label.one".to_string());
        let recs = project_with_labels(text, Some(&labels));
        let other = metric(&recs, "app.user_activity.other");
        assert_eq!(
            other.order_key.entity_key.0,
            "package|SharedUserID(label.one)|10040"
        );
        // 冲突（映射不提供任一 label）→ child 升序拼接，不择一
        let recs = project_with_labels(text, None);
        let other = metric(&recs, "app.user_activity.other");
        assert_eq!(
            other.order_key.entity_key.0,
            "package|com.label.one|com.label.two|10040"
        );
    }

    /// shared label 缺失：无 suid 时退到包名组/KnownUID/child 拼接。
    #[test]
    fn shared_uid_label_absent_falls_back_to_group_and_join() {
        let text = "9,0,i,vers,21,21,21\n\
9,0,i,uid,10025,com.random.app.one\n\
9,0,i,uid,10025,com.random.app.two\n\
9,10025,l,ua,1,1,1\n";
        let recs = project(text);
        let other = metric(&recs, "app.user_activity.other");
        assert_eq!(
            other.order_key.entity_key.0,
            "package|com.random.app.one|com.random.app.two|10025"
        );
    }

    /// 多 user 合流：raw 10025 与 1010025 按 appID 聚合为同一 App 投影、
    /// 计数相加；wire 行序颠倒不改变 record_id/entity。
    #[test]
    fn uid_app_id_aggregation_merges_multi_user() {
        let text = "9,0,i,vers,21,21,21\n\
9,0,i,uid,1010025,com.multi.user.app\n\
9,0,i,uid,10025,com.multi.user.app\n\
9,1010025,l,ua,3,4,0\n\
9,10025,l,ua,1,2,0\n";
        let recs = project(text);
        let others: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.user_activity.other")
            .collect();
        assert_eq!(others.len(), 1, "多 user 不得形成不同 App 投影");
        assert_eq!(
            others[0].order_key.entity_key.0,
            "package|com.multi.user.app|10025"
        );
        assert_eq!(others[0].values.get("count"), Some(&RecordValue::Int(4)));
        let button = metric(&recs, "app.user_activity.button");
        assert_eq!(button.values.get("count"), Some(&RecordValue::Int(6)));
        assert_eq!(
            button.order_key.entity_key.0,
            "package|com.multi.user.app|10025"
        );

        // wire 行序颠倒：记录集合（id/entity/count）逐项一致
        let text_rev = "9,0,i,vers,21,21,21\n\
9,0,i,uid,10025,com.multi.user.app\n\
9,0,i,uid,1010025,com.multi.user.app\n\
9,10025,l,ua,1,2,0\n\
9,1010025,l,ua,3,4,0\n";
        let recs_rev = project(text_rev);
        let keys = |rs: &[StandardRecord]| -> Vec<(String, String)> {
            let mut v: Vec<(String, String)> = rs
                .iter()
                .filter(|r| r.order_key.metric_name.starts_with("app.user_activity"))
                .map(|r| (r.id.to_hex(), r.order_key.entity_key.0.clone()))
                .collect();
            v.sort();
            v
        };
        assert_eq!(keys(&recs), keys(&recs_rev), "wire 序不得改变记录身份");
    }

    /// 枚举外 ua 位名称回退 act<j>（projector 同口径），枚举内名称保持大写枚举名。
    #[test]
    fn user_activity_out_of_enum_positions_fall_back_to_act_j() {
        let recs = project(
            "9,0,i,vers,36,216,x,y\n\
9,0,i,uid,1000,android\n\
9,1000,l,ua,1,2,3,4,5\n",
        );
        let act4 = metric(&recs, "app.user_activity.act4");
        assert_eq!(act4.values.get("count"), Some(&RecordValue::Int(5)));
        assert_eq!(act4.order_key.entity_key.0, "package|ANDROID_SYSTEM|1000");
        let other = metric(&recs, "app.user_activity.other");
        assert_eq!(other.values.get("count"), Some(&RecordValue::Int(1)));
    }

    /// pws 投影四字段（proto 序）：全 Float（整数词素/0 同样 Float）、entity
    /// 空串（非零行 uid 不参与实体归属）、kind=Aggregate、metric=power.summary、
    /// semantic 仅 path=system.power_use_summary、record_id 同派生、复用 bt
    /// time/scope、无版本门。
    #[test]
    fn pws_projection_four_fields_float_zero_entity_kind_path_record_id() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400,500,600,700\n\
9,10001,l,pws,4598,0,1200.5,1300\n",
        );
        let pws = metric(&recs, "power.summary");
        assert_eq!(pws.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(pws.order_key.entity_key.0, "", "非零行 uid 不影响 entity");
        assert_eq!(pws.values.len(), 4);
        assert_eq!(
            pws.values.get("battery_capacity_mah"),
            Some(&RecordValue::Float(4598.0)),
            "第 1 列 battery_capacity_mah"
        );
        assert_eq!(
            pws.values.get("computed_power_mah"),
            Some(&RecordValue::Float(0.0)),
            "零值保留且归一 Float"
        );
        assert_eq!(
            pws.values.get("min_drained_power_mah"),
            Some(&RecordValue::Float(1200.5)),
            "第 3 列 min_drained_power_mah"
        );
        assert_eq!(
            pws.values.get("max_drained_power_mah"),
            Some(&RecordValue::Float(1300.0)),
            "第 4 列 max_drained_power_mah"
        );
        assert!(pws.warnings.is_empty());
        assert_eq!(pws.order_key.scope_key, "sv1|c|~|~|~");
        assert_eq!(
            pws.time.map(|t| t.value_us),
            Some(1411399763148000),
            "复用 bt 起点 time"
        );
        let expect_id = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "",
            metric_name: "power.summary",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "system.power_use_summary")],
        });
        assert_eq!(pws.id, expect_id, "semantic 仅 path");
        assert!(pws.validate().is_ok());
    }

    /// pws 重复 wire 行：raw 单例只保留首条成功行，投影恰一条且为首行值。
    #[test]
    fn pws_projection_duplicate_wire_first_row_kept() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,pws,4598,0,1200.5,1300\n\
9,0,l,pws,4000,100.5,90.25,110.75\n",
        );
        let hits: Vec<&StandardRecord> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "power.summary")
            .collect();
        assert_eq!(hits.len(), 1, "单例恰一条投影");
        assert_eq!(
            hits[0].values.get("battery_capacity_mah"),
            Some(&RecordValue::Float(4598.0)),
            "首行保留不覆盖"
        );
        assert_eq!(
            hits[0].values.get("computed_power_mah"),
            Some(&RecordValue::Float(0.0))
        );
        assert_eq!(
            hits[0].values.get("min_drained_power_mah"),
            Some(&RecordValue::Float(1200.5))
        );
        assert_eq!(
            hits[0].values.get("max_drained_power_mah"),
            Some(&RecordValue::Float(1300.0))
        );
    }

    /// pws 投影无版本门：None/11/21/22/36 输出四值等价。
    #[test]
    fn pws_projection_ungated_across_version_states() {
        for vers in [None, Some(11), Some(21), Some(22), Some(36)] {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},{v},{v}\n"));
            }
            text.push_str("9,0,l,pws,4598,0,1200.5,1300\n");
            let recs = project(&text);
            let pws = metric(&recs, "power.summary");
            assert_eq!(pws.values.len(), 4, "vers={vers:?}");
            assert_eq!(
                pws.values.get("battery_capacity_mah"),
                Some(&RecordValue::Float(4598.0)),
                "vers={vers:?}"
            );
            assert_eq!(
                pws.values.get("computed_power_mah"),
                Some(&RecordValue::Float(0.0)),
                "vers={vers:?}"
            );
            assert_eq!(
                pws.values.get("min_drained_power_mah"),
                Some(&RecordValue::Float(1200.5)),
                "vers={vers:?}"
            );
            assert_eq!(
                pws.values.get("max_drained_power_mah"),
                Some(&RecordValue::Float(1300.0)),
                "vers={vers:?}"
            );
        }
    }

    /// pws 短列：缺列 Missing 省略不补 0；全 Missing（0 列）不输出记录。
    #[test]
    fn pws_projection_short_row_missing_omitted_all_missing_no_output() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,pws,4598,0\n",
        );
        let pws = metric(&recs, "power.summary");
        assert_eq!(pws.values.len(), 2, "缺列省略不补 0");
        assert_eq!(
            pws.values.get("battery_capacity_mah"),
            Some(&RecordValue::Float(4598.0))
        );
        assert_eq!(
            pws.values.get("computed_power_mah"),
            Some(&RecordValue::Float(0.0))
        );
        assert!(!pws.values.contains_key("min_drained_power_mah"));
        assert!(!pws.values.contains_key("max_drained_power_mah"));

        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,pws\n",
        );
        assert!(
            recs.iter()
                .all(|r| r.order_key.metric_name != "power.summary"),
            "全 Missing 不输出"
        );
    }

    /// pws 额外列：第 5 列起不进入投影值。
    #[test]
    fn pws_projection_extra_columns_not_in_values() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,pws,4598,0,1200.5,1300,55\n",
        );
        let pws = metric(&recs, "power.summary");
        assert_eq!(pws.values.len(), 4, "第 5 列起忽略");
        assert!(!pws.values.values().any(|v| *v == RecordValue::Float(55.0)));
    }
}

#[cfg(test)]
mod audit_regressions {
    //! 审核返修（2026-11-04）：①加法语义 raw 行（ua/pwi）按行位置保身份、
    //! 重复行每次出现都参与累加/append；②非数值 ua 计数不得补 0。

    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext, CheckinParseOutput};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([11; 32])
    }

    fn parse(text: &str) -> CheckinParseOutput {
        parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &sid(),
                entry_name: "audit.txt",
            },
        )
    }

    fn project_of(parsed: &CheckinParseOutput) -> Vec<StandardRecord> {
        project_records(
            parsed,
            &ProjectionContext {
                source_id: &sid(),
                entry_name: "audit.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn metric<'a>(recs: &'a [StandardRecord], name: &str) -> &'a StandardRecord {
        recs.iter()
            .find(|r| r.order_key.metric_name == name)
            .unwrap_or_else(|| panic!("missing record {name}"))
    }

    /// 反例：同一 uid 的两条**完全相同** ua 行——旧 BH 累加语义，计数必须翻倍。
    #[test]
    fn identical_ua_rows_accumulate() {
        let parsed = parse(
            "9,0,i,vers,21,21,21\n\
9,10001,i,uid,10001,com.example.app\n\
9,10001,l,ua,1,2,0\n\
9,10001,l,ua,1,2,0\n",
        );
        assert_eq!(parsed.stats.duplicates, 0, "加法行不得被值身份去重");
        let recs = project_of(&parsed);
        assert_eq!(
            metric(&recs, "app.user_activity.other").values.get("count"),
            Some(&RecordValue::Int(2)),
            "相同 ua 行重复 → 计数翻倍（1+1）"
        );
        assert_eq!(
            metric(&recs, "app.user_activity.button")
                .values
                .get("count"),
            Some(&RecordValue::Int(4))
        );
    }

    /// 反例：同一 uid 的两条**完全相同** pwi uid 行——APP 功耗必须翻倍。
    #[test]
    fn identical_pwi_uid_rows_double_app_power() {
        let parsed = parse(
            "9,0,i,vers,21,21,21\n\
9,10001,l,pwi,uid,1.5\n\
9,10001,l,pwi,uid,1.5\n",
        );
        assert_eq!(parsed.stats.duplicates, 0);
        let recs = project_of(&parsed);
        assert_eq!(
            metric(&recs, "power.use.app")
                .values
                .get("computed_power_mah"),
            Some(&RecordValue::Float(3.0)),
            "相同 pwi uid 行重复 → APP = 1.5+1.5"
        );
    }

    /// 反例：同名同值系统 pwi 项重复——两个系统项均保留（append 语义），
    /// 且 record_id 因 path 索引不同而不同（0 与 1 连续编号）。
    #[test]
    fn duplicate_named_pwi_items_both_kept() {
        let parsed = parse(
            "9,0,i,vers,21,21,21\n\
9,0,l,pwi,scrn,3\n\
9,0,l,pwi,scrn,3\n",
        );
        assert_eq!(parsed.stats.duplicates, 0);
        let recs = project_of(&parsed);
        let screens: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "power.use.screen")
            .collect();
        assert_eq!(screens.len(), 2, "重复系统 pwi 项不得去重");
        assert_ne!(
            screens[0].id, screens[1].id,
            "path 索引 0/1 使 record_id 不同"
        );
        let app = metric(&recs, "power.use.app");
        assert_eq!(
            app.values.get("computed_power_mah"),
            Some(&RecordValue::Float(0.0))
        );
        // 全记录 ID 唯一（含 APP 在索引 2）
        let mut ids: BTreeSet<_> = recs.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids.len(), recs.len());
        ids.clear();
    }

    /// 反例：非数值 ua 计数不得补 0——非法位整位跳过、合法位保持原索引编号。
    #[test]
    fn non_numeric_ua_count_not_fabricated() {
        let parsed = parse(
            "9,0,i,vers,21,21,21\n\
9,10001,i,uid,10001,com.example.app\n\
9,10001,l,ua,1,garbage,3\n",
        );
        // parse 层保留 NonNumericField notice（可见性）
        assert!(
            parsed
                .notices
                .counts
                .get("NonNumericField")
                .copied()
                .unwrap_or(0)
                >= 1
        );
        let recs = project_of(&parsed);
        // j=0（other）与 j=2（touch）保持原索引；j=1（button）整位跳过
        assert_eq!(
            metric(&recs, "app.user_activity.other").values.get("count"),
            Some(&RecordValue::Int(1))
        );
        assert_eq!(
            metric(&recs, "app.user_activity.touch").values.get("count"),
            Some(&RecordValue::Int(3))
        );
        assert!(
            !recs
                .iter()
                .any(|r| r.order_key.metric_name == "app.user_activity.button"),
            "非法计数位不得产生记录（尤其不得是伪造的 count=0）"
        );
        assert!(
            !recs
                .iter()
                .any(|r| r.values.get("count") == Some(&RecordValue::Int(0))),
            "不得产生任何伪造 count=0 记录"
        );
    }
}

#[cfg(test)]
mod st_wl_projection {
    //! st/wl → records/v1 投影聚焦测试（2026-11-05）：累加/合并语义、
    //! float/int 显式分型、pre-v23 字段集兼容、v22..36 现代输出、
    //! 新记录 Envelope/ID 确定。

    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([23; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "st-wl.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "st-wl.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn metric<'a>(recs: &'a [StandardRecord], name: &str) -> &'a StandardRecord {
        recs.iter()
            .find(|r| r.order_key.metric_name == name)
            .unwrap_or_else(|| panic!("missing record {name}"))
    }

    fn metrics<'a>(recs: &'a [StandardRecord], name: &str) -> Vec<&'a StandardRecord> {
        recs.iter()
            .filter(|r| r.order_key.metric_name == name)
            .collect()
    }

    /// v16 st 同 uid 多行累加；float 字段（foreground/active/cached）输出 Float。
    #[test]
    fn st_v16_same_uid_rows_accumulate_float_types() {
        let recs = project(
            "9,0,i,vers,16,16,16\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,st,10,20,30\n\
9,10001,l,st,1,2,3\n",
        );
        let st = metric(&recs, "app.state_time");
        assert_eq!(st.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(st.order_key.entity_key.0, "package|com.example.app|10001");
        assert_eq!(
            st.values.get("foreground_time_msec"),
            Some(&RecordValue::Float(11.0)),
            "同 uid 两行累加 10+1"
        );
        assert_eq!(
            st.values.get("active_time_msec"),
            Some(&RecordValue::Float(22.0))
        );
        assert_eq!(
            st.values.get("cached_time_msec"),
            Some(&RecordValue::Float(33.0))
        );
        assert_eq!(st.values.len(), 3, "v11..16 窗口只 3 个 float 字段");
        assert!(!st.values.contains_key("top_time_msec"));
        // 语义只放 path=app[{name}].state_time（经 record_id 确定性验证）
        let expect_id = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "package|com.example.app|10001",
            metric_name: "app.state_time",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "app[com.example.app].state_time")],
        });
        assert_eq!(st.id, expect_id);
    }

    /// v17 st 全字段：int 字段（top/foreground_service/top_sleeping/background）
    /// 输出 Int，float 字段（foreground/cached）输出 Float（显式转换）。
    #[test]
    fn st_v17_all_fields_int_types() {
        let recs = project(
            "9,0,i,vers,17,17,17\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,st,1,2,3,4,5,6\n",
        );
        let st = metric(&recs, "app.state_time");
        assert_eq!(st.values.len(), 6);
        assert_eq!(st.values.get("top_time_msec"), Some(&RecordValue::Int(1)));
        assert_eq!(
            st.values.get("foreground_service_time_msec"),
            Some(&RecordValue::Int(2))
        );
        assert_eq!(
            st.values.get("top_sleeping_time_msec"),
            Some(&RecordValue::Int(3))
        );
        assert_eq!(
            st.values.get("foreground_time_msec"),
            Some(&RecordValue::Float(4.0)),
            "float 字段即使整数词素也输出 Float"
        );
        assert_eq!(
            st.values.get("background_time_msec"),
            Some(&RecordValue::Int(5))
        );
        assert_eq!(
            st.values.get("cached_time_msec"),
            Some(&RecordValue::Float(6.0))
        );
        assert!(!st.values.contains_key("active_time_msec"));
    }

    #[test]
    fn process_rows_project_user_system_and_identity() {
        let recs = project(
            "9,0,i,vers,36,200,X,Y\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,pr,com.example.app:cognitionService,15.3,19.0,2.0,3,0,1\n\
9,10001,l,pr,com.example.app:cognitionService,1.0,2.0,1.0,1,1,0\n\
9,10001,l,pr,com.example.app:other,1.0,2.0,1.0,1,0,0\n",
        );
        let process = metric(&recs, "app.process_cpu");
        // P2-5a：entity 追加进程名，同 (pkg,uid) 多进程各自独立成键。
        assert_eq!(
            process.order_key.entity_key.0,
            "package|com.example.app|10001|com.example.app:cognitionService"
        );
        let procs: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.process_cpu")
            .collect();
        assert_eq!(procs.len(), 2, "两个进程名应产两条记录");
        assert_ne!(
            procs[0].order_key.entity_key, procs[1].order_key.entity_key,
            "不同进程名 entity_key 必须不同"
        );
        assert_eq!(
            process.values.get("name"),
            Some(&RecordValue::Str("com.example.app:cognitionService".into()))
        );
        assert_eq!(
            process.values.get("user_time_msec"),
            Some(&RecordValue::Float(16.3))
        );
        assert_eq!(
            process.values.get("system_time_msec"),
            Some(&RecordValue::Float(21.0))
        );
        assert_eq!(process.values.get("starts"), Some(&RecordValue::Float(4.0)));
    }

    /// v21 wl 同名合并：time/count 累加 Float、current/max 取最大 Int、
    /// total 首行初值含 -1 且后续仅非 -1 累加（-1+9=8，与旧 BH 一致）。
    #[test]
    fn wl_v21_same_name_merge_sum_max_total_minus_one() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,wl,W,10,f,2,5,7,-1,20,p,3,-1,4,-1,30,w,4,-1,-1,-1\n\
9,10001,l,wl,W,3,f,1,-1,4,9,4,p,1,8,-1,2,5,w,1,2,3,-1\n",
        );
        let wl = metric(&recs, "app.wakelock");
        assert_eq!(wl.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(wl.order_key.entity_key.0, "package|com.example.app|10001|W");
        assert_eq!(
            wl.values.get("full_time_msec"),
            Some(&RecordValue::Float(13.0))
        );
        assert_eq!(wl.values.get("full_count"), Some(&RecordValue::Float(3.0)));
        assert_eq!(
            wl.values.get("full_current_duration_msec"),
            Some(&RecordValue::Int(5)),
            "current 取最大 max(5,-1)"
        );
        assert_eq!(
            wl.values.get("full_max_duration_msec"),
            Some(&RecordValue::Int(7))
        );
        assert_eq!(
            wl.values.get("full_total_duration_msec"),
            Some(&RecordValue::Int(8)),
            "首行 -1 初值 + 后行 9 = 正数-1"
        );
        assert_eq!(
            wl.values.get("partial_time_msec"),
            Some(&RecordValue::Float(24.0))
        );
        assert_eq!(
            wl.values.get("partial_count"),
            Some(&RecordValue::Float(4.0))
        );
        assert_eq!(
            wl.values.get("partial_current_duration_msec"),
            Some(&RecordValue::Int(8))
        );
        assert_eq!(
            wl.values.get("partial_max_duration_msec"),
            Some(&RecordValue::Int(4))
        );
        assert_eq!(
            wl.values.get("partial_total_duration_msec"),
            Some(&RecordValue::Int(1))
        );
        assert_eq!(
            wl.values.get("window_time_msec"),
            Some(&RecordValue::Float(35.0))
        );
        assert_eq!(
            wl.values.get("window_count"),
            Some(&RecordValue::Float(5.0))
        );
        assert_eq!(
            wl.values.get("window_current_duration_msec"),
            Some(&RecordValue::Int(2))
        );
        assert_eq!(
            wl.values.get("window_max_duration_msec"),
            Some(&RecordValue::Int(3))
        );
        assert_eq!(
            wl.values.get("window_total_duration_msec"),
            Some(&RecordValue::Int(-1)),
            "后续 -1 不累加，保留首行 -1（raw 层 -1 不动）"
        );
        assert_eq!(wl.values.len(), 16);
        assert_eq!(wl.values.get("name"), Some(&RecordValue::Str("W".into())));
    }

    /// v18 版本未提供字段（current/max/total）投影默认 Int(0)（proto 兼容默认）；
    /// 对照 v21 已登记字段 Missing 不补 0、跳过该值字段。
    #[test]
    fn wl_v18_unregistered_fields_project_default_zero() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,wl,W,10,f,2,20,p,3,30,w,4\n",
        );
        let wl = metric(&recs, "app.wakelock");
        assert_eq!(wl.values.len(), 16, "锁名 + 6 个实测字段 + 9 个投影默认 0");
        assert_eq!(
            wl.values.get("full_time_msec"),
            Some(&RecordValue::Float(10.0))
        );
        assert_eq!(
            wl.values.get("window_count"),
            Some(&RecordValue::Float(4.0))
        );
        for field in [
            "full_current_duration_msec",
            "full_max_duration_msec",
            "full_total_duration_msec",
            "partial_current_duration_msec",
            "partial_max_duration_msec",
            "partial_total_duration_msec",
            "window_current_duration_msec",
            "window_max_duration_msec",
            "window_total_duration_msec",
        ] {
            assert_eq!(
                wl.values.get(field),
                Some(&RecordValue::Int(0)),
                "v18 未登记 {field} → 投影默认 Int(0)"
            );
        }

        // 对照：v21 已登记字段 raw Missing → 跳过，不补 0
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,wl,W,10,f,2,5,7,-1,20,p,3,-1,4,-1,30,w\n",
        );
        let wl = metric(&recs, "app.wakelock");
        assert_eq!(wl.values.len(), 12, "锁名 + 窗口尾部缺失字段全部跳过");
        assert_eq!(
            wl.values.get("full_total_duration_msec"),
            Some(&RecordValue::Int(-1))
        );
        assert!(!wl.values.contains_key("window_count"));
        assert!(!wl.values.contains_key("window_total_duration_msec"));
    }

    /// 聚合键 uid+name：不同 name / 不同 uid 不合并，语义 path/name 各自独立。
    #[test]
    fn wl_different_name_or_uid_not_merged() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.other.app\n\
9,10001,l,wl,A,1,f,1,2,p,1,3,w,1\n\
9,10001,l,wl,B,4,f,1,5,p,1,6,w,1\n\
9,10002,l,wl,A,7,f,1,8,p,1,9,w,1\n",
        );
        let wls = metrics(&recs, "app.wakelock");
        assert_eq!(wls.len(), 3, "2 name × 2 uid 不合并出 3 条");
        assert_eq!(
            wls[0].values.get("full_time_msec"),
            Some(&RecordValue::Float(1.0))
        );
        assert_eq!(
            wls[1].values.get("full_time_msec"),
            Some(&RecordValue::Float(4.0))
        );
        assert_eq!(
            wls[2].values.get("full_time_msec"),
            Some(&RecordValue::Float(7.0))
        );
        let ids: BTreeSet<_> = wls.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids.len(), 3);
        // 语义 = path=app[{name}].wakelock[{name}] + name={name}（ID 反证）
        let expect_id = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "package|com.example.app|10001",
            metric_name: "app.wakelock",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "app[com.example.app].wakelock[A]"), ("name", "A")],
        });
        assert_eq!(wls[0].id, expect_id);
    }

    /// v36 的已登记 st/wl 行必须进入同一投影；既有指标不受影响。
    #[test]
    fn v36_projects_state_time_and_wakelock() {
        let recs = project(
            "9,0,i,vers,36,216,x,y\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,st,1,2,3\n\
9,10001,l,wl,A,1,f,2,3,4,5,6,p,7,8,9,10,11,bp,12,13,14,15,16,w,17,18,19,20\n\
9,0,l,dc,1,2,3,4\n",
        );
        assert!(metric(&recs, "app.state_time")
            .values
            .contains_key("foreground_time_msec"));
        assert_eq!(
            metric(&recs, "app.wakelock").values["background_partial_time_msec"],
            RecordValue::Float(11.0)
        );
        assert_eq!(
            metric(&recs, "battery.discharge")
                .values
                .get("lower_bound_pct"),
            Some(&RecordValue::Int(1)),
            "既有指标不变"
        );
    }

    /// 新记录 Envelope/ID 确定：两次投影 ID 逐条一致、全记录 ID 唯一、
    /// Envelope::validate 通过、kind=Aggregate。
    #[test]
    fn projected_st_wl_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,st,1,2,3,4,5,6\n\
9,10001,l,st,7,8,9,10,11,12\n\
9,10001,l,wl,A,1,f,1,2,3,4,5,p,1,2,3,4,6,w,1,2,3,4,7\n";
        let a = project(text);
        let b = project(text);
        let ids_a: Vec<_> = a.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "两次投影 ID 逐条一致");
        let unique: BTreeSet<_> = ids_a.iter().collect();
        assert_eq!(unique.len(), ids_a.len(), "全记录 ID 唯一");
        for r in &a {
            assert!(
                r.validate().is_ok(),
                "{} Envelope 无效",
                r.order_key.metric_name
            );
        }
        for r in a.iter().filter(|r| {
            matches!(
                r.order_key.metric_name.as_str(),
                "app.state_time" | "app.wakelock"
            )
        }) {
            assert_eq!(r.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(r.order_key.scope_key, "sv1|c|~|~|~");
            assert_eq!(
                r.time.map(|t| t.value_us),
                Some(0),
                "无 bt 时 time=0 与 app 投影一致"
            );
        }
    }
}

#[cfg(test)]
mod gble_projection {
    //! gble → records/v1 投影聚焦测试（2026-11-05）：仅 v11..21 gble 进入、
    //! 全值 Int（val_int 向零截断）、取最后一条 raw 记录不跨行累加、
    //! v36/其他 controller 不进入、Envelope/ID 确定。

    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([31; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "gble.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "gble.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn gble(recs: &[StandardRecord]) -> Option<&StandardRecord> {
        recs.iter()
            .find(|r| r.order_key.metric_name == "system.bluetooth_controller")
    }

    /// v16 四字段（idle,rx,tx_0,power）投影为 Int 值；metric/entity/semantic
    /// 契约（entity 空串、semantic 只放 path）经 record_id 反证。
    #[test]
    fn gble_v16_four_fields_project_as_int() {
        let recs = project(
            "9,0,i,vers,16,16,16\n\
9,0,l,gble,10,20,30,40\n",
        );
        let gb = gble(&recs).expect("missing system.bluetooth_controller");
        assert_eq!(gb.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(gb.order_key.entity_key.0, "");
        assert_eq!(gb.values.len(), 4);
        assert_eq!(gb.values.get("idle_time_msec"), Some(&RecordValue::Int(10)));
        assert_eq!(gb.values.get("rx_time_msec"), Some(&RecordValue::Int(20)));
        assert_eq!(gb.values.get("tx_0_time_msec"), Some(&RecordValue::Int(30)));
        assert_eq!(gb.values.get("power_mah"), Some(&RecordValue::Int(40)));
        assert!(gb.warnings.is_empty(), "warnings 与 system.battery 一致");
        assert_eq!(
            gb.time.map(|t| t.value_us),
            Some(0),
            "time 与 system.battery 一致"
        );
        assert_eq!(gb.order_key.scope_key, "sv1|c|~|~|~");
        let expect_id = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "",
            metric_name: "system.bluetooth_controller",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "system.global_bluetooth_controller")],
        });
        assert_eq!(gb.id, expect_id);
    }

    /// v18 多 tx 全展开（tx_i 编号保位）；gmcd 走独立 system.modem_controller
    /// 投影、不混入 gble 值（ble/mcd/wfcd 仅 v11..36 走 app.*_controller，另测）。
    #[test]
    fn gble_v18_multi_tx_kept_other_controllers_excluded() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gble,1,2,3,4,5,6\n\
9,1000,l,gmcd,7,8,9,10\n",
        );
        let gb = gble(&recs).expect("missing system.bluetooth_controller");
        assert_eq!(gb.values.len(), 6);
        assert_eq!(gb.values.get("idle_time_msec"), Some(&RecordValue::Int(1)));
        assert_eq!(gb.values.get("rx_time_msec"), Some(&RecordValue::Int(2)));
        assert_eq!(gb.values.get("power_mah"), Some(&RecordValue::Int(3)));
        assert_eq!(gb.values.get("tx_0_time_msec"), Some(&RecordValue::Int(4)));
        assert_eq!(gb.values.get("tx_1_time_msec"), Some(&RecordValue::Int(5)));
        assert_eq!(gb.values.get("tx_2_time_msec"), Some(&RecordValue::Int(6)));
        let metrics: BTreeSet<_> = recs
            .iter()
            .map(|r| r.order_key.metric_name.clone())
            .collect();
        assert!(
            metrics.iter().all(|m| matches!(
                m.as_str(),
                "checkin.meta"
                    | "power.use.app"
                    | "system.bluetooth_controller"
                    | "system.modem_controller"
            )),
            "gmcd 只走独立 system.modem_controller 投影，got {metrics:?}"
        );
        let modem = recs
            .iter()
            .find(|r| r.order_key.metric_name == "system.modem_controller")
            .expect("gmcd 应投影为 system.modem_controller");
        assert_eq!(
            modem.values.get("idle_time_msec"),
            Some(&RecordValue::Int(7))
        );
        assert_eq!(modem.values.get("power_mah"), Some(&RecordValue::Int(9)));
        assert_eq!(
            modem.values.get("tx_0_time_msec"),
            Some(&RecordValue::Int(10))
        );
        assert_eq!(
            gb.values.get("tx_0_time_msec"),
            Some(&RecordValue::Int(4)),
            "gmcd 的 tx 不得混入 gble"
        );
        assert_eq!(modem.values.len(), 4);
    }

    /// v17 raw 已按歧义规则交换后投影原样消费（不再交换）：无 gwfcd 单 tx 分支
    /// power/tx 已交换；有 gwfcd 分支未交换。两分支结果均按 raw 键名映射。
    #[test]
    fn gble_v17_swapped_raw_consumed_as_is() {
        // 无 gwfcd、tx 数=1 → raw 已交换：power_mah=40、tx_0_time_msec=30
        let recs = project(
            "9,0,i,vers,17,17,17\n\
9,0,l,gble,10,20,30,40\n",
        );
        let gb = gble(&recs).expect("missing system.bluetooth_controller");
        assert_eq!(gb.values.get("power_mah"), Some(&RecordValue::Int(40)));
        assert_eq!(gb.values.get("tx_0_time_msec"), Some(&RecordValue::Int(30)));

        // 有 gwfcd → raw 不交换：power_mah=30、tx_0_time_msec=40
        let recs = project(
            "9,0,i,vers,17,17,17\n\
9,0,l,gble,10,20,30,40\n\
9,0,l,gwfcd,1,1,1,1\n",
        );
        let gb = gble(&recs).expect("missing system.bluetooth_controller");
        assert_eq!(gb.values.get("power_mah"), Some(&RecordValue::Int(30)));
        assert_eq!(gb.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
    }

    /// raw Int/Float 一律 val_int 向零截断输出 Int（proto ControllerActivity
    /// int64 兼容边界）：1.9→1、2.5→2、-3.5→-3（向零而非 floor）、4.99→4。
    #[test]
    fn gble_float_values_truncate_toward_zero() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gble,1.9,2.5,-3.5,4.99\n",
        );
        let gb = gble(&recs).expect("missing system.bluetooth_controller");
        assert_eq!(gb.values.get("idle_time_msec"), Some(&RecordValue::Int(1)));
        assert_eq!(gb.values.get("rx_time_msec"), Some(&RecordValue::Int(2)));
        assert_eq!(gb.values.get("power_mah"), Some(&RecordValue::Int(-3)));
        assert_eq!(gb.values.get("tx_0_time_msec"), Some(&RecordValue::Int(4)));
        assert!(
            gb.values.values().all(|v| matches!(v, RecordValue::Int(_))),
            "全部输出 Int"
        );
    }

    /// 多条 raw gble 行取最后一条（替换语义）不跨行累加；字段缺失/非数值跳过
    /// 不补 0；最后一条没有有效 values 时不输出。
    #[test]
    fn gble_last_raw_record_wins_without_accumulation() {
        // 最后一条覆盖，不累加（10 而非 11）
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gble,1,2,3,4\n\
9,0,l,gble,10,20,30,40\n",
        );
        let gb = gble(&recs).expect("missing system.bluetooth_controller");
        assert_eq!(gb.values.get("idle_time_msec"), Some(&RecordValue::Int(10)));
        assert_eq!(gb.values.get("power_mah"), Some(&RecordValue::Int(30)));
        assert_eq!(gb.values.len(), 4);

        // 最后一条含非数值/空词素 → 该字段跳过不补 0、不回填前行值
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gble,1,2,3,4\n\
9,0,l,gble,7,garbage,,9\n",
        );
        let gb = gble(&recs).expect("missing system.bluetooth_controller");
        assert_eq!(gb.values.get("idle_time_msec"), Some(&RecordValue::Int(7)));
        assert_eq!(gb.values.get("tx_0_time_msec"), Some(&RecordValue::Int(9)));
        assert_eq!(gb.values.len(), 2);
        assert!(!gb.values.contains_key("rx_time_msec"));
        assert!(!gb.values.contains_key("power_mah"));

        // 最后一条无有效 values → 不输出
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gble,1,2,3,4\n\
9,0,l,gble,a,b,c,d\n",
        );
        assert!(gble(&recs).is_none(), "没有有效 values 不输出");
    }

    /// v36 不输出 system.bluetooth_controller（raw 层 restricted + 投影 gate
    /// 双保险，gble 仍仅 11..21）；同版本 gmcd/ble 等 controller 已进入投影
    /// （gmcd 11..36 走 system.modem_controller、ble/mcd/wfcd 11..36 走
    /// app.*_controller，C1 六列布局）。
    #[test]
    fn gble_v36_not_projected_while_others_enter() {
        let recs = project(
            "9,0,i,vers,36,216,x,y\n\
9,0,l,gble,1,2,3,4\n\
9,0,l,gmcd,5,6,7,8,9,10\n\
9,10001,l,ble,11,12,13,14,15,16\n",
        );
        assert!(
            gble(&recs).is_none(),
            "v36 不得输出 system.bluetooth_controller"
        );
        let gm = recs
            .iter()
            .find(|r| r.order_key.metric_name == "system.modem_controller")
            .expect("v36 gmcd 应投影");
        assert_eq!(
            gm.values.get("monitored_rail_charge_consumed_mah"),
            Some(&RecordValue::Int(8))
        );
        assert_eq!(gm.values.get("tx_0_time_msec"), Some(&RecordValue::Int(9)));
        let ble = recs
            .iter()
            .find(|r| r.order_key.metric_name == "app.bluetooth_controller")
            .expect("v36 ble 应投影");
        assert_eq!(
            ble.values.get("monitored_rail_charge_consumed_mah"),
            Some(&RecordValue::Int(14))
        );
    }

    /// 新记录 Envelope/ID 确定：两次投影 ID 逐条一致、全记录 ID 唯一、
    /// Envelope::validate 通过、kind=Aggregate。
    #[test]
    fn projected_gble_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,18,18,18\n\
9,0,l,gble,1,2,3,4,5\n\
9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400,500,600,700\n";
        let a = project(text);
        let b = project(text);
        let ids_a: Vec<_> = a.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "两次投影 ID 逐条一致");
        let unique: BTreeSet<_> = ids_a.iter().collect();
        assert_eq!(unique.len(), ids_a.len(), "全记录 ID 唯一");
        for r in &a {
            assert!(
                r.validate().is_ok(),
                "{} Envelope 无效",
                r.order_key.metric_name
            );
        }
        let gb = gble(&a).expect("missing system.bluetooth_controller");
        assert_eq!(gb.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(
            gb.time.map(|t| t.value_us),
            Some(1411399763148000),
            "time 与 system.battery 一致（start_clock×1000）"
        );
    }
}

#[cfg(test)]
mod gmcd_projection {
    //! gmcd → records/v1 投影聚焦测试（2026-11-05，P17 更新）：v11..36 输出
    //! system.modem_controller（v37+/无有效 vers 不输出）；system 级空 entity（行 uid 不参与）；
    //! 重复行最后覆盖不累加；全值 Int（向零截断）；tx 按编号保位、不补缺失 level；
    //! 缺失/非数值不补 0；gwfcd/gwfl 不因 gmcd 进入投影。

    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([53; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "gmcd.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "gmcd.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn gmcd(recs: &[StandardRecord]) -> Option<&StandardRecord> {
        recs.iter()
            .find(|r| r.order_key.metric_name == "system.modem_controller")
    }

    /// v11/v21 正向完整字段：metric/entity/kind/semantic 契约（经 record_id 反证）
    /// 与 idle/rx/power/tx 编号值。
    #[test]
    fn gmcd_v11_v21_full_fields_system_contract() {
        for vers in [11, 21] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},{vers},{vers}\n\
9,0,l,gmcd,10,20,30,40,50\n"
            ));
            let m =
                gmcd(&recs).unwrap_or_else(|| panic!("v{vers} missing system.modem_controller"));
            assert_eq!(m.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(m.order_key.entity_key.0, "");
            assert_eq!(m.order_key.scope_key, "sv1|c|~|~|~");
            assert_eq!(m.time.map(|t| t.value_us), Some(0));
            assert!(m.warnings.is_empty());
            assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(10)));
            assert_eq!(m.values.get("rx_time_msec"), Some(&RecordValue::Int(20)));
            assert_eq!(m.values.get("power_mah"), Some(&RecordValue::Int(30)));
            assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
            assert_eq!(m.values.get("tx_1_time_msec"), Some(&RecordValue::Int(50)));
            assert_eq!(m.values.len(), 5);
            let expect_id = record_id_v1(&RecordIdInputs {
                source_id: &sid(),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "",
                metric_name: "system.modem_controller",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "system.global_modem_controller")],
            });
            assert_eq!(m.id, expect_id, "v{vers} semantic/identity 只有 path");
        }
    }

    /// 重复 gmcd 行：后一个成功行整体替换、不累加（BH system.X = d 语义）。
    #[test]
    fn gmcd_duplicate_rows_last_wins_without_accumulation() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gmcd,1,2,3,4\n\
9,0,l,gmcd,10,20,30,40\n",
        );
        let m = gmcd(&recs).expect("missing system.modem_controller");
        assert_eq!(
            m.values.get("idle_time_msec"),
            Some(&RecordValue::Int(10)),
            "最后一条覆盖，不与前一条累加（11）"
        );
        assert_eq!(m.values.get("power_mah"), Some(&RecordValue::Int(30)));
        assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
        assert_eq!(m.values.len(), 4);
    }

    /// 非 0 行 uid 仍投影为 system 级空 entity（BH 对 gmcd 忽略 uid）。
    #[test]
    fn gmcd_non_zero_uid_still_system_empty_entity() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,1000,l,gmcd,1,2,3,4\n",
        );
        let m = gmcd(&recs).expect("missing system.modem_controller");
        assert_eq!(m.order_key.entity_key.0, "");
        assert_eq!(
            m.id,
            record_id_v1(&RecordIdInputs {
                source_id: &sid(),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "",
                metric_name: "system.modem_controller",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "system.global_modem_controller")],
            }),
            "行 uid 不参与实体归属/身份"
        );
    }

    /// v37+ 与无有效 vers 不输出（gmcd gate 11..36；v37+ raw C0 回退只是兼容
    /// 现状，不登记支持、不投影）。
    #[test]
    fn gmcd_v37_or_no_vers_not_projected() {
        for header in ["9,0,i,vers,37,37,37\n", "9,0,i,vers,40,40,40\n", ""] {
            let recs = project(&format!("{header}9,0,l,gmcd,1,2,3,4\n"));
            assert!(
                gmcd(&recs).is_none(),
                "header={header:?} 不得输出 system.modem_controller"
            );
        }
    }

    /// 字段缺失/非数值跳过不补 0；最后一条无有效 values → 不输出。
    #[test]
    fn gmcd_missing_or_non_numeric_not_zero_filled() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gmcd,1,2,3,4\n\
9,0,l,gmcd,7,garbage,,9\n",
        );
        let m = gmcd(&recs).expect("missing system.modem_controller");
        assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(7)));
        assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(9)));
        assert_eq!(m.values.len(), 2);
        assert!(!m.values.contains_key("rx_time_msec"), "非数值不补 0");
        assert!(!m.values.contains_key("power_mah"), "缺失不补 0");

        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gmcd,1,2,3,4\n\
9,0,l,gmcd,a,b,c,d\n",
        );
        assert!(gmcd(&recs).is_none(), "没有有效 values 不输出");
    }

    /// tx 按编号命名保位：稀疏 level 不补缺失位、不重排语义；整数值向零截断。
    #[test]
    fn gmcd_tx_levels_indexed_without_filling_gaps() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,l,gmcd,1.9,2.5,-3.5,4.99,6,0.5\n",
        );
        let m = gmcd(&recs).expect("missing system.modem_controller");
        assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(1)));
        assert_eq!(m.values.get("rx_time_msec"), Some(&RecordValue::Int(2)));
        assert_eq!(m.values.get("power_mah"), Some(&RecordValue::Int(-3)));
        assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(4)));
        assert_eq!(m.values.get("tx_1_time_msec"), Some(&RecordValue::Int(6)));
        assert_eq!(m.values.get("tx_2_time_msec"), Some(&RecordValue::Int(0)));
        assert_eq!(m.values.len(), 6, "不额外补缺 level");
        assert!(m.values.values().all(|v| matches!(v, RecordValue::Int(_))));
    }

    /// gwfcd/gwfl 不因 gmcd 进入投影；gble 投影不受 gmcd 影响。
    #[test]
    fn gwfcd_gwfl_not_projected_alongside_gmcd() {
        let recs = project(
            "9,0,i,vers,16,16,16\n\
9,0,l,gmcd,1,2,3,4\n\
9,0,l,gwfcd,5,6,7,8\n\
9,0,l,gwfl,9,10,11,12,13\n",
        );
        assert!(gmcd(&recs).is_some());
        let metrics: BTreeSet<_> = recs
            .iter()
            .map(|r| r.order_key.metric_name.clone())
            .collect();
        assert_eq!(
            metrics,
            BTreeSet::from([
                "checkin.meta".to_string(),
                "power.use.app".to_string(),
                "system.modem_controller".to_string(),
            ]),
            "gwfcd/gwfl 不得投影，gble 也无 raw 行参与"
        );
        assert!(
            !metrics
                .iter()
                .any(|m| m.contains("wifi") || m == "system.bluetooth_controller"),
            "gwfcd 不得派生 system.wifi_controller/app.wifi"
        );
        let m = gmcd(&recs).unwrap();
        assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(1)));
        assert_eq!(m.values.get("power_mah"), Some(&RecordValue::Int(3)));
        assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(4)));
    }
}

#[cfg(test)]
mod app_controller_projection {
    //! ble/mcd/wfcd → app.bluetooth_controller/app.modem_controller/
    //! app.wifi_controller 投影聚焦测试（2026-11-05，P17 更新）：三类别两行聚合、
    //! tx 分位不混、UID/类别隔离、逐行截断后累加、v11..36 输出 v37/无 vers 不输出、
    //! entity/path/record_id、tx level 失配整组不输出、wfcd 无额外 app.wifi。

    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([47; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "app-ctl.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "app-ctl.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn metric<'a>(recs: &'a [StandardRecord], name: &str) -> &'a StandardRecord {
        recs.iter()
            .find(|r| r.order_key.metric_name == name)
            .unwrap_or_else(|| panic!("missing record {name}"))
    }

    fn find<'a>(recs: &'a [StandardRecord], name: &str, entity: &str) -> &'a StandardRecord {
        recs.iter()
            .find(|r| r.order_key.metric_name == name && r.order_key.entity_key.0 == entity)
            .unwrap_or_else(|| panic!("missing record {name} {entity}"))
    }

    fn has(recs: &[StandardRecord], name: &str) -> bool {
        recs.iter().any(|r| r.order_key.metric_name == name)
    }

    /// 三类别各两行聚合：按 (uid,类别) 分组跨行累加，tx_0/tx_1 分位各自
    /// 累加不混位；全值 Int。
    #[test]
    fn three_categories_two_rows_aggregate_tx_levels() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,ble,1,2,3,10,20\n\
9,10001,l,ble,4,5,6,30,40\n\
9,10001,l,mcd,1,1,1,7,8\n\
9,10001,l,mcd,2,2,2,9,10\n\
9,10001,l,wfcd,10,20,30,1,2\n\
9,10001,l,wfcd,40,50,60,3,4\n",
        );
        let ble = metric(&recs, "app.bluetooth_controller");
        assert_eq!(ble.values.get("idle_time_msec"), Some(&RecordValue::Int(5)));
        assert_eq!(ble.values.get("rx_time_msec"), Some(&RecordValue::Int(7)));
        assert_eq!(ble.values.get("power_mah"), Some(&RecordValue::Int(9)));
        assert_eq!(
            ble.values.get("tx_0_time_msec"),
            Some(&RecordValue::Int(40)),
            "tx_0 分位独立累加 10+30"
        );
        assert_eq!(
            ble.values.get("tx_1_time_msec"),
            Some(&RecordValue::Int(60)),
            "tx_1 分位独立累加 20+40"
        );
        assert!(
            ble.values
                .values()
                .all(|v| matches!(v, RecordValue::Int(_))),
            "全部输出 Int"
        );
        let mcd = metric(&recs, "app.modem_controller");
        assert_eq!(mcd.values.get("idle_time_msec"), Some(&RecordValue::Int(3)));
        assert_eq!(mcd.values.get("rx_time_msec"), Some(&RecordValue::Int(3)));
        assert_eq!(mcd.values.get("power_mah"), Some(&RecordValue::Int(3)));
        assert_eq!(
            mcd.values.get("tx_0_time_msec"),
            Some(&RecordValue::Int(16))
        );
        assert_eq!(
            mcd.values.get("tx_1_time_msec"),
            Some(&RecordValue::Int(18))
        );
        let wifi = metric(&recs, "app.wifi_controller");
        assert_eq!(
            wifi.values.get("idle_time_msec"),
            Some(&RecordValue::Int(50))
        );
        assert_eq!(wifi.values.get("rx_time_msec"), Some(&RecordValue::Int(70)));
        assert_eq!(wifi.values.get("power_mah"), Some(&RecordValue::Int(90)));
        assert_eq!(
            wifi.values.get("tx_0_time_msec"),
            Some(&RecordValue::Int(4))
        );
        assert_eq!(
            wifi.values.get("tx_1_time_msec"),
            Some(&RecordValue::Int(6))
        );
    }

    /// UID/类别隔离：不同 UID 同类别、同 UID 不同类别互不合并。
    #[test]
    fn uid_and_category_isolation() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.example.other\n\
9,10001,l,ble,1,1,1,1\n\
9,10001,l,ble,2,2,2,2\n\
9,10002,l,ble,10,10,10,10\n\
9,10001,l,mcd,100,100,100,100\n",
        );
        let ble_a = find(
            &recs,
            "app.bluetooth_controller",
            "package|com.example.app|10001",
        );
        assert_eq!(
            ble_a.values.get("idle_time_msec"),
            Some(&RecordValue::Int(3)),
            "同 UID 同类别两行累加"
        );
        let ble_b = find(
            &recs,
            "app.bluetooth_controller",
            "package|com.example.other|10002",
        );
        assert_eq!(
            ble_b.values.get("idle_time_msec"),
            Some(&RecordValue::Int(10)),
            "不同 UID 不合并"
        );
        let mcd_a = find(
            &recs,
            "app.modem_controller",
            "package|com.example.app|10001",
        );
        assert_eq!(
            mcd_a.values.get("idle_time_msec"),
            Some(&RecordValue::Int(100)),
            "不同类别不合并"
        );
        let projected: Vec<_> = recs
            .iter()
            .filter(|r| {
                matches!(
                    r.order_key.metric_name.as_str(),
                    "app.bluetooth_controller" | "app.modem_controller" | "app.wifi_controller"
                )
            })
            .collect();
        assert_eq!(projected.len(), 3, "两 UID × 两类别共 3 个 (uid,类别) 组");
    }

    /// 逐行 val_int（向零截断）后累加：1.9+2.5→3 非 4；缺失/非数值跳过
    /// 不补 0；全组无有效值不输出。
    #[test]
    fn per_row_truncation_then_sum_invalid_skipped() {
        // 1.9+2.5→3（逐行截断后相加；先相加后截断会得 4）
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,ble,1.9,0,0,0\n\
9,10001,l,ble,2.5,0,0,0\n",
        );
        let ble = metric(&recs, "app.bluetooth_controller");
        assert_eq!(
            ble.values.get("idle_time_msec"),
            Some(&RecordValue::Int(3)),
            "1.9+2.5 逐行截断后累加=3 非 4"
        );

        // 非数值跳过：tx_0 两行均无有效值 → 输出无 tx_0 键；其余字段照常累加
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,ble,5,6,7,N/A\n\
9,10001,l,ble,1,2,3,garbage\n",
        );
        let ble = metric(&recs, "app.bluetooth_controller");
        assert_eq!(ble.values.get("idle_time_msec"), Some(&RecordValue::Int(6)));
        assert_eq!(ble.values.get("rx_time_msec"), Some(&RecordValue::Int(8)));
        assert_eq!(ble.values.get("power_mah"), Some(&RecordValue::Int(10)));
        assert!(
            !ble.values.contains_key("tx_0_time_msec"),
            "无有效值不输出该字段、不补 0"
        );

        // 全组无有效值 → 不输出
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,ble,a,b,c,d\n",
        );
        assert!(!has(&recs, "app.bluetooth_controller"), "无有效值不输出");
    }

    /// 版本 gate：raw 无门（无有效 vers / v10 / v11 / v21 / v22 / v35 均产
    /// raw），records/v1 投影 11..36 输出三类 app.*（v34..36 行为 C1 六列）、
    /// v37 与无有效 vers 不输出。
    #[test]
    fn v11_v36_output_v37_and_no_vers_not() {
        let rows_c0 = "9,0,i,uid,10001,com.example.app\n\
9,10001,l,ble,1,2,3,4\n\
9,10001,l,mcd,1,2,3,4\n\
9,10001,l,wfcd,1,2,3,4\n";
        let rows_c1 = "9,0,i,uid,10001,com.example.app\n\
9,10001,l,ble,1,2,3,4,5,6\n\
9,10001,l,mcd,1,2,3,4,5,6\n\
9,10001,l,wfcd,1,2,3,4,5,6\n";
        let states: [Option<u32>; 9] = [
            None,
            Some(10),
            Some(11),
            Some(21),
            Some(22),
            Some(34),
            Some(35),
            Some(36),
            Some(37),
        ];
        for vers in states {
            let vers_line = vers
                .map(|v| format!("9,0,i,vers,{v},{v},{v}\n"))
                .unwrap_or_default();
            let rows = match vers {
                Some(34..=36) => rows_c1,
                _ => rows_c0,
            };
            let text = format!("{vers_line}{rows}");
            let source = sid();
            let parsed = parse_checkin_text(
                &text,
                &CheckinParseContext {
                    source_id: &source,
                    entry_name: "app-ctl.txt",
                },
            );
            for m in ["checkin.ble", "checkin.mcd", "checkin.wfcd"] {
                assert!(
                    parsed.records.iter().any(|r| r.order_key.metric_name == m),
                    "vers={vers:?} raw {m} 应存在"
                );
            }
            let recs = project(&text);
            let in_gate = matches!(vers, Some(11..=36));
            for m in [
                "app.bluetooth_controller",
                "app.modem_controller",
                "app.wifi_controller",
            ] {
                assert_eq!(has(&recs, m), in_gate, "vers={vers:?} {m} 投影");
            }
        }
    }

    /// entity/path/record_id 契约：entity=package|<name>|<uid>、semantic 只放
    /// path=app[<name>].bluetooth_controller，ID 走 build_projected 语义；
    /// Aggregate、time/scope/warnings 同 app.state_time。
    #[test]
    fn entity_path_record_id_contract() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,ble,1,2,3,4\n",
        );
        let ble = metric(&recs, "app.bluetooth_controller");
        assert_eq!(ble.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(ble.order_key.entity_key.0, "package|com.example.app|10001");
        assert_eq!(ble.order_key.scope_key, "sv1|c|~|~|~");
        assert_eq!(
            ble.time.map(|t| t.value_us),
            Some(0),
            "time 同 app.state_time"
        );
        assert!(ble.warnings.is_empty(), "warnings 同 app.state_time");
        let expect_id = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "package|com.example.app|10001",
            metric_name: "app.bluetooth_controller",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "app[com.example.app].bluetooth_controller")],
        });
        assert_eq!(ble.id, expect_id, "ID 走 build_projected 语义");
    }

    /// tx level 集合逐行不一致 → 该 (uid,类别) 整组不输出（保守无输出
    /// 边界，不宣称复刻 Go 整链报错，不做部分合并）；其他 (uid,类别)
    /// 不受影响。
    #[test]
    fn tx_level_mismatch_drops_whole_group() {
        // ble 两行 tx level {0,1} vs {0} → ble 整组不输出；mcd 不受影响
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,ble,1,2,3,10,20\n\
9,10001,l,ble,4,5,6,30\n\
9,10001,l,mcd,1,2,3,4\n",
        );
        assert!(
            !has(&recs, "app.bluetooth_controller"),
            "tx 失配整组不输出、不得部分合并"
        );
        assert!(
            has(&recs, "app.modem_controller"),
            "其他 (uid,类别) 不受影响"
        );

        // 行序无关：短行在前同样整组不输出
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,wfcd,4,5,6,30\n\
9,10001,l,wfcd,1,2,3,10,20\n",
        );
        assert!(!has(&recs, "app.wifi_controller"), "行序无关，整组不输出");
    }

    /// wfcd 只生成 app.wifi_controller，不额外生成 app.wifi。
    #[test]
    fn wfcd_no_extra_app_wifi() {
        let recs = project(
            "9,0,i,vers,18,18,18\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,wfcd,1,2,3,4,5\n",
        );
        assert!(has(&recs, "app.wifi_controller"));
        assert!(!has(&recs, "app.wifi"), "wfcd 不得额外生成 app.wifi");
        let wifi_metrics: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name.contains("wifi"))
            .collect();
        assert_eq!(
            wifi_metrics.len(),
            1,
            "wifi 相关投影只有 app.wifi_controller"
        );
    }
}

#[cfg(test)]
mod gwfcd_projection {
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = bh_domain::ids::Id32([54; 32]);
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "gwfcd.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "gwfcd.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }
    fn wifi(recs: &[StandardRecord]) -> Option<&StandardRecord> {
        recs.iter()
            .find(|r| r.order_key.metric_name == "system.wifi_controller")
    }
    #[test]
    fn v17_v21_full_fields_and_identity() {
        for vers in [17, 21] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},{vers},{vers}\n9,0,l,gwfcd,10,20,30,40,50\n"
            ));
            let m = wifi(&recs).expect("missing wifi controller");
            assert_eq!(m.values.len(), 5);
            for (key, value) in [
                ("idle_time_msec", 10),
                ("rx_time_msec", 20),
                ("power_mah", 30),
                ("tx_0_time_msec", 40),
                ("tx_1_time_msec", 50),
            ] {
                assert_eq!(m.values.get(key), Some(&RecordValue::Int(value)));
            }
            assert_eq!(m.order_key.entity_key.0, "");
            assert_eq!(m.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(
                m.id,
                record_id_v1(&RecordIdInputs {
                    source_id: &bh_domain::ids::Id32([54; 32]),
                    entry_name: None,
                    byte_offset: None,
                    line_no: None,
                    record_kind: RecordKind::Aggregate,
                    entity_key: "",
                    metric_name: "system.wifi_controller",
                    scope_key: "sv1|c|~|~|~",
                    semantic: &[("path", "system.global_wifi_controller")],
                })
            );
        }
    }
    #[test]
    fn version_window_excludes_unregistered_versions() {
        // v11/16（gwfcd<17 派生未放行）、v37+ 与无有效 vers 不投影；17..36 输出
        // （v34..36 行为 C1 六列）。
        for vers in [Some(11), Some(16), Some(37), None] {
            let header = vers
                .map(|v| format!("9,0,i,vers,{v},{v},{v}\n"))
                .unwrap_or_default();
            let recs = project(&format!("{header}9,0,l,gwfcd,1,2,3,4\n"));
            assert!(wifi(&recs).is_none(), "vers={vers:?} must not project");
        }
        for vers in [17, 21, 22, 33, 34, 36] {
            let header = if vers == 36 {
                "9,0,i,vers,36,216,x,y".to_string()
            } else {
                format!("9,0,i,vers,{vers},{vers},{vers}")
            };
            let row = if (34..=36).contains(&vers) {
                "9,0,l,gwfcd,1,2,3,4,5,6"
            } else {
                "9,0,l,gwfcd,1,2,3,4"
            };
            let recs = project(&format!("{header}\n{row}\n"));
            assert!(wifi(&recs).is_some(), "v{vers} must project");
        }
    }
    #[test]
    fn duplicate_last_wins_and_uid_is_ignored() {
        let recs =
            project("9,0,i,vers,18,18,18\n9,1000,l,gwfcd,1,2,3,4\n9,1000,l,gwfcd,10,20,30,40\n");
        let m = wifi(&recs).unwrap();
        assert_eq!(m.order_key.entity_key.0, "");
        assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(10)));
        assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
        assert_eq!(m.values.len(), 4);
    }
    #[test]
    fn missing_non_numeric_and_gwfl_boundaries() {
        let recs = project("9,0,i,vers,18,18,18\n9,0,l,gwfcd,1,2,3,4\n9,0,l,gwfcd,7,garbage,,9\n");
        let m = wifi(&recs).unwrap();
        assert_eq!(m.values.len(), 2);
        assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(7)));
        assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(9)));
        assert!(wifi(&project("9,0,i,vers,18,18,18\n9,0,l,gwfcd,a,b,c,d\n")).is_none());
        assert!(wifi(&project("9,0,i,vers,17,17,17\n9,0,l,gwfl,1,2,3,4,5\n")).is_none());
    }
}

#[cfg(test)]
mod app_simple_counters {
    //! 六类简单 App 累计项（fg/vib/fla/cam/vid/aud）records/v1 投影测试
    //! （P5-M）：同 uid 同类多行累加、uid 隔离、两值均 Float、entity/path/
    //! record_id 契约、缺失/非数值不补 0、版本门 11..36。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = bh_domain::ids::Id32([42; 32]);
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "app-simple-counters.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "app-simple-counters.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn find<'a>(recs: &'a [StandardRecord], metric: &str) -> Option<&'a StandardRecord> {
        recs.iter().find(|r| r.order_key.metric_name == metric)
    }

    /// 六类齐全 + 累加 + uid 隔离 + 全 Float + entity/path/record_id 契约。
    #[test]
    fn app_simple_counters_accumulate_uid_isolation_and_identity() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.example.other\n\
9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400,500,600,700\n\
9,10001,l,fg,1000,2\n\
9,10001,l,fg,500,3\n\
9,10001,l,vib,200,1\n\
9,10001,l,vib,50,2\n\
9,10001,l,fla,50,1\n\
9,10001,l,fla,25,2\n\
9,10001,l,cam,300,2\n\
9,10001,l,cam,100,1\n\
9,10001,l,vid,700,4\n\
9,10001,l,vid,300,2\n\
9,10001,l,aud,900,5\n\
9,10001,l,aud,100,1\n\
9,10002,l,aud,60,1\n\
9,10002,l,aud,40,2\n",
        );
        let expected = [
            ("app.foreground", 1500.0, 5.0),
            ("app.vibrator", 250.0, 3.0),
            ("app.flashlight", 75.0, 3.0),
            ("app.camera", 400.0, 3.0),
            ("app.video", 1000.0, 6.0),
            ("app.audio", 1000.0, 6.0),
        ];
        for (metric, total, count) in expected {
            let m = find(&recs, metric).unwrap_or_else(|| panic!("missing {metric}"));
            assert_eq!(
                m.values.get("total_time_msec"),
                Some(&RecordValue::Float(total)),
                "{metric} total_time_msec 累加"
            );
            assert_eq!(
                m.values.get("count"),
                Some(&RecordValue::Float(count)),
                "{metric} count 必须输出 Float 而非 Int"
            );
            assert_eq!(m.values.len(), 2);
            assert_eq!(m.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(m.order_key.entity_key.0, "package|com.example.app|10001");
        }
        // uid 隔离：10002 独立 app.audio 记录，不与 10001 合并
        let aud10002 = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.audio")
            .find(|r| r.order_key.entity_key.0 == "package|com.example.other|10002")
            .expect("uid10002 app.audio");
        assert_eq!(
            aud10002.values.get("total_time_msec"),
            Some(&RecordValue::Float(100.0))
        );
        assert_eq!(aud10002.values.get("count"), Some(&RecordValue::Float(3.0)));
        // 每 uid 每类最多一条
        let aud10001: Vec<_> = recs
            .iter()
            .filter(|r| {
                r.order_key.metric_name == "app.audio"
                    && r.order_key.entity_key.0 == "package|com.example.app|10001"
            })
            .collect();
        assert_eq!(aud10001.len(), 1);
        // record_id 契约：semantic 仅 path
        let fg = find(&recs, "app.foreground").unwrap();
        assert_eq!(
            fg.id,
            record_id_v1(&RecordIdInputs {
                source_id: &bh_domain::ids::Id32([42; 32]),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "package|com.example.app|10001",
                metric_name: "app.foreground",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "app[com.example.app].foreground")],
            })
        );
    }

    /// 缺失/非数值字段跳过不补 0；values 只含实际提供的字段。
    #[test]
    fn app_simple_counters_missing_non_numeric_skipped_not_zero_filled() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,cam,300\n\
9,10001,l,vid,700,oops\n",
        );
        let cam = find(&recs, "app.camera").expect("app.camera");
        assert_eq!(cam.values.len(), 1);
        assert_eq!(
            cam.values.get("total_time_msec"),
            Some(&RecordValue::Float(300.0))
        );
        assert!(!cam.values.contains_key("count"), "缺失不补 0");
        let vid = find(&recs, "app.video").expect("app.video");
        assert_eq!(vid.values.len(), 1);
        assert!(!vid.values.contains_key("count"), "非数值跳过不补 0");
        // 全非数值 → 无有效值不输出
        let recs = project("9,0,i,vers,21,21,21\n9,10001,l,fla,a,b\n");
        assert!(find(&recs, "app.flashlight").is_none());
    }

    /// 版本门：11/21/22/35 输出；无版本与 99 不输出六类投影。
    #[test]
    fn app_simple_counters_v11_v21_output_v22_v35_not() {
        for vers in [11, 21] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},{vers},{vers}\n9,10001,l,fg,1000,2\n"
            ));
            assert!(
                find(&recs, "app.foreground").is_some(),
                "v{vers} 必须输出 app.foreground"
            );
        }
        for vers in [22, 35] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},{vers},{vers}\n9,10001,l,fg,1000,2\n"
            ));
            assert!(
                find(&recs, "app.foreground").is_some(),
                "v{vers} 已登记 fg 必须输出 app.foreground"
            );
        }
    }
}

#[cfg(test)]
mod app_cpu_projection {
    //! cpu 类别 records/v1 投影测试（P34）：同 uid 多行累加、uid 隔离、
    //! 三值均 Float（0 值保留）、entity/path/record_id 契约、缺失/非数值
    //! 不补 0、版本门 11..36（99/无版本不输出）。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = bh_domain::ids::Id32([42; 32]);
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "app-cpu.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "app-cpu.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn find<'a>(recs: &'a [StandardRecord], metric: &str) -> Option<&'a StandardRecord> {
        recs.iter().find(|r| r.order_key.metric_name == metric)
    }

    /// 累加 + uid 隔离 + 全 Float + entity/path/record_id 契约。
    #[test]
    fn app_cpu_accumulate_uid_isolation_and_identity() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.example.other\n\
9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400,500,600,700\n\
9,10001,l,cpu,1000,500,7\n\
9,10001,l,cpu,250,125,3\n\
9,10002,l,cpu,60,30,0\n",
        );
        let cpu10001 = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.cpu")
            .find(|r| r.order_key.entity_key.0 == "package|com.example.app|10001")
            .expect("uid10001 app.cpu");
        assert_eq!(
            cpu10001.values.get("user_time_ms"),
            Some(&RecordValue::Float(1250.0)),
            "user_time_ms 累加"
        );
        assert_eq!(
            cpu10001.values.get("system_time_ms"),
            Some(&RecordValue::Float(625.0)),
            "system_time_ms 累加"
        );
        assert_eq!(
            cpu10001.values.get("power_ma_ms"),
            Some(&RecordValue::Float(10.0)),
            "power_ma_ms 累加（原样投影）"
        );
        assert_eq!(cpu10001.values.len(), 3);
        assert_eq!(cpu10001.order_key.record_kind, RecordKind::Aggregate);
        // uid 隔离：10002 独立 app.cpu 记录，0 值保留
        let cpu10002 = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.cpu")
            .find(|r| r.order_key.entity_key.0 == "package|com.example.other|10002")
            .expect("uid10002 app.cpu");
        assert_eq!(
            cpu10002.values.get("user_time_ms"),
            Some(&RecordValue::Float(60.0))
        );
        assert_eq!(
            cpu10002.values.get("system_time_ms"),
            Some(&RecordValue::Float(30.0))
        );
        assert_eq!(
            cpu10002.values.get("power_ma_ms"),
            Some(&RecordValue::Float(0.0)),
            "0 值保留不跳过"
        );
        // 每 uid 最多一条
        let all_cpu: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.cpu")
            .collect();
        assert_eq!(all_cpu.len(), 2);
        // record_id 契约：semantic 仅 path
        assert_eq!(
            cpu10001.id,
            record_id_v1(&RecordIdInputs {
                source_id: &bh_domain::ids::Id32([42; 32]),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "package|com.example.app|10001",
                metric_name: "app.cpu",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "app[com.example.app].cpu")],
            })
        );
    }

    /// 缺失/非数值字段跳过不补 0；values 只含实际提供的字段。
    #[test]
    fn app_cpu_missing_non_numeric_skipped_not_zero_filled() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,cpu,300,150\n\
9,10001,l,cpu,700,oops,5\n",
        );
        let cpu = find(&recs, "app.cpu").expect("app.cpu");
        // 300+700=1000；system_time_ms 第二行非数值跳过 → 150；power=5
        assert_eq!(
            cpu.values.get("user_time_ms"),
            Some(&RecordValue::Float(1000.0))
        );
        assert_eq!(
            cpu.values.get("system_time_ms"),
            Some(&RecordValue::Float(150.0)),
            "非数值跳过不补 0"
        );
        assert_eq!(
            cpu.values.get("power_ma_ms"),
            Some(&RecordValue::Float(5.0)),
            "缺失不补 0"
        );
        assert_eq!(cpu.values.len(), 3);
        // 全非数值 → 无有效值不输出
        let recs = project("9,0,i,vers,21,21,21\n9,10001,l,cpu,a,b,c\n");
        assert!(find(&recs, "app.cpu").is_none());
    }

    /// 已登记 11..36 输出；99 与无 vers 不输出。
    #[test]
    fn app_cpu_registered_versions_output() {
        for vers in [11, 21] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},{vers},{vers}\n9,10001,l,cpu,1000,500,0\n"
            ));
            assert!(find(&recs, "app.cpu").is_some(), "v{vers} 必须输出 app.cpu");
        }
        for vers in [22, 35] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},{vers},{vers}\n9,10001,l,cpu,1000,500,0\n"
            ));
            assert!(find(&recs, "app.cpu").is_some(), "v{vers} 必须输出 app.cpu");
        }
        let recs = project("9,0,i,vers,99,99,99\n9,10001,l,cpu,1000,500,0\n");
        assert!(find(&recs, "app.cpu").is_none(), "未登记 v99 不输出");
        // 无 vers 行 → 无有效版本不输出
        let recs = project("9,10001,l,cpu,1000,500,0\n");
        assert!(find(&recs, "app.cpu").is_none(), "无 vers 不输出 app.cpu");
    }
}

#[cfg(test)]
mod app_awl_projection {
    //! awl 类别 records/v1 投影测试（P67，M3 首切）：同 uid 多行 i64 累加、
    //! uid 隔离、Int（0 值保留）、entity/path/record_id 契约、缺失/非数值
    //! 不补 0、版本门 35..=36（21/34/99/无 vers 不输出）、重复行累加。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = bh_domain::ids::Id32([42; 32]);
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "app-awl.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "app-awl.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn find<'a>(recs: &'a [StandardRecord], metric: &str) -> Option<&'a StandardRecord> {
        recs.iter().find(|r| r.order_key.metric_name == metric)
    }

    /// 累加 + uid 隔离 + 全 Int + entity/path/record_id 契约（0 值保留）。
    #[test]
    fn app_awl_accumulate_uid_isolation_and_identity() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.example.other\n\
9,0,l,bt,0,7200000,100,3600000,200,1411399763148,300,400,500,600,700,0\n\
9,10001,l,awl,1000,500\n\
9,10001,l,awl,250,125\n\
9,10002,l,awl,60,0\n",
        );
        let a1 = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.aggregated_wakelock")
            .find(|r| r.order_key.entity_key.0 == "package|com.example.app|10001")
            .expect("uid10001 app.aggregated_wakelock");
        assert_eq!(
            a1.values.get("total_time_msec"),
            Some(&RecordValue::Int(1250))
        );
        assert_eq!(a1.values.get("bg_time_msec"), Some(&RecordValue::Int(625)));
        assert_eq!(a1.values.len(), 2);
        assert_eq!(a1.order_key.record_kind, RecordKind::Aggregate);
        let a2 = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.aggregated_wakelock")
            .find(|r| r.order_key.entity_key.0 == "package|com.example.other|10002")
            .expect("uid10002");
        assert_eq!(
            a2.values.get("total_time_msec"),
            Some(&RecordValue::Int(60))
        );
        assert_eq!(
            a2.values.get("bg_time_msec"),
            Some(&RecordValue::Int(0)),
            "0 值保留"
        );
        let all: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.aggregated_wakelock")
            .collect();
        assert_eq!(all.len(), 2);
        assert_eq!(
            a1.id,
            record_id_v1(&RecordIdInputs {
                source_id: &bh_domain::ids::Id32([42; 32]),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "package|com.example.app|10001",
                metric_name: "app.aggregated_wakelock",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "app[com.example.app].aggregated_wakelock")],
            })
        );
    }

    /// 缺失/非数值跳过不补 0；values 只含实际累加字段。
    #[test]
    fn app_awl_missing_non_numeric_skipped_not_zero_filled() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,awl,300\n\
9,10001,l,awl,700,oops\n",
        );
        let a = find(&recs, "app.aggregated_wakelock").expect("app.aggregated_wakelock");
        assert_eq!(
            a.values.get("total_time_msec"),
            Some(&RecordValue::Int(1000))
        );
        assert_eq!(a.values.get("bg_time_msec"), None, "缺失/非数值跳过不补 0");
        assert_eq!(a.values.len(), 1);
    }

    /// 全字段无有效值 → 不输出。
    #[test]
    fn app_awl_no_valid_values_no_record() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,awl,abc,def\n",
        );
        assert!(find(&recs, "app.aggregated_wakelock").is_none());
    }

    /// 版本门：35/36 输出；21/34/99/无 vers 不输出（raw 存在）。
    #[test]
    fn app_awl_v35_v36_output_v21_v34_v99_not() {
        for vers in [35, 36] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},200,SYNTHETIC,SYNTHETIC\n9,10001,l,awl,1000,500\n"
            ));
            assert!(
                find(&recs, "app.aggregated_wakelock").is_some(),
                "v{vers} 必须输出"
            );
        }
        for vers in [21, 34, 99] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},{vers},{vers}\n9,10001,l,awl,1000,500\n"
            ));
            assert!(
                find(&recs, "app.aggregated_wakelock").is_none(),
                "v{vers} 不得输出（raw 存在但投影门排除）"
            );
        }
        let recs = project("9,10001,l,awl,1000,500\n");
        assert!(find(&recs, "app.aggregated_wakelock").is_none());
    }

    /// 完全相同重复行均累加（raw 保留，投影跨行求和）。
    #[test]
    fn app_awl_duplicate_rows_accumulate() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,awl,5,5\n\
9,10001,l,awl,5,5\n",
        );
        let a = find(&recs, "app.aggregated_wakelock").expect("app.aggregated_wakelock");
        assert_eq!(a.values.get("total_time_msec"), Some(&RecordValue::Int(10)));
        assert_eq!(a.values.get("bg_time_msec"), Some(&RecordValue::Int(10)));
    }
}

#[cfg(test)]
mod app_ctf_gcf_projection {
    //! ctf/gcf 类别 records/v1 投影测试（P68，M3 次切）：type A 过滤＋per-uid
    //! 索引集守卫累加＋Int（0 值保留）＋entity/path/record_id 契约＋缺失/非数值
    //! 不补 0＋版本门 35..=36＋重复行累加；gcf 替换语义（取最后一条）＋
    //! freq_count＋system 级 entity 空串；ctf/gcf 独立车道（无 kHz 联接依赖）。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = bh_domain::ids::Id32([43; 32]);
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "app-ctf-gcf.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "app-ctf-gcf.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn find<'a>(recs: &'a [StandardRecord], metric: &str) -> Option<&'a StandardRecord> {
        recs.iter().find(|r| r.order_key.metric_name == metric)
    }

    /// type A 累加＋uid 隔离＋全 Int＋freq_count＋entity/path/record_id 契约。
    #[test]
    fn ctf_type_a_accumulate_uid_isolation_and_identity() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.example.other\n\
9,0,l,bt,0,7200000,100,3600000,200,1411399763148,300,400,500,600,700,0\n\
9,0,l,gcf,300000,600000\n\
9,10001,l,ctf,A,2,100,200,10,20\n\
9,10001,l,ctf,A,2,50,60,5,6\n\
9,10002,l,ctf,A,2,7,0,0,0\n",
        );
        let a1 = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.cpu_freq_time")
            .find(|r| r.order_key.entity_key.0 == "package|com.example.app|10001")
            .expect("uid10001 app.cpu_freq_time");
        assert_eq!(
            a1.values.get("total_time_msec_0"),
            Some(&RecordValue::Int(150))
        );
        assert_eq!(
            a1.values.get("total_time_msec_1"),
            Some(&RecordValue::Int(260))
        );
        assert_eq!(
            a1.values.get("screen_off_time_msec_0"),
            Some(&RecordValue::Int(15))
        );
        assert_eq!(
            a1.values.get("screen_off_time_msec_1"),
            Some(&RecordValue::Int(26))
        );
        assert_eq!(a1.values.get("freq_count"), Some(&RecordValue::Int(2)));
        assert_eq!(a1.values.len(), 5);
        assert_eq!(a1.order_key.record_kind, RecordKind::Aggregate);
        let a2 = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.cpu_freq_time")
            .find(|r| r.order_key.entity_key.0 == "package|com.example.other|10002")
            .expect("uid10002");
        assert_eq!(
            a2.values.get("total_time_msec_1"),
            Some(&RecordValue::Int(0)),
            "0 值保留"
        );
        assert_eq!(
            a2.values.get("screen_off_time_msec_0"),
            Some(&RecordValue::Int(0))
        );
        let all: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.cpu_freq_time")
            .collect();
        assert_eq!(all.len(), 2);
        assert_eq!(
            a1.id,
            record_id_v1(&RecordIdInputs {
                source_id: &bh_domain::ids::Id32([43; 32]),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "package|com.example.app|10001",
                metric_name: "app.cpu_freq_time",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "app[com.example.app].cpu_freq_time")],
            })
        );
    }

    /// procState 行（T/FS/F/B/TS/HW/C）不入投影；混合时仅 A 贡献。
    #[test]
    fn ctf_proc_state_rows_not_projected() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,ctf,T,1,50,5\n\
9,10001,l,ctf,B,1,70,7\n",
        );
        assert!(
            find(&recs, "app.cpu_freq_time").is_none(),
            "procState-only 不得投影"
        );
        let recs2 = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,ctf,A,1,100,10\n\
9,10001,l,ctf,T,1,50,5\n",
        );
        let a = find(&recs2, "app.cpu_freq_time").expect("A 行投影");
        assert_eq!(
            a.values.get("total_time_msec_0"),
            Some(&RecordValue::Int(100)),
            "仅 A 贡献，T 行不累加"
        );
    }

    /// 索引集守卫：同 uid A 行 freqCount 不一致 → 整组不输出（不部分合并）；
    /// 其他 uid 不受影响。
    #[test]
    fn ctf_guard_mismatch_suppresses_whole_uid_group() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.example.other\n\
9,10001,l,ctf,A,1,100,10\n\
9,10001,l,ctf,A,2,50,60,5,6\n\
9,10002,l,ctf,A,1,7,1\n",
        );
        let all: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.cpu_freq_time")
            .collect();
        assert_eq!(all.len(), 1, "uid10001 整组不输出");
        assert_eq!(
            all[0].order_key.entity_key.0,
            "package|com.example.other|10002"
        );
    }

    /// 缺失/非数值跳过不补 0；values 只含实际累加键＋freq_count。
    #[test]
    fn ctf_missing_non_numeric_skipped_not_zero_filled() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,ctf,A,2,100,200,10\n\
9,10001,l,ctf,A,2,50,oops,5,6\n",
        );
        let a = find(&recs, "app.cpu_freq_time").expect("app.cpu_freq_time");
        assert_eq!(
            a.values.get("total_time_msec_0"),
            Some(&RecordValue::Int(150))
        );
        assert_eq!(
            a.values.get("total_time_msec_1"),
            Some(&RecordValue::Int(200)),
            "第二行 oops 跳过，第一行 200 保留"
        );
        assert_eq!(
            a.values.get("screen_off_time_msec_0"),
            Some(&RecordValue::Int(15))
        );
        assert_eq!(
            a.values.get("screen_off_time_msec_1"),
            Some(&RecordValue::Int(6)),
            "第一行缺失跳过不补 0，第二行 6 保留"
        );
        assert_eq!(a.values.len(), 5);
    }

    /// 全值无有效数值 → 不输出。
    #[test]
    fn ctf_no_valid_values_no_record() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,ctf,A,1,abc,def\n",
        );
        assert!(find(&recs, "app.cpu_freq_time").is_none());
    }

    /// 版本门：35/36 输出；21/34/99/无 vers 不输出（raw 存在）。
    #[test]
    fn ctf_gcf_v35_v36_output_v21_v34_v99_not() {
        for vers in [35, 36] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,ctf,A,1,100,10\n9,0,l,gcf,300000\n"
            ));
            assert!(find(&recs, "app.cpu_freq_time").is_some(), "v{vers} ctf");
            assert!(
                find(&recs, "system.cpu_freq_table").is_some(),
                "v{vers} gcf"
            );
        }
        for vers in [21, 34, 99] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},{vers},{vers}\n\
9,10001,l,ctf,A,1,100,10\n9,0,l,gcf,300000\n"
            ));
            assert!(find(&recs, "app.cpu_freq_time").is_none(), "v{vers} ctf");
            assert!(
                find(&recs, "system.cpu_freq_table").is_none(),
                "v{vers} gcf"
            );
        }
        let recs = project("9,10001,l,ctf,A,1,100,10\n9,0,l,gcf,300000\n");
        assert!(find(&recs, "app.cpu_freq_time").is_none());
        assert!(find(&recs, "system.cpu_freq_table").is_none());
    }

    /// 完全相同重复行均累加。
    #[test]
    fn ctf_duplicate_rows_accumulate() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,ctf,A,1,5,1\n\
9,10001,l,ctf,A,1,5,1\n",
        );
        let a = find(&recs, "app.cpu_freq_time").expect("app.cpu_freq_time");
        assert_eq!(
            a.values.get("total_time_msec_0"),
            Some(&RecordValue::Int(10))
        );
        assert_eq!(
            a.values.get("screen_off_time_msec_0"),
            Some(&RecordValue::Int(2))
        );
    }

    /// gcf 投影：Int＋freq_count＋entity 空串＋path/record_id 契约。
    #[test]
    fn gcf_table_projection_and_identity() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,l,bt,0,7200000,100,3600000,200,1411399763148,300,400,500,600,700,0\n\
9,0,l,gcf,300000,600000,1200000\n",
        );
        let g = find(&recs, "system.cpu_freq_table").expect("system.cpu_freq_table");
        assert_eq!(g.order_key.entity_key.0, "");
        assert_eq!(g.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(g.values.get("freq_khz_0"), Some(&RecordValue::Int(300000)));
        assert_eq!(g.values.get("freq_khz_2"), Some(&RecordValue::Int(1200000)));
        assert_eq!(g.values.get("freq_count"), Some(&RecordValue::Int(3)));
        assert_eq!(g.values.len(), 4);
        assert_eq!(
            g.id,
            record_id_v1(&RecordIdInputs {
                source_id: &bh_domain::ids::Id32([43; 32]),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "",
                metric_name: "system.cpu_freq_table",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "system.global_cpu_freq_table")],
            })
        );
    }

    /// gcf 替换语义：取最后一条 raw（不累加）。
    #[test]
    fn gcf_last_row_replacement() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,l,gcf,300000,600000\n\
9,0,l,gcf,100000\n",
        );
        let g = find(&recs, "system.cpu_freq_table").expect("system.cpu_freq_table");
        assert_eq!(g.values.get("freq_khz_0"), Some(&RecordValue::Int(100000)));
        assert_eq!(g.values.get("freq_count"), Some(&RecordValue::Int(1)));
        assert_eq!(g.values.len(), 2, "最后一条整体替换，不累加");
    }

    /// gcf 非数值跳过；全无有效值不输出。
    #[test]
    fn gcf_non_numeric_skipped_and_no_valid_no_record() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,l,gcf,300000,abc\n",
        );
        let g = find(&recs, "system.cpu_freq_table").expect("system.cpu_freq_table");
        assert_eq!(g.values.get("freq_khz_0"), Some(&RecordValue::Int(300000)));
        assert_eq!(g.values.get("freq_count"), Some(&RecordValue::Int(1)));
        assert_eq!(g.values.len(), 2);
        let recs2 = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,l,gcf,abc,def\n",
        );
        assert!(find(&recs2, "system.cpu_freq_table").is_none());
    }

    /// ctf/gcf 独立车道：ctf 无 gcf 仍投影（索引键，无 kHz 联接依赖）；
    /// gcf 无 ctf 仍投影（mate40p ctf=0/gcf=1 实证形状）。
    #[test]
    fn ctf_gcf_independent_lanes() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,ctf,A,1,100,10\n",
        );
        assert!(find(&recs, "app.cpu_freq_time").is_some());
        assert!(find(&recs, "system.cpu_freq_table").is_none());
        let recs2 = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,l,gcf,300000\n",
        );
        assert!(find(&recs2, "system.cpu_freq_table").is_some());
        assert!(find(&recs2, "app.cpu_freq_time").is_none());
    }

    /// jbc 投影（P69）：per-(uid,name) 累加（重复行求和）＋Int＋entity/path/
    /// record_id 契约（name 原样进 path，semantic 参与身份）。
    #[test]
    fn jbc_per_uid_name_accumulate_and_identity() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,i,uid,10001,com.example.app\n\
9,0,l,bt,0,7200000,100,3600000,200,1411399763148,300,400,500,600,700,0\n\
9,10001,l,jbc,\"com.example.app/.JobA\",9,0,0,1,0,0,0,0,0,0,0,0\n\
9,10001,l,jbc,\"com.example.app/.JobA\",9,0,0,1,0,0,0,0,0,0,0,0\n",
        );
        let jc: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.job_completion")
            .collect();
        assert_eq!(jc.len(), 1);
        let a = jc[0];
        assert_eq!(a.order_key.entity_key.0, "package|com.example.app|10001");
        assert_eq!(a.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(
            a.values.get("stop_reason_count_0"),
            Some(&RecordValue::Int(18))
        );
        assert_eq!(
            a.values.get("stop_reason_count_3"),
            Some(&RecordValue::Int(2))
        );
        assert_eq!(
            a.values.get("stop_reason_count_11"),
            Some(&RecordValue::Int(0))
        );
        assert_eq!(a.values.len(), 12);
        assert_eq!(
            a.id,
            record_id_v1(&RecordIdInputs {
                source_id: &bh_domain::ids::Id32([43; 32]),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "package|com.example.app|10001",
                metric_name: "app.job_completion",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "app.job_completion[com.example.app/.JobA]")],
            })
        );
    }

    /// 同 uid 不同 job（不同 K）独立成组：K 变长不串组；多 job 身份唯一。
    #[test]
    fn jbc_variable_k_groups_independent() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,jbc,\"com.example.app/.JobA\",9,0,0,1,0,0,0,0,0,0,0,0\n\
9,10001,l,jbc,\"com.example.app/.JobB\",0,1,0,0,0,0,0,0,0,0,1\n",
        );
        let jc: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.job_completion")
            .collect();
        assert_eq!(jc.len(), 2);
        assert_ne!(jc[0].id, jc[1].id);
        let a = jc
            .iter()
            .find(|r| r.values.len() == 12)
            .expect("K=12 group");
        let b = jc
            .iter()
            .find(|r| r.values.len() == 11)
            .expect("K=11 group");
        assert_eq!(
            a.values.get("stop_reason_count_0"),
            Some(&RecordValue::Int(9))
        );
        assert_eq!(
            b.values.get("stop_reason_count_10"),
            Some(&RecordValue::Int(1))
        );
    }

    /// 索引集守卫：同 (uid,name) 行 K 不一致→整组不输出（不部分合并）；
    /// 其余组不受影响。
    #[test]
    fn jbc_guard_mismatch_suppresses_whole_group() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,i,uid,10002,com.example.two\n\
9,10002,l,jbc,\"com.example.two/.JobC\",1,0,0,0,0,0,0,0,0,0,0,0\n\
9,10002,l,jbc,\"com.example.two/.JobC\",0,1,0,0,0,0,0,0,0,0,1\n\
9,10002,l,jbc,\"com.example.two/.JobD\",0,0,3,0,0,0,0,0,0,0,0,0\n",
        );
        let jc: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.job_completion")
            .collect();
        assert_eq!(jc.len(), 1, "JobC 守卫整组不输出，JobD 保留");
        assert_eq!(
            jc[0].values.get("stop_reason_count_2"),
            Some(&RecordValue::Int(3))
        );
    }

    /// 非数值跳过不补 0（键不输出）；float val_int 向零截断；0 值保留。
    #[test]
    fn jbc_non_numeric_skipped_zero_kept() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10002,l,jbc,\"j\",x,1.9,,3,0,0,0,0,0,0,0,0\n",
        );
        let a = find(&recs, "app.job_completion").expect("app.job_completion");
        assert_eq!(a.values.get("stop_reason_count_0"), None);
        assert_eq!(
            a.values.get("stop_reason_count_1"),
            Some(&RecordValue::Int(1))
        );
        assert_eq!(a.values.get("stop_reason_count_2"), None);
        assert_eq!(
            a.values.get("stop_reason_count_3"),
            Some(&RecordValue::Int(3))
        );
        assert_eq!(
            a.values.get("stop_reason_count_4"),
            Some(&RecordValue::Int(0))
        );
        assert_eq!(a.values.len(), 10);
    }

    /// 仅 name 无计数→无有效值不输出；版本门 35/36 输出，21/34/99/无 vers
    /// 不输出（raw 存在）。
    #[test]
    fn jbc_name_only_no_record_and_version_gate() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,jbc,\"com.example.app/.JobE\"\n",
        );
        assert!(find(&recs, "app.job_completion").is_none());
        for vers in ["35", "36"] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},200,SYNTHETIC,SYNTHETIC\n9,10001,l,jbc,\"j\",1,0\n"
            ));
            assert!(
                find(&recs, "app.job_completion").is_some(),
                "vers {vers} 必须输出"
            );
        }
        for vers in ["21", "34", "99"] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},200,SYNTHETIC,SYNTHETIC\n9,10001,l,jbc,\"j\",1,0\n"
            ));
            assert!(
                find(&recs, "app.job_completion").is_none(),
                "vers {vers} 不得输出"
            );
        }
        let recs = project("9,10001,l,jbc,\"j\",1,0\n");
        assert!(
            find(&recs, "app.job_completion").is_none(),
            "无 vers 不得输出"
        );
    }

    /// fgs 投影（P69）：per-uid Int 累加（短行缺失跳过/非数值跳过/重复行求和）
    /// ＋entity/path 契约。
    #[test]
    fn fgs_per_uid_accumulate_int_and_identity() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,i,uid,10001,com.example.app\n\
9,0,l,bt,0,7200000,100,3600000,200,1411399763148,300,400,500,600,700,0\n\
9,10001,l,fgs,67550062,3\n\
9,10001,l,fgs,100,2\n\
9,10001,l,fgs,50\n\
9,10001,l,fgs,abc,1\n",
        );
        let f = find(&recs, "app.foreground_service").expect("app.foreground_service");
        assert_eq!(f.order_key.entity_key.0, "package|com.example.app|10001");
        assert_eq!(
            f.values.get("total_time_msec"),
            Some(&RecordValue::Int(67550212))
        );
        assert_eq!(f.values.get("count"), Some(&RecordValue::Int(6)));
        assert_eq!(f.values.len(), 2);
        assert_eq!(
            f.id,
            record_id_v1(&RecordIdInputs {
                source_id: &bh_domain::ids::Id32([43; 32]),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "package|com.example.app|10001",
                metric_name: "app.foreground_service",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "app[com.example.app].foreground_service")],
            })
        );
    }

    /// fgs 版本门：35/36 输出；21/34/99/无 vers 不输出（raw 存在）。
    #[test]
    fn fgs_version_gate() {
        for vers in ["35", "36"] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},200,SYNTHETIC,SYNTHETIC\n9,10001,l,fgs,100,2\n"
            ));
            assert!(
                find(&recs, "app.foreground_service").is_some(),
                "vers {vers}"
            );
        }
        for vers in ["21", "34", "99"] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},200,SYNTHETIC,SYNTHETIC\n9,10001,l,fgs,100,2\n"
            ));
            assert!(
                find(&recs, "app.foreground_service").is_none(),
                "vers {vers}"
            );
        }
        let recs = project("9,10001,l,fgs,100,2\n");
        assert!(find(&recs, "app.foreground_service").is_none());
    }

    /// wmct 投影（P69）：末行替换＋Int＋entity 空串＋path/record_id；0,0 有效
    /// 输出；全无有效值不输出；版本门。
    #[test]
    fn wmct_last_row_replacement_and_identity() {
        let recs = project(
            "9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n\
9,0,l,bt,0,7200000,100,3600000,200,1411399763148,300,400,500,600,700,0\n\
9,0,l,wmct,100,2\n\
9,0,l,wmct,0,0\n\
9,0,l,wmct,76593,2\n",
        );
        let w = find(&recs, "system.wifi_multicast").expect("system.wifi_multicast");
        assert_eq!(w.order_key.entity_key.0, "");
        assert_eq!(
            w.values.get("total_time_msec"),
            Some(&RecordValue::Int(76593))
        );
        assert_eq!(w.values.get("count"), Some(&RecordValue::Int(2)));
        assert_eq!(w.values.len(), 2);
        assert_eq!(
            w.id,
            record_id_v1(&RecordIdInputs {
                source_id: &bh_domain::ids::Id32([43; 32]),
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: "",
                metric_name: "system.wifi_multicast",
                scope_key: "sv1|c|~|~|~",
                semantic: &[("path", "system.wifi_multicast_total")],
            })
        );
        let zero = project("9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n9,0,l,wmct,0,0\n");
        let wz = find(&zero, "system.wifi_multicast").expect("0,0 有效输出");
        assert_eq!(wz.values.get("total_time_msec"), Some(&RecordValue::Int(0)));
        let none = project("9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n9,0,l,wmct,abc,def\n");
        assert!(find(&none, "system.wifi_multicast").is_none());
        for vers in ["21", "34", "99"] {
            let recs = project(&format!(
                "9,0,i,vers,{vers},200,SYNTHETIC,SYNTHETIC\n9,0,l,wmct,76593,2\n"
            ));
            assert!(
                find(&recs, "system.wifi_multicast").is_none(),
                "vers {vers}"
            );
        }
    }

    /// 三标签独立车道：jbc 无 fgs/wmct 仍投影；fgs 无 jbc 仍投影；wmct 独立
    /// （cheetah fgs=0/jbc=83/wmct=1 实证形状）。
    #[test]
    fn jbc_fgs_wmct_independent_lanes() {
        let recs = project(
            "9,0,i,vers,36,200,SYNTHETIC,SYNTHETIC\n\
9,10001,l,jbc,\"j\",1,0\n\
9,0,l,wmct,76593,2\n",
        );
        assert!(find(&recs, "app.job_completion").is_some());
        assert!(find(&recs, "app.foreground_service").is_none());
        assert!(find(&recs, "system.wifi_multicast").is_some());
        let recs2 = project("9,0,i,vers,35,200,SYNTHETIC,SYNTHETIC\n9,10001,l,fgs,100,2\n");
        assert!(find(&recs2, "app.foreground_service").is_some());
        assert!(find(&recs2, "app.job_completion").is_none());
        assert!(find(&recs2, "system.wifi_multicast").is_none());
    }
}

#[cfg(test)]
mod system_time_count_projection {
    //! system time/count 六对 12 标签（sgt/sgc…）records/v1 配对投影测试
    //! （P6-M）：time/count 配对（行序无关）、六族 metric/等级名键/全 Float、
    //! 单侧只出另一侧键、取首条不累加、非数值跳过不补 0、entity 空串与
    //! path record_id 契约、版本门 11..36、无有效值不输出。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = bh_domain::ids::Id32([43; 32]);
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "system-time-count.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "system-time-count.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn find<'a>(recs: &'a [StandardRecord], metric: &str) -> Option<&'a StandardRecord> {
        recs.iter().find(|r| r.order_key.metric_name == metric)
    }

    fn f(v: f64) -> RecordValue {
        RecordValue::Float(v)
    }

    /// 六族齐全 + 配对与行序无关（count 先行也配对）+ 全 Float + 键名。
    #[test]
    fn time_count_pairs_all_six_families_order_independent() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,bt,0,1000,100,2000,200,1411399763148,300,400,500,600,700\n\
9,0,l,sgc,19,60,85,38,1\n\
9,0,l,sgt,2307235,8838772,22120797,18900758,0\n\
9,0,l,wsgt,100,200,300,400,500\n\
9,0,l,wsgc,1,2,3,4,5\n\
9,0,l,bsc,6,7,8,9\n\
9,0,l,bst,60,70,80,90\n\
9,0,l,dct,1700,1701,1702,1703,1704,1705,1706,1707,1708,1709,1710,1711,1712,1713,1714,1715,1716\n\
9,0,l,dcc,1800,1801,1802,1803,1804,1805,1806,1807,1808,1809,1810,1811,1812,1813,1814,1815,1816\n\
9,0,l,wsc,2000,2001,2002,2003,2004,2005,2006,2007\n\
9,0,l,wst,1900,1901,1902,1903,1904,1905,1906,1907\n\
9,0,l,wssc,2200,2201,2202,2203,2204,2205,2206,2207,2208,2209,2210,2211,2212\n\
9,0,l,wsst,2100,2101,2102,2103,2104,2105,2106,2107,2108,2109,2110,2111,2112\n",
        );
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, RecordValue)]);
        let cases: [Case; 6] = [
            (
                "sgt",
                "system.signal_strength",
                &[
                    ("none_or_unknown_time_msec", f(2307235.0)),
                    ("none_or_unknown_count", f(19.0)),
                    ("poor_time_msec", f(8838772.0)),
                    ("poor_count", f(60.0)),
                    ("moderate_time_msec", f(22120797.0)),
                    ("moderate_count", f(85.0)),
                    ("good_time_msec", f(18900758.0)),
                    ("good_count", f(38.0)),
                    ("great_time_msec", f(0.0)),
                    ("great_count", f(1.0)),
                ],
            ),
            (
                "wsgt",
                "system.wifi_signal_strength",
                &[
                    ("none_time_msec", f(100.0)),
                    ("none_count", f(1.0)),
                    ("great_time_msec", f(500.0)),
                    ("great_count", f(5.0)),
                ],
            ),
            (
                "bst",
                "system.bluetooth_state",
                &[
                    ("inactive_time_msec", f(60.0)),
                    ("inactive_count", f(6.0)),
                    ("high_time_msec", f(90.0)),
                    ("high_count", f(9.0)),
                ],
            ),
            (
                "dct",
                "system.data_connection",
                &[
                    ("none_time_msec", f(1700.0)),
                    ("none_count", f(1800.0)),
                    ("lte_time_msec", f(1713.0)),
                    ("lte_count", f(1813.0)),
                    ("other_time_msec", f(1716.0)),
                    ("other_count", f(1816.0)),
                ],
            ),
            (
                "wst",
                "system.wifi_state",
                &[
                    ("off_time_msec", f(1900.0)),
                    ("off_count", f(2000.0)),
                    ("soft_ap_time_msec", f(1907.0)),
                    ("soft_ap_count", f(2007.0)),
                ],
            ),
            (
                "wsst",
                "system.wifi_supplicant_state",
                &[
                    ("invalid_time_msec", f(2100.0)),
                    ("invalid_count", f(2200.0)),
                    ("uninitialized_time_msec", f(2112.0)),
                    ("uninitialized_count", f(2212.0)),
                ],
            ),
        ];
        for (tag, metric, expected) in cases {
            let rec = find(&recs, metric).unwrap_or_else(|| panic!("missing {metric}"));
            assert_eq!(rec.order_key.entity_key.0, "", "{metric} entity 恒空串");
            assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
            for (k, v) in expected {
                assert_eq!(rec.values.get(*k), Some(v), "{metric}.{k}");
            }
            let want_len = 2 * time_count_levels(tag).unwrap().len();
            assert_eq!(
                rec.values.len(),
                want_len,
                "{metric} 键数 = 2×等级数({want_len})，不得有多余键: {:?}",
                rec.values.keys().collect::<Vec<_>>()
            );
            assert!(
                rec.values
                    .values()
                    .all(|v| matches!(v, RecordValue::Float(_))),
                "{metric} 值必须全 Float"
            );
        }
    }

    /// 单侧缺失（只有 sgt 没有 sgc）：只出 time 键，不补 0。
    #[test]
    fn time_count_single_side_only_that_side_keys() {
        let recs = project("9,0,i,vers,21,21,21\n9,0,l,sgt,10,20,30,40,50\n");
        let rec = find(&recs, "system.signal_strength").expect("signal_strength");
        assert_eq!(rec.values.len(), 5, "只有 time 侧 5 键");
        assert!(rec.values.contains_key("poor_time_msec"));
        assert!(!rec.values.keys().any(|k| k.ends_with("_count")));
    }

    /// 取首条不累加：同侧两行时第一行生效（BH 整链报错的保守替代）。
    #[test]
    fn time_count_first_row_wins_no_accumulation() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,sgt,10,20,30,40,50\n\
9,0,l,sgt,110,120,130,140,150\n",
        );
        let rec = find(&recs, "system.signal_strength").expect("signal_strength");
        assert_eq!(rec.values.get("none_or_unknown_time_msec"), Some(&f(10.0)));
    }

    /// 非数值位跳过不补 0，其余位正常。
    #[test]
    fn time_count_non_numeric_skipped_not_padded() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,sgt,10,oops,30,40,50\n\
9,0,l,sgc,1,2,3,4,5\n",
        );
        let rec = find(&recs, "system.signal_strength").expect("signal_strength");
        assert!(
            !rec.values.contains_key("poor_time_msec"),
            "非数值位不得补值"
        );
        assert_eq!(rec.values.get("poor_count"), Some(&f(2.0)));
        assert_eq!(rec.values.len(), 9, "5+5-1（其余 9 键）");
    }

    /// entity/path record_id 契约：与 derive_record_id 算法一致。
    #[test]
    fn time_count_identity_contract() {
        let recs = project("9,0,i,vers,21,21,21\n9,0,l,sgt,10,20,30,40,50\n9,0,l,sgc,1,2,3,4,5\n");
        let rec = find(&recs, "system.signal_strength").expect("signal_strength");
        let want = record_id_v1(&RecordIdInputs {
            source_id: &bh_domain::ids::Id32([43; 32]),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "",
            metric_name: "system.signal_strength",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "system.signal_strength")],
        });
        assert_eq!(
            rec.id.to_hex(),
            want.to_hex(),
            "record_id 必须按 v1 算法派生"
        );
    }

    /// 版本门：11..36 输出，99 与无 vers 不输出（raw 层仍产）。
    #[test]
    fn time_count_version_gate_11_21() {
        let sgt_sgc = "9,0,l,sgt,10,20,30,40,50\n9,0,l,sgc,1,2,3,4,5\n";
        for (vers, want) in [
            (11, true),
            (16, true),
            (17, true),
            (21, true),
            (22, true),
            (35, true),
        ] {
            let recs = project(&format!("9,0,i,vers,{vers},{vers},{vers}\n{sgt_sgc}"));
            assert_eq!(
                find(&recs, "system.signal_strength").is_some(),
                want,
                "v{vers} 输出门"
            );
        }
        let recs = project(sgt_sgc);
        assert!(
            find(&recs, "system.signal_strength").is_none(),
            "无 vers 不输出（report_version=0 不在 11..21）"
        );
    }

    /// 全部位非数值 → 无有效值不输出。
    #[test]
    fn time_count_all_non_numeric_no_record() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,sgt,a,b,c,d,e\n\
9,0,l,sgc,f,g,h,i,j\n",
        );
        assert!(find(&recs, "system.signal_strength").is_none());
    }
}

#[cfg(test)]
mod steps_projection {
    //! csd/dsd 充放电步 → records/v1 投影聚焦测试（P7a-M）：整体反序 +
    //! 反序索引 path、11/21/22/35 版本门、time/level 恒 Float、枚举
    //! 映射与默认名、非数值 step 跳过（索引保持）、缺失 time/level 补
    //! 0.0 例外、身份/Envelope 契约。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([45; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "steps-projection.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "steps-projection.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn find<'a>(recs: &'a [StandardRecord], metric: &str) -> Option<&'a StandardRecord> {
        recs.iter().find(|r| r.order_key.metric_name == metric)
    }

    fn step_by_path<'a>(recs: &'a [StandardRecord], path: &str) -> &'a StandardRecord {
        let metric = path.split('[').next().expect("indexed path");
        let want = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "",
            metric_name: metric,
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", path)],
        });
        recs.iter()
            .find(|r| r.id == want)
            .unwrap_or_else(|| panic!("missing record with path={path}"))
    }

    fn f(v: f64) -> RecordValue {
        RecordValue::Float(v)
    }

    fn s(v: &str) -> RecordValue {
        RecordValue::Str(v.to_string())
    }

    /// 整体反序：csd/dsd 各自 wire 序收集后整表反转（对齐 postProcessSystem），
    /// 反序后位置 i 进 path（system.charge_step[i]）；两 tag 交错互不影响。
    #[test]
    fn steps_projection_reverse_order_indexed_paths() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,csd,65975,40,sd,p-,i+\n\
9,0,l,dsd,1000,90,s-,p-,i-\n\
9,0,l,csd,65974,38,s+,p+\n\
9,0,l,dsd,2000,85,sd,p+\n\
9,0,l,csd,65973,36,sds,p-,i-\n",
        );
        // csd wire [65975(sd,p-,i+), 65974(s+,p+), 65973(sds,p-,i-)] 反序
        let c0 = step_by_path(&recs, "system.charge_step[0]");
        assert_eq!(c0.values.get("time_msec"), Some(&f(65973.0)));
        assert_eq!(c0.values.get("level"), Some(&f(36.0)));
        assert_eq!(c0.values.get("display_state"), Some(&s("DOZE_SUSPEND")));
        assert_eq!(c0.values.get("power_save_mode"), Some(&s("OFF")));
        assert_eq!(c0.values.get("idle_mode"), Some(&s("OFF")));
        let c1 = step_by_path(&recs, "system.charge_step[1]");
        assert_eq!(c1.values.get("time_msec"), Some(&f(65974.0)));
        assert_eq!(c1.values.get("display_state"), Some(&s("ON")));
        assert_eq!(c1.values.get("power_save_mode"), Some(&s("ON")));
        assert_eq!(c1.values.get("idle_mode"), Some(&s("NO_DATA")));
        let c2 = step_by_path(&recs, "system.charge_step[2]");
        assert_eq!(c2.values.get("time_msec"), Some(&f(65975.0)));
        assert_eq!(c2.values.get("display_state"), Some(&s("DOZE")));
        assert_eq!(c2.values.get("power_save_mode"), Some(&s("OFF")));
        assert_eq!(c2.values.get("idle_mode"), Some(&s("ON")));
        // dsd wire [1000(s-,p-,i-), 2000(sd,p+)] 反序
        let d0 = step_by_path(&recs, "system.discharge_step[0]");
        assert_eq!(d0.values.get("time_msec"), Some(&f(2000.0)));
        assert_eq!(d0.values.get("display_state"), Some(&s("DOZE")));
        let d1 = step_by_path(&recs, "system.discharge_step[1]");
        assert_eq!(d1.values.get("time_msec"), Some(&f(1000.0)));
        assert_eq!(d1.values.get("level"), Some(&f(90.0)));
        assert_eq!(d1.values.get("display_state"), Some(&s("OFF")));
        assert_eq!(d1.values.get("idle_mode"), Some(&s("OFF")));
        for r in [c0, c1, c2, d0, d1] {
            assert_eq!(r.order_key.entity_key.0, "");
            assert_eq!(r.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(r.values.len(), 5);
            assert!(matches!(
                r.values.get("time_msec"),
                Some(RecordValue::Float(_))
            ));
            assert!(matches!(r.values.get("level"), Some(RecordValue::Float(_))));
            assert!(r.validate().is_ok());
        }
    }

    /// 版本门：11..36 输出，99 与无 vers 不输出（raw 层仍产）。
    #[test]
    fn steps_projection_registered_versions() {
        let lines = "9,0,l,csd,65975,40,sd,p-,i+\n9,0,l,dsd,3000,80,s-,p+,i-\n";
        for (vers, want) in [(11, true), (21, true), (22, true), (35, true)] {
            let recs = project(&format!("9,0,i,vers,{vers},{vers},{vers}\n{lines}"));
            assert_eq!(
                find(&recs, "system.charge_step").is_some(),
                want,
                "v{vers} csd 输出门"
            );
            assert_eq!(
                find(&recs, "system.discharge_step").is_some(),
                want,
                "v{vers} dsd 输出门"
            );
        }
        let recs = project(lines);
        assert!(
            find(&recs, "system.charge_step").is_none(),
            "无 vers 不输出"
        );
    }

    /// time/level 恒 Float（int 词素也输出 Float）；三枚举恒 Str 且未知/
    /// 空 token 取默认名（display_state/power_save_mode=MIXED、idle_mode=
    /// NO_DATA）；缺失槽位同默认名。
    #[test]
    fn steps_projection_float_types_and_default_enums() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,csd,100,40,bogus,?,ix\n\
9,0,l,dsd,200,50\n",
        );
        let c = step_by_path(&recs, "system.charge_step[0]");
        assert!(matches!(
            c.values.get("time_msec"),
            Some(RecordValue::Float(_))
        ));
        assert!(matches!(c.values.get("level"), Some(RecordValue::Float(_))));
        assert_eq!(
            c.values.get("display_state"),
            Some(&s("MIXED")),
            "未知 token 默认"
        );
        assert_eq!(
            c.values.get("power_save_mode"),
            Some(&s("MIXED")),
            "? 槽位 3 按未知默认"
        );
        assert_eq!(
            c.values.get("idle_mode"),
            Some(&s("NO_DATA")),
            "未知 token 默认"
        );
        let d = step_by_path(&recs, "system.discharge_step[0]");
        assert_eq!(
            d.values.get("display_state"),
            Some(&s("MIXED")),
            "缺失槽位默认"
        );
        assert_eq!(d.values.get("power_save_mode"), Some(&s("MIXED")));
        assert_eq!(d.values.get("idle_mode"), Some(&s("NO_DATA")));
    }

    /// 非数值 time/level 的 step 跳过（对齐 BH 整行 error 不入 pb），反序
    /// 索引位置保持不重排：NaN 行在 wire 末位 → 反序首位索引 0 跳过，其余
    /// step 保持索引 1/2。
    #[test]
    fn steps_projection_non_numeric_step_skipped_index_kept() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,csd,65975,40,sd,p-,i+\n\
9,0,l,csd,65974,38,s+,p+\n\
9,0,l,csd,NaN,34,s+,p-\n",
        );
        let csds: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "system.charge_step")
            .collect();
        assert_eq!(csds.len(), 2, "NaN step 跳过，只出 2 条");
        let c1 = step_by_path(&recs, "system.charge_step[1]");
        assert_eq!(
            c1.values.get("time_msec"),
            Some(&f(65974.0)),
            "索引 1 = 反序第二位"
        );
        let c2 = step_by_path(&recs, "system.charge_step[2]");
        assert_eq!(
            c2.values.get("time_msec"),
            Some(&f(65975.0)),
            "索引 2 = 反序第三位"
        );
        // 索引 0 的 record 不存在（NaN 位跳过且不重排）
        let id0 = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "",
            metric_name: "system.charge_step",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "system.charge_step[0]")],
        });
        assert!(
            !recs.iter().any(|r| r.id == id0),
            "被跳过的索引 0 不得产生记录"
        );
    }

    /// 缺失 time/level 槽位按 0.0 输出（本批明确的补 0 例外：proto 指针
    /// 恒置语义）；非 Missing 变体占位，缺失即无键。
    #[test]
    fn steps_projection_missing_time_level_zero_fill() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,csd,65975\n\
9,0,l,dsd\n\
9,0,l,dsd,3000,80\n",
        );
        let c = step_by_path(&recs, "system.charge_step[0]");
        assert_eq!(c.values.get("time_msec"), Some(&f(65975.0)));
        assert_eq!(
            c.values.get("level"),
            Some(&f(0.0)),
            "缺失 level 补 0.0（proto 恒置）"
        );
        let d0 = step_by_path(&recs, "system.discharge_step[0]");
        assert_eq!(d0.values.get("time_msec"), Some(&f(3000.0)));
        assert_eq!(d0.values.get("level"), Some(&f(80.0)));
    }

    /// 身份契约：record_id 按 v1 算法派生（entity 空串、semantic 仅带下标
    /// path）；全记录 ID 唯一；两次投影逐条一致。
    #[test]
    fn steps_projection_identity_contract_and_determinism() {
        let text = "9,0,i,vers,21,21,21\n\
9,0,l,csd,65975,40,sd,p-,i+\n\
9,0,l,csd,65974,38,s+,p+\n\
9,0,l,dsd,3000,80,s-,p+,i-\n";
        let a = project(text);
        let b = project(text);
        let ids_a: Vec<_> = a.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "两次投影 ID 逐条一致");
        let unique: BTreeSet<_> = ids_a.iter().collect();
        assert_eq!(
            unique.len(),
            ids_a.len(),
            "全记录 ID 唯一（下标 path 保证）"
        );
        let c0 = step_by_path(&a, "system.charge_step[0]");
        let want = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "",
            metric_name: "system.charge_step",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "system.charge_step[0]")],
        });
        assert_eq!(c0.id, want, "record_id 必须按 v1 算法派生");
        for r in a.iter().filter(|r| {
            matches!(
                r.order_key.metric_name.as_str(),
                "system.charge_step" | "system.discharge_step"
            )
        }) {
            assert_eq!(r.order_key.scope_key, "sv1|c|~|~|~");
            assert!(r.warnings.is_empty());
            assert!(r.validate().is_ok());
        }
    }
}

#[cfg(test)]
mod keyed_projection {
    //! kwl/wr/wua/sy/jb name 键控五类 → records/v1 投影聚焦测试（P7b-M）：
    //! kwl 累加/取最大、wr 不合并与下标 path、App 三类同名累加与 uid 隔离、
    //! 11/21 与 22/35 版本门、非数值/缺失跳过不补 0、scrub 后 name 归并键、
    //! 身份/Envelope 契约。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([46; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "keyed-projection.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "keyed-projection.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn by_path<'a>(
        recs: &'a [StandardRecord],
        entity: &str,
        metric: &str,
        path: &str,
    ) -> &'a StandardRecord {
        let want = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: entity,
            metric_name: metric,
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", path)],
        });
        recs.iter()
            .find(|r| r.id == want)
            .unwrap_or_else(|| panic!("missing record metric={metric} path={path}"))
    }

    fn f(v: f64) -> RecordValue {
        RecordValue::Float(v)
    }

    fn i(v: i64) -> RecordValue {
        RecordValue::Int(v)
    }

    fn s(v: &str) -> RecordValue {
        RecordValue::Str(v.to_string())
    }

    /// kwl：同名 time/count Float 累加、current/max Int 取最大（-1 哨兵
    /// 原样），每 name 一条、entity=kernel_wakelock|name、path 带 name；不同 name 各自成条。
    #[test]
    fn keyed_projection_kwl_merge_sum_max() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,kwl,PowerManagerService.WakeLocks,1000,2,10,20\n\
9,0,l,kwl,PowerManagerService.WakeLocks,250,3,30,5\n\
9,0,l,kwl,radio-interface,40,1,-1,-1\n",
        );
        let kwls: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == KERNEL_WAKELOCK_METRIC)
            .collect();
        assert_eq!(kwls.len(), 2, "同名合并、异名各自一条");
        let foo = by_path(
            &recs,
            "kernel_wakelock|PowerManagerService.WakeLocks",
            KERNEL_WAKELOCK_METRIC,
            "system.kernel_wakelock[PowerManagerService.WakeLocks]",
        );
        assert_eq!(foo.values.get("time_msec"), Some(&f(1250.0)));
        assert_eq!(foo.values.get("count"), Some(&f(5.0)));
        assert_eq!(
            foo.values.get("current_duration_msec"),
            Some(&i(30)),
            "取最大"
        );
        assert_eq!(foo.values.get("max_duration_msec"), Some(&i(20)));
        assert_eq!(
            foo.order_key.entity_key.0,
            "kernel_wakelock|PowerManagerService.WakeLocks"
        );
        assert_eq!(foo.values.len(), 5);
        let radio = by_path(
            &recs,
            "kernel_wakelock|radio-interface",
            KERNEL_WAKELOCK_METRIC,
            "system.kernel_wakelock[radio-interface]",
        );
        assert_eq!(radio.values.get("current_duration_msec"), Some(&i(-1)));
        assert_eq!(radio.values.get("max_duration_msec"), Some(&i(-1)));
        for r in [foo, radio] {
            assert_eq!(r.order_key.record_kind, RecordKind::Aggregate);
            assert!(r.validate().is_ok());
        }
    }

    /// wr：不合并，每行一条；path 下标 = wire append 序（同名两行各占一个
    /// 下标），values=name Str + time/count Float。
    #[test]
    fn keyed_projection_wr_not_merged_index_paths() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,l,wr,\"200:qcom,mdm:222:qcom,spm\",760,3\n\
9,0,l,wr,\"200:qcom,mdm:222:qcom,spm\",40,1\n\
9,0,l,wr,\"800:msm_smp2p,ipc:123:qcom\",100,2\n",
        );
        let wrs: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == WAKEUP_REASON_METRIC)
            .collect();
        assert_eq!(wrs.len(), 3, "wr 每行一条，不合并");
        let w0 = by_path(&recs, "", WAKEUP_REASON_METRIC, "system.wakeup_reason[0]");
        assert_eq!(
            w0.values.get("name"),
            Some(&s("200:qcom,mdm:222:qcom,spm")),
            "引号内逗号保留"
        );
        assert_eq!(w0.values.get("time_msec"), Some(&f(760.0)));
        assert_eq!(w0.values.get("count"), Some(&f(3.0)));
        let w1 = by_path(&recs, "", WAKEUP_REASON_METRIC, "system.wakeup_reason[1]");
        assert_eq!(
            w1.values.get("name"),
            Some(&s("200:qcom,mdm:222:qcom,spm")),
            "同名第二行仍独立成条"
        );
        assert_eq!(w1.values.get("time_msec"), Some(&f(40.0)));
        let w2 = by_path(&recs, "", WAKEUP_REASON_METRIC, "system.wakeup_reason[2]");
        assert_eq!(w2.values.get("count"), Some(&f(2.0)));
        for r in [w0, w1, w2] {
            assert_eq!(r.order_key.entity_key.0, "");
            assert!(r.validate().is_ok());
        }
    }

    /// sy/jb/wua：同 uid 同名跨行累加，不同 uid 隔离；values 类型
    /// （sy/jb 两组 Float + 两组 Int，wua count Int）；entity/path 契约。
    #[test]
    fn keyed_projection_app_families_accumulate_and_uid_isolation() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.example.other\n\
9,10001,l,sy,com.example.app,100,2,50,1\n\
9,10001,l,sy,com.example.app,40,1,10,1\n\
9,10002,l,sy,com.example.other,7,2,3,1\n\
9,10001,l,jb,com.example.app/.Job,200,4,80,2\n\
9,10001,l,jb,com.example.app/.Job,50,1,10,0\n\
9,10001,l,wua,*walarm*:com.example.app/ALARM,7\n\
9,10001,l,wua,*walarm*:com.example.app/ALARM,3\n",
        );
        let sy = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.sync",
            "app.sync[com.example.app]",
        );
        assert_eq!(sy.values.get("total_time_msec"), Some(&f(140.0)));
        assert_eq!(sy.values.get("count"), Some(&f(3.0)));
        assert_eq!(sy.values.get("background_time_msec"), Some(&i(60)));
        assert_eq!(sy.values.get("background_count"), Some(&i(2)));
        assert_eq!(sy.values.len(), 4);
        assert_eq!(sy.order_key.record_kind, RecordKind::Aggregate);
        let sy_other = by_path(
            &recs,
            "package|com.example.other|10002",
            "app.sync",
            "app.sync[com.example.other]",
        );
        assert_eq!(sy_other.values.get("total_time_msec"), Some(&f(7.0)));
        let jb = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.scheduled_job",
            "app.scheduled_job[com.example.app/.Job]",
        );
        assert_eq!(jb.values.get("total_time_msec"), Some(&f(250.0)));
        assert_eq!(jb.values.get("count"), Some(&f(5.0)));
        assert_eq!(jb.values.get("background_time_msec"), Some(&i(90)));
        assert_eq!(jb.values.get("background_count"), Some(&i(2)));
        let wua = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.wakeup_alarm",
            "app.wakeup_alarm[*walarm*:com.example.app/ALARM]",
        );
        assert_eq!(wua.values.get("count"), Some(&i(10)));
        assert_eq!(wua.values.len(), 1);
        let sy_count = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.sync")
            .count();
        assert_eq!(sy_count, 2, "每 (uid,name) 一条");
        assert!(sy.validate().is_ok());
        assert!(jb.validate().is_ok());
        assert!(wua.validate().is_ok());
    }

    /// ScrubPII 后 name 是合并键与 path 名：不同邮箱形 name 归并成一条。
    #[test]
    fn keyed_projection_scrubbed_name_merge_key() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,10001,l,sy,com.example.app/sync1@example.com,30,1,20,1\n\
9,10001,l,sy,com.example.app/sync2@example.com,5,1,0,1\n",
        );
        let sy = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.sync",
            "app.sync[com.example.app/XXX@example.com]",
        );
        assert_eq!(sy.values.get("total_time_msec"), Some(&f(35.0)));
        assert_eq!(sy.values.get("count"), Some(&f(2.0)));
        let count = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.sync")
            .count();
        assert_eq!(count, 1, "scrub 后同名归并");
    }

    /// 版本门：11..36 输出五族，99 与无 vers 不输出（raw 层仍产）。
    #[test]
    fn keyed_projection_version_gate_11_21() {
        let body = "9,0,l,kwl,foo,1,1,1,1\n\
9,0,l,wr,bar,1,1\n\
9,10001,l,wua,alarm,1\n\
9,10001,l,sy,sync,1,1,1,1\n\
9,10001,l,jb,job,1,1,1,1\n";
        let metrics = [
            KERNEL_WAKELOCK_METRIC,
            WAKEUP_REASON_METRIC,
            "app.wakeup_alarm",
            "app.sync",
            "app.scheduled_job",
        ];
        for (vers, want) in [(11, true), (21, true), (22, true), (34, true), (35, true)] {
            let recs = project(&format!("9,0,i,vers,{vers},{vers},{vers}\n{body}"));
            for metric in metrics {
                // 35..36 的 jb 由现代块输出；其余已登记版本由共享 keyed 块输出。
                assert_eq!(
                    recs.iter().any(|r| r.order_key.metric_name == metric),
                    want,
                    "v{vers} {metric} 输出门"
                );
            }
        }
        let recs = project(body);
        for metric in metrics {
            assert!(
                !recs.iter().any(|r| r.order_key.metric_name == metric),
                "无 vers 不输出 {metric}"
            );
        }
    }

    /// 非数值/缺失字段跳过不补 0（kwl time 非数值 → 只出 count；sy 四字段
    /// 缺 background 组 → 只出 Float 两键）；wr 非数值数值键跳过但行仍出。
    #[test]
    fn keyed_projection_non_numeric_and_missing_skipped() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,0,l,kwl,foo,oops,2,10\n\
9,0,l,wr,bar,oops,3\n\
9,10001,l,sy,sync,100,2\n\
9,10001,l,wua,alarm,not_a_number\n",
        );
        let kwl = by_path(
            &recs,
            "kernel_wakelock|foo",
            KERNEL_WAKELOCK_METRIC,
            "system.kernel_wakelock[foo]",
        );
        assert!(!kwl.values.contains_key("time_msec"), "非数值不补 0");
        assert_eq!(kwl.values.get("count"), Some(&f(2.0)));
        assert!(!kwl.values.contains_key("max_duration_msec"), "缺失不补 0");
        let wr = by_path(&recs, "", WAKEUP_REASON_METRIC, "system.wakeup_reason[0]");
        assert_eq!(wr.values.get("name"), Some(&s("bar")));
        assert!(!wr.values.contains_key("time_msec"));
        assert_eq!(wr.values.get("count"), Some(&f(3.0)));
        let sy = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.sync",
            "app.sync[sync]",
        );
        assert_eq!(sy.values.len(), 2, "缺失 background 组不补 0");
        let wua = recs
            .iter()
            .find(|r| r.order_key.metric_name == "app.wakeup_alarm");
        assert!(wua.is_none(), "无有效数值不输出（wua 只有非数值 count）");
    }

    /// 身份契约：path-only semantic 派生 record_id、全记录 ID 唯一、两次
    /// 投影逐条一致。
    #[test]
    fn keyed_projection_identity_contract_and_determinism() {
        let text = "9,0,i,vers,21,21,21\n\
9,0,i,uid,10001,com.example.app\n\
9,0,l,kwl,foo,1,1,1,1\n\
9,0,l,wr,bar,1,1\n\
9,10001,l,wua,alarm,1\n\
9,10001,l,sy,sync,1,1,1,1\n\
9,10001,l,jb,job,1,1,1,1\n";
        let a = project(text);
        let b = project(text);
        let ids_a: Vec<_> = a.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "两次投影 ID 逐条一致");
        let unique: BTreeSet<_> = ids_a.iter().collect();
        assert_eq!(unique.len(), ids_a.len(), "全记录 ID 唯一");
        for (entity, metric, path) in [
            ("", KERNEL_WAKELOCK_METRIC, "system.kernel_wakelock[foo]"),
            ("", WAKEUP_REASON_METRIC, "system.wakeup_reason[0]"),
            (
                "package|com.example.app|10001",
                "app.wakeup_alarm",
                "app.wakeup_alarm[alarm]",
            ),
            (
                "package|com.example.app|10001",
                "app.sync",
                "app.sync[sync]",
            ),
            (
                "package|com.example.app|10001",
                "app.scheduled_job",
                "app.scheduled_job[job]",
            ),
        ] {
            let rec = by_path(&a, entity, metric, path);
            assert_eq!(rec.order_key.scope_key, "sv1|c|~|~|~");
            assert!(rec.warnings.is_empty());
            assert!(rec.validate().is_ok());
        }
    }
}

#[cfg(test)]
mod jb_modern_projection {
    //! jb → app.scheduled_job 现代加性窗（P70，35..=36）聚焦测试：同 (uid,
    //! scrub 后 name) 累加、Float/Int 分组、-1 哨兵忠实累加、uid 隔离、
    //! 引号内逗号/空格 name 单条、22/34/缺失版本零输出、非数值/短行/额外列/
    //! 全无效输入跳过不补 0。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([46; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "jb-modern.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "jb-modern.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn jb_recs(recs: &[StandardRecord]) -> Vec<&StandardRecord> {
        recs.iter()
            .filter(|r| r.order_key.metric_name == "app.scheduled_job")
            .collect()
    }

    fn by_path<'a>(recs: &'a [StandardRecord], entity: &str, path: &str) -> &'a StandardRecord {
        let want = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: entity,
            metric_name: "app.scheduled_job",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", path)],
        });
        recs.iter()
            .find(|r| r.id == want)
            .unwrap_or_else(|| panic!("missing app.scheduled_job entity={entity} path={path}"))
    }

    fn f(v: f64) -> RecordValue {
        RecordValue::Float(v)
    }

    fn i(v: i64) -> RecordValue {
        RecordValue::Int(v)
    }

    const HEADER: &str = "9,0,i,vers,35,200,SYNTH,SYNTH\n\
9,0,i,uid,10001,com.example.app\n\
9,0,i,uid,10002,com.example.other\n";

    /// 同 (uid,scrub 后 name) 跨行合并：total_time_msec/count Float 累加、
    /// background_* Int 累加；同名跨 uid 隔离；-1 哨兵忠实累加。
    #[test]
    fn jb_modern_accumulates_and_separates_uid() {
        let recs = project(&format!(
            "{HEADER}\
9,10001,l,jb,com.example.app/.Job,300,3,120,2\n\
9,10001,l,jb,com.example.app/.Job,250,2,90,1\n\
9,10002,l,jb,com.example.app/.Job,7,1,0,0\n\
9,10001,l,jb,com.example.other/.Job,10,1,-1,-1\n\
9,10001,l,jb,com.example.other/.Job,10,1,-1,-1\n"
        ));
        let jb = jb_recs(&recs);
        assert_eq!(jb.len(), 3, "每 (uid,name) 恰一条");
        let a = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.scheduled_job[com.example.app/.Job]",
        );
        assert_eq!(a.values.get("total_time_msec"), Some(&f(550.0)));
        assert_eq!(a.values.get("count"), Some(&f(5.0)));
        assert_eq!(a.values.get("background_time_msec"), Some(&i(210)));
        assert_eq!(a.values.get("background_count"), Some(&i(3)));
        assert_eq!(a.values.len(), 4);
        assert_eq!(a.order_key.record_kind, RecordKind::Aggregate);
        assert!(a.warnings.is_empty());
        assert!(a.validate().is_ok());
        let other_uid = by_path(
            &recs,
            "package|com.example.other|10002",
            "app.scheduled_job[com.example.app/.Job]",
        );
        assert_eq!(other_uid.values.get("total_time_msec"), Some(&f(7.0)));
        assert_eq!(other_uid.values.get("count"), Some(&f(1.0)));
        let sentinel = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.scheduled_job[com.example.other/.Job]",
        );
        assert_eq!(sentinel.values.get("total_time_msec"), Some(&f(20.0)));
        assert_eq!(sentinel.values.get("background_time_msec"), Some(&i(-2)));
        assert_eq!(sentinel.values.get("background_count"), Some(&i(-2)));
    }

    /// 引号内逗号/空格：transport 引号剥离后 name 原样进出 path，单条。
    #[test]
    fn jb_modern_quoted_name_single_record() {
        let recs = project(&format!(
            "{HEADER}9,10001,l,jb,\"job, with space\",5,1,0,0\n"
        ));
        let jb = jb_recs(&recs);
        assert_eq!(jb.len(), 1);
        let a = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.scheduled_job[job, with space]",
        );
        assert_eq!(a.values.get("total_time_msec"), Some(&f(5.0)));
        assert_eq!(a.values.get("count"), Some(&f(1.0)));
    }

    /// 35..36 走现代块；22/34 也经共享 keyed 块输出，缺失版本不输出。
    #[test]
    fn jb_modern_version_gate_35_36() {
        let body = "9,0,i,uid,10001,com.example.app\n\
9,10001,l,jb,job,1,1,1,1\n";
        for vers in [22, 34] {
            let recs = project(&format!("9,0,i,vers,{vers},{vers},{vers}\n{body}"));
            assert_eq!(jb_recs(&recs).len(), 1, "v{vers} 共享 scheduled_job 一条");
        }
        let recs = project(body);
        assert!(jb_recs(&recs).is_empty(), "无 vers 无现代 scheduled_job");
        for vers in [35, 36] {
            let recs = project(&format!("9,0,i,vers,{vers},{vers},{vers}\n{body}"));
            assert_eq!(jb_recs(&recs).len(), 1, "v{vers} 现代 scheduled_job 一条");
        }
        for vers in [11, 21] {
            let recs = project(&format!("9,0,i,vers,{vers},{vers},{vers}\n{body}"));
            assert_eq!(jb_recs(&recs).len(), 1, "v{vers} 冻结车道一条");
        }
    }

    /// 非数值跳过不补 0、短行只出已给槽位、额外列只消费前 5、全无效不输出。
    #[test]
    fn jb_modern_missing_non_numeric_extra_columns() {
        let recs = project(&format!(
            "{HEADER}\
9,10001,l,jb,job-a,notnum,1,2,3\n\
9,10001,l,jb,job-b,5\n\
9,10001,l,jb,job-c,5,1,-1,-1,999,888\n\
9,10001,l,jb,job-d,notnum\n"
        ));
        let jb = jb_recs(&recs);
        assert_eq!(jb.len(), 3, "全无效 job-d 不输出");
        let a = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.scheduled_job[job-a]",
        );
        assert_eq!(a.values.get("total_time_msec"), None);
        assert_eq!(a.values.get("count"), Some(&f(1.0)));
        assert_eq!(a.values.get("background_time_msec"), Some(&i(2)));
        assert_eq!(a.values.get("background_count"), Some(&i(3)));
        let b = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.scheduled_job[job-b]",
        );
        assert_eq!(b.values.get("total_time_msec"), Some(&f(5.0)));
        assert_eq!(b.values.len(), 1);
        let c = by_path(
            &recs,
            "package|com.example.app|10001",
            "app.scheduled_job[job-c]",
        );
        assert_eq!(c.values.get("total_time_msec"), Some(&f(5.0)));
        assert_eq!(c.values.get("background_time_msec"), Some(&i(-1)));
    }
}

#[cfg(test)]
mod network_projection {
    //! nt/gn 网络流量两类 → records/v1 投影聚焦测试（P7c-M）：nt 同 uid 多行
    //! 数值字段累加与 uid 隔离、usec→msec 换算后累加（先换算后累加）、f32
    //! 槽位恒 Float / i64/i32 恒 Int、gn 单例（raw 已忽略第二条）、11/21 与
    //! 22/35 正向版本覆盖、缺失/非数值跳过不补 0、实体/path record_id 契约。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([26; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "network-projection.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "network-projection.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn find<'a>(recs: &'a [StandardRecord], metric: &str) -> Option<&'a StandardRecord> {
        recs.iter().find(|r| r.order_key.metric_name == metric)
    }

    fn find_entity<'a>(
        recs: &'a [StandardRecord],
        metric: &str,
        entity: &str,
    ) -> &'a StandardRecord {
        recs.iter()
            .find(|r| r.order_key.metric_name == metric && r.order_key.entity_key.0 == entity)
            .unwrap_or_else(|| panic!("missing {metric} entity={entity}"))
    }

    /// 网络流量 golden fixture 数据行（与 synthetic-network-two.txt 同值）。
    const APP_NETWORK_ROWS: &str =
        "9,10001,l,nt,0,0,8987,7051,0,0,25,29,1500,2,100,200,3,4,10,20,30,40,50,60,70,80\n\
9,10001,l,nt,1,1,1000,2000,1,1,5,6,500,1,10,20,2,3,1,2,3,4,5,6,7,8\n\
9,10001,l,nt,2,3,11,12,2,3,7,8,250,1\n\
9,10002,l,nt,0,0,100,200,0,0,3,4,1000,1,7,8,1,1,2,3,4,5,6,7,9,10\n";

    /// nt 同 uid 三行（两行 22 列 + 一行 10 列短行）累加：f32 槽位恒 Float
    /// （含 usec→msec 后的 2.25）、i64/i32 槽位恒 Int；短行不触及 int 槽位、
    /// 不补 0；uid 10002 隔离；entity/path record_id 契约。
    #[test]
    fn network_projection_nt_accumulate_and_uid_isolation() {
        let text = format!(
            "9,0,i,vers,21,21,21\n\
             9,0,i,uid,10001,com.example.app\n\
             9,0,i,uid,10002,com.example.other\n{APP_NETWORK_ROWS}"
        );
        let recs = project(&text);
        let app = find_entity(&recs, "app.network", "package|com.example.app|10001");
        assert_eq!(app.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(app.values.len(), 22);
        assert_eq!(
            app.values.get("mobile_active_time_msec"),
            Some(&RecordValue::Float(2.25)),
            "1.5+0.5+0.25：先换算后累加"
        );
        assert_eq!(
            app.values.get("wifi_bytes_rx"),
            Some(&RecordValue::Float(9998.0)),
            "f32 槽位累加后输出 Float"
        );
        assert_eq!(
            app.values.get("mobile_bytes_rx"),
            Some(&RecordValue::Float(3.0))
        );
        assert_eq!(
            app.values.get("mobile_active_count"),
            Some(&RecordValue::Float(4.0))
        );
        assert_eq!(app.values.get("bt_bytes_rx"), Some(&RecordValue::Int(110)));
        assert_eq!(app.values.get("bt_bytes_tx"), Some(&RecordValue::Int(220)));
        assert_eq!(
            app.values.get("mobile_wakeup_count"),
            Some(&RecordValue::Int(5)),
            "短行不含 int 槽位：保持前两行累加值、不补 0"
        );
        assert_eq!(
            app.values.get("wifi_packets_bg_tx"),
            Some(&RecordValue::Int(88))
        );
        for name in [
            "mobile_bytes_rx",
            "mobile_bytes_tx",
            "wifi_bytes_rx",
            "wifi_bytes_tx",
            "mobile_packets_rx",
            "mobile_packets_tx",
            "wifi_packets_rx",
            "wifi_packets_tx",
            "mobile_active_time_msec",
            "mobile_active_count",
        ] {
            assert!(
                matches!(app.values.get(name), Some(RecordValue::Float(_))),
                "{name} 恒 Float"
            );
        }
        for name in [
            "bt_bytes_rx",
            "bt_bytes_tx",
            "mobile_wakeup_count",
            "wifi_wakeup_count",
            "mobile_bytes_bg_rx",
            "mobile_bytes_bg_tx",
            "wifi_bytes_bg_rx",
            "wifi_bytes_bg_tx",
            "mobile_packets_bg_rx",
            "mobile_packets_bg_tx",
            "wifi_packets_bg_rx",
            "wifi_packets_bg_tx",
        ] {
            assert!(
                matches!(app.values.get(name), Some(RecordValue::Int(_))),
                "{name} 恒 Int"
            );
        }
        let other = find_entity(&recs, "app.network", "package|com.example.other|10002");
        assert_eq!(other.values.len(), 22);
        assert_eq!(
            other.values.get("wifi_bytes_rx"),
            Some(&RecordValue::Float(100.0))
        );
        assert_eq!(
            other.values.get("mobile_active_time_msec"),
            Some(&RecordValue::Float(1.0))
        );
        assert_eq!(other.values.get("bt_bytes_rx"), Some(&RecordValue::Int(7)));
        let count = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.network")
            .count();
        assert_eq!(count, 2, "每 uid 一条 app.network");
        // record_id 契约：entity=package|display|uid、semantic 只放 path=app.network
        let want = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "package|com.example.app|10001",
            metric_name: "app.network",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "app.network")],
        });
        assert_eq!(app.id, want);
        assert!(app.warnings.is_empty());
        assert!(app.validate().is_ok());
        assert!(other.validate().is_ok());
    }

    /// gn 单例：raw 层已忽略第二条 gn 行（notice），投影只有首条值；
    /// entity 空串、path=system.global_network、f32 恒 Float / i64 恒 Int。
    #[test]
    fn network_projection_gn_singleton_first_kept() {
        let text = "9,0,i,vers,21,21,21\n\
                    9,0,l,gn,0,0,1863222,1605056,0,0,5912,4257,111,222\n\
                    9,0,l,gn,1,1,2,2,3,3,4,4,5,5\n";
        let recs = project(text);
        let gns: Vec<_> = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "system.global_network")
            .collect();
        assert_eq!(gns.len(), 1, "gn 单例一条");
        let gn = gns[0];
        assert_eq!(gn.order_key.entity_key.0, "");
        assert_eq!(gn.values.len(), 10);
        assert_eq!(
            gn.values.get("wifi_bytes_rx"),
            Some(&RecordValue::Float(1863222.0))
        );
        assert_eq!(gn.values.get("bt_bytes_rx"), Some(&RecordValue::Int(111)));
        assert_eq!(gn.values.get("bt_bytes_tx"), Some(&RecordValue::Int(222)));
        let want = record_id_v1(&RecordIdInputs {
            source_id: &sid(),
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: "",
            metric_name: "system.global_network",
            scope_key: "sv1|c|~|~|~",
            semantic: &[("path", "system.global_network")],
        });
        assert_eq!(gn.id, want);
        assert!(gn.validate().is_ok());
    }

    /// 版本门：11..36 输出，99 与无 vers 不输出（raw 层仍产）。
    #[test]
    fn network_projection_registered_versions() {
        let lines = format!("{APP_NETWORK_ROWS}9,0,l,gn,1,2,3,4,5,6,7,8,9,10\n");
        for (vers, want) in [(11, true), (21, true), (22, true), (35, true)] {
            let recs = project(&format!("9,0,i,vers,{vers},{vers},{vers}\n{lines}"));
            assert_eq!(
                find(&recs, "app.network").is_some(),
                want,
                "v{vers} app.network 输出门"
            );
            assert_eq!(
                find(&recs, "system.global_network").is_some(),
                want,
                "v{vers} system.global_network 输出门"
            );
        }
        let recs = project(&lines);
        assert!(find(&recs, "app.network").is_none(), "无 vers 不输出");
        assert!(find(&recs, "system.global_network").is_none());
    }

    /// 缺失/非数值跳过不补 0：非数值槽位不进 values，其余槽位照常累加；
    /// 全无有效数值的 uid / gn 不输出。
    #[test]
    fn network_projection_missing_non_numeric_skipped() {
        let recs = project(
            "9,0,i,vers,21,21,21\n\
             9,0,i,uid,10001,com.example.app\n\
             9,10001,l,nt,abc,0,90\n\
             9,10001,l,nt,5,0,10\n\
             9,10002,l,nt,abc,def\n\
             9,0,l,gn,oops\n",
        );
        let app = find_entity(&recs, "app.network", "package|com.example.app|10001");
        assert_eq!(
            app.values.get("mobile_bytes_rx"),
            Some(&RecordValue::Float(5.0)),
            "非数值行该槽位跳过、另一行照常累加"
        );
        assert_eq!(
            app.values.get("mobile_bytes_tx"),
            Some(&RecordValue::Float(0.0))
        );
        assert_eq!(
            app.values.get("wifi_bytes_rx"),
            Some(&RecordValue::Float(100.0))
        );
        assert_eq!(app.values.len(), 3, "只有三列被给值，不补 0");
        let uids = recs
            .iter()
            .filter(|r| r.order_key.metric_name == "app.network")
            .count();
        assert_eq!(uids, 1, "全非数值的 uid 不输出");
        assert!(
            find(&recs, "system.global_network").is_none(),
            "全非数值 gn 不输出"
        );
    }
}

#[cfg(test)]
mod controller_c0_c1_projection {
    //! ble/mcd/wfcd/gmcd/gwfcd C0/C1 records/v1 投影测试（P17 v22..36）：
    //! 5 类×15 版表驱动（C0 五值/C1 六值）、app 两行 rail 求和、system 反序
    //! 后最后行获胜、tx mismatch、rail 非数值跳过、全无效不输出。
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn sid() -> SourceId {
        bh_domain::ids::Id32([71; 32])
    }

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "ctl-c0-c1.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "ctl-c0-c1.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    /// 5 类×15 版（22..36）表驱动：C0（22..33）五值 idle/rx/power/tx0/tx1；
    /// C1（34..36）六值含 rail；system 取最后一条、app 两行求和；gble 不在
    /// 版本窗内、v37+ 全类不投影。
    #[test]
    fn table_5x15_projection_c0_five_c1_six() {
        for vers in 22..=36 {
            let c1 = (34..=36).contains(&vers);
            for cat in ["ble", "mcd", "wfcd"] {
                let row = if c1 {
                    "9,10021,l,{cat},1,2,3,4,5,6\n9,10021,l,{cat},10,20,30,40,50,60\n"
                } else {
                    "9,10021,l,{cat},1,2,3,4,5\n9,10021,l,{cat},10,20,30,40,50\n"
                };
                let text = format!(
                    "9,0,i,vers,{vers},{vers},{vers}\n\
                     9,0,i,uid,10021,com.example.app\n{}",
                    row.replace("{cat}", cat)
                );
                let recs = project(&text);
                let metric = match cat {
                    "ble" => "app.bluetooth_controller",
                    "mcd" => "app.modem_controller",
                    _ => "app.wifi_controller",
                };
                let m = recs
                    .iter()
                    .find(|r| r.order_key.metric_name == metric)
                    .unwrap_or_else(|| panic!("vers={vers} {cat} 应投影 {metric}"));
                // 两行求和（每行 val_int 后累加）
                assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(11)));
                assert_eq!(m.values.get("rx_time_msec"), Some(&RecordValue::Int(22)));
                assert_eq!(m.values.get("power_mah"), Some(&RecordValue::Int(33)));
                if c1 {
                    assert_eq!(
                        m.values.get("monitored_rail_charge_consumed_mah"),
                        Some(&RecordValue::Int(44))
                    );
                    assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(55)));
                    assert_eq!(m.values.get("tx_1_time_msec"), Some(&RecordValue::Int(66)));
                    assert_eq!(m.values.len(), 6);
                } else {
                    assert!(!m.values.contains_key("monitored_rail_charge_consumed_mah"));
                    assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(44)));
                    assert_eq!(m.values.get("tx_1_time_msec"), Some(&RecordValue::Int(55)));
                    assert_eq!(m.values.len(), 5);
                }
            }
            for cat in ["gmcd", "gwfcd"] {
                let row = if c1 {
                    "9,0,l,{cat},1,2,3,4,5,6\n9,0,l,{cat},10,20,30,40,50,60\n"
                } else {
                    "9,0,l,{cat},1,2,3,4,5\n9,0,l,{cat},10,20,30,40,50\n"
                };
                let text = format!(
                    "9,0,i,vers,{vers},{vers},{vers}\n{}",
                    row.replace("{cat}", cat)
                );
                let recs = project(&text);
                let metric = match cat {
                    "gmcd" => "system.modem_controller",
                    _ => "system.wifi_controller",
                };
                let m = recs
                    .iter()
                    .find(|r| r.order_key.metric_name == metric)
                    .unwrap_or_else(|| panic!("vers={vers} {cat} 应投影 {metric}"));
                // system 取最后一条完整有效 raw（不累加）
                assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(10)));
                assert_eq!(m.order_key.entity_key.0, "");
                if c1 {
                    assert_eq!(
                        m.values.get("monitored_rail_charge_consumed_mah"),
                        Some(&RecordValue::Int(40))
                    );
                    assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(50)));
                    assert_eq!(m.values.len(), 6);
                } else {
                    assert!(!m.values.contains_key("monitored_rail_charge_consumed_mah"));
                    assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
                    assert_eq!(m.values.len(), 5);
                }
            }
        }
        // v37+ 与无有效 vers 全类不投影
        for header in ["9,0,i,vers,37,37,37\n", ""] {
            let text = format!(
                "{header}\
                 9,0,i,uid,10021,com.example.app\n\
                 9,10021,l,ble,1,2,3,4,5\n\
                 9,0,l,gmcd,1,2,3,4,5\n\
                 9,0,l,gwfcd,1,2,3,4,5\n"
            );
            let recs = project(&text);
            for metric in [
                "app.bluetooth_controller",
                "system.modem_controller",
                "system.wifi_controller",
            ] {
                assert!(
                    !recs.iter().any(|r| r.order_key.metric_name == metric),
                    "header={header:?} {metric} 不投影"
                );
            }
        }
    }

    /// app 两行 rail 求和与逐行截断（1.9→1、2.5→2 后累加 3）；rail 与普通
    /// 标量同语义、不累进 tx。
    #[test]
    fn app_two_row_rail_sums_with_per_row_truncation() {
        let recs = project(
            "9,0,i,vers,35,35,35\n\
             9,0,i,uid,10021,com.example.app\n\
             9,10021,l,ble,1.9,2,3,4.5,5,6\n\
             9,10021,l,ble,2.5,2,3,5.5,5,6\n",
        );
        let m = recs
            .iter()
            .find(|r| r.order_key.metric_name == "app.bluetooth_controller")
            .expect("app.bluetooth_controller");
        assert_eq!(m.values.get("idle_time_msec"), Some(&RecordValue::Int(3)));
        assert_eq!(
            m.values.get("monitored_rail_charge_consumed_mah"),
            Some(&RecordValue::Int(9)),
            "rail：4.5→4、5.5→5 后求和 9"
        );
        assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(10)));
    }

    /// system 反序两行必须由 wire 原第一行（处理序最后一行）获胜——证明
    /// “最后成功 raw”而非 wire 首行；且含 rail。
    #[test]
    fn system_reversed_rows_last_processed_wins() {
        let recs = project(
            "9,0,i,vers,35,35,35\n\
             9,0,l,gmcd,10,20,30,40,50,60\n\
             9,0,l,gmcd,1,2,3,4,5,6\n",
        );
        let m = recs
            .iter()
            .find(|r| r.order_key.metric_name == "system.modem_controller")
            .expect("system.modem_controller");
        assert_eq!(
            m.values.get("idle_time_msec"),
            Some(&RecordValue::Int(1)),
            "最后一条整行覆盖，不累加"
        );
        assert_eq!(
            m.values.get("monitored_rail_charge_consumed_mah"),
            Some(&RecordValue::Int(4))
        );
        assert_eq!(m.values.len(), 6);
    }

    /// tx level 集合失配仍整组不输出（rail 不受失配影响、也不累进 tx）。
    #[test]
    fn tx_mismatch_drops_group_rail_not_leaked() {
        let recs = project(
            "9,0,i,vers,35,35,35\n\
             9,0,i,uid,10021,com.example.app\n\
             9,10021,l,ble,1,2,3,4,5,6\n\
             9,10021,l,ble,1,2,3,4,5\n",
        );
        assert!(
            !recs
                .iter()
                .any(|r| r.order_key.metric_name == "app.bluetooth_controller"),
            "tx level 集合失配整组不输出"
        );
    }

    /// rail 非数值跳过不补 0（其余字段照常输出）；全无效 values 不输出。
    #[test]
    fn rail_non_numeric_skipped_all_invalid_no_output() {
        let recs = project(
            "9,0,i,vers,35,35,35\n\
             9,0,l,gmcd,1,2,3,oops,5,6\n",
        );
        let m = recs
            .iter()
            .find(|r| r.order_key.metric_name == "system.modem_controller")
            .expect("system.modem_controller");
        assert!(!m.values.contains_key("monitored_rail_charge_consumed_mah"));
        assert_eq!(m.values.get("tx_0_time_msec"), Some(&RecordValue::Int(5)));
        assert_eq!(m.values.len(), 5);

        let recs = project(
            "9,0,i,vers,35,35,35\n\
             9,0,l,gmcd,a,b,c,d,e,f\n",
        );
        assert!(
            !recs
                .iter()
                .any(|r| r.order_key.metric_name == "system.modem_controller"),
            "全无效不输出"
        );
    }

    // ── P71 job-pairs 独立投影单测（合成向量＋边界；不触既有断言）──

    fn pairs(text: &str) -> JobPairProjection {
        let source = sid();
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "synthetic-job-pairs.txt",
            },
        );
        project_job_pairs(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "synthetic-job-pairs.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn pair_id(source: &SourceId, entity: &str, name: &str) -> bh_domain::ids::Id32 {
        let path = format!("app.job_pair[{name}]");
        record_id_v1(&RecordIdInputs {
            source_id: source,
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: entity,
            metric_name: "app.job_pair",
            scope_key: &AggregationScope::since_charged().scope_key(),
            semantic: &[("path", path.as_str())],
        })
    }

    fn pair<'a>(proj: &'a JobPairProjection, entity: &str, name: &str) -> &'a StandardRecord {
        let id = pair_id(&sid(), entity, name);
        proj.records
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("missing pair {entity} {name}"))
    }

    const JOB_PAIR_FIXTURE: &str =
        include_str!("../../../testdata/bugreport/synthetic-job-pairs.txt");
    const E1: &str = "package|com.example.app|10001";
    const E2: &str = "package|com.example.other|10002";

    #[test]
    fn job_pair_nine_key_fixture_vectors() {
        let proj = pairs(JOB_PAIR_FIXTURE);
        assert_eq!(proj.records.len(), 9);
        assert_eq!(proj.paired, 4);
        assert_eq!(proj.scheduled_only, 3);
        assert_eq!(proj.completion_only, 1);
        assert_eq!(proj.invalid_only, 1);
        assert_eq!(proj.merged_groups, 1);
        assert_eq!(proj.dropped_completion_groups, 3);
        assert_eq!(proj.per_metric["app.job_pair"], 9);
        assert!(proj
            .records
            .iter()
            .all(|r| r.order_key.metric_name == "app.job_pair"));
        let mut ids: Vec<_> = proj.records.iter().map(|r| r.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 9, "identity 唯一");
        let keys: Vec<_> = proj.records.iter().map(|r| r.order_key.clone()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "canonical order_key 全序");

        // 1. uid10001 JobA 精确配对：jb 两行累加＋jbc 同索引集两行累加。
        let r = pair(&proj, E1, "com.example.app/.JobA");
        assert_eq!(
            r.values["match_policy"],
            RecordValue::Str("scrub_pii_v1".into())
        );
        assert_eq!(r.values["scheduled_present"], RecordValue::Bool(true));
        assert_eq!(r.values["completion_present"], RecordValue::Bool(true));
        assert_eq!(r.values["total_time_msec"], RecordValue::Float(550.0));
        assert_eq!(r.values["count"], RecordValue::Float(5.0));
        assert_eq!(r.values["background_time_msec"], RecordValue::Int(210));
        assert_eq!(r.values["background_count"], RecordValue::Int(3));
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(1));
        assert_eq!(r.values["stop_reason_count_1"], RecordValue::Int(3));
        assert_eq!(r.values["stop_reason_count_2"], RecordValue::Int(3));
        assert_eq!(r.values["completion_observed_count"], RecordValue::Int(1));
        assert_eq!(r.values["completion_source_count"], RecordValue::Int(1));
        assert_eq!(r.values["completion_dropped_count"], RecordValue::Int(0));
        assert_eq!(r.values["completion_merged"], RecordValue::Bool(false));
        assert!(r.warnings.is_empty());

        // 2. uid10002 同 JobA：UID 隔离与不同值（0 值保留）。
        let r = pair(&proj, E2, "com.example.app/.JobA");
        assert_eq!(r.values["total_time_msec"], RecordValue::Float(7.0));
        assert_eq!(r.values["background_time_msec"], RecordValue::Int(0));
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(0));
        assert_eq!(r.values["stop_reason_count_1"], RecordValue::Int(1));

        // 3. scrub 等价单 raw 组：source=1、merged=false。
        let r = pair(&proj, E1, "s/XXX@c.d");
        assert_eq!(r.values["completion_source_count"], RecordValue::Int(1));
        assert_eq!(r.values["completion_merged"], RecordValue::Bool(false));
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(2));
        assert_eq!(r.values["stop_reason_count_1"], RecordValue::Int(0));

        // 4. 一对多归并：两 raw 组 canonical 合并，stop 求和，scheduled 不复制。
        let r = pair(&proj, E1, "m/XXX@c.d");
        assert_eq!(r.values["completion_observed_count"], RecordValue::Int(2));
        assert_eq!(r.values["completion_source_count"], RecordValue::Int(2));
        assert_eq!(r.values["completion_dropped_count"], RecordValue::Int(0));
        assert_eq!(r.values["completion_merged"], RecordValue::Bool(true));
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(4));
        assert_eq!(r.values["stop_reason_count_1"], RecordValue::Int(6));
        assert_eq!(r.values["total_time_msec"], RecordValue::Float(20.0));
        assert_eq!(r.values["count"], RecordValue::Float(2.0));

        // 5. scheduled-only：completion 缺侧不补 0（恒有计数键，无 stop 键）。
        let r = pair(&proj, E1, "com.example.app/.Solo");
        assert_eq!(r.values["scheduled_present"], RecordValue::Bool(true));
        assert_eq!(r.values["completion_present"], RecordValue::Bool(false));
        assert_eq!(r.values["completion_observed_count"], RecordValue::Int(0));
        assert!(!r.values.contains_key("stop_reason_count_0"));

        // 6. completion-only：scheduled 缺侧不补 0。
        let r = pair(&proj, E1, "com.example.app/.Orphan");
        assert_eq!(r.values["scheduled_present"], RecordValue::Bool(false));
        assert_eq!(r.values["completion_present"], RecordValue::Bool(true));
        assert!(!r.values.contains_key("total_time_msec"));
        assert!(!r.values.contains_key("count"));
        assert_eq!(r.values["stop_reason_count_2"], RecordValue::Int(1));

        // 7. 同 raw 名内部索引集不一致＋jb 在场：整侧丢弃 dropped=1。
        let r = pair(&proj, E1, "com.example.app/.BadIn");
        assert_eq!(r.values["scheduled_present"], RecordValue::Bool(true));
        assert_eq!(r.values["completion_present"], RecordValue::Bool(false));
        assert_eq!(r.values["completion_observed_count"], RecordValue::Int(1));
        assert_eq!(r.values["completion_source_count"], RecordValue::Int(0));
        assert_eq!(r.values["completion_dropped_count"], RecordValue::Int(1));
        assert!(!r.values.contains_key("stop_reason_count_0"));

        // 8. 跨 raw 组索引集不兼容：canonical 整侧丢弃 dropped=2。
        let r = pair(&proj, E1, "x/XXX@c.d");
        assert_eq!(r.values["completion_present"], RecordValue::Bool(false));
        assert_eq!(r.values["completion_observed_count"], RecordValue::Int(2));
        assert_eq!(r.values["completion_source_count"], RecordValue::Int(0));
        assert_eq!(r.values["completion_dropped_count"], RecordValue::Int(2));
        assert_eq!(r.values["completion_merged"], RecordValue::Bool(false));
        assert!(!r.values.contains_key("stop_reason_count_0"));

        // 9. invalid-only：无 jb 仍输出审计记录。
        let r = pair(&proj, E1, "com.example.app/.BadSolo");
        assert_eq!(r.values["scheduled_present"], RecordValue::Bool(false));
        assert_eq!(r.values["completion_present"], RecordValue::Bool(false));
        assert_eq!(r.values["completion_dropped_count"], RecordValue::Int(1));
        assert!(!r.values.contains_key("total_time_msec"));
        assert!(!r.values.contains_key("stop_reason_count_0"));
    }

    #[test]
    fn job_pair_job_paths_readonly_metadata() {
        let proj = pairs(JOB_PAIR_FIXTURE);
        assert_eq!(proj.job_paths.len(), proj.records.len());
        let mut want: Vec<_> = proj.records.iter().map(|r| r.id.to_hex()).collect();
        want.sort();
        let got: Vec<_> = proj.job_paths.keys().cloned().collect();
        assert_eq!(want, got, "job_paths 键集恰为 record_id 集");
        for (entity, name) in [
            (E1, "com.example.app/.JobA"),
            (E2, "com.example.app/.JobA"),
            (E1, "s/XXX@c.d"),
            (E1, "m/XXX@c.d"),
            (E1, "com.example.app/.Solo"),
            (E1, "com.example.app/.Orphan"),
            (E1, "com.example.app/.BadIn"),
            (E1, "x/XXX@c.d"),
            (E1, "com.example.app/.BadSolo"),
        ] {
            let r = pair(&proj, entity, name);
            assert_eq!(
                proj.job_paths[&r.id.to_hex()],
                format!("app.job_pair[{name}]"),
                "job_paths 须与 build_projected 同一 canonical path"
            );
        }
    }

    #[test]
    fn job_pair_vers36_accepted_and_version_gates() {
        let body = "9,10001,l,jb,com.example.app/.J,10,1,0,0\n\
                    9,10001,l,jbc,\"com.example.app/.J\",1\n";
        let p36 = pairs(&format!("9,0,i,vers,36,200,X,Y\n{body}"));
        assert_eq!(p36.records.len(), 1);
        assert_eq!(p36.paired, 1);
        for vers in ["9,0,i,vers,21,21,21\n", "9,0,i,vers,34,200,X,Y\n", ""] {
            let p = pairs(&format!("{vers}{body}"));
            assert_eq!(p.records.len(), 0, "vers={vers:?} 门外空投影");
            assert_eq!(
                p.paired + p.scheduled_only + p.completion_only + p.invalid_only,
                0
            );
            assert_eq!(p.merged_groups, 0);
            assert_eq!(p.dropped_completion_groups, 0);
        }
    }

    #[test]
    fn job_pair_empty_face() {
        let p = pairs("9,0,i,vers,35,200,X,Y\n");
        assert_eq!(p.records.len(), 0);
        assert_eq!(p.per_metric["app.job_pair"], 0);
    }

    #[test]
    fn job_pair_zero_values_and_sentinel_faithful() {
        let p = pairs(
            "9,0,i,vers,35,200,X,Y\n\
             9,10001,l,jb,com.example.app/.Z,0,0,-1,-1\n\
             9,10001,l,jb,com.example.app/.Z,0,0,-1,-1\n\
             9,10001,l,jbc,\"com.example.app/.Z\",0,0\n",
        );
        let r = pair(&p, "package||10001", "com.example.app/.Z");
        assert_eq!(r.values["total_time_msec"], RecordValue::Float(0.0));
        assert_eq!(r.values["count"], RecordValue::Float(0.0));
        assert_eq!(r.values["background_time_msec"], RecordValue::Int(-2));
        assert_eq!(r.values["background_count"], RecordValue::Int(-2));
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(0));
        assert_eq!(r.values["stop_reason_count_1"], RecordValue::Int(0));
    }

    #[test]
    fn job_pair_non_numeric_and_short_rows() {
        let p = pairs(
            "9,0,i,vers,35,200,X,Y\n\
             9,10001,l,jb,com.example.app/.NameOnly\n\
             9,10001,l,jbc,\"com.example.app/.NameOnly\",5\n\
             9,10001,l,jb,com.example.app/.NN,x,2,3,4\n\
             9,10001,l,jbc,\"com.example.app/.NN\",a,1\n",
        );
        // name-only jb 无有效值→scheduled 侧缺席，completion-only 保留。
        let r = pair(&p, "package||10001", "com.example.app/.NameOnly");
        assert_eq!(r.values["scheduled_present"], RecordValue::Bool(false));
        assert_eq!(r.values["completion_present"], RecordValue::Bool(true));
        assert_eq!(p.completion_only, 1);
        // 非数值 total 跳过不补 0；jbc 非数值 stop0 键在索引集但值跳过。
        let r = pair(&p, "package||10001", "com.example.app/.NN");
        assert!(!r.values.contains_key("total_time_msec"));
        assert_eq!(r.values["count"], RecordValue::Float(2.0));
        assert_eq!(r.values["background_time_msec"], RecordValue::Int(3));
        assert!(!r.values.contains_key("stop_reason_count_0"));
        assert_eq!(r.values["stop_reason_count_1"], RecordValue::Int(1));
    }

    #[test]
    fn job_pair_cross_user_appid_merge() {
        let p = pairs(
            "9,0,i,vers,35,200,X,Y\n\
             9,0,i,uid,10001,com.example.app\n\
             9,10001,l,jb,com.example.app/.J,10,1,0,0\n\
             9,110001,l,jb,com.example.app/.J,5,1,0,0\n\
             9,10001,l,jbc,\"com.example.app/.J\",1\n\
             9,110001,l,jbc,\"com.example.app/.J\",2\n",
        );
        assert_eq!(p.records.len(), 1, "多 user 合流同一 appID");
        let r = pair(&p, E1, "com.example.app/.J");
        assert_eq!(r.values["total_time_msec"], RecordValue::Float(15.0));
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(3));
        assert_eq!(p.paired, 1);
    }

    #[test]
    fn job_pair_name_with_bracket_comma_space() {
        let p = pairs(
            "9,0,i,vers,35,200,X,Y\n\
             9,10001,l,jb,\"job]x, y\",5,1,0,0\n\
             9,10001,l,jbc,\"job]x, y\",1\n",
        );
        assert_eq!(p.records.len(), 1);
        let r = pair(&p, "package||10001", "job]x, y");
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(1));
    }

    #[test]
    fn job_pair_canonical_multi_group_k_consistent_merge() {
        let p = pairs(
            "9,0,i,vers,35,200,X,Y\n\
             9,10001,l,jb,q/XXX@c.d,30,3,9,1\n\
             9,10001,l,jbc,\"q/a@c.d\",1,1,1\n\
             9,10001,l,jbc,\"q/b@c.d\",1,1,1\n\
             9,10001,l,jbc,\"q/c@c.d\",1,1,1\n",
        );
        assert_eq!(p.records.len(), 1);
        let r = pair(&p, "package||10001", "q/XXX@c.d");
        assert_eq!(r.values["completion_observed_count"], RecordValue::Int(3));
        assert_eq!(r.values["completion_source_count"], RecordValue::Int(3));
        assert_eq!(r.values["completion_merged"], RecordValue::Bool(true));
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(3));
        assert_eq!(r.values["stop_reason_count_1"], RecordValue::Int(3));
        assert_eq!(r.values["stop_reason_count_2"], RecordValue::Int(3));
        assert_eq!(p.merged_groups, 1);
    }

    #[test]
    fn job_pair_partial_drop_empty_sums_raw_group() {
        // raw 组 B 内部一致但全非数值（sums 空）：observed=2、source=1、
        // dropped=1，completion 仍有效（部分丢弃由计数显式表达）。
        let p = pairs(
            "9,0,i,vers,35,200,X,Y\n\
             9,10001,l,jb,p/XXX@c.d,10,1,0,0\n\
             9,10001,l,jbc,\"p/a@c.d\",1,0\n\
             9,10001,l,jbc,\"p/b@c.d\",x,y\n",
        );
        let r = pair(&p, "package||10001", "p/XXX@c.d");
        assert_eq!(r.values["completion_present"], RecordValue::Bool(true));
        assert_eq!(r.values["completion_observed_count"], RecordValue::Int(2));
        assert_eq!(r.values["completion_source_count"], RecordValue::Int(1));
        assert_eq!(r.values["completion_dropped_count"], RecordValue::Int(1));
        assert_eq!(r.values["completion_merged"], RecordValue::Bool(false));
        assert_eq!(r.values["stop_reason_count_0"], RecordValue::Int(1));
        assert_eq!(p.dropped_completion_groups, 1);
    }

    #[test]
    fn job_pair_record_id_unique_and_deterministic() {
        let a = pairs(JOB_PAIR_FIXTURE);
        let b = pairs(JOB_PAIR_FIXTURE);
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id).collect();
        assert_eq!(ids_a, ids_b, "双跑身份确定");
        let mut uniq = ids_a.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), ids_a.len(), "无身份碰撞");
        // 同 uid 不同 canonical 名身份不同（semantic path 参与 identity）。
        assert_ne!(
            pair_id(&sid(), E1, "com.example.app/.JobA"),
            pair_id(&sid(), E1, "com.example.app/.Solo")
        );
    }

    #[test]
    fn job_pair_scheduled_values_match_p70_projection() {
        let source = sid();
        let parsed = parse_checkin_text(
            JOB_PAIR_FIXTURE,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "synthetic-job-pairs.txt",
            },
        );
        let ctx = ProjectionContext {
            source_id: &source,
            entry_name: "synthetic-job-pairs.txt",
            build_fingerprint: None,
            session_sdk_version: None,
            shared_uid_labels: None,
        };
        let legacy = project_records(&parsed, &ctx);
        let proj = project_job_pairs(&parsed, &ctx);
        let scheduled: Vec<_> = legacy
            .iter()
            .filter(|r| r.order_key.metric_name == "app.scheduled_job")
            .collect();
        assert_eq!(scheduled.len(), 7);
        for s in scheduled {
            // 以 record_id 反查 canonical 名：scheduled path 与 pair path 同名同 entity。
            let found = proj
                .records
                .iter()
                .find(|p| {
                    p.order_key.entity_key == s.order_key.entity_key
                        && [
                            "total_time_msec",
                            "count",
                            "background_time_msec",
                            "background_count",
                        ]
                        .iter()
                        .all(|k| p.values.get(*k) == s.values.get(*k))
                        && p.values.contains_key("total_time_msec")
                })
                .unwrap_or_else(|| panic!("pair 缺 scheduled 值 {:?}", s.order_key.entity_key));
            assert_eq!(found.values["scheduled_present"], RecordValue::Bool(true));
        }
    }

    #[test]
    fn job_pair_completion_values_match_p69_exact_names() {
        let source = sid();
        let parsed = parse_checkin_text(
            JOB_PAIR_FIXTURE,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "synthetic-job-pairs.txt",
            },
        );
        let ctx = ProjectionContext {
            source_id: &source,
            entry_name: "synthetic-job-pairs.txt",
            build_fingerprint: None,
            session_sdk_version: None,
            shared_uid_labels: None,
        };
        let legacy = project_records(&parsed, &ctx);
        let proj = project_job_pairs(&parsed, &ctx);
        for (entity, name) in [
            (E1, "com.example.app/.JobA"),
            (E2, "com.example.app/.JobA"),
            (E1, "com.example.app/.Orphan"),
        ] {
            let path = format!("app.job_completion[{name}]");
            let cid = record_id_v1(&RecordIdInputs {
                source_id: &source,
                entry_name: None,
                byte_offset: None,
                line_no: None,
                record_kind: RecordKind::Aggregate,
                entity_key: entity,
                metric_name: "app.job_completion",
                scope_key: &AggregationScope::since_charged().scope_key(),
                semantic: &[("path", path.as_str())],
            });
            let c = legacy.iter().find(|r| r.id == cid).expect("P69 记录");
            let p = pair(&proj, entity, name);
            for (k, v) in &c.values {
                assert_eq!(p.values.get(k), Some(v), "stop 值逐值一致 {name}");
            }
        }
        // BadIn 内部不一致：P69 无记录，pair completion 侧同样缺席。
        let bad_path = "app.job_completion[com.example.app/.BadIn]";
        let bad_id = record_id_v1(&RecordIdInputs {
            source_id: &source,
            entry_name: None,
            byte_offset: None,
            line_no: None,
            record_kind: RecordKind::Aggregate,
            entity_key: E1,
            metric_name: "app.job_completion",
            scope_key: &AggregationScope::since_charged().scope_key(),
            semantic: &[("path", bad_path)],
        });
        assert!(!legacy.iter().any(|r| r.id == bad_id));
        let p = pair(&proj, E1, "com.example.app/.BadIn");
        assert_eq!(p.values["completion_present"], RecordValue::Bool(false));
    }
}

#[cfg(test)]
mod modern_projection_coverage {
    use super::*;
    use crate::parse::{parse_checkin_text, CheckinParseContext};

    fn project(text: &str) -> Vec<StandardRecord> {
        let source = bh_domain::ids::Id32([93; 32]);
        let parsed = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "modern-v36.txt",
            },
        );
        project_records(
            &parsed,
            &ProjectionContext {
                source_id: &source,
                entry_name: "modern-v36.txt",
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    }

    fn one<'a>(records: &'a [StandardRecord], metric: &str) -> &'a StandardRecord {
        records
            .iter()
            .find(|r| r.order_key.metric_name == metric)
            .unwrap_or_else(|| panic!("missing {metric}"))
    }

    #[test]
    fn v36_emits_legacy_rule_inputs_and_modern_columns() {
        let records = project(
            "9,0,i,vers,36,216,X,Y\n\
             9,10001,l,st,1,2,3,4,5,6,7\n\
             9,10001,l,wl,nm,1,f,2,3,4,5,6,p,7,8,9,10,11,bp,12,13,14,15,16,w,17,18,19,20\n\
             9,0,l,kwl,core,100,2,3,4\n\
             9,10001,l,fg,20,2\n\
             9,10001,l,cpu,30,40,50\n\
             9,0,l,csd,1000,90,s+,p+,i+\n\
             9,0,l,dsd,2000,80,s-,p-,i-\n",
        );
        let st = one(&records, "app.state_time");
        assert_eq!(st.values["heavy_weight_time_msec"], RecordValue::Int(6));
        assert_eq!(st.values["foreground_time_msec"], RecordValue::Float(3.0));
        let wl = one(&records, "app.wakelock");
        assert_eq!(wl.values["partial_time_msec"], RecordValue::Float(6.0));
        assert_eq!(wl.values["partial_max_duration_msec"], RecordValue::Int(9));
        assert_eq!(
            wl.values["background_partial_time_msec"],
            RecordValue::Float(11.0)
        );
        assert_eq!(
            wl.values["background_partial_max_duration_msec"],
            RecordValue::Int(14)
        );
        assert_eq!(
            one(&records, "system.kernel_wakelock").values["time_msec"],
            RecordValue::Float(100.0)
        );
        assert_eq!(
            one(&records, "app.foreground").values["total_time_msec"],
            RecordValue::Float(20.0)
        );
        assert_eq!(
            one(&records, "app.cpu").values["power_ma_ms"],
            RecordValue::Float(50.0)
        );
        assert_eq!(
            one(&records, "system.charge_step").values["level"],
            RecordValue::Float(90.0)
        );
        assert_eq!(
            one(&records, "system.discharge_step").values["level"],
            RecordValue::Float(80.0)
        );
    }

    #[test]
    fn background_defaults_do_not_leak_into_pre_v23_records() {
        let records = project(
            "9,0,i,vers,21,21,X,Y\n\
             9,10001,l,wl,nm,41,f,42,43,44,45,46,p,47,48,49,50,51,w,52,53,54,55\n",
        );
        let wl = one(&records, "app.wakelock");
        assert!(!wl
            .values
            .keys()
            .any(|k| k.starts_with("background_partial_")));
        assert_eq!(wl.values["partial_max_duration_msec"], RecordValue::Int(49));
    }

    #[test]
    fn modern_power_components_unknown_rows_and_outliers_are_preserved() {
        let names = [
            "scrn",
            "cpu",
            "blue",
            "camera",
            "audio",
            "video",
            "flashlight",
            "cell",
            "sensors",
            "gnss",
            "wifi",
            "memory",
            "phone",
            "ambi",
            "idle",
        ];
        let mut text = "9,0,i,vers,36,216,X,Y\n9,0,l,pws,8469,499,400,509\n".to_string();
        for name in names {
            text.push_str(&format!("9,0,l,pwi,{name},1,0,0,0\n"));
        }
        text.push_str("9,0,l,pwi,???,2,0,0,0\n9,0,l,pwi,???,3,0,0,0\n");
        text.push_str("9,0,l,pwi,cell,369517575,0,0,0\n");
        let records = project(&text);
        for metric in [
            "power.use.screen",
            "power.use.cpu",
            "power.use.bluetooth",
            "power.use.camera",
            "power.use.audio",
            "power.use.video",
            "power.use.flashlight",
            "power.use.cell",
            "power.use.sensors",
            "power.use.gnss",
            "power.use.wifi",
            "power.use.memory",
            "power.use.phone",
            "power.use.ambient",
            "power.use.idle",
        ] {
            assert!(
                records.iter().any(|r| r.order_key.metric_name == metric),
                "missing {metric}"
            );
        }
        let unknown: Vec<_> = records
            .iter()
            .filter(|r| r.order_key.metric_name == "power.use.unknown")
            .collect();
        assert_eq!(unknown.len(), 2);
        assert_eq!(
            unknown[0].values["raw_name"],
            RecordValue::Str("???".to_string())
        );
        assert!(unknown.iter().all(|r| r
            .warnings
            .contains(&crate::power::POWER_COMPONENT_UNKNOWN.to_string())));
        let outlier = records
            .iter()
            .find(|r| {
                r.values.get("computed_power_mah") == Some(&RecordValue::Float(369_517_575.0))
            })
            .unwrap();
        assert!(outlier
            .warnings
            .contains(&crate::power::POWER_COMPONENT_EXCEEDS_REFERENCE.to_string()));
        assert_eq!(
            outlier.quality,
            Quality::low(bh_domain::quality::RegisteredReason::PartialData)
        );
    }

    #[test]
    fn modern_jobs_are_not_duplicated_between_legacy_and_modern_blocks() {
        let records = project(
            "9,0,i,vers,36,216,X,Y\n\
             9,10001,l,jb,job,10,2,3,4\n",
        );
        let jobs: Vec<_> = records
            .iter()
            .filter(|r| r.order_key.metric_name == "app.scheduled_job")
            .collect();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].values["total_time_msec"], RecordValue::Float(10.0));
        assert_eq!(jobs[0].values["background_count"], RecordValue::Int(4));
    }
}
