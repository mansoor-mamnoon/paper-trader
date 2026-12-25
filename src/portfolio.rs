//! A single target book for all symbols. Integer basis points make caps exact.
use crate::store::State;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_NAMES: usize = 15;
pub const MIN_NAMES: usize = 10;
pub const NAME: u32 = 1500;
pub const SECTOR: u32 = 3000;
pub const TOTAL: u32 = 10000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Choice {
    pub symbol: String,
    pub sleeve: String,
    // Model input is a sizing preference. Only the funded ceiling in basis
    // points is serialized on a reviewed order.
    #[serde(alias = "weight_units")]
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

/// The review history survives later votes and sizing changes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Verdict {
    pub symbol: String,
    pub stage: String,
    pub sleeve: String,
    pub from_bps: u32,
    pub to_bps: u32,
    pub approve: bool,
    pub basis: String,
    pub reason: String,
    pub correction: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub targets: Vec<Target>,
    /// Older ballots rounded every holding separately.
    pub balanced_weights: bool,
    /// Total outside stocks, including unspendable dividend entitlements.
    pub cash_bps: u32,
    pub due_bps: u32,
    pub constraints: Vec<String>,
    pub review: String,
    pub verdicts: Vec<Verdict>,
    pub requested_bps: Option<u32>,
    /// Relative manager preferences, before limits and review. Older ballots
    /// only stored the sum of the absolute requests.
    pub preference_units: BTreeMap<String, u32>,
    /// Conditional reductions that fund purchases, never cash withdrawals.
    pub funding_trims: BTreeMap<String, u32>,
    pub cash_reviewed: bool,
    pub omitted: Vec<String>,
    pub blocks: BTreeMap<String, String>,
}

/// At fixed marks, how much trading is discretionary? Apply the name cap
/// first so a holding above both limits is not counted twice.
#[derive(Debug, Serialize)]
pub struct Turnover {
    pub purchases_bps: u32,
    pub sales_bps: u32,
    pub minimum_sales_for_caps_bps: u32,
    pub additional_sales_bps: u32,
    pub estimated_cost_bps: f64,
}

pub fn due_bps(state: &State) -> u32 {
    let equity = state.equity();
    if equity <= 0. {
        return 0;
    }
    ((state.dividends.value() / equity * f64::from(TOTAL)).floor() as u32).min(TOTAL)
}

impl Plan {
    pub fn free_cash_bps(&self) -> u32 {
        self.cash_bps.saturating_sub(self.due_bps)
    }

    /// Older all-hold ballots could generate sales solely from rounding.
    /// Use only the ballot, even if the next open gaps. Require proof that
    /// each limit holds including the full half-bp rounding uncertainty.
    pub fn rounding_only(&self) -> bool {
        if self.balanced_weights || self.cash_bps != 0 {
            return false;
        }
        let mut sectors = BTreeMap::new();
        let (mut held, mut target) = (0u64, 0u64);
        for t in &self.targets {
            if t.current_bps >= NAME
                || t.choice.desired_bps != t.current_bps
                || t.target_bps > t.current_bps
                || !matches!(t.action.as_str(), "TRIM" | "HOLD" | "SKIP")
                || !t.choice.replaces.is_empty()
            {
                return false;
            }
            let upper = sectors.entry(&t.sector).or_insert(0u64);
            *upper += u64::from(2 * t.current_bps + 1);
            if *upper > u64::from(2 * SECTOR) {
                return false;
            }
            held += u64::from(t.current_bps);
            target += u64::from(t.target_bps);
        }
        target == u64::from(TOTAL)
            && held > target
            && 2 * (held - target) <= self.targets.len() as u64
    }

    pub fn turnover(&self) -> Turnover {
        let mut allowed = BTreeMap::<&str, u32>::new();
        let (mut purchases, mut sales, mut held) = (0, 0, 0);
        for t in &self.targets {
            held += t.current_bps;
            *allowed.entry(&t.sector).or_default() += t.current_bps.min(NAME);
            purchases += t.target_bps.saturating_sub(t.current_bps);
            sales += t.current_bps.saturating_sub(t.target_bps);
        }
        let retained = allowed
            .values()
            .map(|&v| v.min(SECTOR))
            .sum::<u32>()
            .min(TOTAL);
        let required = held - retained;
        Turnover {
            purchases_bps: purchases,
            sales_bps: sales,
            minimum_sales_for_caps_bps: required,
            additional_sales_bps: sales.saturating_sub(required),
            estimated_cost_bps: f64::from(purchases + sales) * crate::execution::SLIPPAGE,
        }
    }
}

pub(crate) fn legacy_current(state: &State, symbol: &str) -> u32 {
    let equity = state.equity();
    if equity <= 0. {
        return 0;
    }
    state.positions.get(symbol).map_or(0, |p| {
        (p.market_value / equity * f64::from(TOTAL)).round() as u32
    })
}

/// Round the components of a known total together. Equal remainders go
/// to the alphabetically first key, independent of the manager's order.
fn apportion<'a>(exact: &BTreeMap<&'a str, f64>, total: u32) -> BTreeMap<&'a str, u32> {
    let mut result = BTreeMap::new();
    let mut residues = Vec::new();
    let mut left = total;
    for (&key, &value) in exact {
        let floor = value.floor() as u32;
        result.insert(key, floor);
        left = left.saturating_sub(floor);
        residues.push((key, value.fract()));
    }
    residues.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    for (key, _) in residues.into_iter().take(left as usize) {
        *result.get_mut(key).unwrap() += 1;
    }
    result
}

/// Keep both the book and each sector within a basis point of their
/// actual weight. Rounding a collection of holds must never create a sale.
pub fn current(state: &State, symbol: &str) -> u32 {
    let equity = state.equity();
    let Some(held) = state.positions.get(symbol).filter(|_| equity > 0.) else {
        return 0;
    };
    let mut sectors = BTreeMap::new();
    let mut stocks = BTreeMap::new();
    for (s, p) in &state.positions {
        let weight = p.market_value / equity * f64::from(TOTAL);
        *sectors.entry(p.sector.as_str()).or_insert(0.) += weight;
        if p.sector == held.sector {
            stocks.insert(s.as_str(), weight);
        }
    }
    let invested = sectors.values().sum::<f64>().round() as u32;
    let sector = apportion(&sectors, invested.min(TOTAL))[held.sector.as_str()];
    apportion(&stocks, sector)[symbol]
}

/// Scale only when a binding limit requires it. Allocate remaining basis
/// points by largest remainder, breaking ties in manager preference order.
pub(crate) fn cap(amounts: &mut [u32], indices: &[usize], limit: u32) {
    let sum: u32 = indices.iter().map(|&i| amounts[i]).sum();
    if sum <= limit {
        return;
    }
    let mut remaining = limit;
    let mut residues = Vec::new();
    for &i in indices {
        let product = amounts[i] * limit;
        amounts[i] = product / sum;
        remaining -= amounts[i];
        residues.push((std::cmp::Reverse(product % sum), i));
    }
    residues.sort();
    for (_, i) in residues.into_iter().take(remaining as usize) {
        amounts[i] += 1;
    }
}

/// Positive targets are absolute authorizations. Preserve the remaining
/// incumbent book before sizing buys. A blocked buy cannot consume funds
/// and a blocked sale can only be cut for a binding risk limit.
pub fn allocate(
    state: &State,
    choices: Vec<Choice>,
    sectors: &BTreeMap<String, String>,
    add: &BTreeSet<String>,
) -> Plan {
    allocate_with(state, choices, sectors, add, |_, _, _| {})
}

/// After eligibility, slots and sector limits, only feasible increases may
/// compete for funding. Historical simulations retain their original rules.
pub(crate) fn allocate_with(
    state: &State,
    choices: Vec<Choice>,
    sectors: &BTreeMap<String, String>,
    add: &BTreeSet<String>,
    fund: impl FnOnce(&mut Plan, &mut [u32], &[u32]),
) -> Plan {
    let mut plan = Plan {
        cash_bps: TOTAL,
        balanced_weights: true,
        due_bps: due_bps(state),
        ..Plan::default()
    };
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    let mut keep = Vec::new();
    let mut increases = Vec::new();
    let mut seen = BTreeSet::new();
    for choice in choices {
        let s = &choice.symbol;
        let Some(sector) = sectors.get(s) else {
            continue;
        };
        if !seen.insert(s.clone()) {
            continue;
        }
        let now = current(state, s);
        let desired = choice.desired_bps.min(NAME);
        groups.entry(sector.clone()).or_default().push(keep.len());
        keep.push(now.min(desired));
        increases.push(if add.contains(s) {
            desired.saturating_sub(now)
        } else {
            0
        });
        plan.targets.push(Target {
            sector: sector.clone(),
            current_bps: now,
            target_bps: 0,
            action: String::new(),
            choice,
        });
    }
    let all: Vec<_> = (0..keep.len()).collect();
    for indices in groups.values() {
        cap(&mut keep, indices, SECTOR);
    }
    // Defensive ceiling if an invalid book reaches allocation.
    cap(&mut keep, &all, TOTAL);
    let mut slots = MAX_NAMES.saturating_sub(
        plan.targets
            .iter()
            .filter(|t| state.positions.contains_key(&t.choice.symbol) && t.choice.desired_bps > 0)
            .count(),
    );
    for (i, t) in plan.targets.iter().enumerate() {
        if increases[i] > 0 && !state.positions.contains_key(&t.choice.symbol) {
            if slots == 0 || groups[&t.sector].iter().map(|&j| keep[j]).sum::<u32>() >= SECTOR {
                increases[i] = 0;
            } else {
                slots -= 1;
            }
        }
    }
    for indices in groups.values() {
        cap(
            &mut increases,
            indices,
            SECTOR - indices.iter().map(|&i| keep[i]).sum::<u32>(),
        );
    }
    fund(&mut plan, &mut keep, &increases);
    cap(
        &mut increases,
        &all,
        plan.free_cash_bps()
            .saturating_sub(keep.iter().sum::<u32>()),
    );
    for (i, t) in plan.targets.iter_mut().enumerate() {
        t.target_bps = keep[i] + increases[i];
        plan.cash_bps -= t.target_bps;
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
        explain_cut(t);
    }
    describe_capacity(&mut plan);
    plan
}

pub fn explain_cut(t: &mut Target) {
    // Do not repeat a previous pass's risk note copied by the model.
    let mut text = t.choice.reason.as_str();
    while let Some(suffix) = text.strip_prefix("Required exposure cut to ")
        && let Some((number, rest)) = suffix.split_once(" bp under stock and sector limits. ")
        && number.parse::<u32>().is_ok()
    {
        text = rest;
    }
    t.choice.reason = if t.target_bps < t.current_bps.min(t.choice.desired_bps) {
        format!(
            "Required exposure cut to {} bp under stock and sector limits. {text}",
            t.target_bps
        )
    } else {
        text.to_owned()
    };
}

pub fn describe_capacity(plan: &mut Plan) {
    let n = plan.targets.iter().filter(|t| t.target_bps > 0).count();
    if n < MIN_NAMES {
        plan.constraints.push(format!("Only {n} funded names after evidence and exposure checks. Target {MIN_NAMES}–{MAX_NAMES}."));
    }
    if plan.cash_bps > 0 {
        plan.constraints.push(format!(
            "{} bp left after approved targets and exposure limits.",
            plan.cash_bps
        ));
    }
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
                sleeve: ["quality", "momentum", "event"][i % 3].into(),
                desired_bps: 1000,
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
    fn legacy_exception_requires_a_pure_hold_and_unambiguous_limits() {
        let mut p = plan(10, 5);
        p.balanced_weights = false;
        for t in &mut p.targets {
            t.current_bps = t.target_bps;
            t.action = "HOLD".into();
        }
        p.targets[0].current_bps += 1;
        p.targets[0].choice.desired_bps += 1;
        p.targets[0].action = "TRIM".into();
        assert!(p.rounding_only());
        p.targets[0].choice.desired_bps -= 1;
        assert!(!p.rounding_only());
        p.targets[0].choice.desired_bps += 1;
        p.targets[1].sector = p.targets[0].sector.clone();
        assert!(!p.rounding_only());
        p.targets[0].current_bps = NAME + 1;
        assert!(!p.rounding_only());
    }

    #[test]
    fn rounding_never_trims_an_unchanged_funded_book() {
        let mut state = State {
            cash: 0.3,
            ..State::default()
        };
        let mut sectors = BTreeMap::new();
        for (i, value) in [
            999.6, 999.6, 1000.6, 1000.6, 1000.6, 1000.6, 999.6, 999.6, 999.6, 999.3,
        ]
        .into_iter()
        .enumerate()
        {
            let symbol = format!("S{i}");
            let sector = format!("g{}", if i == 5 { 3 } else { i / 3 });
            sectors.insert(symbol.clone(), sector.clone());
            state.positions.insert(
                symbol,
                crate::store::Position {
                    sector,
                    market_value: value,
                    ..Default::default()
                },
            );
        }
        assert!(
            sectors
                .keys()
                .map(|s| legacy_current(&state, s))
                .sum::<u32>()
                > TOTAL
        );
        let choices = sectors
            .keys()
            .map(|s| Choice {
                symbol: s.clone(),
                sleeve: "retained".into(),
                reason: "hold".into(),
                desired_bps: current(&state, s),
                replaces: String::new(),
            })
            .collect();
        let p = allocate(&state, choices, &sectors, &BTreeSet::new());
        assert_eq!(p.cash_bps, 0);
        assert!(p.targets.iter().all(|t| t.action == "HOLD"));
        assert_eq!(p.turnover().sales_bps, 0);
        let tied = apportion(&BTreeMap::from([("B", 999.5), ("A", 999.5)]), 1999);
        assert_eq!(tied["A"], 1000);
        assert_eq!(tied["B"], 999);
    }

    #[test]
    fn overlapping_caps_do_not_exaggerate_unavoidable_trades() {
        let mut p = plan(5, 1);
        for (t, (held, target)) in
            p.targets
                .iter_mut()
                .zip([(2600, 1000), (1800, 1000), (800, 0), (0, 1000), (1200, 0)])
        {
            t.current_bps = held;
            t.target_bps = target;
        }
        let estimate = p.turnover();
        assert_eq!(estimate.minimum_sales_for_caps_bps, 3400);
        assert_eq!(estimate.additional_sales_bps, 1000);
        assert_eq!(estimate.sales_bps, 4400);
        assert_eq!(estimate.purchases_bps, 1000);
        assert!((estimate.estimated_cost_bps - 10.8).abs() < 1e-8);
    }

    #[test]
    fn sparse_sleeves_do_not_inflate_targets_or_fund_buys_with_implicit_sales() {
        let mut state = State {
            cash: 900.,
            ..State::default()
        };
        state.positions.insert(
            "OLD".into(),
            crate::store::Position {
                market_value: 100.,
                ..Default::default()
            },
        );
        let mut choices = plan(2, 2)
            .targets
            .into_iter()
            .map(|t| t.choice)
            .collect::<Vec<_>>();
        choices[0].symbol = "OLD".into();
        choices[1].symbol = "PFG".into();
        choices[1].desired_bps = 500;
        let p = allocate(
            &state,
            choices,
            &BTreeMap::from([
                ("OLD".into(), "software".into()),
                ("PFG".into(), "finance".into()),
            ]),
            &BTreeSet::from(["PFG".into()]),
        );
        assert_eq!(p.targets[0].action, "HOLD");
        assert_eq!(p.targets[1].target_bps, 500);
        assert_eq!(p.cash_bps, 8500);
    }

    #[test]
    fn overexposure_cuts_are_proportional_before_offering_new_risk() {
        let mut state = State {
            cash: 400.,
            ..State::default()
        };
        let mut choices = vec![];
        let mut sectors = BTreeMap::new();
        for (i, bps) in [3000, 1500, 1500, 0].into_iter().enumerate() {
            let s = format!("S{i}");
            if bps > 0 {
                state.positions.insert(
                    s.clone(),
                    crate::store::Position {
                        market_value: f64::from(bps) / 10.,
                        quantity: 1.,
                        ..Default::default()
                    },
                );
            }
            sectors.insert(s.clone(), "software".into());
            choices.push(Choice {
                symbol: s,
                sleeve: "retained".into(),
                desired_bps: bps.max(1000),
                replaces: String::new(),
                reason: "Retain".into(),
            });
        }
        let plan = allocate(&state, choices, &sectors, &BTreeSet::from(["S3".into()]));
        assert_eq!(
            plan.targets
                .iter()
                .map(|t| t.target_bps)
                .collect::<Vec<_>>(),
            [1000, 1000, 1000, 0]
        );
        assert!(
            plan.targets[..3]
                .iter()
                .all(|t| t.choice.reason.contains("Required exposure cut"))
        );
    }

    #[test]
    fn full_deployment_and_sector_caps() {
        for n in 1..=24 {
            for g in 1..=8 {
                let p = plan(n, g);
                assert!(p.targets.iter().filter(|t| t.target_bps > 0).count() <= MAX_NAMES);
                assert!(
                    p.targets
                        .iter()
                        .all(|t| t.target_bps <= t.choice.desired_bps)
                );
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
