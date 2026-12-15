//! Profitability, growth, scale and lagged price ranks. All factors use
//! information available at the prior close, before the simulated trade.
use super::{Book, Membership, Tape};
use crate::{
    fundamentals::{Financials, History},
    trend::{self, Observation},
};
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, NaiveDate};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

fn factors(f: &Financials, o: &Observation) -> Option<[f64; 4]> {
    if !f.profitable() || o.signal.day_return >= trend::GAP || o.signal.day_return <= -0.08 {
        return None;
    }
    let growth = f
        .newer_quarter
        .as_ref()
        .and_then(|q| q.revenue_growth_yoy_pct)
        .or(f.revenue_growth_pct)?;
    let row = [
        f.net_income_usd / f.revenue_usd,
        f.operating_cash_usd / f.revenue_usd,
        growth,
        o.signal.score,
    ];
    (growth > 0. && row.iter().all(|v| v.is_finite())).then_some(row)
}

/// Double the midrank to keep tied scores exact. Symbols break only final ties.
fn ranks(rows: &BTreeMap<String, [f64; 4]>, columns: std::ops::Range<usize>) -> Vec<String> {
    let mut totals: BTreeMap<_, usize> = rows.keys().map(|s| (s, 0)).collect();
    let mut order: Vec<_> = rows.iter().collect();
    for col in columns {
        order.sort_by(|(_, a), (_, b)| a[col].total_cmp(&b[col]));
        let mut start = 0;
        while start < order.len() {
            let mut end = start + 1;
            while end < order.len() && order[start].1[col] == order[end].1[col] {
                end += 1;
            }
            for (symbol, _) in &order[start..end] {
                *totals.get_mut(symbol).unwrap() += start + end - 1;
            }
            start = end;
        }
    }
    let mut names: Vec<_> = rows.keys().cloned().collect();
    names.sort_by_key(|s| std::cmp::Reverse(totals[s]));
    names
}

type Reports = BTreeMap<String, BTreeMap<NaiveDate, History>>;

#[derive(Copy, Clone, Eq, PartialEq)]
enum Trial {
    Quality,
    Persistence,
    Cash,
    Sales,
}

pub fn run(root: &Path) -> Result<Value> {
    experiment(root, Trial::Quality)
}

pub fn persistence(root: &Path) -> Result<Value> {
    experiment(root, Trial::Persistence)
}

pub fn cash_leaders(root: &Path, sales_control: bool) -> Result<Value> {
    experiment(
        root,
        if sales_control {
            Trial::Sales
        } else {
            Trial::Cash
        },
    )
}

impl Trial {
    fn strategies(self) -> Vec<&'static str> {
        let mut books = vec![
            "quarterly",
            "stress",
            "monthly",
            "shift_one",
            "shift_two",
            "filtered_price",
            "price_only",
        ];
        match self {
            Self::Quality => (),
            Self::Persistence => books.extend([
                "matched_quality",
                "growth_and_price",
                "unrestricted_quality",
            ]),
            Self::Cash => books.extend(["matched_quality", "sales_size"]),
            Self::Sales => books.extend(["matched_quality", "cash_size"]),
        }
        books
    }

    fn primary(self) -> std::ops::Range<usize> {
        match self {
            Self::Quality => 0..4,
            Self::Persistence => 0..3,
            Self::Cash => 0..1,
            Self::Sales => 1..2,
        }
    }

    fn inputs(self, history: &History, v: [f64; 4]) -> Option<[f64; 4]> {
        let f = &history.latest;
        Some(match self {
            Self::Quality => v,
            Self::Persistence => {
                let [sales, income, cash] = history.growth_floor?;
                [sales, income, cash, v[3]]
            }
            // Cash and sales trials differ only in their primary ranking column.
            Self::Cash | Self::Sales => [
                f.net_income_usd.min(f.operating_cash_usd),
                f.revenue_usd,
                0.,
                v[3],
            ],
        })
    }
}

fn experiment(root: &Path, trial: Trial) -> Result<Value> {
    let (roster, symbols) = super::roster(root, false)?;
    let last: NaiveDate = "2026-12-11".parse()?;
    let (tape, missing) = super::prices(root, &symbols, false, last)?;
    ensure!(
        tape["SPY"].last().is_some_and(|b| b.day == last),
        "missing end of continuation"
    );
    let dates: Vec<_> = tape["SPY"]
        .windows(2)
        .filter(|p| p[0].day.month() != p[1].day.month() && p[1].day.year() >= 2018)
        .map(|p| p[0].day)
        .collect();
    ensure!(
        dates.len() == 108,
        "incomplete 2018 through December 2026 calendar"
    );
    let inputs = tape
        .keys()
        .filter(|s| s.as_str() != "SPY" && root.join("sec").join(format!("{s}.json")).is_file())
        .collect::<Vec<_>>();
    ensure!(inputs.len() > 200, "incomplete issuer archive");
    let rows = crate::parallel::map(&inputs, 4, |s| -> Result<_> {
        let v: Value =
            serde_json::from_slice(&fs::read(root.join("sec").join(format!("{s}.json")))?)?;
        let cik = v["cik"].as_u64().context("missing CIK")?;
        let mut reports = BTreeMap::new();
        for &date in &dates {
            if roster
                .range(..=date)
                .next_back()
                .is_some_and(|(_, names)| names.contains(*s))
                && let Ok(f) = crate::fundamentals::checked_history(&v, cik, date)
            {
                reports.insert(date, f);
            }
        }
        Ok(((*s).clone(), reports))
    });
    let reports: Reports = rows.into_iter().collect::<Result<_>>()?;
    let mut panels = vec![];
    for (name, start, end) in super::PANELS {
        panels.push(panel(
            &tape,
            &roster,
            &reports,
            name,
            start.parse()?,
            end.parse()?,
            trial,
        )?);
    }
    let extended = panel(
        &tape,
        &roster,
        &reports,
        "continuation",
        "2018-01-01".parse()?,
        last,
        trial,
    )?;
    let base = panels.last().context("missing continuous book")?;
    let mut extension = json!({"start_close":"2026-08-31","end_close":last});
    for key in trial.strategies().into_iter().chain(["spy"]) {
        let end = extended[key]["return"]
            .as_f64()
            .context("missing extension")?;
        let before = base[key]["return"].as_f64().context("missing original")?;
        extension[key] = json!((1. + end) / (1. + before) - 1.);
    }
    let absent = tape
        .keys()
        .filter(|s| s.as_str() != "SPY" && !reports.contains_key(*s))
        .collect::<Vec<_>>();
    Ok(
        json!({"histories":tape.len()-1,"missing_prices":missing.len(),"issuer_files":reports.len(),
        "missing_issuer":absent,"panels":panels,"extension":extension}),
    )
}

fn rebalance(index: usize, month: u32, first: bool) -> bool {
    first
        || match index {
            2 => true,
            3 => month % 3 == 2,
            4 => month.is_multiple_of(3),
            _ => month % 3 == 1,
        }
}

type Snapshot = (BTreeMap<String, Observation>, BTreeMap<String, [f64; 4]>);

/// Rebuild both the ranks and the path of incumbent holdings. Subtracting just
/// the omitted name's P&L would leave an uninvested slot and stale selections.
fn exclusions(
    tape: &Tape,
    schedule: &BTreeMap<NaiveDate, Snapshot>,
    selections: &BTreeMap<NaiveDate, Vec<String>>,
    from: NaiveDate,
    to: NaiveDate,
    years: f64,
    trial: Trial,
) -> Value {
    let symbols = selections
        .values()
        .flatten()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let results = crate::parallel::map(&symbols, 4, |omit| {
        let mut book = Book::start();
        for b in tape["SPY"].iter().filter(|b| b.day >= from && b.day <= to) {
            let orders = schedule.get(&b.day).map(|(observations, rows)| {
                let mut reduced = rows.clone();
                reduced.remove(*omit);
                let order = ranks(&reduced, trial.primary());
                let refs = order.iter().map(|s| (s, &observations[s])).collect();
                trend::select(observations, refs, 12, |s| book.shares.contains_key(s))
            });
            book.step(tape, b.day, orders.as_deref(), 0.002, 12);
        }
        ((*omit).clone(), book.stats(years)["cagr"].clone())
    });
    json!(results.into_iter().collect::<BTreeMap<_, _>>())
}

fn panel(
    tape: &Tape,
    roster: &Membership,
    reports: &Reports,
    name: &str,
    from: NaiveDate,
    to: NaiveDate,
    trial: Trial,
) -> Result<Value> {
    let spy = &tape["SPY"];
    let mut index = Book::start();
    let names_of_books = trial.strategies();
    let mut books: Vec<_> = names_of_books.iter().map(|_| Book::start()).collect();
    let mut histories = 0;
    let mut quarterly_comparisons = BTreeMap::new();
    let mut months = BTreeMap::new();
    let (mut days, mut universe, mut covered, mut qualified, mut decisions) = (0, 0, 0, 0, 0);
    let mut picks_log = BTreeMap::new();
    let mut schedule = BTreeMap::new();
    for pair in spy
        .windows(2)
        .filter(|p| p[1].day >= from && p[1].day <= to)
    {
        let (day, next) = (pair[0].day, pair[1].day);
        let mut trades = vec![None; books.len()];
        if day.month() != next.month() {
            let names = &roster
                .range(..=day)
                .next_back()
                .context("missing membership")?
                .1;
            let observations: BTreeMap<_, _> = names
                .iter()
                .filter_map(|s| Some((s.clone(), trend::observe(tape.get(s)?, spy, day)?)))
                .collect();
            ensure!(
                observations.len() > 250,
                "insufficient matched prices on {day}"
            );
            let mut included = std::collections::BTreeSet::new();
            let before = covered;
            let mut rows = BTreeMap::new();
            let mut quality = BTreeMap::new();
            let mut matched = BTreeMap::new();
            universe += names.len();
            decisions += 1;
            for (s, o) in &observations {
                if let Some(history) = reports.get(s).and_then(|m| m.get(&day)) {
                    let f = &history.latest;
                    histories += usize::from(history.growth_floor.is_some());
                    ensure!(
                        f.filed < day && f.newer_quarter.as_ref().is_none_or(|q| q.filed < day),
                        "post-cutoff filing for {s}"
                    );
                    covered += 1;
                    if let Some(v) = factors(f, o)
                        && included.insert(f.cik)
                    {
                        if trial == Trial::Persistence {
                            quality.insert(s.clone(), v);
                        }
                        if let Some(inputs) = trial.inputs(history, v) {
                            rows.insert(s.clone(), inputs);
                            if trial != Trial::Quality {
                                matched.insert(s.clone(), v);
                            }
                        }
                    }
                }
            }
            ensure!(
                covered - before >= 100,
                "insufficient dated issuer coverage on {day}"
            );
            qualified += rows.len();
            let ranking = ranks(&rows, trial.primary());
            let prices = ranks(&rows, 3..4);
            let previous = ranks(&quality, 0..4);
            let comparable = ranks(&matched, 0..4);
            let comparison = match trial {
                Trial::Persistence => ranks(&rows, 0..4),
                Trial::Cash => ranks(&rows, Trial::Sales.primary()),
                Trial::Sales => ranks(&rows, Trial::Cash.primary()),
                Trial::Quality => vec![],
            };
            for (i, book) in books.iter().enumerate() {
                if !rebalance(i, next.month(), days == 0) {
                    continue;
                }
                let held = |s: &str| book.shares.contains_key(s);
                let picks = if i == 6 {
                    trend::with_buffer(&observations, 12, held)
                } else {
                    let order = match names_of_books[i] {
                        "filtered_price" => &prices,
                        "matched_quality" => &comparable,
                        "growth_and_price" | "sales_size" | "cash_size" => &comparison,
                        "unrestricted_quality" => &previous,
                        _ => &ranking,
                    };
                    let refs = order.iter().map(|s| (s, &observations[s])).collect();
                    trend::select(&observations, refs, 12, held)
                };
                if i == 0 {
                    picks_log.insert(next, picks.clone());
                }
                if name == "continuous" && i >= 7 {
                    quarterly_comparisons
                        .entry(names_of_books[i])
                        .or_insert_with(BTreeMap::new)
                        .insert(next, picks.clone());
                }
                trades[i] = Some(picks);
            }
            if name == "continuous" && trades[0].is_some() {
                schedule.insert(next, (observations, rows));
            }
        }
        for (i, book) in books.iter_mut().enumerate() {
            book.step(
                tape,
                next,
                trades[i].as_deref(),
                if i == 1 { 0.005 } else { 0.002 },
                12,
            );
        }
        index.benchmark(tape, next, days == 0, pair[1].close)?;
        months.insert(
            (next.year(), next.month()),
            (books[0].yearly[&next.year()], index.yearly[&next.year()]),
        );
        days += 1;
    }
    ensure!(decisions > 0 && covered > 0, "missing study inputs");
    let years = f64::from(days) / 252.;
    let mut result = json!({"panel":name,"from":from,"to":to,"membership_months":universe,"paired_months":covered,
        "eligible_months":qualified,"months":decisions,"quarterly_entries":picks_log,
        "spy":index.stats(years),"quarterly_vs_spy":super::sensitivity(&months.into_values().collect::<Vec<_>>(),years)});
    if !schedule.is_empty() {
        result["excluding_each_stock_cagr"] =
            exclusions(tape, &schedule, &picks_log, from, to, years, trial);
    }
    if trial == Trial::Persistence {
        result["matched_history_months"] = json!(histories);
    }
    if !quarterly_comparisons.is_empty() {
        result["comparison_entries"] = json!(quarterly_comparisons);
    }
    for (key, book) in names_of_books.iter().zip(books) {
        result[*key] = book.stats(years);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn newer_contraction_overrides_last_annual_growth() {
        use crate::fundamentals::Quarter;
        let mut f = Financials {
            used_tax_inclusive_revenue: false,
            cik: 1,
            period: "2025-12-31".parse().unwrap(),
            filed: "2026-02-20".parse().unwrap(),
            revenue_usd: 100.,
            net_income_usd: 10.,
            operating_cash_usd: 20.,
            revenue_growth_pct: Some(12.),
            newer_quarter: Some(Quarter {
                used_tax_inclusive_revenue: false,
                period: "2026-03-31".parse().unwrap(),
                filed: "2026-05-01".parse().unwrap(),
                revenue_usd: 20.,
                net_income_usd: 2.,
                revenue_growth_yoy_pct: Some(-3.),
                prior_year_net_income_usd: Some(2.),
            }),
        };
        let mut o = Observation {
            signal: trend::Signal {
                score: 2.,
                day_return: 0.01,
                volatility: 0.2,
                above_200: 0.1,
                excess_12_1: 0.1,
                excess_6_1: 0.2,
            },
            returns: vec![],
        };
        assert!(factors(&f, &o).is_none());
        f.newer_quarter.as_mut().unwrap().revenue_growth_yoy_pct = None;
        assert_eq!(factors(&f, &o).unwrap(), [0.1, 0.2, 12., 2.]);
        o.signal.day_return = -0.08;
        assert!(factors(&f, &o).is_none());
        o.signal.day_return = 0.05;
        assert!(factors(&f, &o).is_none());
        o.signal.day_return = 0.;
        f.operating_cash_usd = 0.;
        assert!(factors(&f, &o).is_none());
    }

    #[test]
    fn cash_rank_ignores_price_and_limits_credit_to_the_weaker_dollar_measure() {
        let rows = [
            ("HIGH_PROFIT", 80., 10., 10.),
            ("CASH", 15., 40., 15.),
            ("BOTH", 20., 20., 20.),
        ]
        .into_iter()
        .map(|(s, profit, cash, expected)| {
            let history = History {
                latest: Financials {
                    cik: 1,
                    period: "2024-12-31".parse().unwrap(),
                    filed: "2025-02-01".parse().unwrap(),
                    net_income_usd: profit,
                    operating_cash_usd: cash,
                    revenue_usd: 100. + profit,
                    revenue_growth_pct: Some(3.),
                    newer_quarter: None,
                    used_tax_inclusive_revenue: false,
                },
                growth_floor: None,
            };
            let v = Trial::Cash.inputs(&history, [0., 0., 3., profit]).unwrap();
            assert_eq!(v[0], expected);
            assert!(Trial::Persistence.inputs(&history, v).is_none());
            (s.to_string(), v)
        })
        .collect();
        assert_eq!(
            ranks(&rows, Trial::Cash.primary()),
            ["BOTH", "CASH", "HIGH_PROFIT"]
        );
        assert_eq!(
            ranks(&rows, Trial::Sales.primary()),
            ["HIGH_PROFIT", "BOTH", "CASH"]
        );
    }

    #[test]
    fn each_calendar_has_an_initial_position_and_distinct_review_dates() {
        let months = |i| {
            (1..=12)
                .filter(|m| rebalance(i, *m, *m == 1))
                .collect::<Vec<_>>()
        };
        assert_eq!(months(0), [1, 4, 7, 10]);
        assert_eq!(months(3), [1, 2, 5, 8, 11]);
        assert_eq!(months(4), [1, 3, 6, 9, 12]);
        assert_eq!(months(2).len(), 12);
        assert_eq!(months(5), months(0));
        assert_eq!(months(6), months(0));
    }
    #[test]
    fn ties_dont_get_an_alphabetical_bonus_in_every_factor() {
        let rows = BTreeMap::from([
            ("AAA".into(), [1., 1., 1., 0.]),
            ("BBB".into(), [1., 1., 1., 5.]),
            ("CCC".into(), [2., 2., 2., -1.]),
        ]);
        assert_eq!(ranks(&rows, 0..4), ["CCC", "BBB", "AAA"]);
        assert_eq!(ranks(&rows, 3..4), ["BBB", "AAA", "CCC"]);
        assert_eq!(
            ranks(&rows, Trial::Persistence.primary()),
            ["CCC", "AAA", "BBB"]
        );
    }
}
