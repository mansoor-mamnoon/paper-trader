//! Convert relative preferences into a funded proposal before review.
use super::{Plan, Research, portfolio, round_trip_bps};
use std::collections::BTreeSet;

const MIN_TRIM: u32 = 100;

/// Spread a shortage across flexible holdings and new risk. If some cuts
/// would be dust, remove the smallest and recalculate. No implicit exits.
fn cuts(mut capacity: Vec<u32>, shortage: u32) -> Vec<u32> {
    let all = (0..capacity.len()).collect::<Vec<_>>();
    loop {
        let mut amounts = capacity.clone();
        portfolio::cap(&mut amounts, &all, shortage);
        let small = all
            .iter()
            .copied()
            .filter(|&i| (1..MIN_TRIM).contains(&amounts[i]))
            .min_by_key(|&i| (amounts[i], std::cmp::Reverse(i)));
        match small {
            Some(i) => capacity[i] = 0,
            None => return amounts,
        }
    }
}

pub(super) fn fund(
    plan: &mut Plan,
    keep: &mut [u32],
    increases: &[u32],
    research: &Research,
    flexible: &BTreeSet<String>,
    reviewed: Option<&Plan>,
) {
    let room = plan.free_cash_bps().saturating_sub(keep.iter().sum());
    let mut demand = 0;
    let mut weighted = 0i64;
    for (t, &amount) in plan.targets.iter().zip(increases) {
        if amount > 0 && t.choice.replaces.is_empty() {
            let Some(f) = research.forecasts.get(&t.choice.symbol) else {
                return;
            };
            demand += amount;
            weighted += i64::from(amount) * i64::from(f.excess_bps);
        }
    }
    // Paired switches have their own funding and independent checks.
    if demand <= room || plan.targets.iter().any(|t| !t.choice.replaces.is_empty()) {
        return;
    }
    let capacity: Vec<_> = plan
        .targets
        .iter()
        .zip(keep.iter())
        .map(|(t, &held)| {
            let s = &t.choice.symbol;
            if !flexible.contains(s)
                || held != t.current_bps
                || held != t.choice.desired_bps
                || !research.forecasts.get(s).is_some_and(|f| {
                    weighted > i64::from(demand) * i64::from(f.excess_bps + round_trip_bps())
                })
            {
                return 0;
            }
            // A veto can shrink any surviving leg but never enlarge a reviewed cut.
            reviewed.map_or_else(
                || held.saturating_sub(MIN_TRIM),
                |p| p.funding_trims.get(s).copied().unwrap_or(0),
            )
        })
        .collect();
    let pool: u32 = capacity.iter().sum();
    let shortage = demand - room;
    let needed = if reviewed.is_some() {
        shortage
    } else {
        // Split the shortage in proportion to flexible capital and demand.
        (shortage * pool + u32::midpoint(pool, demand)) / (pool + demand)
    };
    for (i, cut) in cuts(capacity, needed).into_iter().enumerate() {
        if cut == 0 {
            continue;
        }
        keep[i] -= cut;
        let c = &mut plan.targets[i].choice;
        c.desired_bps = keep[i];
        c.reason = format!(
            "Conditional trim of {cut} bp to fund purchases with a higher forecast after costs. {}",
            c.reason
        );
        plan.funding_trims.insert(c.symbol.clone(), cut);
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        committee::{Forecast, Permissions, Research, reconcile},
        portfolio::{Choice, TOTAL},
        store::{Position, State},
    };
    use std::collections::BTreeMap;

    #[test]
    fn december_full_books_reach_review_and_vetoes_reduce_both_legs() {
        // December 23 and 24 starting weights, including sector and name limits.
        for day in 0..2 {
            let mut state = State {
                cash: 0.,
                ..State::default()
            };
            let mut research = Research::default();
            let mut sectors = BTreeMap::new();
            let mut permissions = Permissions::new();
            let mut choices = vec![];
            for (symbol, sector, values, forecasts) in [
                ("AAPL", "software", [597, 600], [120, 120]),
                ("ABBV", "biotech", [1087, 1088], [-150, -120]),
                ("AMZN", "consumer", [838, 837], [120, 120]),
                ("GILD", "biotech", [1184, 1188], [120, 40]),
                ("GOOG", "software", [608, 613], [120, 120]),
                ("KO", "consumer", [145, 145], [40, 40]),
                ("LLY", "biotech", [281, 284], [120, 120]),
                ("MPC", "oil", [1493, 1492], [120, 80]),
                ("ORCL", "software", [686, 695], [120, 120]),
                ("PANW", "software", [900, 903], [120, 120]),
                ("TGT", "consumer", [1403, 1374], [120, 120]),
                ("UNH", "health", [399, 401], [120, 120]),
                ("VCTR", "finance", [379, 380], [60, 120]),
                ("AVGO", "chips", [800, 0], [120, 120]),
                ("MA", "consumer", [0, 1500], [120, 120]),
                ("MSFT", "software", [0, 1500], [120, 120]),
                ("NVDA", "chips", [500, 500], [120, 120]),
            ] {
                let units = values[day];
                if units == 0 {
                    continue;
                }
                let held = !matches!(symbol, "AVGO" | "MA" | "MSFT" | "NVDA");
                if held {
                    state.positions.insert(
                        symbol.into(),
                        Position {
                            symbol: symbol.into(),
                            sector: sector.into(),
                            market_value: f64::from(units),
                            quantity: 1.,
                            ..Default::default()
                        },
                    );
                }
                sectors.insert(symbol.into(), sector.into());
                permissions.insert(symbol.into(), vec!["quality"]);
                research.forecasts.insert(
                    symbol.into(),
                    Forecast {
                        excess_bps: forecasts[day],
                        beat_spy_pct: 55,
                        downside_bps: 200,
                        quality: true,
                        thesis: "test".into(),
                        invalidation: "test".into(),
                    },
                );
                choices.push(Choice {
                    symbol: symbol.into(),
                    sleeve: if held { "retained" } else { "quality" }.into(),
                    desired_bps: units,
                    reason: "test".into(),
                    replaces: String::new(),
                });
            }
            assert_eq!(
                choices.iter().map(|c| c.desired_bps).sum::<u32>(),
                [11300, 13500][day]
            );
            let size = |blocked, reviewed| {
                reconcile(
                    &state,
                    &research,
                    &choices,
                    &sectors,
                    &permissions,
                    &blocked,
                    reviewed,
                )
            };
            let proposal = size(BTreeMap::new(), None);
            let mut audit = proposal.clone();
            audit.preference_units = choices
                .iter()
                .map(|c| (c.symbol.clone(), c.desired_bps))
                .collect();
            audit.requested_bps = Some(TOTAL);
            crate::verify::check_funding(&audit).unwrap();
            audit.due_bps = 1;
            assert!(crate::verify::check_funding(&audit).is_err());
            audit.due_bps = 0;
            let original = audit.funding_trims.clone();
            *audit.funding_trims.values_mut().next().unwrap() += 1;
            assert!(crate::verify::check_funding(&audit).is_err());
            audit.funding_trims = original;
            for t in &mut audit.targets {
                if t.action == "OPEN" {
                    t.target_bps = 0;
                }
            }
            assert!(crate::verify::check_funding(&audit).is_err());
            let buys: Vec<_> = proposal
                .targets
                .iter()
                .filter(|t| t.action == "OPEN")
                .collect();
            // Matches the sized orders sent for review when replaying the
            // original manager responses on the two read-only databases.
            assert_eq!(
                buys.iter()
                    .map(|t| (t.choice.symbol.as_str(), t.target_bps))
                    .collect::<Vec<_>>(),
                [[("AVGO", 402), ("NVDA", 251)], [("MA", 462), ("MSFT", 136)]][day]
            );
            let frozen = proposal
                .funding_trims
                .keys()
                .map(|s| (s.clone(), "veto".into()))
                .collect();
            assert_eq!(size(frozen, Some(&proposal)).turnover().purchases_bps, 0);
            assert_eq!(proposal.cash_bps, 0);
            assert_eq!(
                proposal.targets.iter().map(|t| t.target_bps).sum::<u32>(),
                TOTAL
            );
            assert_eq!(
                proposal.turnover().purchases_bps,
                proposal.funding_trims.values().sum::<u32>()
            );
            assert_eq!(size(BTreeMap::new(), Some(&proposal)), proposal);
            let mut blocked = BTreeMap::new();
            for t in buys {
                blocked.insert(t.choice.symbol.clone(), "veto".to_string());
                let after = size(blocked.clone(), Some(&proposal));
                assert_eq!(after.turnover().sales_bps, after.turnover().purchases_bps);
                assert!(
                    after
                        .funding_trims
                        .iter()
                        .all(|(s, b)| *b >= 100 && *b <= proposal.funding_trims[s])
                );
            }
            assert_eq!(size(blocked, Some(&proposal)).turnover().sales_bps, 0);
            for s in state.positions.keys() {
                research.forecasts.get_mut(s).unwrap().excess_bps = 80;
            }
            // The existing forecast plus round-trip costs now exactly
            // equals the purchase forecast. No discretionary edge remains.
            let tied = reconcile(
                &state,
                &research,
                &choices,
                &sectors,
                &permissions,
                &BTreeMap::new(),
                None,
            );
            assert!(tied.funding_trims.is_empty());
            assert_eq!(tied.turnover().sales_bps, 0);
        }
    }
}
