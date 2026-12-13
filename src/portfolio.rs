//! A single target book for all symbols. Integer basis points make caps exact.
use crate::store::State;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_NAMES: usize = 15;
pub const MIN_NAMES: usize = 10;
pub const NAME: u32 = 1500;
pub const SECTOR: u32 = 3000;
pub const TOTAL: u32 = 10000;
pub const MIX: [(&str, u32); 3] = [("quality", 4000), ("momentum", 3500), ("event", 2500)];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Choice {
    pub symbol: String,
    pub sleeve: String,
    pub desired_bps: u32,
    pub reason: String,
    /// Which holding this candidate would replace, if any.
    pub replaces: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Target {
    pub choice: Choice,
    pub sector: String,
    pub current_bps: u32,
    pub target_bps: u32,
    pub action: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub targets: Vec<Target>,
    pub cash_bps: u32,
    pub constraints: Vec<String>,
    pub review: String,
}

pub fn current(state: &State, symbol: &str) -> u32 {
    let equity = state.equity();
    if equity <= 0. {
        return 0;
    }
    state.positions.get(symbol).map_or(0, |p| {
        (p.market_value / equity * f64::from(TOTAL)).round() as u32
    })
}

/// Choices are already evidence checked, in agent preference order. Incumbents
/// cannot be increased without positive authorization. Risk trims apply to all.
pub fn allocate(
    state: &State,
    choices: Vec<Choice>,
    sectors: &BTreeMap<String, String>,
    add: &BTreeSet<String>,
) -> Plan {
    let mut plan = Plan {
        cash_bps: TOTAL,
        ..Plan::default()
    };
    let mut seen = BTreeSet::new();
    let mut capacity = MAX_NAMES.saturating_sub(
        choices
            .iter()
            .filter(|c| c.desired_bps > 0 && state.positions.contains_key(&c.symbol))
            .count(),
    );
    for choice in choices {
        let s = &choice.symbol;
        let held = state.positions.contains_key(s);
        if !seen.insert(s.clone())
            || (!held && (capacity == 0 || choice.desired_bps == 0 || !add.contains(s)))
        {
            continue;
        }
        let Some(sector) = sectors.get(s) else {
            continue;
        };
        if !held {
            capacity -= 1;
        }
        plan.targets.push(Target {
            sector: sector.clone(),
            current_bps: current(state, s),
            target_bps: 0,
            action: String::new(),
            choice,
        });
    }
    let mut used = BTreeMap::<String, u32>::new();
    // Weighted water filling. First respect the sleeve mix, then redistribute
    // unused room to the remaining approved stocks across sleeves.
    for (sleeve, limit) in MIX.into_iter().chain([("", TOTAL)]) {
        let mut left = limit.min(plan.cash_bps);
        while left > 0 {
            let mut eligible = Vec::new();
            let mut sum = 0;
            for (i, t) in plan.targets.iter().enumerate() {
                let max = if add.contains(&t.choice.symbol) {
                    NAME
                } else {
                    NAME.min(t.current_bps)
                };
                if t.choice.desired_bps > 0
                    && (sleeve.is_empty() || t.choice.sleeve == sleeve)
                    && t.target_bps < max
                    && used.get(&t.sector).copied().unwrap_or_default() < SECTOR
                {
                    let weight = t.choice.desired_bps.min(NAME);
                    eligible.push((i, max, weight));
                    sum += weight;
                }
            }
            if sum == 0 {
                break;
            }
            let amount = left;
            for (i, max, weight) in eligible {
                let t = &mut plan.targets[i];
                let invested = used.entry(t.sector.clone()).or_default();
                let delta = (amount * weight / sum)
                    .max(1)
                    .min(max - t.target_bps)
                    .min(SECTOR - *invested)
                    .min(left);
                t.target_bps += delta;
                *invested += delta;
                left -= delta;
                plan.cash_bps -= delta;
            }
            if left == amount {
                break;
            }
        }
    }
    for t in &mut plan.targets {
        let held = state.positions.contains_key(&t.choice.symbol);
        t.action = match (held, t.target_bps) {
            (false, 0) => "SKIP",
            (false, _) if !t.choice.replaces.is_empty() => "REPLACE",
            (false, _) => "OPEN",
            (true, 0) if t.choice.desired_bps == 0 => "EXIT",
            (true, _) if t.target_bps < t.current_bps => "TRIM",
            (true, _) if t.target_bps > t.current_bps => "ADD",
            _ => "HOLD",
        }
        .into();
    }
    let n = plan.targets.iter().filter(|t| t.target_bps > 0).count();
    if n < MIN_NAMES {
        plan.constraints.push(format!("Only {n} funded names after evidence and exposure checks. Target {MIN_NAMES}–{MAX_NAMES}."));
    }
    if plan.cash_bps > 0 {
        plan.constraints.push(format!(
            "{} bp without authorized stock or sector capacity.",
            plan.cash_bps
        ));
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plan(n: usize, groups: usize) -> Plan {
        let mut sectors = BTreeMap::new();
        let mut choices = vec![];
        for i in 0..n {
            let symbol = format!("S{i}");
            sectors.insert(symbol.clone(), format!("g{}", i % groups));
            choices.push(Choice {
                symbol,
                sleeve: MIX[i % 3].0.into(),
                desired_bps: 500,
                reason: "evidence".into(),
                replaces: String::new(),
            });
        }
        allocate(
            &State::default(),
            choices,
            &sectors,
            &sectors.keys().cloned().collect(),
        )
    }
    #[test]
    fn full_deployment_and_sector_caps() {
        for n in 1..=24 {
            for g in 1..=8 {
                let p = plan(n, g);
                assert!(p.targets.len() <= MAX_NAMES);
                assert_eq!(
                    p.cash_bps + p.targets.iter().map(|t| t.target_bps).sum::<u32>(),
                    TOTAL
                );
                assert!(p.targets.iter().all(|t| t.target_bps <= NAME));
                for i in 0..g {
                    assert!(
                        p.targets
                            .iter()
                            .filter(|t| t.sector == format!("g{i}"))
                            .map(|t| t.target_bps)
                            .sum::<u32>()
                            <= SECTOR
                    );
                }
            }
        }
        assert_eq!(plan(15, 1).cash_bps, 7000);
        assert_eq!(plan(12, 6).cash_bps, 0);
    }
}
