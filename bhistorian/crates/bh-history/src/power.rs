//! 低功耗状态解析与差分（M1-2-b）。
//!
//! 锚点：`parsePowerStates`（GO:1569-1633）、`subtractPowerStates`（GO:1635-1675）。
//! 线格式：`state_<idx> name=<n> time=<ms> count=<c> [voter_<i> name=<n> time=<ms> count=<c> ...]`。
//! 正则 `stateREString`/`voterREString`/`fullPowerStateRE`（GO:1558-1567）按字面词法实现为
//! 空白分词解析（等价于 `FindAllString` 对合法线格式的切分）。

use crate::types::{PowerState, Voter};

/// `parsePowerStates`（GO:1569-1633）。
pub fn parse_power_states(input: &str) -> Result<Vec<PowerState>, String> {
    let tokens: Vec<&str> = input.split_whitespace().collect();
    if !tokens.iter().any(|t| state_level(t).is_some()) {
        return Err(format!("invalid power_state line: \"{}\"", input));
    }

    let mut states = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let Some(level) = state_level(tokens[i]) else {
            i += 1;
            continue;
        };
        let name = field(tokens.get(i + 1), "name=")?;
        let time = parse_int(field(tokens.get(i + 2), "time=")?, "power state time")?;
        let count = parse_int(field(tokens.get(i + 3), "count=")?, "power state count")?;
        let mut ps = PowerState {
            battery_level: 0,
            start: 0,
            level,
            name: name.to_string(),
            voters: Vec::new(),
            time,
            count: count as i32,
        };
        i += 4;

        while i < tokens.len() {
            let Some(_voter_idx) = tokens[i]
                .strip_prefix("voter_")
                .and_then(|s| s.parse::<i32>().ok())
            else {
                break;
            };
            let vname = field(tokens.get(i + 1), "name=")?;
            let vtime = parse_int(field(tokens.get(i + 2), "time=")?, "voter time")?;
            let vcount = parse_int(field(tokens.get(i + 3), "count=")?, "voter count")?;
            ps.voters.push(Voter {
                name: vname.to_string(),
                time: vtime,
                count: vcount as i32,
            });
            i += 4;
        }
        states.push(ps);
    }
    Ok(states)
}

fn state_level(token: &str) -> Option<i32> {
    token.strip_prefix("state_")?.parse::<i32>().ok()
}

fn field<'a>(token: Option<&&'a str>, prefix: &str) -> Result<&'a str, String> {
    match token {
        Some(t) => t
            .strip_prefix(prefix)
            .ok_or_else(|| format!("couldn't find power state info in \"{}\"", t)),
        None => Err("couldn't find power state info in \"\"".to_string()),
    }
}

fn parse_int(value: &str, what: &str) -> Result<i64, String> {
    value
        .parse::<i64>()
        .map_err(|e| format!("error getting {} from string: {}", what, e))
}

/// `subtractPowerStates`（GO:1635-1675）：subtrahend 从 minuend 中减去。
pub fn subtract_power_states(min: &PowerState, sub: &PowerState) -> Result<PowerState, String> {
    if sub.level != min.level {
        return Err(format!(
            "power state levels are different. sub = {}, min = {}",
            sub.level, min.level
        ));
    }
    if sub.name != min.name {
        return Err(format!(
            "power state names are different. sub = \"{}\", min = \"{}\"",
            sub.name, min.name
        ));
    }
    let svl = sub.voters.len();
    if svl != min.voters.len() {
        return Err(format!(
            "power states have different number of voters. sub has {}, min has {}",
            svl,
            min.voters.len()
        ));
    }
    let mut ps = PowerState {
        level: min.level,
        name: min.name.clone(),
        battery_level: min.battery_level - sub.battery_level,
        time: min.time - sub.time,
        count: min.count - sub.count,
        voters: Vec::new(),
        start: 0,
    };
    let mut min_voters = min.voters.clone();
    let mut sub_voters = sub.voters.clone();
    min_voters.sort_by(|a, b| a.name.cmp(&b.name));
    sub_voters.sort_by(|a, b| a.name.cmp(&b.name));
    for i in 0..svl {
        let m = &min_voters[i];
        let s = &sub_voters[i];
        if m.name != s.name {
            return Err(format!(
                "power state voter #{} names are different. sub.V = \"{}\", min.V = \"{}\"",
                i, s.name, m.name
            ));
        }
        ps.voters.push(Voter {
            name: m.name.clone(),
            time: m.time - s.time,
            count: m.count - s.count,
        });
    }
    Ok(ps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_states_with_and_without_voters() {
        let input = "state_1 name=XO_shutdown time=0 count=0 voter_1 name=APSS time=4000 count=4 voter_2 name=MPSS time=5000 count=5 state_2 name=VMIN time=3500 count=10";
        let states = parse_power_states(input).expect("power states");
        assert_eq!(states.len(), 2);
        assert_eq!(states[0].level, 1);
        assert_eq!(states[0].name, "XO_shutdown");
        assert_eq!(states[0].voters.len(), 2);
        assert_eq!(states[0].voters[1].time, 5000);
        assert_eq!(states[1].name, "VMIN");
        assert_eq!(states[1].time, 3500);
        assert!(states[1].voters.is_empty());
    }

    #[test]
    fn rejects_invalid_input() {
        assert_eq!(
            parse_power_states("9,h,1000,-w"),
            Err("invalid power_state line: \"9,h,1000,-w\"".to_string())
        );
    }

    #[test]
    fn subtracts_matching_states() {
        let min = PowerState {
            name: "XO".to_string(),
            level: 1,
            time: 9000,
            count: 9,
            voters: vec![Voter {
                name: "APSS".to_string(),
                time: 500,
                count: 2,
            }],
            ..PowerState::default()
        };
        let sub = PowerState {
            name: "XO".to_string(),
            level: 1,
            time: 4000,
            count: 4,
            voters: vec![Voter {
                name: "APSS".to_string(),
                time: 200,
                count: 1,
            }],
            ..PowerState::default()
        };
        let diff = subtract_power_states(&min, &sub).expect("subtract");
        assert_eq!(diff.time, 5000);
        assert_eq!(diff.voters[0].time, 300);
    }
}
