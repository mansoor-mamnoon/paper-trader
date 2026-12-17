//! Use the previous close for ordinary cash dividend entitlements.
//! Price feeds can report an ex-date after the shares have been sold.
use crate::{
    calendar,
    execution::date,
    http,
    market::Quote,
    store::{State, Store},
};
use anyhow::Result;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    daily: bool,
    /// Shares owned before the indicated session, including subsequent exits.
    eligible: BTreeMap<NaiveDate, BTreeMap<String, f64>>,
    pub due: BTreeMap<String, Claim>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Claim {
    pub symbol: String,
    pub ex: NaiveDate,
    pub quantity: f64,
    pub rate: f64,
    pub payable: Option<NaiveDate>,
}

impl Claim {
    fn dollars(&self) -> f64 {
        self.quantity * self.rate
    }
}

impl Book {
    pub fn value(&self) -> f64 {
        self.due.values().map(Claim::dollars).sum()
    }

    pub(crate) fn recent(&self) -> impl Iterator<Item = String> + '_ {
        self.eligible.values().flat_map(|q| q.keys().cloned())
    }

    pub(crate) fn remember(
        &mut self,
        close: NaiveDate,
        positions: &BTreeMap<String, crate::store::Position>,
    ) {
        self.eligible.retain(|d, _| (close - *d).num_days() <= 31);
        self.eligible
            .entry(calendar::next(close))
            .or_insert_with(|| {
                positions
                    .iter()
                    .map(|(s, p)| (s.clone(), p.quantity))
                    .collect()
            });
    }

    pub(crate) fn active(&self) -> bool {
        self.daily
    }
    pub(crate) fn start_daily(&mut self) {
        self.daily = true;
    }

    // Run outside the settlement transaction. Unconfirmed pay dates are
    // retried on subsequent closes, even for stocks no longer in the book.
    pub(crate) fn prepare(
        state: &State,
        today: NaiveDate,
        quotes: &BTreeMap<String, Quote>,
        lookup: impl Fn(&Claim) -> Option<NaiveDate>,
    ) -> Self {
        let mut book = state.dividends.clone();
        // Seed the transition from a pre-receivables ledger.
        if !book.active()
            && let Ok(previous) = state.decided_session.parse::<NaiveDate>()
            && previous < today
            && date(state.last_at) == previous
        {
            book.remember(previous, &state.positions);
        }
        book.start_daily();
        for (ex, held) in &book.eligible {
            if *ex > today {
                continue;
            }
            for (s, quantity) in held {
                let Some(q) = quotes.get(s) else { continue };
                // A split can change the units of a delayed dividend.
                if q.actions
                    .iter()
                    .any(|a| a.kind == "splits" && date(a.date) >= *ex && date(a.date) <= today)
                {
                    continue;
                }
                for action in &q.actions {
                    if action.kind != "dividends" || date(action.date) != *ex {
                        continue;
                    }
                    let Some(rate) = action.amount.filter(|v| v.is_finite() && *v > 0.) else {
                        continue;
                    };
                    let key = format!("{s}:dividends:{ex}");
                    if state.corporate_actions.contains(&key)
                        || state
                            .corporate_actions
                            .contains(&format!("{s}:dividends:{}", action.date))
                    {
                        continue;
                    }
                    book.due.entry(key).or_insert_with(|| Claim {
                        symbol: s.clone(),
                        ex: *ex,
                        quantity: *quantity,
                        rate,
                        payable: None,
                    });
                }
            }
        }
        for claim in book.due.values_mut().filter(|c| c.payable.is_none()) {
            claim.payable = lookup(claim).filter(|day| *day >= claim.ex);
        }
        book
    }

    /// Recognize after the trading windows. Never finance this morning's
    /// purchases with a credit learned at tonight's close.
    pub(crate) fn settle(
        mut self,
        db: &Store,
        state: &mut State,
        day: NaiveDate,
        at: f64,
    ) -> Result<()> {
        for (key, c) in &self.due {
            let cash = c.dollars();
            if !state.dividends.due.contains_key(key) {
                db.event(
                    at,
                    "receivable",
                    &format!(
                        "{} dividend due ${cash:.4} on {} shares for ex-date {}",
                        c.symbol, c.quantity, c.ex
                    ),
                )?;
            }
            if let Some(pay) = c.payable
                && pay <= day
            {
                state.cash += cash;
                state.realized_pnl += cash;
                state.corporate_actions.push(key.clone());
                db.event(
                    at,
                    "dividend",
                    &format!(
                        "{} dividend credited ${cash:.4} for ex-date {} payable {pay}",
                        c.symbol, c.ex
                    ),
                )?;
            }
        }
        self.due
            .retain(|_, c| c.payable.is_none_or(|pay| pay > day));
        state.dividends = self;
        Ok(())
    }
}

pub(crate) fn nasdaq(claim: &Claim) -> Option<NaiveDate> {
    if !claim
        .symbol
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        return None;
    }
    let url = format!(
        "https://api.nasdaq.com/api/quote/{}/dividends?assetclass=stocks",
        claim.symbol
    );
    let body = http::get(&url, Duration::from_secs(12)).ok()?;
    payment(&serde_json::from_str(&body).ok()?, claim)
}

fn payment(v: &Value, c: &Claim) -> Option<NaiveDate> {
    let parse = |s: &str| NaiveDate::parse_from_str(s, "%m/%d/%Y").ok();
    let mut rows = v["data"]["dividends"]["rows"]
        .as_array()?
        .iter()
        .filter(|r| r["exOrEffDate"].as_str().and_then(parse) == Some(c.ex));
    let r = rows.next()?;
    if rows.next().is_some() || r["type"] != "Cash" || r["currency"] != "USD" {
        return None;
    }
    let rate = r["amount"]
        .as_str()?
        .strip_prefix('$')?
        .parse::<f64>()
        .ok()?;
    let pay = parse(r["paymentDate"].as_str()?)?;
    (pay >= c.ex && (rate - c.rate).abs() < 1e-7).then_some(pay)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{execution::timestamp, market::Action, store::Position};
    use serde_json::json;

    fn day(n: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, n).unwrap()
    }
    fn at(n: u32) -> f64 {
        timestamp(day(n), 30) as f64
    }
    fn quotes() -> BTreeMap<String, Quote> {
        [(
            "GILD".to_owned(),
            Quote {
                actions: vec![Action {
                    kind: "dividends".into(),
                    date: at(15),
                    amount: Some(0.82),
                    numerator: None,
                    denominator: None,
                }],
                ..Default::default()
            },
        )]
        .into()
    }
    fn nasdaq_response() -> Value {
        json!({"data":{"dividends":{"rows":[{"exOrEffDate":"12/15/2026","type":"Cash","amount":"$0.82","paymentDate":"12/30/2026","currency":"USD"}]}}})
    }

    #[test]
    fn late_event_uses_pre_sale_shares_and_only_settles_once_after_payment() {
        let db = Store::open(":memory:").unwrap();
        for held in [0., 0.7235, 1.4] {
            let mut state = State {
                cash: 0.03,
                decided_session: day(14).to_string(),
                last_at: at(14),
                ..State::default()
            };
            state.positions.insert(
                "GILD".into(),
                Position {
                    quantity: 0.903,
                    ..Position::default()
                },
            );
            let first = Book::prepare(&state, day(15), &BTreeMap::new(), |_| None);
            first.settle(&db, &mut state, day(15), at(15)).unwrap();
            if held == 0. {
                state.positions.clear();
            } else {
                state.positions.get_mut("GILD").unwrap().quantity = held;
            }
            let late = Book::prepare(&state, day(16), &quotes(), |_| None);
            late.settle(&db, &mut state, day(16), at(16)).unwrap();
            assert_eq!(state.cash, 0.03);
            assert!((state.dividends.value() - 0.74046).abs() < 1e-8);
            let nav = state.equity();
            let plan = crate::portfolio::allocate(
                &state,
                vec![],
                &BTreeMap::new(),
                &std::collections::BTreeSet::new(),
            );
            assert_eq!(plan.due_bps, 9610);
            assert_eq!(plan.free_cash_bps(), 390);
            db.save(&state).unwrap();
            state = db.load().unwrap();
            for n in [17, 29, 30, 31] {
                let book = Book::prepare(&state, day(n), &quotes(), |c| {
                    payment(&nasdaq_response(), c)
                });
                book.settle(&db, &mut state, day(n), at(n)).unwrap();
                assert!((state.equity() - nav).abs() < 1e-8);
                if n < 30 {
                    assert_eq!(state.cash, 0.03);
                } else {
                    assert_eq!(state.cash, nav);
                }
            }
            assert_eq!(state.corporate_actions.len(), 1);
            assert!(state.dividends.due.is_empty());
        }
    }

    #[test]
    fn no_guessing_on_missing_or_ambiguous_dividends() {
        let c = Claim {
            symbol: "GILD".into(),
            ex: day(15),
            quantity: 1.,
            rate: 0.82,
            payable: None,
        };
        let mut data = nasdaq_response();
        assert_eq!(payment(&data, &c), Some(day(30)));
        for (field, value) in [
            ("type", "Stock"),
            ("currency", "CAD"),
            ("amount", "$0.81"),
            ("paymentDate", "12/14/2026"),
            ("exOrEffDate", "12/16/2026"),
        ] {
            let mut bad = data.clone();
            bad["data"]["dividends"]["rows"][0][field] = value.into();
            assert!(payment(&bad, &c).is_none());
        }
        let rows = data["data"]["dividends"]["rows"].as_array_mut().unwrap();
        rows.push(rows[0].clone());
        assert!(payment(&data, &c).is_none());
        let mut state = State::default();
        state.dividends.remember(day(14), &state.positions);
        state.positions.insert(
            "GILD".into(),
            Position {
                quantity: 2.,
                ..Position::default()
            },
        );
        let book = Book::prepare(&state, day(16), &quotes(), |_| None);
        assert!(book.due.is_empty());
    }
}
