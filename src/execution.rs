//! Regular-session day orders for an unlevered individual paper account.
//! Market prices are proxies from positive-volume five-minute bars.
use crate::{
    broker, calendar,
    config::MIN_ORDER,
    http, parallel,
    portfolio::{MAX_NAMES, NAME, SECTOR},
    store::{Fill, Position, State, Store},
};
use anyhow::{Result, ensure};
use chrono::{DateTime, NaiveDate, TimeZone};
use chrono_tz::America::New_York;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};

pub const SLIPPAGE: f64 = 0.002;
const PRECISION: f64 = 10_000.;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Funding {
    /// Unused sale proceeds. Included in cash, never counted twice.
    pub proceeds: BTreeMap<NaiveDate, f64>,
    pub locked: Vec<Restriction>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Restriction {
    pub symbol: String,
    pub quantity: f64,
    pub until: NaiveDate,
}

impl Funding {
    pub fn advance(&mut self, day: NaiveDate) {
        self.proceeds.retain(|d, amount| *d > day && *amount > 1e-8);
        self.locked.retain(|r| r.until > day);
    }
    pub fn settled(&self, cash: f64) -> f64 {
        (cash - self.proceeds.values().sum::<f64>()).max(0.)
    }
    fn fund(&mut self, s: &str, cash: f64, cost: f64, qty: f64) {
        let mut needed = (cost - self.settled(cash)).max(0.);
        for (until, available) in &mut self.proceeds {
            let used = needed.min(*available);
            if used > 0. {
                self.locked.push(Restriction {
                    symbol: s.into(),
                    quantity: qty * used / cost,
                    until: *until,
                });
                *available -= used;
                needed -= used;
            }
        }
    }
    fn available(&self, s: &str, qty: f64) -> f64 {
        (qty - self
            .locked
            .iter()
            .filter(|r| r.symbol == s)
            .map(|r| r.quantity)
            .sum::<f64>())
        .max(0.)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub sell: Option<f64>,
    pub buy: Option<f64>,
    pub whole_only: bool,
}
pub type Prices = BTreeMap<String, Window>;
pub fn timestamp(day: NaiveDate, minute: u32) -> i64 {
    New_York
        .from_local_datetime(&day.and_hms_opt(9, minute, 0).unwrap())
        .single()
        .unwrap()
        .timestamp()
}
pub fn date(at: f64) -> NaiveDate {
    DateTime::from_timestamp(at as i64, 0)
        .unwrap_or_default()
        .with_timezone(&New_York)
        .date_naive()
}

fn parse(body: &Value, day: NaiveDate) -> Option<Window> {
    parse_window(body, day, "EQUITY")
}
fn parse_window(body: &Value, day: NaiveDate, kind: &str) -> Option<Window> {
    let r = &body["chart"]["result"][0];
    if r["meta"]["currency"] != "USD" || r["meta"]["instrumentType"] != kind {
        return None;
    }
    let q = &r["indicators"]["quote"][0];
    let price = |minute| {
        let i = r["timestamp"]
            .as_array()?
            .iter()
            .position(|t| t.as_i64() == Some(timestamp(day, minute)))?;
        let p = q["open"][i].as_f64()?;
        (p.is_finite() && p > 0. && q["volume"][i].as_f64()? > 0.).then_some(p)
    };
    Some(Window {
        sell: price(35),
        buy: price(45),
        whole_only: false,
    })
}

pub fn fetch(state: &State) -> Prices {
    let Some(o) = state.pending.values().find(|o| o.target_bps.is_some()) else {
        return Prices::new();
    };
    let day = calendar::next(date(o.at));
    let symbols: Vec<_> = state
        .pending
        .keys()
        .chain(state.positions.keys())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let whole = std::env::var("PAPER_TRADER_WHOLE_ONLY").unwrap_or_default();
    parallel::map(&symbols, 4, |s| {
        if s.as_str() == "SPY" {
            return None;
        }
        let mut w = window(s, day)?;
        w.whole_only = whole.split(',').any(|v| v.trim() == s.as_str());
        Some(((*s).clone(), w))
    })
    .into_iter()
    .flatten()
    .collect()
}

pub fn window(symbol: &str, day: NaiveDate) -> Option<Window> {
    let ticker = http::encode(&symbol.replace('.', "-"));
    let url = format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{ticker}?interval=5m&includePrePost=false&period1={}&period2={}",
        timestamp(day, 30),
        timestamp(day, 55)
    );
    let body = http::get_retry(&url, Duration::from_secs(15), 2).ok()?;
    let data: Value = serde_json::from_str(&body).ok()?;
    if data["chart"]["result"][0]["meta"]["symbol"] != symbol.replace('.', "-") {
        return None;
    }
    if symbol == "SPY" {
        parse_window(&data, day, "ETF")
    } else {
        parse(&data, day)
    }
}

fn floor(q: f64, whole: bool) -> f64 {
    let units = if whole { 1. } else { PRECISION };
    (q * units).floor() / units
}

fn mark(state: &mut State, prices: &Prices, buy: bool) -> bool {
    let mut complete = true;
    for (s, p) in &mut state.positions {
        if let Some(px) = prices.get(s).and_then(|w| if buy { w.buy } else { w.sell }) {
            p.market_value = p.quantity * px;
        } else {
            complete = false;
        }
    }
    complete
}

/// One ballot, one session. A missing or rejected order expires with an audit event.
pub fn execute(store: &Store, state: &mut State, prices: &Prices, at: f64) -> Result<()> {
    let Some(first) = state.pending.values().find(|o| o.target_bps.is_some()) else {
        return Ok(());
    };
    let signal = first.at;
    ensure!(
        state
            .pending
            .values()
            .all(|o| o.at == signal && o.target_bps.is_some()),
        "mixed target sessions"
    );
    let day = calendar::next(date(signal));
    if at < timestamp(day, 50) as f64 {
        return Ok(());
    }
    // Recover every sector (including holds) and the named switch dependency
    // from the signal-time ballot. Never use a later report to alter a fill.
    let ballot = store
        .reports(1)?
        .pop()
        .map(|(_, body)| serde_json::from_str::<crate::desk::Report>(&body))
        .transpose()?
        .filter(|r| r.at == signal);
    let restrictions = ballot
        .as_ref()
        .map(crate::deals::restrictions)
        .unwrap_or_default();
    let mut blocked_sales = BTreeMap::new();
    let ballot = ballot.and_then(|r| r.research.plan);
    let rounding_only = ballot
        .as_ref()
        .is_some_and(crate::portfolio::Plan::rounding_only);
    let mut replaces = BTreeMap::new();
    if let Some(plan) = ballot {
        for t in plan.targets {
            if let Some(p) = state.positions.get_mut(&t.choice.symbol) {
                p.sector = t.sector;
            }
            if !t.choice.replaces.is_empty() {
                if restrictions.contains_key(&t.choice.symbol) {
                    blocked_sales.insert(t.choice.replaces.clone(), t.choice.symbol.clone());
                }
                replaces.insert(t.choice.symbol, t.choice.replaces);
            }
        }
    }
    state.funding.advance(day);
    let orders = std::mem::take(&mut state.pending);
    for buy in [false, true] {
        let marks = mark(state, prices, buy);
        let equity = state.equity();
        let when = timestamp(day, if buy { 45 } else { 35 }) as f64;
        for (s, o) in orders.iter().filter(|(_, o)| (o.side == "BUY") == buy) {
            let expire = |reason: &str| {
                store.event(
                    when,
                    "expired",
                    &format!("{} {s} expired: {reason}", o.side),
                )
            };
            if !buy && rounding_only {
                expire("independently rounded weights exceeded 100% on an all-hold ballot")?;
                continue;
            }
            if buy && let Some(terms) = restrictions.get(s) {
                expire(&format!(
                    "unsupported contingent consideration. {} {}",
                    terms.description, terms.source
                ))?;
                continue;
            }
            if !buy && let Some(new_symbol) = blocked_sales.get(s) {
                expire(&format!(
                    "replacement {new_symbol} has unsupported contingent consideration"
                ))?;
                continue;
            }
            let Some(w) = prices.get(s) else {
                expire("no equity tape")?;
                continue;
            };
            let Some(px) = (if buy { w.buy } else { w.sell }) else {
                expire("missing regular bar")?;
                continue;
            };
            let bps = o.target_bps.unwrap();
            let target = equity * f64::from(bps.min(NAME)) / 10000.;
            let held = state.positions.get(s).map_or(0., |p| p.market_value);
            let mut pnl = 0.;
            let (quantity, price) = if buy {
                if let Some(old) = replaces.get(s)
                    && state.positions.contains_key(old)
                {
                    expire(&format!("paired exit of {old} did not complete"))?;
                    continue;
                }
                if !marks
                    || (!state.positions.contains_key(s) && state.positions.len() >= MAX_NAMES)
                    || s == "SPY"
                {
                    expire("missing marks or no available slot")?;
                    continue;
                }
                let sector = state
                    .positions
                    .values()
                    .filter(|p| p.sector == o.sector)
                    .map(|p| p.market_value)
                    .sum::<f64>();
                let budget = (target - held)
                    .min(state.cash)
                    .min(equity * f64::from(SECTOR) / 10000. - sector);
                let dollars = (budget * 100.).floor() / 100.;
                let price = px * (1. + SLIPPAGE);
                let quantity = floor(dollars / price, w.whole_only);
                let cost = quantity * price;
                if dollars < MIN_ORDER || quantity <= 0. {
                    expire("insufficient cash, room or quantity")?;
                    continue;
                }
                state.funding.fund(s, state.cash, cost, quantity);
                state.cash -= cost;
                let p = state
                    .positions
                    .entry(s.clone())
                    .or_insert_with(|| Position {
                        symbol: s.clone(),
                        sector: o.sector.clone(),
                        thesis: o.thesis.clone(),
                        catalyst: o.catalyst.clone(),
                        opened_at: when,
                        ..Position::default()
                    });
                p.quantity += quantity;
                p.cost += cost;
                p.entry = p.cost / p.quantity;
                p.market_value = p.quantity * px;
                (quantity, price)
            } else {
                let Some(p) = state.positions.get(s) else {
                    expire("no position")?;
                    continue;
                };
                let free = state.funding.available(s, p.quantity);
                let quantity = if bps == 0 && free == p.quantity {
                    p.quantity
                } else {
                    floor(((held - target) / px).min(free), w.whole_only)
                };
                if quantity <= 0. {
                    expire("funding restriction or target already reached")?;
                    continue;
                }
                let price = px * (1. - SLIPPAGE);
                let proceeds = price * quantity;
                let mut sold = state.positions.remove(s).unwrap();
                if quantity < sold.quantity {
                    let mut rest = sold.clone();
                    sold.cost *= quantity / sold.quantity;
                    sold.quantity = quantity;
                    rest.quantity -= quantity;
                    rest.cost -= sold.cost;
                    rest.market_value = rest.quantity * px;
                    state.positions.insert(s.clone(), rest);
                }
                pnl = proceeds - sold.cost;
                state.realized_pnl += pnl;
                state.cash += proceeds;
                *state
                    .funding
                    .proceeds
                    .entry(calendar::settlement(day))
                    .or_default() += proceeds;
                broker::close_trade(store, sold, when, price, pnl, &o.reason)?;
                (quantity, price)
            };
            store.fill(&Fill {
                at: when,
                signal_at: signal,
                symbol: s.clone(),
                side: o.side.clone(),
                quantity,
                price,
                fee: 0.,
                realized_pnl: pnl,
                reason: o.reason.clone(),
            })?;
            ensure!(state.cash >= -1e-8, "negative buying power");
        }
    }
    state.funding.advance(date(at));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Order;

    #[test]
    fn regular_window_rejects_funds_wrong_dates_and_empty_bars() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let mut tape = serde_json::json!({"chart":{"result":[{
            "meta":{"currency":"USD","instrumentType":"EQUITY"},
            "timestamp":[timestamp(day,30),timestamp(day,35),timestamp(day,45)],
            "indicators":{"quote":[{"open":[5.,10.,15.],"volume":[5.,0.,1.]}]}
        }]}});
        let p = parse(&tape, day).unwrap();
        assert!(p.sell.is_none());
        assert_eq!(p.buy, Some(15.));
        assert!(parse(&tape, calendar::next(day)).unwrap().buy.is_none());
        tape["chart"]["result"][0]["meta"]["instrumentType"] = serde_json::json!("ETF");
        assert!(parse(&tape, day).is_none());
    }
    #[test]
    fn missing_sale_cannot_create_buying_power_and_whole_orders_cannot_round_up() {
        let db = Store::open(":memory:").unwrap();
        let fri = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let mon = calendar::next(fri);
        let mut s = State {
            cash: 5.,
            ..State::default()
        };
        s.positions.insert(
            "OLD".into(),
            Position {
                symbol: "OLD".into(),
                quantity: 5.,
                cost: 500.,
                market_value: 500.,
                ..Position::default()
            },
        );
        for (symbol, side, bps) in [("OLD", "SELL", 0), ("NEW", "BUY", 1500)] {
            s.pending.insert(
                symbol.into(),
                Order {
                    at: timestamp(fri, 50) as f64,
                    side: side.into(),
                    target_bps: Some(bps),
                    ..Order::default()
                },
            );
        }
        let w = Window {
            sell: None,
            buy: Some(100.),
            whole_only: true,
        };
        let prices = [("OLD".into(), w), ("NEW".into(), w)].into();
        execute(&db, &mut s, &prices, timestamp(fri, 55) as f64).unwrap();
        assert_eq!(s.pending.len(), 2);
        execute(&db, &mut s, &prices, timestamp(mon, 55) as f64).unwrap();
        assert!(s.pending.is_empty());
        assert_eq!(db.events(10).unwrap().len(), 2);
        assert_eq!(db.fill_count().unwrap(), 0);
        assert_eq!(s.cash, 5.);
        assert_eq!(s.positions["OLD"].quantity, 5.);
    }
    #[test]
    fn cash_cannot_bypass_an_unfilled_named_exit() {
        use crate::portfolio::{Choice, Plan, Target};
        let db = Store::open(":memory:").unwrap();
        let fri = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let at = timestamp(fri, 50) as f64;
        let mut s = State {
            cash: 900.,
            ..State::default()
        };
        s.positions.insert(
            "OLD".into(),
            Position {
                symbol: "OLD".into(),
                quantity: 1.,
                market_value: 100.,
                ..Position::default()
            },
        );
        for (symbol, side, bps) in [("OLD", "SELL", 0), ("NEW", "BUY", 1000)] {
            s.pending.insert(
                symbol.into(),
                Order {
                    at,
                    side: side.into(),
                    target_bps: Some(bps),
                    ..Order::default()
                },
            );
        }
        let mut report = crate::desk::Report {
            at,
            ..Default::default()
        };
        report.research.plan = Some(Plan {
            targets: vec![Target {
                choice: Choice {
                    symbol: "NEW".into(),
                    sleeve: "quality".into(),
                    desired_bps: 1000,
                    reason: "paired".into(),
                    replaces: "OLD".into(),
                },
                sector: "chips".into(),
                current_bps: 0,
                target_bps: 1000,
                action: "REPLACE".into(),
            }],
            ..Default::default()
        });
        db.put_report("2026-12-11", at, &serde_json::to_string(&report).unwrap())
            .unwrap();
        let w = Window {
            sell: None,
            buy: Some(100.),
            whole_only: false,
        };
        let prices = [("OLD".into(), w), ("NEW".into(), w)].into();
        execute(
            &db,
            &mut s,
            &prices,
            timestamp(calendar::next(fri), 55) as f64,
        )
        .unwrap();
        assert_eq!(s.cash, 900.);
        assert_eq!(db.fill_count().unwrap(), 0);
        assert!(s.pending.is_empty());
    }

    #[test]
    fn a_restricted_buy_preserves_its_named_exit_and_unrelated_buys() {
        use crate::portfolio::{Choice, Plan, Target};
        let db = Store::open(":memory:").unwrap();
        let fri = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let at = timestamp(fri, 50) as f64;
        let mut s = State {
            cash: 900.,
            ..State::default()
        };
        s.positions.insert(
            "OLD".into(),
            Position {
                symbol: "OLD".into(),
                quantity: 1.,
                market_value: 100.,
                ..Position::default()
            },
        );
        for (symbol, side, bps) in [
            ("OLD", "SELL", 0),
            ("NEW", "BUY", 1000),
            ("ACQUIRER", "BUY", 1000),
        ] {
            s.pending.insert(
                symbol.into(),
                Order {
                    at,
                    side: side.into(),
                    target_bps: Some(bps),
                    ..Order::default()
                },
            );
        }
        let mut report = crate::desk::Report {
            day: fri.to_string(),
            at,
            ..Default::default()
        };
        report.research.issuers =
            [("NEW".into(), 1_521_036), ("ACQUIRER".into(), 1_570_827)].into();
        report.research.plan = Some(Plan {
            targets: vec![Target {
                choice: Choice {
                    symbol: "NEW".into(),
                    sleeve: "quality".into(),
                    desired_bps: 1000,
                    reason: "paired".into(),
                    replaces: "OLD".into(),
                },
                sector: "chips".into(),
                current_bps: 0,
                target_bps: 1000,
                action: "REPLACE".into(),
            }],
            ..Default::default()
        });
        db.put_report("2026-12-11", at, &serde_json::to_string(&report).unwrap())
            .unwrap();
        let w = Window {
            sell: Some(100.),
            buy: Some(100.),
            whole_only: false,
        };
        let prices = [("OLD".into(), w), ("NEW".into(), w), ("ACQUIRER".into(), w)].into();
        execute(
            &db,
            &mut s,
            &prices,
            timestamp(calendar::next(fri), 55) as f64,
        )
        .unwrap();
        assert_eq!(db.fill_count().unwrap(), 1);
        assert_eq!(db.fills(1).unwrap()[0].symbol, "ACQUIRER");
        assert_eq!(s.positions["OLD"].quantity, 1.);
        assert!(!s.positions.contains_key("NEW"));
        assert_eq!(
            db.events(10)
                .unwrap()
                .iter()
                .filter(|e| e.2.contains("unsupported contingent"))
                .count(),
            2
        );
        assert!(s.pending.is_empty());
    }

    #[test]
    fn rotate_after_confirmed_partial_sale_and_lock_unsettled_quantity() {
        let db = Store::open(":memory:").unwrap();
        let friday = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let monday = calendar::next(friday);
        let mut state = State {
            cash: 0.,
            ..State::default()
        };
        state.positions.insert(
            "A".into(),
            Position {
                symbol: "A".into(),
                quantity: 10.,
                cost: 800.,
                market_value: 1000.,
                ..Position::default()
            },
        );
        for (s, side) in [("A", "SELL"), ("B", "BUY")] {
            state.pending.insert(
                s.into(),
                Order {
                    side: side.into(),
                    target_bps: Some(1000),
                    at: timestamp(friday, 50) as f64,
                    ..Order::default()
                },
            );
        }
        let w = Window {
            sell: Some(100.),
            buy: Some(100.),
            whole_only: false,
        };
        let prices = [("A".into(), w), ("B".into(), w)].into();
        execute(&db, &mut state, &prices, timestamp(monday, 55) as f64).unwrap();
        assert_eq!(state.positions["A"].cost, 80.);
        assert_eq!(state.positions["A"].quantity, 1.);
        assert!(state.funding.available("B", state.positions["B"].quantity) < 1e-8);
        assert!(state.funding.settled(state.cash) < 1e-8);
        state.funding.advance(calendar::next(monday));
        assert_eq!(state.funding.settled(state.cash), state.cash);
        assert!(state.funding.locked.is_empty());
        execute(&db, &mut state, &prices, timestamp(monday, 55) as f64).unwrap();
        assert_eq!(db.fill_count().unwrap(), 2);
    }
}
