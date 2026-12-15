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

/// Freeze the previous ballot only after the next session has arrived. This
/// includes the initial screened decision without re-running its model calls.
pub fn freeze_previous(db: &Store, today: &str) -> Result<()> {
    let Some((day, body)) = db.reports(1)?.pop() else {
        return Ok(());
    };
    if day.as_str() >= today {
        return Ok(());
    }
    let r: Report = serde_json::from_str(&body)?;
    if r.research.screen.day != day {
        return Ok(());
    }
    let Some(plan) = r.research.plan else {
        return Ok(());
    };
    let (start, end) = window(day.parse()?);
    for t in &plan.targets {
        let delta = i64::from(t.target_bps) - i64::from(t.current_bps);
        if delta == 0 {
            continue;
        }
        db.db.execute("INSERT OR IGNORE INTO trade_trials(day,symbol,start,end,delta,cost) VALUES(?,?,?,?,?,?)",
            params![day,t.choice.symbol,start.to_string(),end.to_string(),delta,crate::execution::SLIPPAGE])?;
    }
    Ok(())
}

// Unchanged weights cancel. Use one common starting bar and no interest on
// idle cash. A missing leg leaves the entire decision unscored.
fn score_changes(
    db: &Store,
    day: &str,
    quotes: &BTreeMap<String, Quote>,
    entries: &Entries,
) -> Result<()> {
    let mut stmt = db.db.prepare(
        "SELECT rowid,symbol,start,end FROM trade_trials WHERE end<=? AND result IS NULL",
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
        if let Some(&price) = entries.get(&(s.clone(), a))
            && let Some(ret) = quotes.get(&s).and_then(|q| change(q, a, b, price))
        {
            db.db.execute(
                "UPDATE trade_trials SET result=? WHERE rowid=?",
                params![ret, id],
            )?;
        }
    }
    Ok(())
}

fn changes(db: &Store, before: &str) -> Result<Value> {
    Ok(db.db.query_row("WITH days AS (
      SELECT day, SUM(ABS(delta))/10000.0 AS turnover,
        CASE WHEN COUNT(result)=COUNT(*) THEN SUM(delta*result-ABS(delta)*cost)/10000.0 END AS net
        FROM trade_trials WHERE end<? GROUP BY day)
      SELECT COUNT(*),COUNT(net),AVG(net),AVG(net>0),AVG(turnover) FROM days",[before],|r|{
        Ok(json!({"recorded":r.get::<_,i64>(0)?,"scored":r.get::<_,i64>(1)?,
            "mean_net":r.get::<_,Option<f64>>(2)?,"win_rate":r.get::<_,Option<f64>>(3)?,"mean_turnover":r.get::<_,Option<f64>>(4)?}))
    })?)
}

pub fn due(db: &Store, day: &str) -> Result<BTreeSet<String>> {
    let mut stmt=db.db.prepare("SELECT symbol FROM predictions WHERE end BETWEEN date(?1,'-30 days') AND ?1 AND excess IS NULL
    UNION SELECT symbol FROM trade_trials WHERE end BETWEEN date(?1,'-30 days') AND ?1 AND result IS NULL")?;
    Ok(stmt
        .query_map([day], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub type Entries = BTreeMap<(String, NaiveDate), f64>;
pub fn entries(db: &Store, day: &str) -> Result<Entries> {
    let mut stmt=db.db.prepare("SELECT symbol,start FROM predictions WHERE end BETWEEN date(?1,'-30 days') AND ?1 AND excess IS NULL
    UNION SELECT symbol,start FROM trade_trials WHERE end BETWEEN date(?1,'-30 days') AND ?1 AND result IS NULL")?;
    let mut needed = BTreeSet::new();
    for pair in stmt.query_map([day], |r| {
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
    let mark = closing_value(q, start, end)?;
    (open > 0.).then_some(mark / open - 1.)
}

pub(crate) fn closing_value(q: &Quote, start: NaiveDate, end: NaiveDate) -> Option<f64> {
    // Skip ambiguous split windows rather than mixing share units across feeds.
    if q.actions
        .iter()
        .any(|e| e.kind == "splits" && date(e.date) > start && date(e.date) <= end)
    {
        return None;
    }
    let income = q
        .actions
        .iter()
        .filter(|e| e.kind == "dividends" && date(e.date) > start && date(e.date) <= end)
        .try_fold(0., |v, e| {
            Some(v + e.amount.filter(|x| x.is_finite() && *x >= 0.)?)
        })?;
    let close = q
        .bars
        .iter()
        .find(|b| date(b.at) == end && b.volume > 0.)?
        .close;
    (close.is_finite() && close > 0.).then_some(close + income)
}
pub fn score(
    db: &Store,
    day: &str,
    quotes: &BTreeMap<String, Quote>,
    entries: &Entries,
) -> Result<()> {
    score_changes(db, day, quotes, entries)?;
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
/// Give the manager and reviewer the same dated, aggregate track record.
/// Only observations fully matured before the decision day can enter prompts.
pub fn evidence(db: &Store, day: &str) -> Result<Value> {
    let mut stmt=db.db.prepare("SELECT CASE WHEN probability<0.5 THEN 'below 50%' WHEN probability<0.6 THEN '50 to <60%' ELSE '60% or higher' END AS band,
        COUNT(*),COUNT(DISTINCT day),AVG(probability),AVG(excess>0),AVG(excess)*10000,
        AVG((probability-(excess>0))*(probability-(excess>0)))
        FROM predictions WHERE excess IS NOT NULL AND end<? GROUP BY band ORDER BY AVG(probability)")?;
    let bands = stmt
        .query_map([day], |r| {
            Ok(json!({"probability_band":r.get::<_,String>(0)?,
                "forecasts":r.get::<_,i64>(1)?,"decision_days":r.get::<_,i64>(2)?,
                "predicted_pct":(1000.*r.get::<_,f64>(3)?).round()/10.,
                "beat_spy_pct":(1000.*r.get::<_,f64>(4)?).round()/10.,
                "mean_excess_bps":r.get::<_,f64>(5)?.round(),
                "brier":(1000.*r.get::<_,f64>(6)?).round()/1000.
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let trials = changes(db, day)?;
    let paired = crate::paired::scoring::summary(db, day)?;
    if bands.is_empty() && trials["scored"] == 0 && paired.as_array().is_none_or(Vec::is_empty) {
        return Ok(Value::Null);
    }
    Ok(
        json!({"daily_vs_freezing_after_first_close":crate::cadence::scoring::summary(db,day)?,"ended_before":day,"five_session_forecasts":bands,"paired_fill_returns_decimal":paired,
        "rebalances_scored":trials["scored"],"mean_net_change_vs_hold_decimal":trials["mean_net"]}),
    )
}

pub fn summary(db: &Store) -> Result<Value> {
    let trials = changes(db, "9999-12-31")?;
    let cadence = crate::cadence::scoring::summary(db, "9999-12-31")?;
    let paired = crate::paired::scoring::summary(db, "9999-12-31")?;
    Ok(db.db.query_row("SELECT COUNT(*),COUNT(excess),AVG(CASE WHEN target>0 THEN excess END),AVG(CASE WHEN target=0 THEN excess END),
      AVG(CASE WHEN control THEN excess END), AVG((probability-(excess>0))*(probability-(excess>0))) FROM predictions",[],|r|{
        Ok(json!({"cadence":cadence,"changes":trials,"paired":paired,"recorded":r.get::<_,i64>(0)?,"scored":r.get::<_,i64>(1)?,
            "selected":r.get::<_,Option<f64>>(2)?,"skipped":r.get::<_,Option<f64>>(3)?,
            "buzz":r.get::<_,Option<f64>>(4)?,"brier":r.get::<_,Option<f64>>(5)?}))
    })?)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{execution::timestamp, market::Bar};
    #[test]
    fn a_rotation_counts_both_sides_and_never_drops_the_loser() {
        let db = Store::open(":memory:").unwrap();
        let (start, end) = window("2026-12-11".parse().unwrap());
        db.db
            .execute_batch(
                "INSERT INTO trade_trials VALUES
            ('2026-12-11','BUY','2026-12-14','2026-12-18',1000,0.002,NULL),
            ('2026-12-11','SELL','2026-12-14','2026-12-18',-1000,0.002,NULL)",
            )
            .unwrap();
        let bar = |close| Quote {
            bars: vec![Bar {
                at: timestamp(end, 30) as f64,
                close,
                volume: 1.,
                ..Bar::default()
            }],
            ..Quote::default()
        };
        let mut entries = Entries::from([(("BUY".into(), start), 100.)]);
        let quotes = BTreeMap::from([("BUY".into(), bar(105.)), ("SELL".into(), bar(110.))]);
        score(&db, "2026-12-18", &quotes, &entries).unwrap();
        assert_eq!(changes(&db, "9999-12-31").unwrap()["scored"], 0);
        assert_eq!(
            due(&db, "2026-12-18").unwrap(),
            BTreeSet::from(["SELL".into()])
        );
        entries.insert(("SELL".into(), start), 100.);
        score(&db, "2026-12-18", &quotes, &entries).unwrap();
        let measured = summary(&db).unwrap();
        assert_eq!(measured["changes"]["scored"], 1);
        assert!((measured["changes"]["mean_net"].as_f64().unwrap() + 0.0054).abs() < 1e-9);
    }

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
        assert!(evidence(&db, "2026-12-18").unwrap().is_null());
        let past = evidence(&db, "2026-12-21").unwrap();
        let band = &past["five_session_forecasts"][0];
        assert_eq!(band["decision_days"], 1);
        assert_eq!(band["beat_spy_pct"], 100.);
        assert_eq!(band["brier"], 0.25);
        assert!(
            (summary(&db).unwrap()["selected"].as_f64().unwrap() - (120. / 110. - 1.05)).abs()
                < 1e-9
        );
    }
}
