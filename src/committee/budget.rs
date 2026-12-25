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
