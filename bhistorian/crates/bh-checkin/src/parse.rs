//! checkin 行级语义解析（C1，draft 行为）。
//!
//! 行格式（BATTERY_STATS_CHECKIN_VERSION wire 标记 8/9，SRC-004）：
//! `9,<uid>,<type>,<label>,<字段…>`，type ∈ {i, l}。
//!
//! 口径（交接任务 2；D5=2 已决策 2026-11-04：宽容解析 + 浮点保真、不截断不舍入；
//! ID、scope 按 D3=3 仍 draft，不冻结）：
//! - 数值字段宽容解析：int 词素 → Int，float 词素 → Float **保真保留**
//!   （不静默截断、不舍入）并记 `FloatFieldTolerated` notice（gmcd/ble 反例）；
//!   非数字词素 → Str 原样保留 + `NonNumericField` notice，不静默补值。
//! - bt 列数按登记演进表（source-registry.yaml + synthetic 合成样本复核）：
//!   vers 11..17→8 列、18..19→9 列、20..26→11 列、27..36→12 列（变更点 18/20/27；
//!   20 起 11 列由 synthetic vers=21 + frozen pb 复核证实）；
//!   字段消费**严格受该版本登记列数约束**：第 12 列（screenDozeTime）仅在
//!   v27..36 登记窗口按登记规则消费并记 `ExtensionColumnHandled`；
//!   实际列数与登记不符只记 notice（MissingColumns/ExtraColumnsIgnored），
//!   缺失字段保持缺失（RecordValue::Missing，不补 0），额外列不入值。
//!   report version <11 / >36 / 未知不套用已登记布局：**restricted 安全降级**
//!   （P26／ADR-D7 决定一）——bt/dc 与 st/wl/gble 同口径跳过 + `RestrictedVersion`，
//!   不产 raw、不按 ≤36 布局猜值；逐字段缺口由 capability-detail/v1 声明。
//!   变更点之间的版本按前一登记布局插值——插值属 draft 行为，待 M1-1 逐类别登记。
//! - st（STATE_TIME_DATA，旧 BH parseAppStateTime）按版本窗口固定列布局解析：
//!   v11..16 3 列（foreground/active/cached）、v17..28 6 列（top/fgService/
//!   topSleeping/foreground/background/cached）、v29..36 7 列（重排并加入 heavyWeight；
//!   source-registry.yaml record_layouts.st）。
//!   布局版本取**整文件预扫描**的首个结构有效且 reportVersion 为整数的 vers
//!   （类别行可在 vers 之前，预扫描与 build_vers 的首个有效声明准则一致；
//!   build_vers 首个声明保留/重复 malformed 行为不变，其他类别仍按流式
//!   stats.report_version 口径）。无有效 vers / <11 / >=37（超出登记窗口）
//!   跳过 + `RestrictedVersion`，不产 raw 记录；extra 只 `ExtraColumnsIgnored`
//!   不入值，缺失列 Missing + `MissingColumns` 不补 0；数值沿用 parse_field。
//! - wl（WAKELOCK_DATA，旧 BH parseAppWakelock）按版本窗口固定列布局解析：
//!   name + full/partial/window 三组，各组 time_msec,标记,count；v19..20 组内
//!   增 current/max_duration_msec，v21 再增 total_duration_msec——
//!   v11..18 10 列 / v19..20 16 列 / v21..22 19 列 / v23..36 25 列
//!   （source-registry.yaml record_layouts.wl）。name 存 values["name"]；标记 f/p/w/bp 只验证不入值，
//!   name 缺失/为空或任一必需标记缺失/错误 → MalformedLine 并跳过；所有必需
//!   标记存在且正确时尾部数值缺失 → Missing + `MissingColumns` 不补 0，
//!   extra → `ExtraColumnsIgnored` 不入值。布局版本同 st 取整文件预扫描 vers；
//!   无有效 vers / <11 / >=37（超出登记窗口）跳过 + `RestrictedVersion`。
//!   -1（未跟踪）保留 Int(-1)；time 为分摊时间、total_duration 为非分摊总时长；
//!   raw 不跨行合并（合并属投影层语义）。
//! - 只解析已登记/有稳定语法的类别：vers、bt、uid、st、wl、控制器数据
//!   （ble/gmcd/mcd/wfcd/gwfcd，语义锚点 = 旧 BH parseControllerData：
//!   C0 `<idle_time>, <rx_time>, <power_ma_ms>, tx_time…`（≥4 列，tx_i =
//!   payload3 起）；C1 仅整文件预扫描 vers ∈ 34..36 时启用
//!   `<idle_time>, <rx_time>, <power_ma_ms>, <rail_ma_ms>, tx_time…`（≥5 列，
//!   index3 = monitored_rail_charge_consumed_mah，tx_i = payload4 起）；其余
//!   状态（无有效 vers、<11、11..33、v37+）保留 legacy C0 形状，v37+ 回退
//!   只是兼容现状、不登记支持）；gble 专用分派：
//!   v11..16 序 idle,rx,tx_0,power（多列忽略尾部）/ v17..21 序 idle,rx,power,
//!   tx…（所有 tx 保留），少于 4 列 MalformedLine，仅 v11..21 产 raw
//!   （无有效 vers / <11 / >=22 跳过 + RestrictedVersion）；v17 布局歧义
//!   按整文件 gwfcd（位置不限）+ tx 数判定，每条有效记录发
//!   `AmbiguousLayoutResolved`（detail 固定文本），见 build_gble）；
//!   六类简单 App 累计项（fg/vib/fla/cam/vid/aud，旧 BH parseAndAccumulate
//!   双字段类别）固定 2 列布局 `<total_time_msec>,<count>`：raw 不设版本门，
//!   短行缺失列 Missing + `MissingColumns` 不补 0、额外列 `ExtraColumnsIgnored`
//!   不入值、非数值 Str + `NonNumericField`，数值沿用 parse_field；
//!   position=Some(line_no) 保留完全相同行的重复出现（加法在投影层）。
//!   system time/count 六对 12 标签（sgt/sgc/wsgt/wsgc/bst/bsc/dct/dcc/wst/
//!   wsc/wsst/wssc，旧 BH parseSystemTimeCountPair 同一分支）：等级列布局，
//!   列位 i = 等级 i，期望列数 = 各对 len(Name_name)（5/5/4/17/8/13），
//!   raw 值键 = 等级名小写；raw 不设版本门，短行（< 期望列）MalformedLine
//!   跳过、长行 ExtraColumnsIgnored 只消费前 expected 列、非数值 Str +
//!   `NonNumericField`；position=None，完全相同重复行按既有值身份去重；
//!   time/count 配对与 11..21 投影门在投影层。
//!   充放电步（csd/dsd，旧 BH parseStepData 同一分支，checkin_parse.go:776-789
//!   csd、807-820 dsd 分派 + 1193-1282 实现）：变长 5 槽位
//!   time,level,display_state,power_save_mode,idle_mode，BH 解析后 append 进
//!   各自 proto repeated 子消息（不累加、无版本门、不查重）。raw 值键
//!   time_msec/level 走 parse_field（Int/Float/Str+NonNumericField）；三枚举
//!   列 wire token 原样 Str（已知与未知 token 均保留，未知 token 另列
//!   NonNumericField notice——枚举槽位非数字词素沿用该 draft 类别；空 token
//!   不产键，BH 空串取默认枚举）；`?` 在 level（槽位 1）或 display_state
//!   （槽位 2）→ 整行 MalformedLine（BH error 语义）；0 槽位行 →
//!   MalformedLine 不产 raw（BH append 全默认 step，登记差异）；>5 槽位 →
//!   ExtraColumnsIgnored 只消费前 5。raw 不设版本门（BH 分支无 vers 检查）、
//!   entity 恒空串（system 级）、position=None（同值重复行按既有值身份
//!   去重，BH 不去重——登记差异）；反序与 11..21 投影门在投影层。
//!   name 键控五类（kwl/wr/wua/sy/jb，旧 BH parseSystemKernelWakelock
//!   checkin_parse.go:2045-2070、parseSystemWakeupReason 2443-2460、
//!   parseAppWakeupAlarm 1885-1912、parseAppSync 1751-1777、
//!   parseAppScheduledJob 1681-1710）：`<name>,<数值列…>` 变长按位布局
//!   （kwl 5 / wr 3 / wua 2 / sy·jb 5），BH 的 repeated 归并/累加在投影层；
//!   kwl/wr entity 恒空串（system 级），wua/sy/jb 取行 uid 归属；name 恒
//!   Str（wua/sy 先 ScrubPII，jb 走保留 WorkManager 标签的专用脱敏；kwl/wr 不 scrub）；
//!   数值列走 parse_field（Int/Float 保真/Str+NonNumericField），短行不补值、
//!   无 MissingColumns（变长按位），>期望列 ExtraColumnsIgnored 只消费前
//!   expected；raw 不设版本门（五分支均无 vers 检查），position=Some(line_no)
//!   保留每次出现（wr 每行独立成记录）；11..21 投影门在投影层。
//!   pr 进程行按 name+user/system/foreground/starts/anrs/crashes 投影 app.process_cpu；
//!   其余记录类别（apk/…，M1-1 待登记）跳过 + `UnknownRecordType` notice。
//!   网络流量两类（nt/gn，旧 BH parseAppNetwork checkin_parse.go:1914-1942
//!   dispatch 903、parseGlobalNetwork 2162-2175 dispatch 865-867；两分支均无
//!   vers 检查）：nt 变长 22 槽位按位布局（App.Network proto 字段序），短行
//!   不补值、>22 只消费前 22；数值槽位走 parse_field（Int/Float 保真/Str+
//!   NonNumericField），槽位 8 mobile_active_time_msec 在 raw 层先做 usec→msec
//!   换算（f32 除法，先于投影累加）；entity=行 uid 归属、position=Some(line_no)，
//!   同 uid 累加在投影层。gn 变长 10 槽位按位布局（System.GlobalNetwork），
//!   **单例**：首条生效，第二条 MalformedLine notice + 忽略（BH 整链 error，
//!   Rust 保守不 fatal）；entity 恒空串。两类 11..21 投影门在投影层。
//!   `h`（历史行）/`hsp`（字符串池，含带逗号的引号字段）结构已识别但语义
//!   未实现（M1-1），跳过 + `DeferredRecordType` notice，不记 MalformedLine。
//!
//! 记录身份：record_id_v1（source_id + entry_name + kind + entity +
//! metric + scope_key + 值语义字段）；行位置不参与身份（position 为空），
//! 与 Python 投影器 project_records.py 的 proto 记录口径一致（C2 对拍前置）。
//! scope=since_charged、time=无（checkin 行无逐行时间戳）均为 draft 口径，
//! 随 D3 决策调整。

use std::collections::{BTreeMap, BTreeSet};

use bh_domain::entity::{app_id, user_id, EntityKey, EntityRef, PackageName, UserId};
use bh_domain::ids::{RecordKind, SourceId};
use bh_domain::order::CanonicalOrderKey;
use bh_domain::quality::Quality;
use bh_domain::scope::AggregationScope;
use bh_domain::time::SegmentId;
use bh_provenance::derive::{record_id_v1, RecordIdInputs};
use bh_record::{RecordValue, StandardRecord};

use crate::layout::{
    bt_layout, controller_layout, gble_layout, st_layout_gen, wl_layout_gen, GbleOrder,
};
use crate::notice::{
    CheckinNotice, CheckinNoticeCollector, CheckinNoticeKind, CheckinNoticeTotals,
};

/// bt 登记字段名（source-registry.yaml BatteryStats.System.Battery.* 列位 0..10）。
const BT_FIELDS: [&str; 11] = [
    "start_count",
    "battery_realtime_msec",
    "battery_uptime_msec",
    "total_realtime_msec",
    "total_uptime_msec",
    "start_clock_time_msec",
    "screen_off_realtime_msec",
    "screen_off_uptime_msec",
    "estimated_battery_capacity_mah",
    "min_learned_battery_capacity_uah",
    "max_learned_battery_capacity_uah",
];
/// bt 第 12 列（列位 11）：screenDozeTime，v27+ 登记演进（source-registry.yaml 头部）。
const BT_EXT_FIELD: &str = "screen_doze_time_msec";

/// 控制器数据类别（旧 BH parseControllerData 覆盖、补丁集实证同一代码路径）。
/// gble 移出此表、走专用分派（build_gble：版本窗口列序 + v17 布局歧义判定）。
/// wfcd 复用 build_controller（checkin.wfcd raw，app.wifi_controller 投影
/// raw 源），不改 ble/mcd/gmcd/gwfcd 既有行为。
const CONTROLLER_CATEGORIES: [&str; 5] = ["ble", "gmcd", "mcd", "wfcd", "gwfcd"];

// st/wl/gble/控制器的版本→列位布局数据已数据驱动化（P25／ADR-D7 决定三）：
// 事实源 = source-registry.yaml `layouts:` 段，生成查表见 crate::layout
// （layout_registry_gen.rs，禁手写）。本文件只保留消费行为与 restricted 边界。

/// v17 gble 布局歧义分支 detail 固定文本（既定决策；不含输入数值）。
const GBLE_V17_GWFCD_PRESENT: &str = "branch=gwfcd_present; controller order kept";
const GBLE_V17_NO_GWFCD_SINGLE_TX: &str =
    "branch=no_gwfcd_single_tx; power_mah and tx_0_time_msec swapped";
const GBLE_V17_NO_GWFCD_TX_NOT_ONE: &str =
    "branch=no_gwfcd_tx_count_not_one; controller order kept";

/// bt 版本 → 登记列数：查表 crate::layout::bt_layout（P25 数据驱动）。
/// 登记范围 11..36（变更点 18/20/27）；<11 / >36 / 未知返回 None——不把未知
/// 版本静默当作已登记布局，由 `build_bt` 走 restricted draft 行为并记
/// `RestrictedVersion`。列位证据与插值边界见 source-registry.yaml layouts.bt。
fn bt_expected_columns(report_version: Option<i64>) -> Option<usize> {
    bt_layout(report_version).map(|l| l.expected_columns)
}

/// st 版本 → 登记字段布局：查表 crate::layout::st_layout_gen（P25 数据驱动）。
/// 登记范围止于 36（source-registry.yaml layouts.st）；无有效 vers / <11 / >=37 /
/// 未知返回 None，由 `build_st` 跳过 + `RestrictedVersion`，不产 raw 记录。
fn st_layout(report_version: Option<i64>) -> Option<&'static [&'static str]> {
    st_layout_gen(report_version)
}

/// wl 布局窗口类型（生成查表数据，crate::layout 重导出）：值字段（0 基列位,
/// raw 键）+ 必需标记（0 基列位, 词素）。标记列（f/p/w）只验证不入值；
/// name 存 values["name"]（Str）。
use crate::layout::WlLayout;

/// wl 版本 → 登记字段布局：查表 crate::layout::wl_layout_gen（P25 数据驱动）。
/// v11..18 10 列 / v19..20 16 列 / v21..22 19 列 / v23..36 25 列；登记范围止于 36
/// （source-registry.yaml layouts.wl）；无有效 vers / <11 / >=37 / 未知返回 None，
/// 由 `build_wl` 跳过 + `RestrictedVersion`，不产 raw 记录。
fn wl_layout(report_version: Option<i64>) -> Option<&'static WlLayout> {
    wl_layout_gen(report_version)
}

/// 单类别行计数（验收登记用）。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TypeStat {
    pub lines: u64,
    pub records: u64,
    pub skipped: u64,
}

/// 解析统计（逐 fixture 登记：输入行数 / 产出记录数 / 跳过数）。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CheckinStats {
    /// vers 行声明的 report version（未见 vers 行为 None）。
    pub report_version: Option<i64>,
    /// 结构合法的 checkin 行数（wire 8/9 开头）。
    pub lines_total: u64,
    /// 产出记录数（去重后）。
    pub records: u64,
    /// 跳过行数（未登记类别 + 畸形行）。
    pub skipped: u64,
    /// 同 ID 同内容去重丢弃的记录数。
    pub duplicates: u64,
    pub per_type: BTreeMap<String, TypeStat>,
}

/// 解析输出：记录 + 有界 notice + 统计。
#[derive(Debug)]
pub struct CheckinParseOutput {
    pub records: Vec<StandardRecord>,
    pub notices: CheckinNoticeTotals,
    pub stats: CheckinStats,
}

/// 记录构造上下文（身份派生所需来源信息）。
pub struct CheckinParseContext<'a> {
    pub source_id: &'a SourceId,
    /// 主条目名（文本容器为展示名），参与 record_id 派生。
    pub entry_name: &'a str,
}

/// 记录身份的值语义表示（参与 record_id_v1 派生）。
///
/// 带变体标签的单射编码（审核返修 2026-11-04）：不同 `RecordValue` 变体
/// 不得编码成相同字符串——`Int(1)`/`Float(1.0)`/`Str("1")` 两两不同，
/// `Str("missing")`/`Missing`、`Str("unknown")`/`Unknown` 等同形词素同理，
/// 否则不同数据会被派生为同一 record_id 并被去重丢弃。
/// 裸常量（missing/unknown/unavailable）只由对应变体产生；其余变体一律
/// 带 `int:`/`float:`/`str:`/`bool:` 前缀，跨变体不可能同串。
fn value_str(v: &RecordValue) -> String {
    match v {
        RecordValue::Int(i) => format!("int:{i}"),
        RecordValue::Float(f) => format!("float:{f}"),
        RecordValue::Str(s) => format!("str:{s}"),
        RecordValue::Bool(b) => format!("bool:{b}"),
        RecordValue::Missing => "missing".to_string(),
        RecordValue::Unknown => "unknown".to_string(),
        RecordValue::Unavailable => "unavailable".to_string(),
    }
}

/// 宽容数值解析：int 词素 → Int；float 词素 → Float（保真）；否则 Str + notice。
fn parse_field(
    collector: &mut CheckinNoticeCollector,
    line_no: u64,
    record: &str,
    field: &str,
    token: &str,
) -> RecordValue {
    if let Ok(i) = token.parse::<i64>() {
        return RecordValue::Int(i);
    }
    if let Ok(f) = token.parse::<f64>() {
        if f.is_finite() {
            if token.contains(['.', 'e', 'E']) {
                collector.push(CheckinNotice {
                    line_no,
                    kind: CheckinNoticeKind::FloatFieldTolerated {
                        record: record.to_string(),
                        field: field.to_string(),
                    },
                });
            }
            return RecordValue::Float(f);
        }
    }
    collector.push(CheckinNotice {
        line_no,
        kind: CheckinNoticeKind::NonNumericField {
            record: record.to_string(),
            field: field.to_string(),
        },
    });
    RecordValue::Str(token.to_string())
}

/// 逗号分隔字段切分（兼容 AOSP 引号字段：`9,hsp,<idx>,<uid>,"<name 含逗号>"`；
/// 引号内 `""` 表示字面引号；引号在字段值中被剥离）。
fn split_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => fields.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    fields.push(cur);
    fields
}

/// 轻量整文件预扫描：取首个结构有效且 reportVersion 为整数的 vers 行版本号，
/// 供 st 布局选择使用（类别行可能出现在 vers 之前）。
///
/// 结构校验与流式解析同口径（wire 8/9、uid 可解析、type ∈ {i,l}、非 h/hsp、
/// label=vers、版本词素可解析为 i64），因此结果与 build_vers 的"首个有效声明
/// 保留"一致；重复 vers 的 malformed 行为仍由 build_vers 在流式阶段负责，
/// 其他类别仍按流式 `stats.report_version` 口径，不受预扫描影响。
fn prescan_report_version(text: &str) -> Option<i64> {
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let fields = split_fields(line);
        if fields.len() < 5 || (fields[0] != "9" && fields[0] != "8") {
            continue;
        }
        if fields[1] == "hsp" || fields[1] == "h" {
            continue;
        }
        if fields[2] != "i" && fields[2] != "l" {
            continue;
        }
        if fields[1].parse::<u32>().is_err() {
            continue;
        }
        if fields[3] != "vers" {
            continue;
        }
        if let Ok(v) = fields[4].parse::<i64>() {
            return Some(v);
        }
    }
    None
}

/// 轻量整文件预扫描：是否存在任一结构有效的 gwfcd 记录行（位置不限），
/// 供 gble v17 布局歧义判定使用（结构校验与 prescan_report_version 同口径）。
fn prescan_has_gwfcd(text: &str) -> bool {
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let fields = split_fields(line);
        if fields.len() < 4 || (fields[0] != "9" && fields[0] != "8") {
            continue;
        }
        if fields[1] == "hsp" || fields[1] == "h" {
            continue;
        }
        if fields[2] != "i" && fields[2] != "l" {
            continue;
        }
        if fields[1].parse::<u32>().is_err() {
            continue;
        }
        if fields[3] == "gwfcd" {
            return true;
        }
    }
    false
}

/// 解析 checkin 文本（整个 checkin 段 body 或裸 checkin 文件内容）。
pub fn parse_checkin_text(text: &str, ctx: &CheckinParseContext<'_>) -> CheckinParseOutput {
    let mut collector = CheckinNoticeCollector::default();
    let mut stats = CheckinStats::default();
    let mut records: Vec<StandardRecord> = Vec::new();
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();
    let prescanned_vers = prescan_report_version(text);
    let prescanned_has_gwfcd = prescan_has_gwfcd(text);
    // gn 单例：首条 gn 行生效，后续行 notice + 忽略（BH 第二条整链 error）
    let mut gn_seen = false;
    // pws 单例：首个成功行生效（pws_seen 仅在成功记录后置位），重复行固定
    // notice 跳过不合并（parseSystemPowerUseSummary 既有值语义）。
    let mut pws_seen = false;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx as u64 + 1;
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<String> = split_fields(line);
        // 结构：wire(8|9) 开头（SRC-004 wire 标记）
        if fields.len() < 2 || (fields[0] != "9" && fields[0] != "8") {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: "not a checkin record line (wire marker mismatch)".to_string(),
                },
            });
            stats.skipped += 1;
            continue;
        }
        // h（历史行）/hsp（字符串池）：结构已识别、语义未实现（M1-1），跳过 + notice
        if fields[1] == "hsp" || fields[1] == "h" {
            let label = fields[1].clone();
            stats.lines_total += 1;
            let stat = stats.per_type.entry(label.clone()).or_default();
            stat.lines += 1;
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::DeferredRecordType { record: label },
            });
            stat.skipped += 1;
            stats.skipped += 1;
            continue;
        }
        // 记录行：wire(8|9), uid, type(i|l), label, 字段…
        if fields.len() < 4 || (fields[2] != "i" && fields[2] != "l") {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: "not a checkin record line (type marker mismatch)".to_string(),
                },
            });
            stats.skipped += 1;
            continue;
        }
        let uid = match fields[1].parse::<u32>() {
            Ok(u) => u,
            Err(_) => {
                collector.push(CheckinNotice {
                    line_no,
                    kind: CheckinNoticeKind::MalformedLine {
                        detail: format!("invalid uid token {:?}", fields[1]),
                    },
                });
                stats.skipped += 1;
                continue;
            }
        };
        let label = fields[3].clone();
        let payload: Vec<&str> = fields[4..].iter().map(String::as_str).collect();
        stats.lines_total += 1;
        stats.per_type.entry(label.clone()).or_default().lines += 1;

        let built = match label.as_str() {
            "vers" => build_vers(ctx, line_no, &payload, &mut collector, &mut stats),
            "bt" => build_bt(ctx, line_no, uid, &payload, &mut collector, &mut stats),
            "st" => build_st(ctx, line_no, uid, &payload, prescanned_vers, &mut collector),
            "wl" => build_wl(ctx, line_no, uid, &payload, prescanned_vers, &mut collector),
            "gble" => build_gble(
                ctx,
                line_no,
                uid,
                &payload,
                prescanned_vers,
                prescanned_has_gwfcd,
                &mut collector,
            ),
            "uid" => build_uid(ctx, line_no, &payload, &mut collector),
            "dc" => build_dc(ctx, line_no, uid, &payload, prescanned_vers, &mut collector),
            "ua" => build_ua(ctx, line_no, uid, &payload, &mut collector),
            "pwi" => build_pwi(ctx, line_no, uid, &payload, &mut collector),
            "pws" => build_pws(ctx, line_no, &payload, &mut collector, &mut pws_seen),
            "fg" | "vib" | "fla" | "cam" | "vid" | "aud" => {
                build_app_simple_counter(ctx, line_no, uid, &label, &payload, &mut collector)
            }
            "wfl" => build_app_wifi(ctx, line_no, uid, &payload, &mut collector),
            "blem" => build_app_accum_row(
                ctx,
                line_no,
                uid,
                "blem",
                &payload,
                &APP_BLUETOOTH_MISC_FIELDS,
                &mut collector,
            ),
            "cpu" => build_app_cpu(ctx, line_no, uid, &label, &payload, &mut collector),
            "pr" => build_app_process(ctx, line_no, uid, &payload, &mut collector),
            "awl" => build_app_awl(ctx, line_no, uid, &label, &payload, &mut collector),
            "ctf" => build_ctf(ctx, line_no, uid, &label, &payload, &mut collector),
            "gcf" => build_gcf(ctx, line_no, uid, &label, &payload, &mut collector),
            "jbc" => build_jbc(ctx, line_no, uid, &label, &payload, &mut collector),
            "fgs" => build_app_fgs(ctx, line_no, uid, &label, &payload, &mut collector),
            "wmct" => build_system_wmct(ctx, line_no, uid, &label, &payload, &mut collector),
            "csd" | "dsd" => build_step_data(ctx, line_no, &label, &payload, &mut collector),
            "kwl" | "wr" | "wua" | "sy" | "jb" => {
                build_keyed_category(ctx, line_no, uid, &label, &payload, &mut collector)
            }
            "nt" => build_app_network(ctx, line_no, uid, &payload, &mut collector),
            "gn" => build_global_network(ctx, line_no, &payload, &mut collector, &mut gn_seen),
            l if time_count_levels(l).is_some() => {
                build_system_time_count_pair(ctx, line_no, uid, l, &payload, &mut collector)
            }
            l if CONTROLLER_CATEGORIES.contains(&l) => build_controller(
                ctx,
                line_no,
                uid,
                l,
                &payload,
                prescanned_vers,
                &mut collector,
            ),
            _ => {
                collector.push(CheckinNotice {
                    line_no,
                    kind: CheckinNoticeKind::UnknownRecordType {
                        record: label.clone(),
                    },
                });
                None
            }
        };

        let stat = stats.per_type.entry(label).or_default();
        match built {
            Some(rec) => {
                if seen_ids.insert(rec.id.to_hex()) {
                    records.push(rec);
                    stat.records += 1;
                    stats.records += 1;
                } else {
                    stats.duplicates += 1;
                }
            }
            None => {
                stat.skipped += 1;
                stats.skipped += 1;
            }
        }
    }

    CheckinParseOutput {
        records,
        notices: collector.finish(),
        stats,
    }
}

/// raw 记录构造。
///
/// `position_line`：加法语义类别（ua/pwi）传 `Some(line_no)`——同一行值在不同行
/// 出现时旧 BH 是累加/append（每次出现都算数），raw 身份引入真实行位置可让
/// `parse_checkin_text` 的值身份去重保留每次出现；非加法类别传 None（同值同行
/// 语义重复仍去重，既有语义不变）。投影层 record_id 另按 projector 语义派生，
/// 不受此参数影响。
fn build_record(
    ctx: &CheckinParseContext<'_>,
    record_kind: RecordKind,
    entity_key: &str,
    metric_name: &str,
    values: BTreeMap<String, RecordValue>,
    position_line: Option<u64>,
) -> StandardRecord {
    let scope = AggregationScope::since_charged();
    let semantic_owned: Vec<(String, String)> = values
        .iter()
        .map(|(k, v)| (k.clone(), value_str(v)))
        .collect();
    let semantic: Vec<(&str, &str)> = semantic_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let record_id = record_id_v1(&RecordIdInputs {
        source_id: ctx.source_id,
        entry_name: Some(ctx.entry_name),
        byte_offset: None,
        line_no: position_line,
        record_kind,
        entity_key,
        metric_name,
        scope_key: &scope.scope_key(),
        semantic: &semantic,
    });
    StandardRecord {
        id: record_id,
        order_key: CanonicalOrderKey {
            clock: bh_domain::time::Clock::WallClock,
            segment_id: SegmentId(1),
            optional_time: None,
            entity_key: EntityKey(entity_key.to_string()),
            record_kind,
            metric_name: metric_name.to_string(),
            scope_key: scope.scope_key(),
            source_id: *ctx.source_id,
            record_id,
        },
        scope,
        time: None,
        values,
        quality: Quality::measured(),
        warnings: Vec::new(),
    }
}

/// uid 归属实体键（M1-3）：uid=0 系统级为空；其余 `uid|<app_id>|<user_id>`
/// （AppID 剥离 user 位 + shared GID 归一，user_id=uid/100000）。
fn uid_entity_key(uid: u32) -> String {
    if uid == 0 {
        String::new()
    } else {
        EntityRef::Uid {
            uid: app_id(uid),
            user: UserId(user_id(uid)),
        }
        .sort_key()
        .0
    }
}

/// `vers` 行：字段 0 = reportVersion（旧 BH parseSlice(&reportVersion) 语义锚点）。
/// 其余字段语义未登记，原样保留在 raw_tail，不命名、不补值。
fn build_vers(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
    stats: &mut CheckinStats,
) -> Option<StandardRecord> {
    let version = payload.first().and_then(|t| t.parse::<i64>().ok());
    let version = match version {
        Some(v) => v,
        None => {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: "vers line without integer report version".to_string(),
                },
            });
            return None;
        }
    };
    if stats.report_version.is_some() {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: "multiple vers lines; first declaration kept".to_string(),
            },
        });
        return None;
    }
    stats.report_version = Some(version);
    let mut values = BTreeMap::new();
    values.insert("report_version".to_string(), RecordValue::Int(version));
    if payload.len() > 1 {
        values.insert(
            "raw_tail".to_string(),
            RecordValue::Str(payload[1..].join(",")),
        );
    }
    Some(build_record(
        ctx,
        RecordKind::Annotation,
        "",
        "checkin.vers",
        values,
        None,
    ))
}

/// `bt` 行：字段消费**严格受版本登记列数约束**（v11..36 登记表 + 仅 v27..36
/// 消费第 12 列 screenDozeTime 扩展）。额外列只 notice 不入值；缺失字段保持
/// Missing 不补 0；版本 <11 / >36 / 未知走 **restricted 安全降级**（P26／ADR-D7
/// 决定一）：不套用 ≤36 布局、不产 raw，跳过 + `RestrictedVersion`，逐字段缺口
/// 由 capability-detail/v1 声明（旧 draft carry-over 已废止）。
fn build_bt(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
    stats: &mut CheckinStats,
) -> Option<StandardRecord> {
    let exp = match bt_expected_columns(stats.report_version) {
        Some(exp) => exp,
        None => {
            // restricted 安全降级（P26／ADR-D7 决定一）：未登记版本不产 raw，
            // 不得按 ≤36 布局猜值；缺口由 capability-detail/v1 逐字段声明。
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::RestrictedVersion {
                    record: "bt".to_string(),
                    detail: format!(
                        "report version {:?} outside registered 11..36; bt raw parsing skipped (restricted safe degradation)",
                        stats.report_version
                    ),
                },
            });
            return None;
        }
    };
    if payload.len() < exp {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MissingColumns {
                record: "bt".to_string(),
                expected: exp,
                actual: payload.len(),
            },
        });
    } else if payload.len() > exp {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: "bt".to_string(),
                expected: exp,
                actual: payload.len(),
            },
        });
    }
    // 消费上限 = 版本登记列数（额外观察列不入值）
    let consume = payload.len().min(exp);
    let mut values = BTreeMap::new();
    for (i, token) in payload[..consume].iter().enumerate() {
        if i < BT_FIELDS.len() {
            let v = parse_field(collector, line_no, "bt", BT_FIELDS[i], token);
            values.insert(BT_FIELDS[i].to_string(), v);
        } else {
            // 第 12 列（列位 11）：仅 v27..36 登记窗口可达（consume=12）
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::ExtensionColumnHandled {
                    record: "bt".to_string(),
                    detail: format!(
                        "column 12 (screenDozeTime, v27..36 registered evolution) stored as {BT_EXT_FIELD}"
                    ),
                },
            });
            let v = parse_field(collector, line_no, "bt", BT_EXT_FIELD, token);
            values.insert(BT_EXT_FIELD.to_string(), v);
        }
    }
    // 登记列内缺失 → 显式 Missing（不补 0）
    for name in BT_FIELDS.iter().take(exp) {
        values
            .entry(name.to_string())
            .or_insert(RecordValue::Missing);
    }
    if exp > BT_FIELDS.len() {
        values
            .entry(BT_EXT_FIELD.to_string())
            .or_insert(RecordValue::Missing);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.bt",
        values,
        None,
    ))
}

/// `st` 行（STATE_TIME_DATA，旧 BH parseAppStateTime）：固定列布局按版本窗口
/// 消费（v11..16 3 列 / v17..28 6 列 / v29..36 7 列，source-registry.yaml record_layouts.st），
/// 布局版本取整文件预扫描的首个有效 vers（类别行可在 vers 之前）。
/// 仅已登记版本产 raw 记录；无有效 vers / <11 / >=37 跳过 +
/// `RestrictedVersion`，不产 raw 记录。额外列只 `ExtraColumnsIgnored` 不入值；
/// 缺失列保持 Missing + `MissingColumns`，不补 0；数值沿用 parse_field 宽容口径。
/// raw metric=checkin.st、Aggregate、uid 归属实体，position=Some(line_no)——
/// 旧 BH 对 st 是累加语义，行位置入身份使完全相同的行重复保留。
fn build_st(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    prescanned_vers: Option<i64>,
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let fields = match st_layout(prescanned_vers) {
        Some(f) => f,
        None => {
            // restricted（设计 5.2）：无有效 vers 或版本超出登记 11..36
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::RestrictedVersion {
                    record: "st".to_string(),
                    detail: format!(
                        "report version {:?} outside registered 11..36 (v37+ layouts unimplemented); st raw parsing skipped",
                        prescanned_vers
                    ),
                },
            });
            return None;
        }
    };
    let expected = fields.len();
    if payload.len() < expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MissingColumns {
                record: "st".to_string(),
                expected,
                actual: payload.len(),
            },
        });
    } else if payload.len() > expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: "st".to_string(),
                expected,
                actual: payload.len(),
            },
        });
    }
    let consume = payload.len().min(expected);
    let mut values = BTreeMap::new();
    for (i, token) in payload[..consume].iter().enumerate() {
        let v = parse_field(collector, line_no, "st", fields[i], token);
        values.insert(fields[i].to_string(), v);
    }
    // 登记列内缺失 → 显式 Missing（不补 0）
    for name in fields.iter() {
        values
            .entry(name.to_string())
            .or_insert(RecordValue::Missing);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.st",
        values,
        Some(line_no),
    ))
}

/// `wl` 行（WAKELOCK_DATA，旧 BH parseAppWakelock）：`<name>` + full/partial/window
/// 各组按版本窗口固定列布局消费（v11..18 10 列 / v19..20 16 列 / v21..22 19 列 / v23..36 四组 25 列，
/// source-registry.yaml record_layouts.wl），布局版本同 st 取整文件预扫描 vers。
/// name 缺失/为空或任一必需标记（f/p/w；v23..36 另有 bp）缺失/错误 → MalformedLine 并跳过；
/// 所有必需标记存在且正确时尾部数值缺失 → Missing + `MissingColumns` 不补 0，
/// extra → `ExtraColumnsIgnored` 不入值。仅已登记的 v11..36 产 raw 记录；无有效 vers /
/// <11 / >=37 跳过 + `RestrictedVersion`。数值沿用 parse_field
/// （-1 未跟踪哨兵保留 Int(-1)）。raw metric=checkin.wl、Aggregate、uid 归属实体，
/// position=Some(line_no)——旧 BH 对 wl 同名跨行是合并（累加/取最大）语义，
/// raw 不跨行合并，行位置入身份使完全相同的行重复保留。
fn build_wl(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    prescanned_vers: Option<i64>,
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let layout = match wl_layout(prescanned_vers) {
        Some(l) => l,
        None => {
            // restricted（设计 5.2）：无有效 vers 或版本超出登记 11..36
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::RestrictedVersion {
                    record: "wl".to_string(),
                    detail: format!(
                        "report version {:?} outside registered 11..36 (v37+ layouts unimplemented); wl raw parsing skipped",
                        prescanned_vers
                    ),
                },
            });
            return None;
        }
    };
    // name 缺失/为空 → MalformedLine 跳过
    if payload.first().is_none_or(|n| n.is_empty()) {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: "wl line without wakelock name".to_string(),
            },
        });
        return None;
    }
    // 必需标记逐一验证（只验证不入值）：任一缺失或错误 → MalformedLine 跳过
    for (idx, marker) in layout.markers {
        if payload.get(*idx).copied() != Some(*marker) {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: format!(
                        "wl required marker {marker:?} missing or wrong at column {idx}"
                    ),
                },
            });
            return None;
        }
    }
    // 所有必需标记存在且正确 → 列数核对：尾部数值缺失 / 额外列
    if payload.len() < layout.expected_columns {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MissingColumns {
                record: "wl".to_string(),
                expected: layout.expected_columns,
                actual: payload.len(),
            },
        });
    } else if payload.len() > layout.expected_columns {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: "wl".to_string(),
                expected: layout.expected_columns,
                actual: payload.len(),
            },
        });
    }
    let mut values = BTreeMap::new();
    for &(col, field) in layout.fields {
        if let Some(token) = payload.get(col) {
            let v = if field == "name" {
                RecordValue::Str(token.to_string())
            } else {
                parse_field(collector, line_no, "wl", field, token)
            };
            values.insert(field.to_string(), v);
        }
    }
    // 登记列内缺失 → 显式 Missing（不补 0）
    for &(_, field) in layout.fields {
        values
            .entry(field.to_string())
            .or_insert(RecordValue::Missing);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.wl",
        values,
        Some(line_no),
    ))
}

/// `gble` 行（GLOBAL_BLUETOOTH_DATA / global bluetooth controller，旧 BH
/// parseGlobalBluetooth + parseControllerData gble 分支；专用分派，不走
/// CONTROLLER_CATEGORIES）：v11..16 固定 4 列序 idle,rx,tx_0,power（多于 4 列
/// 忽略尾部 + ExtraColumnsIgnored）；v17..21 序 idle,rx,power,tx…（tx_i = 列位
/// 3+i，所有 tx 保留）。少于 4 列 → MalformedLine 跳过。布局版本同 st/wl 取
/// 整文件预扫描 vers；仅 v11..21 产 raw，无有效 vers / <11 / >=22（v22+ 布局
/// 未实现）跳过 + RestrictedVersion。
/// v17 布局歧义按整文件 gwfcd（位置不限）+ tx 数（= 列数-3）判定（既定决策）：
/// 有 gwfcd 不交换；无 gwfcd 且 tx 数恰为 1 交换 power_mah 与 tx_0_time_msec；
/// 无 gwfcd 且 tx 数不为 1 不交换——每条有效 gble 发 `AmbiguousLayoutResolved`
/// （detail 固定文本，不含输入数值）。数值沿用 parse_field 保真口径。
/// raw metric=checkin.gble、Aggregate、uid 归属实体，position=None——
/// 真重复（同 ID 同内容）按既有规则去重。
fn build_gble(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    prescanned_vers: Option<i64>,
    has_gwfcd: bool,
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let layout = match gble_layout(prescanned_vers) {
        Some(l) => l,
        None => {
            // restricted（设计 5.2）：无有效 vers 或版本超出登记 11..36
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::RestrictedVersion {
                    record: "gble".to_string(),
                    detail: format!(
                        "report version {:?} outside registered 11..21 (v22+ layouts unimplemented); gble raw parsing skipped",
                        prescanned_vers
                    ),
                },
            });
            return None;
        }
    };
    if payload.len() < layout.min_columns {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: format!(
                    "gble controller data needs <idle>,<rx>,<power>,tx… (>=4 fields), got {}",
                    payload.len()
                ),
            },
        });
        return None;
    }
    let mut values = BTreeMap::new();
    match layout.order {
        GbleOrder::Fixed4 => {
            // v11..16：4 列固定序 idle,rx,tx_0,power；多于 4 列忽略尾部不入值
            if payload.len() > layout.columns.len() {
                collector.push(CheckinNotice {
                    line_no,
                    kind: CheckinNoticeKind::ExtraColumnsIgnored {
                        record: "gble".to_string(),
                        expected: layout.columns.len(),
                        actual: payload.len(),
                    },
                });
            }
            for (i, name) in layout.columns.iter().enumerate() {
                let v = parse_field(collector, line_no, "gble", name, payload[i]);
                values.insert(name.to_string(), v);
            }
        }
        GbleOrder::PrefixTx => {
            // v17..21：序 idle,rx,power,tx…；v17 布局歧义按整文件 gwfcd + tx 数判定
            let swap = prescanned_vers == Some(17) && !has_gwfcd && payload.len() == 4;
            if prescanned_vers == Some(17) {
                let detail = if has_gwfcd {
                    GBLE_V17_GWFCD_PRESENT
                } else if payload.len() == 4 {
                    GBLE_V17_NO_GWFCD_SINGLE_TX
                } else {
                    GBLE_V17_NO_GWFCD_TX_NOT_ONE
                };
                collector.push(CheckinNotice {
                    line_no,
                    kind: CheckinNoticeKind::AmbiguousLayoutResolved {
                        record: "gble".to_string(),
                        detail: detail.to_string(),
                    },
                });
            }
            if swap {
                // 交换 power_mah 与 tx_0_time_msec（列位 2/3）
                for (i, name) in ["idle_time_msec", "rx_time_msec"].iter().enumerate() {
                    let v = parse_field(collector, line_no, "gble", name, payload[i]);
                    values.insert(name.to_string(), v);
                }
                let tx = parse_field(collector, line_no, "gble", "tx_0_time_msec", payload[2]);
                values.insert("tx_0_time_msec".to_string(), tx);
                let pwr = parse_field(collector, line_no, "gble", "power_mah", payload[3]);
                values.insert("power_mah".to_string(), pwr);
            } else {
                for (i, name) in layout.columns.iter().enumerate() {
                    let v = parse_field(collector, line_no, "gble", name, payload[i]);
                    values.insert(name.to_string(), v);
                }
                for (i, token) in payload[layout.tx_index_base..].iter().enumerate() {
                    let name = format!("tx_{i}_time_msec");
                    let v = parse_field(collector, line_no, "gble", &name, token);
                    values.insert(name, v);
                }
            }
        }
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.gble",
        values,
        None,
    ))
}

/// `uid` 行：`<uid>,<pkg>`（AOSP uid 声明；旧 BH parsePackageManager 锚点）。
/// values 新增 `app_id`/`user_id` 整数值（M1-3：app_id=AppID(uid) 含 shared
/// GID 归一、user_id=uid/100000）；package raw entity 为 `package|<pkg>|<user_id>`。
/// 额外字段语义未登记，原样保留在 raw_tail。
fn build_uid(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let (uid_tok, pkg) = match (payload.first(), payload.get(1)) {
        (Some(u), Some(p)) => (*u, *p),
        _ => {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: "uid line needs <uid>,<package> payload".to_string(),
                },
            });
            return None;
        }
    };
    let uid = match uid_tok.parse::<u32>() {
        Ok(u) => u,
        Err(_) => {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: format!("uid line with invalid uid token {:?}", uid_tok),
                },
            });
            return None;
        }
    };
    let package = match PackageName::new(pkg) {
        Ok(p) => p,
        Err(_) => {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: format!("uid line with invalid package name {:?}", pkg),
                },
            });
            return None;
        }
    };
    let mut values = BTreeMap::new();
    values.insert("uid".to_string(), RecordValue::Int(uid as i64));
    values.insert("app_id".to_string(), RecordValue::Int(app_id(uid) as i64));
    values.insert("user_id".to_string(), RecordValue::Int(user_id(uid) as i64));
    values.insert(
        "package".to_string(),
        RecordValue::Str(package.as_str().to_string()),
    );
    if payload.len() > 2 {
        values.insert(
            "raw_tail".to_string(),
            RecordValue::Str(payload[2..].join(",")),
        );
    }
    let entity = EntityRef::Package {
        package,
        user: UserId(user_id(uid)),
    }
    .sort_key()
    .0;
    Some(build_record(
        ctx,
        RecordKind::Entity,
        &entity,
        "checkin.uid",
        values,
        None,
    ))
}

/// 控制器数据行（ble/gmcd/mcd/wfcd/gwfcd）——C0/C1 版本选择布局：
///
/// - C0（legacy 形状）：`<idle_time>, <rx_time>, <power_ma_ms>, tx_time…`
///   （旧 BH parseControllerData），最少 4 列，tx_i = payload3 起。
/// - C1（仅整文件预扫描 vers ∈ 34..=36）：`<idle_time>, <rx_time>,
///   <power_ma_ms>, <rail_ma_ms>, tx_time…`，最少 5 列，index3 = rail
///   （monitored_rail_charge_consumed_mah），tx_i = payload4 起。
///
/// 其余状态（无有效 vers、<11、11..33、v37+）一律保留 legacy C0 raw 形状：
/// v37+ 回退只是兼容现状，不登记支持、不进 records/v1 投影。版本选择用整文件
/// prescan_report_version 的首个结构有效整数 vers（类别行可先于 vers 行）。
fn build_controller(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    label: &str,
    payload: &[&str],
    prescanned_vers: Option<i64>,
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    // C0/C1 布局查表（P25 数据驱动，crate::layout::controller_layout）：
    // 34..36=C1，其余状态（含无有效 vers/<11/>36）显式 C0 fallback（兼容现状）。
    let layout = controller_layout(prescanned_vers);
    let c1 = layout.kind == "C1";
    let fixed: &[&str] = layout.fixed;
    // 最少列数 = 固定字段 + 至少 1 个 tx level（旧 BH 同口径）。
    let min_columns = layout.min_columns;
    if payload.len() < min_columns {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: if c1 {
                    format!(
                        "{label} controller data needs <idle>,<rx>,<power>,<rail>,tx… (>=5 fields), got {}",
                        payload.len()
                    )
                } else {
                    format!(
                        "{label} controller data needs <idle>,<rx>,<power>,tx… (>=4 fields), got {}",
                        payload.len()
                    )
                },
            },
        });
        return None;
    }
    let mut values = BTreeMap::new();
    for (i, name) in fixed.iter().enumerate() {
        let v = parse_field(collector, line_no, label, name, payload[i]);
        values.insert(name.to_string(), v);
    }
    for (i, token) in payload[fixed.len()..].iter().enumerate() {
        let v = parse_field(
            collector,
            line_no,
            label,
            &format!("tx_{i}_time_msec"),
            token,
        );
        values.insert(format!("tx_{i}_time_msec"), v);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        &format!("checkin.{label}"),
        values,
        None,
    ))
}

/// `dc` 行（system battery_discharge，parseLine 按字段序填充）：
/// 字段序 lower_bound, upper_bound, screen_on, screen_off, total_mah,
/// total_mah_screen_off（前 4 列百分点 double，第 5/6 列 int64 mAh；frozen proto
/// `BatteryDischarge` 字段 1..6），其后 4 列为 AOSP v27+/v32+ 的 doze 扩展：
/// screen_doze（百分点）、total_mah_screen_doze / total_mah_light_doze /
/// total_mah_deep_doze（mAh；AOSP BatteryStats-v27.java:3363-3376、
/// BatteryStats-v32.java:3740-3755）。另允许 4/5 列的旧布局：缺列省略键、不补 0；
/// 第 11 列起静默忽略。
/// P26 restricted 安全降级（ADR-D7 决定一）：dc 布局随版本变化（6/8/10 列），
/// 未登记版本（无有效 vers / <11 / >36）不产 raw，跳过 + `RestrictedVersion`；
/// 11..36（含 22..26 未确认窗口）保持现状无版本门。版本取整文件预扫描 vers
/// （registry dc.version_selection 口径）。
fn build_dc(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    prescanned_vers: Option<i64>,
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    if !matches!(prescanned_vers, Some(v) if (11..=36).contains(&v)) {
        // restricted 安全降级（P26／ADR-D7 决定一）：未登记版本不套用 ≤36 布局。
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::RestrictedVersion {
                record: "dc".to_string(),
                detail: format!(
                    "report version {:?} outside registered 11..36; dc raw parsing skipped (restricted safe degradation)",
                    prescanned_vers
                ),
            },
        });
        return None;
    }
    const DC_FIELDS: [&str; 10] = [
        "lower_bound",
        "upper_bound",
        "screen_on",
        "screen_off",
        "total_mah",
        "total_mah_screen_off",
        "screen_doze",
        "total_mah_screen_doze",
        "total_mah_light_doze",
        "total_mah_deep_doze",
    ];
    if payload.len() < 4 {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: format!(
                    "dc needs at least 4 fields (lower_bound,upper_bound,screen_on,screen_off), got {}",
                    payload.len()
                ),
            },
        });
        return None;
    }
    let mut values = BTreeMap::new();
    let taken = payload.len().min(DC_FIELDS.len());
    for (i, token) in payload[..taken].iter().enumerate() {
        let v = parse_field(collector, line_no, "dc", DC_FIELDS[i], token);
        values.insert(DC_FIELDS[i].to_string(), v);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.dc",
        values,
        None,
    ))
}

/// user activity 名称（frozen pb 枚举：OTHER=0, BUTTON=1, TOUCH=2, ACCESSIBILITY=3；
/// 超出枚举的位置按 projector 回退 `act<j>`）。
pub fn user_activity_name(index: usize) -> String {
    match index {
        0 => "other".to_string(),
        1 => "button".to_string(),
        2 => "touch".to_string(),
        3 => "accessibility".to_string(),
        j => format!("act{j}"),
    }
}

/// `ua` 行（app user_activity，parseAppUserActivity）：`<count…>` 按位对应
/// OTHER/BUTTON/TOUCH/ACCESSIBILITY 枚举（pb 证据：ua,1,2,0 →
/// OTHER=1, BUTTON=2, TOUCH=0）。系统 uid（AppID==0）按旧 BH 规则忽略。
fn build_ua(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    if app_id(uid) == 0 {
        // 旧 BH parseSection：AppID(rawUID)==0 直接忽略（不产生数据）
        return None;
    }
    let mut values = BTreeMap::new();
    values.insert("uid".to_string(), RecordValue::Int(uid as i64));
    for (i, token) in payload.iter().enumerate() {
        let v = parse_field(collector, line_no, "ua", &user_activity_name(i), token);
        values.insert(user_activity_name(i), v);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.ua",
        values,
        Some(line_no),
    ))
}

/// `pwi` 行（power use item，parseAppSystemPowerUseItem）：
/// `<rawName>,<computedPowerMah>[,<flag>,<screenPowerMah>,<proportionalSmearMah>]`。
/// rawName=="uid" 时 flag=isSystem；具名系统项 flag=shouldHide，screen/smear 不消费。
/// 数值保真，未知 rawName 留待投影层显式标记。
fn build_pwi(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    if payload.len() < 2 {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: format!(
                    "pwi needs <rawName>,<computedPowerMah>, got {} fields",
                    payload.len()
                ),
            },
        });
        return None;
    }
    let mut values = BTreeMap::new();
    values.insert("name".to_string(), RecordValue::Str(payload[0].to_string()));
    let power = parse_field(collector, line_no, "pwi", "computed_power_mah", payload[1]);
    values.insert("computed_power_mah".to_string(), power);
    // AOSP C1：具名行为 computed/shouldHide/screen=0/smear=0；UID 行为
    // computed/isSystem/screenPower/proportionalSmear。只在对应行语义下消费。
    if let Some(flag) = payload.get(2) {
        let field = if payload[0] == "uid" {
            "is_system"
        } else {
            "should_hide"
        };
        values.insert(
            field.to_string(),
            parse_field(collector, line_no, "pwi", field, flag),
        );
    }
    if payload[0] == "uid" {
        for (index, field) in [(3, "screen_power_mah"), (4, "proportional_smear_mah")] {
            if let Some(token) = payload.get(index) {
                values.insert(
                    field.to_string(),
                    parse_field(collector, line_no, "pwi", field, token),
                );
            }
        }
    }
    if payload.len() > 5 {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: "pwi".to_string(),
                expected: 5,
                actual: payload.len(),
            },
        });
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.pwi",
        values,
        Some(line_no),
    ))
}

/// `pws` 行（System.PowerUseSummary，parseSystemPowerUseSummary
/// checkin_parse.go:1624-1639）：4 列 `<battery_capacity_mah>,<computed_power_mah>,
/// <min_drained_power_mah>,<max_drained_power_mah>` 按 proto 字段序消费，均归一
/// `RecordValue::Float`（整数词素同样归一 Float）；metric=`checkin.pws`、entity
/// 恒空串、kind=Aggregate，不取行 uid、不加版本门。首个成功行保留；重复行
/// （`pws_seen` 已置位）记 `MalformedLine.detail="power use summary field already
/// exists"` 跳过且不合并——对照 Go 先查既有值再解析（报错行不置位、不阻止
/// 后续成功行，首行值不覆盖、不跨行累加）。短行缺列 Missing + `MissingColumns`
/// 不补 0；额外列 `ExtraColumnsIgnored` 不入值；消费列非有限浮点词素 →
/// MalformedLine 整行不生效（Go parseValue float 槽解析失败 errs 语义）。
fn build_pws(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
    seen: &mut bool,
) -> Option<StandardRecord> {
    const PWS_FIELDS: [&str; 4] = [
        "battery_capacity_mah",
        "computed_power_mah",
        "min_drained_power_mah",
        "max_drained_power_mah",
    ];
    if *seen {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: "power use summary field already exists".to_string(),
            },
        });
        return None;
    }
    if payload.len() > PWS_FIELDS.len() {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: "pws".to_string(),
                expected: PWS_FIELDS.len(),
                actual: payload.len(),
            },
        });
    } else if payload.len() < PWS_FIELDS.len() {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MissingColumns {
                record: "pws".to_string(),
                expected: PWS_FIELDS.len(),
                actual: payload.len(),
            },
        });
    }
    let mut values = BTreeMap::new();
    for (i, token) in payload.iter().take(PWS_FIELDS.len()).enumerate() {
        match token.parse::<f64>() {
            Ok(f) if f.is_finite() => {
                values.insert(PWS_FIELDS[i].to_string(), RecordValue::Float(f));
            }
            _ => {
                collector.push(CheckinNotice {
                    line_no,
                    kind: CheckinNoticeKind::MalformedLine {
                        detail: format!(
                            "pws field {} is not a finite float: {:?}",
                            PWS_FIELDS[i], token
                        ),
                    },
                });
                return None;
            }
        }
    }
    for field in PWS_FIELDS {
        values
            .entry(field.to_string())
            .or_insert(RecordValue::Missing);
    }
    *seen = true;
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        "",
        "checkin.pws",
        values,
        None,
    ))
}

/// 六类简单 App 累计项字段布局（`9,<uid>,l,<tag>,<total_time_msec>,<count>`，
/// 旧 BH parseAndAccumulate 双字段类别：fg/vib/fla/cam/vid/aud；proto
/// Audio/Camera/Flashlight/Foreground/Vibrator/Video 均
/// total_time_msec+count 两 float 字段）。
const APP_SIMPLE_COUNTER_FIELDS: [&str; 2] = ["total_time_msec", "count"];

/// cpu 类别字段布局（`9,<uid>,l,cpu,<user_time_ms>,<system_time_ms>,<power_ma_ms>`，
/// 旧 BH parseAndAccumulate 三字段类别：proto App.Cpu 三 float 字段
/// user_time_ms/system_time_ms/power_ma_ms，batterystats.proto:210-220；
/// 真机 checkin 恒 3 列，第 3 列样本中恒 0，P34 实测 1556/1556 行）。
const APP_CPU_FIELDS: [&str; 3] = ["user_time_ms", "system_time_ms", "power_ma_ms"];

const APP_WIFI_FIELDS: [&str; 10] = [
    "full_wifi_lock_time_msec",
    "scan_time_msec",
    "running_time_msec",
    "scan_count",
    "idle_time_msec",
    "rx_time_msec",
    "tx_time_msec",
    "scan_count_bg",
    "scan_actual_time_msec",
    "scan_actual_time_msec_bg",
];

const APP_BLUETOOTH_MISC_FIELDS: [&str; 11] = [
    "ble_scan_time_msec",
    "ble_scan_count",
    "ble_scan_count_bg",
    "ble_scan_actual_time_msec",
    "ble_scan_actual_time_msec_bg",
    "ble_scan_result_count",
    "ble_scan_result_count_bg",
    "unoptimized_scan_total_time_msec",
    "unoptimized_scan_total_time_msec_bg",
    "unoptimized_scan_max_time_msec",
    "unoptimized_scan_max_time_msec_bg",
];

/// awl（AGGREGATED_WAKELOCK_DATA）固定 2 列（P67；android-12 :337/:4366＋
/// android-13 :344/:4720-4727；proto AggregatedWakelock.PARTIAL_DURATION_MS/
/// BACKGROUND_PARTIAL_DURATION_MS android-12 :7417-7420）。since reset 不论
/// which（:4722）；列名沿 fg 族 total_time_msec 先例（ms 单位后缀）。
const APP_AWL_FIELDS: [&str; 2] = ["total_time_msec", "bg_time_msec"];

/// fgs（FOREGROUND_SERVICE_DATA）固定 2 列（P69，M3 收官切；android-12
/// :324/:4505-4506＋android-13 :331/:4866-4867；dumpTimer :3566-3576/:3834-3844
/// ＝roundUsToMs 四舍五入 totalTime＋count，totalTime!=0||count!=0 才发射，
/// timer null 不发射）。列名沿 fg 族 total_time_msec/count 先例。
const APP_FGS_FIELDS: [&str; 2] = ["total_time_msec", "count"];

/// wmct（WIFI_MULTICAST_TOTAL_DATA）固定 2 列（P69；android-12 :393/:4077-4083
/// ＋android-13 :400/:4476-4482；uid 恒 0，multicastWakeLockTimeTotalMicros/1000
/// **截断**非四舍五入＋count）。system 级（uid 0→entity 空串，uid_entity_key）。
const WMCT_FIELDS: [&str; 2] = ["total_time_msec", "count"];

/// 六类简单 App 累计项行：固定 2 列布局，raw 不设版本门（六类 case 均无
/// reportVersion 门；v22+ 含 v35 标签出现不等于该版本语义已支持）。短行保留
/// 已给字段、缺失列 Missing + `MissingColumns` 不补 0；额外列
/// `ExtraColumnsIgnored` 不入值；非数值 Str + `NonNumericField`。raw 不跨行
/// 合并（加法语义在投影层），position=Some(line_no) 保留完全相同行的重复出现。
fn build_app_simple_counter(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    build_app_accum_row(
        ctx,
        line_no,
        uid,
        tag,
        payload,
        &APP_SIMPLE_COUNTER_FIELDS,
        collector,
    )
}

/// cpu 类别行：固定 3 列布局，与六类同构（raw 无版本门；case cpuData 无
/// reportVersion 门，checkin_parse.go:801-806）。power_ma_ms 原样入值
/// （毫安·毫秒，不做 mAh 派生）；短行/额外列/非数值语义同六类。
fn build_app_cpu(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    build_app_accum_row(ctx, line_no, uid, tag, payload, &APP_CPU_FIELDS, collector)
}

const APP_PROCESS_FIELDS: [&str; 6] = [
    "user_time_msec",
    "system_time_msec",
    "foreground_time_msec",
    "starts",
    "anrs",
    "crashes",
];

fn build_app_process(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let expected = APP_PROCESS_FIELDS.len() + 1;
    if payload.len() < expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MissingColumns {
                record: "pr".to_string(),
                expected,
                actual: payload.len(),
            },
        });
    } else if payload.len() > expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: "pr".to_string(),
                expected,
                actual: payload.len(),
            },
        });
    }
    let Some(name) = payload.first().filter(|name| !name.is_empty()) else {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: "pr process name is missing".to_string(),
            },
        });
        return None;
    };
    let mut values = BTreeMap::new();
    values.insert("name".to_string(), RecordValue::Str(name.to_string()));
    for (index, field) in APP_PROCESS_FIELDS.iter().enumerate() {
        if let Some(token) = payload.get(index + 1) {
            values.insert(
                field.to_string(),
                parse_field(collector, line_no, "pr", field, token),
            );
        } else {
            values.insert(field.to_string(), RecordValue::Missing);
        }
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.pr",
        values,
        Some(line_no),
    ))
}

fn build_app_wifi(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let mut rec = build_app_accum_row(
        ctx,
        line_no,
        uid,
        "wfl",
        payload,
        &APP_WIFI_FIELDS,
        collector,
    )?;
    for field in APP_WIFI_FIELDS.iter().take(3) {
        if let Some(value) = rec.values.get_mut(*field) {
            *value = match *value {
                RecordValue::Int(v) => RecordValue::Float(v as f64 / 1000.0),
                RecordValue::Float(v) => RecordValue::Float(v / 1000.0),
                ref other => other.clone(),
            };
        }
    }
    Some(rec)
}

/// awl raw（P67）：共享累加族 builder，固定 2 列；raw 无版本门（P34 先例），
/// 版本边界只在 records/v1 投影（35..=36，Android 12+ 基线）。
fn build_app_awl(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    build_app_accum_row(ctx, line_no, uid, tag, payload, &APP_AWL_FIELDS, collector)
}

/// ctf（CPU_TIMES_AT_FREQ_DATA）变长双簇 raw（P68，M3 次切；android-12
/// :313/:4527-4573＋android-13 :320/:4888-4933；proto Cpu.ByFrequency
/// android-12 :7474-7482，FREQUENCY_INDEX＝ic+1 **1-based**，raw 键沿 wire
/// 0-based，tx_<i> 先例）。wire：`9,<uid>,l,ctf,<type>,<freqCount>,<total ms
/// ×N>,<screenOff ms ×N>`（N=freqCount；screenOff null→AOSP 补 0，wire 恒
/// 2N 值列；checkin 仅 STATS_SINCE_CHARGED＝since reset，android-13
/// :4279-4284）。type ∈ {A,T,FS,F,B,TS,HW,C}（android-13 :417/:942-950）
/// 原样 Str 保真不门控（枚举集登记 registry）；A＝ALL 主面，其余 procState
/// 分解 raw-only（投影只消费 A）。
///
/// freqCount 驱动期望值列 2N：短行 MissingColumns＋缺失索引键 Missing 不补
/// 0；长行 ExtraColumnsIgnored 只消费 2N；非数值 Str＋NonNumericField
/// （parse_field）。freqCount 缺失/非数值/负数 → MalformedLine＋仅留
/// type/freq_count 不产值键（双簇不可可靠切分，保守边界；真机 wire 恒有效）。
/// N=0 无值键。raw 无版本门（P34/P67 先例），版本边界只在 records/v1 投影
/// （35..=36）；position=Some(line_no) 保留完全相同行的重复出现。
fn build_ctf(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let mut values = BTreeMap::new();
    // type 列（payload[0]）：原样 Str 保真；缺失 → Missing
    let type_val = match payload.first() {
        Some(t) => RecordValue::Str((*t).to_string()),
        None => RecordValue::Missing,
    };
    values.insert("type".to_string(), type_val);
    // freq_count 列（payload[1]）：parse_field 保真（Int/Float/Str＋notice）
    let fc_val = match payload.get(1) {
        Some(t) => parse_field(collector, line_no, tag, "freq_count", t),
        None => RecordValue::Missing,
    };
    values.insert("freq_count".to_string(), fc_val.clone());
    // freqCount 必须非负 Int，否则双簇不可切分 → 仅留 type/freq_count
    let n = match &fc_val {
        RecordValue::Int(i) if *i >= 0 => *i as usize,
        _ => {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: format!(
                        "ctf freq_count invalid (need non-negative integer), dual-cluster times not parsed: {fc_val:?}"
                    ),
                },
            });
            return Some(build_record(
                ctx,
                RecordKind::Aggregate,
                &uid_entity_key(uid),
                &format!("checkin.{tag}"),
                values,
                Some(line_no),
            ));
        }
    };
    let expected = 2 * n;
    let rest = payload.get(2..).unwrap_or(&[]);
    if rest.len() < expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MissingColumns {
                record: tag.to_string(),
                expected: expected + 2,
                actual: payload.len(),
            },
        });
    } else if rest.len() > expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: tag.to_string(),
                expected: expected + 2,
                actual: payload.len(),
            },
        });
    }
    let consume = rest.len().min(expected);
    for (i, token) in rest[..consume].iter().enumerate() {
        // 前 N＝total 簇，后 N＝screenOff 簇（AOSP 写出序）
        let name = if i < n {
            format!("total_time_msec_{i}")
        } else {
            format!("screen_off_time_msec_{}", i - n)
        };
        let v = parse_field(collector, line_no, tag, &name, token);
        values.insert(name, v);
    }
    // 缺失索引键 → 显式 Missing（不补 0）
    for i in 0..n {
        values
            .entry(format!("total_time_msec_{i}"))
            .or_insert(RecordValue::Missing);
        values
            .entry(format!("screen_off_time_msec_{i}"))
            .or_insert(RecordValue::Missing);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        &format!("checkin.{tag}"),
        values,
        Some(line_no),
    ))
}

/// gcf（GLOBAL_CPU_FREQ_DATA）变长频率表 raw（P68；android-12 :312/:4210-4218
/// ＋android-13 :319/:4571-4578；proto SystemProto.CPU_FREQUENCY repeated
/// android-12 :7960-7966，kHz）。wire：`9,0,l,gcf,<freq kHz ×N>`（uid 恒 0；
/// **无 count 列**，payload 全量＝频率表；cpuFreqs null 不发射）。raw 键
/// `freq_khz_<i>` 全保留（无期望列数 → 无 Missing/Extra notice）；非数值
/// Str＋NonNumericField；空 token 保真。raw 无版本门；position=Some(line_no)
/// 重复行保留；投影 system.cpu_freq_table 取最后一条（替换语义，system
/// controller 先例），门 35..=36。
fn build_gcf(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let mut values = BTreeMap::new();
    for (i, token) in payload.iter().enumerate() {
        let name = format!("freq_khz_{i}");
        let v = parse_field(collector, line_no, tag, &name, token);
        values.insert(name, v);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        &format!("checkin.{tag}"),
        values,
        Some(line_no),
    ))
}

/// jbc（JOB_COMPLETION_DATA）变长停止原因计数 raw（P69，M3 收官切；android-12
/// :340/:4444-4458＋android-13 :347/:4805-4819；proto UidProto.JobCompletion
/// android-12 :7521-7539／android-13 :7949-7967）。wire：`9,<uid>,l,jbc,"<job 名>",
/// <stopReason 计数 ×K>`（K＝JobParameters.getJobStopReasonCodes().length，
/// **跨版不同**：12=11/13=12/14=14/17DP 观测 16；types.get(code,0) 补 0；
/// ArrayMap 逆序发射，每 (uid,job) 一行）。
///
/// name 列（payload[0]）：split_fields 剥 transport 引号后原样 Str（**不
/// ScrubPII**——decision D2：job 名为 ComponentName/JobService 类标识符非账号
/// PII；命名空间形 `@class <ns>@<pkg>/<svc>` 的 '@' 为分隔符，email 正则误匹配
/// 会损坏标识符；偏离 jb scrub 政策登记）。name 缺失/空 token → MalformedLine
/// 不产记录（无 job 身份，保守边界）。
///
/// 计数列（payload[1..]）：`stop_reason_count_<i>`（i=0..K-1）**变长全保留**
/// （gcf 先例：K 跨版不同不可硬编码期望列数 → 无 Missing/Extra notice）；
/// 非数值 Str＋NonNumericField（parse_field）；空 token 保真；仅 name 无计数列
/// → 仅 name 键（wire 保真）。raw 无版本门（P34/P67/P68 先例），版本边界只在
/// records/v1 投影（35..=36，per-(uid,name) 累加＋索引集守卫）；
/// position=Some(line_no) 保留完全相同行的重复出现。
fn build_jbc(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let name = match payload.first() {
        Some(t) if !t.is_empty() => (*t).to_string(),
        _ => {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: "jbc missing job name; line not parsed".to_string(),
                },
            });
            return None;
        }
    };
    let mut values = BTreeMap::new();
    values.insert("name".to_string(), RecordValue::Str(name));
    for (i, token) in payload.iter().skip(1).enumerate() {
        let key = format!("stop_reason_count_{i}");
        let v = parse_field(collector, line_no, tag, &key, token);
        values.insert(key, v);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        &format!("checkin.{tag}"),
        values,
        Some(line_no),
    ))
}

/// fgs raw（P69）：共享累加族 builder，固定 2 列；raw 无版本门，版本边界只在
/// records/v1 投影（35..=36，per-uid Int 累加）。
fn build_app_fgs(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    build_app_accum_row(ctx, line_no, uid, tag, payload, &APP_FGS_FIELDS, collector)
}

/// wmct raw（P69）：共享累加族 builder，固定 2 列；uid 恒 0（wire）→entity 空串
/// （uid_entity_key）；raw 无版本门，投影 system.wifi_multicast 取最后一条
/// （替换语义，gcf 先例），门 35..=36。
fn build_system_wmct(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    build_app_accum_row(ctx, line_no, uid, tag, payload, &WMCT_FIELDS, collector)
}

/// App 累加族共享 raw builder（fg 六类 2 列 / cpu 3 列）：按 fields 列序消费，
/// 短行保留已给字段、缺失列 Missing + `MissingColumns` 不补 0；额外列
/// `ExtraColumnsIgnored` 不入值；非数值 Str + `NonNumericField`。raw 不跨行
/// 合并（加法语义在投影层），position=Some(line_no) 保留完全相同行的重复出现。
fn build_app_accum_row(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    fields: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let expected = fields.len();
    if payload.len() < expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MissingColumns {
                record: tag.to_string(),
                expected,
                actual: payload.len(),
            },
        });
    } else if payload.len() > expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: tag.to_string(),
                expected,
                actual: payload.len(),
            },
        });
    }
    let consume = payload.len().min(expected);
    let mut values = BTreeMap::new();
    for (i, token) in payload[..consume].iter().enumerate() {
        let v = parse_field(collector, line_no, tag, fields[i], token);
        values.insert(fields[i].to_string(), v);
    }
    // 登记列内缺失 → 显式 Missing（不补 0）
    for name in fields {
        values
            .entry(name.to_string())
            .or_insert(RecordValue::Missing);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        &format!("checkin.{tag}"),
        values,
        Some(line_no),
    ))
}

/// system time/count 六对 12 标签等级表（旧 BH parseSystemTimeCountPair 同一
/// 分支；列位 i = 等级 i，期望列数 = 各对 len(Name_name)）。枚举名来源 =
/// 冻结 pb/batterystats_proto/batterystats.proto（SignalStrength 887-901、
/// WifiSignalStrength 912-924、BluetoothState 605-617、DataConnection
/// 644-670、WifiState 949-964、WifiSupplicantState 926-945）。
const SIGNAL_STRENGTH_LEVELS: [&str; 5] = ["none_or_unknown", "poor", "moderate", "good", "great"];
const WIFI_SIGNAL_STRENGTH_LEVELS: [&str; 5] = ["none", "poor", "moderate", "good", "great"];
const BLUETOOTH_STATE_LEVELS: [&str; 4] = ["inactive", "low", "medium", "high"];
const DATA_CONNECTION_LEVELS: [&str; 17] = [
    "none",
    "gprs",
    "edge",
    "umts",
    "cdma",
    "evdo_0",
    "evdo_a",
    "one_x_rtt",
    "hsdpa",
    "hsupa",
    "hspa",
    "iden",
    "evdo_b",
    "lte",
    "ehrpd",
    "hspap",
    "other",
];
const WIFI_STATE_LEVELS: [&str; 8] = [
    "off",
    "off_scanning",
    "on_no_networks",
    "on_disconnected",
    "on_connected_sta",
    "on_connected_p2p",
    "on_connected_sta_p2p",
    "soft_ap",
];
const WIFI_SUPPLICANT_STATE_LEVELS: [&str; 13] = [
    "invalid",
    "disconnected",
    "interface_disabled",
    "inactive",
    "scanning",
    "authenticating",
    "associating",
    "associated",
    "four_way_handshake",
    "group_handshake",
    "completed",
    "dormant",
    "uninitialized",
];

/// 标签 → 等级表（time 侧 *t 与 count 侧 *c 同表，配对在投影层）。
pub fn time_count_levels(tag: &str) -> Option<&'static [&'static str]> {
    match tag {
        "sgt" | "sgc" => Some(&SIGNAL_STRENGTH_LEVELS),
        "wsgt" | "wsgc" => Some(&WIFI_SIGNAL_STRENGTH_LEVELS),
        "bst" | "bsc" => Some(&BLUETOOTH_STATE_LEVELS),
        "dct" | "dcc" => Some(&DATA_CONNECTION_LEVELS),
        "wst" | "wsc" => Some(&WIFI_STATE_LEVELS),
        "wsst" | "wssc" => Some(&WIFI_SUPPLICANT_STATE_LEVELS),
        _ => None,
    }
}

/// system time/count 对行（sgt/sgc/wsgt/wsgc/bst/bsc/dct/dcc/wst/wsc/wsst/wssc，
/// 旧 BH parseSystemTimeCountPair，checkin_parse.go:2242-2441）：等级列布局，
/// 列位 i = 等级 i，raw 值键 = 等级名小写。raw 不设版本门（BH 分支无 vers
/// 检查；records/v1 投影 11..21 门在投影层）。短行（< 期望列）→ MalformedLine
/// 跳过不产 raw（BH 整链报错 2298-2301）；长行（> 期望列）→
/// ExtraColumnsIgnored 只消费前 expected 列（BH 仅 warning 2302-2304，其越界
/// 写 proto 的 bug 不复刻）；非数值 Str + NonNumericField。raw 逐行、
/// position=None（配对/去重语义见 registry record_layouts.*；BH 对同侧重复行
/// 整链报错 2423-2426，raw 层不相同值行都保留，同值行按既有值身份去重）。
fn build_system_time_count_pair(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let levels = time_count_levels(tag).expect("dispatch guarantees known tag");
    let expected = levels.len();
    if payload.len() < expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: format!("{tag} needs {expected} level fields, got {}", payload.len()),
            },
        });
        return None;
    }
    if payload.len() > expected {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: tag.to_string(),
                expected,
                actual: payload.len(),
            },
        });
    }
    let mut values = BTreeMap::new();
    for (i, token) in payload[..expected].iter().enumerate() {
        let v = parse_field(collector, line_no, tag, levels[i], token);
        values.insert(levels[i].to_string(), v);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        &format!("checkin.{tag}"),
        values,
        None,
    ))
}

/// csd/dsd 充放电步槽位布局（变长 5 槽位；旧 BH parseStepData，
/// checkin_parse.go:1193-1282）：time,level 数值槽位 + display_state/
/// power_save_mode/idle_mode 三枚举槽位。
const STEP_SLOTS: [&str; 5] = [
    "time_msec",
    "level",
    "display_state",
    "power_save_mode",
    "idle_mode",
];

/// 枚举槽位（0 基槽位号 2/3/4）wire token 词表：display_state s+/s-/sd/sds、
/// power_save_mode p+/p-、idle_mode i+/i-（parseStepData switch 词表
/// checkin_parse.go:1222-1273；proto 枚举词表 batterystats.proto:623-634/
/// 675-686）。BH 的 slot3 i+/i- bug 槽位语义不复刻（登记差异，fixture 不
/// 覆盖），slot3 的 i+/i- 按未知 token 处理。
fn step_enum_known(slot: usize, token: &str) -> bool {
    match slot {
        2 => matches!(token, "s+" | "s-" | "sd" | "sds"),
        3 => matches!(token, "p+" | "p-"),
        4 => matches!(token, "i+" | "i-"),
        _ => false,
    }
}

/// csd/dsd 充放电步行（旧 BH parseStepData 同一分支，checkin_parse.go:776-789
/// csd、807-820 dsd 分派 + 1193-1282 实现）：变长 5 槽位 time,level,
/// display_state,power_save_mode,idle_mode，BH 解析后 append 进各自 proto
/// repeated 子消息（不累加、无版本门、不查重）。raw 值键 time_msec/level
/// 走 parse_field（Int/Float 保真/Str+NonNumericField）；三枚举列 wire
/// token 原样 Str（已知与未知 token 均保留，未知 token 另列 NonNumericField
/// notice；空 token 不产键——BH 空串取默认枚举）。`?` 在 level（槽位 1）
/// 或 display_state（槽位 2）→ 整行 MalformedLine 跳过（BH error 语义，
/// parseStepData 两处显式 error）；0 槽位行 → MalformedLine 不产 raw（BH
/// append 全默认 step，登记差异）；>5 槽位 → ExtraColumnsIgnored 只消费
/// 前 5。raw 不设版本门（BH 分支无 vers 检查；records/v1 11..21 门在投影
/// 层）；entity 恒空串（system 级）；position=None（同值重复行按既有值
/// 身份去重，BH 不去重——登记差异）。
fn build_step_data(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    if payload.is_empty() {
        // BH append 全默认 step（time=0/level=0/全默认枚举）；Rust 不产 raw（登记差异）
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: format!("{tag} line without step fields"),
            },
        });
        return None;
    }
    if payload.len() > STEP_SLOTS.len() {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: tag.to_string(),
                expected: STEP_SLOTS.len(),
                actual: payload.len(),
            },
        });
    }
    // `?` 在 level（槽位 1）/ display_state（槽位 2）→ BH 整行 error（
    // parseStepData 显式 error；BH bug 位置注释 checkin_parse.go:1211-1214）
    for idx in [1usize, 2] {
        if payload.get(idx) == Some(&"?") {
            collector.push(CheckinNotice {
                line_no,
                kind: CheckinNoticeKind::MalformedLine {
                    detail: format!("{tag} has ? at slot {idx} (BH parseStepData error)"),
                },
            });
            return None;
        }
    }
    let consume = payload.len().min(STEP_SLOTS.len());
    let mut values = BTreeMap::new();
    for (i, token) in payload[..consume].iter().enumerate() {
        let field = STEP_SLOTS[i];
        if i <= 1 {
            let v = parse_field(collector, line_no, tag, field, token);
            values.insert(field.to_string(), v);
        } else if !token.is_empty() {
            // 空枚举 token：BH 取默认枚举，raw 不产键（投影按缺失给默认名）
            if !step_enum_known(i, token) {
                collector.push(CheckinNotice {
                    line_no,
                    kind: CheckinNoticeKind::NonNumericField {
                        record: tag.to_string(),
                        field: field.to_string(),
                    },
                });
            }
            values.insert(field.to_string(), RecordValue::Str(token.to_string()));
        }
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        "",
        &format!("checkin.{tag}"),
        values,
        None,
    ))
}

/// kwl 字段布局（proto System.KernelWakelock：batterystats.proto:768-777）。
const KWL_FIELDS: [&str; 5] = [
    "name",
    "time_msec",
    "count",
    "current_duration_msec",
    "max_duration_msec",
];

/// wr 字段布局（proto System.WakeupReason：batterystats.proto:904-909）。
const WAKEUP_REASON_FIELDS: [&str; 3] = ["name", "time_msec", "count"];

/// wua 字段布局（proto App.WakeupAlarm：batterystats.proto:486-489）。
const WAKEUP_ALARM_FIELDS: [&str; 2] = ["name", "count"];

/// sy/jb 字段布局（proto App.Sync 377-389 / ScheduledJob 304-316，字段同名同序）。
const SYNC_JOB_FIELDS: [&str; 5] = [
    "name",
    "total_time_msec",
    "count",
    "background_time_msec",
    "background_count",
];

/// nt 字段布局（proto App.Network：batterystats.proto:231-263，22 字段，
/// 槽位序 = proto 字段号序）。前 10 槽位 float32、11..12 与 15..22 int64、
/// 13..14 int32；BH parseLine 按位填充（短行不补值）。
const NETWORK_FIELDS: [&str; 22] = [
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

/// nt 槽位 8（mobile_active_time_msec）单位换算槽位：Go parseAppNetwork 在
/// parse 后、accumulate 前 `n.MobileActiveTimeMsec /= 1e3`（usec→msec，
/// float32 除法，checkin_parse.go:1929-1930）。
const NT_MOBILE_ACTIVE_TIME_SLOT: usize = 8;

/// gn 字段布局（proto System.GlobalNetwork：batterystats.proto:709-720，
/// 10 字段）。前 8 槽位 float32、9..10 int64。
const GLOBAL_NETWORK_FIELDS: [&str; 10] = [
    "mobile_bytes_rx",
    "mobile_bytes_tx",
    "wifi_bytes_rx",
    "wifi_bytes_tx",
    "mobile_packets_rx",
    "mobile_packets_tx",
    "wifi_packets_rx",
    "wifi_packets_tx",
    "bt_bytes_rx",
    "bt_bytes_tx",
];

/// name 键控类别 → (字段布局, 是否 ScrubPII, 是否 system 级 entity)。
/// 语义锚点：kwl/wr 为 System 级（entity 恒空串、不 scrub）；wua/sy/jb 为
/// App 级（entity=行 uid 归属、name 先 ScrubPII，与 pb 对齐）。
fn keyed_layout(tag: &str) -> Option<(&'static [&'static str], bool, bool)> {
    Some(match tag {
        "kwl" => (&KWL_FIELDS, false, true),
        "wr" => (&WAKEUP_REASON_FIELDS, false, true),
        "wua" => (&WAKEUP_ALARM_FIELDS, true, false),
        "sy" | "jb" => (&SYNC_JOB_FIELDS, true, false),
        _ => return None,
    })
}

/// 非空白段结束下标（Go regexp `\S` 语义：Unicode 非空白字符）。
fn nonspace_end(chars: &[char], start: usize) -> usize {
    let mut end = start;
    while end < chars.len() && !chars[end].is_whitespace() {
        end += 1;
    }
    end
}

/// `piiEmailRE`（historianutils.go:35-36）匹配：`(\S+/)?(\S+)@(\S+\.\S+)`。
/// Go regexp 为 leftmost-first + 贪婪回溯；返回 (prefix, suffix) 原文，
/// 与 `SubexpNames` 取到的两个分组一致（account 被替换为 XXX）。
fn match_pii_email(chars: &[char]) -> Option<(String, String)> {
    for start in 0..chars.len() {
        if chars[start].is_whitespace() {
            continue;
        }
        let end = nonspace_end(chars, start);
        // prefix `(\S+/)?` 贪婪：从最右 '/' 起回溯，最后尝试空前缀
        let mut prefix_ends: Vec<Option<usize>> = (start..end)
            .filter(|&p| chars[p] == '/')
            .rev()
            .map(Some)
            .collect();
        prefix_ends.push(None);
        for prefix_end in prefix_ends {
            let account_start = match prefix_end {
                Some(p) => p + 1,
                None => start,
            };
            if account_start >= end {
                continue;
            }
            // account `(\S+)` 贪婪：从最右 '@' 起回溯（account 至少 1 字符）
            for at in (account_start + 1..end).rev() {
                if chars[at] != '@' {
                    continue;
                }
                let suffix = &chars[at + 1..end];
                // suffix `(\S+\.\S+)`：点两侧各至少 1 个非空白字符
                let has_dot = (1..suffix.len().saturating_sub(1)).any(|d| suffix[d] == '.');
                if !has_dot {
                    continue;
                }
                let prefix = match prefix_end {
                    Some(p) => chars[start..=p].iter().collect(),
                    None => String::new(),
                };
                return Some((prefix, suffix.iter().collect()));
            }
        }
    }
    None
}

/// `piiSyncRE`（historianutils.go:38-39）匹配：`(\*sync\*/\S+/)(\S+)`。
/// 返回 prefix 原文（`*sync*/` + `\S+/`，贪婪取最右 '/'）；account 及其后
/// 文本按 Go `fmt.Sprintf("%sXXX", prefix)` 丢弃。
fn match_pii_sync(chars: &[char]) -> Option<String> {
    const MARK: [char; 7] = ['*', 's', 'y', 'n', 'c', '*', '/'];
    for start in 0..chars.len() {
        if start + MARK.len() > chars.len() || chars[start..start + MARK.len()] != MARK {
            continue;
        }
        let lit_end = start + MARK.len();
        let end = nonspace_end(chars, lit_end);
        // `\S+` 至少 1 字符 + '/'，其后 account 至少 1 字符
        if end < lit_end + 3 {
            continue;
        }
        for p in (lit_end + 1..=end - 2).rev() {
            if chars[p] == '/' {
                return Some(chars[start..=p].iter().collect());
            }
        }
    }
    None
}

/// ScrubPII 复刻（historianutils.go:44-56）：先 email 形，再 `*sync*/` 形，
/// 都不匹配原样返回。Go 只按分组重拼（prefixXXX@suffix / prefixXXX），
/// 匹配点之前的文本与 account 之后的后缀一并丢弃——此处同语义。
///
/// P71：提升为 pub(crate) 供 projection.rs job-pairs 联接复用——jbc 原名
/// 必须经同一 scrub 得 canonical 等价键（jb raw 名已是 scrub 后值）；
/// 函数体/正则/语义零改动。
pub(crate) fn scrub_pii(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    if let Some((prefix, suffix)) = match_pii_email(&chars) {
        return format!("{prefix}XXX@{suffix}");
    }
    if let Some(prefix) = match_pii_sync(&chars) {
        return format!("{prefix}XXX");
    }
    input.to_string()
}

pub fn scrub_job_name(input: &str) -> String {
    let trimmed = input.trim();
    if let Some(separator) = trimmed.find("#@") {
        let tag = &trimmed[1..separator];
        let target = &trimmed[separator + 2..];
        if trimmed.starts_with('#')
            && !tag.is_empty()
            && tag
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
            && !target.is_empty()
            && !trimmed.bytes().any(|b| b.is_ascii_whitespace())
        {
            return trimmed.to_string();
        }
    }
    scrub_pii(input)
}

/// name 键控五类的 raw 行（旧 BH parseSystemKernelWakelock/parseSystemWakeupReason/
/// parseAppWakeupAlarm/parseAppSync/parseAppScheduledJob 各自 append 进
/// repeated 子消息；累加/取最大在投影层）。变长按位布局：短行已给槽位产键、
/// 缺失槽位不补值不列 MissingColumns（BH parseLine 按位填充）；>期望列
/// ExtraColumnsIgnored 只消费前 expected；数值槽位走 parse_field（Int/Float
/// 保真/Str+NonNumericField）；name 恒 Str（wua/sy/jb 先 ScrubPII，与 pb 对齐；
/// kwl/wr 不 scrub）。raw 不设版本门（五分支均无 vers 检查）；entity 为
/// system 级空串（kwl/wr）或行 uid 归属（wua/sy/jb）；position=Some(line_no)
/// 保留每次出现（wr 每行独立成记录，BH 不合并）。
fn build_keyed_category(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    tag: &str,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    let (fields, scrub, system_level) = keyed_layout(tag)?;
    if payload.len() > fields.len() {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: tag.to_string(),
                expected: fields.len(),
                actual: payload.len(),
            },
        });
    }
    let consume = payload.len().min(fields.len());
    let mut values = BTreeMap::new();
    for (i, token) in payload[..consume].iter().enumerate() {
        let field = fields[i];
        if field == "name" {
            let name = if tag == "jb" {
                scrub_job_name(token)
            } else if scrub {
                scrub_pii(token)
            } else {
                token.to_string()
            };
            values.insert(field.to_string(), RecordValue::Str(name));
        } else {
            let v = parse_field(collector, line_no, tag, field, token);
            values.insert(field.to_string(), v);
        }
    }
    let entity = if system_level {
        String::new()
    } else {
        uid_entity_key(uid)
    };
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &entity,
        &format!("checkin.{tag}"),
        values,
        Some(line_no),
    ))
}

/// nt（App.Network）raw 行（旧 BH parseAppNetwork，checkin_parse.go:1914-1942；
/// dispatch 903）：变长 22 槽位按位布局，短行已给槽位产键、缺失槽位不补值不列
/// MissingColumns（BH parseLine 按位填充）；>22 槽位 ExtraColumnsIgnored 只消费
/// 前 22；数值槽位走 parse_field（Int/Float 保真/Str+NonNumericField）。
/// 槽位 8（mobile_active_time_msec）在 raw 层先做 usec→msec 换算（f32 除法，
/// 先于投影累加，对齐 Go `/= 1e3`）。raw 不设版本门（BH 分支无 vers 检查）；
/// entity=行 uid 归属（`uid|<uid>|0`，uid=0 空串）；position=Some(line_no)
/// 保留每次出现（同 uid 累加在投影层）。
fn build_app_network(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    uid: u32,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
) -> Option<StandardRecord> {
    if payload.len() > NETWORK_FIELDS.len() {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: "nt".to_string(),
                expected: NETWORK_FIELDS.len(),
                actual: payload.len(),
            },
        });
    }
    let consume = payload.len().min(NETWORK_FIELDS.len());
    let mut values = BTreeMap::new();
    for (i, token) in payload[..consume].iter().enumerate() {
        let field = NETWORK_FIELDS[i];
        let v = parse_field(collector, line_no, "nt", field, token);
        // usec→msec：Go 在 accumulate 前对 float32 槽位做 /= 1e3；非数值词素
        // 保持 parse_field 的 Str（BH 该行整链 error，登记差异）
        let v = if i == NT_MOBILE_ACTIVE_TIME_SLOT {
            match v {
                RecordValue::Int(n) => RecordValue::Float(f64::from(n as f32 / 1e3_f32)),
                RecordValue::Float(x) => RecordValue::Float(f64::from(x as f32 / 1e3_f32)),
                other => other,
            }
        } else {
            v
        };
        values.insert(field.to_string(), v);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        &uid_entity_key(uid),
        "checkin.nt",
        values,
        Some(line_no),
    ))
}

/// gn（System.GlobalNetwork）raw 行（旧 BH parseGlobalNetwork，
/// checkin_parse.go:2162-2175；dispatch 865-867）：**单例**——第二条 gn 行 Go
/// 返回 "global network field already exists" error（整链 error），Rust 记
/// MalformedLine notice 并忽略该行（保守不 fatal，保留首条）。变长 10 槽位按位
/// 布局（短行不补值、>10 ExtraColumnsIgnored 只消费前 10），数值槽位走
/// parse_field；raw 不设版本门（无 vers 检查）；entity 恒空串（system 级）；
/// position=Some(line_no)。
fn build_global_network(
    ctx: &CheckinParseContext<'_>,
    line_no: u64,
    payload: &[&str],
    collector: &mut CheckinNoticeCollector,
    seen: &mut bool,
) -> Option<StandardRecord> {
    if *seen {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::MalformedLine {
                detail: "gn line after global network already exists; first kept".to_string(),
            },
        });
        return None;
    }
    *seen = true;
    if payload.len() > GLOBAL_NETWORK_FIELDS.len() {
        collector.push(CheckinNotice {
            line_no,
            kind: CheckinNoticeKind::ExtraColumnsIgnored {
                record: "gn".to_string(),
                expected: GLOBAL_NETWORK_FIELDS.len(),
                actual: payload.len(),
            },
        });
    }
    let consume = payload.len().min(GLOBAL_NETWORK_FIELDS.len());
    let mut values = BTreeMap::new();
    for (i, token) in payload[..consume].iter().enumerate() {
        let field = GLOBAL_NETWORK_FIELDS[i];
        let v = parse_field(collector, line_no, "gn", field, token);
        values.insert(field.to_string(), v);
    }
    Some(build_record(
        ctx,
        RecordKind::Aggregate,
        "",
        "checkin.gn",
        values,
        Some(line_no),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 固定测试身份（与实现无关的常量）。
    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([7; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    // ── 常回归反例（来源：真实 fixture 内联摘录，禁止事项 #3） ──

    /// 反例 1（p7p vers=36 行 17321）：gmcd 浮点字段宽容解析、不崩溃、不静默截断。
    #[test]
    fn counterexample_gmcd_float_fields_tolerated_not_truncated() {
        let source = sid();
        let out = parse_checkin_text(
            "9,0,l,gmcd,1029,10102370,493.58188777777775,221.0757397222222,0,0,0,0,0\n",
            &ctx(&source),
        );
        assert_eq!(out.stats.records, 1, "gmcd 行必须产出记录且不崩溃");
        let rec = &out.records[0];
        assert_eq!(rec.order_key.metric_name, "checkin.gmcd");
        // 保真：浮点原值保留，不是截断后的 493
        assert_eq!(
            rec.values.get("power_mah"),
            Some(&RecordValue::Float(493.58188777777775))
        );
        assert_ne!(
            rec.values.get("power_mah"),
            Some(&RecordValue::Int(493)),
            "不得静默截断浮点"
        );
        assert_eq!(
            rec.values.get("tx_0_time_msec"),
            Some(&RecordValue::Float(221.0757397222222))
        );
        assert_eq!(
            rec.values.get("idle_time_msec"),
            Some(&RecordValue::Int(1029))
        );
        // 浮点出现必须可见（notice 通道）
        assert_eq!(notice_count(&out, "FloatFieldTolerated"), 2);
        assert!(rec.validate().is_ok());
    }

    /// wfcd raw 正例：复用 build_controller（与 ble/gmcd/mcd/gwfcd 同路径），
    /// 字段 idle/rx/power/tx_0/tx_1，metric=checkin.wfcd。
    #[test]
    fn wfcd_raw_fields_idle_rx_power_tx() {
        let source = sid();
        let out = parse_checkin_text("9,10001,l,wfcd,10,20,30,40,50\n", &ctx(&source));
        assert_eq!(out.stats.records, 1, "wfcd 行必须产出记录且不崩溃");
        let rec = &out.records[0];
        assert_eq!(rec.order_key.metric_name, "checkin.wfcd");
        assert_eq!(rec.order_key.entity_key.0, "uid|10001|0");
        assert_eq!(rec.values.len(), 5);
        assert_eq!(
            rec.values.get("idle_time_msec"),
            Some(&RecordValue::Int(10))
        );
        assert_eq!(rec.values.get("rx_time_msec"), Some(&RecordValue::Int(20)));
        assert_eq!(rec.values.get("power_mah"), Some(&RecordValue::Int(30)));
        assert_eq!(
            rec.values.get("tx_0_time_msec"),
            Some(&RecordValue::Int(40))
        );
        assert_eq!(
            rec.values.get("tx_1_time_msec"),
            Some(&RecordValue::Int(50))
        );
        assert!(rec.validate().is_ok());
    }

    /// 控制器 raw 版本门现状：ble/mcd/wfcd 的 raw 不受 report version 限制
    /// （无有效 vers / v10 / v11 / v21 / v22 / v35 均产 raw），版本边界只在
    /// records/v1 投影层；控制器路径不发 RestrictedVersion。布局随版本选择：
    /// v35（34..36）为 C1 六列行（idle,rx,power,rail,tx0,tx1），其余状态为
    /// legacy C0 四列行（idle,rx,power,tx0）。
    #[test]
    fn controller_raw_ungated_across_version_states() {
        let states: [Option<u32>; 6] = [None, Some(10), Some(11), Some(21), Some(22), Some(35)];
        for vers in states {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},{v},{v}\n"));
            }
            // bt 行用于验证 notice 过滤：无有效 vers / v10 时由 bt 发
            // RestrictedVersion，不得被误算成控制器 notice。
            text.push_str("9,0,l,bt,0,1,2,3,4,5,6,7\n");
            // v35 = C1：六列行（末位补 rail 后 tx0/tx1）；其余状态 C0 四列行。
            if vers == Some(35) {
                text.push_str("9,10001,l,ble,1,2,3,4,5,6\n");
                text.push_str("9,10002,l,mcd,5,6,7,8,9,10\n");
                text.push_str("9,10003,l,wfcd,9,10,11,12,13,14\n");
            } else {
                text.push_str("9,10001,l,ble,1,2,3,4\n");
                text.push_str("9,10002,l,mcd,5,6,7,8\n");
                text.push_str("9,10003,l,wfcd,9,10,11,12\n");
            }
            let out = parse_checkin_text(&text, &ctx(&sid()));

            for (cat, uid, base) in [("ble", 10001, 1), ("mcd", 10002, 5), ("wfcd", 10003, 9)] {
                let metric = format!("checkin.{cat}");
                let recs: Vec<_> = out
                    .records
                    .iter()
                    .filter(|r| r.order_key.metric_name == metric)
                    .collect();
                assert_eq!(recs.len(), 1, "vers={vers:?} {cat} 应产 raw");
                let rec = recs[0];
                assert_eq!(rec.order_key.entity_key.0, format!("uid|{uid}|0"));
                assert_eq!(
                    rec.values.get("idle_time_msec"),
                    Some(&RecordValue::Int(base))
                );
                assert_eq!(
                    rec.values.get("rx_time_msec"),
                    Some(&RecordValue::Int(base + 1))
                );
                assert_eq!(
                    rec.values.get("power_mah"),
                    Some(&RecordValue::Int(base + 2))
                );
                if vers == Some(35) {
                    // C1：index3=rail，tx0/tx1 = payload4/5
                    assert_eq!(
                        rec.values.get("monitored_rail_charge_consumed_mah"),
                        Some(&RecordValue::Int(base + 3))
                    );
                    assert_eq!(
                        rec.values.get("tx_0_time_msec"),
                        Some(&RecordValue::Int(base + 4))
                    );
                    assert_eq!(
                        rec.values.get("tx_1_time_msec"),
                        Some(&RecordValue::Int(base + 5))
                    );
                    assert_eq!(rec.values.len(), 6);
                } else {
                    assert!(!rec
                        .values
                        .contains_key("monitored_rail_charge_consumed_mah"));
                    assert_eq!(
                        rec.values.get("tx_0_time_msec"),
                        Some(&RecordValue::Int(base + 3))
                    );
                    assert_eq!(rec.values.len(), 4);
                }
            }

            let controller_restricted = out.notices.samples.iter().any(|n| {
                matches!(
                    &n.kind,
                    CheckinNoticeKind::RestrictedVersion { record, .. }
                        if record == "ble" || record == "mcd" || record == "wfcd"
                )
            });
            assert!(
                !controller_restricted,
                "vers={vers:?} 控制器不得发 RestrictedVersion"
            );
            let bt_restricted = out.notices.samples.iter().any(|n| {
                matches!(
                    &n.kind,
                    CheckinNoticeKind::RestrictedVersion { record, .. } if record == "bt"
                )
            });
            match vers {
                None | Some(10) => {
                    assert!(bt_restricted, "vers={vers:?} bt 应发 RestrictedVersion");
                    assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
                }
                _ => {
                    assert!(!bt_restricted, "vers={vers:?} bt 不越界");
                    assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
                }
            }
        }
    }

    /// 反例 2（p7p 行 17319 / mate40p 行 12261）：bt 第 12 列（v27+ screenDozeTime）
    /// 按登记规则处理并记 notice。
    #[test]
    fn counterexample_bt_twelfth_column_extension_noticed() {
        let source = sid();
        let out = parse_checkin_text(
            "9,0,i,vers,36,216,DP11.261016.003,DP11.261016.003\n\
             9,0,l,bt,0,32135904,1848142,35165931,4878169,1793685561228,31683239,1395478,4598,4580000,4588000,0\n",
            &ctx(&source),
        );
        assert_eq!(out.stats.records, 2);
        let bt = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .expect("bt 记录");
        // 11 个登记字段 + 第 12 列扩展字段全部按登记列位命名
        assert_eq!(bt.values.get("start_count"), Some(&RecordValue::Int(0)));
        assert_eq!(
            bt.values.get("start_clock_time_msec"),
            Some(&RecordValue::Int(1793685561228))
        );
        assert_eq!(
            bt.values.get("screen_doze_time_msec"),
            Some(&RecordValue::Int(0)),
            "第 12 列按 v27+ 登记演进消费为 screen_doze_time_msec"
        );
        assert_eq!(bt.values.len(), 12);
        assert_eq!(notice_count(&out, "ExtensionColumnHandled"), 1);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
    }

    /// 反例 3（mate40p vers=35 行 12848）：ble 浮点（旧 BH `ParseInt "0.0"` 崩溃点）
    /// 同宽容处理，不静默截断。v35 布局为 C1：index3=rail、tx0 = payload4。
    #[test]
    fn counterexample_ble_float_fields_tolerated() {
        let source = sid();
        let out = parse_checkin_text(
            "9,0,i,vers,35,200,HUAWEIOH-AN00,HUAWEIOH-AN00\n\
             9,1000,l,ble,0,1181534,0.0,0.0,173276\n",
            &ctx(&source),
        );
        assert_eq!(out.stats.records, 2);
        let ble = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ble")
            .expect("ble 记录");
        // "0.0" 以 Float 保真保留（旧 BH 在此 ParseInt 崩溃）
        assert_eq!(ble.values.get("power_mah"), Some(&RecordValue::Float(0.0)));
        // C1（v34..36）：payload3 = rail、payload4 = tx_0
        assert_eq!(
            ble.values.get("monitored_rail_charge_consumed_mah"),
            Some(&RecordValue::Float(0.0))
        );
        assert_eq!(
            ble.values.get("tx_0_time_msec"),
            Some(&RecordValue::Int(173276))
        );
        assert!(!ble.values.contains_key("tx_1_time_msec"));
        assert_eq!(ble.order_key.entity_key.0, "uid|1000|0");
        assert_eq!(notice_count(&out, "FloatFieldTolerated"), 2);
        assert!(ble.validate().is_ok());
    }

    /// 反例 4（合成最小反例）：未知记录类型跳过 + notice，不 fatal，后续行继续解析。
    #[test]
    fn counterexample_unknown_record_type_skipped_not_fatal() {
        let source = sid();
        let out = parse_checkin_text(
            "9,0,l,zzz,1,2,3\n\
             9,0,i,vers,36,216,DP11.261016.003,DP11.261016.003\n",
            &ctx(&source),
        );
        assert_eq!(out.stats.records, 1, "未知类型跳过，vers 行仍产出");
        assert_eq!(notice_count(&out, "UnknownRecordType"), 1);
        assert_eq!(out.stats.per_type.get("zzz").unwrap().skipped, 1);
        assert_eq!(out.stats.report_version, Some(36));
    }

    // ── dc 十列（前 4 列百分点，第 5/6 列 int64 mAh，第 7–10 列 doze 扩展） ──

    #[test]
    fn dc_raw_six_fields() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n9,0,l,dc,10,20,5,15,1242,1240\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        assert_eq!(rec.order_key.metric_name, "checkin.dc");
        assert_eq!(rec.values.len(), 6);
        assert_eq!(rec.values.get("lower_bound"), Some(&RecordValue::Int(10)));
        assert_eq!(rec.values.get("upper_bound"), Some(&RecordValue::Int(20)));
        assert_eq!(rec.values.get("screen_on"), Some(&RecordValue::Int(5)));
        assert_eq!(rec.values.get("screen_off"), Some(&RecordValue::Int(15)));
        assert_eq!(rec.values.get("total_mah"), Some(&RecordValue::Int(1242)));
        assert_eq!(
            rec.values.get("total_mah_screen_off"),
            Some(&RecordValue::Int(1240))
        );
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert!(rec.validate().is_ok());
    }

    #[test]
    fn dc_raw_five_fields_omits_missing_key() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n9,0,l,dc,10,20,5,15,1242\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        assert_eq!(rec.values.len(), 5);
        assert_eq!(rec.values.get("total_mah"), Some(&RecordValue::Int(1242)));
        assert!(!rec.values.contains_key("total_mah_screen_off"));
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
    }

    #[test]
    fn dc_raw_four_fields_unchanged() {
        let out = parse_checkin_text("9,0,i,vers,21,21,21\n9,0,l,dc,10,20,5,15\n", &ctx(&sid()));
        assert_eq!(out.stats.records, 2);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        assert_eq!(rec.values.len(), 4);
        assert!(!rec.values.contains_key("total_mah"));
        assert!(!rec.values.contains_key("total_mah_screen_off"));
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
    }

    #[test]
    fn dc_raw_below_four_malformed() {
        let out = parse_checkin_text("9,0,i,vers,21,21,21\n9,0,l,dc,1,2,3\n", &ctx(&sid()));
        assert_eq!(out.stats.records, 1, "仅 vers 记录；dc 畸形跳过");
        assert_eq!(notice_count(&out, "MalformedLine"), 1);
        assert_eq!(out.stats.per_type.get("dc").map(|s| s.skipped), Some(1));
    }

    #[test]
    fn dc_raw_ten_fields_doze_extensions() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n9,0,l,dc,26,27,0,27,1242,1240,2,1200,700,500\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        assert_eq!(rec.values.len(), 10);
        assert_eq!(rec.values.get("screen_doze"), Some(&RecordValue::Int(2)));
        assert_eq!(
            rec.values.get("total_mah_screen_doze"),
            Some(&RecordValue::Int(1200))
        );
        assert_eq!(
            rec.values.get("total_mah_light_doze"),
            Some(&RecordValue::Int(700))
        );
        assert_eq!(
            rec.values.get("total_mah_deep_doze"),
            Some(&RecordValue::Int(500))
        );
        // 10 列全消费：不新增 ExtraColumnsIgnored 或其他 notice。
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert!(out.notices.samples.is_empty(), "{:?}", out.notices.samples);
    }

    #[test]
    fn dc_raw_eight_fields_partial_doze() {
        // v27 布局只到 index7：8 列时 index6/7 入值、light/deep 缺列省略。
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n9,0,l,dc,10,20,5,15,1242,1240,2,1200\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        assert_eq!(rec.values.len(), 8);
        assert_eq!(rec.values.get("screen_doze"), Some(&RecordValue::Int(2)));
        assert_eq!(
            rec.values.get("total_mah_screen_doze"),
            Some(&RecordValue::Int(1200))
        );
        assert!(!rec.values.contains_key("total_mah_light_doze"));
        assert!(!rec.values.contains_key("total_mah_deep_doze"));
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
    }

    #[test]
    fn dc_raw_columns_beyond_ten_ignored_silently() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n9,0,l,dc,26,27,0,27,1242,1240,0,0,0,1214,99,98\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        assert_eq!(rec.values.len(), 10);
        assert_eq!(
            rec.values.get("total_mah_deep_doze"),
            Some(&RecordValue::Int(1214))
        );
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert!(out.notices.samples.is_empty(), "{:?}", out.notices.samples);
    }

    #[test]
    fn dc_raw_float_and_non_numeric_tolerated() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n9,0,l,dc,10.5,20,5,15,oops,1.5\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        assert_eq!(
            rec.values.get("lower_bound"),
            Some(&RecordValue::Float(10.5))
        );
        assert_eq!(
            rec.values.get("total_mah"),
            Some(&RecordValue::Str("oops".into()))
        );
        assert_eq!(
            rec.values.get("total_mah_screen_off"),
            Some(&RecordValue::Float(1.5))
        );
        assert_eq!(notice_count(&out, "FloatFieldTolerated"), 2);
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
    }

    #[test]
    fn dc_raw_negative_and_large_int64_preserved() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n9,0,l,dc,-1,-2,0,32,9223372036854775807,-9223372036854775808\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .unwrap();
        assert_eq!(rec.values.get("lower_bound"), Some(&RecordValue::Int(-1)));
        assert_eq!(
            rec.values.get("total_mah"),
            Some(&RecordValue::Int(i64::MAX))
        );
        assert_eq!(
            rec.values.get("total_mah_screen_off"),
            Some(&RecordValue::Int(i64::MIN))
        );
        assert_eq!(notice_count(&out, "NonNumericField"), 0);
    }

    #[test]
    fn dc_raw_ungated_across_version_states() {
        let expected: BTreeMap<String, RecordValue> = [
            ("lower_bound", RecordValue::Int(10)),
            ("upper_bound", RecordValue::Int(20)),
            ("screen_on", RecordValue::Int(5)),
            ("screen_off", RecordValue::Int(15)),
            ("total_mah", RecordValue::Int(1242)),
            ("total_mah_screen_off", RecordValue::Int(1240)),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
        // P26：11..36（含 22..26 未确认窗口）raw 无版本门；未登记版本降级跳过。
        for vers in [Some(11), Some(21), Some(22), Some(26), Some(36)] {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},{v},{v}\n"));
            }
            text.push_str("9,0,l,dc,10,20,5,15,1242,1240\n");
            let out = parse_checkin_text(&text, &ctx(&sid()));
            let dc = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == "checkin.dc")
                .unwrap_or_else(|| panic!("vers={vers:?} dc 应产 raw"));
            assert_eq!(dc.values, expected, "vers={vers:?} raw 无版本门");
        }
        // 未登记版本（None/<11/>36）：restricted 安全降级，不产 raw。
        for vers in [None, Some(10), Some(37), Some(99)] {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},{v},{v}\n"));
            }
            text.push_str("9,0,l,dc,10,20,5,15,1242,1240\n");
            let out = parse_checkin_text(&text, &ctx(&sid()));
            assert!(
                !out.records
                    .iter()
                    .any(|r| r.order_key.metric_name == "checkin.dc"),
                "vers={vers:?} dc 未登记版本不得产 raw"
            );
            assert_eq!(notice_count(&out, "RestrictedVersion"), 1, "vers={vers:?}");
        }
    }

    // ── 登记规则行为 ──

    #[test]
    fn bt_missing_columns_not_padded_with_zero() {
        let source = sid();
        let out = parse_checkin_text(
            "9,0,i,vers,36,216,X,Y\n\
             9,0,l,bt,0,100,200,300,400,500,600,700\n",
            &ctx(&source),
        );
        let bt = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .unwrap();
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        // 缺失字段保持缺失，不补 0
        assert_eq!(
            bt.values.get("estimated_battery_capacity_mah"),
            Some(&RecordValue::Missing)
        );
        assert_eq!(
            bt.values.get("screen_doze_time_msec"),
            Some(&RecordValue::Missing)
        );
        assert_eq!(bt.values.get("start_count"), Some(&RecordValue::Int(0)));
    }

    #[test]
    fn bt_extra_columns_ignored_with_notice() {
        let source = sid();
        let out = parse_checkin_text(
            "9,0,i,vers,36,216,X,Y\n\
             9,0,l,bt,0,1,2,3,4,5,6,7,8,9,10,11,12,13\n",
            &ctx(&source),
        );
        let bt = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .unwrap();
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(notice_count(&out, "ExtensionColumnHandled"), 1);
        // 超出登记的列（词素 12、13）被忽略，不得进入记录
        assert_eq!(bt.values.len(), 12);
        assert!(!bt.values.values().any(|v| *v == RecordValue::Int(13)));
    }

    #[test]
    fn vers_drives_registered_column_expectation() {
        // vers 15 → 8 列登记：8 列 bt 无 notice
        let source = sid();
        let out = parse_checkin_text(
            "9,0,i,vers,15,135,MMB08I,MMB08K\n\
             9,0,l,bt,0,1,2,3,4,5,6,7\n",
            &ctx(&source),
        );
        assert_eq!(out.stats.report_version, Some(15));
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "ExtensionColumnHandled"), 0);
        let bt = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .unwrap();
        assert_eq!(bt.values.len(), 8);
    }

    #[test]
    fn malformed_lines_skipped_not_fatal() {
        let source = sid();
        let out = parse_checkin_text(
            "not a checkin line\n\
             9,notanuid,l,bt,1\n\
             9,0,i,vers,36,216,X,Y\n",
            &ctx(&source),
        );
        assert_eq!(notice_count(&out, "MalformedLine"), 2);
        assert_eq!(out.stats.records, 1, "畸形行跳过后其余行仍解析");
    }

    #[test]
    fn non_numeric_field_preserved_as_str_with_notice() {
        let source = sid();
        let out = parse_checkin_text(
            "9,0,i,vers,36,216,X,Y\n\
             9,0,l,gmcd,N/A,10102370,1.5,2.5,0\n",
            &ctx(&source),
        );
        let rec = &out.records[1];
        assert_eq!(
            rec.values.get("idle_time_msec"),
            Some(&RecordValue::Str("N/A".into())),
            "畸形词素原样保留，不静默补值"
        );
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
    }

    #[test]
    fn duplicate_lines_deduped_deterministically() {
        let source = sid();
        let line = "9,0,l,gmcd,1029,10102370,493.58188777777775,221.0757397222222,0,0,0,0,0";
        let out = parse_checkin_text(&format!("{line}\n{line}\n"), &ctx(&source));
        assert_eq!(out.stats.records, 1);
        assert_eq!(out.stats.duplicates, 1, "同 ID 同内容重复行去重");
    }

    #[test]
    fn record_ids_are_deterministic() {
        let source = sid();
        let text = "9,0,i,vers,36,216,X,Y\n\
                    9,0,l,gmcd,1029,10102370,493.58188777777775,221.0757397222222,0,0,0,0,0\n";
        let a = parse_checkin_text(text, &ctx(&source));
        let b = parse_checkin_text(text, &ctx(&source));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        // 浮点保真参与身份：与截断变体的 ID 不同
        let truncated = text.replace("493.58188777777775", "493");
        let c = parse_checkin_text(&truncated, &ctx(&source));
        assert_ne!(
            a.records[1].id, c.records[1].id,
            "浮点截断必须改变记录身份（身份含值语义字段）"
        );
    }
}

#[cfg(test)]
mod deferred_tests {
    use super::*;
    use crate::notice::CheckinNoticeKind;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "test.txt",
        }
    }

    /// 真实 fixture 摘录：hsp 引号字段含逗号、h 历史行——结构已识别、
    /// 语义未实现（M1-1）：记 DeferredRecordType，不得记 MalformedLine。
    #[test]
    fn hsp_history_lines_deferred_not_malformed() {
        let source = bh_domain::ids::Id32([7; 32]);
        let out = parse_checkin_text(
            "9,hsp,435,10196,\"setPendingIntentAllowlistDuration,reason:X\"\n\
             9,h,BS,d,0,h,0\n\
             9,hsp,0,0,\"0\"\n\
             9,0,l,zzz,1,2,3\n",
            &ctx(&source),
        );
        assert_eq!(out.stats.per_type.get("hsp").unwrap().lines, 2);
        assert_eq!(out.stats.per_type.get("h").unwrap().lines, 1);
        assert_eq!(out.stats.per_type.get("hsp").unwrap().skipped, 2);
        assert_eq!(
            out.notices.counts.get("DeferredRecordType"),
            Some(&3),
            "hsp×2 + h×1 = 3 条 DeferredRecordType"
        );
        assert_eq!(out.notices.counts.get("UnknownRecordType"), Some(&1));
        assert_eq!(
            out.notices
                .counts
                .get("MalformedLine")
                .copied()
                .unwrap_or(0),
            0,
            "h/hsp 不是畸形行"
        );
        assert_eq!(out.stats.records, 0);
        assert_eq!(out.stats.skipped, 4);
    }

    /// 引号切分：字段内逗号不得拆分字段。
    #[test]
    fn split_fields_respects_quotes() {
        let f = split_fields("9,hsp,435,10196,\"a,b,c\"");
        assert_eq!(f, vec!["9", "hsp", "435", "10196", "a,b,c"]);
        let f2 = split_fields("9,0,i,vers,36,216,X,Y");
        assert_eq!(f2, vec!["9", "0", "i", "vers", "36", "216", "X", "Y"]);
    }

    #[test]
    fn deferred_kind_name_registered() {
        let k = CheckinNoticeKind::DeferredRecordType {
            record: "hsp".into(),
        };
        assert_eq!(k.kind_name(), "DeferredRecordType");
    }
}

#[cfg(test)]
mod audit_regressions {
    //! 审核返修（2026-11-04）常回归：①bt 额外列严格受版本登记列数约束；
    //! ②record_id 值语义编码跨 RecordValue 变体单射（不同数据不得被去重丢弃）。
    use super::*;
    use bh_record::Envelope;
    use std::collections::BTreeSet;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "audit.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([9; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn find_bt(out: &CheckinParseOutput) -> &StandardRecord {
        out.records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .expect("bt 记录")
    }

    /// 返修 1a（复现输入 target/audit/bt-old-extra.txt）：
    /// vers=15（8 列登记）的 bt 行带 12 列——额外 4 列只 notice 不入值，
    /// 第 12 列不得按 v27+ 规则消费。
    #[test]
    fn bt_old_version_extra_columns_not_written() {
        let out = parse_checkin_text(
            "9,0,i,vers,15,135,X,Y\n\
             9,0,l,bt,0,1,2,3,4,5,6,7,8,9,10,11\n",
            &ctx(&sid()),
        );
        let bt = find_bt(&out);
        assert_eq!(bt.values.len(), 8, "v15 只登记 8 列，额外列不得入值");
        assert!(bt.values.contains_key("start_count"));
        assert!(bt.values.contains_key("screen_off_uptime_msec"));
        for absent in [
            "estimated_battery_capacity_mah",
            "min_learned_battery_capacity_uah",
            "max_learned_battery_capacity_uah",
            "screen_doze_time_msec",
        ] {
            assert!(
                !bt.values.contains_key(absent),
                "{absent} 属 v15 未登记列（词素 8..11），不得入值"
            );
        }
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(
            notice_count(&out, "ExtensionColumnHandled"),
            0,
            "v15 不得按 v27+ 规则消费第 12 列"
        );
    }

    /// 返修 1b：9 列窗口（v18..19）、11 列窗口（v20..26）与 v27 边界。
    /// v20 起 11 列由 synthetic vers=21 + frozen pb 复核（min/max 列被解析）。
    #[test]
    fn bt_registered_column_windows_respected() {
        // v18（9 列登记）带 12 列 → 只消费 9 列
        let out = parse_checkin_text(
            "9,0,i,vers,18,0,X,Y\n\
             9,0,l,bt,0,1,2,3,4,5,6,7,8,9,10,11\n",
            &ctx(&sid()),
        );
        let bt = find_bt(&out);
        assert_eq!(bt.values.len(), 9);
        assert!(!bt.values.contains_key("min_learned_battery_capacity_uah"));
        assert!(!bt.values.contains_key("screen_doze_time_msec"));
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(notice_count(&out, "ExtensionColumnHandled"), 0);

        // v20（11 列登记，synthetic vers=21 合成样本 + frozen pb 复核结论）带 12 列 → 消费 11 列
        let out = parse_checkin_text(
            "9,0,i,vers,20,0,X,Y\n\
             9,0,l,bt,0,1,2,3,4,5,6,7,8,9,10,11\n",
            &ctx(&sid()),
        );
        let bt = find_bt(&out);
        assert_eq!(bt.values.len(), 11);
        assert_eq!(
            bt.values.get("min_learned_battery_capacity_uah"),
            Some(&RecordValue::Int(9))
        );
        assert!(!bt.values.contains_key("screen_doze_time_msec"));
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(notice_count(&out, "ExtensionColumnHandled"), 0);

        // v26（11 列登记，v27 边界前一档）带 12 列 → 第 12 列忽略
        let out = parse_checkin_text(
            "9,0,i,vers,26,0,X,Y\n\
             9,0,l,bt,0,1,2,3,4,5,6,7,8,9,10,11\n",
            &ctx(&sid()),
        );
        let bt = find_bt(&out);
        assert_eq!(bt.values.len(), 11);
        assert!(!bt.values.contains_key("screen_doze_time_msec"));
        assert_eq!(notice_count(&out, "ExtensionColumnHandled"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);

        // v27（12 列登记，边界当位）→ 第 12 列按登记规则消费
        let out = parse_checkin_text(
            "9,0,i,vers,27,0,X,Y\n\
             9,0,l,bt,0,1,2,3,4,5,6,7,8,9,10,11\n",
            &ctx(&sid()),
        );
        let bt = find_bt(&out);
        assert_eq!(bt.values.len(), 12);
        assert_eq!(
            bt.values.get("screen_doze_time_msec"),
            Some(&RecordValue::Int(11))
        );
        assert_eq!(notice_count(&out, "ExtensionColumnHandled"), 1);
    }

    /// P26／ADR-D7 决定一：>36（及未知版本）不得按 ≤36 布局猜值——
    /// restricted 安全降级：bt 跳过 + `RestrictedVersion`，不产 raw。
    #[test]
    fn bt_version_above_36_is_restricted_skipped() {
        assert_eq!(bt_expected_columns(Some(36)), Some(12));
        assert_eq!(bt_expected_columns(Some(37)), None);
        assert_eq!(bt_expected_columns(Some(40)), None);
        assert_eq!(bt_expected_columns(Some(10)), None);
        assert_eq!(bt_expected_columns(None), None);

        let out = parse_checkin_text(
            "9,0,i,vers,40,0,X,Y\n\
             9,0,l,bt,0,1,2,3,4,5,6,7,8,9,10,11\n",
            &ctx(&sid()),
        );
        assert!(
            !out.records
                .iter()
                .any(|r| r.order_key.metric_name == "checkin.bt"),
            "restricted：未登记版本 bt 不产 raw（不得按 ≤36 布局猜值）"
        );
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "ExtensionColumnHandled"), 0);
    }

    /// 返修 2a：值语义编码跨变体单射（同形词素不得碰撞）。
    #[test]
    fn value_semantic_encoding_distinguishes_variants() {
        let cases = [
            RecordValue::Int(1),
            RecordValue::Float(1.0),
            RecordValue::Str("1".into()),
            RecordValue::Str("missing".into()),
            RecordValue::Missing,
            RecordValue::Str("unknown".into()),
            RecordValue::Unknown,
            RecordValue::Str("unavailable".into()),
            RecordValue::Unavailable,
            RecordValue::Bool(true),
            RecordValue::Str("true".into()),
            RecordValue::Str("int:1".into()),
        ];
        let mut seen = BTreeSet::new();
        for v in &cases {
            assert!(seen.insert(value_str(v)), "值语义编码碰撞: {v:?}");
        }
        assert_eq!(seen.len(), cases.len());
    }

    /// 返修 2b（复现输入 target/audit/numeric-type-collision.txt；P17 起 v35
    /// 为 C1 布局，行按 idle,rx,power,rail,tx… 补列，碰撞轴不变）：
    /// 同 uid gmcd 两行仅 power_mah 为 Int(1) 与 Float(1.0)——不得同 ID 互相去重丢数据。
    #[test]
    fn numeric_type_collision_keeps_both_records() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,200,X,Y\n\
             9,0,l,gmcd,1,2,1,4,5\n\
             9,0,l,gmcd,1,2,1.0,4,5\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 3, "vers + 2 条 gmcd 都必须保留");
        assert_eq!(out.stats.duplicates, 0, "不同数值变体不是重复行");
        let ids: BTreeSet<String> = out.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids.len(), 3, "record_id 必须区分 Int/Float 变体");
        let env = Envelope::new("audit-test".into(), out.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }
}

#[cfg(test)]
mod modern_app_rows {
    use super::*;

    #[test]
    fn wifi_and_bluetooth_misc_rows_are_available_for_app_stats() {
        let source = bh_domain::ids::Id32([12; 32]);
        let ctx = CheckinParseContext {
            source_id: &source,
            entry_name: "modern-app-test.txt",
        };
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,1000,l,wfl,1000,63260000,2500,176,0,0,0,0,63260,10\n\
             9,1000,l,blem,434698617,25,3,1000,500,7,2,9,8,6,5\n",
            &ctx,
        );
        let wifi = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.wfl")
            .unwrap();
        assert_eq!(
            wifi.values.get("full_wifi_lock_time_msec"),
            Some(&RecordValue::Float(1.0))
        );
        assert_eq!(
            wifi.values.get("scan_time_msec"),
            Some(&RecordValue::Float(63260.0))
        );
        assert_eq!(
            wifi.values.get("running_time_msec"),
            Some(&RecordValue::Float(2.5))
        );
        assert_eq!(wifi.values.get("scan_count"), Some(&RecordValue::Int(176)));
        assert_eq!(
            wifi.values.get("scan_actual_time_msec"),
            Some(&RecordValue::Int(63260))
        );
        let ble = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.blem")
            .unwrap();
        assert_eq!(
            ble.values.get("ble_scan_time_msec"),
            Some(&RecordValue::Int(434698617))
        );
        assert_eq!(
            ble.values.get("ble_scan_count"),
            Some(&RecordValue::Int(25))
        );
        assert_eq!(
            ble.values.get("ble_scan_result_count_bg"),
            Some(&RecordValue::Int(2))
        );
        assert_eq!(
            ble.values.get("unoptimized_scan_max_time_msec_bg"),
            Some(&RecordValue::Int(5))
        );
        assert_eq!(out.notices.counts.get("UnknownRecordType"), None);
    }
}

#[cfg(test)]
mod st_layout {
    //! st（STATE_TIME_DATA）raw 解析登记测试：
    //! 布局窗口逐字段哨兵、extra/missing、restricted（无 vers/v10/v37）、
    //! vers 后置、重复行保留、身份确定性 + Envelope::validate。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "st-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([11; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn find_st(out: &CheckinParseOutput) -> &StandardRecord {
        out.records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.st")
            .expect("st 记录")
    }

    /// v11/v16 三列窗口：唯一非零哨兵逐字段核对。
    #[test]
    fn st_v11_v16_three_columns_field_by_field() {
        for (vers, s) in [(11i64, [101i64, 202, 303]), (16, [111, 222, 333])] {
            let text = format!(
                "9,0,i,vers,{vers},0,X,Y\n\
                 9,10007,l,st,{},{},{}\n",
                s[0], s[1], s[2]
            );
            let out = parse_checkin_text(&text, &ctx(&sid()));
            assert_eq!(out.stats.records, 2);
            let st = find_st(&out);
            assert_eq!(st.order_key.metric_name, "checkin.st");
            assert_eq!(st.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(st.order_key.entity_key.0, "uid|10007|0");
            assert_eq!(st.values.len(), 3);
            assert_eq!(
                st.values.get("foreground_time_msec"),
                Some(&RecordValue::Int(s[0])),
                "v{vers} 列 0 = foreground_time_msec"
            );
            assert_eq!(
                st.values.get("active_time_msec"),
                Some(&RecordValue::Int(s[1])),
                "v{vers} 列 1 = active_time_msec"
            );
            assert_eq!(
                st.values.get("cached_time_msec"),
                Some(&RecordValue::Int(s[2])),
                "v{vers} 列 2 = cached_time_msec"
            );
            assert_eq!(notice_count(&out, "MissingColumns"), 0);
            assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
            assert!(st.validate().is_ok());
        }
    }

    /// v17/v21 六列窗口：唯一非零哨兵逐字段核对。
    #[test]
    fn st_v17_v21_six_columns_field_by_field() {
        for (vers, s) in [
            (17i64, [1001i64, 2002, 3003, 4004, 5005, 6006]),
            (21, [7001, 8002, 9003, 10004, 11005, 12006]),
        ] {
            let text = format!(
                "9,0,i,vers,{vers},0,X,Y\n\
                 9,10007,l,st,{},{},{},{},{},{}\n",
                s[0], s[1], s[2], s[3], s[4], s[5]
            );
            let out = parse_checkin_text(&text, &ctx(&sid()));
            assert_eq!(out.stats.records, 2);
            let st = find_st(&out);
            assert_eq!(st.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(st.order_key.entity_key.0, "uid|10007|0");
            assert_eq!(st.values.len(), 6);
            let expected = [
                ("top_time_msec", s[0]),
                ("foreground_service_time_msec", s[1]),
                ("top_sleeping_time_msec", s[2]),
                ("foreground_time_msec", s[3]),
                ("background_time_msec", s[4]),
                ("cached_time_msec", s[5]),
            ];
            for (i, (name, sentinel)) in expected.iter().enumerate() {
                assert_eq!(
                    st.values.get(*name),
                    Some(&RecordValue::Int(*sentinel)),
                    "v{vers} 列 {i} = {name}"
                );
            }
            assert_eq!(notice_count(&out, "MissingColumns"), 0);
            assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
            assert!(st.validate().is_ok());
        }
    }

    /// extra 列：只 ExtraColumnsIgnored 不入值。
    #[test]
    fn st_extra_columns_ignored_not_stored() {
        let out = parse_checkin_text(
            "9,0,i,vers,17,0,X,Y\n\
             9,10007,l,st,1,2,3,4,5,6,77,88\n",
            &ctx(&sid()),
        );
        let st = find_st(&out);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(st.values.len(), 6, "额外列不得入值");
        assert!(!st.values.values().any(|v| *v == RecordValue::Int(77)));
        assert!(!st.values.values().any(|v| *v == RecordValue::Int(88)));
        assert!(!st.values.contains_key("raw_tail"), "额外列不得进 raw_tail");
    }

    /// 缺失列：Missing + MissingColumns，不补 0。
    #[test]
    fn st_missing_columns_not_padded_with_zero() {
        let out = parse_checkin_text(
            "9,0,i,vers,17,0,X,Y\n\
             9,10007,l,st,1,2,3,4\n",
            &ctx(&sid()),
        );
        let st = find_st(&out);
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(st.values.len(), 6);
        assert_eq!(st.values.get("top_time_msec"), Some(&RecordValue::Int(1)));
        assert_eq!(
            st.values.get("foreground_time_msec"),
            Some(&RecordValue::Int(4))
        );
        assert_eq!(
            st.values.get("background_time_msec"),
            Some(&RecordValue::Missing),
            "缺失列保持缺失"
        );
        assert_eq!(
            st.values.get("cached_time_msec"),
            Some(&RecordValue::Missing)
        );
        assert!(
            !st.values.values().any(|v| *v == RecordValue::Int(0)),
            "不得补 0"
        );
    }

    /// restricted：无有效 vers / v10 / v37 一律跳过 + RestrictedVersion，不产 st raw 记录。
    #[test]
    fn st_no_vers_v10_v37_restricted_skipped() {
        let st_line = "9,10007,l,st,1,2,3,4,5,6";
        // 无有效 vers
        let out = parse_checkin_text(&format!("{st_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 0);
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert_eq!(out.stats.per_type.get("st").unwrap().skipped, 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.st"));
        // v10
        let out = parse_checkin_text(&format!("9,0,i,vers,10,0,X,Y\n{st_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 1, "只留 vers 记录");
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.st"));
        assert_eq!(out.stats.per_type.get("st").unwrap().skipped, 1);
        // v37（超出登记窗口）
        let out = parse_checkin_text(&format!("9,0,i,vers,37,0,X,Y\n{st_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 1, "只留 vers 记录");
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.st"));
        assert_eq!(out.stats.per_type.get("st").unwrap().skipped, 1);
    }

    #[test]
    fn st_v22_v35_modern_columns_field_by_field() {
        for vers in [22, 28, 29, 35] {
            let out = parse_checkin_text(
                &format!("9,0,i,vers,{vers},0,X,Y\n9,10007,l,st,1,2,3,4,5,6,7\n"),
                &ctx(&sid()),
            );
            let st = find_st(&out);
            let fields: &[&str] = if vers < 29 {
                &[
                    "top_time_msec",
                    "foreground_service_time_msec",
                    "top_sleeping_time_msec",
                    "foreground_time_msec",
                    "background_time_msec",
                    "cached_time_msec",
                ]
            } else {
                &[
                    "top_time_msec",
                    "foreground_service_time_msec",
                    "foreground_time_msec",
                    "background_time_msec",
                    "top_sleeping_time_msec",
                    "heavy_weight_time_msec",
                    "cached_time_msec",
                ]
            };
            assert_eq!(st.values.len(), fields.len());
            assert_eq!(
                notice_count(&out, "ExtraColumnsIgnored"),
                u64::from(vers < 29)
            );
            for (index, field) in fields.iter().enumerate() {
                assert_eq!(
                    st.values.get(*field),
                    Some(&RecordValue::Int(index as i64 + 1))
                );
            }
        }
    }

    /// vers 在 st 之后：预扫描供 st 布局使用，六列窗口正确套用。
    #[test]
    fn st_before_vers_uses_prescanned_layout() {
        let out = parse_checkin_text(
            "9,10007,l,st,1,2,3,4,5,6\n\
             9,0,i,vers,17,0,X,Y\n",
            &ctx(&sid()),
        );
        assert_eq!(
            out.stats.report_version,
            Some(17),
            "build_vers 首个声明口径不变"
        );
        let st = find_st(&out);
        assert_eq!(st.values.len(), 6);
        assert_eq!(st.values.get("top_time_msec"), Some(&RecordValue::Int(1)));
        assert_eq!(
            st.values.get("cached_time_msec"),
            Some(&RecordValue::Int(6))
        );
        assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
    }

    /// 类别行在 vers 前 + 三列窗口（v11..16）同样正确。
    #[test]
    fn st_three_column_layout_applies_before_vers() {
        let out = parse_checkin_text(
            "9,10007,l,st,101,202,303\n\
             9,0,i,vers,16,0,X,Y\n",
            &ctx(&sid()),
        );
        let st = find_st(&out);
        assert_eq!(st.values.len(), 3);
        assert_eq!(
            st.values.get("foreground_time_msec"),
            Some(&RecordValue::Int(101))
        );
        assert_eq!(
            st.values.get("active_time_msec"),
            Some(&RecordValue::Int(202))
        );
        assert_eq!(
            st.values.get("cached_time_msec"),
            Some(&RecordValue::Int(303))
        );
        assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
    }

    /// 完全相同 st 两行都保留（position 入身份）。
    #[test]
    fn st_identical_duplicate_lines_both_kept() {
        let line = "9,10007,l,st,1,2,3,4,5,6";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,17,0,X,Y\n{line}\n{line}\n"),
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 3, "vers + 2 条 st 都必须保留");
        assert_eq!(out.stats.duplicates, 0, "相同 st 行不得被去重丢弃");
        let sts: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.st")
            .collect();
        assert_eq!(sts.len(), 2);
        assert_ne!(sts[0].id, sts[1].id, "行位置入身份 → 两行 ID 不同");
        assert_eq!(out.stats.per_type.get("st").unwrap().records, 2);
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn st_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,11,0,X,Y\n\
                    9,10007,l,st,101,202,303\n\
                    9,10008,l,st,1,2,3,4,5,6\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("st-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }
}

#[cfg(test)]
mod wl_layout {
    //! wl（WAKELOCK_DATA）raw 解析登记测试：
    //! 布局窗口逐字段哨兵（含 name）、错/缺标记反例、-1 保留、extra/missing、
    //! restricted（无 vers/v10/v37）、vers 后置、重复行保留、身份确定性 +
    //! Envelope::validate。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "wl-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([13; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn find_wl(out: &CheckinParseOutput) -> &StandardRecord {
        out.records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.wl")
            .expect("wl 记录")
    }

    /// v11/v18 10 列窗口：唯一非零哨兵逐字段核对（含 name），标记不入值。
    #[test]
    fn wl_v11_v18_ten_columns_field_by_field() {
        for vers in [11i64, 18] {
            let payload = [
                "wl.name.v11",
                "11",
                "f",
                "12",
                "13",
                "p",
                "14",
                "15",
                "w",
                "16",
            ];
            let text = format!(
                "9,0,i,vers,{vers},0,X,Y\n\
                 9,10007,l,wl,{}\n",
                payload.join(",")
            );
            let out = parse_checkin_text(&text, &ctx(&sid()));
            assert_eq!(out.stats.records, 2);
            let wl = find_wl(&out);
            assert_eq!(wl.order_key.metric_name, "checkin.wl");
            assert_eq!(wl.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(wl.order_key.entity_key.0, "uid|10007|0");
            assert_eq!(wl.values.len(), 7, "v{vers} 值字段 7 个（标记不入值）");
            let expected = [
                ("name", "wl.name.v11"),
                ("full_time_msec", "11"),
                ("full_count", "12"),
                ("partial_time_msec", "13"),
                ("partial_count", "14"),
                ("window_time_msec", "15"),
                ("window_count", "16"),
            ];
            for (i, (field, sentinel)) in expected.iter().enumerate() {
                if *field == "name" {
                    assert_eq!(
                        wl.values.get(*field),
                        Some(&RecordValue::Str(sentinel.to_string())),
                        "v{vers} 列 0 = name"
                    );
                } else {
                    assert_eq!(
                        wl.values.get(*field),
                        Some(&RecordValue::Int(sentinel.parse().unwrap())),
                        "v{vers} 字段 {field}（列位 {i}）"
                    );
                }
            }
            for marker in ["f", "p", "w"] {
                assert!(!wl.values.contains_key(marker), "标记 {marker} 不入值");
                assert!(
                    !wl.values
                        .values()
                        .any(|v| *v == RecordValue::Str(marker.into())),
                    "标记词素不得成为值"
                );
            }
            assert_eq!(notice_count(&out, "MissingColumns"), 0);
            assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
            assert!(wl.validate().is_ok());
        }
    }

    /// v19/v20 16 列窗口：唯一非零哨兵逐字段核对（含 name）。
    #[test]
    fn wl_v19_v20_sixteen_columns_field_by_field() {
        for vers in [19i64, 20] {
            let payload = [
                "wl.name.v19",
                "21",
                "f",
                "22",
                "23",
                "24",
                "25",
                "p",
                "26",
                "27",
                "28",
                "29",
                "w",
                "30",
                "31",
                "32",
            ];
            let text = format!(
                "9,0,i,vers,{vers},0,X,Y\n\
                 9,10007,l,wl,{}\n",
                payload.join(",")
            );
            let out = parse_checkin_text(&text, &ctx(&sid()));
            assert_eq!(out.stats.records, 2);
            let wl = find_wl(&out);
            assert_eq!(wl.values.len(), 13, "v{vers} 值字段 13 个（标记不入值）");
            let expected = [
                ("name", "wl.name.v19"),
                ("full_time_msec", "21"),
                ("full_count", "22"),
                ("full_current_duration_msec", "23"),
                ("full_max_duration_msec", "24"),
                ("partial_time_msec", "25"),
                ("partial_count", "26"),
                ("partial_current_duration_msec", "27"),
                ("partial_max_duration_msec", "28"),
                ("window_time_msec", "29"),
                ("window_count", "30"),
                ("window_current_duration_msec", "31"),
                ("window_max_duration_msec", "32"),
            ];
            for (i, (field, sentinel)) in expected.iter().enumerate() {
                if *field == "name" {
                    assert_eq!(
                        wl.values.get(*field),
                        Some(&RecordValue::Str(sentinel.to_string())),
                        "v{vers} 列 0 = name"
                    );
                } else {
                    assert_eq!(
                        wl.values.get(*field),
                        Some(&RecordValue::Int(sentinel.parse().unwrap())),
                        "v{vers} 字段 {field}（列位 {i}）"
                    );
                }
            }
            for marker in ["f", "p", "w"] {
                assert!(!wl.values.contains_key(marker));
            }
            assert_eq!(notice_count(&out, "MissingColumns"), 0);
            assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
            assert!(wl.validate().is_ok());
        }
    }

    /// v21 19 列窗口：唯一非零哨兵逐字段核对（含 name 与 total_duration）。
    #[test]
    fn wl_v21_nineteen_columns_field_by_field() {
        let payload = [
            "wl.name.v21",
            "41",
            "f",
            "42",
            "43",
            "44",
            "45",
            "46",
            "p",
            "47",
            "48",
            "49",
            "50",
            "51",
            "w",
            "52",
            "53",
            "54",
            "55",
        ];
        let text = format!(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,wl,{}\n",
            payload.join(",")
        );
        let out = parse_checkin_text(&text, &ctx(&sid()));
        assert_eq!(out.stats.records, 2);
        let wl = find_wl(&out);
        assert_eq!(wl.values.len(), 16, "v21 值字段 16 个（标记不入值）");
        let expected = [
            ("name", "wl.name.v21"),
            ("full_time_msec", "41"),
            ("full_count", "42"),
            ("full_current_duration_msec", "43"),
            ("full_max_duration_msec", "44"),
            ("full_total_duration_msec", "45"),
            ("partial_time_msec", "46"),
            ("partial_count", "47"),
            ("partial_current_duration_msec", "48"),
            ("partial_max_duration_msec", "49"),
            ("partial_total_duration_msec", "50"),
            ("window_time_msec", "51"),
            ("window_count", "52"),
            ("window_current_duration_msec", "53"),
            ("window_max_duration_msec", "54"),
            ("window_total_duration_msec", "55"),
        ];
        for (i, (field, sentinel)) in expected.iter().enumerate() {
            if *field == "name" {
                assert_eq!(
                    wl.values.get(*field),
                    Some(&RecordValue::Str(sentinel.to_string())),
                    "v21 列 0 = name"
                );
            } else {
                assert_eq!(
                    wl.values.get(*field),
                    Some(&RecordValue::Int(sentinel.parse().unwrap())),
                    "v21 字段 {field}（列位 {i}）"
                );
            }
        }
        for marker in ["f", "p", "w"] {
            assert!(!wl.values.contains_key(marker));
        }
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        assert!(wl.validate().is_ok());
    }

    /// 反例：f/p/w 错标记与缺标记、name 缺失/为空 → MalformedLine 并跳过。
    #[test]
    fn wl_wrong_and_missing_markers_malformed_skipped() {
        let cases = [
            // f 标记错误
            (
                "9,0,i,vers,11,0,X,Y\n9,10007,l,wl,nm,11,x,12,13,p,14,15,w,16\n",
                "f 错标记",
            ),
            // p 标记错误
            (
                "9,0,i,vers,11,0,X,Y\n9,10007,l,wl,nm,11,f,12,13,q,14,15,w,16\n",
                "p 错标记",
            ),
            // w 标记错误
            (
                "9,0,i,vers,11,0,X,Y\n9,10007,l,wl,nm,11,f,12,13,p,14,15,v,16\n",
                "w 错标记",
            ),
            // p/w 标记缺失（行截断）
            (
                "9,0,i,vers,11,0,X,Y\n9,10007,l,wl,nm,11,f,12,13\n",
                "p 标记缺失",
            ),
            (
                "9,0,i,vers,11,0,X,Y\n9,10007,l,wl,nm,11,f,12,13,p,14,15\n",
                "w 标记缺失",
            ),
            // name 缺失 / 为空
            ("9,0,i,vers,11,0,X,Y\n9,10007,l,wl\n", "name 缺失"),
            (
                "9,0,i,vers,11,0,X,Y\n9,10007,l,wl,,11,f,12,13,p,14,15,w,16\n",
                "name 为空",
            ),
        ];
        for (text, why) in cases {
            let out = parse_checkin_text(text, &ctx(&sid()));
            assert_eq!(out.stats.records, 1, "{why}：只留 vers 记录，wl 跳过");
            assert_eq!(notice_count(&out, "MalformedLine"), 1, "{why}");
            assert_eq!(out.stats.per_type.get("wl").unwrap().skipped, 1, "{why}");
            assert!(
                out.records
                    .iter()
                    .all(|r| r.order_key.metric_name != "checkin.wl"),
                "{why}：不得产 wl raw 记录"
            );
            assert_eq!(
                notice_count(&out, "MissingColumns"),
                0,
                "{why}：标记未过不得进列数核对"
            );
        }
    }

    /// -1（未跟踪哨兵）保留 Int(-1)，不补 0、不转 Missing/Str。
    #[test]
    fn wl_negative_one_sentinel_preserved() {
        // 旧 BH 格式注释样例（checkin_parse.go:1792）：full/window 组 current/max/total 未跟踪 = -1
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,1000,l,wl,ConnectivityService,0,f,0,-1,-1,-1,15411273,p,263,5,10,25411273,0,w,0,-1,-1,-1\n",
            &ctx(&sid()),
        );
        let wl = find_wl(&out);
        for field in [
            "full_current_duration_msec",
            "full_max_duration_msec",
            "full_total_duration_msec",
            "window_current_duration_msec",
            "window_max_duration_msec",
            "window_total_duration_msec",
        ] {
            assert_eq!(
                wl.values.get(field),
                Some(&RecordValue::Int(-1)),
                "{field} = -1 保留 Int(-1)"
            );
        }
        assert_eq!(
            wl.values.get("full_time_msec"),
            Some(&RecordValue::Int(0)),
            "time 是分摊时间，与 total_duration 分列保留"
        );
        assert_eq!(
            wl.values.get("partial_total_duration_msec"),
            Some(&RecordValue::Int(25411273)),
            "total_duration 是非分摊总时长"
        );
    }

    /// extra 列：只 ExtraColumnsIgnored 不入值。
    #[test]
    fn wl_extra_columns_ignored_not_stored() {
        let out = parse_checkin_text(
            "9,0,i,vers,11,0,X,Y\n\
             9,10007,l,wl,nm,11,f,12,13,p,14,15,w,16,77,88\n",
            &ctx(&sid()),
        );
        let wl = find_wl(&out);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(wl.values.len(), 7, "额外列不得入值");
        assert!(!wl.values.values().any(|v| *v == RecordValue::Int(77)));
        assert!(!wl.values.values().any(|v| *v == RecordValue::Int(88)));
    }

    /// 尾部数值缺失（必需标记均已过）：Missing + MissingColumns，不补 0。
    #[test]
    fn wl_missing_trailing_columns_not_padded_with_zero() {
        // v11：w 标记在列 8 已过，window_count（列 9）缺失
        let out = parse_checkin_text(
            "9,0,i,vers,11,0,X,Y\n\
             9,10007,l,wl,nm,11,f,12,13,p,14,15,w\n",
            &ctx(&sid()),
        );
        let wl = find_wl(&out);
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        assert_eq!(notice_count(&out, "MalformedLine"), 0, "标记齐全不是畸形行");
        assert_eq!(wl.values.len(), 7);
        assert_eq!(
            wl.values.get("window_count"),
            Some(&RecordValue::Missing),
            "尾部缺失保持缺失"
        );
        assert!(!wl.values.values().any(|v| *v == RecordValue::Int(0)));
        // v21：w 标记在列 14 已过，window 组 current/max/total（列 16..18）缺失
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,wl,nm,41,f,42,43,44,45,46,p,47,48,49,50,51,w,52\n",
            &ctx(&sid()),
        );
        let wl = find_wl(&out);
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        assert_eq!(
            wl.values.get("window_current_duration_msec"),
            Some(&RecordValue::Missing)
        );
        assert_eq!(
            wl.values.get("window_total_duration_msec"),
            Some(&RecordValue::Missing)
        );
        assert_eq!(
            wl.values.get("window_count"),
            Some(&RecordValue::Int(52)),
            "标记前字段正常消费"
        );
    }

    /// restricted：无有效 vers / v10 / v37 一律跳过 + RestrictedVersion，不产 wl raw 记录。
    #[test]
    fn wl_no_vers_v10_v37_restricted_skipped() {
        let wl_line = "9,10007,l,wl,nm,11,f,12,13,p,14,15,w,16";
        // 无有效 vers
        let out = parse_checkin_text(&format!("{wl_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 0);
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert_eq!(out.stats.per_type.get("wl").unwrap().skipped, 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.wl"));
        // v10
        let out = parse_checkin_text(&format!("9,0,i,vers,10,0,X,Y\n{wl_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 1, "只留 vers 记录");
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.wl"));
        assert_eq!(out.stats.per_type.get("wl").unwrap().skipped, 1);
        // v37（超出登记窗口）
        let out = parse_checkin_text(&format!("9,0,i,vers,37,0,X,Y\n{wl_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 1, "只留 vers 记录");
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.wl"));
        assert_eq!(out.stats.per_type.get("wl").unwrap().skipped, 1);
    }

    #[test]
    fn wl_v23_v35_background_partial_columns() {
        for vers in [23, 35] {
            let out = parse_checkin_text(
                &format!("9,0,i,vers,{vers},0,X,Y\n9,10007,l,wl,nm,1,f,2,3,4,5,6,p,7,8,9,10,11,bp,12,13,14,15,16,w,17,18,19,20\n"),
                &ctx(&sid()),
            );
            let wl = find_wl(&out);
            assert_eq!(wl.values.len(), 21);
            assert_eq!(
                wl.values.get("partial_time_msec"),
                Some(&RecordValue::Int(6))
            );
            assert_eq!(wl.values.get("partial_count"), Some(&RecordValue::Int(7)));
            assert_eq!(
                wl.values.get("background_partial_time_msec"),
                Some(&RecordValue::Int(11))
            );
            assert_eq!(
                wl.values.get("background_partial_count"),
                Some(&RecordValue::Int(12))
            );
            assert_eq!(
                wl.values.get("window_time_msec"),
                Some(&RecordValue::Int(16))
            );
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
            assert_eq!(notice_count(&out, "MalformedLine"), 0);
        }
    }

    /// vers 在 wl 之后：预扫描供 wl 布局使用，19 列窗口（v21）正确套用。
    #[test]
    fn wl_before_vers_uses_prescanned_layout() {
        let out = parse_checkin_text(
            "9,10007,l,wl,nm,41,f,42,43,44,45,46,p,47,48,49,50,51,w,52,53,54,55\n\
             9,0,i,vers,21,0,X,Y\n",
            &ctx(&sid()),
        );
        assert_eq!(
            out.stats.report_version,
            Some(21),
            "build_vers 首个声明口径不变"
        );
        let wl = find_wl(&out);
        assert_eq!(wl.values.len(), 16);
        assert_eq!(wl.values.get("name"), Some(&RecordValue::Str("nm".into())));
        assert_eq!(
            wl.values.get("full_total_duration_msec"),
            Some(&RecordValue::Int(45))
        );
        assert_eq!(
            wl.values.get("window_total_duration_msec"),
            Some(&RecordValue::Int(55))
        );
        assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
    }

    /// 完全相同 wl 两行都保留（position 入身份；raw 不跨行合并）。
    #[test]
    fn wl_identical_duplicate_lines_both_kept() {
        let line = "9,10007,l,wl,nm,11,f,12,13,p,14,15,w,16";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,11,0,X,Y\n{line}\n{line}\n"),
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 3, "vers + 2 条 wl 都必须保留");
        assert_eq!(out.stats.duplicates, 0, "相同 wl 行不得被去重丢弃");
        let wls: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.wl")
            .collect();
        assert_eq!(wls.len(), 2);
        assert_ne!(wls[0].id, wls[1].id, "行位置入身份 → 两行 ID 不同");
        assert_eq!(out.stats.per_type.get("wl").unwrap().records, 2);
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn wl_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,19,0,X,Y\n\
                    9,10007,l,wl,nm,21,f,22,23,24,25,p,26,27,28,29,w,30,31,32\n\
                    9,10008,l,wl,nm2,41,f,42,43,44,45,46,p,47,48,49,50,51,w,52,53,54,55\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("wl-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }
}

#[cfg(test)]
mod gble_v11_21 {
    //! gble v11..21 raw 解析登记测试（M1-1 wl/st/gble 批）：布局窗口哨兵、
    //! v17 布局歧义三分支（含 gwfcd 后置）、浮点保真、<4 列 MalformedLine、
    //! extra 列忽略、restricted（无 vers/v10/v22）、vers 后置、真重复去重、
    //! 身份确定性 + Envelope::validate、无 vers 时其他 controller 不受影响。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "gble-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([17; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn find_gble(out: &CheckinParseOutput) -> &StandardRecord {
        out.records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.gble")
            .expect("gble 记录")
    }

    fn ambiguous_detail(out: &CheckinParseOutput) -> String {
        let details: Vec<_> = out
            .notices
            .samples
            .iter()
            .filter_map(|n| match &n.kind {
                CheckinNoticeKind::AmbiguousLayoutResolved { detail, .. } => Some(detail.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(details.len(), 1, "恰好一条 AmbiguousLayoutResolved");
        details[0].clone()
    }

    /// v16 4 列窗口：序 idle,rx,tx_0,power 逐字段哨兵；多于 4 列忽略尾部。
    #[test]
    fn gble_v16_four_columns_field_by_field() {
        let out = parse_checkin_text(
            "9,0,i,vers,16,0,X,Y\n\
             9,10007,l,gble,101,202,303,404\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2);
        let g = find_gble(&out);
        assert_eq!(g.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(g.order_key.entity_key.0, "uid|10007|0");
        assert_eq!(g.values.len(), 4);
        assert_eq!(g.values.get("idle_time_msec"), Some(&RecordValue::Int(101)));
        assert_eq!(g.values.get("rx_time_msec"), Some(&RecordValue::Int(202)));
        assert_eq!(g.values.get("tx_0_time_msec"), Some(&RecordValue::Int(303)));
        assert_eq!(g.values.get("power_mah"), Some(&RecordValue::Int(404)));
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        // 多于 4 列：忽略尾部 + ExtraColumnsIgnored，不入值
        let out = parse_checkin_text(
            "9,0,i,vers,16,0,X,Y\n\
             9,10007,l,gble,101,202,303,404,55,66\n",
            &ctx(&sid()),
        );
        let g = find_gble(&out);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(g.values.len(), 4);
        assert!(!g.values.values().any(|v| *v == RecordValue::Int(55)));
        assert!(!g.values.values().any(|v| *v == RecordValue::Int(66)));
        assert!(g.validate().is_ok());
    }

    /// v18 4 列窗口：序 idle,rx,power,tx_0（v17..21 标准序）逐字段哨兵。
    #[test]
    fn gble_v18_four_columns_field_by_field() {
        let out = parse_checkin_text(
            "9,0,i,vers,18,0,X,Y\n\
             9,10007,l,gble,101,202,404,303\n",
            &ctx(&sid()),
        );
        let g = find_gble(&out);
        assert_eq!(g.values.len(), 4);
        assert_eq!(g.values.get("idle_time_msec"), Some(&RecordValue::Int(101)));
        assert_eq!(g.values.get("rx_time_msec"), Some(&RecordValue::Int(202)));
        assert_eq!(g.values.get("power_mah"), Some(&RecordValue::Int(404)));
        assert_eq!(g.values.get("tx_0_time_msec"), Some(&RecordValue::Int(303)));
        assert_eq!(
            notice_count(&out, "AmbiguousLayoutResolved"),
            0,
            "v18 无布局歧义 notice"
        );
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        assert!(g.validate().is_ok());
    }

    /// v21 多 tx：所有 tx 保留（tx_i = 列位 3+i），无 ExtraColumnsIgnored。
    #[test]
    fn gble_v21_multi_tx_all_kept() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,gble,1,2,30,40,50,60\n",
            &ctx(&sid()),
        );
        let g = find_gble(&out);
        assert_eq!(g.values.len(), 6);
        assert_eq!(g.values.get("power_mah"), Some(&RecordValue::Int(30)));
        assert_eq!(g.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
        assert_eq!(g.values.get("tx_1_time_msec"), Some(&RecordValue::Int(50)));
        assert_eq!(g.values.get("tx_2_time_msec"), Some(&RecordValue::Int(60)));
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "AmbiguousLayoutResolved"), 0);
    }

    /// 浮点保真：Float 词素原值保留，不截断不舍入（沿用 st/wl parse_field 口径）。
    #[test]
    fn gble_float_fields_fidelity() {
        let out = parse_checkin_text(
            "9,0,i,vers,18,0,X,Y\n\
             9,10007,l,gble,1.5,2,493.58188777777775,221.0757397222222\n",
            &ctx(&sid()),
        );
        let g = find_gble(&out);
        assert_eq!(
            g.values.get("idle_time_msec"),
            Some(&RecordValue::Float(1.5))
        );
        assert_eq!(
            g.values.get("power_mah"),
            Some(&RecordValue::Float(493.58188777777775))
        );
        assert_ne!(
            g.values.get("power_mah"),
            Some(&RecordValue::Int(493)),
            "不得静默截断浮点"
        );
        assert_eq!(
            g.values.get("tx_0_time_msec"),
            Some(&RecordValue::Float(221.0757397222222))
        );
        assert_eq!(notice_count(&out, "FloatFieldTolerated"), 3);
    }

    /// v16/v18 少于 4 列 → MalformedLine 跳过，不产 gble raw。
    #[test]
    fn gble_short_lines_malformed_skipped() {
        for vers in [16i64, 18] {
            let out = parse_checkin_text(
                &format!("9,0,i,vers,{vers},0,X,Y\n9,10007,l,gble,1,2,3\n"),
                &ctx(&sid()),
            );
            assert_eq!(out.stats.records, 1, "v{vers} 只留 vers 记录");
            assert_eq!(notice_count(&out, "MalformedLine"), 1);
            assert!(out
                .records
                .iter()
                .all(|r| r.order_key.metric_name != "checkin.gble"));
            assert_eq!(out.stats.per_type.get("gble").unwrap().skipped, 1);
        }
    }

    /// v17 布局歧义三分支：有 gwfcd 不交换 / 无 gwfcd 单 tx 交换 /
    /// 无 gwfcd tx 数不为 1 不交换；每条有效 gble 一条 AmbiguousLayoutResolved。
    #[test]
    fn gble_v17_layout_resolution_three_branches() {
        // 分支 1：有 gwfcd（位置不限）→ 不交换（v17..21 标准序）
        let out = parse_checkin_text(
            "9,0,i,vers,17,0,X,Y\n\
             9,0,l,gwfcd,1,2,30,40\n\
             9,10007,l,gble,1,2,30,40\n",
            &ctx(&sid()),
        );
        let g = find_gble(&out);
        assert_eq!(g.values.get("power_mah"), Some(&RecordValue::Int(30)));
        assert_eq!(g.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
        assert_eq!(
            ambiguous_detail(&out),
            "branch=gwfcd_present; controller order kept"
        );
        // 分支 2：无 gwfcd 且 tx 数恰为 1 → 交换 power_mah 与 tx_0_time_msec
        let out = parse_checkin_text(
            "9,0,i,vers,17,0,X,Y\n\
             9,10007,l,gble,1,2,30,40\n",
            &ctx(&sid()),
        );
        let g = find_gble(&out);
        assert_eq!(g.values.get("tx_0_time_msec"), Some(&RecordValue::Int(30)));
        assert_eq!(g.values.get("power_mah"), Some(&RecordValue::Int(40)));
        assert_eq!(
            ambiguous_detail(&out),
            "branch=no_gwfcd_single_tx; power_mah and tx_0_time_msec swapped"
        );
        // 分支 3：无 gwfcd 且 tx 数不为 1（2 个 tx）→ 不交换
        let out = parse_checkin_text(
            "9,0,i,vers,17,0,X,Y\n\
             9,10007,l,gble,1,2,30,40,50\n",
            &ctx(&sid()),
        );
        let g = find_gble(&out);
        assert_eq!(g.values.get("power_mah"), Some(&RecordValue::Int(30)));
        assert_eq!(g.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
        assert_eq!(g.values.get("tx_1_time_msec"), Some(&RecordValue::Int(50)));
        assert_eq!(
            ambiguous_detail(&out),
            "branch=no_gwfcd_tx_count_not_one; controller order kept"
        );
    }

    /// gwfcd 后置（在 gble 行之后）仍计为存在：不交换。
    #[test]
    fn gble_v17_gwfcd_after_gble_still_detected() {
        let out = parse_checkin_text(
            "9,0,i,vers,17,0,X,Y\n\
             9,10007,l,gble,1,2,30,40\n\
             9,0,l,gwfcd,1,2,3,4\n",
            &ctx(&sid()),
        );
        let g = find_gble(&out);
        assert_eq!(g.values.get("power_mah"), Some(&RecordValue::Int(30)));
        assert_eq!(g.values.get("tx_0_time_msec"), Some(&RecordValue::Int(40)));
        assert_eq!(
            ambiguous_detail(&out),
            "branch=gwfcd_present; controller order kept"
        );
    }

    /// restricted：无有效 vers / v10 / v22 一律跳过 + RestrictedVersion，不产 gble raw。
    #[test]
    fn gble_no_vers_v10_v22_restricted_skipped() {
        let gble_line = "9,10007,l,gble,1,2,3,4";
        // 无有效 vers
        let out = parse_checkin_text(&format!("{gble_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 0);
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert_eq!(out.stats.per_type.get("gble").unwrap().skipped, 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.gble"));
        // v10
        let out = parse_checkin_text(&format!("9,0,i,vers,10,0,X,Y\n{gble_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 1, "只留 vers 记录");
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.gble"));
        // v22（v22+ 布局未实现）
        let out = parse_checkin_text(&format!("9,0,i,vers,22,0,X,Y\n{gble_line}\n"), &ctx(&sid()));
        assert_eq!(out.stats.records, 1, "只留 vers 记录");
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.gble"));
        assert_eq!(out.stats.per_type.get("gble").unwrap().skipped, 1);
    }

    /// vers 在 gble 之后：预扫描供 gble 布局使用（v18 标准序正确套用）。
    #[test]
    fn gble_before_vers_uses_prescanned_layout() {
        let out = parse_checkin_text(
            "9,10007,l,gble,101,202,404,303\n\
             9,0,i,vers,18,0,X,Y\n",
            &ctx(&sid()),
        );
        assert_eq!(
            out.stats.report_version,
            Some(18),
            "build_vers 首个声明口径不变"
        );
        let g = find_gble(&out);
        assert_eq!(g.values.len(), 4);
        assert_eq!(g.values.get("power_mah"), Some(&RecordValue::Int(404)));
        assert_eq!(g.values.get("tx_0_time_msec"), Some(&RecordValue::Int(303)));
        assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        assert_eq!(notice_count(&out, "AmbiguousLayoutResolved"), 0);
    }

    /// 真重复（同 ID 同内容）去重：position=None，完全相同两行只留 1 条。
    #[test]
    fn gble_identical_duplicate_lines_deduped() {
        let line = "9,10007,l,gble,101,202,404,303";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,18,0,X,Y\n{line}\n{line}\n"),
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2, "vers + 1 条 gble");
        assert_eq!(out.stats.duplicates, 1, "同 ID 同内容重复行去重");
        let gs: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.gble")
            .collect();
        assert_eq!(gs.len(), 1);
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn gble_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,18,0,X,Y\n\
                    9,10007,l,gble,101,202,404,303\n\
                    9,10008,l,gble,1,2,3,4,5\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("gble-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }

    /// 无 vers 时其他 controller（ble/gmcd/mcd/gwfcd）仍按原逻辑解析，仅 gble 受限。
    #[test]
    fn other_controllers_parse_without_vers() {
        let out = parse_checkin_text(
            "9,1000,l,ble,1,2,3,4\n\
             9,10007,l,gble,1,2,3,4\n",
            &ctx(&sid()),
        );
        let ble = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ble")
            .expect("ble 记录");
        assert_eq!(ble.values.get("idle_time_msec"), Some(&RecordValue::Int(1)));
        assert_eq!(ble.values.get("tx_0_time_msec"), Some(&RecordValue::Int(4)));
        assert_eq!(notice_count(&out, "RestrictedVersion"), 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.gble"));
    }
}

#[cfg(test)]
mod app_simple_counters {
    //! 六类简单 App 累计项（fg/vib/fla/cam/vid/aud）raw 解析登记测试（P5-M）：
    //! 固定 2 列布局逐字段哨兵、重复行保留（position 入身份）、短行 Missing
    //! 不补 0、额外列忽略、非数值 Str、raw 不设版本门（无 vers/v35 均产 raw）。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "app-simple-counters-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([13; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    /// 六类逐字段：metric=checkin.<tag>、Aggregate、uid 实体、两列 Int 哨兵。
    #[test]
    fn app_simple_counters_six_categories_field_by_field() {
        let mut text = String::from("9,0,i,vers,21,0,X,Y\n");
        for (i, tag) in ["fg", "vib", "fla", "cam", "vid", "aud"].iter().enumerate() {
            text.push_str(&format!(
                "9,10007,l,{tag},{},{}\n",
                1001 + i as i64,
                2002 + i as i64
            ));
        }
        let out = parse_checkin_text(&text, &ctx(&sid()));
        assert_eq!(out.stats.records, 7, "vers + 六类各一条");
        for (i, tag) in ["fg", "vib", "fla", "cam", "vid", "aud"].iter().enumerate() {
            let rec = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == format!("checkin.{tag}"))
                .unwrap_or_else(|| panic!("missing checkin.{tag}"));
            assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(rec.order_key.entity_key.0, "uid|10007|0");
            assert_eq!(rec.values.len(), 2);
            assert_eq!(
                rec.values.get("total_time_msec"),
                Some(&RecordValue::Int(1001 + i as i64)),
                "{tag} 列 0 = total_time_msec"
            );
            assert_eq!(
                rec.values.get("count"),
                Some(&RecordValue::Int(2002 + i as i64)),
                "{tag} 列 1 = count"
            );
        }
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "UnknownRecordType"), 0);
    }

    /// 完全相同两行都保留（position=Some(line_no) 入身份）。
    #[test]
    fn app_simple_counters_identical_duplicate_lines_both_kept() {
        let line = "9,10007,l,fg,1000,2";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,21,0,X,Y\n{line}\n{line}\n"),
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 3, "vers + 2 条 fg 都必须保留");
        assert_eq!(out.stats.duplicates, 0, "相同行不得被值身份去重");
        let fgs: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.fg")
            .collect();
        assert_eq!(fgs.len(), 2);
        assert_ne!(fgs[0].id, fgs[1].id, "行位置入身份 → 两行 ID 不同");
        assert_eq!(out.stats.per_type.get("fg").unwrap().records, 2);
    }

    /// 短行：已给字段保留、缺失列 Missing + MissingColumns，不补 0。
    #[test]
    fn app_simple_counters_missing_column_not_padded_with_zero() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,cam,300\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.cam")
            .expect("cam 记录");
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        assert_eq!(
            rec.values.get("total_time_msec"),
            Some(&RecordValue::Int(300))
        );
        assert_eq!(
            rec.values.get("count"),
            Some(&RecordValue::Missing),
            "缺失列保持缺失"
        );
        assert!(
            !rec.values.values().any(|v| *v == RecordValue::Int(0)),
            "不得补 0"
        );
    }

    /// 额外列：只 ExtraColumnsIgnored 不入值。
    #[test]
    fn app_simple_counters_extra_columns_ignored_not_stored() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,vid,700,4,99\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.vid")
            .expect("vid 记录");
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(rec.values.len(), 2, "额外列不得入值");
        assert!(!rec.values.values().any(|v| *v == RecordValue::Int(99)));
    }

    /// 非数值词素：Str 原样保留 + NonNumericField，不静默补值。
    #[test]
    fn app_simple_counters_non_numeric_preserved_as_str_with_notice() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,aud,900,oops\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.aud")
            .expect("aud 记录");
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
        assert_eq!(
            rec.values.get("count"),
            Some(&RecordValue::Str("oops".to_string()))
        );
        assert_eq!(
            rec.values.get("total_time_msec"),
            Some(&RecordValue::Int(900))
        );
    }

    /// raw 不设版本门：无 vers 与 v35 均按同一布局产 raw（v35 标签出现不等于
    /// v22+ 语义已支持，records/v1 版本门在投影层）。
    #[test]
    fn app_simple_counters_raw_ungated_no_vers_and_v35() {
        for text in [
            "9,10007,l,vib,200,1\n",
            "9,0,i,vers,35,0,X,Y\n9,10007,l,vib,200,1\n",
        ] {
            let out = parse_checkin_text(text, &ctx(&sid()));
            let rec = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == "checkin.vib");
            assert!(rec.is_some(), "无版本门：{text:?} 必须产 checkin.vib raw");
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        }
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn app_simple_counters_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,21,0,X,Y\n\
                    9,10007,l,fla,50,1\n\
                    9,10008,l,fla,25,2\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("app-simple-counters-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }
}

#[cfg(test)]
mod app_cpu {
    //! cpu 类别 raw 解析登记测试（P34）：固定 3 列布局逐字段哨兵
    //! （user_time_ms/system_time_ms/power_ma_ms）、重复行保留（position 入身份）、
    //! 短行 Missing 不补 0、额外列忽略、非数值 Str、raw 不设版本门
    //! （无 vers/v35 均产 raw）、ID 确定且 envelope 合法。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "app-cpu-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([13; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    /// 三列逐字段：metric=checkin.cpu、Aggregate、uid 实体、三列 Int 哨兵。
    #[test]
    fn app_cpu_three_columns_field_by_field() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,cpu,1001,2002,3003\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 2, "vers + cpu 一条");
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.cpu")
            .expect("missing checkin.cpu");
        assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(rec.order_key.entity_key.0, "uid|10007|0");
        assert_eq!(rec.values.len(), 3);
        assert_eq!(
            rec.values.get("user_time_ms"),
            Some(&RecordValue::Int(1001)),
            "列 0 = user_time_ms"
        );
        assert_eq!(
            rec.values.get("system_time_ms"),
            Some(&RecordValue::Int(2002)),
            "列 1 = system_time_ms"
        );
        assert_eq!(
            rec.values.get("power_ma_ms"),
            Some(&RecordValue::Int(3003)),
            "列 2 = power_ma_ms（原样入值，不做 mAh 派生）"
        );
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "UnknownRecordType"), 0);
    }

    /// 完全相同两行都保留（position=Some(line_no) 入身份）。
    #[test]
    fn app_cpu_identical_duplicate_lines_both_kept() {
        let line = "9,10007,l,cpu,1000,500,0";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,21,0,X,Y\n{line}\n{line}\n"),
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 3, "vers + 2 条 cpu 都必须保留");
        assert_eq!(out.stats.duplicates, 0, "相同行不得被值身份去重");
        let cpus: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.cpu")
            .collect();
        assert_eq!(cpus.len(), 2);
        assert_ne!(cpus[0].id, cpus[1].id, "行位置入身份 → 两行 ID 不同");
        assert_eq!(out.stats.per_type.get("cpu").unwrap().records, 2);
    }

    /// 短行：已给字段保留、缺失列 Missing + MissingColumns，不补 0。
    #[test]
    fn app_cpu_missing_column_not_padded_with_zero() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,cpu,300,150\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.cpu")
            .expect("cpu 记录");
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        assert_eq!(rec.values.get("user_time_ms"), Some(&RecordValue::Int(300)));
        assert_eq!(
            rec.values.get("system_time_ms"),
            Some(&RecordValue::Int(150))
        );
        assert_eq!(
            rec.values.get("power_ma_ms"),
            Some(&RecordValue::Missing),
            "缺失列保持缺失"
        );
        assert!(
            !rec.values.values().any(|v| *v == RecordValue::Int(0)),
            "不得补 0"
        );
    }

    /// 额外列：只 ExtraColumnsIgnored 不入值（第 4 列起）。
    #[test]
    fn app_cpu_extra_columns_ignored_not_stored() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,cpu,700,4,99,1234\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.cpu")
            .expect("cpu 记录");
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(rec.values.len(), 3, "额外列不得入值");
        assert!(!rec.values.values().any(|v| *v == RecordValue::Int(1234)));
        assert_eq!(
            rec.values.get("power_ma_ms"),
            Some(&RecordValue::Int(99)),
            "第 3 列仍消费"
        );
    }

    /// 非数值词素：Str 原样保留 + NonNumericField，不静默补值。
    #[test]
    fn app_cpu_non_numeric_preserved_as_str_with_notice() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,10007,l,cpu,900,oops,7\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.cpu")
            .expect("cpu 记录");
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
        assert_eq!(
            rec.values.get("system_time_ms"),
            Some(&RecordValue::Str("oops".to_string()))
        );
        assert_eq!(rec.values.get("user_time_ms"), Some(&RecordValue::Int(900)));
        assert_eq!(rec.values.get("power_ma_ms"), Some(&RecordValue::Int(7)));
    }

    /// raw 不设版本门：无 vers 与 v35 均按同一布局产 raw（v35 标签出现不等于
    /// v22+ 语义已支持，records/v1 版本门在投影层）。
    #[test]
    fn app_cpu_raw_ungated_no_vers_and_v35() {
        for text in [
            "9,10007,l,cpu,200,1,0\n",
            "9,0,i,vers,35,0,X,Y\n9,10007,l,cpu,200,1,0\n",
        ] {
            let out = parse_checkin_text(text, &ctx(&sid()));
            let rec = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == "checkin.cpu");
            assert!(rec.is_some(), "无版本门：{text:?} 必须产 checkin.cpu raw");
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        }
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn app_cpu_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,21,0,X,Y\n\
                    9,10007,l,cpu,50,1,0\n\
                    9,10008,l,cpu,25,2,3\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("app-cpu-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }

    // ── awl（P67，M3 首切；共享累加族 builder，2 列）──

    /// 两列逐字段：metric=checkin.awl、Aggregate、uid 实体、Int 哨兵。
    #[test]
    fn app_awl_two_columns_field_by_field() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,awl,1001,2002\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.awl")
            .expect("missing checkin.awl");
        assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(rec.order_key.entity_key.0, "uid|10007|0");
        assert_eq!(rec.values.len(), 2);
        assert_eq!(
            rec.values.get("total_time_msec"),
            Some(&RecordValue::Int(1001))
        );
        assert_eq!(
            rec.values.get("bg_time_msec"),
            Some(&RecordValue::Int(2002))
        );
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "UnknownRecordType"), 0);
    }

    /// 完全相同两行都保留（position=Some(line_no) 入身份）。
    #[test]
    fn app_awl_identical_duplicate_lines_both_kept() {
        let line = "9,10007,l,awl,1000,500";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,35,0,X,Y\n{line}\n{line}\n"),
            &ctx(&sid()),
        );
        let awls: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.awl")
            .collect();
        assert_eq!(awls.len(), 2);
        assert_ne!(awls[0].id, awls[1].id);
        assert_eq!(out.stats.per_type.get("awl").unwrap().records, 2);
    }

    /// 短行：已给字段保留、缺失列 Missing + MissingColumns，不补 0。
    #[test]
    fn app_awl_missing_column_not_padded_with_zero() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,awl,300\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.awl")
            .expect("missing checkin.awl");
        assert_eq!(
            rec.values.get("total_time_msec"),
            Some(&RecordValue::Int(300))
        );
        assert_eq!(rec.values.get("bg_time_msec"), Some(&RecordValue::Missing));
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
    }

    /// 额外列忽略不入值（第 3 列起）。
    #[test]
    fn app_awl_extra_columns_ignored_not_stored() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,awl,10,20,99\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.awl")
            .expect("missing checkin.awl");
        assert_eq!(rec.values.len(), 2);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
    }

    /// 非数值 Str 保真 + NonNumericField notice。
    #[test]
    fn app_awl_non_numeric_preserved_as_str_with_notice() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,awl,abc,30\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.awl")
            .expect("missing checkin.awl");
        assert_eq!(
            rec.values.get("total_time_msec"),
            Some(&RecordValue::Str("abc".to_string()))
        );
        assert_eq!(rec.values.get("bg_time_msec"), Some(&RecordValue::Int(30)));
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
    }

    /// raw 不设版本门：无 vers 与 v35 均产 raw（投影门在投影层）。
    #[test]
    fn app_awl_raw_ungated_no_vers_and_v35() {
        for text in [
            "9,10007,l,awl,200,1\n",
            "9,0,i,vers,35,0,X,Y\n9,10007,l,awl,200,1\n",
        ] {
            let out = parse_checkin_text(text, &ctx(&sid()));
            assert!(out
                .records
                .iter()
                .any(|r| r.order_key.metric_name == "checkin.awl"));
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        }
    }

    // ── ctf/gcf（P68，M3 次切；变长双簇/频率表）──

    /// ctf type A 双簇逐字段：前 N total 后 N screenOff，0-based 索引键。
    #[test]
    fn ctf_type_a_dual_cluster_field_by_field() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,ctf,A,2,100,200,10,20\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ctf")
            .expect("missing checkin.ctf");
        assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(rec.order_key.entity_key.0, "uid|10007|0");
        assert_eq!(rec.values.get("type"), Some(&RecordValue::Str("A".into())));
        assert_eq!(rec.values.get("freq_count"), Some(&RecordValue::Int(2)));
        assert_eq!(
            rec.values.get("total_time_msec_0"),
            Some(&RecordValue::Int(100))
        );
        assert_eq!(
            rec.values.get("total_time_msec_1"),
            Some(&RecordValue::Int(200))
        );
        assert_eq!(
            rec.values.get("screen_off_time_msec_0"),
            Some(&RecordValue::Int(10))
        );
        assert_eq!(
            rec.values.get("screen_off_time_msec_1"),
            Some(&RecordValue::Int(20))
        );
        assert_eq!(rec.values.len(), 6);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
    }

    /// procState 行（T/B 等）raw 原样保留（投影只消费 A，raw 不门控 type）。
    #[test]
    fn ctf_proc_state_rows_preserved_as_str() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,ctf,T,1,5,1\n\
             9,10007,l,ctf,B,1,7,2\n",
            &ctx(&sid()),
        );
        let ctfs: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.ctf")
            .collect();
        assert_eq!(ctfs.len(), 2);
        assert_eq!(
            ctfs[0].values.get("type"),
            Some(&RecordValue::Str("T".into()))
        );
        assert_eq!(
            ctfs[1].values.get("type"),
            Some(&RecordValue::Str("B".into()))
        );
        assert_eq!(
            ctfs[1].values.get("total_time_msec_0"),
            Some(&RecordValue::Int(7))
        );
    }

    /// 短行：MissingColumns＋缺失索引键 Missing 不补 0。
    #[test]
    fn ctf_short_row_missing_not_padded() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,ctf,A,2,100,200,10\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ctf")
            .expect("missing checkin.ctf");
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        assert_eq!(
            rec.values.get("screen_off_time_msec_1"),
            Some(&RecordValue::Missing)
        );
        assert_eq!(
            rec.values.get("total_time_msec_0"),
            Some(&RecordValue::Int(100))
        );
        assert_eq!(rec.values.len(), 6, "缺失索引键显式 Missing 占位");
    }

    /// 长行：ExtraColumnsIgnored 只消费 2N 值列，多余不入值。
    #[test]
    fn ctf_extra_columns_ignored() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,ctf,A,1,100,10,99\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ctf")
            .expect("missing checkin.ctf");
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(rec.values.len(), 4);
        assert!(!rec.values.contains_key("total_time_msec_1"));
    }

    /// 值列非数值：Str＋NonNumericField（parse_field 先例）。
    #[test]
    fn ctf_non_numeric_value_str_with_notice() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,ctf,A,1,abc,10\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ctf")
            .expect("missing checkin.ctf");
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
        assert_eq!(
            rec.values.get("total_time_msec_0"),
            Some(&RecordValue::Str("abc".into()))
        );
        assert_eq!(
            rec.values.get("screen_off_time_msec_0"),
            Some(&RecordValue::Int(10))
        );
    }

    /// freqCount 无效（非数值/负数/Float/缺失/空 payload）→ MalformedLine，
    /// 仅留 type/freq_count，不产值键（双簇不可切分保守边界）。
    #[test]
    fn ctf_invalid_freq_count_malformed_no_value_keys() {
        for line in [
            "9,10007,l,ctf,A,abc,1,2",
            "9,10007,l,ctf,A,-1,1,2",
            "9,10007,l,ctf,A,1.5,1,2",
            "9,10007,l,ctf,A",
            "9,10007,l,ctf",
        ] {
            let out = parse_checkin_text(&format!("9,0,i,vers,35,0,X,Y\n{line}\n"), &ctx(&sid()));
            let rec = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == "checkin.ctf")
                .expect("missing checkin.ctf");
            assert_eq!(notice_count(&out, "MalformedLine"), 1, "line={line}");
            assert_eq!(rec.values.len(), 2, "line={line} 仅 type/freq_count");
            assert!(rec.values.contains_key("type"));
            assert!(rec.values.contains_key("freq_count"));
            assert!(!rec.values.contains_key("total_time_msec_0"));
        }
    }

    /// N=0：无值键；多余 token ExtraColumnsIgnored。
    #[test]
    fn ctf_zero_freq_count_no_value_keys() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,ctf,A,0\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ctf")
            .expect("missing checkin.ctf");
        assert_eq!(rec.values.len(), 2);
        assert_eq!(rec.values.get("freq_count"), Some(&RecordValue::Int(0)));
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        let out2 = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,ctf,A,0,\n",
            &ctx(&sid()),
        );
        assert_eq!(notice_count(&out2, "ExtraColumnsIgnored"), 1);
    }

    /// 完全相同两行都保留（position 入身份）。
    #[test]
    fn ctf_identical_duplicate_lines_both_kept() {
        let line = "9,10007,l,ctf,A,1,5,1";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,35,0,X,Y\n{line}\n{line}\n"),
            &ctx(&sid()),
        );
        let ctfs: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.ctf")
            .collect();
        assert_eq!(ctfs.len(), 2);
        assert_ne!(ctfs[0].id, ctfs[1].id);
    }

    /// raw 无版本门：无 vers/vers 21 均产 raw。
    #[test]
    fn ctf_raw_ungated_no_vers_and_v21() {
        for text in [
            "9,10007,l,ctf,A,1,5,1\n",
            "9,0,i,vers,21,21,21\n9,10007,l,ctf,A,1,5,1\n",
        ] {
            let out = parse_checkin_text(text, &ctx(&sid()));
            assert!(out
                .records
                .iter()
                .any(|r| r.order_key.metric_name == "checkin.ctf"));
        }
    }

    /// gcf 频率表逐字段：payload 全量 freq_khz_<i>，uid 0 实体空串。
    #[test]
    fn gcf_freq_table_field_by_field() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,0,l,gcf,300000,600000,1200000\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.gcf")
            .expect("missing checkin.gcf");
        assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(rec.order_key.entity_key.0, "");
        assert_eq!(rec.values.len(), 3);
        assert_eq!(
            rec.values.get("freq_khz_0"),
            Some(&RecordValue::Int(300000))
        );
        assert_eq!(
            rec.values.get("freq_khz_2"),
            Some(&RecordValue::Int(1200000))
        );
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
    }

    /// gcf 非数值/空 token：Str＋NonNumericField 保真。
    #[test]
    fn gcf_non_numeric_and_empty_token_str() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,0,l,gcf,300000,abc\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.gcf")
            .expect("missing checkin.gcf");
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
        assert_eq!(
            rec.values.get("freq_khz_1"),
            Some(&RecordValue::Str("abc".into()))
        );
        let out2 = parse_checkin_text("9,0,l,gcf,\n", &ctx(&sid()));
        let rec2 = out2
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.gcf")
            .expect("missing checkin.gcf");
        assert_eq!(
            rec2.values.get("freq_khz_0"),
            Some(&RecordValue::Str("".into()))
        );
    }

    /// gcf 重复行都保留＋raw 无版本门。
    #[test]
    fn gcf_duplicate_lines_and_ungated() {
        let line = "9,0,l,gcf,300000,600000";
        let out = parse_checkin_text(&format!("{line}\n{line}\n"), &ctx(&sid()));
        let gcfs: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.gcf")
            .collect();
        assert_eq!(gcfs.len(), 2);
        assert_ne!(gcfs[0].id, gcfs[1].id);
        let out2 = parse_checkin_text("9,0,i,vers,21,21,21\n9,0,l,gcf,300000\n", &ctx(&sid()));
        assert!(out2
            .records
            .iter()
            .any(|r| r.order_key.metric_name == "checkin.gcf"));
    }

    /// jbc 逐字段（P69）：name 剥引号原样 Str＋K=12 计数键 stop_reason_count_<i>；
    /// entity=行 uid；无 Missing/Extra/Malformed notice（变长全保留）。
    #[test]
    fn jbc_name_and_counts_field_by_field() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,jbc,\"com.example.app/.JobA\",9,0,0,1,0,0,0,0,0,0,0,0\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.jbc")
            .expect("missing checkin.jbc");
        assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(rec.order_key.entity_key.0, "uid|10007|0");
        assert_eq!(
            rec.values.get("name"),
            Some(&RecordValue::Str("com.example.app/.JobA".into()))
        );
        assert_eq!(
            rec.values.get("stop_reason_count_0"),
            Some(&RecordValue::Int(9))
        );
        assert_eq!(
            rec.values.get("stop_reason_count_3"),
            Some(&RecordValue::Int(1))
        );
        assert_eq!(
            rec.values.get("stop_reason_count_11"),
            Some(&RecordValue::Int(0))
        );
        assert_eq!(rec.values.len(), 13);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
    }

    /// K 跨版变长全保留（12=11/13=12/14=14/17DP=16 观测）：无期望列数→
    /// 任意 K 均全量产键，无 Missing/Extra notice。
    #[test]
    fn jbc_variable_k_full_preservation() {
        for k in [11usize, 12, 14, 16] {
            let counts = vec!["1"; k].join(",");
            let text = format!("9,0,i,vers,35,0,X,Y\n9,10007,l,jbc,\"j\",{counts}\n");
            let out = parse_checkin_text(&text, &ctx(&sid()));
            let rec = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == "checkin.jbc")
                .expect("missing checkin.jbc");
            assert_eq!(rec.values.len(), k + 1);
            assert_eq!(
                rec.values.get(&format!("stop_reason_count_{}", k - 1)),
                Some(&RecordValue::Int(1))
            );
            assert_eq!(notice_count(&out, "MissingColumns"), 0);
            assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        }
    }

    /// 仅 name 无计数列→仅 name 键（wire 保真）；name 缺失/空 token→
    /// MalformedLine 不产记录。
    #[test]
    fn jbc_name_only_and_missing_name_malformed() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,jbc,\"com.example.app/.JobE\"\n\
             9,10007,l,jbc\n\
             9,10007,l,jbc,\n",
            &ctx(&sid()),
        );
        let jbcs: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.jbc")
            .collect();
        assert_eq!(jbcs.len(), 1);
        assert_eq!(jbcs[0].values.len(), 1);
        assert_eq!(
            jbcs[0].values.get("name"),
            Some(&RecordValue::Str("com.example.app/.JobE".into()))
        );
        assert_eq!(notice_count(&out, "MalformedLine"), 2);
    }

    /// 非数值/空 token→Str＋NonNumericField；float→Float＋FloatFieldTolerated；
    /// 键存在性保留（投影守卫按键集判定）。
    #[test]
    fn jbc_non_numeric_and_empty_token_str() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,jbc,\"j\",x,1.9,,3\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.jbc")
            .expect("missing checkin.jbc");
        assert_eq!(
            rec.values.get("stop_reason_count_0"),
            Some(&RecordValue::Str("x".into()))
        );
        assert_eq!(
            rec.values.get("stop_reason_count_1"),
            Some(&RecordValue::Float(1.9))
        );
        assert_eq!(
            rec.values.get("stop_reason_count_2"),
            Some(&RecordValue::Str("".into()))
        );
        assert_eq!(
            rec.values.get("stop_reason_count_3"),
            Some(&RecordValue::Int(3))
        );
        assert_eq!(notice_count(&out, "NonNumericField"), 2);
        assert_eq!(notice_count(&out, "FloatFieldTolerated"), 1);
    }

    /// 命名空间形 job 名（@class ns@pkg/svc）原样保留不 scrub（D2：email 正则
    /// 误匹配会损坏标识符）；含引号转义/逗号的名由 split_fields 保真。
    #[test]
    fn jbc_namespace_name_no_scrub() {
        let out = parse_checkin_text(
            "9,0,i,vers,36,0,X,Y\n\
             9,10007,l,jbc,\"@class com.example.ns@com.example.app/.JobNs\",0,1\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.jbc")
            .expect("missing checkin.jbc");
        assert_eq!(
            rec.values.get("name"),
            Some(&RecordValue::Str(
                "@class com.example.ns@com.example.app/.JobNs".into()
            ))
        );
    }

    /// 完全相同重复行保留（position=Some(line_no)）；raw 无版本门（无 vers/v21）。
    #[test]
    fn jbc_duplicate_lines_and_ungated() {
        let line = "9,10007,l,jbc,\"j\",1,0";
        let out = parse_checkin_text(&format!("{line}\n{line}\n"), &ctx(&sid()));
        let jbcs: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.jbc")
            .collect();
        assert_eq!(jbcs.len(), 2);
        assert_ne!(jbcs[0].id, jbcs[1].id);
        let out2 = parse_checkin_text("9,0,i,vers,21,21,21\n9,10007,l,jbc,\"j\",1\n", &ctx(&sid()));
        assert!(out2
            .records
            .iter()
            .any(|r| r.order_key.metric_name == "checkin.jbc"));
    }

    /// fgs 固定 2 列（P69）：total_time_msec/count Int；短行 Missing＋
    /// MissingColumns；长行 ExtraColumnsIgnored；非数值 Str＋notice。
    #[test]
    fn fgs_two_columns_and_boundaries() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,10007,l,fgs,67550062,3\n\
             9,10007,l,fgs,50\n\
             9,10007,l,fgs,10,1,99\n\
             9,10007,l,fgs,abc,1\n",
            &ctx(&sid()),
        );
        let fgss: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.fgs")
            .collect();
        assert_eq!(fgss.len(), 4);
        assert_eq!(fgss[0].order_key.entity_key.0, "uid|10007|0");
        assert_eq!(
            fgss[0].values.get("total_time_msec"),
            Some(&RecordValue::Int(67550062))
        );
        assert_eq!(fgss[0].values.get("count"), Some(&RecordValue::Int(3)));
        assert_eq!(fgss[1].values.get("count"), Some(&RecordValue::Missing));
        assert_eq!(fgss[2].values.len(), 2);
        assert_eq!(
            fgss[3].values.get("total_time_msec"),
            Some(&RecordValue::Str("abc".into()))
        );
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
    }

    /// fgs 重复行保留＋raw 无版本门。
    #[test]
    fn fgs_duplicate_and_ungated() {
        let line = "9,10007,l,fgs,100,2";
        let out = parse_checkin_text(&format!("{line}\n{line}\n"), &ctx(&sid()));
        let fgss: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.fgs")
            .collect();
        assert_eq!(fgss.len(), 2);
        assert_ne!(fgss[0].id, fgss[1].id);
        let out2 = parse_checkin_text("9,0,i,vers,21,21,21\n9,10007,l,fgs,100,2\n", &ctx(&sid()));
        assert!(out2
            .records
            .iter()
            .any(|r| r.order_key.metric_name == "checkin.fgs"));
    }

    /// wmct 固定 2 列（P69）：uid 0→entity 空串（system 级）；短行 Missing＋
    /// MissingColumns；长行 ExtraColumnsIgnored；0 值保留；重复行保留＋无版本门。
    #[test]
    fn wmct_two_columns_uid0_entity_empty() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,0,X,Y\n\
             9,0,l,wmct,0,0\n\
             9,0,l,wmct,5514947\n\
             9,0,l,wmct,76593,2,99\n",
            &ctx(&sid()),
        );
        let wmcts: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.wmct")
            .collect();
        assert_eq!(wmcts.len(), 3);
        assert_eq!(wmcts[0].order_key.entity_key.0, "");
        assert_eq!(
            wmcts[0].values.get("total_time_msec"),
            Some(&RecordValue::Int(0))
        );
        assert_eq!(wmcts[0].values.get("count"), Some(&RecordValue::Int(0)));
        assert_eq!(wmcts[1].values.get("count"), Some(&RecordValue::Missing));
        assert_eq!(wmcts[2].values.len(), 2);
        assert_eq!(notice_count(&out, "MissingColumns"), 1);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        let line = "9,0,l,wmct,100,2";
        let out2 = parse_checkin_text(&format!("{line}\n{line}\n"), &ctx(&sid()));
        let dup: Vec<_> = out2
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.wmct")
            .collect();
        assert_eq!(dup.len(), 2);
        assert_ne!(dup[0].id, dup[1].id);
    }
}

#[cfg(test)]
mod system_time_count_pairs {
    //! system time/count 六对 12 标签（sgt/sgc/wsgt/wsgc/bst/bsc/dct/dcc/wst/
    //! wsc/wsst/wssc）raw 解析登记测试（P6-M）：等级列逐字段哨兵（列数
    //! 5/5/4/17/8/13）、短行 MalformedLine、长行 ExtraColumnsIgnored 只消费
    //! 前 expected 列、非数值 Str、raw 不设版本门（无 vers/v35 均产 raw）、
    //! 同值重复行去重/不同值同侧行都保留、ID 确定且 envelope 合法。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "system-time-count-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([14; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    /// 12 标签逐字段：metric=checkin.<tag>、Aggregate、等级名键、列位 i =
    /// 等级 i，各对列数 5/5/4/17/8/13。
    #[test]
    fn time_count_twelve_tags_field_by_field() {
        // (tag, 列数, 首列哨兵)；哨兵按列 +1 递增，验证列位=等级序。
        let cases: [(&str, usize, i64); 12] = [
            ("sgt", 5, 1100),
            ("sgc", 5, 1200),
            ("wsgt", 5, 1300),
            ("wsgc", 5, 1400),
            ("bst", 4, 1500),
            ("bsc", 4, 1600),
            ("dct", 17, 1700),
            ("dcc", 17, 1800),
            ("wst", 8, 1900),
            ("wsc", 8, 2000),
            ("wsst", 13, 2100),
            ("wssc", 13, 2200),
        ];
        let mut text = String::from("9,0,i,vers,21,0,X,Y\n");
        for (tag, n, base) in cases {
            let fields: Vec<String> = (0..n).map(|i| (base + i as i64).to_string()).collect();
            text.push_str(&format!("9,0,l,{tag},{}\n", fields.join(",")));
        }
        let out = parse_checkin_text(&text, &ctx(&sid()));
        assert_eq!(out.stats.records, 13, "vers + 12 标签各一条");
        for (tag, n, base) in cases {
            let rec = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == format!("checkin.{tag}"))
                .unwrap_or_else(|| panic!("missing checkin.{tag}"));
            assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
            assert_eq!(
                rec.order_key.entity_key.0, "",
                "uid=0 system 行 entity 恒空串"
            );
            let levels = time_count_levels(tag).unwrap();
            assert_eq!(rec.values.len(), n, "{tag} 值键数 = 列数");
            for (i, level) in levels.iter().enumerate() {
                assert_eq!(
                    rec.values.get(*level),
                    Some(&RecordValue::Int(base + i as i64)),
                    "{tag} 列 {i} = 等级 {level}"
                );
            }
        }
        assert_eq!(notice_count(&out, "UnknownRecordType"), 0);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
    }

    /// 短行（< 期望列）→ MalformedLine 跳过，不产 raw。
    #[test]
    fn time_count_short_row_malformed_no_raw() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,sgt,1,2,3,4\n",
            &ctx(&sid()),
        );
        assert_eq!(notice_count(&out, "MalformedLine"), 1);
        assert!(
            out.records
                .iter()
                .all(|r| r.order_key.metric_name != "checkin.sgt"),
            "sgt 短行不得产 raw"
        );
    }

    /// 长行（> 期望列）→ ExtraColumnsIgnored，只消费前 expected 列。
    #[test]
    fn time_count_extra_columns_ignored_not_stored() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,bst,10,20,30,40,99\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bst")
            .expect("bst 记录");
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(rec.values.len(), 4, "额外列不得入值");
        assert!(!rec.values.values().any(|v| *v == RecordValue::Int(99)));
    }

    /// 非数值词素：Str 原样保留 + NonNumericField。
    #[test]
    fn time_count_non_numeric_preserved_as_str_with_notice() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,wst,1,2,oops,4,5,6,7,8\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.wst")
            .expect("wst 记录");
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
        assert_eq!(
            rec.values.get("on_no_networks"),
            Some(&RecordValue::Str("oops".to_string()))
        );
    }

    /// raw 不设版本门：无 vers 与 v35 均按同一等级布局产 raw。
    #[test]
    fn time_count_raw_ungated_no_vers_and_v35() {
        for text in [
            "9,0,l,dct,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17\n",
            "9,0,i,vers,35,0,X,Y\n9,0,l,dct,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17\n",
        ] {
            let out = parse_checkin_text(text, &ctx(&sid()));
            let rec = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == "checkin.dct");
            assert!(rec.is_some(), "无版本门：{text:?} 必须产 checkin.dct raw");
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0);
        }
    }

    /// 同值重复行去重、不同值同侧行都保留（position=None 值身份）。
    #[test]
    fn time_count_duplicate_semantics() {
        let same = "9,0,l,sgt,1,2,3,4,5";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,21,0,X,Y\n{same}\n{same}\n9,0,l,sgt,6,7,8,9,10\n"),
            &ctx(&sid()),
        );
        let sgts: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.sgt")
            .collect();
        assert_eq!(sgts.len(), 2, "同值行去重、不同值行保留");
        assert_eq!(out.stats.duplicates, 1);
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn time_count_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,21,0,X,Y\n\
                    9,0,l,sgt,1,2,3,4,5\n\
                    9,0,l,sgc,6,7,8,9,10\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("system-time-count-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }
}

#[cfg(test)]
mod steps_raw {
    //! csd/dsd 充放电步（旧 BH parseStepData 同一分支）raw 解析登记测试
    //! （P7a-M）：全字段/缺槽位、非数值 Str、? 跳过、未知/空枚举 token、
    //! 额外列、0 槽位 MalformedLine、raw 不设版本门、同值重复行去重、
    //! ID 确定且 envelope 合法。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "steps-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([15; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn find_tag<'a>(out: &'a CheckinParseOutput, tag: &str) -> &'a StandardRecord {
        out.records
            .iter()
            .find(|r| r.order_key.metric_name == format!("checkin.{tag}"))
            .unwrap_or_else(|| panic!("missing checkin.{tag}"))
    }

    /// 全 5 槽位：metric=checkin.<tag>、Aggregate、entity 恒空串（system 级）、
    /// time/level Int、三枚举 wire token 原样 Str。
    #[test]
    fn steps_raw_full_fields() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,csd,65975,40,sd,p-,i+\n\
             9,0,l,dsd,3000,80,s-,p+,i-\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 3, "vers + csd + dsd");
        let csd = find_tag(&out, "csd");
        assert_eq!(csd.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(csd.order_key.entity_key.0, "", "system 级 entity 恒空串");
        assert_eq!(csd.values.len(), 5);
        assert_eq!(csd.values.get("time_msec"), Some(&RecordValue::Int(65975)));
        assert_eq!(csd.values.get("level"), Some(&RecordValue::Int(40)));
        assert_eq!(
            csd.values.get("display_state"),
            Some(&RecordValue::Str("sd".into()))
        );
        assert_eq!(
            csd.values.get("power_save_mode"),
            Some(&RecordValue::Str("p-".into()))
        );
        assert_eq!(
            csd.values.get("idle_mode"),
            Some(&RecordValue::Str("i+".into()))
        );
        let dsd = find_tag(&out, "dsd");
        assert_eq!(dsd.values.len(), 5);
        assert_eq!(dsd.values.get("time_msec"), Some(&RecordValue::Int(3000)));
        assert_eq!(
            dsd.values.get("display_state"),
            Some(&RecordValue::Str("s-".into()))
        );
        assert!(csd.validate().is_ok());
        assert!(dsd.validate().is_ok());
        assert_eq!(notice_count(&out, "NonNumericField"), 0);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
    }

    /// 缺槽位（1/3 槽位）：已给槽位产键、缺失槽位不产键不补 0、无
    /// MissingColumns（BH 变长按位取值，越短越缺，非列数违规）。
    #[test]
    fn steps_raw_missing_slots_not_padded() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,csd,65975\n\
             9,0,l,dsd,3000,80,s+\n",
            &ctx(&sid()),
        );
        let csd = find_tag(&out, "csd");
        assert_eq!(csd.values.len(), 1, "1 槽位只产 time_msec");
        assert_eq!(csd.values.get("time_msec"), Some(&RecordValue::Int(65975)));
        assert!(!csd.values.contains_key("level"));
        assert!(!csd.values.contains_key("display_state"));
        let dsd = find_tag(&out, "dsd");
        assert_eq!(dsd.values.len(), 3, "3 槽位产 time/level/display_state");
        assert_eq!(dsd.values.get("level"), Some(&RecordValue::Int(80)));
        assert!(!dsd.values.contains_key("power_save_mode"));
        assert!(!dsd.values.contains_key("idle_mode"));
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
    }

    /// time/level 非数值：Str 原样保留 + NonNumericField，raw 保留
    /// （BH 整行 error 语义在投影层跳过该 step，raw 层不丢数据）。
    #[test]
    fn steps_raw_non_numeric_time_level_preserved_as_str() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,csd,oops,40,sd,p-,i+\n\
             9,0,l,dsd,3000,NaN,s-,p+,i-\n",
            &ctx(&sid()),
        );
        let csd = find_tag(&out, "csd");
        assert_eq!(
            csd.values.get("time_msec"),
            Some(&RecordValue::Str("oops".into()))
        );
        let dsd = find_tag(&out, "dsd");
        assert_eq!(
            dsd.values.get("level"),
            Some(&RecordValue::Str("NaN".into())),
            "非有限词素按非数值 Str 保留"
        );
        assert_eq!(notice_count(&out, "NonNumericField"), 2);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
    }

    /// `?` 在 level（槽位 1）/ display_state（槽位 2）→ 整行 MalformedLine
    /// 不产 raw；在 power_save_mode（槽位 3）/ idle_mode（槽位 4）→ 未知
    /// token 原样 Str + notice，行保留（BH warning 语义）。
    #[test]
    fn steps_raw_question_mark_slot_dependent() {
        for line in ["9,0,l,csd,100,?,sd,p-,i+", "9,0,l,csd,100,40,?,p-,i+"] {
            let out = parse_checkin_text(&format!("9,0,i,vers,21,0,X,Y\n{line}\n"), &ctx(&sid()));
            assert_eq!(notice_count(&out, "MalformedLine"), 1, "{line}");
            assert!(
                out.records
                    .iter()
                    .all(|r| r.order_key.metric_name != "checkin.csd"),
                "{line} 不得产 raw"
            );
            assert_eq!(out.stats.per_type.get("csd").unwrap().skipped, 1);
        }
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,csd,100,40,sd,?,i+\n\
             9,0,l,dsd,200,50,s-,p+,?\n",
            &ctx(&sid()),
        );
        let csd = find_tag(&out, "csd");
        assert_eq!(
            csd.values.get("power_save_mode"),
            Some(&RecordValue::Str("?".into()))
        );
        let dsd = find_tag(&out, "dsd");
        assert_eq!(
            dsd.values.get("idle_mode"),
            Some(&RecordValue::Str("?".into()))
        );
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
        assert_eq!(notice_count(&out, "NonNumericField"), 2);
    }

    /// 未知枚举 token 原样 Str + NonNumericField notice；空枚举 token 不产
    /// 键、无 notice（BH 空串取默认枚举）。
    #[test]
    fn steps_raw_unknown_and_empty_enum_tokens() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,csd,65975,40,bogus,p-,ix\n\
             9,0,l,dsd,3000,80,,p+,i-\n",
            &ctx(&sid()),
        );
        let csd = find_tag(&out, "csd");
        assert_eq!(
            csd.values.get("display_state"),
            Some(&RecordValue::Str("bogus".into()))
        );
        assert_eq!(
            csd.values.get("idle_mode"),
            Some(&RecordValue::Str("ix".into()))
        );
        let dsd = find_tag(&out, "dsd");
        assert!(!dsd.values.contains_key("display_state"), "空 token 不产键");
        assert_eq!(
            dsd.values.get("power_save_mode"),
            Some(&RecordValue::Str("p+".into()))
        );
        assert_eq!(dsd.values.len(), 4);
        assert_eq!(notice_count(&out, "NonNumericField"), 2);
    }

    /// >5 槽位：ExtraColumnsIgnored 只消费前 5，多余词素不入值。
    #[test]
    fn steps_raw_extra_columns_ignored() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,csd,65975,40,sd,p-,i+,99,junk\n",
            &ctx(&sid()),
        );
        let csd = find_tag(&out, "csd");
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
        assert_eq!(csd.values.len(), 5, "额外槽位不得入值");
        assert!(!csd.values.values().any(|v| *v == RecordValue::Int(99)));
        assert!(!csd
            .values
            .values()
            .any(|v| *v == RecordValue::Str("junk".into())));
    }

    /// 0 槽位行（`9,0,l,csd` 后无值）→ MalformedLine 不产 raw（BH append
    /// 全默认 step，登记差异）。
    #[test]
    fn steps_raw_zero_fields_malformed() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,0,X,Y\n\
             9,0,l,csd\n\
             9,0,l,dsd\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 1, "只留 vers 记录");
        assert_eq!(notice_count(&out, "MalformedLine"), 2);
        assert_eq!(out.stats.per_type.get("csd").unwrap().skipped, 1);
        assert_eq!(out.stats.per_type.get("dsd").unwrap().skipped, 1);
    }

    /// raw 不设版本门：无 vers / v11 / v21 / v22 / v35 均按同一变长槽位
    /// 布局产 raw（版本边界只在 records/v1 投影层）。
    #[test]
    fn steps_raw_ungated_across_version_states() {
        for vers in [None, Some(11), Some(21), Some(22), Some(35)] {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},0,X,Y\n"));
            }
            text.push_str("9,0,l,csd,65975,40,sd,p-,i+\n");
            text.push_str("9,0,l,dsd,3000,80,s-,p+,i-\n");
            let out = parse_checkin_text(&text, &ctx(&sid()));
            let csd = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == "checkin.csd")
                .unwrap_or_else(|| panic!("vers={vers:?} csd 应产 raw"));
            assert_eq!(csd.values.len(), 5, "vers={vers:?}");
            assert_eq!(
                out.records
                    .iter()
                    .filter(|r| r.order_key.metric_name == "checkin.dsd")
                    .count(),
                1,
                "vers={vers:?} dsd 应产 raw"
            );
            assert_eq!(notice_count(&out, "RestrictedVersion"), 0, "vers={vers:?}");
        }
    }

    /// 同值重复行按既有值身份去重（position=None）；不同值行各自保留。
    #[test]
    fn steps_raw_duplicate_semantics() {
        let same = "9,0,l,csd,65975,40,sd,p-,i+";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,21,0,X,Y\n{same}\n{same}\n9,0,l,csd,65974,38,s+,p+\n"),
            &ctx(&sid()),
        );
        let csds: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.csd")
            .collect();
        assert_eq!(csds.len(), 2, "同值行去重、不同值行保留");
        assert_eq!(out.stats.duplicates, 1);
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn steps_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,21,0,X,Y\n\
                    9,0,l,csd,65975,40,sd,p-,i+\n\
                    9,0,l,dsd,3000,80,s-,p+,i-\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("steps-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }
}

#[cfg(test)]
mod keyed_raw {
    //! name 键控五类（kwl/wr/wua/sy/jb）raw 解析登记测试（P7b-M）：
    //! 全字段、短行按位、非数值、额外列、引号 name、ScrubPII 向量、raw 不设
    //! 版本门、逐行位置身份（wr 不合并）、system/App entity 归属。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "keyed-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([25; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn find_tag<'a>(out: &'a CheckinParseOutput, tag: &str) -> &'a StandardRecord {
        out.records
            .iter()
            .find(|r| r.order_key.metric_name == format!("checkin.{tag}"))
            .unwrap_or_else(|| panic!("missing checkin.{tag}"))
    }

    /// 五类全字段：metric=checkin.<tag>、Aggregate、name Str、数值 Int/Float
    /// 保真；kwl/wr system 级 entity 空串，wua/sy/jb 取行 uid 归属。
    #[test]
    fn keyed_raw_five_families_full_fields() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,0,i,uid,10001,com.example.app\n\
             9,0,l,kwl,PowerManagerService.WakeLocks,1250,5,30,20\n\
             9,0,l,wr,\"200:qcom,mdm:222:qcom,spm\",760,3\n\
             9,10001,l,wua,*walarm*:com.example.app/ALARM,7\n\
             9,10001,l,sy,com.example.app,100,2,50,1\n\
             9,10001,l,jb,com.example.app/.Job,200,4,80,2\n",
            &ctx(&sid()),
        );
        let kwl = find_tag(&out, "kwl");
        assert_eq!(kwl.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(kwl.order_key.entity_key.0, "");
        assert_eq!(kwl.values.len(), 5);
        assert_eq!(
            kwl.values.get("name"),
            Some(&RecordValue::Str("PowerManagerService.WakeLocks".into()))
        );
        assert_eq!(kwl.values.get("time_msec"), Some(&RecordValue::Int(1250)));
        assert_eq!(kwl.values.get("count"), Some(&RecordValue::Int(5)));
        assert_eq!(
            kwl.values.get("current_duration_msec"),
            Some(&RecordValue::Int(30))
        );
        assert_eq!(
            kwl.values.get("max_duration_msec"),
            Some(&RecordValue::Int(20))
        );
        let wr = find_tag(&out, "wr");
        assert_eq!(wr.order_key.entity_key.0, "", "wr system 级 entity 空串");
        assert_eq!(wr.values.len(), 3);
        assert_eq!(
            wr.values.get("name"),
            Some(&RecordValue::Str("200:qcom,mdm:222:qcom,spm".into())),
            "引号内逗号由 split_fields 保留"
        );
        assert_eq!(wr.values.get("time_msec"), Some(&RecordValue::Int(760)));
        for (tag, entity, want_name) in [
            ("wua", "uid|10001|0", "*walarm*:com.example.app/ALARM"),
            ("sy", "uid|10001|0", "com.example.app"),
            ("jb", "uid|10001|0", "com.example.app/.Job"),
        ] {
            let rec = find_tag(&out, tag);
            assert_eq!(rec.order_key.entity_key.0, entity, "{tag} uid 归属");
            assert_eq!(
                rec.values.get("name"),
                Some(&RecordValue::Str(want_name.into())),
                "{tag} name（App 三类已 scrub，无 PII 原样）"
            );
        }
        assert_eq!(find_tag(&out, "wua").values.len(), 2);
        assert_eq!(find_tag(&out, "sy").values.len(), 5);
        assert_eq!(find_tag(&out, "jb").values.len(), 5);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "NonNumericField"), 0);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
        for tag in ["kwl", "wr", "wua", "sy", "jb"] {
            assert!(find_tag(&out, tag).validate().is_ok());
        }
    }

    /// 短行按位：已给槽位产键、缺失槽位不产键不补 0、无 MissingColumns。
    #[test]
    fn keyed_raw_short_lines_not_padded() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,0,l,kwl,only_name\n\
             9,0,l,wr,name_only,760\n\
             9,10001,l,wua,name_only\n\
             9,10001,l,sy,name_only,100\n\
             9,10001,l,jb,name_only,200,4\n",
            &ctx(&sid()),
        );
        assert_eq!(find_tag(&out, "kwl").values.len(), 1);
        assert!(!find_tag(&out, "kwl").values.contains_key("time_msec"));
        assert_eq!(find_tag(&out, "wr").values.len(), 2);
        assert!(!find_tag(&out, "wr").values.contains_key("count"));
        assert_eq!(find_tag(&out, "wua").values.len(), 1);
        assert!(!find_tag(&out, "wua").values.contains_key("count"));
        assert_eq!(find_tag(&out, "sy").values.len(), 2);
        assert!(!find_tag(&out, "sy").values.contains_key("count"));
        assert_eq!(find_tag(&out, "jb").values.len(), 3);
        assert!(!find_tag(&out, "jb")
            .values
            .contains_key("background_time_msec"));
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
    }

    /// 非数值槽位：Str 原样保留 + NonNumericField（raw 层不丢数据），
    /// 其余槽位照常解析；>期望列 ExtraColumnsIgnored 只消费前 expected。
    #[test]
    fn keyed_raw_non_numeric_and_extra_columns() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,0,l,kwl,foo,oops,2,10,20,99,extra\n\
             9,0,l,wr,bar,not_a_number,3\n\
             9,10001,l,wua,alarm,nope,5\n\
             9,10001,l,sy,sync,100,2,50,1,tail\n",
            &ctx(&sid()),
        );
        assert_eq!(
            find_tag(&out, "kwl").values.get("time_msec"),
            Some(&RecordValue::Str("oops".into()))
        );
        assert_eq!(
            find_tag(&out, "wr").values.get("time_msec"),
            Some(&RecordValue::Str("not_a_number".into()))
        );
        assert_eq!(
            find_tag(&out, "wua").values.get("count"),
            Some(&RecordValue::Str("nope".into()))
        );
        assert_eq!(find_tag(&out, "kwl").values.len(), 5, "第 6 列起忽略");
        assert_eq!(find_tag(&out, "wua").values.len(), 2, "第 3 列忽略");
        assert!(!find_tag(&out, "sy")
            .values
            .values()
            .any(|v| *v == RecordValue::Str("tail".into())));
        assert_eq!(notice_count(&out, "NonNumericField"), 3);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 3);
    }

    /// ScrubPII 复刻：Go 行为向量（frozen checkin-parse-compat 实测名称）。
    #[test]
    fn keyed_raw_scrub_pii_go_vectors() {
        let cases = [
            ("a/b@c.d", "a/XXX@c.d"),
            ("*sync*/x/y", "*sync*/x/XXX"),
            ("plain.name", "plain.name"),
            ("x/y/z@a.b", "x/y/XXX@a.b"),
            ("hello abc@x.y", "XXX@x.y"),
            ("a@b@c.d", "XXX@c.d"),
            ("*sync*/com.a/com.b/Mr. Noogler", "*sync*/com.a/com.b/XXX"),
            ("noat.example.com", "noat.example.com"),
            ("*sync*/a/", "*sync*/a/"),
            ("*sync*/a/b/c@d.e", "*sync*/a/b/XXX@d.e"),
        ];
        for (input, want) in cases {
            assert_eq!(scrub_pii(input), want, "ScrubPII({input:?})");
        }
    }

    #[test]
    fn job_scrub_preserves_workmanager_tags_and_redacts_emails() {
        let tag = "#DailyWorker#@com.android.providers.media.module/com.example.DailyWorker";
        assert_eq!(scrub_job_name(tag), tag);
        assert_eq!(scrub_job_name("person@example.com"), "XXX@example.com");
        assert_eq!(scrub_job_name(" #bad tag#@example.com "), "XXX@example.com");
    }

    /// App 三类 raw name 为 ScrubPII 后值（与 pb 对齐）；kwl/wr 不 scrub。
    #[test]
    fn keyed_raw_app_names_scrubbed_kwl_wr_not() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,0,l,kwl,a/b@c.d,1,1\n\
             9,0,l,wr,a/b@c.d,1,1\n\
             9,10001,l,wua,a/b@c.d,1\n\
             9,10001,l,sy,*sync*/a/b,1,1\n\
             9,10001,l,jb,*sync*/j/k,1,1\n",
            &ctx(&sid()),
        );
        assert_eq!(
            find_tag(&out, "kwl").values.get("name"),
            Some(&RecordValue::Str("a/b@c.d".into()))
        );
        assert_eq!(
            find_tag(&out, "wr").values.get("name"),
            Some(&RecordValue::Str("a/b@c.d".into()))
        );
        assert_eq!(
            find_tag(&out, "wua").values.get("name"),
            Some(&RecordValue::Str("a/XXX@c.d".into()))
        );
        assert_eq!(
            find_tag(&out, "sy").values.get("name"),
            Some(&RecordValue::Str("*sync*/a/XXX".into()))
        );
        assert_eq!(
            find_tag(&out, "jb").values.get("name"),
            Some(&RecordValue::Str("*sync*/j/XXX".into()))
        );
    }

    /// raw 不设版本门：无 vers / v11 / v21 / v22 / v35 均产 raw（版本边界
    /// 只在 records/v1 投影层）。
    #[test]
    fn keyed_raw_ungated_across_version_states() {
        for vers in [None, Some(11), Some(21), Some(22), Some(35)] {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},{v},{v}\n"));
            }
            text.push_str("9,0,l,kwl,foo,1,1,1,1\n");
            text.push_str("9,0,l,wr,bar,1,1\n");
            text.push_str("9,10001,l,wua,alarm,1\n");
            text.push_str("9,10001,l,sy,sync,1,1,1,1\n");
            text.push_str("9,10001,l,jb,job,1,1,1,1\n");
            let out = parse_checkin_text(&text, &ctx(&sid()));
            for tag in ["kwl", "wr", "wua", "sy", "jb"] {
                find_tag(&out, tag);
            }
        }
    }

    /// 逐行位置身份：完全相同的 wr 行两次出现保留两条 raw（BH 每行
    /// append、不合并；position=Some(line_no) 使值身份去重不吞行）。
    #[test]
    fn keyed_raw_wr_duplicate_lines_kept() {
        let same = "9,0,l,wr,\"200:qcom,mdm\",760,3";
        let out = parse_checkin_text(
            &format!("9,0,i,vers,21,21,21\n{same}\n{same}\n"),
            &ctx(&sid()),
        );
        let wrs: Vec<_> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.wr")
            .collect();
        assert_eq!(wrs.len(), 2, "wr 同值两行均保留");
        assert_eq!(out.stats.duplicates, 0);
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn keyed_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,21,21,21\n\
                    9,0,l,kwl,foo,1,1,1,1\n\
                    9,0,l,wr,bar,1,1\n\
                    9,10001,l,wua,alarm,1\n\
                    9,10001,l,sy,sync,1,1,1,1\n\
                    9,10001,l,jb,job,1,1,1,1\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("keyed-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }
}

#[cfg(test)]
mod network_raw {
    //! nt/gn 网络流量两类 raw 解析登记测试（P7c-M）：22/10 槽位全字段、
    //! nt 槽位 8 usec→msec 换算（f32 除法）、短行按位不补值、非数值
    //! Str+notice、额外列只消费前 expected、gn 单例 notice、raw 不设版本门。
    use super::*;
    use bh_record::Envelope;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "network-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([26; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn tag_records<'a>(out: &'a CheckinParseOutput, tag: &str) -> Vec<&'a StandardRecord> {
        out.records
            .iter()
            .filter(|r| r.order_key.metric_name == format!("checkin.{tag}"))
            .collect()
    }

    fn find_tag<'a>(out: &'a CheckinParseOutput, tag: &str) -> &'a StandardRecord {
        tag_records(out, tag)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("missing checkin.{tag}"))
    }

    /// nt 全 22 槽位：metric=checkin.nt、Aggregate、entity=uid 归属；
    /// 槽位 8 mobile_active_time_msec 在 raw 层做 usec→msec（1500→1.5，f32
    /// 除法，先于投影累加）；其余槽位走 parse_field（整型词素 → Int）。
    #[test]
    fn network_raw_nt_full_fields_and_active_time_conversion() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,10001,l,nt,0,0,8987,7051,0,0,25,29,1500,2,100,200,3,4,10,20,30,40,50,60,70,80\n",
            &ctx(&sid()),
        );
        let rec = find_tag(&out, "nt");
        assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(rec.order_key.entity_key.0, "uid|10001|0");
        assert_eq!(rec.values.len(), 22);
        assert_eq!(
            rec.values.get("mobile_active_time_msec"),
            Some(&RecordValue::Float(1.5)),
            "usec→msec 换算（1500→1.5）"
        );
        assert_eq!(
            rec.values.get("mobile_active_count"),
            Some(&RecordValue::Int(2)),
            "float32 槽位 raw 走 parse_field（整型词素 → Int）"
        );
        assert_eq!(
            rec.values.get("wifi_bytes_rx"),
            Some(&RecordValue::Int(8987))
        );
        assert_eq!(rec.values.get("bt_bytes_rx"), Some(&RecordValue::Int(100)));
        assert_eq!(rec.values.get("bt_bytes_tx"), Some(&RecordValue::Int(200)));
        assert_eq!(
            rec.values.get("mobile_wakeup_count"),
            Some(&RecordValue::Int(3))
        );
        assert_eq!(
            rec.values.get("wifi_wakeup_count"),
            Some(&RecordValue::Int(4))
        );
        assert_eq!(
            rec.values.get("wifi_packets_bg_tx"),
            Some(&RecordValue::Int(80))
        );
        assert_eq!(notice_count(&out, "NonNumericField"), 0);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 0);
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert!(rec.validate().is_ok());
    }

    /// nt 短行按位：已给槽位产键、缺失槽位不产键不补 0、无 MissingColumns
    /// （BH parseLine 按位填充）。
    #[test]
    fn network_raw_nt_short_line_not_padded() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,10001,l,nt,0,0,7\n",
            &ctx(&sid()),
        );
        let rec = find_tag(&out, "nt");
        assert_eq!(rec.values.len(), 3);
        assert_eq!(rec.values.get("wifi_bytes_rx"), Some(&RecordValue::Int(7)));
        assert!(!rec.values.contains_key("mobile_active_time_msec"));
        assert!(!rec.values.contains_key("bt_bytes_rx"));
        assert_eq!(notice_count(&out, "MissingColumns"), 0);
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
    }

    /// 非数值槽位：Str 原样保留 + NonNumericField（raw 层不丢数据），槽位 8
    /// 非数值不做换算（保持 Str）；>22 槽位 ExtraColumnsIgnored 只消费前 22。
    #[test]
    fn network_raw_nt_non_numeric_and_extra_columns() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,10001,l,nt,0,0,abc,7051,0,0,25,29,oops,2\n\
             9,10002,l,nt,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,tail\n",
            &ctx(&sid()),
        );
        let first = tag_records(&out, "nt")[0];
        assert_eq!(
            first.values.get("wifi_bytes_rx"),
            Some(&RecordValue::Str("abc".into()))
        );
        assert_eq!(
            first.values.get("mobile_active_time_msec"),
            Some(&RecordValue::Str("oops".into())),
            "非数值槽位 8 不做 usec→msec 换算"
        );
        assert_eq!(first.values.len(), 10);
        let second = tag_records(&out, "nt")[1];
        assert_eq!(second.values.len(), 22, "第 23 列起忽略");
        assert!(!second
            .values
            .values()
            .any(|v| *v == RecordValue::Str("tail".into())));
        assert_eq!(notice_count(&out, "NonNumericField"), 2);
        assert_eq!(notice_count(&out, "ExtraColumnsIgnored"), 1);
    }

    /// gn 单例：首条生效（entity 恒空串、10 槽位），第二条记 MalformedLine
    /// notice 并忽略（BH 该行整链 error，Rust 保守不 fatal）。
    #[test]
    fn network_raw_gn_singleton_keeps_first() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,0,l,gn,0,0,1863222,1605056,0,0,5912,4257,111,222\n\
             9,0,l,gn,1,1,2,2,3,3,4,4,5,5\n",
            &ctx(&sid()),
        );
        assert_eq!(tag_records(&out, "gn").len(), 1, "gn 单例只产一条 raw");
        let rec = find_tag(&out, "gn");
        assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(rec.order_key.entity_key.0, "");
        assert_eq!(rec.values.len(), 10);
        assert_eq!(
            rec.values.get("wifi_bytes_rx"),
            Some(&RecordValue::Int(1863222))
        );
        assert_eq!(rec.values.get("bt_bytes_rx"), Some(&RecordValue::Int(111)));
        assert_eq!(rec.values.get("bt_bytes_tx"), Some(&RecordValue::Int(222)));
        assert_eq!(notice_count(&out, "MalformedLine"), 1, "第二条 gn notice");
        assert!(rec.validate().is_ok());
    }

    /// gn 短行按位、额外列只消费前 10、非数值槽位 Str+NonNumericField
    /// （单例故逐次独立解析）。
    #[test]
    fn network_raw_gn_short_non_numeric_and_extra_columns() {
        let short = parse_checkin_text("9,0,l,gn,1,2,3\n", &ctx(&sid()));
        let rec = find_tag(&short, "gn");
        assert_eq!(rec.values.len(), 3);
        assert_eq!(rec.values.get("wifi_bytes_rx"), Some(&RecordValue::Int(3)));
        assert!(!rec.values.contains_key("bt_bytes_rx"));
        assert_eq!(notice_count(&short, "MissingColumns"), 0);

        let long = parse_checkin_text("9,0,l,gn,1,2,3,4,5,6,7,8,9,10,11\n", &ctx(&sid()));
        let rec = find_tag(&long, "gn");
        assert_eq!(rec.values.len(), 10, "第 11 列起忽略");
        assert_eq!(rec.values.get("bt_bytes_rx"), Some(&RecordValue::Int(9)));
        assert_eq!(rec.values.get("bt_bytes_tx"), Some(&RecordValue::Int(10)));
        assert_eq!(notice_count(&long, "ExtraColumnsIgnored"), 1);

        let bad = parse_checkin_text("9,0,l,gn,1,2,3,4,5,6,7,8,oops,222\n", &ctx(&sid()));
        let rec = find_tag(&bad, "gn");
        assert_eq!(
            rec.values.get("bt_bytes_rx"),
            Some(&RecordValue::Str("oops".into()))
        );
        assert_eq!(rec.values.get("bt_bytes_tx"), Some(&RecordValue::Int(222)));
        assert_eq!(notice_count(&bad, "NonNumericField"), 1);
    }

    /// raw 不设版本门：无 vers / v11 / v21 / v22 / v35 均产 raw（版本边界
    /// 只在 records/v1 投影层）。
    #[test]
    fn network_raw_ungated_across_version_states() {
        for vers in [None, Some(11), Some(21), Some(22), Some(35)] {
            let mut text = String::new();
            if let Some(v) = vers {
                text.push_str(&format!("9,0,i,vers,{v},{v},{v}\n"));
            }
            text.push_str("9,10001,l,nt,1,2,3\n");
            text.push_str("9,0,l,gn,1,2,3\n");
            let out = parse_checkin_text(&text, &ctx(&sid()));
            for tag in ["nt", "gn"] {
                find_tag(&out, tag);
            }
        }
    }

    /// 两次解析 ID 确定且 Envelope::validate 通过。
    #[test]
    fn network_record_ids_deterministic_and_envelope_valid() {
        let text = "9,0,i,vers,21,21,21\n\
                    9,10001,l,nt,1,2,3,4,5,6,7,8,1500,2\n\
                    9,0,l,gn,1,2,3,4,5,6,7,8,9,10\n";
        let a = parse_checkin_text(text, &ctx(&sid()));
        let b = parse_checkin_text(text, &ctx(&sid()));
        let ids_a: Vec<_> = a.records.iter().map(|r| r.id.to_hex()).collect();
        let ids_b: Vec<_> = b.records.iter().map(|r| r.id.to_hex()).collect();
        assert_eq!(ids_a, ids_b, "同输入两次解析 record_id 必须一致");
        let env = Envelope::new("network-test".into(), a.records);
        assert!(env.validate().is_ok(), "envelope.validate 必须通过");
    }
}

/// M1-3：checkin.uid 行 raw 语义（appID/user 拆分、实体键、错误与去重）。
#[cfg(test)]
mod uid_raw {
    use super::*;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([7; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn uid_records(out: &CheckinParseOutput) -> Vec<&StandardRecord> {
        out.records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.uid")
            .collect()
    }

    /// 1010025→(appID 10025,user 10)、50025→(10025,0)（shared GID 归一）、
    /// 10025→(10025,0)；package raw entity 为 `package|<pkg>|<user_id>`。
    #[test]
    fn uid_row_maps_app_id_and_user_id() {
        let out = parse_checkin_text(
            "9,0,i,uid,1010025,com.a\n\
             9,0,i,uid,50025,com.b\n\
             9,0,i,uid,10025,com.c\n",
            &ctx(&sid()),
        );
        let recs = uid_records(&out);
        assert_eq!(recs.len(), 3);
        for (rec, pkg, raw, aid, usr, entity) in [
            (recs[0], "com.a", 1010025, 10025, 10, "package|com.a|10"),
            (recs[1], "com.b", 50025, 10025, 0, "package|com.b|0"),
            (recs[2], "com.c", 10025, 10025, 0, "package|com.c|0"),
        ] {
            assert_eq!(
                rec.values.get("package"),
                Some(&RecordValue::Str(pkg.into()))
            );
            assert_eq!(rec.values.get("uid"), Some(&RecordValue::Int(raw)));
            assert_eq!(rec.values.get("app_id"), Some(&RecordValue::Int(aid)));
            assert_eq!(rec.values.get("user_id"), Some(&RecordValue::Int(usr)));
            assert_eq!(rec.order_key.entity_key.0, entity);
            assert_eq!(rec.order_key.record_kind, RecordKind::Entity);
        }
    }

    /// 缺 uid/package 列 → MalformedLine＋跳过，不产 raw 记录。
    #[test]
    fn uid_row_missing_uid_or_package_malformed() {
        let out = parse_checkin_text(
            "9,0,i,uid\n\
             9,0,i,uid,10025\n",
            &ctx(&sid()),
        );
        assert!(uid_records(&out).is_empty());
        assert_eq!(notice_count(&out, "MalformedLine"), 2);
        assert_eq!(out.stats.skipped, 2);
    }

    /// 非数字 uid → MalformedLine＋跳过。
    #[test]
    fn uid_row_non_numeric_uid_malformed() {
        let out = parse_checkin_text("9,0,i,uid,oops,com.a\n", &ctx(&sid()));
        assert!(uid_records(&out).is_empty());
        assert_eq!(notice_count(&out, "MalformedLine"), 1);
        assert_eq!(out.stats.skipped, 1);
    }

    /// 空 package → MalformedLine＋跳过。
    #[test]
    fn uid_row_empty_package_malformed() {
        let out = parse_checkin_text("9,0,i,uid,10025,\n", &ctx(&sid()));
        assert!(uid_records(&out).is_empty());
        assert_eq!(notice_count(&out, "MalformedLine"), 1);
        assert_eq!(out.stats.skipped, 1);
    }

    /// 额外列仍合并进 raw_tail，不丢弃、不报错。
    #[test]
    fn uid_row_extra_columns_merge_into_raw_tail() {
        let out = parse_checkin_text("9,0,i,uid,10025,com.a,extra,42\n", &ctx(&sid()));
        let recs = uid_records(&out);
        assert_eq!(recs.len(), 1);
        assert_eq!(
            recs[0].values.get("raw_tail"),
            Some(&RecordValue::Str("extra,42".into()))
        );
        assert_eq!(recs[0].values.get("app_id"), Some(&RecordValue::Int(10025)));
    }

    /// 同包不同 raw uid（含同 appID 的 shared GID 变体）全部保留，不得误去重。
    #[test]
    fn uid_rows_same_package_different_raw_uid_kept() {
        let out = parse_checkin_text(
            "9,0,i,uid,10025,com.x\n\
             9,0,i,uid,50025,com.x\n\
             9,0,i,uid,1010025,com.x\n",
            &ctx(&sid()),
        );
        let recs = uid_records(&out);
        assert_eq!(recs.len(), 3, "不同 raw uid/appID/user 不得误去重");
        assert_eq!(out.stats.duplicates, 0);
        let uids: Vec<i64> = recs
            .iter()
            .map(|r| match r.values.get("uid") {
                Some(RecordValue::Int(u)) => *u,
                _ => panic!("uid 值缺失"),
            })
            .collect();
        assert_eq!(uids, vec![10025, 50025, 1010025]);
    }

    /// 完全同值重复行按既有身份去重（duplicates 计数）。
    #[test]
    fn uid_rows_identical_value_lines_deduped() {
        let out = parse_checkin_text(
            "9,0,i,uid,10025,com.x\n\
             9,0,i,uid,10025,com.x\n",
            &ctx(&sid()),
        );
        assert_eq!(uid_records(&out).len(), 1);
        assert_eq!(out.stats.duplicates, 1);
    }

    /// wire 行序保持：组内反字典序（two 先于 one）按行号保留，不重排。
    #[test]
    fn uid_rows_scan_preserves_wire_line_order() {
        let out = parse_checkin_text(
            "9,0,i,uid,10025,com.random.app.two\n\
             9,0,i,uid,10025,com.random.app.one\n",
            &ctx(&sid()),
        );
        let pkgs: Vec<&str> = uid_records(&out)
            .iter()
            .map(|r| match r.values.get("package") {
                Some(RecordValue::Str(p)) => p.as_str(),
                _ => panic!("package 值缺失"),
            })
            .collect();
        assert_eq!(pkgs, vec!["com.random.app.two", "com.random.app.one"]);
    }

    /// 其他 App raw 行 UID 实体为 `uid|<app_id>|<user_id>`；uid=0 system 级
    /// 空实体规则不变。
    #[test]
    fn app_rows_entity_key_uses_app_id_and_user_id() {
        let out = parse_checkin_text(
            "9,0,i,vers,21,21,21\n\
             9,1010025,l,ua,1,2,3\n\
             9,50025,l,ua,1,2,3\n\
             9,0,l,dc,1,2,3,4\n",
            &ctx(&sid()),
        );
        let ua: Vec<&StandardRecord> = out
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "checkin.ua")
            .collect();
        assert_eq!(ua.len(), 2);
        assert_eq!(ua[0].order_key.entity_key.0, "uid|10025|10");
        assert_eq!(ua[1].order_key.entity_key.0, "uid|10025|0");
        let dc = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.dc")
            .expect("dc 记录");
        assert_eq!(dc.order_key.entity_key.0, "", "uid=0 system 空实体不变");
    }
}

#[cfg(test)]
mod pws_raw {
    //! `pws`（System.PowerUseSummary）raw 解析登记测试（M1-4 修订 1）：
    //! 4 列逐位对照 Go parseSystemPowerUseSummary、entity 恒空串不取行 uid、
    //! 整数词素同样归一 Float、不加版本门、首个成功行保留、重复行固定
    //! `power use summary field already exists` notice 跳过不合并。
    use super::*;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "pws-test.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([27; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    fn find_pws(out: &CheckinParseOutput) -> &StandardRecord {
        out.records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.pws")
            .expect("pws 记录")
    }

    /// 4 列逐位（battery_capacity_mah/computed_power_mah/min_drained_power_mah/
    /// max_drained_power_mah）：整数词素与浮点词素均归一 Float；entity 恒空串
    /// （不取行 uid）、kind=Aggregate、无版本门（无 vers 行也产 raw）。
    #[test]
    fn pws_raw_four_columns_float_entity_empty() {
        let out = parse_checkin_text("9,10001,l,pws,4000,100.5,90.25,110.75\n", &ctx(&sid()));
        assert_eq!(out.stats.records, 1);
        let rec = find_pws(&out);
        assert_eq!(rec.order_key.record_kind, RecordKind::Aggregate);
        assert_eq!(rec.order_key.entity_key.0, "", "entity 恒空串、不取行 uid");
        assert_eq!(rec.values.len(), 4);
        assert_eq!(
            rec.values.get("battery_capacity_mah"),
            Some(&RecordValue::Float(4000.0)),
            "整数词素同样归一 Float"
        );
        assert_eq!(
            rec.values.get("computed_power_mah"),
            Some(&RecordValue::Float(100.5))
        );
        assert_eq!(
            rec.values.get("min_drained_power_mah"),
            Some(&RecordValue::Float(90.25))
        );
        assert_eq!(
            rec.values.get("max_drained_power_mah"),
            Some(&RecordValue::Float(110.75))
        );
        assert!(!rec.values.contains_key("uid"), "不取行 uid");
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
        assert!(rec.validate().is_ok());
    }

    /// 重复行：首个成功行保留不覆盖、不跨行累加；后续行记固定
    /// `MalformedLine.detail="power use summary field already exists"` 跳过。
    #[test]
    fn pws_raw_duplicate_row_first_kept_with_fixed_notice() {
        let out = parse_checkin_text(
            "9,0,l,pws,4000,100.5,90.25,110.75\n\
             9,0,l,pws,4200,130.5,120.25,140.75\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 1, "pws 单例只产一条 raw");
        let rec = find_pws(&out);
        assert_eq!(
            rec.values.get("battery_capacity_mah"),
            Some(&RecordValue::Float(4000.0)),
            "首行值保留不被覆盖"
        );
        assert_eq!(
            rec.values.get("computed_power_mah"),
            Some(&RecordValue::Float(100.5)),
            "不合并第二行"
        );
        assert_eq!(
            rec.values.get("min_drained_power_mah"),
            Some(&RecordValue::Float(90.25))
        );
        assert_eq!(
            rec.values.get("max_drained_power_mah"),
            Some(&RecordValue::Float(110.75))
        );
        assert_eq!(notice_count(&out, "MalformedLine"), 1);
        let details: Vec<String> = out
            .notices
            .samples
            .iter()
            .filter_map(|n| match &n.kind {
                CheckinNoticeKind::MalformedLine { detail } => Some(detail.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            details,
            vec!["power use summary field already exists".to_string()],
            "重复行固定 detail"
        );
    }

    /// 失败行不置位（消费列非有限浮点词素 → MalformedLine 整行不生效，
    /// 对照 Go parseValue errs→不赋值）：后续行仍可成功；成功后重复行仍守卫。
    #[test]
    fn pws_raw_failed_row_does_not_block_next_success() {
        let out = parse_checkin_text(
            "9,0,l,pws,4000,oops,90.25,110.75\n\
             9,0,l,pws,4200,130.5,120.25,140.75\n\
             9,0,l,pws,4300,150.5,140.25,160.75\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 1, "失败行不产 raw，第二行成功");
        let rec = find_pws(&out);
        assert_eq!(
            rec.values.get("battery_capacity_mah"),
            Some(&RecordValue::Float(4200.0)),
            "成功行取首个成功值"
        );
        assert_eq!(
            notice_count(&out, "MalformedLine"),
            2,
            "失败行 1 + 重复行 1"
        );
    }

    /// 短行缺列 Missing + MissingColumns（不补 0）；额外列 ExtraColumnsIgnored
    /// 只消费前 4；短/长行均视为成功行并置位单例。
    #[test]
    fn pws_raw_short_and_extra_columns() {
        let short = parse_checkin_text("9,0,l,pws,4000,100.5\n", &ctx(&sid()));
        let rec = find_pws(&short);
        assert_eq!(rec.values.len(), 4, "缺列保持 Missing 占位");
        assert_eq!(
            rec.values.get("min_drained_power_mah"),
            Some(&RecordValue::Missing)
        );
        assert_eq!(
            rec.values.get("max_drained_power_mah"),
            Some(&RecordValue::Missing)
        );
        assert_eq!(notice_count(&short, "MissingColumns"), 1);

        let long = parse_checkin_text("9,0,l,pws,4000,100.5,90.25,110.75,55\n", &ctx(&sid()));
        let rec = find_pws(&long);
        assert_eq!(rec.values.len(), 4, "第 5 列起忽略");
        assert_eq!(
            rec.values.get("max_drained_power_mah"),
            Some(&RecordValue::Float(110.75))
        );
        assert!(!rec.values.values().any(|v| *v == RecordValue::Float(55.0)));
        assert_eq!(notice_count(&long, "ExtraColumnsIgnored"), 1);
    }
}

#[cfg(test)]
mod controller_c0_c1 {
    //! ble/mcd/wfcd/gmcd/gwfcd C0/C1 版本选择 raw 测试（P17 v22..36）：
    //! 5 类×15 版表驱动布局、vers 后置、无 vers/v37+ legacy 回退、C1 四列
    //! malformed、Float/Str notice、wire 行序与每行 tx 列位。
    use super::*;

    fn ctx(source_id: &SourceId) -> CheckinParseContext<'_> {
        CheckinParseContext {
            source_id,
            entry_name: "controller-c0-c1.txt",
        }
    }

    fn sid() -> SourceId {
        bh_domain::ids::Id32([17; 32])
    }

    fn notice_count(out: &CheckinParseOutput, kind: &str) -> u64 {
        out.notices.counts.get(kind).copied().unwrap_or(0)
    }

    const CATS: [&str; 5] = ["ble", "mcd", "wfcd", "gmcd", "gwfcd"];

    /// 5 类×15 版（22..36）表驱动：22..33 = C0 恰 5 值键且无 rail、tx0/tx1 =
    /// payload3/4；34..36 = C1 恰 6 值键、rail 非零（payload3）、tx0/tx1 =
    /// payload4/5。
    #[test]
    fn table_5x15_c0_c1_column_mapping() {
        for vers in 22..=36 {
            let c1 = (34..=36).contains(&vers);
            for (ci, cat) in CATS.iter().enumerate() {
                let base = (ci as i64 + 1) * 100;
                // 值列全部相异：base+1..base+6，便于逐列对位。
                let row = if c1 {
                    format!(
                        "9,0,l,{cat},{},{},{},{},{},{}\n",
                        base + 1,
                        base + 2,
                        base + 3,
                        base + 4,
                        base + 5,
                        base + 6
                    )
                } else {
                    format!(
                        "9,0,l,{cat},{},{},{},{},{}\n",
                        base + 1,
                        base + 2,
                        base + 3,
                        base + 4,
                        base + 5
                    )
                };
                let text = format!("9,0,i,vers,{vers},{vers},{vers}\n{row}");
                let out = parse_checkin_text(&text, &ctx(&sid()));
                let rec = out
                    .records
                    .iter()
                    .find(|r| r.order_key.metric_name == format!("checkin.{cat}"))
                    .unwrap_or_else(|| panic!("vers={vers} {cat} 应产 raw"));
                if c1 {
                    assert_eq!(
                        rec.values.get("monitored_rail_charge_consumed_mah"),
                        Some(&RecordValue::Int(base + 4)),
                        "vers={vers} {cat} rail = payload3（非零）"
                    );
                    assert_eq!(
                        rec.values.get("tx_0_time_msec"),
                        Some(&RecordValue::Int(base + 5)),
                        "vers={vers} {cat} tx0 = payload4"
                    );
                    assert_eq!(
                        rec.values.get("tx_1_time_msec"),
                        Some(&RecordValue::Int(base + 6)),
                        "vers={vers} {cat} tx1 = payload5"
                    );
                    assert_eq!(rec.values.len(), 6, "vers={vers} {cat} C1 恰 6 值键");
                } else {
                    assert!(
                        !rec.values
                            .contains_key("monitored_rail_charge_consumed_mah"),
                        "vers={vers} {cat} C0 无 rail"
                    );
                    assert_eq!(
                        rec.values.get("tx_0_time_msec"),
                        Some(&RecordValue::Int(base + 4)),
                        "vers={vers} {cat} tx0 = payload3"
                    );
                    assert_eq!(
                        rec.values.get("tx_1_time_msec"),
                        Some(&RecordValue::Int(base + 5)),
                        "vers={vers} {cat} tx1 = payload4"
                    );
                    assert_eq!(rec.values.len(), 5, "vers={vers} {cat} C0 恰 5 值键");
                }
                assert_eq!(
                    rec.values.get("idle_time_msec"),
                    Some(&RecordValue::Int(base + 1))
                );
                assert_eq!(
                    rec.values.get("rx_time_msec"),
                    Some(&RecordValue::Int(base + 2))
                );
                assert_eq!(
                    rec.values.get("power_mah"),
                    Some(&RecordValue::Int(base + 3))
                );
            }
        }
    }

    /// vers 行后置于类别行：整文件预扫描取首个结构有效 vers，布局仍按版本选择。
    #[test]
    fn vers_line_after_category_rows_still_selects_c1() {
        let text = "9,10021,l,ble,1,2,3,4,5,6\n\
                    9,0,i,vers,34,34,34\n";
        let out = parse_checkin_text(text, &ctx(&sid()));
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ble")
            .expect("ble raw");
        assert_eq!(
            rec.values.get("monitored_rail_charge_consumed_mah"),
            Some(&RecordValue::Int(4))
        );
        assert_eq!(rec.values.get("tx_0_time_msec"), Some(&RecordValue::Int(5)));
        assert_eq!(rec.values.len(), 6);
    }

    /// 无有效 vers / v37+ 回退 legacy C0 形状（tx 起于 payload3、无 rail）；
    /// v37+ 回退只是兼容现状，不登记支持、不进 records/v1 投影。
    #[test]
    fn no_vers_and_v37_fall_back_to_legacy_c0() {
        for header in ["", "9,0,i,vers,37,37,37\n", "9,0,i,vers,40,40,40\n"] {
            let text = format!("{header}9,10021,l,ble,1,2,3,4,5,6\n");
            let out = parse_checkin_text(&text, &ctx(&sid()));
            let rec = out
                .records
                .iter()
                .find(|r| r.order_key.metric_name == "checkin.ble")
                .expect("ble raw（legacy C0 回退）");
            assert!(
                !rec.values
                    .contains_key("monitored_rail_charge_consumed_mah"),
                "header={header:?} 不得注入 rail"
            );
            assert_eq!(
                rec.values.get("tx_0_time_msec"),
                Some(&RecordValue::Int(4)),
                "header={header:?} tx0 = payload3"
            );
            assert_eq!(rec.values.get("tx_1_time_msec"), Some(&RecordValue::Int(5)));
            assert_eq!(rec.values.get("tx_2_time_msec"), Some(&RecordValue::Int(6)));
            assert_eq!(rec.values.len(), 6);
        }
    }

    /// C1（34..36）四列行不足 5 列 → MalformedLine、不产 raw；C0 四列仍正常。
    #[test]
    fn c1_four_columns_malformed_c0_four_columns_ok() {
        let out = parse_checkin_text(
            "9,0,i,vers,34,34,34\n\
             9,10021,l,ble,1,2,3,4\n",
            &ctx(&sid()),
        );
        assert_eq!(out.stats.records, 1, "仅 vers 记录");
        assert_eq!(notice_count(&out, "MalformedLine"), 1);
        assert!(out
            .records
            .iter()
            .all(|r| r.order_key.metric_name != "checkin.ble"));

        let out = parse_checkin_text(
            "9,0,i,vers,22,22,22\n\
             9,10021,l,ble,1,2,3,4\n",
            &ctx(&sid()),
        );
        assert_eq!(notice_count(&out, "MalformedLine"), 0);
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ble")
            .expect("C0 四列合法");
        assert_eq!(rec.values.len(), 4);
    }

    /// C1 数值宽容语义与 C0 一致：Float 保真 + FloatFieldTolerated、非数值
    /// Str + NonNumericField；不补 0、不静默截断。
    #[test]
    fn c1_float_str_notices_same_tolerance() {
        let out = parse_checkin_text(
            "9,0,i,vers,35,35,35\n\
             9,10021,l,ble,1,2.5,3,4.5,5,oops\n",
            &ctx(&sid()),
        );
        let rec = out
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.ble")
            .expect("ble raw");
        assert_eq!(
            rec.values.get("rx_time_msec"),
            Some(&RecordValue::Float(2.5))
        );
        assert_eq!(
            rec.values.get("monitored_rail_charge_consumed_mah"),
            Some(&RecordValue::Float(4.5))
        );
        assert_eq!(rec.values.get("tx_0_time_msec"), Some(&RecordValue::Int(5)));
        assert_eq!(
            rec.values.get("tx_1_time_msec"),
            Some(&RecordValue::Str("oops".to_string()))
        );
        assert_eq!(notice_count(&out, "FloatFieldTolerated"), 2);
        assert_eq!(notice_count(&out, "NonNumericField"), 1);
    }

    /// wire 行序：ble×2→mcd×2→wfcd×2→gmcd×2→gwfcd×2 子序列逐行保留，每行
    /// tx 列位随 C0/C1 布局取 payload3/4 或 payload4/5。
    #[test]
    fn wire_row_order_subsequence_and_tx_columns() {
        for vers in [22, 34] {
            let c1 = vers == 34;
            let mut text = format!("9,0,i,vers,{vers},{vers},{vers}\n");
            let mut expect: Vec<(&str, i64, i64)> = Vec::new();
            for cat in CATS {
                for k in 0..2i64 {
                    // C0 5 值 / C1 6 值，行值以 (k+1) 区分两行。
                    if c1 {
                        text.push_str(&format!("9,0,l,{cat},{k},{k},{k},{k},{k},{k}\n"));
                    } else {
                        text.push_str(&format!("9,0,l,{cat},{k},{k},{k},{k},{k}\n"));
                    }
                    expect.push((cat, k, k));
                }
            }
            let out = parse_checkin_text(&text, &ctx(&sid()));
            let metrics: Vec<&str> = out
                .records
                .iter()
                .filter(|r| r.order_key.metric_name.starts_with("checkin."))
                .filter(|r| {
                    CATS.iter()
                        .any(|c| r.order_key.metric_name == format!("checkin.{c}"))
                })
                .map(|r| r.order_key.metric_name.strip_prefix("checkin.").unwrap())
                .collect();
            let expect_order: Vec<&str> = expect.iter().map(|(c, _, _)| *c).collect();
            assert_eq!(metrics, expect_order, "vers={vers} wire 子序列逐行保留");
            for (i, (cat, k, tx0)) in expect.iter().enumerate() {
                let rec = &out.records[i + 1]; // [0] = vers 记录
                assert_eq!(rec.order_key.metric_name, format!("checkin.{cat}"));
                // k=0 行 tx0 键取值 0、k=1 行取 1：断言列位而非求和。
                assert_eq!(
                    rec.values.get("tx_0_time_msec"),
                    Some(&RecordValue::Int(*tx0)),
                    "vers={vers} {cat} 第 {} 行 tx0 列位",
                    i % 2 + 1
                );
                if c1 {
                    assert_eq!(
                        rec.values.get("monitored_rail_charge_consumed_mah"),
                        Some(&RecordValue::Int(*k))
                    );
                }
            }
        }
    }
}

/// P25 双跑等价（ADR-D7 #3）：生成查表 vs 旧 match 语义参照，11..36 全域＋全部边界逐值等价。
///
/// legacy_* 是 P25 迁移前生产 match 分支的逐字转录（冻结参照，仅测试可见）；
/// 迁移后生产代码只走 crate::layout 查表，本模块永久保留为等价回归。
/// 覆盖域：None / i64::MIN / -50..=100 / i64::MAX（含 10/11、16/17、17/18、18/19、
/// 19/20、20/21、21/22、26/27、33/34、36/37 全部变更点与 restricted 边界）。
#[cfg(test)]
mod layout_dual_run {
    use crate::layout::{
        bt_layout, controller_layout, gble_layout, st_layout_gen, wl_layout_gen,
        wl_registered_fields_gen, GbleOrder,
    };
    use std::collections::BTreeSet;

    // ── 旧 match 逐字参照（P25 迁移前 parse.rs 生产代码）──

    fn legacy_bt_expected_columns(report_version: Option<i64>) -> Option<usize> {
        match report_version {
            Some(v) if (11..=17).contains(&v) => Some(8),
            Some(v) if (18..=19).contains(&v) => Some(9),
            Some(v) if (20..=26).contains(&v) => Some(11),
            Some(v) if (27..=36).contains(&v) => Some(12),
            _ => None,
        }
    }

    const LEGACY_ST_FIELDS_V11: [&str; 3] = [
        "foreground_time_msec",
        "active_time_msec",
        "cached_time_msec",
    ];
    const LEGACY_ST_FIELDS_V17: [&str; 6] = [
        "top_time_msec",
        "foreground_service_time_msec",
        "top_sleeping_time_msec",
        "foreground_time_msec",
        "background_time_msec",
        "cached_time_msec",
    ];

    fn legacy_st_layout(report_version: Option<i64>) -> Option<&'static [&'static str]> {
        match report_version {
            Some(v) if (11..=16).contains(&v) => Some(&LEGACY_ST_FIELDS_V11),
            Some(v) if (17..=21).contains(&v) => Some(&LEGACY_ST_FIELDS_V17),
            _ => None,
        }
    }

    #[derive(Debug)]
    struct LegacyWlLayout {
        expected_columns: usize,
        fields: &'static [(usize, &'static str)],
        markers: &'static [(usize, &'static str)],
    }

    const LEGACY_WL_LAYOUT_V11: LegacyWlLayout = LegacyWlLayout {
        expected_columns: 10,
        fields: &[
            (0, "name"),
            (1, "full_time_msec"),
            (3, "full_count"),
            (4, "partial_time_msec"),
            (6, "partial_count"),
            (7, "window_time_msec"),
            (9, "window_count"),
        ],
        markers: &[(2, "f"), (5, "p"), (8, "w")],
    };
    const LEGACY_WL_LAYOUT_V19: LegacyWlLayout = LegacyWlLayout {
        expected_columns: 16,
        fields: &[
            (0, "name"),
            (1, "full_time_msec"),
            (3, "full_count"),
            (4, "full_current_duration_msec"),
            (5, "full_max_duration_msec"),
            (6, "partial_time_msec"),
            (8, "partial_count"),
            (9, "partial_current_duration_msec"),
            (10, "partial_max_duration_msec"),
            (11, "window_time_msec"),
            (13, "window_count"),
            (14, "window_current_duration_msec"),
            (15, "window_max_duration_msec"),
        ],
        markers: &[(2, "f"), (7, "p"), (12, "w")],
    };
    const LEGACY_WL_LAYOUT_V21: LegacyWlLayout = LegacyWlLayout {
        expected_columns: 19,
        fields: &[
            (0, "name"),
            (1, "full_time_msec"),
            (3, "full_count"),
            (4, "full_current_duration_msec"),
            (5, "full_max_duration_msec"),
            (6, "full_total_duration_msec"),
            (7, "partial_time_msec"),
            (9, "partial_count"),
            (10, "partial_current_duration_msec"),
            (11, "partial_max_duration_msec"),
            (12, "partial_total_duration_msec"),
            (13, "window_time_msec"),
            (15, "window_count"),
            (16, "window_current_duration_msec"),
            (17, "window_max_duration_msec"),
            (18, "window_total_duration_msec"),
        ],
        markers: &[(2, "f"), (8, "p"), (14, "w")],
    };

    fn legacy_wl_layout(report_version: Option<i64>) -> Option<&'static LegacyWlLayout> {
        match report_version {
            Some(v) if (11..=18).contains(&v) => Some(&LEGACY_WL_LAYOUT_V11),
            Some(v) if (19..=20).contains(&v) => Some(&LEGACY_WL_LAYOUT_V19),
            Some(21) => Some(&LEGACY_WL_LAYOUT_V21),
            _ => None,
        }
    }

    /// 旧 build_gble 版本门 + 列序分支（11..21 门；<=16 固定 4 列，否则前缀+tx）。
    fn legacy_gble_window(report_version: Option<i64>) -> Option<(bool, usize)> {
        let version = match report_version {
            Some(v) if (11..=21).contains(&v) => v,
            _ => return None,
        };
        // (fixed4?, min_columns)
        Some((version <= 16, 4))
    }

    /// 旧 build_controller：c1 = matches!(prescanned_vers, Some(34..=36))。
    fn legacy_controller_c1(prescanned_vers: Option<i64>) -> bool {
        matches!(prescanned_vers, Some(34..=36))
    }

    /// 旧 projection.rs wl_registered_fields（Sum/Max/Total 版本门）。
    fn legacy_wl_registered_fields(report_version: i64) -> BTreeSet<&'static str> {
        const WL_FIELDS: [(&str, u8); 15] = [
            ("full_time_msec", 0),
            ("full_count", 0),
            ("full_current_duration_msec", 1),
            ("full_max_duration_msec", 1),
            ("full_total_duration_msec", 2),
            ("partial_time_msec", 0),
            ("partial_count", 0),
            ("partial_current_duration_msec", 1),
            ("partial_max_duration_msec", 1),
            ("partial_total_duration_msec", 2),
            ("window_time_msec", 0),
            ("window_count", 0),
            ("window_current_duration_msec", 1),
            ("window_max_duration_msec", 1),
            ("window_total_duration_msec", 2),
        ];
        WL_FIELDS
            .iter()
            .filter(|(_, kind)| match kind {
                0 => true,
                1 => (19..=21).contains(&report_version),
                2 => report_version == 21,
                _ => unreachable!(),
            })
            .map(|(name, _)| *name)
            .collect()
    }

    fn versions() -> Vec<Option<i64>> {
        let mut vs: Vec<Option<i64>> = vec![None, Some(i64::MIN), Some(i64::MAX)];
        vs.extend((-50..=100).map(Some));
        vs
    }

    #[test]
    fn bt_lookup_equals_legacy_full_domain() {
        for v in versions() {
            let legacy = legacy_bt_expected_columns(v);
            let got = bt_layout(v);
            assert_eq!(
                got.map(|l| l.expected_columns),
                legacy,
                "bt 列数 vers={v:?}"
            );
            if let Some(l) = got {
                // 列名与消费侧 BT_FIELDS(+EXT) 逐值一致（列序=登记序）
                let exp = l.expected_columns;
                let mut expect: Vec<&str> = super::BT_FIELDS.iter().copied().take(exp).collect();
                if exp > super::BT_FIELDS.len() {
                    expect.push(super::BT_EXT_FIELD);
                }
                assert_eq!(l.columns, expect.as_slice(), "bt 列序 vers={v:?}");
            }
        }
    }

    #[test]
    fn st_lookup_equals_legacy_full_domain() {
        for v in versions().into_iter().filter(|v| v.is_none_or(|v| v <= 21)) {
            let legacy = legacy_st_layout(v);
            let got = st_layout_gen(v);
            assert_eq!(got, legacy, "st 列序 vers={v:?}");
        }
    }

    #[test]
    fn wl_lookup_equals_legacy_full_domain() {
        for v in versions().into_iter().filter(|v| v.is_none_or(|v| v <= 21)) {
            let legacy = legacy_wl_layout(v);
            let got = wl_layout_gen(v);
            match (legacy, got) {
                (None, None) => {}
                (Some(l), Some(g)) => {
                    assert_eq!(g.expected_columns, l.expected_columns, "wl 列数 vers={v:?}");
                    assert_eq!(g.fields, l.fields, "wl 值字段列位 vers={v:?}");
                    assert_eq!(g.markers, l.markers, "wl 标记列位 vers={v:?}");
                }
                _ => panic!("wl 登记性不一致 vers={v:?}: legacy={legacy:?} got={got:?}"),
            }
        }
    }

    #[test]
    fn gble_lookup_equals_legacy_full_domain() {
        for v in versions() {
            let legacy = legacy_gble_window(v);
            let got = gble_layout(v);
            match (legacy, got) {
                (None, None) => {}
                (Some((fixed4, min_cols)), Some(g)) => {
                    assert_eq!(
                        g.order,
                        if fixed4 {
                            GbleOrder::Fixed4
                        } else {
                            GbleOrder::PrefixTx
                        },
                        "gble 列序形态 vers={v:?}"
                    );
                    assert_eq!(g.min_columns, min_cols, "gble min_columns vers={v:?}");
                    if fixed4 {
                        assert_eq!(
                            g.columns,
                            [
                                "idle_time_msec",
                                "rx_time_msec",
                                "tx_0_time_msec",
                                "power_mah"
                            ],
                            "gble fixed4 列序 vers={v:?}"
                        );
                    } else {
                        assert_eq!(
                            g.columns,
                            ["idle_time_msec", "rx_time_msec", "power_mah"],
                            "gble prefix 列序 vers={v:?}"
                        );
                        assert_eq!(g.tx_index_base, 3, "gble tx 基址 vers={v:?}");
                    }
                }
                _ => panic!("gble 登记性不一致 vers={v:?}"),
            }
        }
    }

    #[test]
    fn controller_lookup_equals_legacy_full_domain() {
        for v in versions() {
            let c1 = legacy_controller_c1(v);
            let g = controller_layout(v);
            assert_eq!(g.kind, if c1 { "C1" } else { "C0" }, "ctl C0/C1 vers={v:?}");
            if c1 {
                assert_eq!(
                    g.fixed,
                    [
                        "idle_time_msec",
                        "rx_time_msec",
                        "power_mah",
                        "monitored_rail_charge_consumed_mah"
                    ],
                    "ctl C1 前缀 vers={v:?}"
                );
                assert_eq!(g.min_columns, 5, "ctl C1 min vers={v:?}");
                assert_eq!(g.tx_index_base, 4, "ctl C1 tx 基址 vers={v:?}");
            } else {
                assert_eq!(
                    g.fixed,
                    ["idle_time_msec", "rx_time_msec", "power_mah"],
                    "ctl C0 前缀 vers={v:?}"
                );
                assert_eq!(g.min_columns, 4, "ctl C0 min vers={v:?}");
                assert_eq!(g.tx_index_base, 3, "ctl C0 tx 基址 vers={v:?}");
            }
        }
    }

    #[test]
    fn wl_registered_fields_equals_legacy_full_domain() {
        for v in -50..=21 {
            assert_eq!(
                wl_registered_fields_gen(v),
                legacy_wl_registered_fields(v),
                "wl 投影登记字段集 vers={v}"
            );
        }
    }

    #[test]
    fn pwi_c1_uid_and_named_fields_keep_their_distinct_semantics() {
        use bh_record::RecordValue;
        let source = bh_domain::ids::Id32([99; 32]);
        let context = crate::CheckinParseContext {
            source_id: &source,
            entry_name: "pwi-c1.txt",
        };
        let out = crate::parse_checkin_text(
            "9,0,i,vers,36,216,X,Y\n\
             9,10001,l,pwi,uid,40.3,1,4.0,2.0\n\
             9,0,l,pwi,cpu,62.6,1,0,0\n",
            &context,
        );
        let uid = out
            .records
            .iter()
            .find(|r| r.values.get("name") == Some(&RecordValue::Str("uid".to_string())))
            .unwrap();
        assert_eq!(uid.values.get("is_system"), Some(&RecordValue::Int(1)));
        assert_eq!(
            uid.values.get("screen_power_mah"),
            Some(&RecordValue::Float(4.0))
        );
        assert_eq!(
            uid.values.get("proportional_smear_mah"),
            Some(&RecordValue::Float(2.0))
        );
        assert!(!uid.values.contains_key("should_hide"));
        let cpu = out
            .records
            .iter()
            .find(|r| r.values.get("name") == Some(&RecordValue::Str("cpu".to_string())))
            .unwrap();
        assert_eq!(cpu.values.get("should_hide"), Some(&RecordValue::Int(1)));
        assert!(!cpu.values.contains_key("is_system"));
        assert!(!cpu.values.contains_key("screen_power_mah"));
    }
}
