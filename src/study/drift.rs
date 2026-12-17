//! Post-results reaction hypothesis. See docs/RESULTS-DRIFT.md.
//! Stocks are chosen with the data at the signal close, never with next-open availability.
use super::{
    Book, Membership, Tape,
    releases::{Archive, Event},
};
use crate::trend::{self, Observation, Session};
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::Arc,
};

const SLOTS: usize = 12;
type Filings = BTreeMap<String, Arc<Archive>>;

fn read(root: &Path) -> Result<(Filings, Vec<u64>)> {
    let dir = root.join("results");
    let mapping: BTreeMap<u64, Vec<String>> =
        serde_json::from_slice(&fs::read(dir.join("issuers.json"))?)?;
    let mut data = BTreeMap::new();
    let mut missing = vec![];
    for (cik, symbols) in mapping {
        let file = dir.join(format!("{cik}.json"));
        if !file.try_exists()? {
            missing.push(cik);
            continue;
        }
        let archive: Archive = serde_json::from_slice(&fs::read(file)?)?;
        ensure!(
            cik > 0 && archive.cik == cik,
            "incorrect results archive for {cik}"
        );
        let archive = Arc::new(archive);
        for symbol in symbols {
            ensure!(
                data.insert(symbol, Arc::clone(&archive)).is_none(),
                "conflicting issuer IDs"
            );
        }
    }
    ensure!(data.len() >= 300, "incomplete results archive");
    Ok((data, missing))
}

#[derive(Debug, Serialize)]
struct Reaction {
    cik: u64,
    event: Event,
    through: NaiveDate,
    excess: f64,
}

fn reaction(
    stock: &[Session],
    spy: &[Session],
    archive: &Archive,
    day: NaiveDate,
) -> Option<Reaction> {
    let event = archive
        .events
        .iter()
        .filter(|e| e.filed < day && e.reported <= e.filed)
        .max_by_key(|e| (e.reported, e.filed))?;
    if (day - event.reported).num_days() > 100 || (event.filed - event.reported).num_days() > 7 {
        return None;
    }
    let start = spy.partition_point(|b| b.day < event.reported);
    let window = spy.get(start.checked_sub(1)?..=start + 1)?;
    let through = window[2].day;
    if through > day {
        return None;
    }
    let offset = stock.binary_search_by_key(&window[0].day, |b| b.day).ok()?;
    let bars = stock.get(offset..offset + 3)?;
    if window.iter().zip(bars).any(|(a, b)| a.day != b.day) {
        return None;
    }
    let total = |bars: &[Session]| {
        bars.windows(2)
            .map(|w| (w[1].close + w[1].dividend) / w[0].close)
            .product::<f64>()
    };
    let excess = total(bars) - total(window);
    excess.is_finite().then(|| Reaction {
        cik: archive.cik,
        event: event.clone(),
        through,
        excess,
    })
}

struct Snapshot {
    signals: BTreeMap<String, Observation>,
    events: BTreeMap<String, Reaction>,
    order: Vec<String>,
    price: Vec<String>,
    members: usize,
}

impl Snapshot {
    fn new(tape: &Tape, roster: &Membership, filings: &Filings, day: NaiveDate) -> Result<Self> {
        let names = roster
            .range(..=day)
            .next_back()
            .context("missing membership")?
            .1;
        let spy = &tape["SPY"];
        let mut signals = BTreeMap::new();
        let mut events = BTreeMap::new();
        let mut order = vec![];
        let mut seen = BTreeSet::new();
        for s in names {
            let Some(stock) = tape.get(s) else { continue };
            let Some(obs) = trend::observe(stock, spy, day) else {
                continue;
            };
            let change = obs.signal.day_return;
            signals.insert(s.clone(), obs);
            let Some(archive) = filings.get(s) else {
                continue;
            };
            let Some(row) = reaction(stock, spy, archive, day) else {
                continue;
            };
            if row.excess > 0. && change > -0.08 && change < trend::GAP && seen.insert(row.cik) {
                order.push(s.clone());
            }
            events.insert(s.clone(), row);
        }
        ensure!(
            signals.len() > 250 && events.len() >= 100,
            "insufficient data on {day}: {} price histories and {} reactions",
            signals.len(),
            events.len()
        );
        let mut price = order.clone();
        price.sort_by(|a, b| signals[b].signal.score.total_cmp(&signals[a].signal.score));
        order.sort_by(|a, b| events[b].excess.total_cmp(&events[a].excess));
        Ok(Self {
            signals,
            events,
            order,
            price,
            members: names.len(),
        })
    }

    fn select(&self, book: &Book, price: bool, retain: bool, skip: Option<u64>) -> Vec<String> {
        let ranked = if price { &self.price } else { &self.order };
        let refs = ranked
            .iter()
            .filter(|s| Some(self.events[*s].cik) != skip)
            .map(|s| (s, &self.signals[s]))
            .collect();
        trend::select(&self.signals, refs, SLOTS, |s| {
            retain && book.shares.contains_key(s)
        })
    }
}

type Schedule = BTreeMap<NaiveDate, Snapshot>;
const KEYS: [&str; 7] = [
    "reaction",
    "stress",
    "unbuffered",
    "matched_price",
    "hold",
    "price",
    "spy",
];

pub fn run(root: &Path) -> Result<Value> {
    let (files, gaps) = read(root)?;
    let (roster, symbols) = super::roster(root, false)?;
    let last = "2026-12-11".parse()?;
    let (tape, missing) = super::prices(root, &symbols, false, last)?;
    let spy = &tape["SPY"];
    ensure!(
        spy.last().is_some_and(|b| b.day == last),
        "incomplete calendar"
    );
    let mut schedule = Schedule::new();
    for p in spy
        .windows(2)
        .filter(|p| p[1].day.year() >= 2018 && p[0].day.month() != p[1].day.month())
    {
        schedule.insert(p[1].day, Snapshot::new(&tape, &roster, &files, p[0].day)?);
    }
    ensure!(schedule.len() == 108, "missing decision months");
    let mut panels = vec![];
    for (name, from, to) in super::PANELS {
        panels.push(panel(&tape, &schedule, name, from.parse()?, to.parse()?)?);
    }
    let extended = panel(&tape, &schedule, "extension", "2018-01-01".parse()?, last)?;
    let mut extension = json!({"start_close":"2026-08-31","end_close":last});
    for key in KEYS {
        let nav = |v: &Value| {
            v[key]["return"]
                .as_f64()
                .map(|r| 1. + r)
                .context("missing return")
        };
        extension[key] = json!(nav(&extended)? / nav(&panels[2])? - 1.);
    }
    let mut unique = BTreeMap::new();
    for archive in files.values() {
        unique.insert(archive.cik, archive.events.len());
    }
    Ok(
        json!({"panels":panels,"extension":extension,"price_histories":tape.len()-1,
        "missing_prices":missing.len(),"issuers":unique.len(),"missing_issuers":gaps,
        "events":unique.values().sum::<usize>()}),
    )
}

#[derive(Default)]
struct MonthlyHold {
    current: Option<(NaiveDate, f64, Book)>,
    effects: BTreeMap<NaiveDate, f64>,
}

impl MonthlyHold {
    fn begin(&mut self, day: NaiveDate, actual: &Book) -> Result<()> {
        if let Some((_, &nav)) = actual.yearly.last_key_value() {
            ensure!(nav > 0., "cannot compare insolvent positions");
            self.current = Some((day, nav, actual.clone()));
        }
        Ok(())
    }

    fn mark(&mut self, tape: &Tape, day: NaiveDate, actual: &Book) {
        if let Some((start, basis, prior)) = &mut self.current {
            prior.step(tape, day, None, 0.002, SLOTS);
            self.effects.insert(
                *start,
                (actual.yearly[&day.year()] - prior.yearly[&day.year()]) / *basis,
            );
        }
    }

    fn summary(&self) -> Value {
        let count = self.effects.len();
        json!({"count":count,
            "wins":self.effects.values().filter(|&&r|r>1e-12).count(),
            "losses":self.effects.values().filter(|&&r|r< -1e-12).count(),
            "mean":(count>0).then(|| self.effects.values().sum::<f64>()/count as f64),
            "by_trade_date":self.effects})
    }
}

fn panel(
    tape: &Tape,
    schedule: &Schedule,
    name: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Value> {
    let mut books: [Book; 7] = std::array::from_fn(|_| Book::start());
    let mut months = BTreeMap::new();
    let mut hold = MonthlyHold::default();
    let mut entries = BTreeMap::new();
    let mut audit = BTreeMap::new();
    let mut selected = BTreeMap::new();
    let (mut days, mut universe, mut observed, mut reactions, mut eligible, mut funded) =
        (0, 0, 0, 0, 0, 0);
    for b in tape["SPY"].iter().filter(|b| b.day >= from && b.day <= to) {
        let day = b.day;
        let mut trades: [Option<Vec<String>>; 6] = std::array::from_fn(|_| None);
        if let Some(s) = schedule.get(&day) {
            universe += s.members;
            observed += s.signals.len();
            reactions += s.events.len();
            eligible += s.order.len();
            hold.begin(day, &books[0])?;
            let picks = s.select(&books[0], false, true, None);
            funded += picks.len();
            if name == "continuous" {
                for stock in &picks {
                    let reaction = &s.events[stock];
                    selected.entry(reaction.cik).or_insert(stock.clone());
                    audit
                        .entry(stock.clone())
                        .or_insert_with(BTreeMap::new)
                        .insert(reaction.event.accession.clone(), reaction);
                }
            }
            trades[0] = Some(picks.clone());
            trades[1] = Some(picks.clone());
            trades[2] = Some(s.select(&books[2], false, false, None));
            trades[3] = Some(s.select(&books[3], true, true, None));
            if days == 0 {
                trades[4] = Some(picks.clone());
            }
            trades[5] = Some(trend::with_buffer(&s.signals, SLOTS, |sym| {
                books[5].shares.contains_key(sym)
            }));
            entries.insert(day, picks);
        }
        ensure!(
            days != 0 || trades[0].is_some(),
            "panel does not start on a trade date"
        );
        for (i, picks) in trades.iter().enumerate() {
            books[i].step(
                tape,
                day,
                picks.as_deref(),
                if i == 1 { 0.005 } else { 0.002 },
                SLOTS,
            );
        }
        hold.mark(tape, day, &books[0]);
        books[6].benchmark(tape, day, days == 0, b.close)?;
        months.insert(
            (day.year(), day.month()),
            (books[0].yearly[&day.year()], books[6].yearly[&day.year()]),
        );
        days += 1;
    }
    ensure!(days > 0 && !entries.is_empty(), "empty panel");
    let years = f64::from(days) / 252.;
    let mut result = json!({"panel":name,"from":from,"to":to,"members":universe,"aligned":observed,
        "reactions":reactions,"eligible":eligible,"months":entries.len(),"mean_slots":funded as f64/entries.len() as f64,
        "vs_spy":super::sensitivity(&months.into_values().collect::<Vec<_>>(),years)});
    for (key, book) in KEYS.into_iter().zip(books) {
        result[key] = book.stats(years);
    }
    if name == "continuous" {
        let omit = selected.into_iter().collect::<Vec<_>>();
        let reruns = crate::parallel::map(&omit, 4, |(id, sym)| {
            let mut book = Book::start();
            for b in tape["SPY"].iter().filter(|b| b.day >= from && b.day <= to) {
                let picks = schedule
                    .get(&b.day)
                    .map(|s| s.select(&book, false, true, Some(*id)));
                book.step(tape, b.day, picks.as_deref(), 0.002, SLOTS);
            }
            (sym.clone(), book.stats(years)["cagr"].clone())
        });
        result["excluding_each_issuer_cagr"] =
            json!(reruns.into_iter().collect::<BTreeMap<_, _>>());
        result["selection_evidence"] = json!(audit);
    }
    result["monthly_vs_hold"] = hold.summary();
    result["entries"] = json!(entries);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn day(n: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, n).unwrap()
    }
    fn event(n: u32, f: u32) -> Event {
        Event {
            filed: day(f),
            reported: day(n),
            accession: String::new(),
        }
    }
    fn series() -> Vec<Session> {
        [10, 11, 14, 15, 16, 17, 18]
            .into_iter()
            .map(|d| Session {
                day: day(d),
                open: 100.,
                close: 100.,
                dividend: 0.,
            })
            .collect()
    }
    #[test]
    fn monthly_comparison_keeps_dividends_skips_entry_and_resets_to_actual_positions() {
        let mut a = series();
        a[2].dividend = 2.;
        a[3].close = 125.;
        let tape = Tape::from([("A".into(), a), ("B".into(), series())]);
        let mut actual = Book::start();
        let mut hold = MonthlyHold::default();
        hold.begin(day(10), &actual).unwrap();
        actual.step(&tape, day(10), Some(&["A".into()]), 0.002, 1);
        hold.mark(&tape, day(10), &actual);
        assert_eq!(hold.summary()["count"], 0);
        hold.begin(day(11), &actual).unwrap();
        actual.step(&tape, day(11), Some(&["B".into()]), 0.002, 1);
        hold.mark(&tape, day(11), &actual);
        for d in [day(14), day(15)] {
            actual.step(&tape, d, None, 0.002, 1);
            hold.mark(&tape, d, &actual);
        }
        let loss = hold.effects[&day(11)];
        assert!((loss - (0.998 / 1.002 - 1.27)).abs() < 1e-10);
        hold.begin(day(16), &actual).unwrap();
        actual.step(&tape, day(16), None, 0.002, 1);
        hold.mark(&tape, day(16), &actual);
        assert_eq!(hold.summary()["count"], 2);
        assert_eq!(hold.summary()["losses"], 1);
        assert_eq!(hold.effects[&day(16)], 0.);
    }

    #[test]
    fn wait_for_completed_reaction_and_exclude_same_day_or_future_filings() {
        let mut prices = series();
        let mut spy = series();
        spy[3].dividend = 1.;
        prices[2].dividend = 2.;
        prices[3].close = 110.;
        prices[4].close = 9.;
        let mut archive = Archive {
            cik: 7,
            events: BTreeSet::from([event(12, 14), event(15, 16)]),
        };
        assert!(reaction(&prices, &spy, &archive, day(14)).is_none());
        let hit = reaction(&prices, &spy, &archive, day(15)).unwrap();
        assert_eq!(hit.through, day(15));
        assert!((hit.excess - 0.112).abs() < 1e-10);
        assert_eq!(
            reaction(&prices, &spy, &archive, day(16)).unwrap().event,
            event(12, 14)
        );
        assert!(reaction(&prices, &spy, &archive, day(17)).unwrap().excess < 0.);
        archive.events.insert(event(16, 16));
        assert!(reaction(&prices, &spy, &archive, day(16)).unwrap().excess > 0.);
        prices.remove(3);
        assert!(reaction(&prices, &spy, &archive, day(17)).is_none());
    }
    #[test]
    fn delayed_disclosure_and_stale_events_are_unavailable() {
        let series = series();
        let mut a = Archive {
            cik: 1,
            events: BTreeSet::from([event(9, 17)]),
        };
        assert!(reaction(&series, &series, &a, day(18)).is_none());
        a.events.insert(event(14, 14));
        assert!(reaction(&series, &series, &a, day(18) + chrono::Days::new(100)).is_none());
    }
}
