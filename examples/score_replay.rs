//! Compare archived ballots on one subsequent session with no corporate actions.
//! Reconstruct the booked fills first. Never open either input ledger for writes.
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use paper_trader::{
    calendar,
    desk::{self, Report},
    execution::{self, Prices, Window},
    market,
    store::{Fill, State, Store},
    verify,
};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

#[derive(Deserialize, Serialize)]
struct Tape {
    day: NaiveDate,
    windows: Prices,
    closes: BTreeMap<String, f64>,
}

impl Tape {
    fn fetch(day: NaiveDate, names: &BTreeSet<String>) -> Result<Self> {
        let mut windows = Prices::new();
        let mut closes = BTreeMap::new();
        for s in names {
            let w = execution::window(s, day).with_context(|| format!("missing window for {s}"))?;
            let q = market::history(s).with_context(|| format!("history of {s}"))?;
            ensure!(
                !q.actions.iter().any(|a| execution::date(a.date) == day),
                "unsupported action for {s}"
            );
            let b = q
                .bars
                .iter()
                .find(|b| execution::date(b.at) == day && b.volume > 0.)
                .with_context(|| format!("missing close for {s}"))?;
            windows.insert(s.clone(), w);
            closes.insert(s.clone(), b.close);
        }
        Ok(Self {
            day,
            windows,
            closes,
        })
    }
    fn validate(&self, day: NaiveDate, names: &BTreeSet<String>) -> Result<()> {
        ensure!(self.day == day, "wrong session");
        for s in names {
            let Window { sell, buy, .. } = *self.windows.get(s).context("missing stock")?;
            ensure!(
                [sell, buy, self.closes.get(s).copied()]
                    .iter()
                    .all(|p| p.is_some_and(|v| v.is_finite() && v > 0.)),
                "incomplete tape for {s}"
            );
        }
        Ok(())
    }
    fn value(&self, state: &State) -> f64 {
        state.cash
            + state.dividends.value()
            + state
                .positions
                .iter()
                .map(|(s, p)| p.quantity * self.closes[s])
                .sum::<f64>()
    }
}

fn run(mut state: State, report: &Report, tape: &Tape) -> Result<(State, Vec<Fill>)> {
    verify::check_targets(&state, report)?;
    let scratch = Store::open(":memory:")?;
    scratch.put_report(&report.day, report.at, &serde_json::to_string(report)?)?;
    let at = execution::timestamp(tape.day, 55) as f64;
    ensure!(
        desk::validate_pending(&scratch, &mut state, at)?.is_empty(),
        "invalid order"
    );
    execution::execute(&scratch, &mut state, &tape.windows, at)?;
    ensure!(state.pending.is_empty() && state.cash >= 0.);
    Ok((state, scratch.fills(scratch.fill_count()?)?))
}

fn confirm(actual: &[Fill], expected: &[Fill]) -> Result<()> {
    ensure!(
        actual.len() == expected.len() && !actual.is_empty(),
        "fill count mismatch"
    );
    let mut seen = BTreeSet::new();
    for f in expected {
        ensure!(seen.insert((&f.symbol, &f.side)), "duplicate booked fill");
        ensure!(
            actual
                .iter()
                .filter(|a| a.symbol == f.symbol
                    && a.side == f.side
                    && a.at == f.at
                    && (a.quantity - f.quantity).abs() < 1e-8
                    && (a.price - f.price).abs() < 1e-8
                    && (a.fee - f.fee).abs() < 1e-8)
                .count()
                == 1,
            "unmatched {} fill",
            f.symbol
        );
    }
    Ok(())
}

fn attribute(fills: &[Fill], tape: &Tape) -> Result<(f64, BTreeMap<String, f64>)> {
    let mut attribution = BTreeMap::new();
    let mut traded = 0.;
    for f in fills {
        let sign = match f.side.as_str() {
            "BUY" => 1.,
            "SELL" => -1.,
            _ => anyhow::bail!("unknown side"),
        };
        let w = tape.windows[&f.symbol];
        let price = if sign > 0. {
            w.buy.unwrap()
        } else {
            w.sell.unwrap()
        };
        ensure!(
            execution::date(f.at) == tape.day
                && f.quantity > 0.
                && (price * (1. + sign * execution::SLIPPAGE) - f.price).abs() < 1e-7,
            "{} price mismatch",
            f.symbol
        );
        traded += price * f.quantity;
        *attribution.entry(f.symbol.clone()).or_insert(0.) +=
            sign * f.quantity * (tape.closes[&f.symbol] - f.price) - f.fee;
    }

    Ok((traded, attribution))
}

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    ensure!(
        args.len() >= 4,
        "score_replay SNAPSHOT LEDGER TAPE_OR_fetch BALLOT..."
    );
    let open = |p: &str| Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY);
    let db = open(&args[0])?;
    let ledger = open(&args[1])?;
    let before: State =
        serde_json::from_str(&db.query_row("SELECT body FROM state WHERE id=1", [], |r| {
            r.get::<_, String>(0)
        })?)?;
    let day = &before.decided_session;
    let start = calendar::next(day.parse()?);
    let report: Report = serde_json::from_str(&db.query_row(
        "SELECT body FROM reports WHERE day=?1",
        [day],
        |r| r.get::<_, String>(0),
    )?)?;
    let trial: Value = serde_json::from_str(&ledger.query_row(
        "SELECT body FROM paired_trials WHERE day=?1",
        [day],
        |r| r.get::<_, String>(0),
    )?)?;
    ensure!(trial["start"] == start.to_string() && report.day == *day);
    let booked: Vec<Fill> = serde_json::from_value(trial["desk"].clone())?;
    let screen: Vec<Fill> = serde_json::from_value(trial["screen"].clone())?;
    let control: f64 = ledger.query_row(
        "SELECT screen FROM paired_scores WHERE day=?1 AND horizon=1",
        [day],
        |r| r.get(0),
    )?;
    let (equity, cash): (f64, f64) = ledger.query_row(
        "SELECT equity,cash FROM equity WHERE date(at,'unixepoch')=?1",
        [start.to_string()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut cases = vec![("booked", before.clone(), report.clone())];
    for path in &args[3..] {
        let ballot: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
        ensure!(ballot["day"] == *day, "wrong decision date");
        let mut state = before.clone();
        let mut r = report.clone();
        state.pending = serde_json::from_value(ballot["orders"].clone())?;
        r.research.plan = Some(serde_json::from_value(ballot["plan"].clone())?);
        cases.push((path.as_str(), state, r));
    }
    let names = cases
        .iter()
        .flat_map(|(_, s, _)| s.positions.keys().chain(s.pending.keys()))
        .chain(screen.iter().map(|f| &f.symbol))
        .cloned()
        .collect();
    let tape: Tape = if args[2] == "fetch" {
        Tape::fetch(start, &names)?
    } else {
        serde_json::from_str(&fs::read_to_string(&args[2])?)?
    };
    tape.validate(start, &names)?;
    let hold = tape.value(&before);
    let mut results = vec![];
    for (label, state, r) in cases {
        let (after, fills) = run(state, &r, &tape)?;
        let close = tape.value(&after);
        if label == "booked" {
            confirm(&fills, &booked)?;
            ensure!(
                (equity - close).abs() < 1e-6 && (cash - after.cash).abs() < 1e-6,
                "close mismatch {close} vs {equity}, cash {} vs {cash}",
                after.cash
            );
        }
        let (traded, attribution) = attribute(&fills, &tape)?;
        ensure!(
            (attribution.values().sum::<f64>() - (close - hold)).abs() < 1e-6,
            "trade attribution mismatch"
        );
        results.push(json!({"case":label,"close":close,"cash":after.cash,"fills":fills.len(),"stocks":after.positions.len(),"traded":traded,"slippage":traded*execution::SLIPPAGE,"vs_hold":close-hold,"vs_booked":close-equity,"contribution":attribution}));
    }
    let (traded, attribution) = attribute(&screen, &tape)?;
    let gain = attribution.values().sum::<f64>();
    ensure!(
        (gain - control * trial["basis"].as_f64().context("missing basis")?).abs() < 1e-6,
        "screen mismatch"
    );
    let benchmark = json!({"close":hold+gain,"vs_hold":gain,"traded":traded,"fills":screen.len(),"contribution":attribution});
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"decision":day,"tape":tape,"hold":hold,"screen":benchmark,"results":results})
        )?
    );
    Ok(())
}
