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
    net_advantage_bps: BTreeMap<String, f64>,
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
        r.forecasts.remove("B");
        assert!(compare(&plan, &r, |_| false).is_none());
        let result = compare(&plan, &r, |s| s == "B").unwrap();
        assert_eq!(result.net_advantage_bps, [("CUT".into(), 20.)].into());
        assert!(compare(&plan, &r, |_| true).is_none());
    }
}
