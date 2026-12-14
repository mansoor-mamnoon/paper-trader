//! Unfunded price-screen comparison. Never share a journal or a pending queue
//! with the account. The comparison is rebuilt solely from the saved decision.
use crate::{
    desk::Report,
    execution::{self, Prices},
    portfolio::{self, MAX_NAMES, SECTOR, TOTAL},
    store::{Fill, Order, State, Store},
};
use anyhow::{Result, ensure};
use chrono::NaiveDate;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct Control {
    day: NaiveDate,
    basis: f64,
    targets: BTreeMap<String, u32>,
    sectors: BTreeMap<String, String>,
    orders: BTreeMap<String, Order>,
}

pub(crate) fn design(state: &State, report: &Report) -> Option<Control> {
    let screen = &report.research.screen;
    let day = report.day.parse().ok()?;
    if report.research.plan.is_none()
        || screen.day != report.day
        || state.decided_session != report.day
        || state.last_at != report.at
        || execution::date(report.at) != day
    {
        return None;
    }
    let cards = report
        .cards
        .iter()
        .map(|c| (&c.symbol, c))
        .collect::<BTreeMap<_, _>>();
    let mut targets = BTreeMap::new();
    let mut sectors = BTreeMap::new();
    let mut basis = state.cash;
    for (s, p) in &state.positions {
        let c = cards.get(s)?;
        if c.facts.session_dates.first() != Some(&report.day) || c.facts.price <= 0. {
            return None;
        }
        basis += p.quantity * c.facts.price;
        targets.insert(s.clone(), 0);
        sectors.insert(s.clone(), c.sector.clone());
    }
    if !basis.is_finite() || basis <= 0. {
        return None;
    }
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut active = Vec::new();
    for s in &screen.leaders {
        let Some(c) = cards.get(s) else { continue };
        let limit = screen.ceiling(s);
        if s == "SPY"
            || limit == 0
            || c.facts.price <= 0.
            || c.facts.session_dates.first() != Some(&report.day)
            || !screen
                .signals
                .get(s)
                .is_some_and(crate::trend::Signal::leader)
            || !names.insert(s)
        {
            continue;
        }
        if let Some(id) = report.research.issuers.get(s)
            && (state
                .positions
                .keys()
                .any(|held| held != s && report.research.issuers.get(held) == Some(id))
                || !ids.insert(id))
        {
            continue;
        }
        sectors.insert(s.clone(), c.sector.clone());
        targets.insert(s.clone(), 0);
        active.push((s, &c.sector, limit));
        if active.len() == MAX_NAMES {
            break;
        }
    }
    // Equal increments give deterministic ties and recycle cap-bound capacity.
    let mut remaining = TOTAL;
    let mut used = BTreeMap::new();
    while remaining > 0 {
        let before = remaining;
        for &(s, sector, limit) in &active {
            let w = targets.get_mut(s)?;
            let total = used.entry(sector).or_insert(0);
            if *total < SECTOR && *w < limit {
                *total += 1;
                *w += 1;
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
        if remaining == before {
            break;
        }
    }
    let mut orders = BTreeMap::new();
    for (s, &target) in &targets {
        let now = portfolio::current(state, s);
        if now == target && (now > 0 || !state.positions.contains_key(s)) {
            continue;
        }
        let buy = target > now;
        orders.insert(
            s.clone(),
            Order {
                at: report.at,
                side: if buy { "BUY" } else { "SELL" }.into(),
                target_bps: Some(target),
                sector: sectors[s].clone(),
                exit_checked: !buy,
                reason: "Unfunded price-screen comparison".into(),
                ..Order::default()
            },
        );
    }
    Some(Control {
        day,
        basis,
        targets,
        sectors,
        orders,
    })
}

impl Control {
    fn simulate(&self, initial: &State, prices: &Prices, at: f64) -> Result<(State, Vec<Fill>)> {
        let db = Store::open(":memory:")?;
        let mut book = initial.clone();
        book.pending.clone_from(&self.orders);
        for (s, p) in &mut book.positions {
            if let Some(sector) = self.sectors.get(s) {
                p.sector.clone_from(sector);
            }
        }
        execution::execute(&db, &mut book, prices, at)?;
        ensure!(
            book.cash >= -1e-8 && book.pending.is_empty(),
            "comparison failed to settle"
        );
        Ok((book, db.fills(db.fill_count()?)?))
    }
}

pub(crate) fn preview(state: &State, report: &Report, prices: &Prices, at: f64) -> Result<Value> {
    let Some(c) = design(state, report) else {
        return Ok(Value::Null);
    };
    if state.positions.keys().chain(c.orders.keys()).any(|s| {
        prices
            .get(s)
            .is_none_or(|w| w.buy.is_none() || w.sell.is_none())
    }) {
        return Ok(Value::Null);
    }
    let (after, fills) = c.simulate(state, prices, at)?;
    let traded = fills
        .iter()
        .map(|f| f.quantity * prices[&f.symbol].buy.unwrap_or_default())
        .sum::<f64>();
    let cost = traded * execution::SLIPPAGE;
    let marked = after.cash
        + after
            .positions
            .iter()
            .map(|(s, p)| p.quantity * prices[s].buy.unwrap())
            .sum::<f64>();
    ensure!(
        (c.basis - marked - cost).abs() < 1e-6,
        "comparison preview does not reconcile"
    );
    Ok(
        json!({"signal":c.day,"targets_bps":c.targets,"cash":after.cash,"orders":c.orders.len(),
        "fills":fills.len(),"traded":traded,"turnover":traded/c.basis,"cost":cost}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agents::{Card, Facts},
        execution::{Window, timestamp},
        trend::Signal,
    };
    fn fixture() -> (State, Report, Prices) {
        let day = "2026-12-11";
        let at = timestamp(day.parse().unwrap(), 35) as f64;
        let state = State {
            last_at: at,
            decided_session: day.into(),
            cash: 1000.,
            ..State::default()
        };
        let mut r = Report {
            day: day.into(),
            at,
            ..Report::default()
        };
        r.research.plan = Some(portfolio::Plan::default());
        r.research.screen.day = day.into();
        let mut prices = Prices::new();
        for i in 0..12 {
            let s = format!("X{i}");
            let signal = Signal {
                score: 2.,
                excess_12_1: 0.1,
                excess_6_1: 0.1,
                above_200: 0.1,
                volatility: if i == 6 { 0.9 } else { 0.15 },
                day_return: 0.,
            };
            r.research.screen.signals.insert(s.clone(), signal);
            r.research.screen.leaders.push(s.clone());
            prices.insert(
                s.clone(),
                Window {
                    buy: Some(10.),
                    sell: Some(10.),
                    whole_only: false,
                },
            );
            r.cards.push(Card {
                symbol: s,
                sector: if i < 6 {
                    "common".into()
                } else {
                    i.to_string()
                },
                facts: Facts {
                    session_dates: vec![day.into()],
                    price: 10.,
                    ..Facts::default()
                },
                ..Card::default()
            });
        }
        (state, r, prices)
    }
    #[test]
    fn screen_weights_respect_caps_and_never_change_pending_orders() {
        let (state, mut r, prices) = fixture();
        let control = design(&state, &r).unwrap();
        assert_eq!(control.targets.values().sum::<u32>(), TOTAL);
        assert_eq!(control.targets["X6"], 500);
        assert_eq!(control.targets["X0"], 500);
        assert_eq!(control.targets["X11"], 1300);
        r.research.issuers = BTreeMap::from([("X0".into(), 8), ("X1".into(), 8)]);
        let c = design(&state, &r).unwrap();
        assert!(!c.targets.contains_key("X1"));
        let at = timestamp("2026-12-14".parse().unwrap(), 55) as f64;
        let result = preview(&state, &r, &prices, at).unwrap();
        assert_eq!(result["fills"], 11);
        assert!(state.pending.is_empty() && state.positions.is_empty());
        r.research.screen.day = "2026-12-10".into();
        assert!(design(&state, &r).is_none());
    }
}
