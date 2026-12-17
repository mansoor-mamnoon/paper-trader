//! Frozen monthly selection experiment. No model answers or future returns enter the rank.
pub mod drift;
pub mod quality;
pub mod releases;
use crate::{
    http, market,
    trend::{self, Session},
};
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, NaiveDate};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Duration,
};

const MEMBERS: &str = "https://raw.githubusercontent.com/fja05680/sp500/a2430f2af0c79ddf0748e91de11bdeb1616ab5a7/S%26P%20500%20Historical%20Components%20%26%20Changes%20(Updated).csv";
pub(crate) type Membership = BTreeMap<NaiveDate, BTreeSet<String>>;
type Tape = BTreeMap<String, Vec<Session>>;
fn members(text: &str) -> Result<Membership> {
    let mut all = Membership::new();
    for line in text.lines().skip(1) {
        let (day, symbols) = line.split_once(',').context("invalid membership")?;
        let day: NaiveDate = day.parse()?;
        let names: BTreeSet<_> = symbols
            .trim_matches('"')
            .split(',')
            .map(str::to_owned)
            .collect();
        ensure!(
            names
                .iter()
                .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'.')),
            "invalid historical symbol on {day}"
        );
        all.insert(day, names);
    }
    Ok(all)
}

pub(crate) fn roster(root: &Path, fetch: bool) -> Result<(Membership, BTreeSet<String>)> {
    fs::create_dir_all(root)?;
    let csv = root.join("members.csv");
    if fetch && !csv.exists() {
        fs::write(&csv, http::get(MEMBERS, Duration::from_secs(40))?)?;
    }
    let roster = members(&fs::read_to_string(csv)?)?;
    let start = "2017-12-01".parse::<NaiveDate>()?;
    let end = "2026-08-31".parse::<NaiveDate>()?;
    let mut symbols = BTreeSet::from(["SPY".to_owned()]);
    for (_, names) in roster
        .range(start..=end)
        .chain(roster.range(..start).next_back())
    {
        symbols.extend(names.iter().cloned());
    }
    Ok((roster, symbols))
}

fn prices(
    root: &Path,
    symbols: &BTreeSet<String>,
    fetch: bool,
    end: NaiveDate,
) -> Result<(Tape, Vec<String>)> {
    let mut tape = Tape::new();
    let mut missing = vec![];
    for s in symbols {
        let path = root.join(format!("{s}.json"));
        if fetch && !path.exists() {
            let ticker = s.replace('.', "-");
            let url = format!(
                "https://query1.finance.yahoo.com/v8/finance/chart/{ticker}?interval=1d&range=10y&events=div%2Csplits"
            );
            if let Ok(text) = http::get(&url, Duration::from_secs(20)) {
                fs::write(&path, text)?;
            }
            std::thread::sleep(Duration::from_millis(350));
        }
        let parsed = fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
        if let Some(data) = parsed
            && data["chart"]["result"][0]["meta"]["symbol"] == s.replace('.', "-")
            && let Ok(q) = market::parse_history(&data, end.succ_opt().unwrap())
            && (s == "SPY" || q.is_stock())
        {
            tape.insert(s.clone(), trend::series(&q, end));
        } else {
            missing.push(s.clone());
        }
    }
    ensure!(
        tape.contains_key("SPY") && tape.len() > 300,
        "incomplete source cache"
    );
    Ok((tape, missing))
}

const PANELS: [(&str, &str, &str); 3] = [
    ("development", "2018-01-01", "2022-12-31"),
    ("chronological check", "2023-01-01", "2026-08-31"),
    ("continuous", "2018-01-01", "2026-08-31"),
];

pub fn run(root: &Path, fetch: bool) -> Result<Value> {
    let (roster, symbols) = roster(root, fetch)?;
    let (tape, missing) = prices(root, &symbols, fetch, "2026-08-31".parse()?)?;
    let mut panels = Vec::new();
    for (name, from, to) in PANELS {
        panels.push(panel(&tape, &roster, name, from.parse()?, to.parse()?)?);
    }
    Ok(json!({"roster":MEMBERS,"histories":tape.len()-1,"unavailable":missing,"panels":panels}))
}

#[derive(Clone, Debug, Default)]
struct Book {
    shares: BTreeMap<String, f64>,
    cash: f64,
    peak: f64,
    drawdown: f64,
    turnover: f64,
    losses: usize,
    yearly: BTreeMap<i32, f64>,
}
fn bar(series: &[Session], day: NaiveDate) -> Option<Session> {
    series
        .binary_search_by_key(&day, |b| b.day)
        .ok()
        .map(|i| series[i])
}
impl Book {
    fn start() -> Self {
        Self {
            cash: 1.,
            peak: 1.,
            ..Self::default()
        }
    }
    fn step(
        &mut self,
        tape: &Tape,
        day: NaiveDate,
        picks: Option<&[String]>,
        cost: f64,
        slots: usize,
    ) {
        // A missing quote on a held position is a conservative total loss.
        self.shares.retain(|s, n| {
            if let Some(b) = bar(&tape[s], day) {
                self.cash += *n * b.dividend;
                true
            } else {
                self.losses += 1;
                false
            }
        });
        if let Some(names) = picks {
            let open = self.cash
                + self
                    .shares
                    .iter()
                    .map(|(s, n)| n * bar(&tape[s], day).unwrap().open)
                    .sum::<f64>();
            let mut held: BTreeMap<_, _> = self
                .shares
                .iter()
                .map(|(s, n)| (s.clone(), n * bar(&tape[s], day).unwrap().open))
                .collect();
            let mut buys = vec![];
            for s in names {
                if let Some(b) = bar(&tape[s], day) {
                    buys.push((s, b.open));
                    held.entry(s.clone()).or_default();
                }
            }
            // Solve post-cost NAV so full allocations never borrow to pay slippage.
            let mut net = open;
            for _ in 0..8 {
                let gross: f64 = held
                    .iter()
                    .map(|(s, v)| {
                        let target = if names.contains(s) {
                            net / slots as f64
                        } else {
                            0.
                        };
                        (target - v).abs()
                    })
                    .sum();
                net = open - gross * cost;
            }
            self.turnover += (open - net) / (open * cost);
            self.shares.clear();
            self.cash = net * (1. - buys.len() as f64 / slots as f64);
            for (s, px) in buys {
                self.shares.insert(s.clone(), net / slots as f64 / px);
            }
        }
        let equity = self.cash
            + self
                .shares
                .iter()
                .map(|(s, n)| n * bar(&tape[s], day).unwrap().close)
                .sum::<f64>();
        self.peak = self.peak.max(equity);
        self.drawdown = self.drawdown.max(1. - equity / self.peak);
        self.yearly.insert(day.year(), equity);
    }
    fn benchmark(&mut self, tape: &Tape, next: NaiveDate, first: bool, close: f64) -> Result<()> {
        self.step(tape, next, first.then_some(&["SPY".to_owned()]), 0.002, 1);
        // Cash dividends credited by step are reinvested at that close.
        let dividends = std::mem::take(&mut self.cash);
        *self.shares.get_mut("SPY").context("incomplete benchmark")? += dividends / close;
        Ok(())
    }
    fn stats(&self, years: f64) -> Value {
        let value = *self.yearly.last_key_value().unwrap().1;
        let mut last = 1.;
        let yearly = self
            .yearly
            .iter()
            .map(|(k, v)| {
                let x = v / last - 1.;
                last = *v;
                (*k, x)
            })
            .collect::<BTreeMap<_, _>>();
        json!({"return":value-1.,"cagr":value.powf(1./years)-1.,"drawdown":self.drawdown,"annual_traded":self.turnover/years,"missing_mark_losses":self.losses,"yearly":yearly})
    }
}

/// Resample the same months on both sides. Six consecutive observations
/// retain some short-run dependence. No independence claim for rolling windows.
fn sensitivity(months: &[(f64, f64)], years: f64) -> Value {
    let mut previous = (1., 1.);
    let logs = months
        .iter()
        .map(|&(a, b)| {
            let pair = ((a / previous.0).ln(), (b / previous.1).ln());
            previous = (a, b);
            pair
        })
        .collect::<Vec<_>>();
    let wins = logs
        .windows(12)
        .filter(|window| window.iter().map(|(a, b)| a - b).sum::<f64>() > 0.)
        .count();
    let mut seed = 0x31c9_eee1_5540_46a7u64;
    let n = logs.len();
    let mut samples = Vec::with_capacity(5000);
    for _ in 0..5000 {
        let (mut screen, mut index) = (0., 0.);
        for offset in (0..n).step_by(6) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let start = (seed % n as u64) as usize;
            for i in 0..6.min(n - offset) {
                let (x, y) = logs[(start + i) % n];
                screen += x;
                index += y;
            }
        }
        samples.push((screen / years).exp() - (index / years).exp());
    }
    samples.sort_by(f64::total_cmp);
    json!({"rolling_12m_wins":wins,"rolling_12m_count":n.saturating_sub(11),
        "resampled_cagr_difference":[samples[125],samples[4874]]})
}

fn panel(
    tape: &Tape,
    roster: &Membership,
    name: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Value> {
    let spy = &tape["SPY"];
    let mut books: [Book; 7] = std::array::from_fn(|_| Book::start());
    let (mut decisions, mut available, mut universe, mut funded) = (0, 0, 0, 0);
    let mut months = BTreeMap::new();
    let mut days = 0;
    for pair in spy
        .windows(2)
        .filter(|p| p[1].day >= from && p[1].day <= to)
    {
        let (d, next) = (pair[0].day, pair[1].day);
        let rebalance = d.month() != next.month();
        let mut picks = vec![];
        let mut buffered = vec![];
        let mut jump = vec![];
        if rebalance {
            let names = roster
                .range(..=d)
                .next_back()
                .context("no prior membership")?
                .1;
            let observations: BTreeMap<_, _> = names
                .iter()
                .filter_map(|s| Some((s.clone(), trend::observe(tape.get(s)?, spy, d)?)))
                .collect();
            ensure!(
                observations.len() > 250,
                "insufficient price coverage on {d}"
            );
            universe += names.len();
            available += observations.len();
            decisions += 1;
            picks = trend::leaders(&observations, 12);
            buffered = trend::with_buffer(&observations, 12, |s| books[4].shares.contains_key(s));
            funded += picks.len();
            jump = observations.keys().cloned().collect();
            jump.sort_by(|a, b| {
                observations[b]
                    .signal
                    .day_return
                    .total_cmp(&observations[a].signal.day_return)
            });
            jump.truncate(12);
        }
        books[0].step(tape, next, rebalance.then_some(&picks), 0.002, 12);
        books[1].step(tape, next, rebalance.then_some(&picks), 0.005, 12);
        books[2].step(tape, next, rebalance.then_some(&jump), 0.002, 12);
        books[3].step(
            tape,
            next,
            (days == 0).then_some(&["SPY".to_owned()]),
            0.002,
            1,
        );
        books[4].step(tape, next, rebalance.then_some(&buffered), 0.002, 12);
        books[5].step(tape, next, rebalance.then_some(&buffered), 0.005, 12);
        books[6].benchmark(tape, next, days == 0, pair[1].close)?;
        months.insert(
            (next.year(), next.month()),
            (books[4].yearly[&next.year()], books[6].yearly[&next.year()]),
        );
        days += 1;
    }
    ensure!(days > 0 && decisions > 0, "missing period");
    let years = f64::from(days) / 252.;
    Ok(
        json!({"panel":name,"from":from,"to":to,"sessions":days,"decisions":decisions,
        "coverage":available as f64/universe as f64,"mean_names":funded as f64/f64::from(decisions),
        "spy_reinvested":books[6].stats(years),
        "buffer_vs_reinvested":sensitivity(&months.into_values().collect::<Vec<_>>(),years),
        "trend":books[0].stats(years),"stress":books[1].stats(years),"jump":books[2].stats(years),"spy":books[3].stats(years),"buffer":books[4].stats(years),"buffer_stress":books[5].stats(years)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_paths_have_no_measured_advantage() {
        let pairs = (1..=24)
            .map(|i| (f64::from(i), f64::from(i)))
            .collect::<Vec<_>>();
        let result = sensitivity(&pairs, 2.);
        assert_eq!(result["rolling_12m_count"], 13);
        assert_eq!(result["rolling_12m_wins"], 0);
        assert_eq!(result["resampled_cagr_difference"], json!([0., 0.]));
    }

    #[test]
    fn next_open_costs_and_ex_date_cash() {
        let a: NaiveDate = "2026-01-05".parse().unwrap();
        let b = a.succ_opt().unwrap();
        let tape = Tape::from([(
            "A".into(),
            vec![
                Session {
                    day: a,
                    open: 1.,
                    close: 1.,
                    dividend: 1.,
                },
                Session {
                    day: b,
                    open: 1.,
                    close: 1.,
                    dividend: 0.1,
                },
            ],
        )]);
        let mut book = Book::start();
        book.step(&tape, a, Some(&["A".into()]), 0.002, 1);
        assert!(book.cash.abs() < 1e-8);
        assert!((book.shares["A"] - 1. / 1.002).abs() < 1e-8);
        book.step(&tape, b, Some(&[]), 0.002, 1);
        assert!((book.cash - 1.098 / 1.002).abs() < 1e-8);
    }
}
