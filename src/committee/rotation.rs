//! Compare an unpaired sale with putting the same dollar into the proposed
//! mix of increases. This does not trace proceeds to any specific purchase.
use super::{Plan, Research, portfolio, round_trip_bps};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
pub(crate) struct Rotation {
    purchases: Vec<String>,
    purchase_bps: u32,
    purchase_forecast_bps: f64,
    round_trip_bps: i32,
    pub(super) net_advantage_bps: BTreeMap<String, f64>,
}

pub(crate) fn compare(
    plan: &Plan,
    r: &Research,
    excluded: impl Fn(&str) -> bool,
) -> Option<Rotation> {
    let mut paired = BTreeSet::new();
    let mut purchases = Vec::new();
    let (mut purchase_bps, mut weighted) = (0u32, 0.);
    for t in &plan.targets {
        let s = &t.choice.symbol;
        if !t.choice.replaces.is_empty() {
            paired.insert(t.choice.replaces.as_str());
            continue;
        }
        if t.target_bps > t.current_bps && !excluded(s) {
            let amount = t.target_bps - t.current_bps;
            weighted += f64::from(amount) * f64::from(r.forecasts.get(s)?.excess_bps);
            purchase_bps += amount;
            purchases.push(s.clone());
        }
    }
    if purchase_bps == 0 {
        return None;
    }
    let purchase_forecast_bps = weighted / f64::from(purchase_bps);
    let cost = round_trip_bps();
    let mut net_advantage_bps = BTreeMap::new();
    for t in &plan.targets {
        let s = &t.choice.symbol;
        if t.target_bps < t.current_bps
            && t.choice.desired_bps < t.current_bps.min(portfolio::NAME)
            && !paired.contains(s.as_str())
            && let Some(sold) = r.forecasts.get(s)
        {
            net_advantage_bps.insert(
                s.clone(),
                purchase_forecast_bps - f64::from(sold.excess_bps) - f64::from(cost),
            );
        }
    }
    (!net_advantage_bps.is_empty()).then_some(Rotation {
        purchases,
        purchase_bps,
        purchase_forecast_bps,
        round_trip_bps: cost,
        net_advantage_bps,
    })
}

/// After purchase vetoes and allocation, a sale justified solely by a
/// better opportunity needs a surviving alternative for the whole cut.
/// Named pairs have a separate two-leg check. Keep risk exits independent.
pub(super) fn unsupported(
    plan: &Plan,
    r: &Research,
    rotations: &BTreeSet<String>,
    excluded: impl Fn(&str) -> bool,
) -> BTreeMap<String, String> {
    let mut blocked = BTreeMap::new();
    if rotations.is_empty() {
        return blocked;
    }
    let mix = compare(plan, r, &excluded);
    let mut left = mix.as_ref().map_or(0, |m| m.purchase_bps);
    let mut sales = plan
        .targets
        .iter()
        .filter(|t| {
            rotations.contains(&t.choice.symbol)
                && (t.action == "EXIT" || t.target_bps < t.current_bps.min(portfolio::NAME))
        })
        .collect::<Vec<_>>();
    // Give available purchases to the largest net advantage first.
    sales.sort_by_key(|t| {
        (
            r.forecasts
                .get(&t.choice.symbol)
                .map_or(i32::MAX, |f| f.excess_bps),
            &t.choice.symbol,
        )
    });
    for t in sales {
        let symbol = &t.choice.symbol;
        if let Some(buy) = plan
            .targets
            .iter()
            .find(|b| &b.choice.replaces == symbol && b.target_bps > b.current_bps)
        {
            if excluded(&buy.choice.symbol)
                || !super::switch_supported(r, &buy.choice.symbol, symbol)
            {
                blocked.insert(
                    symbol.clone(),
                    "Named opportunity is restricted or does not cover costs.".into(),
                );
            }
            continue;
        }
        let cut = t
            .current_bps
            .min(portfolio::NAME)
            .saturating_sub(t.target_bps);
        let advantage = mix.as_ref().and_then(|m| m.net_advantage_bps.get(symbol));
        if !advantage.is_some_and(|v| *v > 0.) {
            blocked.insert(
                symbol.clone(),
                "Surviving purchases have no verified positive forecast advantage after costs."
                    .into(),
            );
        } else if cut > left {
            blocked.insert(
                symbol.clone(),
                format!(
                    "Opportunity requires {cut} bp but only {left} bp of reviewed increases remain."
                ),
            );
        } else {
            left -= cut;
        }
    }
    blocked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portfolio::{Choice, Target};

    #[test]
    fn compares_only_unpaired_deltas_and_never_treats_missing_forecasts_as_zero() {
        let mut r = Research::default();
        let mut plan = Plan::default();
        for (s, from, to, forecast, replaces) in [
            ("A", 800, 900, 180, ""),
            ("B", 0, 300, 120, ""),
            ("C", 0, 500, 500, "EXIT"),
            ("EXIT", 500, 0, 50, ""),
            ("CUT", 700, 400, 120, ""),
            ("CAP", 1550, 1500, 150, ""),
        ] {
            r.forecasts.insert(
                s.into(),
                super::super::Forecast {
                    beat_spy_pct: 60,
                    excess_bps: forecast,
                    downside_bps: -300,
                    quality: true,
                    thesis: String::new(),
                    invalidation: String::new(),
                },
            );
            plan.targets.push(Target {
                choice: Choice {
                    symbol: s.into(),
                    desired_bps: to,
                    replaces: replaces.into(),
                    sleeve: "quality".into(),
                    reason: "test".into(),
                },
                current_bps: from,
                target_bps: to,
                sector: s.into(),
                action: String::new(),
            });
        }
        let result = compare(&plan, &r, |_| false).unwrap();
        assert_eq!(result.purchase_bps, 400);
        assert_eq!(result.net_advantage_bps, [("CUT".into(), -25.)].into());
        let flags = BTreeSet::from(["CUT".to_owned(), "EXIT".to_owned()]);
        // The named pair qualifies independently. The mix loses 25 bp.
        let failures = unsupported(&plan, &r, &flags, |_| false);
        assert_eq!(failures.len(), 1);
        assert!(failures.contains_key("CUT"));
        assert!(unsupported(&plan, &r, &flags, |s| s == "C").contains_key("EXIT"));
        assert!(unsupported(&plan, &r, &BTreeSet::new(), |_| true).is_empty());
        r.forecasts.get_mut("CUT").unwrap().excess_bps = 20;
        assert!(unsupported(&plan, &r, &flags, |_| false).is_empty());
        // Excluding B leaves only 100 bp to justify a 300 bp reduction.
        assert!(unsupported(&plan, &r, &flags, |s| s == "B")["CUT"].contains("only 100"));
        let mut another = plan.targets[4].clone();
        another.choice.symbol = "OTHER".into();
        let mut weaker = r.forecasts["CUT"].clone();
        weaker.excess_bps = 10;
        r.forecasts.insert("OTHER".into(), weaker);
        let mut more = flags.clone();
        more.insert("OTHER".into());
        plan.targets.push(another);
        let limited = unsupported(&plan, &r, &more, |_| false);
        assert!(limited.contains_key("CUT"));
        assert!(!limited.contains_key("OTHER"));
        plan.targets.pop();
        r.forecasts.get_mut("CUT").unwrap().excess_bps = 120;
        r.forecasts.remove("B");
        assert!(compare(&plan, &r, |_| false).is_none());
        let result = compare(&plan, &r, |s| s == "B").unwrap();
        assert_eq!(result.net_advantage_bps, [("CUT".into(), 20.)].into());
        assert!(compare(&plan, &r, |_| true).is_none());
    }
}
