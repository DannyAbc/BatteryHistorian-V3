use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::findings::{
    CHG_MIN_DROP_PCT, DOZE_MIN_MAH_SHARE, DOZE_MIN_PCT, DSG_MIN_DROP_PCT, DSG_MIN_INTERVAL_MSEC,
    DSG_MIN_RATE_PCT_PER_HOUR, FG_MIN_FOREGROUND_MSEC, KWL_MAX_MIN_SINGLE_HOLD_MSEC,
    KWL_MIN_WAKELOCK_MSEC, RULE_A_DOZE, RULE_A_FG, RULE_A_KWL, RULE_B_CHG, RULE_B_DSG, RULE_B_KWL,
};
use crate::history_findings::{
    DOZE_INTRUSION_MIN_HOLD_MSEC, KWL_SESSION_MIN_HOLD_MSEC, RULE_B2_DOZE, RULE_B2_KWL,
    RULE_B2_SCREEN, RULE_B2_WAKE, SCREEN_OFF_MIN_DROP_PCT, SCREEN_OFF_MIN_RATE_PCT_PER_HOUR,
    SCREEN_OFF_MIN_SESSION_MSEC, WAKEUP_STORM_MIN_COUNT, WAKEUP_STORM_WINDOW_MSEC,
};

pub const SCREEN_OFF_MILD_MIN_RATE_PCT_PER_HOUR: f64 = 0.8;
pub const SCREEN_OFF_MILD_MIN_SESSION_MSEC: i64 = 3 * 3_600_000;
pub const SCREEN_OFF_MILD_MIN_DROP_PCT: f64 = 5.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleConfig {
    #[serde(default)]
    pub rules: BTreeMap<String, BTreeMap<String, f64>>,
}

impl RuleConfig {
    pub fn from_json(text: &str) -> Result<Self, String> {
        let config: Self = serde_json::from_str(text).map_err(|e| format!("rules config: {e}"))?;
        for values in config.rules.values() {
            if values.values().any(|v| !v.is_finite()) {
                return Err("rule thresholds must be finite".to_string());
            }
        }
        Ok(config)
    }

    pub fn history(&self) -> Result<HistoryRuleConfig, String> {
        let mut out = HistoryRuleConfig::default();
        for (rule, values) in &self.rules {
            match rule_family(rule) {
                Some(RuleFamily::Findings) if !matches!(rule.as_str(), RULE_B_CHG | RULE_B_DSG) => {
                    continue;
                }
                Some(RuleFamily::Findings | RuleFamily::History) => {}
                None => return Err(format!("unknown rule {rule}")),
            }
            for (key, value) in values {
                match (rule.as_str(), key.as_str()) {
                    (RULE_B_CHG, "min_drop_pct") => {
                        out.chg_min_drop = non_negative(*value, rule, key)?
                    }
                    (RULE_B_CHG, "max_rate_pct_per_hour") => {
                        out.chg_max_rate = non_negative(*value, rule, key)?
                    }
                    (RULE_B_DSG, "min_drop_pct") => {
                        out.dsg_min_drop = non_negative(*value, rule, key)?
                    }
                    (RULE_B_DSG, "min_interval_msec") => {
                        out.dsg_min_interval = integer(*value, rule, key)?
                    }
                    (RULE_B_DSG, "min_rate_pct_per_hour") => {
                        out.dsg_min_rate = non_negative(*value, rule, key)?
                    }
                    (RULE_B_DSG, "max_rate_pct_per_hour") => {
                        out.dsg_max_rate = non_negative(*value, rule, key)?
                    }
                    ("B-SCREEN-OFF-DRAIN", "min_rate_pct_per_hour") => {
                        out.screen_min_rate = non_negative(*value, rule, key)?
                    }
                    ("B-SCREEN-OFF-DRAIN", "min_session_msec") => {
                        out.screen_min_session = integer(*value, rule, key)?
                    }
                    ("B-SCREEN-OFF-DRAIN", "min_drop_pct") => {
                        out.screen_min_drop = non_negative(*value, rule, key)?
                    }
                    ("B-SCREEN-OFF-DRAIN", "mild_min_rate_pct_per_hour") => {
                        out.screen_mild_min_rate = non_negative(*value, rule, key)?
                    }
                    ("B-SCREEN-OFF-DRAIN", "mild_min_session_msec") => {
                        out.screen_mild_min_session = integer(*value, rule, key)?
                    }
                    ("B-SCREEN-OFF-DRAIN", "mild_min_drop_pct") => {
                        out.screen_mild_min_drop = non_negative(*value, rule, key)?
                    }
                    (RULE_B_CHG, "enabled") => out.chg_enabled = binary_flag(*value, rule, key)?,
                    (RULE_B_DSG, "enabled") => out.dsg_enabled = binary_flag(*value, rule, key)?,
                    ("B-SCREEN-OFF-DRAIN", "enabled") => {
                        out.screen_enabled = binary_flag(*value, rule, key)?
                    }
                    ("B-WAKEUP-STORM", "enabled") => {
                        out.wake_enabled = binary_flag(*value, rule, key)?
                    }
                    ("B-KWL-SESSION", "enabled") => {
                        out.kwl_enabled = binary_flag(*value, rule, key)?
                    }
                    ("B-KWL-SESSION", "min_hold_msec") => {
                        out.kwl_min_hold = integer(*value, rule, key)?
                    }
                    ("B-DOZE-INTRUSION", "enabled") => {
                        out.doze_enabled = binary_flag(*value, rule, key)?
                    }
                    ("B-DOZE-INTRUSION", "min_intrusion_hold_msec") => {
                        out.doze_min_hold = integer(*value, rule, key)?
                    }
                    ("B-WAKEUP-STORM", "min_count") => {
                        out.wake_min_count = usize::try_from(integer(*value, rule, key)?)
                            .map_err(|_| format!("{rule}.{key} exceeds usize"))?
                    }
                    ("B-WAKEUP-STORM", "window_msec") => {
                        out.wake_window = integer(*value, rule, key)?
                    }
                    _ => return Err(format!("unknown rule threshold {rule}.{key}")),
                }
            }
        }
        out.validate()
    }

    pub fn findings(&self) -> Result<FindingsRuleConfig, String> {
        let mut out = FindingsRuleConfig::default();
        for (rule, values) in &self.rules {
            match rule_family(rule) {
                Some(RuleFamily::History) => continue,
                Some(RuleFamily::Findings) => {}
                None => return Err(format!("unknown rule {rule}")),
            }
            for (key, value) in values {
                match (rule.as_str(), key.as_str()) {
                    (RULE_A_FG, "enabled") => out.fg_enabled = binary_flag(*value, rule, key)?,
                    (RULE_A_KWL, "enabled") => out.kwl_enabled = binary_flag(*value, rule, key)?,
                    (RULE_A_DOZE, "enabled") => out.doze_enabled = binary_flag(*value, rule, key)?,
                    (RULE_B_CHG, "enabled") => out.chg_enabled = binary_flag(*value, rule, key)?,
                    (RULE_B_DSG, "enabled") => out.dsg_enabled = binary_flag(*value, rule, key)?,
                    (RULE_B_KWL, "enabled") => out.bkwl_enabled = binary_flag(*value, rule, key)?,
                    (RULE_A_FG, "min_foreground_msec") => {
                        out.fg_min_foreground = integer(*value, rule, key)?
                    }
                    (RULE_A_KWL, "min_wakelock_msec") => {
                        out.kwl_min_wakelock = integer(*value, rule, key)?
                    }
                    (RULE_A_DOZE, "min_doze_pct") => {
                        out.doze_min_pct = non_negative(*value, rule, key)?
                    }
                    (RULE_A_DOZE, "min_doze_mah_share") => {
                        out.doze_min_mah_share = non_negative(*value, rule, key)?
                    }
                    (RULE_B_CHG, "min_drop_pct") => {
                        out.chg_min_drop = non_negative(*value, rule, key)?
                    }
                    (RULE_B_DSG, "min_drop_pct") => {
                        out.dsg_min_drop = non_negative(*value, rule, key)?
                    }
                    (RULE_B_DSG, "min_interval_msec") => {
                        out.dsg_min_interval = integer(*value, rule, key)?
                    }
                    (RULE_B_DSG, "min_rate_pct_per_hour") => {
                        out.dsg_min_rate = non_negative(*value, rule, key)?
                    }
                    (RULE_B_KWL, "min_single_hold_msec") => {
                        out.kwl_min_single_hold = integer(*value, rule, key)?
                    }
                    _ => return Err(format!("unknown rule threshold {rule}.{key}")),
                }
            }
        }
        out.validate()
    }
}

#[derive(Clone, Copy)]
enum RuleFamily {
    Findings,
    History,
}

fn rule_family(rule: &str) -> Option<RuleFamily> {
    match rule {
        RULE_A_FG | RULE_A_KWL | RULE_A_DOZE | RULE_B_CHG | RULE_B_DSG | RULE_B_KWL => {
            Some(RuleFamily::Findings)
        }
        RULE_B2_SCREEN | RULE_B2_KWL | RULE_B2_DOZE | RULE_B2_WAKE => Some(RuleFamily::History),
        _ => None,
    }
}

fn non_negative(value: f64, rule: &str, key: &str) -> Result<f64, String> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(format!("{rule}.{key} must be finite and >= 0"))
    }
}

fn binary_flag(value: f64, rule: &str, key: &str) -> Result<bool, String> {
    if value == 0.0 {
        Ok(false)
    } else if value == 1.0 {
        Ok(true)
    } else {
        Err(format!("{rule}.{key} must be 0 or 1"))
    }
}

fn integer(value: f64, rule: &str, key: &str) -> Result<i64, String> {
    if value.is_finite() && value >= 0.0 && value.fract() == 0.0 && value <= i64::MAX as f64 {
        Ok(value as i64)
    } else {
        Err(format!("{rule}.{key} must be a non-negative integer"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRuleConfig {
    pub chg_enabled: bool,
    pub dsg_enabled: bool,
    pub screen_enabled: bool,
    pub wake_enabled: bool,
    pub screen_min_rate: f64,
    pub screen_min_session: i64,
    pub screen_min_drop: f64,
    pub screen_mild_min_rate: f64,
    pub screen_mild_min_session: i64,
    pub screen_mild_min_drop: f64,
    pub kwl_enabled: bool,
    pub doze_enabled: bool,
    pub kwl_min_hold: i64,
    pub doze_min_hold: i64,
    pub wake_min_count: usize,
    pub wake_window: i64,
    pub chg_min_drop: f64,
    pub chg_max_rate: f64,
    pub dsg_min_drop: f64,
    pub dsg_min_interval: i64,
    pub dsg_min_rate: f64,
    pub dsg_max_rate: f64,
}

impl Default for HistoryRuleConfig {
    fn default() -> Self {
        Self {
            chg_enabled: true,
            dsg_enabled: true,
            screen_enabled: true,
            wake_enabled: true,
            screen_min_rate: SCREEN_OFF_MIN_RATE_PCT_PER_HOUR,
            screen_min_session: SCREEN_OFF_MIN_SESSION_MSEC,
            screen_min_drop: SCREEN_OFF_MIN_DROP_PCT,
            screen_mild_min_rate: SCREEN_OFF_MILD_MIN_RATE_PCT_PER_HOUR,
            screen_mild_min_session: SCREEN_OFF_MILD_MIN_SESSION_MSEC,
            screen_mild_min_drop: SCREEN_OFF_MILD_MIN_DROP_PCT,
            kwl_enabled: false,
            doze_enabled: false,
            kwl_min_hold: KWL_SESSION_MIN_HOLD_MSEC,
            doze_min_hold: DOZE_INTRUSION_MIN_HOLD_MSEC,
            wake_min_count: WAKEUP_STORM_MIN_COUNT,
            wake_window: WAKEUP_STORM_WINDOW_MSEC,
            chg_min_drop: CHG_MIN_DROP_PCT,
            chg_max_rate: crate::history_findings::STEP_MAX_RATE_PCT_PER_HOUR,
            dsg_min_drop: DSG_MIN_DROP_PCT,
            dsg_min_interval: DSG_MIN_INTERVAL_MSEC,
            dsg_min_rate: DSG_MIN_RATE_PCT_PER_HOUR,
            dsg_max_rate: crate::history_findings::STEP_MAX_RATE_PCT_PER_HOUR,
        }
    }
}

impl HistoryRuleConfig {
    fn validate(self) -> Result<Self, String> {
        if self.wake_min_count == 0 || self.wake_window == 0 {
            return Err("B-WAKEUP-STORM min_count/window_msec must be positive".to_string());
        }
        if self.chg_max_rate == 0.0 || self.dsg_max_rate == 0.0 {
            return Err("step max_rate_pct_per_hour must be positive".to_string());
        }
        if self.dsg_max_rate < self.dsg_min_rate {
            return Err(
                "B-DSG-RAPID max_rate_pct_per_hour must be >= min_rate_pct_per_hour".to_string(),
            );
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FindingsRuleConfig {
    pub fg_enabled: bool,
    pub kwl_enabled: bool,
    pub doze_enabled: bool,
    pub chg_enabled: bool,
    pub dsg_enabled: bool,
    pub bkwl_enabled: bool,
    pub fg_min_foreground: i64,
    pub kwl_min_wakelock: i64,
    pub doze_min_pct: f64,
    pub doze_min_mah_share: f64,
    pub chg_min_drop: f64,
    pub dsg_min_drop: f64,
    pub dsg_min_interval: i64,
    pub dsg_min_rate: f64,
    pub kwl_min_single_hold: i64,
}

impl Default for FindingsRuleConfig {
    fn default() -> Self {
        Self {
            fg_enabled: true,
            kwl_enabled: true,
            doze_enabled: true,
            chg_enabled: true,
            dsg_enabled: true,
            bkwl_enabled: true,
            fg_min_foreground: FG_MIN_FOREGROUND_MSEC,
            kwl_min_wakelock: KWL_MIN_WAKELOCK_MSEC,
            doze_min_pct: DOZE_MIN_PCT,
            doze_min_mah_share: DOZE_MIN_MAH_SHARE,
            chg_min_drop: CHG_MIN_DROP_PCT,
            dsg_min_drop: DSG_MIN_DROP_PCT,
            dsg_min_interval: DSG_MIN_INTERVAL_MSEC,
            dsg_min_rate: DSG_MIN_RATE_PCT_PER_HOUR,
            kwl_min_single_hold: KWL_MAX_MIN_SINGLE_HOLD_MSEC,
        }
    }
}

impl FindingsRuleConfig {
    fn validate(self) -> Result<Self, String> {
        if self.doze_min_mah_share > 1.0 {
            return Err("A-DOZE-SHARE.min_doze_mah_share must be <= 1".to_string());
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_valid_override() {
        let default = RuleConfig::default().history().unwrap();
        assert_eq!(default.wake_min_count, 100);
        let cfg = RuleConfig::from_json(
            r#"{"rules":{"B-WAKEUP-STORM":{"min_count":20},"B-DOZE-INTRUSION":{"min_intrusion_hold_msec":30000}}}"#,
        )
        .unwrap()
        .history()
        .unwrap();
        assert_eq!(cfg.wake_min_count, 20);
        assert_eq!(cfg.doze_min_hold, 30_000);
        assert_eq!(cfg.screen_min_rate, 3.0);
        assert!(!default.kwl_enabled && !default.doze_enabled);
        assert!(!cfg.kwl_enabled && !cfg.doze_enabled);
        let enabled = RuleConfig::from_json(
            r#"{"rules":{"B-KWL-SESSION":{"enabled":1},"B-DOZE-INTRUSION":{"enabled":1}}}"#,
        )
        .unwrap()
        .history()
        .unwrap();
        assert!(enabled.kwl_enabled && enabled.doze_enabled);
        assert!(
            RuleConfig::from_json(r#"{"rules":{"B-KWL-SESSION":{"enabled":2}}}"#)
                .unwrap()
                .history()
                .is_err()
        );
    }

    #[test]
    fn mixed_rules_configure_both_families() {
        let config = RuleConfig::from_json(
            r#"{"rules":{"B-WAKEUP-STORM":{"min_count":20},"B-DSG-RAPID":{"min_rate_pct_per_hour":12.5}}}"#,
        )
        .unwrap();
        assert_eq!(config.history().unwrap().wake_min_count, 20);
        let findings = config.findings().unwrap();
        assert_eq!(findings.dsg_min_rate, 12.5);
        assert_eq!(findings.dsg_min_interval, DSG_MIN_INTERVAL_MSEC);
    }

    #[test]
    fn enabled_switches_for_all_b2_rules() {
        let cfg = RuleConfig::from_json(
            r#"{"rules":{"B-CHG-ANOMALY":{"enabled":0},"B-DSG-RAPID":{"enabled":0},"B-SCREEN-OFF-DRAIN":{"enabled":0},"B-WAKEUP-STORM":{"enabled":0},"B-KWL-SESSION":{"enabled":1},"B-DOZE-INTRUSION":{"enabled":1}}}"#,
        )
        .unwrap()
        .history()
        .unwrap();
        assert!(!cfg.chg_enabled && !cfg.dsg_enabled && !cfg.screen_enabled && !cfg.wake_enabled);
        assert!(cfg.kwl_enabled && cfg.doze_enabled);
        let default = RuleConfig::default().history().unwrap();
        assert!(
            default.chg_enabled
                && default.dsg_enabled
                && default.screen_enabled
                && default.wake_enabled
        );
        assert!(!default.kwl_enabled && !default.doze_enabled);
        for rule in [
            "B-CHG-ANOMALY",
            "B-DSG-RAPID",
            "B-SCREEN-OFF-DRAIN",
            "B-WAKEUP-STORM",
            "B-KWL-SESSION",
            "B-DOZE-INTRUSION",
        ] {
            let text = format!(r#"{{"rules":{{"{rule}":{{"enabled":2}}}}}}"#);
            assert!(
                RuleConfig::from_json(&text).unwrap().history().is_err(),
                "{rule} enabled=2 必须报错"
            );
        }
    }

    #[test]
    fn findings_enabled_switches() {
        let cfg = RuleConfig::from_json(
            r#"{"rules":{"A-FG-OFFSCREEN":{"enabled":0},"A-KWL-LONG":{"enabled":0},"A-DOZE-SHARE":{"enabled":0},"B-CHG-ANOMALY":{"enabled":0},"B-DSG-RAPID":{"enabled":0},"B-KWL-MAX":{"enabled":0}}}"#,
        )
        .unwrap()
        .findings()
        .unwrap();
        assert!(
            !cfg.fg_enabled
                && !cfg.kwl_enabled
                && !cfg.doze_enabled
                && !cfg.chg_enabled
                && !cfg.dsg_enabled
                && !cfg.bkwl_enabled
        );
        let default = RuleConfig::default().findings().unwrap();
        assert!(
            default.fg_enabled
                && default.kwl_enabled
                && default.doze_enabled
                && default.chg_enabled
                && default.dsg_enabled
                && default.bkwl_enabled
        );
        assert!(
            RuleConfig::from_json(r#"{"rules":{"A-FG-OFFSCREEN":{"enabled":2}}}"#)
                .unwrap()
                .findings()
                .is_err()
        );
    }

    #[test]
    fn unknown_or_invalid_values_fail() {
        for text in [r#"{"rules":{"X":{"x":1}}}"#, r#"{"rules":{"X":{}}}"#] {
            let config = RuleConfig::from_json(text).unwrap();
            assert!(config.history().is_err());
            assert!(config.findings().is_err());
        }
        assert!(
            RuleConfig::from_json(r#"{"rules":{"B-WAKEUP-STORM":{"min_count":1.5}}}"#,)
                .unwrap()
                .history()
                .is_err()
        );
        assert!(
            RuleConfig::from_json(r#"{"rules":{"B-WAKEUP-STORM":{"min_count":0}}}"#,)
                .unwrap()
                .history()
                .is_err()
        );
    }
}
