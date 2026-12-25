//! Compare the executed ledger to freezing each first close for four more sessions.
use super::sessions;
use crate::{
    calendar,
    execution::date,
    market::Quote,
    paired::scoring::net,
    store::{Fill, Store},
};
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
struct Window {
    days: [NaiveDate; 5],
    primary: bool,
}

fn schedule(db: &Store, through: NaiveDate) -> Result<Vec<Window>> {
    let first: Option<String> = db
        .db
        .query_row("SELECT MIN(day) FROM paired_trials", [], |r| r.get(0))?;
    let Some(first) = first else {
        return Ok(vec![]);
    };
    let mut start = calendar::next(first.parse()?);
    let mut windows = Vec::new();
    while start <= through {
        windows.push(Window {
            days: sessions(start),
            primary: windows.len().is_multiple_of(5),
        });
        start = calendar::next(start);
    }
    Ok(windows)
}

fn pending(db: &Store, day: NaiveDate) -> Result<Vec<Window>> {
    let mut done = BTreeSet::new();
    if db.db.table_exists(None, "cadence_scores")? {
        let mut query = db.db.prepare("SELECT start FROM cadence_scores")?;
        for row in query.query_map([], |r| r.get::<_, String>(0))? {
            done.insert(row?);
        }
    }
    Ok(schedule(db, day)?
        .into_iter()
        .filter(|w| {
            let age = (day - w.days[4]).num_days();
            (0..=30).contains(&age) && !done.contains(&w.days[0].to_string())
        })
        .collect())
}

/// The final day's incoming orders already have their own quote requests.
pub(crate) fn due(db: &Store, day: NaiveDate) -> Result<BTreeSet<String>> {
    let windows = pending(db, day)?;
    if windows.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut names = BTreeSet::new();
    for fill in db.fills(db.fill_count()?)? {
        let d = date(fill.at);
        if windows.iter().any(|w| d > w.days[0] && d <= w.days[4]) {
            names.insert(fill.symbol);
        }
    }
    Ok(names)
}

#[derive(Deserialize)]
struct Execution {
    start: NaiveDate,
    desk: Vec<Fill>,
}

#[derive(Debug, Default)]
struct Effect {
    dollars: f64,
    traded: f64,
    count: usize,
}

fn measure(
    w: Window,
    recorded: &BTreeMap<NaiveDate, Vec<Fill>>,
    ledger: &BTreeMap<NaiveDate, Vec<Fill>>,
    quotes: &BTreeMap<String, Quote>,
) -> Option<Effect> {
    let mut effect = Effect::default();
    for &day in &w.days {
        let fills = recorded.get(&day)?;
        if fills.as_slice() != ledger.get(&day).map_or(&[][..], Vec::as_slice) {
            return None;
        }
        if day == w.days[0] {
            continue;
        }
        // Even a split *after* the fifth close can revise the units of a
        // historical closing price fetched on a later retry.
        for f in fills {
            let q = quotes.get(&f.symbol)?;
            if q.actions
                .iter()
                .any(|a| a.kind == "splits" && date(a.date) > day)
            {
                return None;
            }
            effect.traded += f.quantity * f.price;
        }
        effect.dollars += net(fills, day, w.days[4], quotes)?;
        effect.count += fills.len();
    }
    (effect.dollars.is_finite() && effect.traded.is_finite()).then_some(effect)
}

pub(crate) fn score(db: &Store, day: NaiveDate, quotes: &BTreeMap<String, Quote>) -> Result<()> {
    let windows = pending(db, day)?;
    if windows.is_empty() {
        return Ok(());
    }
    // Only create diagnostics during settlement. Opening or exporting an old
    // ledger must not mutate it to add an empty table.
    db.db.execute_batch("CREATE TABLE IF NOT EXISTS cadence_scores(
        start TEXT PRIMARY KEY,end TEXT,observed TEXT,basis REAL,dollars REAL,traded REAL,fills INTEGER)")?;
    let mut ledger = BTreeMap::new();
    for f in db.fills(db.fill_count()?)? {
        ledger.entry(date(f.at)).or_insert_with(Vec::new).push(f);
    }
    let mut recorded = BTreeMap::new();
    let mut stmt = db.db.prepare(
        "SELECT day,body FROM paired_trials WHERE day BETWEEN date(?1,'-60 days') AND ?1",
    )?;
    for row in stmt.query_map([day.to_string()], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (signal, body) = row?;
        let e: Execution = serde_json::from_str(&body)?;
        if calendar::next(signal.parse()?) == e.start
            && e.desk
                .iter()
                .all(|f| date(f.at) == e.start && date(f.signal_at).to_string() == signal)
        {
            recorded.insert(e.start, e.desk);
        }
    }
    for w in windows {
        let start = w.days[0].to_string();
        let basis: Option<f64> = db
            .db
            .query_row("SELECT nav FROM forward_marks WHERE day=?", [&start], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(nav) = basis.filter(|n| n.is_finite() && *n > 0.) else {
            continue;
        };
        if let Some(effect) = measure(w, &recorded, &ledger, quotes) {
            db.db.execute(
                "INSERT OR IGNORE INTO cadence_scores VALUES(?,?,?,?,?,?,?)",
                params![
                    start,
                    w.days[4].to_string(),
                    day.to_string(),
                    nav,
                    effect.dollars,
                    effect.traded,
                    effect.count as i64
                ],
            )?;
        }
    }
    Ok(())
}

pub(crate) fn summary(db: &Store, before: &str) -> Result<Value> {
    let through: Option<String> = db.db.query_row(
        "SELECT MAX(day) FROM forward_marks WHERE day<?",
        [before],
        |r| r.get(0),
    )?;
    let Some(through) = through else {
        return Ok(Value::Null);
    };
    let through = through.parse()?;
    let windows = schedule(db, through)?;
    if windows.is_empty() {
        return Ok(Value::Null);
    }
    let mut scores = BTreeMap::new();
    if db.db.table_exists(None, "cadence_scores")? {
        let mut query=db.db.prepare("SELECT start,dollars/basis,traded/basis FROM cadence_scores WHERE observed<?1 AND end<?1")?;
        for row in query.query_map([before], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, f64>(1)?, r.get::<_, f64>(2)?),
            ))
        })? {
            let (start, data) = row?;
            scores.insert(start, data);
        }
    }
    let stats = |primary: bool| {
        let due = windows
            .iter()
            .filter(|w| (!primary || w.primary) && w.days[4] <= through)
            .collect::<Vec<_>>();
        let values = due
            .iter()
            .filter_map(|w| scores.get(&w.days[0].to_string()))
            .collect::<Vec<_>>();
        let n = values.len();
        let mean = |sum: f64| (n > 0).then_some(sum / n as f64);
        json!({"due":due.len(),"scored":n,
               "mean_daily_vs_frozen":mean(values.iter().map(|r|r.0).sum()),
               "mean_turnover":mean(values.iter().map(|r|r.1).sum()),
               "ahead":values.iter().filter(|r|r.0>0.).count()})
    };
    let last = windows.iter().rev().find(|w| w.primary).unwrap();
    Ok(
        json!({"through":through, "latest_start":last.days[0],"latest_end":last.days[4],
        "non_overlapping":stats(true),"rolling":stats(false)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        execution::timestamp,
        market::{Action, Bar},
    };
    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn at(day: NaiveDate) -> f64 {
        timestamp(day, 45) as f64
    }

    fn fixture() -> (Store, BTreeMap<String, Quote>) {
        let db = Store::open(":memory:").unwrap();
        let mut prev = d("2026-12-11");
        for (i, day) in sessions(d("2026-12-14")).into_iter().enumerate() {
            let mut fills = vec![];
            for (symbol, side, quantity, price) in match i {
                0 => vec![("IGNORED", "BUY", 1., 500.)],
                1 => vec![("X", "BUY", 3., 11.), ("Y", "SELL", 4., 5.)],
                3 => vec![("X", "SELL", 1., 12.)],
                _ => vec![],
            } {
                let f = Fill {
                    symbol: symbol.into(),
                    side: side.into(),
                    quantity,
                    price,
                    fee: 0.25,
                    signal_at: at(prev),
                    at: at(day),
                    ..Default::default()
                };
                db.fill(&f).unwrap();
                fills.insert(0, f);
            }
            let trial = json!({"start":day,"desk":fills});
            db.db
                .execute(
                    "INSERT INTO paired_trials VALUES(?,?)",
                    params![prev.to_string(), trial.to_string()],
                )
                .unwrap();
            db.db
                .execute(
                    "INSERT INTO forward_marks VALUES(?,?,50,0)",
                    params![day.to_string(), 1000. + i as f64],
                )
                .unwrap();
            prev = day;
        }
        let quote = |close| Quote {
            bars: vec![Bar {
                at: at(prev),
                close,
                volume: 1.,
                ..Bar::default()
            }],
            ..Quote::default()
        };
        let mut x = quote(10.);
        x.actions = vec![15, 16, 18]
            .into_iter()
            .map(|day| Action {
                date: at(NaiveDate::from_ymd_opt(2026, 12, day).unwrap()),
                kind: "dividends".into(),
                amount: Some(0.50),
                numerator: None,
                denominator: None,
            })
            .collect();
        (db, [("X".into(), x), ("Y".into(), quote(6.))].into())
    }

    #[test]
    fn freeze_excludes_first_day_and_scores_reversals_dividends_and_fees_once() {
        let (db, mut quotes) = fixture();
        let end = d("2026-12-18");
        assert!(due(&db, d("2026-12-17")).unwrap().is_empty());
        assert_eq!(
            due(&db, end).unwrap(),
            BTreeSet::from(["X".into(), "Y".into()])
        );
        let y = quotes.remove("Y").unwrap();
        score(&db, end, &quotes).unwrap();
        let summary_at = |day| summary(&db, day).unwrap()["non_overlapping"].clone();
        assert_eq!(summary_at("2026-12-19")["scored"], 0);
        quotes.insert("Y".into(), y);
        let tomorrow = d("2026-12-21");
        score(&db, tomorrow, &quotes).unwrap();
        // Tue X 3*(10+1-11), Y -4*(6-5), Thu X -(10+0.5-12),
        // less three 25 cent fees. Gross traded value 33+20+12.
        let result = summary_at("2026-12-22");
        assert_eq!(summary_at("2026-12-21")["scored"], 0);
        assert_eq!(result["scored"], 1);
        assert_eq!(result["ahead"], 0);
        assert_eq!(result["mean_daily_vs_frozen"], -0.00325);
        assert_eq!(result["mean_turnover"], 0.065);
        quotes.get_mut("X").unwrap().bars[0].close = 500.;
        score(&db, tomorrow, &quotes).unwrap();
        assert_eq!(result, summary_at("2026-12-22"));
        assert!(due(&db, end).unwrap().is_empty());
    }

    #[test]
    fn missing_snapshot_unmatched_ledger_and_ambiguous_split_cannot_create_a_win() {
        for case in 0..3 {
            let (db, mut quotes) = fixture();
            match case {
                0 => {
                    db.db
                        .execute("DELETE FROM paired_trials WHERE day='2026-12-15'", [])
                        .unwrap();
                }
                1 => {
                    db.db
                        .execute("UPDATE fills SET price=20 WHERE symbol='Y'", [])
                        .unwrap();
                }
                _ => {
                    quotes.get_mut("Y").unwrap().actions.push(Action {
                        date: at(d("2026-12-17")),
                        kind: "splits".into(),
                        amount: None,
                        numerator: Some(2.),
                        denominator: Some(1.),
                    });
                }
            }
            score(&db, d("2026-12-18"), &quotes).unwrap();
            let result = summary(&db, "2026-12-19").unwrap();
            assert_eq!(result["non_overlapping"]["due"], 1);
            assert_eq!(result["non_overlapping"]["scored"], 0);
            assert!(result["rolling"]["mean_daily_vs_frozen"].is_null());
            let windows = schedule(&db, d("2026-12-28")).unwrap();
            assert_eq!(windows.iter().filter(|w| w.primary).count(), 2);
            assert_eq!(windows[5].days[0], d("2026-12-21"));
            assert_eq!(windows[5].days[4], d("2026-12-28"));
        }
    }
}
