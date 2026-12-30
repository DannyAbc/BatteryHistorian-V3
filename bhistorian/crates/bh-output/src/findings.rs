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
use crate::{summary_window, OutputError, SummaryWindow};

/// 契约版本（findings/v1）。
pub const FINDINGS_SCHEMA_VERSION: &str = "findings/v1";
/// findings 上限（超出截断，truncated=true；稳定序前 N）。
pub const MAX_FINDINGS: usize = 64;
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
    /// 非数值语义维度（来源、归因范围、严重度等）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<BTreeMap<String, String>>,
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
            description: "内核 wakelock 持有时长超过 max(绝对下限, 观测时长/2)（启发式阈值·事实比较·非因果断言）"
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
            description: "相邻充电步电平回落≥阈值（启发式阈值·事实比较·非因果断言）"
                .to_string(),
            thresholds: chg,
        },
        RuleDecl {
            rule_id: RULE_B_DSG.to_string(),
            description: "相邻放电步掉电率≥阈值且掉幅≥阈值且时距≥阈值（启发式阈值·事实比较·非因果断言）"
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

/// B1 step 规则登记阈值（B-CHG 无时距/掉电率门 → None；P36 设计 §4.1/§4.2）。
struct StepThresholds {
    min_drop_pct: f64,
    min_interval_msec: Option<i64>,
    min_rate_pct_per_hour: Option<f64>,
}

/// B1 step 规则共享派生（B-DSG-RAPID/B-CHG-ANOMALY）。
/// 按 values.time_msec 升序（step 自身时域；canonical 序≠时间序，record.time
/// 不参与——时间域红线，设计 §7）；相邻对 (prev,cur) 要求 time_cur>time_prev
/// （非严格递增区间跳过，不猜值）＋drop≥min_drop_pct＋可选时距/掉电率门。
/// 无效步（time/level 非有限或 level∉[0,100]）排除＋PARTIAL_DATA 计数；
/// 缺失/有效步<2 → INSUFFICIENT_SAMPLES 显式登记（不填 0）。
fn derive_step_rule(
    steps: &[&StandardRecord],
    metric: &str,
    rule_id: &str,
    thresholds: StepThresholds,
    findings: &mut Vec<Finding>,
    skipped: &mut Vec<SkippedRule>,
) {
    if steps.is_empty() {
        skipped.push(skip(
            rule_id,
            "INSUFFICIENT_SAMPLES",
            format!("metric {metric} absent"),
        ));
        return;
    }
    let mut valid: Vec<(f64, f64, &StandardRecord)> = Vec::new();
    let mut invalid = 0usize;
    for &rec in steps {
        match (num_value(rec, "time_msec"), num_value(rec, "level")) {
            (Some(t), Some(l)) if (0.0..=100.0).contains(&l) => valid.push((t, l, rec)),
            _ => invalid += 1,
        }
    }
    if invalid > 0 {
        skipped.push(skip(
            rule_id,
            "PARTIAL_DATA",
            format!("{invalid} {metric} records with invalid time_msec/level"),
        ));
    }
    if valid.len() < 2 {
        skipped.push(skip(
            rule_id,
            "INSUFFICIENT_SAMPLES",
            format!("fewer than 2 valid {metric} records"),
        ));
        return;
    }
    valid.sort_by(|a, b| a.0.total_cmp(&b.0));
    for pair in valid.windows(2) {
        let (tp, lp, prev) = pair[0];
        let (tc, lc, cur) = pair[1];
        if tc <= tp {
            continue; // time 非严格递增区间 → 跳过（不猜值）
        }
        let interval = tc - tp;
        let drop = lp - lc;
        if drop < thresholds.min_drop_pct {
            continue;
        }
        if let Some(mi) = thresholds.min_interval_msec {
            if interval < mi as f64 {
                continue;
            }
        }
        let rate = drop / interval * 3_600_000.0;
        if let Some(mr) = thresholds.min_rate_pct_per_hour {
            if rate < mr {
                continue;
            }
        }
        let mut observed = BTreeMap::new();
        observed.insert("from_level".to_string(), agg_value(prev, "level").unwrap());
        observed.insert("to_level".to_string(), agg_value(cur, "level").unwrap());
        observed.insert("drop_pct".to_string(), derived_num(drop));
        observed.insert("interval_msec".to_string(), derived_num(interval));
        if thresholds.min_rate_pct_per_hour.is_some() {
            observed.insert("rate_pct_per_hour".to_string(), derived_num(rate));
        }
        let mut threshold = BTreeMap::new();
        threshold.insert(
            "min_drop_pct".to_string(),
            AggNumber::Float(thresholds.min_drop_pct),
        );
        if let Some(mi) = thresholds.min_interval_msec {
            threshold.insert("min_interval_msec".to_string(), AggNumber::Int(mi));
        }
        if let Some(mr) = thresholds.min_rate_pct_per_hour {
            threshold.insert("min_rate_pct_per_hour".to_string(), AggNumber::Float(mr));
        }
        let mut evidence_refs = [prev, cur];
        evidence_refs.sort_by(|a, b| a.order_key.cmp(&b.order_key));
        let evidence: Vec<String> = evidence_refs
            .iter()
            .map(|r| r.id.to_hex())
            .take(FINDING_EVIDENCE_LIMIT)
            .collect();
        findings.push(Finding {
            finding_id: String::new(),
            rule_id: rule_id.to_string(),
            nature: "derived".to_string(),
            entity_key: String::new(),
            metric_name: metric.to_string(),
            observed,
            threshold,
            evidence_record_ids: evidence,
            reason_code: "DERIVED_COMPUTATION".to_string(),
            dimensions: None,
        });
    }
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
    let window = summary_window(records);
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
    if fg.is_empty() {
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
                    match num_value(rec, "total_time_msec").filter(|v| *v >= 0.0) {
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

    // ── A-KWL-LONG ──（观测时长＝battery.time.total_realtime_msec；不用 summary 窗口）
    if kwl.is_empty() {
        skipped.push(skip(
            RULE_A_KWL,
            "INSUFFICIENT_SAMPLES",
            "metric system.kernel_wakelock absent".to_string(),
        ));
    } else {
        let duration = total_realtime.filter(|v| *v > 0.0);
        let threshold_ms = match duration {
            Some(d) => (config.kwl_min_wakelock as f64).max(d / 2.0),
            None => config.kwl_min_wakelock as f64,
        };
        let mut invalid = 0usize;
        for rec in &kwl {
            match num_value(rec, "time_msec").filter(|v| *v >= 0.0) {
                Some(t) if t > threshold_ms => {
                    let mut observed = BTreeMap::new();
                    observed.insert(
                        "time_msec".to_string(),
                        agg_value(rec, "time_msec").unwrap(),
                    );
                    if let Some(c) = agg_value(rec, "count") {
                        observed.insert("count".to_string(), c);
                    }
                    if let Some(d) = duration {
                        observed.insert("duration_msec".to_string(), derived_num(d));
                    }
                    let mut threshold = BTreeMap::new();
                    threshold.insert(
                        "min_wakelock_msec".to_string(),
                        AggNumber::Int(config.kwl_min_wakelock),
                    );
                    threshold.insert(
                        "applied_threshold_msec".to_string(),
                        derived_num(threshold_ms),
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
                        dimensions: None,
                    });
                }
                Some(_) => {}
                None => invalid += 1,
            }
        }
        if invalid > 0 {
            skipped.push(skip(
                RULE_A_KWL,
                "PARTIAL_DATA",
                format!("{invalid} system.kernel_wakelock records with invalid time_msec"),
            ));
        }
    }

    // ── A-DOZE-SHARE ──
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
                        });
                    }
                }
                Some(_) => {}
            }
        }
    }

    // ── B1（P40）：逐次记录规则（现有 records/v1；P36 设计 §4）──
    // 时间域红线：step 规则仅用 values.time_msec 同域差值；record.time
    //（wall_clock）不参与（设计 §7；canonical 序≠时间序，按 time 升序）。
    let dsd = by_metric("system.discharge_step");
    let csd = by_metric("system.charge_step");
    let wl = by_metric("app.wakelock");
    derive_step_rule(
        &dsd,
        "system.discharge_step",
        RULE_B_DSG,
        StepThresholds {
            min_drop_pct: config.dsg_min_drop,
            min_interval_msec: Some(config.dsg_min_interval),
            min_rate_pct_per_hour: Some(config.dsg_min_rate),
        },
        &mut findings,
        &mut skipped,
    );
    derive_step_rule(
        &csd,
        "system.charge_step",
        RULE_B_CHG,
        StepThresholds {
            min_drop_pct: config.chg_min_drop,
            min_interval_msec: None,
            min_rate_pct_per_hour: None,
        },
        &mut findings,
        &mut skipped,
    );

    // ── B-KWL-MAX ──（per-app 单次持有极值；D3 绝对下限；D7 折叠 B-KWL-HELD）
    if wl.is_empty() {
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
            "partial_max_duration_msec absent (version <19)".to_string(),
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
                    if let Some(d) = total_realtime {
                        observed.insert("duration_msec".to_string(), derived_num(d));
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
                        dimensions: None,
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

    // 稳定序＋确定性 finding_id（每规则 001 起）。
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
    for f in &mut findings {
        let n = counter.entry(f.rule_id.as_str()).or_insert(0);
        *n += 1;
        f.finding_id = format!("{}-{:03}", f.rule_id, n);
    }
    let truncated = findings.len() > MAX_FINDINGS;
    findings.truncate(MAX_FINDINGS);
    skipped.sort_by(|a, b| a.rule_id.cmp(&b.rule_id));

    FindingsReport {
        schema_version: FINDINGS_SCHEMA_VERSION.to_string(),
        case: FindingsCase {
            records_sha256: records_sha256.to_string(),
            record_count: records.len() as u64,
        },
        window,
        window_kind: Some(crate::summary_window_kind(records).to_string()),
        discharge_window: crate::discharge_window(records),
        rules: rule_decls(config),
        findings,
        skipped,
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
    let reader = CaseReader::open(case).map_err(crate::map_store_error)?;
    Ok(derive_findings_with_config(
        reader.records(),
        reader.records_sha256(),
        config,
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
            vec![("time_msec", f(time_ms)), ("count", f(1.0))],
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
    fn kwl_rule_threshold_with_and_without_duration() {
        // duration=7200000 → threshold=3600000；4000000 触发；3600000（＝）不触发。
        let records = vec![
            bt(7_200_000, 0),
            kwl_rec(2, 4_000_000.0),
            kwl_rec(3, 3_600_000.0),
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
            AggNumber::Int(3_600_000)
        );
        assert_eq!(kwl[0].observed["duration_msec"], AggNumber::Int(7_200_000));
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
        assert!(!kwl2[0].observed.contains_key("duration_msec"));
        // 无 kwl → skip。
        let r3 = derive_findings(&[bt(1000, 0)], "x");
        assert!(r3
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_A_KWL && s.reason_code == "INSUFFICIENT_SAMPLES"));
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
        assert_eq!(r1.findings.len(), MAX_FINDINGS);
        assert_eq!(r1.findings[0].finding_id, "A-FG-OFFSCREEN-001");
        // 稳定序：entity 字典序。
        let entities: Vec<&str> = r1.findings.iter().map(|f| f.entity_key.as_str()).collect();
        let mut sorted: Vec<&str> = entities.to_vec();
        sorted.sort();
        assert_eq!(entities, sorted);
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
    fn b_dsg_fires_and_boundaries() {
        // rate=20（＝阈值）触发；observed 原值保真＋派生整型化；threshold 三常量。
        let records = vec![
            step_rec(1, "system.discharge_step", 0.0, 90.0),
            step_rec(2, "system.discharge_step", 3_600_000.0, 70.0),
        ];
        let r = derive_findings(&records, "x");
        let dsg = rule_findings(&r, RULE_B_DSG);
        assert_eq!(dsg.len(), 1);
        assert_eq!(dsg[0].finding_id, "B-DSG-RAPID-001");
        assert_eq!(dsg[0].entity_key, "");
        assert_eq!(dsg[0].metric_name, "system.discharge_step");
        assert_eq!(dsg[0].observed["from_level"], AggNumber::Float(90.0));
        assert_eq!(dsg[0].observed["to_level"], AggNumber::Float(70.0));
        assert_eq!(dsg[0].observed["drop_pct"], AggNumber::Int(20));
        assert_eq!(dsg[0].observed["interval_msec"], AggNumber::Int(3_600_000));
        assert_eq!(dsg[0].observed["rate_pct_per_hour"], AggNumber::Int(20));
        assert_eq!(dsg[0].threshold["min_drop_pct"], AggNumber::Float(2.0));
        assert_eq!(
            dsg[0].threshold["min_interval_msec"],
            AggNumber::Int(60_000)
        );
        assert_eq!(
            dsg[0].threshold["min_rate_pct_per_hour"],
            AggNumber::Float(20.0)
        );
        assert_eq!(dsg[0].evidence_record_ids.len(), 2);
        assert_eq!(dsg[0].reason_code, "DERIVED_COMPUTATION");
        assert_eq!(dsg[0].nature, "derived");
        // 三边界：interval=60000/drop=2（＝阈值）触发，rate=120。
        let records = vec![
            step_rec(1, "system.discharge_step", 0.0, 90.0),
            step_rec(2, "system.discharge_step", 60_000.0, 88.0),
        ];
        let r = derive_findings(&records, "x");
        let dsg = rule_findings(&r, RULE_B_DSG);
        assert_eq!(dsg.len(), 1);
        assert_eq!(dsg[0].observed["interval_msec"], AggNumber::Int(60_000));
        assert_eq!(dsg[0].observed["drop_pct"], AggNumber::Int(2));
        assert_eq!(dsg[0].observed["rate_pct_per_hour"], AggNumber::Int(120));
        // 反序输入按 time 升序（fixture wire 反序语义）：2 触发＋1 慢放电不报。
        let records = vec![
            step_rec(4, "system.discharge_step", 7_260_000.0, 48.0),
            step_rec(3, "system.discharge_step", 7_200_000.0, 50.0),
            step_rec(2, "system.discharge_step", 3_600_000.0, 80.0),
            step_rec(1, "system.discharge_step", 0.0, 90.0),
        ];
        let r = derive_findings(&records, "x");
        let dsg = rule_findings(&r, RULE_B_DSG);
        assert_eq!(dsg.len(), 2);
        assert_eq!(dsg[0].finding_id, "B-DSG-RAPID-001");
        assert_eq!(dsg[1].finding_id, "B-DSG-RAPID-002");
        // 负例：rate 19.9 / drop 1.9 / interval 59999 均不报。
        let neg = vec![
            step_rec(1, "system.discharge_step", 0.0, 90.0),
            step_rec(2, "system.discharge_step", 3_600_000.0, 70.1),
        ];
        assert!(
            rule_findings(&derive_findings(&neg, "x"), RULE_B_DSG).is_empty(),
            "rate 19.9 不报"
        );
        let neg = vec![
            step_rec(1, "system.discharge_step", 0.0, 90.0),
            step_rec(2, "system.discharge_step", 60_000.0, 88.1),
        ];
        assert!(
            rule_findings(&derive_findings(&neg, "x"), RULE_B_DSG).is_empty(),
            "drop 1.9 不报"
        );
        let neg = vec![
            step_rec(1, "system.discharge_step", 0.0, 90.0),
            step_rec(2, "system.discharge_step", 59_999.0, 88.0),
        ];
        assert!(
            rule_findings(&derive_findings(&neg, "x"), RULE_B_DSG).is_empty(),
            "interval 59999 不报"
        );
    }

    #[test]
    fn b_dsg_skips_and_invalid() {
        // absent → INSUFFICIENT_SAMPLES 固定模板。
        let r = derive_findings(&[bt(1000, 0)], "x");
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_DSG
            && s.reason_code == "INSUFFICIENT_SAMPLES"
            && s.detail == "metric system.discharge_step absent"));
        // 单步 → INSUFFICIENT_SAMPLES。
        let r = derive_findings(&[step_rec(1, "system.discharge_step", 0.0, 90.0)], "x");
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_DSG
            && s.reason_code == "INSUFFICIENT_SAMPLES"
            && s.detail == "fewer than 2 valid system.discharge_step records"));
        // level 越界/非有限 → 排除＋PARTIAL_DATA 计数；余有效步仍评估。
        let records = vec![
            step_rec(1, "system.discharge_step", 0.0, 90.0),
            step_rec(2, "system.discharge_step", 60_000.0, 101.0),
            step_rec(3, "system.discharge_step", 120_000.0, f64::NAN),
            step_rec(4, "system.discharge_step", 180_000.0, 88.0),
        ];
        let r = derive_findings(&records, "x");
        let dsg = rule_findings(&r, RULE_B_DSG);
        assert_eq!(dsg.len(), 1, "interval 180000/drop 2/rate 40 触发");
        assert_eq!(dsg[0].observed["interval_msec"], AggNumber::Int(180_000));
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_DSG
            && s.reason_code == "PARTIAL_DATA"
            && s.detail.contains('2')));
        // time 非严格递增区间 → 跳过（等时对不报，不猜值）。
        let records = vec![
            step_rec(1, "system.discharge_step", 0.0, 90.0),
            step_rec(2, "system.discharge_step", 60_000.0, 88.0),
            step_rec(3, "system.discharge_step", 60_000.0, 86.0),
            step_rec(4, "system.discharge_step", 120_000.0, 84.0),
        ];
        let r = derive_findings(&records, "x");
        assert_eq!(
            rule_findings(&r, RULE_B_DSG).len(),
            2,
            "等时对跳过；两相邻有效区间触发"
        );
    }

    #[test]
    fn b_chg_fires_and_negatives() {
        // drop=1（＝阈值）触发；无时距/掉电率门；observed 无 rate 键。
        let records = vec![
            step_rec(1, "system.charge_step", 0.0, 36.0),
            step_rec(2, "system.charge_step", 3_600_000.0, 38.0),
            step_rec(3, "system.charge_step", 7_200_000.0, 37.0),
        ];
        let r = derive_findings(&records, "x");
        let chg = rule_findings(&r, RULE_B_CHG);
        assert_eq!(chg.len(), 1);
        assert_eq!(chg[0].finding_id, "B-CHG-ANOMALY-001");
        assert_eq!(chg[0].observed["from_level"], AggNumber::Float(38.0));
        assert_eq!(chg[0].observed["to_level"], AggNumber::Float(37.0));
        assert_eq!(chg[0].observed["drop_pct"], AggNumber::Int(1));
        assert_eq!(chg[0].observed["interval_msec"], AggNumber::Int(3_600_000));
        assert!(!chg[0].observed.contains_key("rate_pct_per_hour"));
        assert_eq!(chg[0].threshold.len(), 1);
        assert_eq!(chg[0].threshold["min_drop_pct"], AggNumber::Float(1.0));
        assert_eq!(chg[0].evidence_record_ids.len(), 2);
        // 正常递增不报；drop 0.9 不报；小时距大回落触发（无时距门）。
        let r = derive_findings(
            &[
                step_rec(1, "system.charge_step", 0.0, 36.0),
                step_rec(2, "system.charge_step", 3_600_000.0, 38.0),
            ],
            "x",
        );
        assert!(rule_findings(&r, RULE_B_CHG).is_empty());
        let r = derive_findings(
            &[
                step_rec(1, "system.charge_step", 0.0, 36.0),
                step_rec(2, "system.charge_step", 3_600_000.0, 35.1),
            ],
            "x",
        );
        assert!(rule_findings(&r, RULE_B_CHG).is_empty(), "drop 0.9 不报");
        let r = derive_findings(
            &[
                step_rec(1, "system.charge_step", 0.0, 50.0),
                step_rec(2, "system.charge_step", 1000.0, 40.0),
            ],
            "x",
        );
        assert_eq!(rule_findings(&r, RULE_B_CHG).len(), 1, "B-CHG 无时距门");
        // absent/单步 → skip。
        let r = derive_findings(&[bt(1000, 0)], "x");
        assert!(r.skipped.iter().any(|s| s.rule_id == RULE_B_CHG
            && s.reason_code == "INSUFFICIENT_SAMPLES"
            && s.detail == "metric system.charge_step absent"));
        let r = derive_findings(&[step_rec(1, "system.charge_step", 0.0, 36.0)], "x");
        assert!(r
            .skipped
            .iter()
            .any(|s| s.rule_id == RULE_B_CHG && s.reason_code == "INSUFFICIENT_SAMPLES"));
    }

    #[test]
    fn b_kwl_fires_boundaries_and_sentinel() {
        // max>阈值触发：Int 保真＋current 上下文（D7 折叠）＋duration（battery.time）。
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
        assert_eq!(kwl[0].observed["duration_msec"], AggNumber::Int(7_200_000));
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
        assert!(!kwl[0].observed.contains_key("duration_msec"));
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
        // 字段全缺（v<19）→ INSUFFICIENT_SAMPLES 版本模板。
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
            && s.detail == "partial_max_duration_msec absent (version <19)"));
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
        assert_eq!(
            ids,
            vec![
                "A-FG-OFFSCREEN-001",
                "B-CHG-ANOMALY-001",
                "B-DSG-RAPID-001",
                "B-KWL-MAX-001",
            ]
        );
        // D4 甲：共享 64＋稳定序；B-DSG 50 区间＋B-KWL 20 实体＝70 → 截断，
        // B-KWL 饿死至 14（洪泛风险登记；每规则上限属 fast-follow）。
        let mut records = Vec::new();
        for k in 0..=50i64 {
            records.push(step_rec(
                (k + 1) as u8,
                "system.discharge_step",
                (k * 60_000) as f64,
                (100 - 2 * k) as f64,
            ));
        }
        for k in 0..20u8 {
            records.push(wl_rec(
                100 + k,
                &format!("package|p{k}|1"),
                i(1_800_001),
                None,
            ));
        }
        let r1 = derive_findings(&records, "x");
        let r2 = derive_findings(&records, "x");
        assert_eq!(
            serde_json::to_string(&r1).unwrap(),
            serde_json::to_string(&r2).unwrap(),
            "确定性"
        );
        assert!(r1.truncated);
        assert_eq!(r1.findings.len(), MAX_FINDINGS);
        assert_eq!(rule_findings(&r1, RULE_B_DSG).len(), 50);
        let bkwl = rule_findings(&r1, RULE_B_KWL);
        assert_eq!(bkwl.len(), 14, "共享预算稳定序截断：B-KWL 饿死");
        assert_eq!(bkwl[0].finding_id, "B-KWL-MAX-001");
        assert_eq!(bkwl[13].finding_id, "B-KWL-MAX-014");
    }

    #[test]
    fn b_step_rules_use_value_time_not_record_time() {
        // record.time（wall_clock）与 values.time_msec 不同域：record.time 误导
        // 不影响规则（仅用 values.time_msec 同域差值；设计 §7 红线）。
        let mut s1 = step_rec(1, "system.discharge_step", 0.0, 90.0);
        let mut s2 = step_rec(2, "system.discharge_step", 3_600_000.0, 70.0);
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
        let dsg = rule_findings(&r, RULE_B_DSG);
        assert_eq!(dsg.len(), 1);
        assert_eq!(
            dsg[0].observed["interval_msec"],
            AggNumber::Int(3_600_000),
            "values 域，非 record.time 域"
        );
        // 反向负例：values 时距 1000ms（不触发）但 record.time 相距极远 → 仍不触发。
        let mut s1 = step_rec(1, "system.discharge_step", 0.0, 90.0);
        let mut s2 = step_rec(2, "system.discharge_step", 1000.0, 70.0);
        s1.time = Some(bh_domain::time::TimePoint::new(
            Clock::WallClock,
            1,
            SegmentId(0),
            bh_domain::time::TimeQuality::Exact,
        ));
        s2.time = Some(bh_domain::time::TimePoint::new(
            Clock::WallClock,
            999_999_999,
            SegmentId(0),
            bh_domain::time::TimeQuality::Exact,
        ));
        let r = derive_findings(&[s1, s2], "x");
        assert!(rule_findings(&r, RULE_B_DSG).is_empty(), "跨域比较禁止");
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
}
