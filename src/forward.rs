//! A second, fixed-basis comparison. Leave the original history alone.
//! Mark both sides at the close. Hold SPY distributions in cash.
use crate::{
    execution::date,
    market::Quote,
    store::{State, Store},
};
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

fn marked(state: &State, day: NaiveDate) -> Option<f64> {
    state
        .positions
        .values()
        .try_fold(state.cash + state.dividends.value(), |total, p| {
            let price = p.mark?;
            (price > 0. && date(p.price_at?) == day).then_some(total + p.quantity * price)
        })
}

/// Capture the previous close before settling the first screened orders.
/// A retry cannot change that basis, even if previous marks included exit costs.
pub fn anchor(db: &Store, state: &State) -> Result<()> {
    if state.decided_session.is_empty()
        || state.benchmark_quantity <= 0.
        || db
            .db
            .query_row("SELECT EXISTS(SELECT 1 FROM forward_marks)", [], |r| {
                r.get::<_, bool>(0)
            })?
    {
        return Ok(());
    }
    let day = state.decided_session.parse()?;
    if date(state.last_at) != day {
        return Ok(());
    }
    if let (Some(nav), Some(value)) = (marked(state, day), state.benchmark_value)
        && nav > 0.
        && value > 0.
    {
        db.db.execute(
            "INSERT OR IGNORE INTO forward_marks VALUES(?,?,?,0)",
            params![state.decided_session, nav, value / state.benchmark_quantity],
        )?;
    }
    Ok(())
}

pub fn close(db: &Store, state: &State, spy: &Quote, day: NaiveDate) -> Result<bool> {
    let Some(nav) = marked(state, day) else {
        return Ok(false);
    };
    let Some(bar) = spy
        .last()
        .filter(|b| date(b.at) == day && b.close > 0. && b.volume > 0.)
    else {
        return Ok(false);
    };
    let prior = db
        .db
        .query_row(
            "SELECT day,income FROM forward_marks ORDER BY day DESC LIMIT 1",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)),
        )
        .optional()?;
    let mut income = 0.;
    if let Some((last, cash)) = prior {
        let start: NaiveDate = last.parse()?;
        if start >= day {
            return Ok(start == day);
        }
        // Provider prices and dividends are split-adjusted. Do not silently
        // bridge a revision, a split or a gap longer than our source history.
        if !spy.bars.iter().any(|b| date(b.at) == start) {
            return Ok(false);
        }
        income = cash;
        for a in spy
            .actions
            .iter()
            .filter(|a| date(a.date) > start && date(a.date) <= day)
        {
            match a.kind.as_str() {
                "dividends" => {
                    let Some(v) = a.amount else {
                        return Ok(false);
                    };
                    income += v;
                }
                "splits" => return Ok(false),
                _ => {}
            }
        }
    }
    db.db.execute(
        "INSERT OR IGNORE INTO forward_marks VALUES(?,?,?,?)",
        params![day.to_string(), nav, bar.close, income],
    )?;
    Ok(true)
}

pub fn summary(db: &Store) -> Result<Value> {
    let mut stmt = db
        .db
        .prepare("SELECT day,nav,price+income,income FROM forward_marks ORDER BY day")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, f64>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let Some((start, base, index, _)) = rows.first() else {
        return Ok(Value::Null);
    };
    let (end, nav, spy, income) = rows.last().unwrap();
    let (mut peak, mut drawdown) = (*base, 0_f64);
    for (_, mark, _, _) in &rows {
        peak = peak.max(*mark);
        drawdown = drawdown.max(1. - mark / peak);
    }
    Ok(
        json!({"start":start,"through":end,"observations":rows.len()-1,"basis":base,
        "nav":nav,"return":nav/base-1.,"spy_return":spy/index-1.,"excess":nav/base-spy/index,
        "drawdown":drawdown,"spy_income_per_share":income}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        execution::timestamp,
        market::{Action, Bar},
        store::Position,
    };
    #[test]
    fn an_accounting_change_is_not_profit_and_distributions_count_once() {
        let db = Store::open(":memory:").unwrap();
        let first = "2026-12-11".parse().unwrap();
        let next = "2026-12-14".parse().unwrap();
        let at = timestamp(first, 30) as f64;
        let after = timestamp(next, 30) as f64;
        let mut state = State {
            cash: 0.,
            last_at: at,
            benchmark_quantity: 10.,
            benchmark_value: Some(1000.),
            decided_session: first.to_string(),
            ..State::default()
        };
        state.positions.insert(
            "A".into(),
            Position {
                quantity: 5.,
                mark: Some(200.),
                market_value: 997.,
                price_at: Some(at),
                ..Position::default()
            },
        );
        anchor(&db, &state).unwrap();
        let bar = |at| Bar {
            at,
            close: 100.,
            volume: 1.,
            ..Bar::default()
        };
        let q = Quote {
            bars: vec![bar(at), bar(after)],
            actions: vec![Action {
                kind: "dividends".into(),
                date: after,
                amount: Some(1.),
                numerator: None,
                denominator: None,
            }],
            ..Quote::default()
        };
        assert!(!close(&db, &state, &q, next).unwrap());
        state.positions.get_mut("A").unwrap().price_at = Some(after);
        for _ in 0..2 {
            assert!(close(&db, &state, &q, next).unwrap());
        }
        let result = summary(&db).unwrap();
        assert_eq!(result["observations"], 1);
        assert_eq!(result["return"], 0.);
        assert!((result["excess"].as_f64().unwrap() + 0.01).abs() < 1e-9);
    }
}
