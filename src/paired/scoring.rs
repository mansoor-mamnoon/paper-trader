//! Freeze both sets of fills in the same transaction as execution.
//! Compare each against keeping that day's starting inventory unchanged.
use super::{Control, design};
use crate::{
    calendar,
    execution::{self, Prices, date},
    market::Quote,
    store::{Fill, State, Store},
};
use anyhow::{Result, ensure};
use chrono::NaiveDate;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
struct Trial {
    start: NaiveDate,
    basis: f64,
    targets: BTreeMap<String, u32>,
    desk: Vec<Fill>,
    screen: Vec<Fill>,
    missing_windows: BTreeSet<String>,
}

pub(crate) fn previous(db: &Store, state: &State, today: NaiveDate) -> Result<Option<Control>> {
    let Some((day, body)) = db.reports(1)?.pop() else {
        return Ok(None);
    };
    if day != state.decided_session || day.parse::<NaiveDate>()? >= today {
        return Ok(None);
    }
    Ok(design(state, &serde_json::from_str(&body)?))
}

impl Control {
    pub(crate) fn request(&self, state: &State) -> State {
        // This copy is only a list of symbols to price. It is never executed.
        let mut request = state.clone();
        for (s, o) in &self.orders {
            request
                .pending
                .entry(s.clone())
                .or_insert_with(|| o.clone());
        }
        request
    }

    pub(crate) fn capture(
        self,
        db: &Store,
        initial: &State,
        prices: &Prices,
        at: f64,
        desk: Vec<Fill>,
    ) -> Result<()> {
        let start = calendar::next(self.day);
        ensure!(
            at >= execution::timestamp(start, 50) as f64,
            "comparison before execution"
        );
        let mut missing_windows = BTreeSet::new();
        for (s, o) in initial.pending.iter().chain(&self.orders) {
            if o.side == "BUY" && self.restricted.contains(s) {
                continue;
            }
            if prices
                .get(s)
                .and_then(|w| if o.side == "BUY" { w.buy } else { w.sell })
                .is_none()
            {
                missing_windows.insert(s.clone());
            }
        }
        // Starting positions also determine the dollar budget at both windows.
        for s in initial.positions.keys() {
            if prices
                .get(s)
                .is_none_or(|w| w.sell.is_none() || w.buy.is_none())
            {
                missing_windows.insert(s.clone());
            }
        }
        let (_, screen) = self.simulate(initial, prices, at)?;
        let trial = Trial {
            start,
            basis: self.basis,
            targets: self.targets,
            desk,
            screen,
            missing_windows,
        };
        let day = self.day.to_string();
        db.db.execute(
            "INSERT OR IGNORE INTO paired_trials(day,body) VALUES(?,?)",
            params![day, serde_json::to_string(&trial)?],
        )?;
        for (horizon, end) in [
            (1, start),
            (5, (0..4).fold(start, |d, _| calendar::next(d))),
        ] {
            db.db.execute(
                "INSERT OR IGNORE INTO paired_scores(day,horizon,end) VALUES(?,?,?)",
                params![day, horizon, end.to_string()],
            )?;
        }
        Ok(())
    }
}

fn pending(db: &Store, today: &str) -> Result<Vec<(i64, NaiveDate, Trial)>> {
    let mut stmt = db.db.prepare(
        "SELECT s.rowid,s.end,t.body FROM paired_scores s JOIN paired_trials t USING(day)
        WHERE s.observed IS NULL AND s.end BETWEEN date(?1,'-30 days') AND ?1",
    )?;
    let rows = stmt.query_map([today], |r| {
        Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    })?;
    rows.map(|row| {
        let (id, end, body) = row?;
        Ok((id, end.parse()?, serde_json::from_str(&body)?))
    })
    .collect()
}

pub(crate) fn due(db: &Store, today: &str) -> Result<BTreeSet<String>> {
    let mut symbols = BTreeSet::new();
    for (_, _, trial) in pending(db, today)? {
        if trial.missing_windows.is_empty() {
            symbols.extend(trial.desk.into_iter().chain(trial.screen).map(|f| f.symbol));
        }
    }
    Ok(symbols)
}

pub(crate) fn net(
    fills: &[Fill],
    start: NaiveDate,
    end: NaiveDate,
    quotes: &BTreeMap<String, Quote>,
) -> Option<f64> {
    fills.iter().try_fold(0., |acc, f| {
        let sign = match f.side.as_str() {
            "BUY" => 1.,
            "SELL" => -1.,
            _ => return None,
        };
        if date(f.at) != start || f.quantity <= 0. || f.price <= 0. {
            return None;
        }
        let q = quotes.get(&f.symbol)?;
        let mark = crate::outcomes::closing_value(q, start, end)?;
        Some(acc + sign * f.quantity * (mark - f.price) - f.fee)
    })
}

pub(crate) fn score(db: &Store, today: &str, quotes: &BTreeMap<String, Quote>) -> Result<()> {
    for (id, end, t) in pending(db, today)? {
        if t.missing_windows.is_empty()
            && let Some(desk) = net(&t.desk, t.start, end, quotes)
            && let Some(screen) = net(&t.screen, t.start, end, quotes)
        {
            db.db.execute("UPDATE paired_scores SET observed=?,desk=?,screen=? WHERE rowid=? AND observed IS NULL",
                params![today,desk/t.basis,screen/t.basis,id])?;
        }
    }
    Ok(())
}

pub(crate) fn summary(db: &Store, before: &str) -> Result<Value> {
    let mut stmt=db.db.prepare("WITH dated AS (
        SELECT horizon,CASE WHEN observed<?1 THEN desk END AS agent,
               CASE WHEN observed<?1 THEN screen END AS mechanical
        FROM paired_scores WHERE end<?1)
        SELECT horizon,COUNT(*),COUNT(agent),AVG(agent),AVG(mechanical),AVG(agent-mechanical),AVG(agent>mechanical)
        FROM dated GROUP BY horizon ORDER BY horizon")?;
    let rows=stmt.query_map([before],|r|{
        Ok(json!({"sessions":r.get::<_,i64>(0)?,"recorded":r.get::<_,i64>(1)?,"scored":r.get::<_,i64>(2)?,
            "desk_vs_hold":r.get::<_,Option<f64>>(3)?,"screen_vs_hold":r.get::<_,Option<f64>>(4)?,
            "desk_vs_screen":r.get::<_,Option<f64>>(5)?,"ahead_rate":r.get::<_,Option<f64>>(6)?}))
    })?;
    Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
}

/// Show the individual observations behind the first-close mean. Keep
/// incomplete rows visible. Each signal uses its own original NAV.
pub(crate) fn recent(db: &Store) -> Result<Value> {
    let mut stmt = db.db.prepare(
        "SELECT s.end, s.desk, s.screen, t.body
        FROM paired_scores s JOIN paired_trials t USING(day)
        WHERE s.horizon=1 ORDER BY s.end DESC LIMIT 10",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<f64>>(1)?,
            r.get::<_, Option<f64>>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut results = vec![];
    for row in rows {
        let (end, agent, rule, body) = row?;
        let trial: Trial = serde_json::from_str(&body)?;
        results.push(json!({"close":end,"fills":trial.desk.len(),
            "agent_usd":agent.map(|r| r*trial.basis),
            "rule_usd":rule.map(|r| r*trial.basis)}));
    }
    Ok(Value::Array(results))
}
