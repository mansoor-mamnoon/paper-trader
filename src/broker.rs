//! Shared valuation, corporate events and legacy opening orders.
//! The production target orders use the regular-session engine in execution.rs.

use crate::config::{FEE, MAX_POSITIONS, MAX_WEIGHT, MIN_ORDER, SLIP, START_CASH};
use crate::market::Quote;
use crate::store::{EquityPoint, Fill, Order, Position, State, Store, Trade};
use anyhow::Result;
use std::collections::BTreeMap;

/// A queued buy is dropped after this many days without a session to fill it.
const STALE_ORDER_DAYS: f64 = 6.0;

/// What a holding would fetch if sold at `price`, after slippage and the fee.
pub fn liquidation(quantity: f64, price: f64) -> f64 {
    quantity * price * (1.0 - SLIP) * (1.0 - FEE)
}

/// Apply splits and dividends dated after a holding was opened, once each.
pub(crate) fn corporate_actions(
    store: &Store,
    state: &mut State,
    symbol: &str,
    quote: &Quote,
    at: f64,
) -> Result<()> {
    let Some(opened_at) = state.positions.get(symbol).map(|p| p.opened_at) else {
        return Ok(());
    };
    for action in &quote.actions {
        let key = format!("{symbol}:{}:{}", action.kind, action.date);
        if action.date <= opened_at || action.date > at || state.corporate_actions.contains(&key) {
            continue;
        }
        let position = state.positions.get_mut(symbol).expect("held");
        match (
            action.kind.as_str(),
            action.numerator,
            action.denominator,
            action.amount,
        ) {
            ("splits", Some(numerator), Some(denominator), _)
                if numerator > 0.0 && denominator > 0.0 =>
            {
                let ratio = numerator / denominator;
                position.quantity *= ratio;
                for lot in state
                    .funding
                    .locked
                    .iter_mut()
                    .filter(|l| l.symbol == symbol)
                {
                    lot.quantity *= ratio;
                }
                position.entry /= ratio;
                store.event(
                    at,
                    "split",
                    &format!("{symbol} split {numerator}-for-{denominator}"),
                )?;
            }
            // Legacy opening-order simulations without daily ownership snapshots.
            ("dividends", _, _, Some(amount)) if amount > 0.0 && !state.dividends.active() => {
                let cash = position.quantity * amount;
                state.cash += cash;
                state.realized_pnl += cash;
                store.event(at, "dividend", &format!("{symbol} paid ${cash:.2}"))?;
            }
            _ => continue,
        }
        state.corporate_actions.push(key);
    }
    Ok(())
}

/// The first session that opened after `signal_at`.
fn opening_after(quote: &Quote, signal_at: f64) -> Option<&crate::market::Bar> {
    quote.bars.iter().find(|bar| bar.at > signal_at)
}

fn sell(
    store: &Store,
    state: &mut State,
    symbol: &str,
    order: &Order,
    bar_at: f64,
    open: f64,
) -> Result<()> {
    let Some(position) = state.positions.remove(symbol) else {
        return Ok(());
    };
    let price = open * (1.0 - SLIP);
    let fee = position.quantity * price * FEE;
    let proceeds = position.quantity * price - fee;
    let pnl = proceeds - position.cost;
    state.cash += proceeds;
    state.realized_pnl += pnl;
    state.fees += fee;
    store.fill(&Fill {
        at: bar_at,
        signal_at: order.at,
        symbol: symbol.into(),
        side: "SELL".into(),
        quantity: position.quantity,
        price,
        fee,
        realized_pnl: pnl,
        reason: order.reason.clone(),
    })?;
    close_trade(store, position, bar_at, price, pnl, &order.reason)
}

pub(crate) fn close_trade(
    store: &Store,
    position: Position,
    at: f64,
    price: f64,
    pnl: f64,
    reason: &str,
) -> Result<()> {
    store.trade(&Trade {
        symbol: position.symbol,
        sector: position.sector,
        catalyst: position.catalyst,
        opened_at: position.opened_at,
        closed_at: at,
        entry: position.entry,
        exit: price,
        pnl,
        return_pct: if position.cost > 0.0 {
            pnl / position.cost * 100.0
        } else {
            0.0
        },
        thesis: position.thesis,
        exit_reason: reason.into(),
    })
}

fn buy(
    store: &Store,
    state: &mut State,
    symbol: &str,
    order: &Order,
    bar_at: f64,
    open: f64,
    budget: f64,
) -> Result<()> {
    let price = open * (1.0 + SLIP);
    let quantity = budget / (price * (1.0 + FEE));
    let fee = quantity * price * FEE;
    state.cash -= budget;
    state.fees += fee;
    let position = state
        .positions
        .entry(symbol.to_string())
        .or_insert_with(|| Position {
            symbol: symbol.into(),
            opened_at: bar_at,
            sector: order.sector.clone(),
            thesis: order.thesis.clone(),
            catalyst: order.catalyst.clone(),
            ..Position::default()
        });
    position.quantity += quantity;
    position.cost += budget;
    position.entry = position.cost / position.quantity / (1.0 + FEE);
    store.fill(&Fill {
        at: bar_at,
        signal_at: order.at,
        symbol: symbol.into(),
        side: "BUY".into(),
        quantity,
        price,
        fee,
        realized_pnl: 0.0,
        reason: order.reason.clone(),
    })
}

fn redeem_cash_mergers(
    store: &Store,
    state: &mut State,
    mergers: &[crate::cash_mergers::CashMerger],
    at: f64,
) -> Result<()> {
    // Recognize verified consideration after processing historical opens. It becomes
    // buying power for the next decision, never for an open that already passed.
    for merger in mergers {
        if merger.effective > at
            || !state
                .positions
                .get(&merger.symbol)
                .is_some_and(|p| p.opened_at < merger.effective)
        {
            continue;
        }
        let position = state
            .positions
            .remove(&merger.symbol)
            .expect("eligible holding");
        state.pending.remove(&merger.symbol);
        // Unfilled buy instructions predate recognition. Let the manager allocate the
        // new cash prospectively, even when the next run retries an older open.
        for (symbol, _) in state.pending.iter().filter(|(_, o)| o.side == "BUY") {
            store.event(
                at,
                "cancelled",
                &format!("Unfilled buy of {symbol} expired before merger cash became available"),
            )?;
        }
        state.pending.retain(|_, o| o.side != "BUY");
        let proceeds = position.quantity * merger.price;
        let pnl = proceeds - position.cost;
        state.cash += proceeds;
        state.realized_pnl += pnl;
        let reason = format!(
            "{} cash merger: {} shares at ${:.4}, ${proceeds:.2} credited. {}",
            merger.symbol, position.quantity, merger.price, merger.filing
        );
        close_trade(
            store,
            position,
            merger.effective,
            merger.price,
            pnl,
            &reason,
        )?;
        store.event(at, "cash_merger", &reason)?;
    }
    Ok(())
}

/// Bring the account up to date with the market: apply corporate actions, fill queued orders
/// at the first open after they were placed, mark every holding at its last close and add a
/// point to the equity curve. `quotes` must cover holdings, queued orders and SPY.
pub fn settle(
    store: &Store,
    state: &mut State,
    quotes: &BTreeMap<String, Quote>,
    at: f64,
) -> Result<()> {
    settle_with_mergers(store, state, quotes, at, &[])
}

pub fn settle_with_mergers(
    store: &Store,
    state: &mut State,
    quotes: &BTreeMap<String, Quote>,
    at: f64,
    mergers: &[crate::cash_mergers::CashMerger],
) -> Result<()> {
    let held: Vec<String> = state.positions.keys().cloned().collect();
    for symbol in &held {
        if let Some(quote) = quotes.get(symbol) {
            let through = mergers
                .iter()
                .find(|m| &m.symbol == symbol)
                .map_or(at, |m| at.min(m.effective));
            corporate_actions(store, state, symbol, quote, through)?;
        }
    }
    let pending = std::mem::take(&mut state.pending);
    let mut waiting = BTreeMap::new();
    let mut sessions = BTreeMap::<i64, Vec<_>>::new();
    for (symbol, order) in pending {
        if order.target_bps.is_some() {
            waiting.insert(symbol, order);
            continue;
        }
        let opening = quotes
            .get(&symbol)
            .and_then(|q| opening_after(q, order.at))
            .filter(|bar| {
                bar.at <= at
                    && !mergers
                        .iter()
                        .any(|m| m.symbol == symbol && bar.at >= m.effective)
            })
            .map(|bar| (bar.at, bar.open));
        match (order.side.as_str(), opening) {
            ("SELL" | "BUY", Some((bar_at, open))) => sessions
                .entry(bar_at as i64)
                .or_default()
                .push((symbol, order, bar_at, open)),
            ("BUY", None) if at - order.at > STALE_ORDER_DAYS * 86400.0 => {
                store.event(
                    at,
                    "cancelled",
                    &format!("Buy of {symbol} found no session to fill in and was dropped"),
                )?;
            }
            _ => {
                if order.side == "BUY" || state.positions.contains_key(&symbol) {
                    waiting.insert(symbol, order);
                }
            }
        }
    }
    for batch in sessions.into_values() {
        let mut buys = Vec::new();
        for (symbol, order, bar_at, open) in batch {
            if order.side == "SELL" {
                sell(store, state, &symbol, &order, bar_at, open)?;
            } else {
                buys.push((symbol, order, bar_at, open));
            }
        }
        let equity = state.equity();
        let weights: Vec<f64> = buys.iter().map(|(_, o, _, _)| o.weight.max(0.0)).collect();
        let rooms: Vec<f64> = buys
            .iter()
            .map(|(symbol, _, _, _)| {
                let held = state.positions.get(symbol).map_or(0.0, |p| p.market_value);
                (MAX_WEIGHT * equity - held).max(0.0)
            })
            .collect();
        let budgets = allocate(state.cash, &weights, &rooms);
        for ((symbol, order, bar_at, open), budget) in buys.into_iter().zip(budgets) {
            if budget >= MIN_ORDER {
                buy(store, state, &symbol, &order, bar_at, open, budget)?;
            } else {
                store.event(
                    bar_at,
                    "expired",
                    &format!("{symbol} had no available buying power at its open"),
                )?;
            }
        }
    }
    state.pending = waiting;
    redeem_cash_mergers(store, state, mergers, at)?;
    if state.cash.abs() < 1e-6 {
        state.cash = 0.0;
    }
    for (symbol, position) in &mut state.positions {
        if let Some(last) = quotes.get(symbol).and_then(Quote::last) {
            position.mark = Some(last.close);
            position.price_at = Some(last.at);
            position.market_value = if state.decided_session.is_empty() {
                liquidation(position.quantity, last.close)
            } else {
                position.quantity * last.close
            };
        }
        position.unrealized_pnl = position.market_value - position.cost;
    }
    if let Some(spy) = quotes.get("SPY").and_then(Quote::last) {
        if state.benchmark_quantity == 0.0 {
            state.benchmark_quantity = START_CASH / spy.close;
        }
        state.benchmark_value = Some(state.benchmark_quantity * spy.close);
    }
    let equity = state.equity();
    state.peak = state.peak.max(equity);
    let drawdown = 1.0 - equity / state.peak;
    state.max_drawdown = state.max_drawdown.max(drawdown);
    state.started_at.get_or_insert(at);
    state.last_at = at;
    store.equity_point(
        &EquityPoint {
            at,
            equity,
            cash: state.cash,
            benchmark: state.benchmark_value.unwrap_or(START_CASH),
        },
        drawdown,
    )
}

/// Split `cash` across purchases by weight, without any purchase going over its room
/// (the most it may add before the stock passes [`MAX_WEIGHT`] of the account). What one
/// capped purchase cannot take goes to the others, so the cash is all spent unless every
/// purchase is full.
pub fn allocate(cash: f64, weights: &[f64], rooms: &[f64]) -> Vec<f64> {
    let mut budgets = vec![0.0; weights.len()];
    let mut open: Vec<usize> = (0..weights.len())
        .filter(|&i| weights[i] > 0.0 && rooms[i] > 0.0)
        .collect();
    let mut remaining = cash.max(0.0);
    while !open.is_empty() && remaining > 1e-9 {
        let total: f64 = open.iter().map(|&i| weights[i]).sum();
        let capped: Vec<usize> = open
            .iter()
            .copied()
            .filter(|&i| remaining * weights[i] / total >= rooms[i] - budgets[i])
            .collect();
        if capped.is_empty() {
            for &i in &open {
                budgets[i] += remaining * weights[i] / total;
            }
            break;
        }
        for &i in &capped {
            remaining -= rooms[i] - budgets[i];
            budgets[i] = rooms[i];
        }
        open.retain(|i| !capped.contains(i));
    }
    budgets
}

/// Maximum new purchases available when a sale or idle cash can fund them.
pub fn purchases_needed(state: &State, sells: usize) -> usize {
    let kept = state.positions.len().saturating_sub(sells);
    if sells > 0 || state.cash >= MIN_ORDER {
        MAX_POSITIONS.saturating_sub(kept)
    } else {
        0
    }
}

/// How many holdings the manager must sell at the least: a book above [`MAX_POSITIONS`]
/// is cut back to it.
pub fn sales_required(state: &State) -> usize {
    state.positions.len().saturating_sub(MAX_POSITIONS)
}

/// Replace the queue with explicit decisions only. Cash is retained unless a buy was chosen.
pub fn queue(
    state: &mut State,
    sells: &BTreeMap<String, String>,
    buys: &BTreeMap<String, Order>,
    at: f64,
) {
    // A fresh ballot must not erase an unfilled instruction.
    state.pending.retain(|_, order| order.at < at);
    for (symbol, reason) in sells {
        if state.positions.contains_key(symbol) {
            state.pending.insert(
                symbol.clone(),
                Order {
                    side: "SELL".into(),
                    exit_checked: true,
                    at,
                    reason: reason.clone(),
                    weight: 1.0,
                    ..Order::default()
                },
            );
        }
    }
    for (symbol, order) in buys {
        if !sells.contains_key(symbol) {
            state.pending.insert(
                symbol.clone(),
                Order {
                    side: "BUY".into(),
                    at,
                    ..order.clone()
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::{Action, Bar};

    fn quote(bars: &[(f64, f64, f64)]) -> Quote {
        Quote {
            bars: bars
                .iter()
                .map(|(at, open, close)| Bar {
                    at: *at,
                    open: *open,
                    close: *close,
                    volume: 1.0,
                })
                .collect(),
            actions: Vec::new(),
            instrument_type: Some("EQUITY".into()),
        }
    }

    fn held(symbol: &str, quantity: f64, cost: f64) -> Position {
        Position {
            symbol: symbol.into(),
            quantity,
            entry: cost / quantity / (1.0 + FEE),
            cost,
            opened_at: 50.0,
            market_value: cost,
            catalyst: "deal".into(),
            ..Position::default()
        }
    }

    fn buy_order(at: f64, weight: f64) -> Order {
        Order {
            side: "BUY".into(),
            at,
            reason: "pick".into(),
            weight,
            sector: "chips".into(),
            thesis: "thesis".into(),
            catalyst: "deal".into(),
            target_bps: None,
            exit_checked: false,
        }
    }

    #[test]
    fn missing_quote_then_verified_redemption_is_atomic_and_cannot_fund_an_earlier_open() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            ..State::default()
        };
        state
            .positions
            .insert("OLD".into(), held("OLD", 15.25, 230.0));
        queue(
            &mut state,
            &[("OLD".into(), "sell".into())].into(),
            &[("NEW".into(), buy_order(100.0, 1.0))].into(),
            100.0,
        );
        let quotes = [("NEW".into(), quote(&[(190.0, 25.0, 25.0)]))].into();
        settle(&store, &mut state, &quotes, 200.0).unwrap();
        assert!(state.positions.contains_key("OLD"));
        assert_eq!(state.cash, 0.0);
        let merger = crate::cash_mergers::CashMerger {
            symbol: "OLD".into(),
            effective: 150.0,
            price: 15.0,
            filing: "SEC notice".into(),
        };
        store.save(&state).unwrap();
        // A crash before commit must leave both the account and the trade history intact.
        for commit in [false, true, true] {
            let tx = store.begin_settlement(&state).unwrap();
            settle_with_mergers(
                &store,
                &mut state,
                &quotes,
                300.0,
                std::slice::from_ref(&merger),
            )
            .unwrap();
            store.save(&state).unwrap();
            if commit {
                tx.commit().unwrap();
            } else {
                drop(tx);
            }
            state = store.load().unwrap();
            if !commit {
                assert!(state.positions.contains_key("OLD"));
                assert_eq!(store.trades(10).unwrap().len(), 0);
                assert_eq!(state.cash, 0.0);
            }
        }
        assert_eq!(state.cash, 228.75);
        assert_eq!(state.realized_pnl, -1.25);
        assert_eq!(state.fees, 0.0);
        assert!(state.positions.is_empty() && state.pending.is_empty());
        assert_eq!(store.trades(10).unwrap().len(), 1);
        assert_eq!(store.fill_count().unwrap(), 0);
    }

    #[test]
    fn a_sale_funds_the_purchases_and_no_cash_is_left() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            ..State::default()
        };
        state
            .positions
            .insert("OLD".into(), held("OLD", 10.0, 500.0));
        state
            .positions
            .insert("STAY".into(), held("STAY", 50.0, 5000.0));
        let sells: BTreeMap<String, String> =
            [("OLD".to_string(), "played out".to_string())].into();
        let buys: BTreeMap<String, Order> = [
            ("NEW".to_string(), buy_order(0.0, 2.0)),
            ("ALSO".to_string(), buy_order(0.0, 1.0)),
        ]
        .into();
        queue(&mut state, &sells, &buys, 100.0);
        assert_eq!(state.pending.len(), 3);
        let quotes: BTreeMap<String, Quote> = [
            (
                "OLD".to_string(),
                quote(&[(90.0, 50.0, 50.0), (200.0, 60.0, 61.0)]),
            ),
            (
                "STAY".to_string(),
                quote(&[(90.0, 100.0, 100.0), (200.0, 100.0, 110.0)]),
            ),
            (
                "NEW".to_string(),
                quote(&[(90.0, 20.0, 20.0), (200.0, 20.0, 21.0)]),
            ),
            (
                "ALSO".to_string(),
                quote(&[(90.0, 40.0, 40.0), (200.0, 40.0, 40.0)]),
            ),
            (
                "SPY".to_string(),
                quote(&[(90.0, 500.0, 500.0), (200.0, 500.0, 505.0)]),
            ),
        ]
        .into();
        settle(&store, &mut state, &quotes, 300.0).unwrap();
        let proceeds = 10.0 * 60.0 * (1.0 - SLIP) * (1.0 - FEE);
        assert!(state.cash.abs() < 1e-9, "cash {}", state.cash);
        assert!(state.pending.is_empty());
        assert!(!state.positions.contains_key("OLD"));
        assert!((state.positions["NEW"].cost - proceeds * 2.0 / 3.0).abs() < 1e-9);
        assert!((state.positions["ALSO"].cost - proceeds / 3.0).abs() < 1e-9);
        assert!((state.positions["NEW"].entry - 20.0 * (1.0 + SLIP)).abs() < 1e-9);
        assert_eq!(state.positions["NEW"].thesis, "thesis");
        assert!((state.realized_pnl - (proceeds - 500.0)).abs() < 1e-9);
        assert!((state.positions["STAY"].market_value - liquidation(50.0, 110.0)).abs() < 1e-9);
        let trades = store.trades(5).unwrap();
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].exit_reason, "played out");
        assert_eq!(trades[0].catalyst, "deal");
        assert_eq!(store.fills(10).unwrap().len(), 3);
        assert_eq!(store.equity_curve().unwrap().len(), 1);
        assert!((state.benchmark_value.unwrap() - START_CASH).abs() < 1e-9);
    }

    #[test]
    fn no_future_funding() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.,
            ..State::default()
        };
        state
            .positions
            .insert("OLD".into(), held("OLD", 10., 1000.));
        queue(
            &mut state,
            &[("OLD".into(), "exit".into())].into(),
            &[("NEW".into(), buy_order(50., 1.))].into(),
            50.,
        );
        settle(
            &store,
            &mut state,
            &[
                ("OLD".into(), quote(&[(200., 100., 100.)])),
                ("NEW".into(), quote(&[(100., 100., 100.)])),
            ]
            .into(),
            250.,
        )
        .unwrap();
        assert!(state.positions.is_empty());
        assert_eq!(store.fill_count().unwrap(), 1);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn no_purchase_passes_the_cap_and_the_rest_goes_elsewhere() {
        let budgets = allocate(100.0, &[3.0, 1.0], &[40.0, 100.0]);
        assert!((budgets[0] - 40.0).abs() < 1e-9);
        assert!((budgets[1] - 60.0).abs() < 1e-9);
        let even = allocate(90.0, &[1.0, 2.0], &[100.0, 100.0]);
        assert!((even[0] - 30.0).abs() < 1e-9 && (even[1] - 60.0).abs() < 1e-9);
        let full = allocate(100.0, &[1.0, 1.0], &[10.0, 20.0]);
        assert!((full.iter().sum::<f64>() - 30.0).abs() < 1e-9);
        assert_eq!(allocate(50.0, &[1.0], &[0.0]), [0.0]);
    }

    #[test]
    fn capped_cash_is_not_spent_on_unapproved_holdings() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 200.0,
            ..State::default()
        };
        for symbol in ["A", "B", "C"] {
            let mut p = held(symbol, 1.0, 250.0);
            p.market_value = 250.0;
            state.positions.insert(symbol.into(), p);
        }
        let mut old = held("OLD", 1.0, 250.0);
        old.market_value = 250.0;
        state.positions.insert("OLD".into(), old);
        state.pending.insert(
            "OLD".into(),
            Order {
                side: "SELL".into(),
                at: 100.0,
                reason: "x".into(),
                ..Order::default()
            },
        );
        state.pending.insert("NEW".into(), buy_order(100.0, 1.0));
        let q = || quote(&[(90.0, 250.0, 250.0), (200.0, 250.0, 250.0)]);
        let quotes: BTreeMap<String, Quote> = ["A", "B", "C", "OLD", "NEW"]
            .iter()
            .map(|s| ((*s).to_string(), q()))
            .collect();
        // A cap-limited purchase does not authorize topping up any other holding.
        settle(&store, &mut state, &quotes, 300.0).unwrap();
        assert!(state.cash > 0.0);
        for symbol in ["A", "B", "C"] {
            assert_eq!(state.positions[symbol].quantity, 1.0);
        }
        assert_eq!(state.positions.len(), 4);
    }

    #[test]
    fn orders_wait_for_a_session_that_opens_after_them() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State::default();
        state.pending.insert("NEW".into(), buy_order(100.0, 1.0));
        let quotes: BTreeMap<String, Quote> =
            [("NEW".to_string(), quote(&[(90.0, 20.0, 20.0)]))].into();
        settle(&store, &mut state, &quotes, 150.0).unwrap();
        assert!(state.positions.is_empty());
        assert_eq!(state.pending.len(), 1);
        assert!((state.cash - START_CASH).abs() < 1e-9);
        // With no session for a week the buy is dropped, so the manager must redeploy.
        settle(&store, &mut state, &quotes, 100.0 + 7.0 * 86400.0).unwrap();
        assert!(state.pending.is_empty());
    }

    #[test]
    fn the_book_is_filled_and_trimmed_to_its_size() {
        let mut state = State {
            cash: 0.0,
            ..State::default()
        };
        for i in 0..MAX_POSITIONS + 3 {
            state
                .positions
                .insert(format!("S{i}"), held("S", 1.0, 100.0));
        }
        assert_eq!(sales_required(&state), 3);
        assert_eq!(purchases_needed(&state, 3), 0);
        assert_eq!(purchases_needed(&state, 5), 2);
        assert_eq!(purchases_needed(&state, 0), 0);
        let empty = State::default();
        assert_eq!(sales_required(&empty), 0);
        assert_eq!(purchases_needed(&empty, 0), MAX_POSITIONS);
    }

    #[test]
    fn no_purchase_is_queued_without_a_buy_decision() {
        let mut state = State {
            cash: 0.0,
            ..State::default()
        };
        for symbol in ["A", "B", "C"] {
            state
                .positions
                .insert(symbol.into(), held(symbol, 1.0, 100.0));
        }
        let sells: BTreeMap<String, String> = [("A".to_string(), "weak".to_string())].into();
        queue(&mut state, &sells, &BTreeMap::new(), 10.0);
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending["A"].side, "SELL");
        // With nothing sold and no cash there is nothing to place.
        let mut quiet = state.clone();
        queue(&mut quiet, &BTreeMap::new(), &BTreeMap::new(), 10.0);
        assert!(quiet.pending.is_empty());
    }

    #[test]
    fn splits_and_dividends_apply_once() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            ..State::default()
        };
        state
            .positions
            .insert("SPL".into(), held("SPL", 2.0, 200.0));
        let mut q = quote(&[(90.0, 100.0, 100.0), (200.0, 50.0, 50.0)]);
        q.actions = vec![
            Action {
                kind: "splits".into(),
                date: 200.0,
                amount: None,
                numerator: Some(2.0),
                denominator: Some(1.0),
            },
            Action {
                kind: "dividends".into(),
                date: 200.0,
                amount: Some(0.5),
                numerator: None,
                denominator: None,
            },
            Action {
                kind: "splits".into(),
                date: 10.0,
                amount: None,
                numerator: Some(3.0),
                denominator: Some(1.0),
            },
        ];
        let quotes: BTreeMap<String, Quote> = [("SPL".to_string(), q)].into();
        settle(&store, &mut state, &quotes, 300.0).unwrap();
        settle(&store, &mut state, &quotes, 301.0).unwrap();
        assert!((state.positions["SPL"].quantity - 4.0).abs() < 1e-9);
        assert!((state.cash - 2.0).abs() < 1e-9);
        assert_eq!(state.corporate_actions.len(), 2);
    }
}
