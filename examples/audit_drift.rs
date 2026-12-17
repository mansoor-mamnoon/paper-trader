//! Independent audit of the continuous announcement portfolio. Read raw
//! prices directly and solve for paid trading costs by bisection.
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, NaiveDate};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Default)]
struct Bar {
    open: f64,
    close: f64,
    div: f64,
}
type Prices = BTreeMap<NaiveDate, Bar>;

fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn date(t: &Value) -> Result<NaiveDate> {
    Ok(
        DateTime::from_timestamp(t.as_i64().context("timestamp")?, 0)
            .context("date")?
            .date_naive(),
    )
}
fn prices(root: &Path, s: &str) -> Result<Prices> {
    ensure!(
        s.bytes().all(|b| b.is_ascii_uppercase() || b == b'.'),
        "bad ticker"
    );
    let body = read(&root.join(format!("{s}.json")))?;
    let feed = &body["chart"]["result"][0];
    ensure!(
        feed["meta"]["symbol"] == s.replace('.', "-"),
        "bad quote identity"
    );
    let quotes = &feed["indicators"]["quote"][0];
    let mut result = Prices::new();
    for (i, t) in feed["timestamp"]
        .as_array()
        .context("calendar")?
        .iter()
        .enumerate()
    {
        if let (Some(open), Some(close), Some(vol)) = (
            quotes["open"][i].as_f64(),
            quotes["close"][i].as_f64(),
            quotes["volume"][i].as_f64(),
        ) && open > 0.
            && close > 0.
            && vol > 0.
        {
            result.insert(
                date(t)?,
                Bar {
                    open,
                    close,
                    div: 0.,
                },
            );
        }
    }
    if let Some(dividends) = feed["events"]["dividends"].as_object() {
        for d in dividends.values() {
            if let Some(b) = result.get_mut(&date(&d["date"])?) {
                b.div += d["amount"].as_f64().context("dividend")?;
            }
        }
    }
    Ok(result)
}

fn check_event(
    root: &Path,
    cik: u64,
    symbol: &str,
    signal: NaiveDate,
    evidence: &Value,
    spy: &Prices,
    stock: &Prices,
) -> Result<()> {
    let archive = read(&root.join(format!("results/{cik}.json")))?;
    ensure!(archive["cik"] == cik, "wrong issuer");
    let cutoff = signal.to_string();
    let event = archive["events"]
        .as_array()
        .context("missing announcements")?
        .iter()
        .filter(|values| {
            values["filed"]
                .as_str()
                .is_some_and(|day| day < cutoff.as_str())
        })
        .max_by_key(|values| {
            (
                values["reported"].as_str(),
                values["filed"].as_str(),
                values["accession"].as_str(),
            )
        })
        .context("no filing known")?;
    let report: NaiveDate = event["reported"].as_str().context("report")?.parse()?;
    let filed: NaiveDate = event["filed"].as_str().context("filed")?.parse()?;
    ensure!(
        (0..=7).contains(&(filed - report).num_days()) && (signal - report).num_days() <= 100,
        "bad timing"
    );
    let proof = &evidence[symbol][event["accession"].as_str().context("accession")?];
    ensure!(
        proof["event"] == *event && proof["cik"] == cik,
        "unmatched announcement {symbol} {signal}"
    );
    let prior = *spy.range(..report).next_back().context("previous close")?.0;
    let days = spy
        .range(report..=signal)
        .take(2)
        .map(|(day, _)| *day)
        .collect::<Vec<_>>();
    ensure!(
        days.len() == 2 && proof["through"] == days[1].to_string(),
        "incomplete reaction"
    );
    let growth = |values: &Prices| -> Result<f64> {
        let before = values.get(&prior).context("prior")?;
        let first = values.get(&days[0]).context("first")?;
        let second = values.get(&days[1]).context("second")?;
        Ok((first.close + first.div) * (second.close + second.div) / (before.close * first.close))
    };
    let excess = growth(stock)? - growth(spy)?;
    ensure!(
        excess > 0. && (proof["excess"].as_f64().context("reaction")? - excess).abs() < 1e-9,
        "wrong reaction"
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    ensure!(args.len() == 3, "supply price cache and results JSON");
    let root = Path::new(&args[1]);
    let file = read(Path::new(&args[2]))?;
    let panel = &file["panels"][2];
    ensure!(panel["panel"] == "continuous", "expected continuous panel");
    let tape = prices(root, "SPY")?;
    let mut archive = BTreeMap::new();
    for (id, ss) in read(&root.join("results/issuers.json"))?
        .as_object()
        .context("issuers")?
    {
        for s in ss.as_array().context("tickers")? {
            archive.insert(s.as_str().context("symbol")?.to_owned(), id.parse::<u64>()?);
        }
    }
    let roster = fs::read_to_string(root.join("members.csv"))?;
    let mut data = BTreeMap::new();
    let mut n = 0;
    let mut shares = BTreeMap::<String, f64>::new();
    let mut cash = 1.;
    let mut nav = 1.;
    let mut frozen = BTreeMap::<String, f64>::new();
    let mut cash_held = 0.;
    let mut basis = 1.;
    let mut monthly = BTreeMap::new();
    let mut period = None;
    let mut days = 0;
    let mut count = 0;
    for (&day, _) in tape.range("2018-01-01".parse::<NaiveDate>()?..="2026-08-31".parse()?) {
        let signal = *tape.range(..day).next_back().context("signal")?.0;
        let trades = panel["entries"][day.to_string()].as_array();
        ensure!(
            trades.is_some() == (day.month() != signal.month()),
            "wrong trade date {day}"
        );
        if trades.is_some() && days > 0 {
            frozen.clone_from(&shares);
            cash_held = cash;
            basis = nav;
            period = Some(day);
        }
        for (s, q) in &frozen {
            let p: &Prices = &data[s];
            cash_held += q * p.get(&day).context("missing frozen quote")?.div;
        }
        days += 1;
        for (s, q) in &shares {
            let p: &Prices = &data[s];
            cash += q * p.get(&day).context("unpriced holding")?.div;
        }
        if let Some(names) = trades {
            count += 1;
            let mut issuers = BTreeSet::new();
            let mut target = BTreeSet::new();
            let close = signal.to_string();
            let (_, members) = roster
                .lines()
                .skip(1)
                .filter_map(|row| row.split_once(','))
                .filter(|(date, _)| *date <= close.as_str())
                .max_by_key(|(d, _)| *d)
                .context("membership")?;
            for ticker in names {
                let s = ticker.as_str().context("ticker")?;
                ensure!(
                    members.trim_matches('"').split(',').any(|m| m == s),
                    "non-member {s} on {signal}"
                );
                let cik = *archive.get(s).context("unknown issuer")?;
                ensure!(
                    issuers.insert(cik) && target.insert(s.to_owned()),
                    "duplicate issuer"
                );
                if !data.contains_key(s) {
                    data.insert(s.to_owned(), prices(root, s)?);
                }
                check_event(
                    root,
                    cik,
                    s,
                    signal,
                    &panel["selection_evidence"],
                    &tape,
                    &data[s],
                )?;
                n += 1;
            }
            ensure!(target.len() <= 12, "excess slots");
            let both = shares.keys().chain(&target).collect::<BTreeSet<_>>();
            let open = cash
                + shares
                    .iter()
                    .map(|(s, q)| q * data[s][&day].open)
                    .sum::<f64>();
            let mut lo = 0.;
            let mut hi = open;
            for _ in 0..60 {
                let mid = f64::midpoint(lo, hi);
                let turnover = both
                    .iter()
                    .map(|&s| {
                        let now = shares.get(s).copied().unwrap_or_default() * data[s][&day].open;
                        let goal = if target.contains(s) { mid / 12. } else { 0. };
                        (goal - now).abs()
                    })
                    .sum::<f64>();
                if mid + 0.002 * turnover > open {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            cash = lo * (12 - target.len()) as f64 / 12.;
            shares = target
                .into_iter()
                .map(|s| {
                    let q = lo / 12. / data[&s][&day].open;
                    (s, q)
                })
                .collect();
        }
        nav = cash
            + shares
                .iter()
                .map(|(s, q)| q * data[s][&day].close)
                .sum::<f64>();
        if let Some(start) = period {
            let value = cash_held
                + frozen
                    .iter()
                    .map(|(s, q)| q * data[s][&day].close)
                    .sum::<f64>();
            monthly.insert(start, (nav - value) / basis);
        }
    }
    let summary = &panel["monthly_vs_hold"];
    ensure!(
        monthly.len() == 103
            && summary["count"] == monthly.len()
            && summary["wins"] == monthly.values().filter(|&&r| r > 1e-12).count()
            && summary["losses"] == monthly.values().filter(|&&r| r < -1e-12).count(),
        "monthly tally mismatch"
    );
    for (d, delta) in monthly {
        ensure!(
            (summary["by_trade_date"][d.to_string()]
                .as_f64()
                .context("missing effect")?
                - delta)
                .abs()
                < 1e-9,
            "wrong effect {d}"
        );
    }
    let cagr = nav.powf(252. / f64::from(days)) - 1.;
    ensure!(
        count == 104
            && n > 0
            && (cagr - panel["reaction"]["cagr"].as_f64().context("growth")?).abs() < 1e-9,
        "failed NAV audit"
    );
    println!(
        "{count} entries, {n} ticker decisions, {days} sessions, final value {nav:.10}, CAGR {cagr:.10}"
    );
    Ok(())
}
