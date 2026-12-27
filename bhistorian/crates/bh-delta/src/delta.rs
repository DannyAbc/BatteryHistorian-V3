//! 同设备同起点 System/App 差（`ComputeDeltaFromSameDevice` 语义迁移，SRC-011/012）。
//!
//! 方向恒为 later-earlier。数值差/ID/changed 规则逐条对齐 checkin_delta.go 的
//! subtractValue/subtractStruct/subtractMessage；Int 槽位直接 i64 有符号差
//! （`in1.Int()-in2.Int()`，不经 f64 中转）；app/repeated 按冻结标识键匹配
//! （appID：uid<10000 十进制 uid，否则非空 name，再 UNKNOWN_<uid>；仅 later
//! 存在保留原值，仅 earlier 存在做零减）；child/head 与 controller 特判按锚点
//! （subtractApp/subtractAppChild :407-441/467-488、subtractController :511-533）；
//! step 边界先把 raw wire 列表反转为 Go 序再取较长者 `[较短长度:]` 后缀；同起点
//! 锚点四写从 later/earlier 原始数据计算并应用（start_clock/start_time_usec/
//! end=later.end/capacity=later，checkin_delta.go:87-95）。计数器回退保留负值并
//! 另发 `COUNTER_REGRESSION`；Missing/Unknown/Unavailable/Str 跳过数值运算并记
//! `NON_NUMERIC_OR_MISSING`（不得借 getter 静默变 0）。

use std::collections::{BTreeMap, BTreeSet};

use bh_domain::entity::EntityKey;
use bh_domain::ids::{RecordKind, SourceId};
use bh_domain::order::CanonicalOrderKey;
use bh_domain::quality::Quality;
use bh_domain::scope::AggregationScope;
use bh_domain::time::{Clock, SegmentId};
use bh_provenance::derive::{record_id_v1, RecordIdInputs};
use bh_record::{RecordValue, StandardRecord};

use crate::model::{
    is_id_field, round_to_two_decimal, slot_or_variant, ComparisonWarning, SameStartAnchors, Slot,
};

/// delta 输出（变换后 raw 记录 + 同起点锚点 + 结构化警告）。
#[derive(Debug)]
pub struct DeltaOutput {
    /// 变换后的 raw 记录（含 carried vers/uid；经既有 project_records 回 records/v1）。
    pub records: Vec<StandardRecord>,
    /// PowerUseItem 差存活名（原始名，如 APP/uid/…）；delta 无 power.use.* 记录时为空。
    pub power_item_names: BTreeSet<String>,
    /// 同起点锚点（四写；已应用到输出记录）。
    pub anchors: SameStartAnchors,
    /// 结构化警告（COUNTER_REGRESSION / NON_NUMERIC_OR_MISSING）。
    pub warnings: Vec<ComparisonWarning>,
}

/// 数值相减结果。
enum FieldOutcome {
    /// 有变化的差值（输出）。
    Changed(RecordValue),
    /// ID 保留值（随消息输出，不构成 changed）。
    Preserved(RecordValue),
    /// 无变化/跳过（不输出）。
    Drop,
}

/// int64 直接有符号差（subtractValue Int32/Int64 分支，checkin_delta.go:677-691）。
fn diff_int(a: i64, b: i64) -> FieldOutcome {
    let diff = a.wrapping_sub(b);
    if diff != 0 {
        FieldOutcome::Changed(RecordValue::Int(diff))
    } else {
        FieldOutcome::Drop
    }
}

/// 单值相减（subtractValue 语义，first=later，second=earlier）。
fn subtract_value(
    family: &str,
    field: &str,
    later: Option<&RecordValue>,
    earlier: Option<&RecordValue>,
) -> FieldOutcome {
    let any = later.or(earlier).expect("subtract_value needs one side");
    let slot = slot_or_variant(family, field, any);
    if slot == Slot::Id {
        // ID：first 非零/非空保留 first，否则 second；不构成 changed。
        for v in [later, earlier].into_iter().flatten() {
            match v {
                RecordValue::Int(i) if *i != 0 => return FieldOutcome::Preserved(v.clone()),
                RecordValue::Str(s) if !s.is_empty() => return FieldOutcome::Preserved(v.clone()),
                RecordValue::Float(f) if *f != 0.0 => return FieldOutcome::Preserved(v.clone()),
                _ => {}
            }
        }
        return match earlier.or(later) {
            Some(v) => FieldOutcome::Preserved(v.clone()),
            None => FieldOutcome::Drop,
        };
    }
    // 非 ID 整数值（RecordValue::Int）：直接 i64 有符号差（PLAN:90；checkin_delta.go
    // :677-691 的 `in1.Int()-in2.Int()`，不经 f64 中转，>2^53 不丢精度）。
    match (later, earlier) {
        (Some(RecordValue::Int(x)), Some(RecordValue::Int(y))) => return diff_int(*x, *y),
        (Some(RecordValue::Int(x)), None) => return diff_int(*x, 0),
        (None, Some(RecordValue::Int(y))) => return diff_int(0, *y),
        _ => {}
    }
    // 浮点（或混合）值：Float 槽位走舍入抑制/未舍入差；Int 槽位向零截断差。
    let (a, b) = (numeric(later), numeric(earlier));
    match (a, b) {
        (Some(x), Some(y)) => diff_numeric(slot, x, y),
        (Some(x), None) => diff_numeric(slot, x, 0.0),
        (None, Some(y)) => diff_numeric(slot, 0.0, y),
        (None, None) => FieldOutcome::Drop,
    }
}

fn numeric(v: Option<&RecordValue>) -> Option<f64> {
    match v {
        Some(RecordValue::Int(i)) => Some(*i as f64),
        Some(RecordValue::Float(f)) => Some(*f),
        _ => None,
    }
}

/// Int 值取 i64（Float 向零截断，对齐 Go int64 字段槽位）。
fn int64_of(v: Option<&RecordValue>) -> i64 {
    match v {
        Some(RecordValue::Int(i)) => *i,
        Some(RecordValue::Float(f)) => *f as i64,
        _ => 0,
    }
}

/// 两侧比较（Int×Int 直接 i64 比较；其余按 f64）。
fn value_less(a: &RecordValue, b: &RecordValue) -> bool {
    match (a, b) {
        (RecordValue::Int(x), RecordValue::Int(y)) => x < y,
        _ => numeric(Some(a)).unwrap_or(0.0) < numeric(Some(b)).unwrap_or(0.0),
    }
}

fn diff_numeric(slot: Slot, x: f64, y: f64) -> FieldOutcome {
    match slot {
        Slot::Float => {
            let diff = x - y;
            if round_to_two_decimal(diff) == 0.0 {
                FieldOutcome::Drop
            } else {
                FieldOutcome::Changed(RecordValue::Float(diff))
            }
        }
        Slot::Int | Slot::Id => {
            let diff = (x as i64).wrapping_sub(y as i64);
            if diff != 0 {
                FieldOutcome::Changed(RecordValue::Int(diff))
            } else {
                FieldOutcome::Drop
            }
        }
    }
}

/// 投影值口径编码（bt/dc 为 int 系：Float 向零截断为 Int；Int 原样不经 f64）。
pub(crate) fn encode_projected(family: &str, v: RecordValue) -> RecordValue {
    if matches!(family, "bt" | "dc") {
        return match v {
            RecordValue::Float(f) => RecordValue::Int(f as i64),
            other => other,
        };
    }
    v
}

/// 非数值判定（Missing/Unknown/Unavailable/Str：跳过数值运算）。
fn non_numeric(v: Option<&RecordValue>) -> bool {
    matches!(
        v,
        Some(
            RecordValue::Missing
                | RecordValue::Unknown
                | RecordValue::Unavailable
                | RecordValue::Str(_)
        )
    )
}

/// 单消息家族字段相减（subtractStruct/subtractMessage 语义）。
/// 返回保存字段（changed 字段 + ID 字段）；无 changed 字段返回 None（消息为 nil）。
fn subtract_fields(
    family: &str,
    path: &str,
    entity: &str,
    later: &BTreeMap<String, RecordValue>,
    earlier: &BTreeMap<String, RecordValue>,
    warnings: &mut Vec<ComparisonWarning>,
) -> Option<BTreeMap<String, RecordValue>> {
    let mut keys: Vec<&String> = later.keys().chain(earlier.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut out = BTreeMap::new();
    let mut changed = false;
    for key in keys {
        let (lv, ev) = (later.get(key), earlier.get(key));
        if non_numeric(lv) || non_numeric(ev) {
            warnings.push(ComparisonWarning::NonNumericOrMissing {
                path: format!("{path}.{key}"),
                entity: entity.to_string(),
                field: key.clone(),
            });
            continue;
        }
        match subtract_value(family, key, lv, ev) {
            FieldOutcome::Changed(v) => {
                changed = true;
                // 计数器回退：两侧同字段均存在且 later<earlier。
                if let (Some(l), Some(e)) = (lv, ev) {
                    if value_less(l, e) {
                        warnings.push(ComparisonWarning::CounterRegression {
                            path: format!("{path}.{key}"),
                            entity: entity.to_string(),
                            later: numeric(Some(l)).unwrap_or(0.0),
                            earlier: numeric(Some(e)).unwrap_or(0.0),
                        });
                    }
                }
                out.insert(key.clone(), encode_projected(family, v));
            }
            FieldOutcome::Preserved(v) => {
                out.insert(key.clone(), v);
            }
            FieldOutcome::Drop => {}
        }
    }
    if changed {
        Some(out)
    } else {
        None
    }
}

/// 标识键条目相减（subtractRepeatedMessage 语义）：仅 later 存在保留原值，
/// 仅 earlier 存在做零减；两侧存在走 subtractMessage（unchanged 条目不输出）。
fn subtract_entry(
    family: &str,
    path: &str,
    entity: &str,
    name: &str,
    later: Option<&RecordValue>,
    earlier: Option<&RecordValue>,
    warnings: &mut Vec<ComparisonWarning>,
) -> Option<RecordValue> {
    let entry_path = format!("{path}[{name}]");
    match (later, earlier) {
        (Some(l), Some(e)) => {
            if non_numeric(Some(l)) || non_numeric(Some(e)) {
                warnings.push(ComparisonWarning::NonNumericOrMissing {
                    path: entry_path,
                    entity: entity.to_string(),
                    field: name.to_string(),
                });
                return None;
            }
            match subtract_value(family, "count", Some(l), Some(e)) {
                FieldOutcome::Changed(v) => {
                    if value_less(l, e) {
                        warnings.push(ComparisonWarning::CounterRegression {
                            path: entry_path,
                            entity: entity.to_string(),
                            later: numeric(Some(l)).unwrap_or(0.0),
                            earlier: numeric(Some(e)).unwrap_or(0.0),
                        });
                    }
                    Some(encode_projected(family, v))
                }
                _ => None,
            }
        }
        // 仅 later 存在：保留原值（不相减）。
        (Some(l), None) if !non_numeric(Some(l)) => Some(l.clone()),
        // 仅 earlier 存在：零减 second（负值保留；不误报回退）。
        (None, Some(e)) if !non_numeric(Some(e)) => {
            match subtract_value(family, "count", None, Some(e)) {
                FieldOutcome::Changed(v) => Some(encode_projected(family, v)),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(crate) fn build_raw_record(
    source_id: &SourceId,
    entity_key: &str,
    metric: &str,
    values: BTreeMap<String, RecordValue>,
) -> StandardRecord {
    let scope = AggregationScope::since_charged();
    let semantic_owned: Vec<(String, String)> = values
        .iter()
        .map(|(k, v)| (k.clone(), format!("{v:?}")))
        .collect();
    let semantic: Vec<(&str, &str)> = semantic_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let record_id = record_id_v1(&RecordIdInputs {
        source_id,
        entry_name: None,
        byte_offset: None,
        line_no: None,
        record_kind: RecordKind::Aggregate,
        entity_key,
        metric_name: metric,
        scope_key: &scope.scope_key(),
        semantic: &semantic,
    });
    StandardRecord {
        id: record_id,
        order_key: CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: None,
            entity_key: EntityKey(entity_key.to_string()),
            record_kind: RecordKind::Aggregate,
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: *source_id,
            record_id,
        },
        scope,
        time: None,
        values,
        quality: Quality::measured(),
        warnings: Vec::new(),
    }
}

/// family 标识（metric `checkin.<tag>` → tag）。
fn family_of(metric: &str) -> &str {
    metric.strip_prefix("checkin.").unwrap_or(metric)
}

/// raw 实体键 `uid|<app_id>|<user>` → app_id。
fn entity_app_id(entity: &str) -> Option<i64> {
    let mut parts = entity.split('|');
    if parts.next()? != "uid" {
        return None;
    }
    parts.next()?.parse::<i64>().ok()
}

/// 冻结 app 匹配键（appID，checkin_delta.go:50-64）：uid<10000 用十进制 uid；
/// 否则优先非空 name，再 `UNKNOWN_<uid>`。
pub(crate) fn app_match_key(app_id: i64, name: &str) -> String {
    if app_id < 10000 {
        app_id.to_string()
    } else if !name.is_empty() {
        name.to_string()
    } else {
        format!("UNKNOWN_{app_id}")
    }
}

/// 侧内 appID → name：raw `checkin.uid` 载体（App.Child 集）包名升序 `|` 拼接
/// （processAppInfo 规则 5 回退）；无载体为空串 → 匹配键落 `UNKNOWN_<uid>`。
pub(crate) fn side_app_names(records: &[StandardRecord]) -> BTreeMap<i64, String> {
    let mut sets: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
    for r in records {
        if r.order_key.metric_name != "checkin.uid" {
            continue;
        }
        let (Some(RecordValue::Int(app_id)), Some(RecordValue::Str(pkg))) =
            (r.values.get("app_id"), r.values.get("package"))
        else {
            continue;
        };
        sets.entry(*app_id).or_default().insert(pkg.clone());
    }
    sets.into_iter()
        .map(|(id, set)| (id, set.into_iter().collect::<Vec<_>>().join("|")))
        .collect()
}

/// 聚合键：(metric, app 匹配键, 标识键条目)。
/// app 匹配键 = 冻结 appID（app-scoped 记录）或空串（system 级）；标识键条目 =
/// repeated 条目的 name/package/number（无条目为空串）。
type GroupKey = (String, String, String);

fn entry_of(values: &BTreeMap<String, RecordValue>) -> String {
    for k in ["name", "package", "number"] {
        match values.get(k) {
            Some(RecordValue::Str(s)) => return s.clone(),
            Some(RecordValue::Int(i)) => return i.to_string(),
            _ => {}
        }
    }
    String::new()
}

/// 侧聚合：(metric, app 匹配键, 条目) → [(entity, record)]（同键多实体按 entity 序）。
type Grouped<'a> = BTreeMap<GroupKey, Vec<(String, &'a StandardRecord)>>;

fn group<'a>(records: &'a [StandardRecord], names: &BTreeMap<i64, String>) -> Grouped<'a> {
    let mut out: Grouped<'a> = BTreeMap::new();
    for r in records {
        let family = family_of(&r.order_key.metric_name);
        if matches!(family, "vers" | "uid" | "pwi" | "csd" | "dsd") {
            continue;
        }
        let entity = &r.order_key.entity_key.0;
        let app_key = match entity_app_id(entity) {
            Some(app_id) => {
                app_match_key(app_id, names.get(&app_id).map(String::as_str).unwrap_or(""))
            }
            None => String::new(),
        };
        out.entry((
            r.order_key.metric_name.clone(),
            app_key,
            entry_of(&r.values),
        ))
        .or_default()
        .push((entity.clone(), r));
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}

/// 键内配对（subtractRepeatedMessage map 匹配语义）：同 entity 优先，余量按
/// entity 序 zip；未配对走单侧规则。Go map 遍历序不泄漏（确定性配对）。
fn pair_key<'a>(
    later: &[(String, &'a StandardRecord)],
    earlier: &[(String, &'a StandardRecord)],
) -> (
    Vec<(&'a StandardRecord, &'a StandardRecord)>,
    Vec<&'a StandardRecord>,
    Vec<&'a StandardRecord>,
) {
    let mut used = vec![false; earlier.len()];
    let mut paired = Vec::new();
    let mut rest_later: Vec<&'a StandardRecord> = Vec::new();
    for (entity, rec) in later {
        if let Some(i) = earlier
            .iter()
            .enumerate()
            .find(|(i, (e, _))| e == entity && !used[*i])
            .map(|(i, _)| i)
        {
            used[i] = true;
            paired.push((*rec, earlier[i].1));
        } else {
            rest_later.push(*rec);
        }
    }
    let mut rest_earlier: Vec<&'a StandardRecord> = Vec::new();
    for (i, (_, rec)) in earlier.iter().enumerate() {
        if !used[i] {
            rest_earlier.push(*rec);
        }
    }
    let n = rest_later.len().min(rest_earlier.len());
    for i in 0..n {
        paired.push((rest_later[i], rest_earlier[i]));
    }
    let only_later = rest_later[n..].to_vec();
    let only_earlier = rest_earlier[n..].to_vec();
    (paired, only_later, only_earlier)
}

/// 值 → 字符串词素（Str/Int 词素；其余空串 = Go getter 缺省）。
fn str_of(v: Option<&RecordValue>) -> String {
    match v {
        Some(RecordValue::Str(s)) => s.clone(),
        Some(RecordValue::Int(i)) => i.to_string(),
        _ => String::new(),
    }
}

/// subtractAppApk 非 nil 判定（checkin_delta.go:449-465）：Apk 差 = wakeups
/// 直接差非零（`p1.GetWakeups()-p2.GetWakeups() != 0`），或 Service repeated
/// 差非 nil（subtractRepeatedMessage：service_name 标识键；list1-only 条目
/// 原样入列即非 nil，list2-only 零减经 roundToTwoDecimal 门非零才入列，
/// 配对条目任一非 ID 字段 roundToTwoDecimal 差非零即 changed）。raw 域 child
/// 的 Apk = name==package 的 `checkin.apk` 行集（每行一条 Service；wakeups
/// 为 child 共享单值取行首值，缺省 0 = Go nil getter）。
fn subtract_app_apk_changed(
    later_rows: &[&BTreeMap<String, RecordValue>],
    earlier_rows: &[&BTreeMap<String, RecordValue>],
) -> bool {
    let wake = |rows: &[&BTreeMap<String, RecordValue>]| -> f64 {
        rows.first()
            .and_then(|m| numeric(m.get("wakeups")))
            .unwrap_or(0.0)
    };
    if wake(later_rows) != wake(earlier_rows) {
        return true;
    }
    fn index<'a>(
        rows: &[&'a BTreeMap<String, RecordValue>],
    ) -> BTreeMap<String, &'a BTreeMap<String, RecordValue>> {
        let mut out: BTreeMap<String, &'a BTreeMap<String, RecordValue>> = BTreeMap::new();
        for m in rows {
            // 无 service_name 的行不是 Service 条目（仅 wakeups 载体），不入列。
            if m.contains_key("service_name") {
                out.entry(str_of(m.get("service_name"))).or_insert(*m);
            }
        }
        out
    }
    let (lk, ek) = (index(later_rows), index(earlier_rows));
    for (k, l) in &lk {
        match ek.get(k) {
            // list1-only 条目原样入列（含零值条目）→ list 非 nil。
            None => return true,
            Some(e) => {
                let mut fields: Vec<&String> = l.keys().chain(e.keys()).collect();
                fields.sort();
                fields.dedup();
                for f in fields {
                    if is_id_field("apk", f) {
                        continue;
                    }
                    let (x, y) = (numeric(l.get(f)), numeric(e.get(f)));
                    let changed = match (x, y) {
                        (Some(x), Some(y)) => round_to_two_decimal(x - y) != 0.0,
                        (Some(x), None) => round_to_two_decimal(x) != 0.0,
                        (None, Some(y)) => round_to_two_decimal(0.0 - y) != 0.0,
                        (None, None) => false,
                    };
                    if changed {
                        return true;
                    }
                }
            }
        }
    }
    // list2-only 条目零减后过 roundToTwoDecimal 门才入列（subtractMessage(nil,
    // p2)：:719-724 与零值比、:652-655 `roundToTwoDecimal(0-y)==0` 抑制，
    // 0 值/近零条目不输出）。
    for (k, e) in &ek {
        if lk.contains_key(k) {
            continue;
        }
        let non_zero = e.iter().any(|(f, v)| {
            !is_id_field("apk", f)
                && numeric(Some(v)).is_some_and(|y| round_to_two_decimal(0.0 - y) != 0.0)
        });
        if non_zero {
            return true;
        }
    }
    false
}

/// subtractAppChild（checkin_delta.go:469-488）：双侧 changed 门——Name 不同或
/// version_code/version_name/Apk 均无变化时返回 **None**（Go 返回 nil，
/// `:407-441` 仅 diff 非 nil 才 append/置 changed；`:414-423,429-434` 单侧
/// 原样保留不经本函数）。changed 时输出合并值：标识值保留 first；
/// version_name = combineProtoStrings（双空省略、相同取一、不同 `l - e`）；
/// version_code 保留 first 原值（`d.VersionCode = p1.VersionCode`）。
fn merge_child_values(
    later: &BTreeMap<String, RecordValue>,
    earlier: &BTreeMap<String, RecordValue>,
    apk_changed: bool,
) -> Option<BTreeMap<String, RecordValue>> {
    if str_of(later.get("package")) != str_of(earlier.get("package")) {
        return None;
    }
    let changed = int64_of(later.get("version_code")) != int64_of(earlier.get("version_code"))
        || str_of(later.get("version_name")) != str_of(earlier.get("version_name"))
        || apk_changed;
    if !changed {
        return None;
    }
    let mut out = later.clone();
    let ln = str_of(later.get("version_name"));
    let en = str_of(earlier.get("version_name"));
    if ln.is_empty() && en.is_empty() {
        out.remove("version_name");
    } else if ln == en {
        out.insert("version_name".to_string(), RecordValue::Str(ln));
    } else {
        // combineProtoStrings（含 first 空串时 ` - second` 的冻结拼接口径）。
        out.insert(
            "version_name".to_string(),
            RecordValue::Str(format!("{ln} - {en}")),
        );
    }
    Some(out)
}

/// subtractController（checkin_delta.go:511-533）：idle/rx/power 与
/// monitored_rail_charge_consumed_mah（C1 rail 扩展键，P17）及 tx_<i>
/// （TxLevel.time_msec）均为 int64 直接有符号差（rail 同普通标量，无新算法）；
/// Tx 逐条 repeated 规则（仅 later 存在原样保留——含零值条目，list 非 nil 即
/// changed；仅 earlier 存在零减且 0 值条目不输出）；全部无变化返回 nil。
fn subtract_controller(
    path: &str,
    entity: &str,
    later: Option<&BTreeMap<String, RecordValue>>,
    earlier: Option<&BTreeMap<String, RecordValue>>,
    warnings: &mut Vec<ComparisonWarning>,
) -> Option<BTreeMap<String, RecordValue>> {
    if let (Some(l), None) = (later, earlier) {
        // c2 == nil → proto.Clone(c1)：整体原样保留。
        return Some(l.clone());
    }
    let empty = BTreeMap::new();
    let (l, e) = (later.unwrap_or(&empty), earlier.unwrap_or(&empty));
    let mut keys: Vec<&String> = l.keys().chain(e.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut out = BTreeMap::new();
    let mut changed = false;
    for key in keys {
        let (lv, ev) = (l.get(key), e.get(key));
        if non_numeric(lv) || non_numeric(ev) {
            warnings.push(ComparisonWarning::NonNumericOrMissing {
                path: format!("{path}.{key}"),
                entity: entity.to_string(),
                field: key.clone(),
            });
            continue;
        }
        let is_tx = key.starts_with("tx_");
        let (a, b) = (int64_of(lv), int64_of(ev));
        match (lv, ev) {
            (Some(x), Some(y)) => {
                let diff = a.wrapping_sub(b);
                if diff != 0 {
                    changed = true;
                    if value_less(x, y) {
                        warnings.push(ComparisonWarning::CounterRegression {
                            path: format!("{path}.{key}"),
                            entity: entity.to_string(),
                            later: a as f64,
                            earlier: b as f64,
                        });
                    }
                    out.insert(key.clone(), RecordValue::Int(diff));
                }
            }
            (Some(_), None) => {
                // 标量与零值差（0 不保存）；Tx 条目原样保留（subtractRepeatedMessage
                // list1-only 分支 append 原条目，list 非 nil → changed）。
                if is_tx {
                    out.insert(key.clone(), lv.cloned().unwrap());
                    changed = true;
                } else if a != 0 {
                    out.insert(key.clone(), RecordValue::Int(a));
                    changed = true;
                }
            }
            (None, Some(y)) => {
                // 零减 second（subtractMessage(nil, p2)：0 值条目无变化不输出）。
                let diff = 0i64.wrapping_sub(b);
                if diff != 0 {
                    changed = true;
                    if !non_numeric(Some(y)) && value_less(&RecordValue::Int(0), y) {
                        warnings.push(ComparisonWarning::CounterRegression {
                            path: format!("{path}.{key}"),
                            entity: entity.to_string(),
                            later: 0.0,
                            earlier: b as f64,
                        });
                    }
                    out.insert(key.clone(), RecordValue::Int(diff));
                }
            }
            (None, None) => {}
        }
    }
    if changed {
        Some(out)
    } else {
        None
    }
}

/// child/head（subtractApp :407-441、subtractAppChild :469-488）：`checkin.uid`
/// 载体 = App.Child 身份载体（values["head"]==Int(1) 标记 head child）；按
/// (app 匹配键, package) 匹配。双侧配对走 subtractAppChild **changed 门**
/// （Name 差 / version_code 差 / version_name 差 / Apk 差（subtractAppApk
/// :449-465）任一非 nil 才输出合并值；均无变化返回 nil **不输出**）；
/// 仅单侧**原样保留**（:414-423 child、:429-434 head；不零减、不取负）。
fn subtract_children(
    later: &[StandardRecord],
    earlier: &[StandardRecord],
    later_names: &BTreeMap<i64, String>,
    earlier_names: &BTreeMap<i64, String>,
    source_id: &SourceId,
) -> Vec<StandardRecord> {
    #[allow(clippy::type_complexity)]
    fn index<'a>(
        recs: &'a [StandardRecord],
        names: &BTreeMap<i64, String>,
    ) -> (
        BTreeMap<(String, String), &'a StandardRecord>,
        BTreeMap<String, &'a StandardRecord>,
    ) {
        let mut children = BTreeMap::new();
        let mut heads = BTreeMap::new();
        for r in recs {
            if r.order_key.metric_name != "checkin.uid" {
                continue;
            }
            let app_id = match r.values.get("app_id") {
                Some(RecordValue::Int(i)) => *i,
                _ => continue,
            };
            let key = app_match_key(app_id, names.get(&app_id).map(String::as_str).unwrap_or(""));
            if matches!(r.values.get("head"), Some(RecordValue::Int(1))) {
                heads.insert(key, r);
            } else {
                let pkg = match r.values.get("package") {
                    Some(RecordValue::Str(s)) => s.clone(),
                    _ => continue,
                };
                children.insert((key, pkg), r);
            }
        }
        (children, heads)
    }
    /// child 的 Apk 行集（`checkin.apk`，name==package 且 app 匹配键一致；
    /// parseChildApk 按 child name 挂 Child.Apk，checkin_parse.go:1434-1488）。
    fn apk_rows<'a>(
        recs: &'a [StandardRecord],
        names: &BTreeMap<i64, String>,
        app_key: &str,
        pkg: &str,
    ) -> Vec<&'a BTreeMap<String, RecordValue>> {
        recs.iter()
            .filter(|r| r.order_key.metric_name == "checkin.apk")
            .filter(|r| {
                let row_pkg = match r.values.get("name") {
                    Some(RecordValue::Str(s)) => s.as_str(),
                    _ => return false,
                };
                let Some(app_id) = entity_app_id(&r.order_key.entity_key.0) else {
                    return false;
                };
                let key =
                    app_match_key(app_id, names.get(&app_id).map(String::as_str).unwrap_or(""));
                row_pkg == pkg && key == app_key
            })
            .map(|r| &r.values)
            .collect()
    }
    let (lc, lh) = index(later, later_names);
    let (ec, eh) = index(earlier, earlier_names);
    let mut out = Vec::new();

    // child：按 (app 匹配键, package) 匹配。
    let mut keys: Vec<&(String, String)> = lc.keys().chain(ec.keys()).collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let (l, e) = (lc.get(key), ec.get(key));
        let merged = match (l, e) {
            (Some(l), Some(e)) => {
                let (app_key, pkg) = key;
                let apk_changed = subtract_app_apk_changed(
                    &apk_rows(later, later_names, app_key, pkg),
                    &apk_rows(earlier, earlier_names, app_key, pkg),
                );
                // 双侧 changed 门：无变化（含 Apk 差）返回 nil → 不输出。
                match merge_child_values(&l.values, &e.values, apk_changed) {
                    Some(merged) => merged,
                    None => continue,
                }
            }
            (Some(l), None) => l.values.clone(),
            (None, Some(e)) => e.values.clone(),
            (None, None) => continue,
        };
        let entity = l.or(e).map(|r| r.order_key.entity_key.0.clone()).unwrap();
        out.push(build_raw_record(source_id, &entity, "checkin.uid", merged));
    }

    // head child：按 app 匹配键配对（h1/h2 任一存在即处理）。
    let mut hkeys: Vec<&String> = lh.keys().chain(eh.keys()).collect();
    hkeys.sort();
    hkeys.dedup();
    for key in hkeys {
        let (l, e) = (lh.get(key), eh.get(key));
        let merged = match (l, e) {
            (Some(l), Some(e)) => {
                let pkg = str_of(l.values.get("package"));
                let apk_changed = subtract_app_apk_changed(
                    &apk_rows(later, later_names, key, &pkg),
                    &apk_rows(earlier, earlier_names, key, &pkg),
                );
                match merge_child_values(&l.values, &e.values, apk_changed) {
                    Some(merged) => merged,
                    None => continue,
                }
            }
            (Some(l), None) => l.values.clone(),
            (None, Some(e)) => e.values.clone(),
            (None, None) => continue,
        };
        let entity = l.or(e).map(|r| r.order_key.entity_key.0.clone()).unwrap();
        out.push(build_raw_record(source_id, &entity, "checkin.uid", merged));
    }
    out
}

/// 同设备同起点 delta：later-earlier，含锚点四写与 step 后缀。
///
/// 锚点四写（checkin_delta.go:87-95）从 later/earlier 原始数据计算并应用：
/// start_clock=earlier.start_clock+int64(earlier.total_realtime)、
/// start_time_usec=start_clock*1000、end=later.end（raw meta 载体
/// `end_time_usec`，缺省 0 = 冻结本地 lane 值）、capacity=later 自身
/// PowerUseSummary.battery_capacity_mah（无 pws 载体取冻结零值）。
pub fn delta_records(
    later: &[StandardRecord],
    earlier: &[StandardRecord],
    same_start: bool,
    source_id: &SourceId,
) -> DeltaOutput {
    let mut warnings = Vec::new();
    let mut records: Vec<StandardRecord> = Vec::new();
    let later_names = side_app_names(later);
    let earlier_names = side_app_names(earlier);
    let later_g = group(later, &later_names);
    let earlier_g = group(earlier, &earlier_names);

    // carried：vers（meta 载体）——ID 语义原样保留。
    {
        let src = later
            .iter()
            .chain(earlier.iter())
            .find(|r| r.order_key.metric_name == "checkin.vers");
        if let Some(src) = src {
            records.push(build_raw_record(
                source_id,
                &src.order_key.entity_key.0,
                &src.order_key.metric_name,
                src.values.clone(),
            ));
        }
    }

    // carried：uid（App 身份载体）——child/head 特判（subtractAppChild changed 门，
    // 双侧无变化不输出）。
    records.extend(subtract_children(
        later,
        earlier,
        &later_names,
        &earlier_names,
        source_id,
    ));

    // 单消息家族（bt/dc/ua/…）：字段相减；ua 的 per-position 键即标识键条目；
    // controller 家族走 subtractController 特判；标识键条目单侧按
    // subtractRepeatedMessage 语义（仅 later 原样保留、仅 earlier 零减）。
    let mut keys: Vec<&GroupKey> = later_g.keys().chain(earlier_g.keys()).collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let (metric, _app_key, entry) = key;
        let family = family_of(metric);
        let path = format!("checkin.{family}");
        let repeated = !entry.is_empty();
        let (lp, ep) = (later_g.get(key), earlier_g.get(key));
        let (paired, only_later, only_earlier) = pair_key(
            lp.map(|v| v.as_slice()).unwrap_or(&[]),
            ep.map(|v| v.as_slice()).unwrap_or(&[]),
        );
        let mut subtract = |l: Option<&BTreeMap<String, RecordValue>>,
                            e: Option<&BTreeMap<String, RecordValue>>,
                            entity: &str|
         -> Option<BTreeMap<String, RecordValue>> {
            match family {
                "ua" => subtract_ua(l, e, entity, &mut warnings),
                f if is_controller_family(f) => {
                    subtract_controller(&path, entity, l, e, &mut warnings)
                }
                _ => {
                    let empty = BTreeMap::new();
                    match (l, e, repeated) {
                        // 标识键条目仅 later 存在：原样保留（list1-only append）。
                        (Some(lv), None, true) => Some(lv.clone()),
                        // 仅 earlier 存在：零减 second（subtractMessage(nil, p2)）。
                        (None, Some(ev), true) => {
                            subtract_fields(family, &path, entity, &empty, ev, &mut warnings)
                        }
                        _ => subtract_fields(
                            family,
                            &path,
                            entity,
                            l.unwrap_or(&empty),
                            e.unwrap_or(&empty),
                            &mut warnings,
                        ),
                    }
                }
            }
        };
        for (l, e) in &paired {
            let entity = l.order_key.entity_key.0.clone();
            if let Some(out) = subtract(Some(&l.values), Some(&e.values), &entity) {
                records.push(build_raw_record(source_id, &entity, metric, out));
            }
        }
        for l in only_later {
            let entity = l.order_key.entity_key.0.clone();
            if let Some(out) = subtract(Some(&l.values), None, &entity) {
                records.push(build_raw_record(source_id, &entity, metric, out));
            }
        }
        for e in only_earlier {
            let entity = e.order_key.entity_key.0.clone();
            if let Some(out) = subtract(None, Some(&e.values), &entity) {
                records.push(build_raw_record(source_id, &entity, metric, out));
            }
        }
    }

    // pwi（PowerUseItem 重复条目 + APP 汇总；差存活名供 power.use.* 过滤）。
    let mut power_item_names: BTreeSet<String> = BTreeSet::new();
    {
        let collect = |recs: &[StandardRecord]| -> BTreeMap<String, f64> {
            let mut map: BTreeMap<String, f64> = BTreeMap::new();
            let mut app_sum = 0.0;
            for r in recs
                .iter()
                .filter(|r| r.order_key.metric_name == "checkin.pwi")
            {
                let name = match r.values.get("name") {
                    Some(RecordValue::Str(s)) => s.clone(),
                    _ => continue,
                };
                let power = match r
                    .values
                    .get("computed_power_mah")
                    .and_then(|v| numeric(Some(v)))
                {
                    Some(p) => p,
                    None => continue,
                };
                if name == "uid" {
                    app_sum += power;
                } else {
                    map.insert(name, power);
                }
            }
            map.insert("APP".to_string(), app_sum);
            map
        };
        let (lm, em) = (collect(later), collect(earlier));
        let mut names: Vec<String> = lm.keys().chain(em.keys()).cloned().collect();
        names.sort();
        names.dedup();
        for name in names {
            let l = lm.get(&name).map(|x| RecordValue::Float(*x));
            let e = em.get(&name).map(|x| RecordValue::Float(*x));
            if let Some(v) = subtract_entry(
                "pwi",
                "system.power_use_item",
                "",
                &name,
                l.as_ref(),
                e.as_ref(),
                &mut warnings,
            ) {
                power_item_names.insert(name.clone());
                let mut values = BTreeMap::new();
                values.insert("name".to_string(), RecordValue::Str(name));
                values.insert("computed_power_mah".to_string(), v);
                records.push(build_raw_record(source_id, "", "checkin.pwi", values));
            }
        }
    }

    // 锚点四写初值（非同起点不覆写；本地 lane 缺省 = 冻结值 0/0）。
    let mut anchors = SameStartAnchors {
        start_clock_msec: 0,
        start_time_usec: 0,
        end_time_usec: 0,
        battery_capacity_mah: 0.0,
    };
    if same_start {
        fn step_rows<'a>(
            recs: &'a [StandardRecord],
            metric: &str,
        ) -> Vec<&'a BTreeMap<String, RecordValue>> {
            recs.iter()
                .filter(|r| r.order_key.metric_name == metric)
                .map(|r| &r.values)
                .collect()
        }
        for metric in ["checkin.csd", "checkin.dsd"] {
            let mut l = step_rows(later, metric);
            let mut e = step_rows(earlier, metric);
            // wire 逆序 → Go 序（postProcessSystem 整表反转）。
            l.reverse();
            e.reverse();
            let (longer, shorter) = if l.len() > e.len() {
                (l, e.len())
            } else if e.len() > l.len() {
                (e, l.len())
            } else {
                continue;
            };
            for values in &longer[shorter..] {
                records.push(build_raw_record(source_id, "", metric, (*values).clone()));
            }
        }
        // 同起点四写（checkin_delta.go:87-95）：从 later/earlier 原始数据计算。
        let num = |recs: &[StandardRecord], metric: &str, field: &str| -> i64 {
            recs.iter()
                .find(|r| r.order_key.metric_name == metric)
                .and_then(|r| r.values.get(field))
                .map(|v| int64_of(Some(v)))
                .unwrap_or(0)
        };
        // start_clock/start_time_usec ← earlier（second）的 bt。
        let start_clock = num(earlier, "checkin.bt", "start_clock_time_msec").wrapping_add(num(
            earlier,
            "checkin.bt",
            "total_realtime_msec",
        ));
        anchors.start_clock_msec = start_clock;
        anchors.start_time_usec = start_clock.wrapping_mul(1000);
        // end ← later.end（raw meta 载体 `end_time_usec`；缺省 0 = 冻结本地 lane）。
        anchors.end_time_usec = num(later, "checkin.vers", "end_time_usec");
        // capacity ← later 自身 PowerUseSummary.battery_capacity_mah。
        anchors.battery_capacity_mah = later
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.pws")
            .and_then(|r| r.values.get("battery_capacity_mah"))
            .and_then(|v| numeric(Some(v)))
            .unwrap_or(0.0);

        // 应用四写（对齐 d.System.Battery.StartClockTimeMsec / d.StartTimeUsec /
        // d.EndTimeUsec / d.System.PowerUseSummary.BatteryCapacityMah）。
        // 1. bt 记录覆写 start_clock（start_time_usec 经投影 time_us=start_clock*1000 外显）。
        if let Some(r) = records
            .iter_mut()
            .find(|r| r.order_key.metric_name == "checkin.bt")
        {
            r.values.insert(
                "start_clock_time_msec".to_string(),
                RecordValue::Int(start_clock),
            );
        } else {
            let mut values = BTreeMap::new();
            values.insert(
                "start_clock_time_msec".to_string(),
                RecordValue::Int(start_clock),
            );
            records.push(build_raw_record(source_id, "", "checkin.bt", values));
        }
        // 2/3. meta 载体写 start_time_usec / end_time_usec（top-level 两写）。
        if let Some(r) = records
            .iter_mut()
            .find(|r| r.order_key.metric_name == "checkin.vers")
        {
            r.values.insert(
                "start_time_usec".to_string(),
                RecordValue::Int(anchors.start_time_usec),
            );
            r.values.insert(
                "end_time_usec".to_string(),
                RecordValue::Int(anchors.end_time_usec),
            );
        } else {
            let mut values = BTreeMap::new();
            values.insert(
                "start_time_usec".to_string(),
                RecordValue::Int(anchors.start_time_usec),
            );
            values.insert(
                "end_time_usec".to_string(),
                RecordValue::Int(anchors.end_time_usec),
            );
            records.push(build_raw_record(source_id, "", "checkin.vers", values));
        }
        // 4. pws 载体写 battery_capacity_mah=later（无 pws 差也建载体）。
        if let Some(r) = records
            .iter_mut()
            .find(|r| r.order_key.metric_name == "checkin.pws")
        {
            r.values.insert(
                "battery_capacity_mah".to_string(),
                RecordValue::Float(anchors.battery_capacity_mah),
            );
        } else {
            let mut values = BTreeMap::new();
            values.insert(
                "battery_capacity_mah".to_string(),
                RecordValue::Float(anchors.battery_capacity_mah),
            );
            records.push(build_raw_record(source_id, "", "checkin.pws", values));
        }
    }

    // 输出保持构造序（vers/uid → 单消息家族 → pwi → step Go 序 → 锚点写）；
    // 投影层自身按规范排序键排序，raw 序不外泄。
    DeltaOutput {
        records,
        power_item_names,
        anchors,
        warnings,
    }
}

/// controller 家族（subtractController 语义域；gble 形态同 ControllerActivity）。
fn is_controller_family(family: &str) -> bool {
    matches!(family, "ble" | "mcd" | "wfcd" | "gmcd" | "gwfcd" | "gble")
}

/// ua（App.UserActivity repeated）：uid 为标识；per-position 键逐条 subtractEntry。
fn subtract_ua(
    l: Option<&BTreeMap<String, RecordValue>>,
    e: Option<&BTreeMap<String, RecordValue>>,
    entity: &str,
    warnings: &mut Vec<ComparisonWarning>,
) -> Option<BTreeMap<String, RecordValue>> {
    let mut out = BTreeMap::new();
    // uid 为身份字段：ID 保留规则。
    let uid = match subtract_value(
        "ua",
        "uid",
        l.and_then(|m| m.get("uid")),
        e.and_then(|m| m.get("uid")),
    ) {
        FieldOutcome::Preserved(v) | FieldOutcome::Changed(v) => Some(v),
        FieldOutcome::Drop => None,
    };
    if let Some(v) = uid {
        out.insert("uid".to_string(), v);
    }
    let mut names: Vec<String> = Vec::new();
    if let Some(m) = l {
        names.extend(m.keys().cloned());
    }
    if let Some(m) = e {
        names.extend(m.keys().cloned());
    }
    names.retain(|k| k != "uid");
    names.sort();
    names.dedup();
    let mut changed = false;
    for name in names {
        if let Some(v) = subtract_entry(
            "ua",
            "app.user_activity",
            entity,
            &name,
            l.and_then(|m| m.get(&name)),
            e.and_then(|m| m.get(&name)),
            warnings,
        ) {
            changed = true;
            out.insert(name, v);
        }
    }
    if changed {
        Some(out)
    } else {
        None
    }
}
