//! Paired five-session diagnostics, kept independently of transcript pruning.
use crate::{calendar, desk::Report, execution::date, market::Quote, store::Store};
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn window(day: NaiveDate) -> (NaiveDate, NaiveDate) {
    let start = calendar::next(day);
    (start, (0..4).fold(start, |d, _| calendar::next(d)))
}

pub fn record(db: &Store, report: &Report) -> Result<()> {
    let Some(plan) = &report.research.plan else {
        return Ok(());
    };
    let (start, end) = window(report.day.parse()?);
    // A full rerun can drop symbols. Do not count a superseded target
    // alongside its replacement. The archived database retains the ballot.
    db.db.execute(
        "DELETE FROM predictions WHERE day=? AND excess IS NULL",
        [&report.day],
    )?;
    let mut ranked: Vec<_> = report.cards.iter().collect();
    ranked.sort_by(|a, b| b.facts.buzz.total_cmp(&a.facts.buzz));
    let count = plan.targets.iter().filter(|t| t.target_bps > 0).count();
    for (rank, c) in ranked.iter().enumerate() {
        if let Some(f) = report.research.forecasts.get(&c.symbol) {
            let target = plan
                .targets
                .iter()
                .find(|t| t.choice.symbol == c.symbol)
                .map_or(0, |t| t.target_bps);
            db.db.execute("INSERT INTO predictions(day,symbol,start,end,probability,target,control,forecast) VALUES(?,?,?,?,?,?,?,?)
                ON CONFLICT(day,symbol) DO UPDATE SET probability=excluded.probability,target=excluded.target,control=excluded.control,forecast=excluded.forecast WHERE excess IS NULL",
                params![report.day,c.symbol,start.to_string(),end.to_string(),f64::from(f.beat_spy_pct)/100.,target,rank<count,serde_json::to_string(f)?])?;
        }
    }
    Ok(())
}

pub fn due(db: &Store, day: &str) -> Result<BTreeSet<String>> {
    let mut stmt=db.db.prepare("SELECT DISTINCT symbol FROM predictions WHERE end<=? AND excess IS NULL AND end>=date(?,'-30 days')")?;
    Ok(stmt
        .query_map([day, day], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub type Entries = BTreeMap<(String, NaiveDate), f64>;
pub fn entries(db: &Store, day: &str) -> Result<Entries> {
    let mut stmt=db.db.prepare("SELECT DISTINCT symbol,start FROM predictions WHERE end<=? AND excess IS NULL AND end>=date(?,'-30 days')")?;
    let mut needed = BTreeSet::new();
    for pair in stmt.query_map([day, day], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (s, d) = pair?;
        let start = d.parse()?;
        needed.insert((s, start));
        needed.insert(("SPY".to_owned(), start));
    }
    let requests: Vec<_> = needed.into_iter().collect();
    Ok(crate::parallel::map(&requests, 4, |k| {
        Some((k.clone(), crate::execution::window(&k.0, k.1)?.buy?))
    })
    .into_iter()
    .flatten()
    .collect())
}

fn change(q: &Quote, start: NaiveDate, end: NaiveDate, open: f64) -> Option<f64> {
    // Skip ambiguous split windows rather than mixing share units across feeds.
    if q.actions
        .iter()
        .any(|e| e.kind == "splits" && date(e.date) > start && date(e.date) <= end)
    {
        return None;
    }
    let income: f64 = q
        .actions
        .iter()
        .filter(|e| e.kind == "dividends" && date(e.date) > start && date(e.date) <= end)
        .filter_map(|e| e.amount)
        .sum();
    let close = q
        .bars
        .iter()
        .find(|b| date(b.at) == end && b.volume > 0.)?
        .close;
    (open > 0. && close > 0.).then_some((close + income) / open - 1.)
}
pub fn score(
    db: &Store,
    day: &str,
    quotes: &BTreeMap<String, Quote>,
    entries: &Entries,
) -> Result<()> {
    let Some(spy) = quotes.get("SPY") else {
        return Ok(());
    };
    let mut stmt = db.db.prepare(
        "SELECT rowid,symbol,start,end FROM predictions WHERE end<=? AND excess IS NULL",
    )?;
    let rows = stmt
        .query_map([day], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, s, start, end) in rows {
        let (a, b) = (start.parse()?, end.parse()?);
        if let Some(&px) = entries.get(&(s.clone(), a))
            && let Some(&ref_px) = entries.get(&("SPY".into(), a))
            && let Some(asset) = quotes.get(&s).and_then(|q| change(q, a, b, px))
            && let Some(index) = change(spy, a, b, ref_px)
        {
            db.db.execute(
                "UPDATE predictions SET excess=? WHERE rowid=?",
                params![asset - index, id],
            )?;
        }
    }
    Ok(())
}
pub fn summary(db: &Store) -> Result<Value> {
    Ok(db.db.query_row("SELECT COUNT(*),COUNT(excess),AVG(CASE WHEN target>0 THEN excess END),AVG(CASE WHEN target=0 THEN excess END),
      AVG(CASE WHEN control THEN excess END), AVG((probability-(excess>0))*(probability-(excess>0))) FROM predictions",[],|r|{
        Ok(json!({"recorded":r.get::<_,i64>(0)?,"scored":r.get::<_,i64>(1)?,
            "selected":r.get::<_,Option<f64>>(2)?,"skipped":r.get::<_,Option<f64>>(3)?,
            "buzz":r.get::<_,Option<f64>>(4)?,"brier":r.get::<_,Option<f64>>(5)?}))
    })?)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{execution::timestamp, market::Bar};
    #[test]
    fn replacing_the_book_removes_only_unscored_rows_for_that_day() {
        let db = Store::open(":memory:").unwrap();
        db.db
            .execute_batch(
                "INSERT INTO predictions VALUES
        ('2026-12-11','A','2026-12-14','2026-12-18',0.5,1000,1,'{}',NULL),
        ('2026-12-10','B','2026-12-11','2026-12-17',0.5,1000,1,'{}',NULL),
        ('2026-12-11','C','2026-12-14','2026-12-18',0.5,1000,1,'{}',0.1)",
            )
            .unwrap();
        let mut report = Report {
            day: "2026-12-11".into(),
            ..Report::default()
        };
        report.research.plan = Some(crate::portfolio::Plan::default());
        record(&db, &report).unwrap();
        assert_eq!(summary(&db).unwrap()["recorded"], 2);
        assert_eq!(summary(&db).unwrap()["scored"], 1);
    }

    #[test]
    fn score_only_after_fifth_session_with_matched_prices() {
        let db = Store::open(":memory:").unwrap();
        let (a, b) = window("2026-12-11".parse().unwrap());
        assert_eq!(b.to_string(), "2026-12-18");
        db.db.execute_batch("INSERT INTO predictions VALUES ('2026-12-11','A','2026-12-14','2026-12-18',0.5,1000,1,'{}',NULL)").unwrap();
        let q = |p| Quote {
            bars: vec![
                Bar {
                    at: timestamp(a, 30) as f64,
                    open: 100.,
                    volume: 1.,
                    ..Bar::default()
                },
                Bar {
                    at: timestamp(b, 30) as f64,
                    close: p,
                    volume: 1.,
                    ..Bar::default()
                },
            ],
            ..Quote::default()
        };
        let quotes = [("A".into(), q(120.)), ("SPY".into(), q(105.))].into();
        let entries = Entries::from([(("A".into(), a), 110.), (("SPY".into(), a), 100.)]);
        score(&db, "2026-12-17", &quotes, &entries).unwrap();
        score(&db, "2026-12-18", &quotes, &Entries::new()).unwrap();
        assert_eq!(summary(&db).unwrap()["scored"], 0);
        score(&db, "2026-12-18", &quotes, &entries).unwrap();
        assert_eq!(summary(&db).unwrap()["brier"], 0.25);
        assert!(
            (summary(&db).unwrap()["selected"].as_f64().unwrap() - (120. / 110. - 1.05)).abs()
                < 1e-9
        );
    }
}
