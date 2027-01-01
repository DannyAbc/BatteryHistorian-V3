//! findings/v1（P32／价值层最小面，路线 §5；Design §3.3/§3.5/§14）。
//!
//! 形态＝**结构化异常信号＋证据引用**（非规则引擎 DSL、非断言式因果）：
//! - A 类规则（聚合值比较）先行：A-FG-OFFSCREEN（前台服务隐形耗电）／
//!   A-KWL-LONG（WakeLock 超长）／A-DOZE-SHARE（Doze 叠加）；
//! - B 类规则 B1（P40，现有 records/v1 逐次记录；P36 设计 §4）：
//!   B-CHG-ANOMALY（充电步电平回落）／B-DSG-RAPID（相邻放电步快速掉电）／
//!   B-KWL-MAX（单次 partial wakelock 持有超长；B-KWL-HELD 折叠入 observed，D7）；
//! - 阈值默认取登记常量，可由统一 JSON 配置覆盖；实际阈值随规则元数据输出；
//! - 缺失不填 0、不猜值（ADR-D7）：前置不满足 → skipped 显式登记原因码；
//! - 确定性：无当前时间/随机 ID；finding_id 由稳定序派生（同输入同 ID）；
//! - records/v1 域 only（vendor 旁路不参与）；P37 物化：seal 时写 findings.json
//!   到 case（Design §3.1），读面优先物化（reader_findings），旧 case 无文件
//!   回退读时派生（兼容路径）；
//! - nature 一律 derived（工具确定性算法）；reason_code 复用 DERIVED_COMPUTATION。
//!
//! 观测时长口径（预演实证）：规则阈值用 battery.time.total_realtime_msec，
//! **不用 summary 窗口**（窗口含 checkin.meta/dumpstate 锚点，跨度失真）；
//! window 字段仅作上下文输出。

use std::collections::BTreeMap;
use std::path::Path;

use bh_query::AggNumber;
use bh_record::{RecordValue, StandardRecord};
use bh_store::CaseReader;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::rule_config::FindingsRuleConfig;
use crate::{analysis_window, OutputError, SummaryWindow};

/// 契约版本（findings/v1）。
pub const FINDINGS_SCHEMA_VERSION: &str = "findings/v1";
/// findings 默认上限（超出截断，truncated=true）。
pub const MAX_FINDINGS: usize = 64;
/// CLI 可配置 findings 上限的最大值。
pub const MAX_FINDINGS_LIMIT: usize = 10_000;
/// 单 finding 证据 record ID 上限。
pub const FINDING_EVIDENCE_LIMIT: usize = 8;

/// A-FG-OFFSCREEN：最小前台时长（ms；低于此值不报，避免噪声）。
pub const FG_MIN_FOREGROUND_MSEC: i64 = 60_000;
/// A-KWL-LONG：最小 wakelock 时长（ms；绝对下限）。
pub const KWL_MIN_WAKELOCK_MSEC: i64 = 1_800_000;
/// A-DOZE-SHARE：最小 doze 百分点。
pub const DOZE_MIN_PCT: f64 = 20.0;
/// A-DOZE-SHARE：最小 doze mAh 占比（light+deep 相对 total_mah）。
pub const DOZE_MIN_MAH_SHARE: f64 = 0.10;

/// 规则 ID（登记常量）。
pub const RULE_A_FG: &str = "A-FG-OFFSCREEN";
/// 规则 ID（登记常量）。
pub const RULE_A_KWL: &str = "A-KWL-LONG";
/// 规则 ID（登记常量）。
pub const RULE_A_DOZE: &str = "A-DOZE-SHARE";

/// B-DSG-RAPID：相邻放电步最小掉电率（百分点/小时；启发式，D2）。
pub const DSG_MIN_RATE_PCT_PER_HOUR: f64 = 20.0;
/// B-DSG-RAPID：相邻放电步最小电平掉幅（百分点；启发式，D2）。
pub const DSG_MIN_DROP_PCT: f64 = 2.0;
/// B-DSG-RAPID：相邻放电步最小时距（ms；启发式，D2）。
pub const DSG_MIN_INTERVAL_MSEC: i64 = 60_000;
/// B-CHG-ANOMALY：相邻充电步最小电平回落（百分点；启发式，D2）。
pub const CHG_MIN_DROP_PCT: f64 = 1.0;
/// B-KWL-MAX：单次 partial wakelock 最小持有（ms；绝对下限，D3 首批）。
pub const KWL_MAX_MIN_SINGLE_HOLD_MSEC: i64 = 1_800_000;

/// 规则 ID（登记常量）。
pub const RULE_B_CHG: &str = "B-CHG-ANOMALY";
/// 规则 ID（登记常量）。
pub const RULE_B_DSG: &str = "B-DSG-RAPID";
/// 规则 ID（登记常量）。
pub const RULE_B_KWL: &str = "B-KWL-MAX";

/// case 身份摘要（确定性）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindingsCase {
    /// records.jsonl 内容 SHA-256（manifest 原样值）。
    pub records_sha256: String,
    /// 记录数。
    pub record_count: u64,
}

/// 规则声明（登记阈值随报告输出，供 AI 消费口径）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleDecl {
    /// 规则 ID。
    pub rule_id: String,
    /// 固定口径描述（启发式阈值·事实比较·非因果断言）。
    pub description: String,
    /// 登记阈值常量。
    pub thresholds: BTreeMap<String, AggNumber>,
}

/// 单条异常信号（事实比较＋证据引用；不携带自由因果文本）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    /// 确定性 ID："<rule_id>-<NNN>"（稳定序内每规则 001 起）。
    pub finding_id: String,
    /// 规则 ID（登记常量）。
    pub rule_id: String,
    /// 数据性质（一律 derived：工具确定性算法）。
    pub nature: String,
    /// 实体键（无实体为空串）。
    pub entity_key: String,
    /// 主 metric。
    pub metric_name: String,
    /// 观测值（记录原类型保真；派生值整型化）。
    pub observed: BTreeMap<String, AggNumber>,
    ///  applied 阈值。
    pub threshold: BTreeMap<String, AggNumber>,
    /// 证据 record ID（canonical 序，≤FINDING_EVIDENCE_LIMIT）。
    pub evidence_record_ids: Vec<String>,
    /// 登记原因码（DERIVED_COMPUTATION）。
    pub reason_code: String,
    /// 非数值语义维度（来源、归因范围等；severity 兼容保留，标准字段见顶层 severity）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<BTreeMap<String, String>>,
    /// 严重度档位（standard/mild；顶层标准字段，N-3）。由 dimensions["severity"]
    /// 经 normalize_finding_severity 提升；未分档规则为 None（不瞎填）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
}

/// 规则显式熔断（rules config enabled=0；原则5 独立开关）。
pub const RULE_DISABLED: &str = "RULE_DISABLED";

/// N-3：把 dimensions["severity"] 提升为顶层标准字段（dimensions 保留向后兼容）。
/// 已有顶层 severity 不覆盖；未分档规则保持 None。
pub fn normalize_finding_severity(f: &mut Finding) {
    if f.severity.is_none() {
        if let Some(s) = f.dimensions.as_ref().and_then(|d| d.get("severity")) {
            f.severity = Some(s.clone());
        }
    }
}

/// 严重度档位序（standard > mild > 未分档；取更严口径用）。
pub(crate) fn severity_rank(s: Option<&str>) -> u8 {
    match s {
        Some("standard") => 2,
        Some("mild") => 1,
        _ => 0,
    }
}

/// finding 当前严重度（顶层优先，dimensions 回退）。
pub(crate) fn finding_severity(f: &Finding) -> Option<&str> {
    f.severity.as_deref().or_else(|| {
        f.dimensions
            .as_ref()
            .and_then(|d| d.get("severity"))
            .map(|s| s.as_str())
    })
}

/// 真实锁名（P2-6）：values["name"] 优先；否则从 entity_key 提取
/// （kernel_wakelock|<name>／package|<pkg>|<uid>|<name>）；段数不足不猜。
pub(crate) fn lock_name_of(rec: &StandardRecord) -> Option<String> {
    if let Some(RecordValue::Str(name)) = rec.values.get("name") {
        if !name.is_empty() {
            return Some(name.clone());
        }
    }
    let entity = rec.order_key.entity_key.0.as_str();
    if entity.is_empty() {
        return None;
    }
    if let Some(rest) = entity.strip_prefix("kernel_wakelock|") {
        return (!rest.is_empty()).then(|| rest.to_string());
    }
    if entity.starts_with("package|") {
        let mut parts = entity.splitn(4, '|');
        parts.next();
        parts.next();
        parts.next();
        return parts
            .next()
            .filter(|name| !name.is_empty())
            .map(|name| name.to_string());
    }
    Some(entity.to_string())
}

/// 规则跳过（前置不满足；显式登记，不猜值）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkippedRule {
    /// 规则 ID。
    pub rule_id: String,
    /// 登记原因码（INSUFFICIENT_SAMPLES/PARTIAL_DATA）。
    pub reason_code: String,
    /// 固定模板说明（metric 名为登记常量，无自由数据文本）。
    pub detail: String,
}

/// findings/v1 报告。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "findings-v1",
    description = "bhistorian 异常信号报告（findings/v1，A 类聚合值比较规则；结构化信号＋证据引用，非因果断言）"
)]
pub struct FindingsReport {
    /// 报告版本，必须为 "findings/v1"。
    #[schemars(schema_with = "findings_version_schema")]
    pub schema_version: String,
    /// case 身份摘要。
    pub case: FindingsCase,
    /// 观测窗口（summary 口径；仅上下文，不参与规则阈值）。
    pub window: SummaryWindow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discharge_window: Option<crate::DischargeWindow>,
    /// 规则声明（6 项；A 类原序，B 类字典序追加）。
    pub rules: Vec<RuleDecl>,
    /// 异常信号（稳定序：rule_id/entity_key/metric_name/首证据 record_id；≤MAX_FINDINGS）。
    pub findings: Vec<Finding>,
    /// 跳过规则（rule_id 字典序；前置不满足显式登记）。
    pub skipped: Vec<SkippedRule>,
    /// 截断前匹配数量。
    #[serde(default)]
    pub matched_count: u64,
    /// 截断后实际输出数量。
    #[serde(default)]
    pub emitted_count: u64,
    /// 是否发生 findings 截断。
    pub truncated: bool,
}

fn findings_version_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
    use schemars::schema::{InstanceType, Metadata, SchemaObject};
    SchemaObject {
        instance_type: Some(InstanceType::String.into()),
        enum_values: Some(vec![serde_json::Value::String(
            FINDINGS_SCHEMA_VERSION.to_string(),
        )]),
        metadata: Some(Box::new(Metadata {
            description: Some("报告版本，必须为 \"findings/v1\"。".to_string()),
            ..Default::default()
        })),
        ..Default::default()
    }
    .into()
}

/// 记录数值（有限 f64；Int/Float 保真读取，缺失/非数值/非有限 → None）。
pub(crate) fn num_value(rec: &StandardRecord, key: &str) -> Option<f64> {
    match rec.values.get(key) {
        Some(RecordValue::Int(i)) => Some(*i as f64),
        Some(RecordValue::Float(f)) if f.is_finite() => Some(*f),
        _ => None,
    }
}

/// 记录值 → AggNumber（原类型保真）。
pub(crate) fn agg_value(rec: &StandardRecord, key: &str) -> Option<AggNumber> {
    match rec.values.get(key) {
        Some(RecordValue::Int(i)) => Some(AggNumber::Int(*i)),
        Some(RecordValue::Float(f)) if f.is_finite() => Some(AggNumber::Float(*f)),
        _ => None,
    }
}

/// 派生数值整型化（整值且在 i64 域 → Int，否则 Float；确定性）。
pub(crate) fn derived_num(v: f64) -> AggNumber {
    if v.fract() == 0.0 && v >= i64::MIN as f64 && v <= i64::MAX as f64 {
        AggNumber::Int(v as i64)
    } else {
        AggNumber::Float(v)
    }
}

pub(crate) fn skip(rule_id: &str, reason_code: &str, detail: String) -> SkippedRule {
    SkippedRule {
        rule_id: rule_id.to_string(),
        reason_code: reason_code.to_string(),
        detail,
    }
}

/// 原则5：显式熔断（enabled=0）的固定 skip 文案。
pub(crate) fn rule_disabled_detail(rule: &str) -> String {
    format!("rule {rule} disabled via rules config (enabled=0)")
}

/// 规则声明（固定口径；阈值常量登记）。
fn rule_decls(config: &FindingsRuleConfig) -> Vec<RuleDecl> {
    let mut fg = BTreeMap::new();
    fg.insert(
        "min_foreground_msec".to_string(),
        AggNumber::Int(config.fg_min_foreground),
    );
    let mut kwl = BTreeMap::new();
    kwl.insert(
        "min_wakelock_msec".to_string(),
        AggNumber::Int(config.kwl_min_wakelock),
    );
    let mut doze = BTreeMap::new();
    doze.insert(
        "min_doze_pct".to_string(),
        AggNumber::Float(config.doze_min_pct),
    );
    doze.insert(
        "min_doze_mah_share".to_string(),
        AggNumber::Float(config.doze_min_mah_share),
    );
    let mut chg = BTreeMap::new();
    chg.insert(
        "min_drop_pct".to_string(),
        AggNumber::Float(config.chg_min_drop),
    );
    let mut dsg = BTreeMap::new();
    dsg.insert(
        "min_drop_pct".to_string(),
        AggNumber::Float(config.dsg_min_drop),
    );
    dsg.insert(
        "min_interval_msec".to_string(),
        AggNumber::Int(config.dsg_min_interval),
    );
    dsg.insert(
        "min_rate_pct_per_hour".to_string(),
        AggNumber::Float(config.dsg_min_rate),
    );
    let mut bkwl = BTreeMap::new();
    bkwl.insert(
        "min_single_hold_msec".to_string(),
        AggNumber::Int(config.kwl_min_single_hold),
    );
    vec![
        RuleDecl {
            rule_id: RULE_A_FG.to_string(),
            description: "应用前台总时长超过亮屏时长且≥最小前台时长（启发式阈值·事实比较·非因果断言）"
                .to_string(),
            thresholds: fg,
        },
        RuleDecl {
            rule_id: RULE_A_KWL.to_string(),
            description: "内核 wakelock 单次最长持有超过绝对下限；无单次统计时显式 skip"
                .to_string(),
            thresholds: kwl,
        },
        RuleDecl {
            rule_id: RULE_A_DOZE.to_string(),
            description: "doze 百分点≥阈值且（有 light/deep 时）doze mAh 占比≥阈值（启发式阈值·事实比较·非因果断言）"
                .to_string(),
            thresholds: doze,
        },
        // P40：B 字典序追加（A 既有顺序不变，加性；findings 排序仍全规则稳定序）。
        RuleDecl {
            rule_id: RULE_B_CHG.to_string(),
            description: "case csd 仅含档位停留时长，本面显式 skip；充电异常由 history-findings 消费 BP/Bp/Bs 与相邻 Bl 时序评估"
                .to_string(),
            thresholds: chg,
        },
        RuleDecl {
            rule_id: RULE_B_DSG.to_string(),
            description: "case dsd 仅含档位停留时长，本面显式 skip；快速掉电由 history-findings 消费 BP/Bp/Bs 与相邻 Bl 时序评估"
                .to_string(),
            thresholds: dsg,
        },
        RuleDecl {
            rule_id: RULE_B_KWL.to_string(),
            description: "单次 partial wakelock 最长持有超过绝对下限（启发式阈值·事实比较·非因果断言）"
                .to_string(),
            thresholds: bkwl,
        },
    ]
}

/// csd/dsd 的 time_msec 是档位停留时长，不是可差分的时序时间戳。
/// case 投影没有 history Bl 时序，本面两条 step 规则显式不可评估；真实评估在 history-findings。
fn derive_step_rule(
    steps: &[&StandardRecord],
    metric: &str,
    rule_id: &str,
    enabled: bool,
    _findings: &mut Vec<Finding>,
    skipped: &mut Vec<SkippedRule>,
) {
    if !enabled {
        skipped.push(skip(rule_id, RULE_DISABLED, rule_disabled_detail(rule_id)));
        return;
    }
    let detail = if steps.is_empty() {
        format!("metric {metric} absent")
    } else {
        format!("{metric}.time_msec is dwell duration, not a chronological timestamp")
    };
    skipped.push(skip(rule_id, "INSUFFICIENT_SAMPLES", detail));
}

pub(crate) fn cap_findings(findings: &mut Vec<Finding>, max_findings: usize) -> (u64, u64, bool) {
    findings.sort_by(|a, b| {
        (
            &a.rule_id,
            &a.entity_key,
            &a.metric_name,
            a.evidence_record_ids.first(),
        )
            .cmp(&(
                &b.rule_id,
                &b.entity_key,
                &b.metric_name,
                b.evidence_record_ids.first(),
            ))
    });
    let mut counter: BTreeMap<&str, usize> = BTreeMap::new();
    for f in findings.iter_mut() {
        let n = counter.entry(f.rule_id.as_str()).or_insert(0);
        *n += 1;
        f.finding_id = format!("{}-{:03}", f.rule_id, n);
    }
    let matched = findings.len();
    if matched <= max_findings {
        return (matched as u64, matched as u64, false);
    }
    let severity = |f: &Finding| {
        if finding_severity(f) == Some("mild") {
            1u8
        } else {
            0u8
        }
    };
    let mut candidates: Vec<usize> = (0..matched).collect();
    candidates.sort_by_key(|i| (severity(&findings[*i]), *i));
    let mut selected: BTreeMap<usize, ()> = BTreeMap::new();
    let mut represented: BTreeMap<&str, ()> = BTreeMap::new();
    for i in &candidates {
        if selected.len() >= max_findings {
            break;
        }
        if represented
            .insert(findings[*i].rule_id.as_str(), ())
            .is_none()
        {
            selected.insert(*i, ());
        }
    }
    for i in candidates {
        if selected.len() >= max_findings {
            break;
        }
        selected.entry(i).or_insert(());
    }
    *findings = selected.into_keys().map(|i| findings[i].clone()).collect();
    (matched as u64, findings.len() as u64, true)
}

/// 从规范记录派生 findings（确定性；不依赖当前时间/随机数）。
pub fn derive_findings(records: &[StandardRecord], records_sha256: &str) -> FindingsReport {
    derive_findings_with_config(records, records_sha256, &FindingsRuleConfig::default())
}

pub fn derive_findings_with_config(
    records: &[StandardRecord],
    records_sha256: &str,
    config: &FindingsRuleConfig,
) -> FindingsReport {
    derive_findings_with_config_and_limit(records, records_sha256, config, MAX_FINDINGS)
}

pub fn derive_findings_with_config_and_limit(
    records: &[StandardRecord],
    records_sha256: &str,
    config: &FindingsRuleConfig,
    max_findings: usize,
) -> FindingsReport {
    let window = analysis_window(records);
    let mut findings: Vec<Finding> = Vec::new();
    let mut skipped: Vec<SkippedRule> = Vec::new();

    let by_metric = |m: &str| -> Vec<&StandardRecord> {
        records
            .iter()
            .filter(|r| r.order_key.metric_name == m)
            .collect()
    };
    let bt = by_metric("battery.time");
    let fg = by_metric("app.foreground");
    let kwl = by_metric("system.kernel_wakelock");
    let dc = by_metric("battery.discharge");

    // battery.time 单例（投影首条生效；canonical 序取首）。
    let bt_rec = bt.first().copied();
    let total_realtime = bt_rec
        .and_then(|r| num_value(r, "total_realtime_msec"))
        .filter(|v| *v >= 0.0);
    let screen_off = bt_rec
        .and_then(|r| num_value(r, "screen_off_realtime_msec"))
        .filter(|v| *v >= 0.0);

    // ── A-FG-OFFSCREEN ──
    if !config.fg_enabled {
        skipped.push(skip(
            RULE_A_FG,
            RULE_DISABLED,
            rule_disabled_detail(RULE_A_FG),
        ));
    } else if fg.is_empty() {
        skipped.push(skip(
            RULE_A_FG,
            "INSUFFICIENT_SAMPLES",
            "metric app.foreground absent".to_string(),
        ));
    } else {
        match (total_realtime, screen_off) {
            (Some(t), Some(so)) if t >= so => {
                let screen_on = t - so;
                let mut invalid = 0usize;
                for rec in &fg {
                    if num_value(rec, "count").is_some_and(|count| count == 0.0) {
                        invalid += 1;
                        continue;
                    }
                    match num_value(rec, "total_time_msec").filter(|v| *v >= 0.0) {
                        Some(fgt) if fgt > t => invalid += 1,
                        Some(fgt) if fgt > screen_on && fgt >= config.fg_min_foreground as f64 => {
                            let mut observed = BTreeMap::new();
                            observed.insert(
                                "total_time_msec".to_string(),
                                agg_value(rec, "total_time_msec").unwrap(),
                            );
                            observed.insert("screen_on_msec".to_string(), derived_num(screen_on));
                            if let Some(c) = agg_value(rec, "count") {
                                observed.insert("count".to_string(), c);
                            }
                            let mut threshold = BTreeMap::new();
                            threshold.insert(
                                "min_foreground_msec".to_string(),
                                AggNumber::Int(config.fg_min_foreground),
                            );
                            let mut evidence_refs: Vec<&StandardRecord> = vec![rec];
                            if let Some(b) = bt_rec {
                                evidence_refs.push(b);
                            }
                            evidence_refs.sort_by(|a, b| a.order_key.cmp(&b.order_key));
                            let evidence: Vec<String> = evidence_refs
                                .iter()
                                .map(|r| r.id.to_hex())
                                .take(FINDING_EVIDENCE_LIMIT)
                                .collect();
                            findings.push(Finding {
                                finding_id: String::new(),
                                rule_id: RULE_A_FG.to_string(),
                                nature: "derived".to_string(),
                                entity_key: rec.order_key.entity_key.0.clone(),
                                metric_name: rec.order_key.metric_name.clone(),
                                observed,
                                threshold,
                                evidence_record_ids: evidence,
                                reason_code: "DERIVED_COMPUTATION".to_string(),
                                dimensions: None,
                                severity: None,
                            });
                        }
                        Some(_) => {}
                        None => invalid += 1,
                    }
                }
                if invalid > 0 {
                    skipped.push(skip(
                        RULE_A_FG,
                        "PARTIAL_DATA",
                        format!("{invalid} app.foreground records with invalid total_time_msec"),
                    ));
                }
            }
            _ => skipped.push(skip(
                RULE_A_FG,
                "PARTIAL_DATA",
                "battery.time total_realtime_msec/screen_off_realtime_msec absent or invalid"
                    .to_string(),
            )),
        }
    }

    // ── A-KWL-LONG ──（只消费单次最长持有；累计 time_msec 不回答单次问题）
    if !config.kwl_enabled {
        skipped.push(skip(
            RULE_A_KWL,
            RULE_DISABLED,
            rule_disabled_detail(RULE_A_KWL),
        ));
    } else if kwl.is_empty() {
        skipped.push(skip(
            RULE_A_KWL,
            "INSUFFICIENT_SAMPLES",
            "metric system.kernel_wakelock absent".to_string(),
        ));
    } else {
        let mut invalid = 0usize;
        let mut evaluated = 0usize;
        for rec in &kwl {
            match num_value(rec, "max_duration_msec") {
                Some(v) if v >= 0.0 => {
                    evaluated += 1;
                    if v <= config.kwl_min_wakelock as f64 {
                        continue;
                    }
                    let mut observed = BTreeMap::new();
                    observed.insert(
                        "max_duration_msec".to_string(),
                        agg_value(rec, "max_duration_msec").unwrap(),
                    );
                    if let Some(c) = agg_value(rec, "count") {
                        observed.insert("count".to_string(), c);
                    }
                    // P2-6：duration_msec＝实际判定的单次最长持锁时长（非窗口总时长）；
                    // 窗口总时长另存 window_realtime_msec 仅作上下文。
                    observed.insert(
                        "duration_msec".to_string(),
                        agg_value(rec, "max_duration_msec").unwrap(),
                    );
                    observed.insert(
                        "lock_hold_duration_msec".to_string(),
                        agg_value(rec, "max_duration_msec").unwrap(),
                    );
                    if let Some(d) = total_realtime {
                        observed.insert("window_realtime_msec".to_string(), derived_num(d));
                    }
                    let mut threshold = BTreeMap::new();
                    threshold.insert(
                        "min_wakelock_msec".to_string(),
                        AggNumber::Int(config.kwl_min_wakelock),
                    );
                    threshold.insert(
                        "applied_threshold_msec".to_string(),
                        AggNumber::Int(config.kwl_min_wakelock),
                    );
                    findings.push(Finding {
                        finding_id: String::new(),
                        rule_id: RULE_A_KWL.to_string(),
                        nature: "derived".to_string(),
                        entity_key: rec.order_key.entity_key.0.clone(),
                        metric_name: rec.order_key.metric_name.clone(),
                        observed,
                        threshold,
                        evidence_record_ids: vec![rec.id.to_hex()],
                        reason_code: "DERIVED_COMPUTATION".to_string(),
                        dimensions: lock_name_of(rec)
                            .map(|name| BTreeMap::from([("lock_name".to_string(), name)])),
                        severity: None,
                    });
                }
                _ => invalid += 1,
            }
        }
        if evaluated == 0 {
            skipped.push(skip(
                RULE_A_KWL,
                "INSUFFICIENT_SAMPLES",
                "system.kernel_wakelock max_duration_msec absent or untracked (-1)".to_string(),
            ));
        } else if invalid > 0 {
            skipped.push(skip(
                RULE_A_KWL,
                "PARTIAL_DATA",
                format!("{invalid} system.kernel_wakelock records without single-hold maximum"),
            ));
        }
    }

    // ── A-DOZE-SHARE ──
    if !config.doze_enabled {
        skipped.push(skip(
            RULE_A_DOZE,
            RULE_DISABLED,
            rule_disabled_detail(RULE_A_DOZE),
        ));
    } else {
        match dc.first() {
            None => skipped.push(skip(
                RULE_A_DOZE,
                "INSUFFICIENT_SAMPLES",
                "metric battery.discharge absent".to_string(),
            )),
            Some(rec) => {
                let pct_present = rec.values.contains_key("screen_doze_pct");
                match num_value(rec, "screen_doze_pct").filter(|v| *v >= 0.0) {
                    None => skipped.push(skip(
                        RULE_A_DOZE,
                        if pct_present {
                            "PARTIAL_DATA"
                        } else {
                            "INSUFFICIENT_SAMPLES"
                        },
                        "battery.discharge screen_doze_pct absent or invalid".to_string(),
                    )),
                    Some(pct) if pct >= config.doze_min_pct => {
                        let total_mah = num_value(rec, "total_mah").filter(|v| *v > 0.0);
                        let light = num_value(rec, "total_mah_light_doze").filter(|v| *v >= 0.0);
                        let deep = num_value(rec, "total_mah_deep_doze").filter(|v| *v >= 0.0);
                        let doze_mah = match (light, deep) {
                            (Some(l), Some(d)) => Some(l + d).filter(|v| v.is_finite()),
                            _ => None,
                        };
                        // light/deep/total 全在 → mAh 占比判定；否则（v27 语义）pct 单独判定。
                        let fires = match (total_mah, doze_mah) {
                            (Some(tm), Some(dz)) => dz >= config.doze_min_mah_share * tm,
                            _ => true,
                        };
                        if fires {
                            let mut observed = BTreeMap::new();
                            observed.insert(
                                "screen_doze_pct".to_string(),
                                agg_value(rec, "screen_doze_pct").unwrap(),
                            );
                            if let Some(tm) = agg_value(rec, "total_mah") {
                                observed.insert("total_mah".to_string(), tm);
                            }
                            if let Some(dz) = doze_mah {
                                observed.insert("doze_mah".to_string(), derived_num(dz));
                            }
                            let mut threshold = BTreeMap::new();
                            threshold.insert(
                                "min_doze_pct".to_string(),
                                AggNumber::Float(config.doze_min_pct),
                            );
                            threshold.insert(
                                "min_doze_mah_share".to_string(),
                                AggNumber::Float(config.doze_min_mah_share),
                            );
                            findings.push(Finding {
                                finding_id: String::new(),
                                rule_id: RULE_A_DOZE.to_string(),
                                nature: "derived".to_string(),
                                entity_key: rec.order_key.entity_key.0.clone(),
                                metric_name: rec.order_key.metric_name.clone(),
                                observed,
                                threshold,
                                evidence_record_ids: vec![rec.id.to_hex()],
                                reason_code: "DERIVED_COMPUTATION".to_string(),
                                dimensions: None,
                                severity: None,
                            });
                        }
                    }
                    Some(_) => {}
                }
            }
        }
    }

    // ── B1（P40）：逐次记录规则（现有 records/v1；P36 设计 §4）──
    // csd/dsd 是档位停留直方图；没有时序时间戳，step 规则只登记不可评估。
    let dsd = by_metric("system.discharge_step");
    let csd = by_metric("system.charge_step");
    let wl = by_metric("app.wakelock");
    derive_step_rule(
        &dsd,
        "system.discharge_step",
        RULE_B_DSG,
        config.dsg_enabled,
        &mut findings,
        &mut skipped,
    );
    derive_step_rule(
        &csd,
        "system.charge_step",
        RULE_B_CHG,
        config.chg_enabled,
        &mut findings,
        &mut skipped,
    );

    // ── B-KWL-MAX ──（per-app 单次持有极值；D3 绝对下限；D7 折叠 B-KWL-HELD）
    if !config.bkwl_enabled {
        skipped.push(skip(
            RULE_B_KWL,
            RULE_DISABLED,
            rule_disabled_detail(RULE_B_KWL),
        ));
    } else if wl.is_empty() {
        skipped.push(skip(
            RULE_B_KWL,
            "INSUFFICIENT_SAMPLES",
            "metric app.wakelock absent".to_string(),
        ));
    } else if !wl
        .iter()
        .any(|r| r.values.contains_key("partial_max_duration_msec"))
    {
        skipped.push(skip(
            RULE_B_KWL,
            "INSUFFICIENT_SAMPLES",
            "partial_max_duration_msec missing in input records".to_string(),
        ));
    } else {
        let mut invalid = 0usize;
        for rec in &wl {
            match num_value(rec, "partial_max_duration_msec") {
                Some(v) if v >= 0.0 && v > config.kwl_min_single_hold as f64 => {
                    let mut observed = BTreeMap::new();
                    observed.insert(
                        "partial_max_duration_msec".to_string(),
                        agg_value(rec, "partial_max_duration_msec").unwrap(),
                    );
                    if let Some(c) = agg_value(rec, "partial_current_duration_msec") {
                        observed.insert("partial_current_duration_msec".to_string(), c);
                    }
                    // P2-6：duration_msec＝实际判定的单次最长 partial 持锁时长（非窗口总时长）。
                    observed.insert(
                        "duration_msec".to_string(),
                        agg_value(rec, "partial_max_duration_msec").unwrap(),
                    );
                    observed.insert(
                        "lock_hold_duration_msec".to_string(),
                        agg_value(rec, "partial_max_duration_msec").unwrap(),
                    );
                    if let Some(d) = total_realtime {
                        observed.insert("window_realtime_msec".to_string(), derived_num(d));
                    }
                    let mut threshold = BTreeMap::new();
                    threshold.insert(
                        "min_single_hold_msec".to_string(),
                        AggNumber::Int(config.kwl_min_single_hold),
                    );
                    threshold.insert(
                        "applied_threshold_msec".to_string(),
                        AggNumber::Int(config.kwl_min_single_hold),
                    );
                    let mut evidence_refs: Vec<&StandardRecord> = vec![rec];
                    if total_realtime.is_some() {
                        if let Some(b) = bt_rec {
                            evidence_refs.push(b);
                        }
                    }
                    evidence_refs.sort_by(|a, b| a.order_key.cmp(&b.order_key));
                    let evidence: Vec<String> = evidence_refs
                        .iter()
                        .map(|r| r.id.to_hex())
                        .take(FINDING_EVIDENCE_LIMIT)
                        .collect();
                    findings.push(Finding {
                        finding_id: String::new(),
                        rule_id: RULE_B_KWL.to_string(),
                        nature: "derived".to_string(),
                        entity_key: rec.order_key.entity_key.0.clone(),
                        metric_name: rec.order_key.metric_name.clone(),
                        observed,
                        threshold,
                        evidence_record_ids: evidence,
                        reason_code: "DERIVED_COMPUTATION".to_string(),
                        dimensions: lock_name_of(rec)
                            .map(|name| BTreeMap::from([("lock_name".to_string(), name)])),
                        severity: None,
                    });
                }
                Some(v) if v >= 0.0 => {} // 评估后无信号（含＝阈值，严格 >）
                _ => invalid += 1,        // 缺失/非有限/负值（含 -1 哨兵）→ 排除，不补 0
            }
        }
        if invalid > 0 {
            skipped.push(skip(
                RULE_B_KWL,
                "PARTIAL_DATA",
                format!("{invalid} app.wakelock records with invalid partial_max_duration_msec"),
            ));
        }
    }

    for f in &mut findings {
        normalize_finding_severity(f);
    }
    let (matched_count, emitted_count, truncated) = cap_findings(&mut findings, max_findings);
    skipped.sort_by(|a, b| a.rule_id.cmp(&b.rule_id));

    FindingsReport {
        schema_version: FINDINGS_SCHEMA_VERSION.to_string(),
        case: FindingsCase {
            records_sha256: records_sha256.to_string(),
            record_count: records.len() as u64,
        },
        window,
        window_kind: Some(crate::analysis_window_kind(records).to_string()),
        discharge_window: crate::discharge_window(records),
        rules: rule_decls(config),
        findings,
        skipped,
        matched_count,
        emitted_count,
        truncated,
    }
}

/// 从 case 派生 findings 报告（只读；IO 错误走既有 OutputError 映射）。
/// P37：优先物化 findings.json；旧 case 无文件回退读时派生。
pub fn build_findings(case: &Path) -> Result<FindingsReport, OutputError> {
    let reader = CaseReader::open(case).map_err(crate::map_store_error)?;
    reader_findings(&reader)
}

pub fn build_findings_with_config(
    case: &Path,
    config: &FindingsRuleConfig,
) -> Result<FindingsReport, OutputError> {
    build_findings_with_config_and_limit(case, config, MAX_FINDINGS)
}

pub fn build_findings_with_config_and_limit(
    case: &Path,
    config: &FindingsRuleConfig,
    max_findings: usize,
) -> Result<FindingsReport, OutputError> {
    let reader = CaseReader::open(case).map_err(crate::map_store_error)?;
    Ok(derive_findings_with_config_and_limit(
        reader.records(),
        reader.records_sha256(),
        config,
        max_findings,
    ))
}

/// P37 共享读径：物化 findings.json 优先（严格解析＋身份校验），
/// 文件缺失→读时派生（P37 前封存的旧 case 兼容）。
/// 损坏/schema_version 不符/records_sha256 不符/record_count 不符→
/// INPUT_CORRUPT（fail-closed，不静默重派生；零新错误码）。
pub(crate) fn reader_findings(reader: &CaseReader) -> Result<FindingsReport, OutputError> {
    let Some(doc) = reader.findings_document() else {
        return Ok(derive_findings(reader.records(), reader.records_sha256()));
    };
    let report: FindingsReport = serde_json::from_str(doc)
        .map_err(|e| OutputError::InputCorrupt(format!("findings.json parse: {e}")))?;
    if report.schema_version != FINDINGS_SCHEMA_VERSION {
        return Err(OutputError::InputCorrupt(format!(
            "unsupported findings schema_version: {}",
            report.schema_version
        )));
    }
    if report.case.records_sha256 != reader.records_sha256() {
        return Err(OutputError::InputCorrupt(
            "findings.json records_sha256 does not match manifest".to_string(),
        ));
    }
    if report.case.record_count != reader.records().len() as u64 {
        return Err(OutputError::InputCorrupt(
            "findings.json record_count does not match manifest".to_string(),
        ));
    }
    let mut report = report;
    for f in &mut report.findings {
        normalize_finding_severity(f);
    }
    Ok(report)
}

/// ai-context 有界 finding 摘要（证据 ID ≤3）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindingSummary {
    /// 确定性 finding ID。
    pub finding_id: String,
    /// 规则 ID。
    pub rule_id: String,
    /// 实体键。
    pub entity_key: String,
    /// 主 metric。
    pub metric_name: String,
    /// 观测值。
    pub observed: BTreeMap<String, AggNumber>,
    /// 证据 record ID（≤3；完整证据见 findings 报告/evidence 命令）。
    pub evidence_record_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<BTreeMap<String, String>>,
    /// 严重度档位（顶层标准字段，镜像 Finding.severity）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
}

impl FindingSummary {
    /// 从 Finding 派生有界摘要。
    pub fn from_finding(f: &Finding) -> Self {
        Self {
            finding_id: f.finding_id.clone(),
            rule_id: f.rule_id.clone(),
            entity_key: f.entity_key.clone(),
            metric_name: f.metric_name.clone(),
            observed: f.observed.clone(),
            evidence_record_ids: f.evidence_record_ids.iter().take(3).cloned().collect(),
            dimensions: f.dimensions.clone(),
            severity: f.severity.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_domain::entity::EntityKey;
    use bh_domain::ids::{Id32, RecordKind};
    use bh_domain::order::CanonicalOrderKey;
    use bh_domain::quality::Quality;
    use bh_domain::scope::AggregationScope;
    use bh_domain::time::{Clock, SegmentId};

    fn rec(id: u8, metric: &str, entity: &str, values: Vec<(&str, RecordValue)>) -> StandardRecord {
        let scope = AggregationScope::since_charged();
        let key = CanonicalOrderKey {
            clock: Clock::WallClock,
            segment_id: SegmentId(0),
            optional_time: None,
            entity_key: EntityKey(entity.to_string()),
            record_kind: RecordKind::Aggregate,
            metric_name: metric.to_string(),
            scope_key: scope.scope_key(),
            source_id: Id32([9; 32]),
            record_id: Id32([id; 32]),
        };
        StandardRecord {
            id: key.record_id,
            order_key: key,
            scope,
            time: None,
            values: values
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
            quality: Quality::measured(),
            warnings: Vec::new(),
        }
    }

    fn i(v: i64) -> RecordValue {
        RecordValue::Int(v)
    }
    fn f(v: f64) -> RecordValue {
        RecordValue::Float(v)
    }

    fn bt(total: i64, screen_off: i64) -> StandardRecord {
        rec(
            1,
            "battery.time",
            "",
            vec![
                ("total_realtime_msec", i(total)),
                ("screen_off_realtime_msec", i(screen_off)),
            ],
        )
    }

    fn fg_rec(id: u8, entity: &str, total_ms: f64) -> StandardRecord {
        rec(
            id,
            "app.foreground",
            entity,
            vec![("total_time_msec", f(total_ms)), ("count", f(1.0))],
        )
    }

    fn kwl_rec(id: u8, time_ms: f64) -> StandardRecord {
        rec(
            id,
            "system.kernel_wakelock",
            "",
            vec![
                ("time_msec", f(time_ms)),
                ("max_duration_msec", f(time_ms)),
                ("count", f(1.0)),
            ],
        )
    }

    #[test]
    fn findings_schema_generation_is_stable() {
        let generated =
            serde_json::to_string_pretty(&schemars::schema_for!(FindingsReport)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contracts/findings-v1.schema.json"
        );
        let checked = std::fs::read_to_string(path)
            .expect("contracts/findings-v1.schema.json 已签入（生成链产出）");
        assert_eq!(
            generated.trim_end(),
            checked.trim_end(),
            "findings-v1.schema.json 与 schemars 生成结果漂移，请重新生成签入"
        );
    }

    #[test]
    fn fg_rule_fires_and_boundary() {
        // screen_on=100000；fg=3600000 触发；fg=100000（＝screen_on）不触发；
        // fg=59999（＜min）不触发；fg=60000 且 screen_on=0 触发（边界＝min 触发）。
        let records = vec![
            bt(7_200_000, 7_100_000),
            fg_rec(2, "package|a|1", 3_600_000.0),
            fg_rec(3, "package|b|2", 100_000.0),
            fg_rec(4, "package|c|3", 59_999.0),
        ];
        let r = derive_findings(&records, "x");
        let fg: Vec<&Finding> = r
            .findings
            .iter()
            .filter(|f| f.rule_id == RULE_A_FG)
            .collect();
        assert_eq!(fg.len(), 1);
        assert_eq!(fg[0].entity_key, "package|a|1");
        assert_eq!(fg[0].finding_id, "A-FG-OFFSCREEN-001");
        assert_eq!(fg[0].observed["screen_on_msec"], AggNumber::Int(100_000));
        assert_eq!(fg[0].evidence_record_ids.len(), 2);
        assert_eq!(fg[0].reason_code, "DERIVED_COMPUTATION");
        assert_eq!(fg[0].nature, "derived");

        let records2 = vec![bt(60_000, 60_000), fg_rec(2, "package|a|1", 60_000.0)];
        let r2 = derive_findings(&records2, "x");
        assert_eq!(
            r2.findings
                .iter()
                .filter(|f| f.rule_id == RULE_A_FG)
                .count(),
            1,
            "fg＝min 且 screen_on=0 触发"
        );
    }

    #[test]
    fn configured_thresholds_are_applied_and_declared() {
        let records = vec![bt(60_000, 60_000), fg_rec(2, "package|a|1", 60_000.0)];
        let config = FindingsRuleConfig {
            fg_min_foreground: 60_001,
            ..FindingsRuleConfig::default()
        };
        let report = derive_findings_with_config(&records, "x", &config);
        assert!(!report.findings.iter().any(|f| f.rule_id == RULE_A_FG));
        let decl = report
            .rules
            .iter()
            .find(|r| r.rule_id == RULE_A_FG)
            .unwrap();
        assert_eq!(
            decl.thresholds["min_foreground_msec"],
            AggNumber::Int(60_001)
        );
        assert_eq!(
            derive_findings(&records, "x"),
            derive_findings_with_config(&records, "x", &FindingsRuleConfig::default())
        );
    }

    #[test]
    fn fg_rule_skips_on_missing_or_invalid() {
        // 无 app.foreground → INSUFFICIENT_SAMPLES。
        let r = derive_findings(&[bt(1000, 0)], "x");
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_A_FG && s.reason_code == "INSUFFICIENT_SAMPLES"));
        // battery.time 缺失 → PARTIAL_DATA。
        let r = derive_findings(&[fg_rec(2, "package|a|1", 3_600_000.0)], "x");
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_A_FG && s.reason_code == "PARTIAL_DATA"));
        // total＜screen_off → PARTIAL_DATA（不猜值）。
        let r = derive_findings(&[bt(100, 200), fg_rec(2, "package|a|1", 3_600_000.0)], "x");
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_A_FG && s.reason_code == "PARTIAL_DATA"));
        // 非有限值记录 → 排除＋PARTIAL_DATA 计数。
        let r = derive_findings(
            &[bt(7_200_000, 7_100_000), fg_rec(2, "package|a|1", f64::NAN)],
            "x",
        );
        assert!(r.findings.is_empty());
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_A_FG
            && s.reason_code == "PARTIAL_DATA"
            && s.detail.contains('1')));
    }

    #[test]
    fn fg_rule_rejects_zero_count_and_full_window_artifacts() {
        let records = vec![
            bt(7_200_000, 7_100_000),
            rec(
                2,
                "app.foreground",
                "package|a|1",
                vec![("total_time_msec", f(7_200_000.0)), ("count", f(0.0))],
            ),
            rec(
                3,
                "app.foreground",
                "package|b|1",
                vec![("total_time_msec", f(7_300_000.0)), ("count", f(2.0))],
            ),
        ];
        let r = derive_findings(&records, "x");
        assert!(rule_findings(&r, RULE_A_FG).is_empty());
        assert!(r
            .skipped
            .iter()
            .any(|s| { s.rule_id == RULE_A_FG && s.reason_code == "PARTIAL_DATA" }));
    }

    #[test]
    fn kwl_rule_uses_single_hold_absolute_threshold() {
        // 只按单次最长持有判断，窗口时长不再抬高绝对阈值。
        let records = vec![
            bt(7_200_000, 0),
            kwl_rec(2, 4_000_000.0),
            kwl_rec(3, 1_800_000.0),
        ];
        let r = derive_findings(&records, "x");
        let kwl: Vec<&Finding> = r
            .findings
            .iter()
            .filter(|f| f.rule_id == RULE_A_KWL)
            .collect();
        assert_eq!(kwl.len(), 1);
        assert_eq!(
            kwl[0].threshold["applied_threshold_msec"],
            AggNumber::Int(1_800_000)
        );
        assert_eq!(
            kwl[0].observed["duration_msec"],
            AggNumber::Float(4_000_000.0),
            "duration_msec＝真实单次最长持锁，非窗口总时长"
        );
        assert_eq!(
            kwl[0].observed["window_realtime_msec"],
            AggNumber::Int(7_200_000)
        );
        // 无 battery.time → 绝对阈值 1800000；1800001 触发。
        let r2 = derive_findings(&[kwl_rec(2, 1_800_001.0)], "x");
        let kwl2: Vec<&Finding> = r2
            .findings
            .iter()
            .filter(|f| f.rule_id == RULE_A_KWL)
            .collect();
        assert_eq!(kwl2.len(), 1);
        assert_eq!(
            kwl2[0].threshold["applied_threshold_msec"],
            AggNumber::Int(1_800_000)
        );
        assert_eq!(
            kwl2[0].observed["duration_msec"],
            AggNumber::Float(1_800_001.0)
        );
        assert!(!kwl2[0].observed.contains_key("window_realtime_msec"));
        // 无 kwl → skip。
        let r3 = derive_findings(&[bt(1000, 0)], "x");
        assert!(r3
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_A_KWL && s.reason_code == "INSUFFICIENT_SAMPLES"));
    }

    #[test]
    fn kwl_rule_skips_when_single_hold_is_untracked() {
        let records = vec![rec(
            1,
            "system.kernel_wakelock",
            "",
            vec![
                ("time_msec", f(6_475_232.0)),
                ("max_duration_msec", f(-1.0)),
            ],
        )];
        let r = derive_findings(&records, "x");
        assert!(rule_findings(&r, RULE_A_KWL).is_empty());
        assert!(r.skipped.iter().any(|s| {
            s.rule_id == RULE_A_KWL
                && s.reason_code == "INSUFFICIENT_SAMPLES"
                && s.detail.contains("untracked")
        }));
    }

    #[test]
    fn doze_rule_paths() {
        let dc_full = rec(
            1,
            "battery.discharge",
            "",
            vec![
                ("screen_doze_pct", f(25.0)),
                ("total_mah", i(1000)),
                ("total_mah_light_doze", i(60)),
                ("total_mah_deep_doze", i(50)),
            ],
        );
        // doze_mah=110 ≥ 10%×1000 → 触发。
        let r = derive_findings(std::slice::from_ref(&dc_full), "x");
        let dz: Vec<&Finding> = r
            .findings
            .iter()
            .filter(|f| f.rule_id == RULE_A_DOZE)
            .collect();
        assert_eq!(dz.len(), 1);
        assert_eq!(dz[0].observed["doze_mah"], AggNumber::Int(110));
        // doze_mah=90 ＜ 100 → 不触发。
        let dc_low = rec(
            1,
            "battery.discharge",
            "",
            vec![
                ("screen_doze_pct", f(25.0)),
                ("total_mah", i(1000)),
                ("total_mah_light_doze", i(40)),
                ("total_mah_deep_doze", i(50)),
            ],
        );
        let r = derive_findings(&[dc_low], "x");
        assert!(r.findings.iter().all(|f| f.rule_id != RULE_A_DOZE));
        // v27 语义：仅 pct（无 light/deep）→ pct 单独触发。
        let dc_v27 = rec(
            1,
            "battery.discharge",
            "",
            vec![("screen_doze_pct", f(20.0)), ("total_mah", i(1000))],
        );
        let r = derive_findings(&[dc_v27], "x");
        assert_eq!(
            r.findings
                .iter()
                .filter(|f| f.rule_id == RULE_A_DOZE)
                .count(),
            1
        );
        // pct＜阈值 → 不触发；pct 缺 → INSUFFICIENT_SAMPLES；discharge 缺 → skip。
        let dc_pct_low = rec(
            1,
            "battery.discharge",
            "",
            vec![("screen_doze_pct", f(19.9))],
        );
        let r = derive_findings(&[dc_pct_low], "x");
        assert!(r.findings.is_empty());
        let dc_no_pct = rec(1, "battery.discharge", "", vec![("total_mah", i(1000))]);
        let r = derive_findings(&[dc_no_pct], "x");
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_A_DOZE && s.reason_code == "INSUFFICIENT_SAMPLES"));
        let r = derive_findings(&[], "x");
        assert_eq!(r.skipped.len(), 6, "六规则全 skip（A3＋B3）");
    }

    #[test]
    fn deterministic_ids_order_and_truncation() {
        let mut records = vec![bt(7_200_000, 7_100_000)];
        for i in 0..(MAX_FINDINGS + 5) {
            records.push(fg_rec(i as u8 + 2, &format!("package|p{i}|1"), 3_600_000.0));
        }
        let r1 = derive_findings(&records, "x");
        let r2 = derive_findings(&records, "x");
        assert_eq!(
            serde_json::to_string(&r1).unwrap(),
            serde_json::to_string(&r2).unwrap(),
            "确定性"
        );
        assert!(r1.truncated);
        assert_eq!(r1.matched_count, (MAX_FINDINGS + 5) as u64);
        assert_eq!(r1.emitted_count, MAX_FINDINGS as u64);
        assert_eq!(r1.findings.len(), MAX_FINDINGS);
        assert_eq!(r1.findings[0].finding_id, "A-FG-OFFSCREEN-001");
        // 稳定序：entity 字典序。
        let entities: Vec<&str> = r1.findings.iter().map(|f| f.entity_key.as_str()).collect();
        let mut sorted: Vec<&str> = entities.to_vec();
        sorted.sort();
        assert_eq!(entities, sorted);
    }

    #[test]
    fn truncation_preserves_every_rule_when_budget_allows() {
        let mut records = vec![bt(7_200_000, 7_100_000)];
        for i in 0..70u8 {
            records.push(fg_rec(i + 2, &format!("package|p{i}|1"), 3_600_000.0));
        }
        records.push(wl_rec(100, "package|last|1", i(1_800_001), None));
        let r = derive_findings(&records, "x");
        assert_eq!(r.matched_count, 71);
        assert_eq!(r.emitted_count, 64);
        assert!(r.truncated);
        assert_eq!(rule_findings(&r, RULE_A_FG).len(), 63);
        assert_eq!(rule_findings(&r, RULE_B_KWL).len(), 1);
    }

    #[test]
    fn window_context_does_not_affect_rules() {
        // 混域时间记录（两个不同时钟）→ window mixed；规则仍按 battery.time 时长判定。
        let mut records = vec![bt(7_200_000, 7_100_000), kwl_rec(2, 4_000_000.0)];
        let mut timed_er = rec(3, "q.event", "", vec![]);
        timed_er.time = Some(bh_domain::time::TimePoint::new(
            Clock::ElapsedRealtime,
            5,
            SegmentId(0),
            bh_domain::time::TimeQuality::Exact,
        ));
        let mut timed_wall = rec(4, "q.event", "", vec![]);
        timed_wall.time = Some(bh_domain::time::TimePoint::new(
            Clock::WallClock,
            9,
            SegmentId(0),
            bh_domain::time::TimeQuality::Exact,
        ));
        records.push(timed_er);
        records.push(timed_wall);
        let r = derive_findings(&records, "x");
        assert_eq!(r.window.axis.as_deref(), Some("mixed"));
        assert_eq!(
            r.findings
                .iter()
                .filter(|f| f.rule_id == RULE_A_KWL)
                .count(),
            1
        );
    }

    // ── P40：B1 逐次记录规则（B-DSG-RAPID/B-CHG-ANOMALY/B-KWL-MAX） ──

    fn step_rec(id: u8, metric: &str, time_ms: f64, level: f64) -> StandardRecord {
        rec(
            id,
            metric,
            "",
            vec![("time_msec", f(time_ms)), ("level", f(level))],
        )
    }

    fn wl_rec(
        id: u8,
        entity: &str,
        max: RecordValue,
        current: Option<RecordValue>,
    ) -> StandardRecord {
        let mut values = vec![("partial_max_duration_msec", max)];
        if let Some(c) = current {
            values.push(("partial_current_duration_msec", c));
        }
        rec(id, "app.wakelock", entity, values)
    }

    fn rule_findings<'a>(r: &'a FindingsReport, rule: &str) -> Vec<&'a Finding> {
        r.findings.iter().filter(|f| f.rule_id == rule).collect()
    }

    #[test]
    fn step_rules_skip_dwell_duration_instead_of_fabricating_rates() {
        let records = vec![
            step_rec(1, "system.discharge_step", 3_600_000.0, 100.0),
            step_rec(2, "system.discharge_step", 60_000.0, 99.0),
            step_rec(3, "system.discharge_step", 1_200_000.0, 80.0),
            step_rec(4, "system.charge_step", 3_600_000.0, 80.0),
            step_rec(5, "system.charge_step", 13.0, 22.0),
        ];
        let r = derive_findings(&records, "x");
        assert!(rule_findings(&r, RULE_B_DSG).is_empty());
        assert!(rule_findings(&r, RULE_B_CHG).is_empty());
        for rule in [RULE_B_DSG, RULE_B_CHG] {
            assert!(r.skipped.iter().any(|s| {
                s.rule_id == rule
                    && s.reason_code == "INSUFFICIENT_SAMPLES"
                    && s.detail.contains("dwell duration")
            }));
        }
    }

    #[test]
    fn b_dsg_absent_is_also_explicitly_skipped() {
        let r = derive_findings(&[bt(1000, 0)], "x");
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_DSG
            && s.reason_code == "INSUFFICIENT_SAMPLES"
            && s.detail == "metric system.discharge_step absent"));
    }

    #[test]
    fn b_chg_absent_is_also_explicitly_skipped() {
        let r = derive_findings(&[bt(1000, 0)], "x");
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_CHG
            && s.reason_code == "INSUFFICIENT_SAMPLES"
            && s.detail == "metric system.charge_step absent"));
    }

    #[test]
    fn b_kwl_fires_boundaries_and_sentinel() {
        // max>阈值触发：Int 保真＋current 上下文（D7 折叠）＋真实持锁时长＋窗口上下文。
        let records = vec![
            bt(7_200_000, 0),
            wl_rec(2, "package|a|1", i(3_600_001), Some(i(1_800_001))),
        ];
        let r = derive_findings(&records, "x");
        let kwl = rule_findings(&r, RULE_B_KWL);
        assert_eq!(kwl.len(), 1);
        assert_eq!(kwl[0].finding_id, "B-KWL-MAX-001");
        assert_eq!(kwl[0].entity_key, "package|a|1");
        assert_eq!(kwl[0].metric_name, "app.wakelock");
        assert_eq!(
            kwl[0].observed["partial_max_duration_msec"],
            AggNumber::Int(3_600_001)
        );
        assert_eq!(
            kwl[0].observed["partial_current_duration_msec"],
            AggNumber::Int(1_800_001)
        );
        assert_eq!(kwl[0].observed["duration_msec"], AggNumber::Int(3_600_001));
        assert_eq!(
            kwl[0].observed["lock_hold_duration_msec"],
            AggNumber::Int(3_600_001)
        );
        assert_eq!(
            kwl[0].observed["window_realtime_msec"],
            AggNumber::Int(7_200_000)
        );
        assert_eq!(
            kwl[0].threshold["min_single_hold_msec"],
            AggNumber::Int(1_800_000)
        );
        assert_eq!(
            kwl[0].threshold["applied_threshold_msec"],
            AggNumber::Int(1_800_000)
        );
        assert_eq!(kwl[0].evidence_record_ids.len(), 2, "wl＋battery.time");
        // ＝阈值不报（严格 >）；无 battery.time → 无 duration/current 键、证据仅 wl。
        let r = derive_findings(&[wl_rec(2, "package|a|1", i(1_800_000), None)], "x");
        assert!(rule_findings(&r, RULE_B_KWL).is_empty(), "＝阈值不报");
        let r = derive_findings(&[wl_rec(2, "package|a|1", i(1_800_001), None)], "x");
        let kwl = rule_findings(&r, RULE_B_KWL);
        assert_eq!(kwl.len(), 1);
        assert_eq!(kwl[0].observed["duration_msec"], AggNumber::Int(1_800_001));
        assert!(!kwl[0].observed.contains_key("window_realtime_msec"));
        assert!(!kwl[0]
            .observed
            .contains_key("partial_current_duration_msec"));
        assert_eq!(kwl[0].evidence_record_ids.len(), 1);
        // -1 哨兵 → 排除＋PARTIAL_DATA（不补 0）。
        let r = derive_findings(&[wl_rec(2, "package|a|1", i(-1), Some(i(-1)))], "x");
        assert!(r.findings.is_empty());
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_KWL
            && s.reason_code == "PARTIAL_DATA"
            && s.detail.contains('1')));
        // 字段全缺 → INSUFFICIENT_SAMPLES（缺失原因以输入为准，不猜版本）。
        let r = derive_findings(
            &[rec(
                2,
                "app.wakelock",
                "package|a|1",
                vec![("total_time_msec", i(100))],
            )],
            "x",
        );
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_KWL
            && s.reason_code == "INSUFFICIENT_SAMPLES"
            && s.detail == "partial_max_duration_msec missing in input records"));
        // metric absent → INSUFFICIENT_SAMPLES。
        let r = derive_findings(&[bt(1000, 0)], "x");
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_KWL
            && s.reason_code == "INSUFFICIENT_SAMPLES"
            && s.detail == "metric app.wakelock absent"));
    }

    #[test]
    fn b_rules_stable_order_and_shared_budget() {
        // A＋B 混合：稳定序 A-*<B-*（B 内 CHG<DSG<KWL）；每规则 001 起。
        let records = vec![
            bt(7_200_000, 7_100_000),
            fg_rec(2, "package|a|1", 3_600_000.0),
            step_rec(3, "system.charge_step", 0.0, 36.0),
            step_rec(4, "system.charge_step", 3_600_000.0, 35.0),
            step_rec(5, "system.discharge_step", 0.0, 90.0),
            step_rec(6, "system.discharge_step", 3_600_000.0, 70.0),
            wl_rec(7, "package|a|1", i(1_800_001), None),
        ];
        let r = derive_findings(&records, "x");
        let ids: Vec<&str> = r.findings.iter().map(|f| f.finding_id.as_str()).collect();
        assert_eq!(ids, vec!["A-FG-OFFSCREEN-001", "B-KWL-MAX-001"]);
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_DSG));
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_CHG));
    }

    #[test]
    fn b_step_rules_do_not_substitute_record_time_for_missing_chronology() {
        let mut s1 = step_rec(1, "system.discharge_step", 13.0, 90.0);
        let mut s2 = step_rec(2, "system.discharge_step", 3_600_000.0, 32.0);
        s1.time = Some(bh_domain::time::TimePoint::new(
            Clock::WallClock,
            1,
            SegmentId(0),
            bh_domain::time::TimeQuality::Exact,
        ));
        s2.time = Some(bh_domain::time::TimePoint::new(
            Clock::WallClock,
            2,
            SegmentId(0),
            bh_domain::time::TimeQuality::Exact,
        ));
        let r = derive_findings(&[s1, s2], "x");
        assert!(rule_findings(&r, RULE_B_DSG).is_empty());
    }

    // ── P37：物化读径（reader_findings） ──

    fn p37_case(tag: &str, records: &[StandardRecord]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bh-output-p37-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut builder = bh_store::CaseBuilder::new(&dir).unwrap();
        builder.insert_batch(records).unwrap();
        builder.set_findings_deriver(Some(|records, sha| {
            serde_json::to_string_pretty(&derive_findings(records, sha))
                .map_err(|e| bh_store::StoreError::Corrupt(format!("findings serialize: {e}")))
        }));
        builder.seal().unwrap();
        dir
    }

    #[test]
    fn reader_findings_prefers_materialized_document() {
        let records = vec![
            bt(7_200_000, 7_100_000),
            fg_rec(2, "package|a|1", 3_600_000.0),
        ];
        let dir = p37_case("prefer", &records);
        // sentinel：truncated=true（schema 合法、身份不变）→ 必须消费物化值。
        let path = dir.join(bh_store::FINDINGS_FILE);
        let mut v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        v["truncated"] = serde_json::Value::Bool(true);
        std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap()).unwrap();
        let reader = CaseReader::open(&dir).unwrap();
        let report = reader_findings(&reader).unwrap();
        assert!(
            report.truncated,
            "必须优先物化文档（sentinel truncated=true）"
        );
        assert!(!derive_findings(reader.records(), reader.records_sha256()).truncated);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reader_findings_absent_falls_back_to_derive() {
        let records = vec![
            bt(7_200_000, 7_100_000),
            fg_rec(2, "package|a|1", 3_600_000.0),
        ];
        let dir = p37_case("absent", &records);
        std::fs::remove_file(dir.join(bh_store::FINDINGS_FILE)).unwrap();
        let reader = CaseReader::open(&dir).unwrap();
        assert_eq!(
            reader_findings(&reader).unwrap(),
            derive_findings(reader.records(), reader.records_sha256()),
            "旧 case 无 findings.json 必须回退读时派生"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reader_findings_rejects_corrupt_or_mismatched_document() {
        let records = vec![
            bt(7_200_000, 7_100_000),
            fg_rec(2, "package|a|1", 3_600_000.0),
        ];
        let dir = p37_case("reject", &records);
        let path = dir.join(bh_store::FINDINGS_FILE);
        let original = std::fs::read_to_string(&path).unwrap();
        let base: serde_json::Value = serde_json::from_str(&original).unwrap();

        let mut cases: Vec<(&str, String)> = vec![("corrupt", "{broken json".to_string())];
        let mut v = base.clone();
        v["schema_version"] = serde_json::Value::String("findings/v99".to_string());
        cases.push(("version", serde_json::to_string_pretty(&v).unwrap()));
        let mut v = base.clone();
        v["case"]["records_sha256"] = serde_json::Value::String("0".repeat(64));
        cases.push(("sha", serde_json::to_string_pretty(&v).unwrap()));
        let mut v = base;
        v["case"]["record_count"] = serde_json::json!(999);
        cases.push(("count", serde_json::to_string_pretty(&v).unwrap()));

        for (tag, doc) in cases {
            std::fs::write(&path, doc).unwrap();
            let reader = CaseReader::open(&dir).unwrap();
            let err = reader_findings(&reader).expect_err(tag);
            assert_eq!(err.code(), "INPUT_CORRUPT", "{tag}");
            assert_eq!(err.exit_code(), 2, "{tag}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn kwl_lock_name_and_real_hold_duration() {
        // P2-6 反例修复：duration_msec＝真实锁时长；lock_name 从 entity_key 提取。
        let records = vec![
            bt(7_200_000, 0),
            rec(
                2,
                "system.kernel_wakelock",
                "kernel_wakelock|my_kernel_lock",
                vec![("max_duration_msec", i(3_900_000)), ("count", i(1))],
            ),
            wl_rec(3, "package|com.a|1000|MyLock", i(3_894_700), None),
        ];
        let r = derive_findings(&records, "x");
        let a = rule_findings(&r, RULE_A_KWL);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].observed["duration_msec"], AggNumber::Int(3_900_000));
        assert_eq!(
            a[0].observed["lock_hold_duration_msec"],
            AggNumber::Int(3_900_000)
        );
        assert_eq!(
            a[0].observed["window_realtime_msec"],
            AggNumber::Int(7_200_000)
        );
        assert_eq!(
            a[0].dimensions.as_ref().unwrap()["lock_name"],
            "my_kernel_lock"
        );
        let b = rule_findings(&r, RULE_B_KWL);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].observed["duration_msec"], AggNumber::Int(3_894_700));
        assert_eq!(b[0].dimensions.as_ref().unwrap()["lock_name"], "MyLock");
        // finding_id/entity_key/metric_name 生成格式不变。
        assert_eq!(b[0].finding_id, "B-KWL-MAX-001");
        assert_eq!(b[0].entity_key, "package|com.a|1000|MyLock");
    }

    #[test]
    fn severity_normalization_and_cap_preference() {
        let mut f = Finding {
            finding_id: String::new(),
            rule_id: RULE_A_KWL.to_string(),
            nature: "derived".to_string(),
            entity_key: String::new(),
            metric_name: String::new(),
            observed: BTreeMap::new(),
            threshold: BTreeMap::new(),
            evidence_record_ids: Vec::new(),
            reason_code: "DERIVED_COMPUTATION".to_string(),
            dimensions: Some(BTreeMap::from([(
                "severity".to_string(),
                "mild".to_string(),
            )])),
            severity: None,
        };
        normalize_finding_severity(&mut f);
        assert_eq!(f.severity.as_deref(), Some("mild"));
        // 已有顶层值不覆盖。
        f.severity = Some("standard".to_string());
        normalize_finding_severity(&mut f);
        assert_eq!(f.severity.as_deref(), Some("standard"));
        // cap_findings 优先读顶层 severity（顶层 mild 压后，即使 dimensions=standard）。
        let mut mild = f.clone();
        mild.rule_id = "R-MILD".to_string();
        mild.severity = Some("mild".to_string());
        let mut standard = f.clone();
        standard.rule_id = "R-STD".to_string();
        standard.severity = Some("standard".to_string());
        standard.dimensions = Some(BTreeMap::from([(
            "severity".to_string(),
            "mild".to_string(),
        )]));
        let mut findings = vec![mild, standard];
        let (matched, emitted, truncated) = cap_findings(&mut findings, 1);
        assert_eq!((matched, emitted, truncated), (2, 1, true));
        assert_eq!(
            findings[0].rule_id, "R-STD",
            "顶层 standard 优先于顶层 mild"
        );
    }

    #[test]
    fn ungraded_rules_keep_severity_none() {
        let records = vec![bt(7_200_000, 0), kwl_rec(2, 4_000_000.0)];
        let r = derive_findings(&records, "x");
        assert!(!r.findings.is_empty());
        for f in &r.findings {
            assert_eq!(f.severity, None, "未分档规则不瞎填 severity");
        }
    }

    #[test]
    fn enabled_switch_disables_only_target_rule() {
        let records = vec![
            bt(7_200_000, 7_100_000),
            fg_rec(2, "package|a|1", 3_600_000.0),
            kwl_rec(3, 4_000_000.0),
        ];
        let config = FindingsRuleConfig {
            fg_enabled: false,
            ..FindingsRuleConfig::default()
        };
        let r = derive_findings_with_config(&records, "x", &config);
        assert!(rule_findings(&r, RULE_A_FG).is_empty(), "关闭规则不误报");
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_A_FG
            && s.reason_code == RULE_DISABLED
            && s.detail.contains("enabled=0")));
        assert_eq!(rule_findings(&r, RULE_A_KWL).len(), 1, "其他规则不受影响");
        // 默认开启照常命中。
        let d = derive_findings(&records, "x");
        assert_eq!(rule_findings(&d, RULE_A_FG).len(), 1);
    }
}
