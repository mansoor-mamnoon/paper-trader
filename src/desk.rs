//! One trading day, start to finish.
//!
//! 1. Process earlier orders in execution windows and mark the book.
//! 2. Screen: rank every eligible stock by buzz.
//! 3. Scouts write each sector's newsbook entry.
//! 4. The strategist picks the sectors to trade.
//! 5. The classifier labels the headlines of every holding and candidate.
//! 6. The analyst makes a case for each stock and the skeptic attacks it.
//! 7. Forecast each company, allocate the entire portfolio and verify exposure.
//! 8. Persist orders, forecasts, debate and the decision checkpoint together.

mod screener;

use crate::agents::{self, Book, Card, Facts, Focus, Holding, Memory};
use crate::broker;
use crate::buzz::{self, Attention, Buzz, SourceNote};
use crate::config::{
    CLASSIFY_BATCH, FOCUS_CANDIDATES, HEADLINE_DAYS, HEADLINES_PER_STOCK, MANAGER_MEMORY,
    MAX_FOCUS, MIN_DOLLAR_VOLUME, MIN_PRICE, NEWSBOOK_MEMORY, PRESCREEN, SCOUT_HEADLINES,
    SCOUT_NAMES, TRADE_MEMORY, WILDCARDS,
};
use crate::llm::{Brain, map_questions};
use crate::market::{self, Listing, Quote};
use crate::metrics::{self, Lap, Metrics};
use crate::models::Agent;
use crate::news::{self, Headline};
use crate::paired::scoring;
use crate::sectors::{self, SECTORS};
use crate::sentiment::Reader;
use crate::store::{self, ENGINE, Entry, Order, SectorNote, State, Store};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Where the day's data comes from. The live feed is the internet; tests use a fixture.
pub trait Feed {
    /// A replay on an isolated, already settled copy must never fill or mark again.
    fn settled_replay(&self) -> bool {
        false
    }
    fn dividend_payment(&self, _claim: &crate::dividends::Claim) -> Option<chrono::NaiveDate> {
        None
    }
    fn wall_clock(&self) -> Option<f64> {
        None
    }
    fn whole_book(&self) -> bool {
        true
    }
    fn statements(&self, _symbols: &[String], _day: &str) -> crate::fundamentals::CompanyFiles {
        crate::fundamentals::CompanyFiles::default()
    }
    fn scoring_entries(&self, _store: &Store, _day: &str) -> Result<crate::outcomes::Entries> {
        Ok(crate::outcomes::Entries::new())
    }
    fn windows(&self, _state: &State) -> crate::execution::Prices {
        crate::execution::Prices::new()
    }
    fn cash_mergers(
        &self,
        _state: &State,
        _quotes: &BTreeMap<String, Quote>,
        _day: &str,
        _at: f64,
    ) -> crate::cash_mergers::Discovery {
        crate::cash_mergers::Discovery::default()
    }
    fn listings(&self) -> Result<Vec<Listing>>;
    fn funds(&self) -> BTreeSet<String>;
    fn attention(&self) -> (BTreeMap<String, Attention>, Vec<SourceNote>);
    fn histories(
        &self,
        symbols: &BTreeSet<String>,
    ) -> (BTreeMap<String, Quote>, BTreeMap<String, String>);
    fn ticker_news(&self, symbols: &BTreeSet<String>) -> BTreeMap<String, Vec<Headline>>;
    fn topic_news(&self, query: &str) -> (Vec<Headline>, &'static str);
}

/// The public, free data sources.
#[derive(Clone, Copy, Debug)]
pub struct Live;

impl Feed for Live {
    fn dividend_payment(&self, claim: &crate::dividends::Claim) -> Option<chrono::NaiveDate> {
        crate::dividends::nasdaq(claim)
    }
    fn wall_clock(&self) -> Option<f64> {
        Some(store::now())
    }
    fn statements(&self, symbols: &[String], day: &str) -> crate::fundamentals::CompanyFiles {
        crate::fundamentals::research(symbols, day.parse().expect("session date"))
    }
    fn scoring_entries(&self, store: &Store, day: &str) -> Result<crate::outcomes::Entries> {
        crate::outcomes::entries(store, day)
    }
    fn windows(&self, state: &State) -> crate::execution::Prices {
        crate::execution::fetch(state)
    }
    fn cash_mergers(
        &self,
        state: &State,
        quotes: &BTreeMap<String, Quote>,
        day: &str,
        at: f64,
    ) -> crate::cash_mergers::Discovery {
        crate::cash_mergers::discover(state, quotes, day, at)
    }
    fn listings(&self) -> Result<Vec<Listing>> {
        market::listings()
    }
    fn funds(&self) -> BTreeSet<String> {
        market::fund_symbols()
    }
    fn attention(&self) -> (BTreeMap<String, Attention>, Vec<SourceNote>) {
        buzz::gather()
    }
    fn histories(
        &self,
        symbols: &BTreeSet<String>,
    ) -> (BTreeMap<String, Quote>, BTreeMap<String, String>) {
        market::histories(symbols)
    }
    fn ticker_news(&self, symbols: &BTreeSet<String>) -> BTreeMap<String, Vec<Headline>> {
        news::for_tickers(symbols)
    }
    fn topic_news(&self, query: &str) -> (Vec<Headline>, &'static str) {
        news::for_topic(query)
    }
}

/// How the day narrowed the market down.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Funnel {
    pub listed: usize,
    pub eligible: usize,
    pub screened: usize,
    pub candidates: usize,
    pub headlines: usize,
    /// Fresh headlines FinBERT scored across the whole screen.
    #[serde(default)]
    pub headlines_read: usize,
    pub calls: usize,
    pub failed_calls: usize,
    pub minutes: f64,
}

/// Everything the desk did in one day, for the dashboard and the archive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub research: crate::committee::Research,
    pub day: String,
    pub at: f64,
    /// Agent name to the model that played it.
    pub models: BTreeMap<String, String>,
    pub funnel: Funnel,
    /// Date of backup membership. Same-day means freshly matched exchange directories.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listing_source_day: Option<chrono::NaiveDate>,
    pub sources: Vec<SourceNote>,
    /// Sector id to how its stocks traded.
    pub tapes: BTreeMap<String, String>,
    pub newsbook: Vec<SectorNote>,
    pub focus: Focus,
    /// Holdings first, then candidates.
    pub cards: Vec<Card>,
    /// KEEP, SELL, BUY and `TOP_UP` lines.
    pub decisions: Vec<Entry>,
    /// Independent factual checks of proposed sales.
    pub exit_checks: BTreeMap<String, agents::ExitCheck>,
    /// The manager's note to itself.
    pub note: String,
    /// The most-buzzed stocks of the day, whatever their sector.
    pub buzz: Vec<Buzz>,
    pub problems: Vec<String>,
    /// How long everything took and what it cost, for the ops page.
    pub metrics: Metrics,
}

fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        f64::midpoint(values[mid - 1], values[mid])
    }
}

/// How a sector's stocks traded, in one line.
pub fn tape(members: &[&Listing]) -> String {
    if members.is_empty() {
        return "no eligible stocks".into();
    }
    let mut changes: Vec<f64> = members.iter().map(|l| l.change).collect();
    let up = changes.iter().filter(|c| **c > 0.0).count();
    let mut leaders: Vec<&&Listing> = members.iter().collect();
    leaders.sort_by(|a, b| b.change.total_cmp(&a.change));
    let top: Vec<String> = leaders
        .iter()
        .take(3)
        .map(|l| format!("{} {:+.1}%", l.symbol, l.change))
        .collect();
    format!(
        "{} stocks, median move {:+.1}%, {}% rose. Biggest gainers: {}",
        members.len(),
        median(&mut changes),
        up * 100 / members.len(),
        top.join(", ")
    )
}

/// Sector direction is only known for the bar-verified sample, not the entire screener.
fn session_tape(
    members: &[&Listing],
    quotes: &BTreeMap<String, Quote>,
    session: Option<f64>,
) -> String {
    let Some(session) = session else {
        return "No session-verified tape; screener snapshot is undated".into();
    };
    let verified: Vec<Listing> = members
        .iter()
        .filter_map(|listing| {
            let quote = quotes.get(&listing.symbol)?;
            let last = quote.last()?;
            let change = quote.change(1)?;
            if last.at != session {
                return None;
            }
            let mut listing = (*listing).clone();
            listing.price = last.close;
            listing.change = change;
            listing.volume = last.volume;
            Some(listing)
        })
        .collect();
    if verified.is_empty() {
        return "No session-verified stocks in this sector; do not infer today's breadth from the undated screener".into();
    }
    let date = chrono::DateTime::from_timestamp(session as i64, 0)
        .map_or_else(|| "unknown".into(), |at| at.format("%Y-%m-%d").to_string());
    format!(
        "Verified {date} bars for {} of {} eligible stocks (partial sample, not whole-sector breadth): {}",
        verified.len(),
        members.len(),
        tape(&verified.iter().collect::<Vec<_>>())
    )
}

fn buzz_line(item: &Buzz) -> String {
    let session = item
        .session_at
        .and_then(|at| chrono::DateTime::from_timestamp(at as i64, 0))
        .map_or_else(
            || "undated screener snapshot, session not verified".into(),
            |at| format!("daily bar {}", at.format("%Y-%m-%d")),
        );
    let mut line = format!(
        "{} ({}): {:+.1}% ({session})",
        item.listing.symbol,
        item.listing.company(),
        item.listing.change
    );
    if let Some(ratio) = item.relative_volume {
        line.push_str(&format!(", volume {ratio:.1}x normal"));
    }
    if item.attention.reddit > 0 {
        line.push_str(&format!(
            ", Reddit mentions {} (day before {})",
            item.attention.reddit, item.attention.reddit_before
        ));
    }
    if !item.attention.trending.is_empty() {
        line.push_str(&format!(
            ", trending on {}",
            item.attention.trending.join(" and ")
        ));
    }
    line
}

pub(crate) fn facts(
    listing: Option<&Listing>,
    quote: Option<&Quote>,
    attention: Option<&Attention>,
    score: f64,
    overnight: Option<crate::overnight::Observation>,
) -> Facts {
    let seen = attention.cloned().unwrap_or_default();
    Facts {
        overnight,
        session_dates: quote
            .into_iter()
            .flat_map(|q| q.bars.iter().rev().take(8))
            .map(|b| market::day_of(b.at))
            .collect(),
        price: quote
            .and_then(Quote::last)
            .map(|b| b.close)
            .or(listing.map(|l| l.price))
            .unwrap_or(0.0),
        market_cap: listing.map_or(0.0, |l| l.market_cap),
        change_1d: quote
            .and_then(|q| q.change(1))
            .or(listing.map(|l| l.change))
            .unwrap_or(0.0),
        change_5d: quote.and_then(|q| q.change(5)),
        change_20d: quote.and_then(|q| q.change(20)),
        relative_volume: quote.and_then(Quote::relative_volume),
        below_high: quote.and_then(Quote::below_high),
        reddit: seen.reddit,
        reddit_before: seen.reddit_before,
        trending: seen.trending,
        buzz: score,
    }
}

fn memory(store: &Store, day: &str, at: f64) -> Result<Memory> {
    let decisions = store
        .journal_since(&store::days_before(day, 7))?
        .into_iter()
        .filter(|e| e.day.as_str() < day && matches!(e.kind.as_str(), "KEEP" | "SELL" | "BUY"))
        .take(15)
        .collect();
    let trades = store
        .trades(TRADE_MEMORY)?
        .iter()
        .map(|t| {
            format!(
                "{} ({}): {:+.1}% over {} days. Sold because: {}",
                t.symbol,
                if t.catalyst.is_empty() {
                    "no catalyst recorded"
                } else {
                    &t.catalyst
                },
                t.return_pct,
                ((t.closed_at - t.opened_at) / 86400.0).round().max(0.0),
                t.exit_reason
            )
        })
        .collect();
    let record = store
        .catalyst_record()?
        .iter()
        .map(|(label, count, average)| {
            format!("{label}: {count} closed trades, average {average:+.1}%")
        })
        .collect();
    Ok(Memory {
        notes: store.journal_kind("NOTE", day, MANAGER_MEMORY)?,
        decisions,
        trades,
        record,
        reviews: store.order_reviews(at, None)?,
    })
}

/// Recover the actual citation from the last buy decision before the position opened.
/// Keeping it separate prevents a busy news feed from erasing the entry thesis.
fn entry_evidence(store: &Store, symbol: &str, opened_at: f64) -> Result<Option<store::Tagged>> {
    for (_, body) in store.reports(crate::config::REPORT_DAYS as usize)? {
        let report: Report = serde_json::from_str(&body)?;
        if report.at > opened_at
            || !report
                .decisions
                .iter()
                .any(|d| d.symbol == symbol && d.kind == "BUY")
        {
            continue;
        }
        let Some(card) = report.cards.iter().find(|c| c.symbol == symbol) else {
            continue;
        };
        return Ok(card.case.as_ref().and_then(|case| {
            card.headlines
                .iter()
                .find(|h| h.title == case.evidence)
                .cloned()
        }));
    }
    Ok(None)
}

/// Take the account over from the desk this one replaced: its queued orders came from rules
/// that no longer exist, so they are cancelled and the manager decides afresh.
fn take_over(store: &Store, state: &mut State, at: f64) -> Result<()> {
    if state.engine == ENGINE {
        return Ok(());
    }
    if !state.pending.is_empty() {
        let symbols: Vec<&str> = state.pending.keys().map(String::as_str).collect();
        store.event(
            at,
            "takeover",
            &format!(
                "The model desk took the account over and cancelled the previous desk's queued orders: {}",
                symbols.join(", ")
            ),
        )?;
        state.pending.clear();
    }
    store.drop_legacy_tables()?;
    state.engine = ENGINE.into();
    Ok(())
}

/// Review old pending exits without settling or fetching new data. Only signal-time
/// evidence is used. Checked exits are idempotent; unsupported exits are cancelled.
/// Call inside a transaction, then save state and any new model calls.
pub fn audit_pending_exits(
    store: &Store,
    brain: Option<&dyn Brain>,
    state: &mut State,
    at: f64,
) -> Result<BTreeMap<String, agents::ExitCheck>> {
    let mut checks = BTreeMap::new();
    let orders: Vec<_> = state
        .pending
        .iter()
        .filter(|(_, o)| o.side == "SELL" && !o.exit_checked)
        .map(|(s, o)| (s.clone(), o.clone()))
        .collect();
    if orders.is_empty() {
        return Ok(checks);
    }
    let reports: Vec<Report> = store
        .reports(crate::config::REPORT_DAYS as usize)?
        .into_iter()
        .map(|(_, body)| serde_json::from_str(&body))
        .collect::<std::result::Result<_, _>>()?;
    for (symbol, order) in orders {
        let reviewed = (|| -> Result<agents::ExitCheck> {
            let brain =
                brain.ok_or_else(|| anyhow::anyhow!("No model available for exit fact check"))?;
            let report = reports
                .iter()
                .find(|r| (r.at - order.at).abs() < 1e-6)
                .ok_or_else(|| anyhow::anyhow!("No original decision report"))?;
            let mut card = report
                .cards
                .iter()
                .find(|c| c.symbol == symbol && c.holding.is_some())
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("No original holding dossier"))?;
            let position = state
                .positions
                .get(&symbol)
                .ok_or_else(|| anyhow::anyhow!("Position no longer held"))?;
            if let Some(holding) = card.holding.as_mut() {
                holding.entry_evidence = entry_evidence(store, &symbol, position.opened_at)?;
                holding.reviews = store.order_reviews(order.at, Some(&symbol))?;
            }
            card.sector_tape = report.tapes.get(&card.sector).cloned().unwrap_or_default();
            // Recover material news omitted by the old newest-eight selection. Bound
            // publication AND first-seen time to the original report, never to today.
            let recovered = store.research_headlines(
                &symbol,
                &store::days_before(&report.day, HEADLINE_DAYS),
                64,
            )?;
            for h in recovered {
                if h.published <= report.at
                    && h.day <= report.day
                    && h.buzz >= 2
                    && !card.headlines.iter().any(|old| old.id == h.id)
                {
                    card.headlines.push(h);
                }
            }
            agents::audit_exit(
                brain,
                &card,
                report.newsbook.iter().find(|n| n.sector == card.sector),
                &report.day,
                &order.reason,
            )
        })();
        let check = reviewed.unwrap_or_else(|error| agents::ExitCheck {
            proposed: order.reason.clone(),
            reason: format!("Exit check unavailable; retained holding: {error}"),
            ..agents::ExitCheck::default()
        });
        if check.approved {
            if let Some(order) = state.pending.get_mut(&symbol) {
                order.exit_checked = true;
                order.reason.clone_from(&check.reason);
            }
            store.event(
                at,
                "exit_review",
                &format!(
                    "Confirmed pending sell of {symbol} after factual review: {}",
                    check.reason
                ),
            )?;
        } else {
            state.pending.remove(&symbol);
            store.event(
                at,
                "cancelled",
                &format!(
                    "Cancelled pending sell of {symbol} after factual review: {}",
                    check.reason
                ),
            )?;
        }
        checks.insert(symbol, check);
    }
    Ok(checks)
}

/// Recheck persisted buys before settlement, including orders written by older code.
/// Uses only the report from the signal time; never consults subsequent news or prices.
/// Call inside the same transaction as saving state or settlement.
pub fn validate_pending(store: &Store, state: &mut State, at: f64) -> Result<Vec<String>> {
    let reports: Vec<Report> = store
        .reports(crate::config::REPORT_DAYS as usize)?
        .into_iter()
        .map(|(_, body)| serde_json::from_str(&body))
        .collect::<std::result::Result<_, _>>()?;
    let mut cancelled = Vec::new();
    for (symbol, order) in &state.pending {
        if order.side != "BUY" {
            continue;
        }
        let supported = reports
            .iter()
            .find(|r| (r.at - order.at).abs() < 1e-6)
            .is_some_and(|r| {
                if order.target_bps.is_some() {
                    crate::committee::supported(r, symbol, order)
                } else {
                    r.cards
                        .iter()
                        .find(|c| c.symbol == *symbol)
                        .is_some_and(agents::purchase_eligible)
                }
            });
        if !supported {
            store.event(at, "cancelled", &format!(
                "Cancelled pending buy of {symbol}: signal-time report has no completed, unbroken bullish case; original decision retained"
            ))?;
            cancelled.push(symbol.clone());
        }
    }
    for symbol in &cancelled {
        state.pending.remove(symbol);
    }
    Ok(cancelled)
}

/// Run one day. With no `brain` the books are still settled, but nothing is decided: every
/// trading decision belongs to a model.
pub fn run(
    store: &Store,
    brain: Option<&dyn Brain>,
    feed: &dyn Feed,
    at: f64,
    minutes: f64,
) -> Result<Report> {
    run_with(store, brain, None, feed, at, minutes)
}

/// Fetch and store the headlines of `symbols`, and have FinBERT read the ones it has not
/// read yet. Returns each symbol's tone scores for headlines first seen today or yesterday.
fn read_news(
    store: &Store,
    feed: &dyn Feed,
    reader: Option<&dyn Reader>,
    symbols: &BTreeSet<String>,
    day: &str,
    at: f64,
    problems: &mut Vec<String>,
) -> Result<BTreeMap<String, Vec<f64>>> {
    let since = store::days_before(day, HEADLINE_DAYS);
    let fetched = feed.ticker_news(symbols);
    let mut unread = Vec::new();
    for symbol in symbols {
        let items = news::clean(
            fetched.get(symbol).cloned().unwrap_or_default(),
            at,
            HEADLINE_DAYS,
            HEADLINES_PER_STOCK,
        );
        store.remember_headlines(day, symbol, &items)?;
        unread.extend(
            store
                .headlines(symbol, &since, HEADLINES_PER_STOCK)?
                .into_iter()
                .filter(|h| h.tone.is_empty()),
        );
    }
    let mut tones = BTreeMap::new();
    let Some(reader) = reader else {
        return Ok(tones);
    };
    let titles: Vec<String> = unread.iter().map(|h| h.title.clone()).collect();
    match reader.read(&titles) {
        Ok(read) => {
            for (headline, tone) in unread.iter().zip(read) {
                store.tone_headline(headline.id, &tone.label, tone.score)?;
            }
        }
        Err(error) => problems.push(format!("FinBERT could not read the headlines: {error}")),
    }
    let fresh = store::days_before(day, 1);
    for symbol in symbols {
        let scores: Vec<f64> = store
            .headlines(symbol, &fresh, HEADLINES_PER_STOCK)?
            .iter()
            .filter(|h| !h.tone.is_empty())
            .map(|h| h.tone_score)
            .collect();
        tones.insert(symbol.clone(), scores);
    }
    Ok(tones)
}

/// [`run`] with FinBERT reading the headlines when `reader` is given.
pub fn run_with(
    store: &Store,
    brain: Option<&dyn Brain>,
    reader: Option<&dyn Reader>,
    feed: &dyn Feed,
    at: f64,
    minutes: f64,
) -> Result<Report> {
    run_with_snapshot(store, brain, reader, feed, at, minutes, None)
}

pub fn run_with_snapshot(
    store: &Store,
    brain: Option<&dyn Brain>,
    reader: Option<&dyn Reader>,
    feed: &dyn Feed,
    at: f64,
    minutes: f64,
    snapshot: Option<&crate::overnight::Snapshot>,
) -> Result<Report> {
    let started = Instant::now();
    let session = chrono::DateTime::from_timestamp(at as i64, 0).unwrap_or_default();
    let day = market::day_of(market::last_settled(session).timestamp() as f64);
    let mut report = Report {
        day: day.clone(),
        at,
        ..Report::default()
    };
    let mut state = store.load()?;

    // 1. The market, the attention and the books.
    let stage = Lap::start("market data and buzz screen");
    let first_step = report.metrics.stages.len();
    let lap = Lap::quiet("data: stock screener");
    let measure = feed.wall_clock().is_some() && feed.whole_book();
    let mut cached = BTreeMap::new();
    let listings = match feed.listings() {
        Ok(rows) => rows,
        Err(err) if measure => screener::recover(store, feed, &mut report, &mut cached, &err)
            .map_err(|e| {
                anyhow::anyhow!("Nasdaq stock screener failed ({err}). Backup failed ({e})")
            })?,
        Err(err) => return Err(err),
    };
    report.metrics.stages.push(lap.end());
    let lap = Lap::quiet("data: fund directory");
    let funds = feed.funds();
    report.metrics.stages.push(lap.end());
    let by_symbol: BTreeMap<&str, &Listing> =
        listings.iter().map(|l| (l.symbol.as_str(), l)).collect();
    let eligible: Vec<Listing> = listings
        .iter()
        .filter(|l| market::ineligible(l, &funds).is_none())
        .cloned()
        .collect();
    let lap = Lap::quiet("data: buzz sources");
    let (attention, sources) = feed.attention();
    report.metrics.stages.push(lap.end());
    report.sources = sources;
    let all_scored = buzz::score_all(&eligible, &attention);
    let mut ranked: Vec<Buzz> = all_scored.iter().take(PRESCREEN).cloned().collect();
    let mut wanted: BTreeSet<String> = ranked.iter().map(|b| b.listing.symbol.clone()).collect();
    // Broad, liquid sector coverage plus a rotating fifth of the remaining
    // universe. Daily screen membership is saved even when a bar is missing.
    if feed.wall_clock().is_some() && feed.whole_book() {
        let bucket = day
            .parse::<chrono::NaiveDate>()?
            .signed_duration_since("2000-01-01".parse()?)
            .num_days()
            .rem_euclid(5);
        for sector in &SECTORS {
            let mut group: Vec<_> = eligible
                .iter()
                .filter(|l| sectors::sector_of(l).id == sector.id)
                .collect();
            group.sort_by(|a, b| b.market_cap.total_cmp(&a.market_cap));
            for (i, l) in group.into_iter().enumerate() {
                if i < 20 || i % 5 == bucket as usize {
                    wanted.insert(l.symbol.clone());
                }
            }
        }
    }
    wanted.extend(state.positions.keys().cloned());
    wanted.extend(state.pending.keys().cloned());
    wanted.extend(crate::outcomes::due(store, &day)?);
    wanted.insert("SPY".into());
    let lap = Lap::quiet("data: daily bars");
    // The late focus and sector lookups must obey the same cutoff as the
    // initial batch, including if research crosses into a new session.
    let cutoff: chrono::NaiveDate = day.parse()?;
    let fetch_prices = |symbols: &BTreeSet<String>| {
        let missing = symbols
            .iter()
            .filter(|s| !cached.contains_key(*s))
            .cloned()
            .collect();
        let (mut prices, errors) = feed.histories(&missing);
        // Preserve the same rotating research subset even on backup days.
        prices.extend(
            symbols
                .iter()
                .filter_map(|s| Some((s.clone(), cached.get(s)?.clone()))),
        );
        if measure {
            for q in prices.values_mut() {
                q.bars.retain(|b| crate::execution::date(b.at) <= cutoff);
                q.actions
                    .retain(|a| a.date <= at && crate::execution::date(a.date) <= cutoff);
            }
        }
        (prices, errors)
    };
    let (mut quotes, quote_errors) = fetch_prices(&wanted);
    report.metrics.stages.push(lap.end());
    if measure {
        anyhow::ensure!(
            quotes
                .get("SPY")
                .and_then(Quote::last)
                .is_some_and(|b| market::day_of(b.at) == day),
            "stale SPY close"
        );
    }
    if feed.settled_replay() {
        anyhow::ensure!(
            state.last_at == at && state.pending.is_empty() && state.decided_session < day,
            "expected a settled checkpoint before the decision"
        );
    } else {
        let discovery = feed.cash_mergers(&state, &quotes, &day, at);
        for symbol in state.positions.keys() {
            if let Some(error) = quote_errors.get(symbol)
                && !discovery
                    .mergers
                    .iter()
                    .any(|merger| &merger.symbol == symbol)
            {
                report
                    .problems
                    .push(format!("No prices for holding {symbol}: {error}"));
            }
        }
        report.problems.extend(discovery.problems);
        let lap = Lap::quiet("books: settle and fill orders");
        let fills_before = store.fill_count()?;
        let control = if measure {
            scoring::previous(store, &state, cutoff)?
        } else {
            None
        };
        let requests = control.as_ref().map(|c| c.request(&state));
        let windows = feed.windows(requests.as_ref().unwrap_or(&state));
        // Diagnostic symbols must never expand the live research universe.
        let mut extra = scoring::due(store, &day)?;
        if measure {
            extra.extend(crate::cadence::scoring::due(store, cutoff)?);
            extra.extend(state.dividends.recent());
        }
        if let Some(requests) = &requests {
            extra.extend(requests.pending.keys().cloned());
        }
        extra.retain(|s| !wanted.contains(s));
        let extra_quotes = if extra.is_empty() {
            BTreeMap::new()
        } else {
            fetch_prices(&extra).0
        };
        quotes.extend(extra_quotes);
        let dividends = measure.then(|| {
            crate::dividends::Book::prepare(&state, cutoff, &quotes, |claim| {
                feed.dividend_payment(claim)
            })
        });
        let score_prices = feed.scoring_entries(store, &day)?;
        let settlement = store.begin_settlement(&state)?;
        if measure {
            crate::forward::anchor(store, &state)?;
            state.dividends.start_daily();
            crate::outcomes::freeze_previous(store, &day)?;
        }
        crate::outcomes::score(store, &day, &quotes, &score_prices)?;
        take_over(store, &mut state, at)?;
        audit_pending_exits(store, brain, &mut state, at)?;
        validate_pending(store, &mut state, at)?;
        if let Some(signal) = state
            .pending
            .values()
            .find(|o| o.target_bps.is_some())
            .map(|o| o.at)
            .or_else(|| control.as_ref().map(|_| state.last_at))
        {
            let session = crate::calendar::next(crate::execution::date(signal));
            let before = crate::execution::timestamp(session, 35) as f64;
            let mut prices = windows;
            for m in &discovery.mergers {
                if m.effective <= before {
                    prices.remove(&m.symbol);
                }
            }
            for s in state.positions.keys().cloned().collect::<Vec<_>>() {
                if let Some(q) = quotes.get(&s) {
                    broker::corporate_actions(store, &mut state, &s, q, before.min(at))?;
                }
            }
            let initial = control.as_ref().map(|_| state.clone());
            crate::execution::execute(store, &mut state, &prices, at)?;
            if let (Some(control), Some(initial)) = (control, initial) {
                let fills = store.fills(store.fill_count()?.saturating_sub(fills_before))?;
                control.capture(store, &initial, &prices, at, fills)?;
            }
        }
        scoring::score(store, &day, &quotes)?;
        if measure {
            crate::cadence::scoring::score(store, cutoff, &quotes)?;
        }
        for s in extra {
            quotes.remove(&s);
        }
        if let Some(dividends) = dividends {
            dividends.settle(store, &mut state, cutoff, at)?;
        }
        state.funding.advance(crate::execution::date(at));
        broker::settle_with_mergers(store, &mut state, &quotes, at, &discovery.mergers)?;
        if measure {
            state.dividends.remember(cutoff, &state.positions);
        }
        if measure && !crate::forward::close(store, &state, &quotes["SPY"], day.parse()?)? {
            report.problems.push(
                "Missing current close or ambiguous benchmark history. Forward comparison paused."
                    .into(),
            );
        }
        for (symbol, cik) in discovery.identities {
            if let Some(p) = state.positions.get_mut(&symbol) {
                p.cik.get_or_insert(cik);
            }
        }
        for merger in &discovery.mergers {
            quotes.remove(&merger.symbol);
        }
        store.save(&state)?;
        settlement.commit()?;
        let new_fills = store.fills(store.fill_count()?.saturating_sub(fills_before))?;
        let trading = &mut report.metrics.trading;
        trading.fills = new_fills.len() as u64;
        for fill in &new_fills {
            if fill.side == "BUY" {
                trading.bought += fill.quantity * fill.price;
            } else {
                trading.sold += fill.quantity * fill.price;
            }
            trading.fees += fill.fee;
        }
        if state.equity() > 0.0 {
            trading.turnover_pct = (trading.bought + trading.sold) / state.equity() * 100.0;
        }
        report.metrics.stages.push(lap.end());
    }
    // A stock must also be an equity according to the price provider.
    ranked.retain(|b| quotes.get(&b.listing.symbol).is_some_and(Quote::is_stock));
    buzz::refine(&mut ranked, &quotes);
    // FinBERT reads the headlines of every screened stock and holding, and good news
    // lifts a stock in the screen.
    let mut news_read: BTreeSet<String> = BTreeSet::new();
    if reader.is_some() {
        let lap = Lap::quiet("FinBERT reads the screened stocks' headlines");
        let mut symbols: BTreeSet<String> =
            ranked.iter().map(|b| b.listing.symbol.clone()).collect();
        symbols.extend(state.positions.keys().cloned());
        let tones = read_news(
            store,
            feed,
            reader,
            &symbols,
            &day,
            at,
            &mut report.problems,
        )?;
        report.funnel.headlines_read = tones.values().map(Vec::len).sum();
        buzz::add_news(&mut ranked, &tones);
        news_read = symbols;
        report.metrics.stages.push(lap.end());
    }
    report.funnel.listed = listings.len();
    report.funnel.eligible = eligible.len();
    report.funnel.screened = ranked.len();
    report.buzz.clone_from(&ranked);
    let mut members: BTreeMap<&str, Vec<&Listing>> = BTreeMap::new();
    for listing in &eligible {
        members
            .entry(sectors::sector_of(listing).id)
            .or_default()
            .push(listing);
    }
    for sector in &SECTORS {
        report.tapes.insert(
            sector.id.into(),
            session_tape(
                members.get(sector.id).map_or(&[][..], Vec::as_slice),
                &quotes,
                quotes.get("SPY").and_then(Quote::last).map(|b| b.at),
            ),
        );
    }
    report.metrics.stages.insert(first_step, stage.end());

    let Some(brain) = brain else {
        report
            .problems
            .push("No model is available, so no trading decision was made today.".into());
        return finish(store, &mut state, report, None, started);
    };
    for agent in Agent::ALL {
        report
            .models
            .insert(agent.name().into(), brain.model_name(agent));
    }

    // 2. Scouts: one newsbook entry per sector.
    let stage = Lap::start("scouts write the sector newsbook");
    let mut briefs = Vec::new();
    for sector in &SECTORS {
        let (items, _) = feed.topic_news(sector.query);
        let items = news::clean(items, at, 2, SCOUT_HEADLINES);
        let scope = format!("sector:{}", sector.id);
        store.remember_headlines(&day, &scope, &items)?;
        let titles: Vec<String> = items.iter().map(|h| h.title.clone()).collect();
        let tone = match reader.map(|r| r.read(&titles)) {
            Some(Ok(read)) if !read.is_empty() => {
                let count = |label: &str| read.iter().filter(|t| t.label == label).count();
                format!(
                    "{} positive, {} negative, {} neutral",
                    count("positive"),
                    count("negative"),
                    count("neutral")
                )
            }
            _ => String::new(),
        };
        let brief = agents::ScoutBrief {
            tone,
            day: day.clone(),
            sector: sector.id.into(),
            tape: report.tapes[sector.id].clone(),
            names: ranked
                .iter()
                .filter(|b| sectors::sector_of(&b.listing).id == sector.id)
                .take(SCOUT_NAMES)
                .map(buzz_line)
                .collect(),
            headlines: items
                .iter()
                .map(|h| {
                    if h.source.is_empty() {
                        h.title.clone()
                    } else {
                        format!("{} ({})", h.title, h.source)
                    }
                })
                .collect(),
            history: store.sector_history(sector.id, &day, NEWSBOOK_MEMORY)?,
        };
        briefs.push(brief);
    }
    let notes = map_questions(brain, &briefs, agents::scout);
    for (brief, result) in briefs.iter().zip(notes) {
        match result {
            Ok(note) => {
                store.write_note(&note)?;
                report.newsbook.push(note);
            }
            Err(error) => report.problems.push(format!(
                "Scout for {} failed: {error}",
                sectors::name_of(&brief.sector)
            )),
        }
    }
    report
        .newsbook
        .sort_by(|a, b| b.heat.cmp(&a.heat).then_with(|| a.sector.cmp(&b.sector)));
    report.metrics.stages.push(stage.end());

    // 3. Strategist: the sectors to trade.
    let stage = Lap::start("strategist picks sectors");
    let mut held_by_sector: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (symbol, position) in &state.positions {
        let sector = by_symbol
            .get(symbol.as_str())
            .map_or(position.sector.clone(), |l| {
                sectors::sector_of(l).id.to_string()
            });
        if !sector.is_empty() {
            held_by_sector
                .entry(sector)
                .or_default()
                .push(symbol.clone());
        }
    }
    let earlier_focus = store.journal_kind("FOCUS", &day, MANAGER_MEMORY)?;
    report.focus = match agents::strategist(
        brain,
        &day,
        &report.newsbook,
        &report.tapes,
        &held_by_sector,
        &earlier_focus,
        MAX_FOCUS,
    ) {
        Ok(focus) => focus,
        Err(error) => {
            report.problems.push(format!("Strategist failed: {error}"));
            Focus {
                sectors: report
                    .newsbook
                    .iter()
                    .filter(|n| n.outlook != "bearish" && !n.driver.is_empty())
                    .take(2)
                    .map(|n| n.sector.clone())
                    .collect(),
                thesis: "The strategist did not answer, so the desk took the sectors the scouts scored hottest.".into(),
            }
        }
    };

    report.metrics.stages.push(stage.end());

    // 4. Candidates: the most-buzzed stocks of the focus sectors from the whole market, then
    // the day's most-buzzed stocks from anywhere else, none of them already held.
    let in_focus = |b: &Buzz| {
        report
            .focus
            .sectors
            .iter()
            .any(|s| s == sectors::sector_of(&b.listing).id)
    };
    let stage = Lap::start("candidates chosen and priced");
    let mut focus_pool: Vec<Buzz> = all_scored
        .iter()
        .filter(|b| !state.positions.contains_key(&b.listing.symbol) && in_focus(b))
        .take(FOCUS_CANDIDATES * 2)
        .cloned()
        .collect();
    let missing: BTreeSet<String> = focus_pool
        .iter()
        .map(|b| b.listing.symbol.clone())
        .filter(|s| !quotes.contains_key(s))
        .collect();
    if !missing.is_empty() {
        quotes.extend(fetch_prices(&missing).0);
    }
    focus_pool.retain(|b| quotes.get(&b.listing.symbol).is_some_and(Quote::is_stock));
    buzz::refine(&mut focus_pool, &quotes);
    let mut candidates: Vec<Buzz> = focus_pool.into_iter().take(FOCUS_CANDIDATES).collect();
    let wildcards: Vec<Buzz> = ranked
        .iter()
        .filter(|b| {
            !state.positions.contains_key(&b.listing.symbol)
                && !candidates
                    .iter()
                    .any(|c| c.listing.symbol == b.listing.symbol)
        })
        .take(WILDCARDS + FOCUS_CANDIDATES.saturating_sub(candidates.len()))
        .cloned()
        .collect();
    candidates.extend(wildcards);
    if feed.whole_book() {
        // One large, liquid name per sector, independent of attention. Also let
        // medium-term strength surface away from single-day breakouts.
        let mut picked: BTreeSet<_> = state.positions.keys().cloned().collect();
        picked.extend(candidates.iter().map(|b| b.listing.symbol.clone()));
        let mut extra = Vec::new();
        for sector in &SECTORS {
            if let Some(b) = all_scored
                .iter()
                .filter(|b| {
                    !picked.contains(&b.listing.symbol)
                        && sectors::sector_of(&b.listing).id == sector.id
                })
                .max_by(|a, b| a.listing.market_cap.total_cmp(&b.listing.market_cap))
            {
                picked.insert(b.listing.symbol.clone());
                extra.push(b.clone());
            }
        }
        let mut trend: Vec<_> = ranked
            .iter()
            .filter(|b| !picked.contains(&b.listing.symbol))
            .filter_map(|b| Some((b, quotes.get(&b.listing.symbol)?.change(20)?)))
            .filter(|(_, r)| *r > 0.)
            .collect();
        trend.sort_by(|a, b| b.1.total_cmp(&a.1));
        extra.extend(trend.into_iter().take(4).map(|(b, _)| b.clone()));
        let need: BTreeSet<_> = extra
            .iter()
            .map(|b| b.listing.symbol.clone())
            .filter(|s| !quotes.contains_key(s))
            .collect();
        if !need.is_empty() {
            quotes.extend(fetch_prices(&need).0);
        }
        candidates.extend(
            extra
                .into_iter()
                .filter(|b| quotes.get(&b.listing.symbol).is_some_and(Quote::is_stock)),
        );
    }
    if feed.whole_book() && feed.wall_clock().is_some() {
        let names: BTreeSet<_> = state.positions.keys().cloned().collect();
        let mut universe = BTreeMap::new();
        for (s, q) in &quotes {
            if s == "SPY"
                || names.contains(s)
                || (by_symbol
                    .get(s.as_str())
                    .is_some_and(|l| market::ineligible(l, &funds).is_none())
                    && q.last().is_some_and(|b| {
                        b.close >= MIN_PRICE && b.volume * b.close >= MIN_DOLLAR_VOLUME
                    }))
            {
                universe.insert(s.clone(), q.clone());
            }
        }
        let mut screen = crate::risk::Screen::build(&universe, day.parse()?, &names)?;
        let mut seen = names.clone();
        let mut final_pool = Vec::new();
        for s in &screen.leaders {
            if let Some(b) = all_scored.iter().find(|b| &b.listing.symbol == s)
                && seen.insert(s.clone())
            {
                final_pool.push(b.clone());
            }
        }
        for b in candidates {
            let s = &b.listing.symbol;
            if screen.ceiling(s) > 0 && seen.insert(s.clone()) {
                final_pool.push(b);
            }
            if final_pool.len() >= 24 {
                break;
            }
        }
        screen.restrict(&seen);
        report.research.screen = screen;
        candidates = final_pool;
        store.save_universe(&day, &eligible)?;
    }
    report.funnel.candidates = candidates.len();
    report.metrics.stages.push(stage.end());

    // 5. Headlines for holdings and candidates, labelled by the classifier.
    let stage = Lap::start("classifier labels the headlines");
    let mut researched: Vec<String> = state.positions.keys().cloned().collect();
    researched.extend(candidates.iter().map(|b| b.listing.symbol.clone()));
    let since = store::days_before(&day, HEADLINE_DAYS);
    let unread: BTreeSet<String> = researched
        .iter()
        .filter(|s| !news_read.contains(*s))
        .cloned()
        .collect();
    read_news(store, feed, reader, &unread, &day, at, &mut report.problems)?;
    let mut batches = Vec::new();
    for symbol in &researched {
        let company = by_symbol
            .get(symbol.as_str())
            .map_or(symbol.clone(), |l| l.company());
        let unlabelled: Vec<_> = store
            .headlines(symbol, &since, HEADLINES_PER_STOCK)?
            .into_iter()
            .filter(|h| h.label.is_empty())
            .collect();
        for batch in unlabelled.chunks(CLASSIFY_BATCH) {
            batches.push((symbol.clone(), company.clone(), batch.to_vec()));
        }
    }
    let labels = map_questions(brain, &batches, |brain, (symbol, company, batch)| {
        agents::classify(brain, symbol, company, batch)
    });
    for ((symbol, _, _), result) in batches.iter().zip(labels) {
        match result {
            Ok(labels) => {
                for (id, label, score) in labels {
                    store.label_headline(id, &label, score)?;
                }
            }
            Err(error) => report
                .problems
                .push(format!("Classifier failed on {symbol}: {error}")),
        }
    }
    report.metrics.stages.push(stage.end());

    // 6. A card per stock, then the analyst and the skeptic.
    let stage = Lap::start("analyst and skeptic argue each stock");
    let scores: BTreeMap<&str, f64> = ranked
        .iter()
        .map(|b| (b.listing.symbol.as_str(), b.score))
        .collect();
    for symbol in &researched {
        let listing = by_symbol.get(symbol.as_str()).copied();
        let position = state.positions.get(symbol);
        let headlines = store.research_headlines(symbol, &since, HEADLINES_PER_STOCK)?;
        report.funnel.headlines += headlines.len();
        let sector = listing.map_or_else(
            || position.map(|p| p.sector.clone()).unwrap_or_default(),
            |l| sectors::sector_of(l).id.to_string(),
        );
        report.cards.push(Card {
            symbol: symbol.clone(),
            name: listing.map_or(symbol.clone(), Listing::company),
            sector_tape: report.tapes.get(&sector).cloned().unwrap_or_default(),
            sector,
            facts: facts(
                listing,
                quotes.get(symbol),
                attention.get(symbol),
                scores.get(symbol.as_str()).copied().unwrap_or(0.0),
                snapshot.and_then(|s| s.observations.get(symbol)).cloned(),
            ),
            headlines,
            holding: match position {
                Some(p) => Some(Holding {
                    cost: p.cost,
                    market_value: p.market_value,
                    pnl_pct: if p.cost > 0.0 {
                        (p.market_value / p.cost - 1.0) * 100.0
                    } else {
                        0.0
                    },
                    days_held: ((at - p.opened_at) / 86400.0).floor().max(0.0) as i64,
                    thesis: p.thesis.clone(),
                    entry_evidence: entry_evidence(store, symbol, p.opened_at)?,
                    history: store.journal_for(symbol, &day, 4)?,
                    reviews: store.order_reviews(at, Some(symbol))?,
                }),
                None => None,
            },
            case: None,
            rebuttal: None,
        });
    }
    debate(brain, &mut report, minutes, started);
    report.metrics.stages.push(stage.end());
    if feed.whole_book() {
        let stage = Lap::start("financial statements and portfolio targets");
        report.research.recent_fills = crate::cadence::recent(store, &day)?;
        report.research.prior_results = crate::outcomes::evidence(store, &day)?;
        report
            .research
            .set_files(feed.statements(&researched, &day));
        crate::committee::decide(brain, &mut state, &mut report)?;
        if let Some(now) = feed.wall_clock() {
            let next = crate::calendar::next(day.parse()?);
            if now >= crate::execution::timestamp(next, 35) as f64 {
                anyhow::bail!(
                    "research finished after the execution window, refusing to backdate orders"
                );
            }
        }
        report.metrics.stages.push(stage.end());
        return finish(store, &mut state, report, Some(brain), started);
    }
    // Original news-only policy retained for controlled comparisons.
    let notes: BTreeMap<String, SectorNote> = report
        .newsbook
        .iter()
        .map(|n| (n.sector.clone(), n.clone()))
        .collect();

    // 7. The manager decides.
    let stage = Lap::start("manager decides the book");
    let remembered = memory(store, &day, at)?;
    let book = Book {
        day: &day,
        focus: &report.focus,
        tapes: report.tapes.clone(),
        memory: &remembered,
        account_status: format!(
            "Cash ${:.2}; currently held: {}; pending orders before today's decisions: {}",
            state.cash,
            state
                .positions
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            state
                .pending
                .iter()
                .map(|(s, o)| format!("{} {s}", o.side))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        holdings: report
            .cards
            .iter()
            .filter(|c| c.holding.is_some())
            .collect(),
        candidates: report
            .cards
            .iter()
            .filter(|c| c.holding.is_none() && agents::purchase_eligible(c))
            .collect(),
    };
    let mut problems = Vec::new();
    let mut sells: BTreeMap<String, String> = BTreeMap::new();
    let mut keeps: BTreeMap<String, String> = BTreeMap::new();
    match agents::review(brain, &book) {
        Ok(verdicts) => {
            for (symbol, (sell, reason)) in verdicts {
                if sell {
                    sells.insert(symbol, reason);
                } else {
                    keeps.insert(symbol, reason);
                }
            }
        }
        Err(error) => problems.push(format!(
            "The manager's review failed, so no holding was sold today: {error}"
        )),
    }
    for card in &book.holdings {
        let Some(proposed) = sells.remove(&card.symbol) else {
            continue;
        };
        match agents::audit_exit(brain, card, notes.get(&card.sector), &day, &proposed) {
            Ok(check) => {
                if check.approved {
                    sells.insert(card.symbol.clone(), check.reason.clone());
                } else {
                    keeps.insert(
                        card.symbol.clone(),
                        format!("Exit blocked by factual check: {}", check.reason),
                    );
                }
                report.exit_checks.insert(card.symbol.clone(), check);
            }
            Err(error) => {
                keeps.insert(
                    card.symbol.clone(),
                    "Exit check failed; holding retained pending supported research".into(),
                );
                problems.push(format!("Exit check failed for {}: {error}", card.symbol));
            }
        }
    }
    let allowed: Vec<String> = book.candidates.iter().map(|c| c.symbol.clone()).collect();
    let surplus = broker::sales_required(&state).saturating_sub(sells.len());
    if surplus > 0 && !keeps.is_empty() {
        let kept: Vec<String> = keeps.keys().cloned().collect();
        match agents::trim(brain, &book, &kept, surplus.min(kept.len())) {
            Ok(extra) => {
                for (symbol, reason) in extra {
                    keeps.remove(&symbol);
                    sells.insert(symbol, reason);
                }
            }
            Err(error) => problems.push(format!("The manager could not trim the book: {error}")),
        }
    }
    let capacity = broker::purchases_needed(&state, sells.len()).min(allowed.len());
    let purchases = if capacity > 0 {
        match agents::pick(brain, &book, &allowed, capacity, &[]) {
            Ok(purchases) => purchases,
            Err(error) => {
                problems.push(format!(
                    "The manager's purchase call failed; cash retained: {error}"
                ));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    let mut buys: BTreeMap<String, Order> = BTreeMap::new();
    for purchase in &purchases {
        let card = report.cards.iter().find(|c| c.symbol == purchase.symbol);
        let case = card.and_then(|c| c.case.as_ref());
        buys.insert(
            purchase.symbol.clone(),
            Order {
                side: "BUY".into(),
                at,
                reason: purchase.reason.clone(),
                weight: purchase.weight as f64,
                sector: card.map(|c| c.sector.clone()).unwrap_or_default(),
                thesis: case.map(|c| c.thesis.clone()).unwrap_or_default(),
                catalyst: case.map(|c| c.catalyst.clone()).unwrap_or_default(),
                target_bps: None,
                exit_checked: false,
            },
        );
    }
    broker::queue(&mut state, &sells, &buys, at);
    let line = |symbol: &str, kind: &str, text: &str| Entry {
        day: day.clone(),
        at,
        symbol: symbol.into(),
        kind: kind.into(),
        text: text.into(),
    };
    for (symbol, reason) in &keeps {
        report.decisions.push(line(symbol, "KEEP", reason));
    }
    for (symbol, reason) in &sells {
        report.decisions.push(line(symbol, "SELL", reason));
    }
    for purchase in &purchases {
        report.decisions.push(line(
            &purchase.symbol,
            "BUY",
            &format!("{} (weight {})", purchase.reason, purchase.weight),
        ));
    }
    match agents::note(brain, &book, &report.decisions) {
        Ok(text) => report.note = text,
        Err(error) => problems.push(format!("The manager wrote no note: {error}")),
    }
    report.problems.extend(problems);
    report.metrics.stages.push(stage.end());
    finish(store, &mut state, report, Some(brain), started)
}

pub(crate) fn debate(brain: &dyn Brain, report: &mut Report, minutes: f64, started: Instant) {
    let day = report.day.as_str();
    let notes: BTreeMap<String, SectorNote> = report
        .newsbook
        .iter()
        .map(|n| (n.sector.clone(), n.clone()))
        .collect();
    let argued = map_questions(brain, &report.cards, |brain, original| {
        let mut card = original.clone();
        let mut problems = Vec::new();
        // A zero budget means every candidate is researched. Finite budgets still reserve
        // time for the manager; holdings are always reviewed.
        if minutes > 0.0
            && card.holding.is_none()
            && started.elapsed().as_secs_f64() > minutes * 60.0 * 0.75
        {
            problems.push(format!(
                "Ran short of time before {} could be argued",
                card.symbol
            ));
            return (card, problems);
        }
        let note = notes.get(&card.sector);
        match agents::analyst(brain, &card, note, day) {
            Ok(case) => {
                // Each skeptic sees its own analyst's completed case. Other stocks can
                // progress independently; the manager waits until all workers finish.
                match agents::skeptic(brain, &card, &case, note, day) {
                    Ok(rebuttal) => card.rebuttal = Some(rebuttal),
                    Err(error) => {
                        problems.push(format!("Skeptic failed on {}: {error}", card.symbol));
                    }
                }
                card.case = Some(case);
            }
            Err(error) => problems.push(format!("Analyst failed on {}: {error}", card.symbol)),
        }
        (card, problems)
    });
    report.cards.clear();
    for (card, problems) in argued {
        report.cards.push(card);
        report.problems.extend(problems);
    }
}
/// Write the day to memory: journal, transcripts, report and state, in one transaction.
pub(crate) fn finish(
    store: &Store,
    state: &mut State,
    mut report: Report,
    brain: Option<&dyn Brain>,
    started: Instant,
) -> Result<Report> {
    let calls = brain.map(Brain::take_calls).unwrap_or_default();
    let elapsed = started.elapsed().as_secs_f64();
    let now = store::now();
    let m = &mut report.metrics;
    m.workers = brain.map_or(1, Brain::workers);
    m.agents = metrics::agent_stats(&calls);
    m.slowest = metrics::slowest(&calls, 10);
    m.sources = crate::http::drain_fetches();
    m.model = brain.map(Brain::take_events).unwrap_or_default();
    m.machine = metrics::machine();
    m.prompt_tokens = calls.iter().map(|c| c.prompt_tokens).sum();
    m.completion_tokens = calls.iter().map(|c| c.completion_tokens).sum();
    m.model_seconds = calls.iter().map(|c| c.seconds).sum();
    m.started_at = now - elapsed;
    m.finished_at = now;
    m.seconds = elapsed;
    m.trading.orders_queued = state.pending.len() as u64;
    m.database_bytes = store.size_bytes().unwrap_or(0);
    report.funnel.calls = calls.len();
    report.funnel.failed_calls = calls.iter().filter(|c| !c.ok).count();
    report.funnel.minutes = started.elapsed().as_secs_f64() / 60.0;
    state.health = json!({
        "status": if report.problems.is_empty() { "ok" } else { "degraded" },
        "at": report.at,
        "problems": report.problems.len(),
    });
    store.begin()?;
    store.clear_journal(&report.day)?;
    if !report.focus.sectors.is_empty() {
        let names: Vec<&str> = report
            .focus
            .sectors
            .iter()
            .map(|s| sectors::name_of(s))
            .collect();
        store.journal(&Entry {
            day: report.day.clone(),
            at: report.at,
            symbol: String::new(),
            kind: "FOCUS".into(),
            text: format!("{}. {}", names.join("; "), report.focus.thesis),
        })?;
    }
    for entry in &report.decisions {
        store.journal(entry)?;
    }
    if !report.note.is_empty() {
        store.journal(&Entry {
            day: report.day.clone(),
            at: report.at,
            symbol: String::new(),
            kind: "NOTE".into(),
            text: report.note.clone(),
        })?;
    }
    if report.research.reused_calls > 0 && !report.research.cash_only {
        store.db.execute(
            "DELETE FROM calls WHERE day=? AND agent IN ('manager','reviewer')",
            [&report.day],
        )?;
    } else if report.research.replay && !report.research.cash_only {
        for note in &report.newsbook {
            store.write_note(note)?;
        }
        for card in &report.cards {
            for h in &card.headlines {
                store.label_headline(h.id, &h.label, h.buzz)?;
            }
        }
        store.clear_calls(&report.day)?;
    }
    crate::outcomes::record(store, &report)?;
    store.record_calls(&report.day, &calls)?;
    store.put_report(&report.day, report.at, &serde_json::to_string(&report)?)?;
    store.save(state)?;
    store.commit()?;
    store.prune(&report.day)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::testing::Scripted;
    use crate::config::{FEE, MAX_POSITIONS};
    use crate::market::Bar;
    use crate::store::Position;
    use serde_json::Value;

    const AT: f64 = 1_794_605_856.0; // Friday 13 November 2026, 21:37 UTC
    const DAY: &str = "2026-11-13";

    struct Fixture {
        listings: Vec<Listing>,
    }

    fn stock(symbol: &str, sector: &str, industry: &str, change: f64) -> Listing {
        Listing {
            symbol: symbol.into(),
            name: format!("{symbol} Corp Common Stock"),
            price: 50.0,
            change,
            volume: 4.0e6,
            market_cap: 2.0e10,
            sector: sector.into(),
            industry: industry.into(),
        }
    }

    fn bars(last_close: f64, last_volume: f64) -> Quote {
        Quote {
            bars: (0..30)
                .map(|i| Bar {
                    at: AT - 86400.0 * f64::from(30 - i),
                    open: 50.0,
                    close: if i == 29 { last_close } else { 50.0 },
                    volume: if i == 29 { last_volume } else { 1.0e6 },
                })
                .collect(),
            actions: Vec::new(),
            instrument_type: Some("EQUITY".into()),
        }
    }

    impl Feed for Fixture {
        fn whole_book(&self) -> bool {
            false
        }
        fn listings(&self) -> Result<Vec<Listing>> {
            Ok(self.listings.clone())
        }
        fn funds(&self) -> BTreeSet<String> {
            ["FUND".to_string()].into()
        }
        fn attention(&self) -> (BTreeMap<String, Attention>, Vec<SourceNote>) {
            let mut map = BTreeMap::new();
            map.insert(
                "CHIPA".to_string(),
                Attention {
                    reddit: 400,
                    reddit_before: 100,
                    trending: vec!["Yahoo".into()],
                },
            );
            (
                map,
                vec![SourceNote {
                    name: "fixture".into(),
                    ok: true,
                    detail: String::new(),
                }],
            )
        }
        fn histories(
            &self,
            symbols: &BTreeSet<String>,
        ) -> (BTreeMap<String, Quote>, BTreeMap<String, String>) {
            let mut quotes = BTreeMap::new();
            for symbol in symbols {
                let mut quote = bars(52.0, 3.0e6);
                if symbol == "FUND" {
                    quote.instrument_type = Some("ETF".into());
                }
                quotes.insert(symbol.clone(), quote);
            }
            (quotes, BTreeMap::new())
        }
        fn ticker_news(&self, symbols: &BTreeSet<String>) -> BTreeMap<String, Vec<Headline>> {
            symbols
                .iter()
                .map(|s| {
                    (
                        s.clone(),
                        vec![Headline {
                            title: format!("{s} lands record AI order"),
                            source: "Reuters".into(),
                            published: AT - 3600.0,
                            link: String::new(),
                        }],
                    )
                })
                .collect()
        }
        fn topic_news(&self, query: &str) -> (Vec<Headline>, &'static str) {
            (
                vec![Headline {
                    title: format!("Sector news for {query}"),
                    source: "AP".into(),
                    published: AT - 7200.0,
                    link: String::new(),
                }],
                "fixture",
            )
        }
    }

    #[test]
    fn backup_requires_ninety_percent_coverage_and_marks_the_source() {
        // Fixture bars end November 12. A price-scale mismatch with the
        // saved Wednesday snapshot disqualifies a stock for this fallback.
        let feed = fixture();
        let error = anyhow::anyhow!("timeout: global");
        for valid in [449, 450] {
            let store = Store::open(":memory:").unwrap();
            let source = Report {
                day: "2026-11-11".into(),
                funnel: Funnel {
                    listed: 6500,
                    eligible: 500,
                    ..Funnel::default()
                },
                ..Report::default()
            };
            let rows: Vec<_> = (0..500)
                .map(|i| {
                    let mut row = stock(&format!("S{i}"), "Technology", "Semiconductors", 1.);
                    if i >= valid {
                        row.price = 25.;
                    }
                    row
                })
                .collect();
            store.save_universe(&source.day, &rows).unwrap();
            store
                .put_report(&source.day, 0., &serde_json::to_string(&source).unwrap())
                .unwrap();
            let mut report = Report {
                day: "2026-11-12".into(),
                ..Report::default()
            };
            let mut cache = BTreeMap::new();
            let result = screener::recover(&store, &feed, &mut report, &mut cache, &error);
            if valid == 449 {
                assert!(result.unwrap_err().to_string().contains("449/500"));
                assert!(cache.is_empty() && report.listing_source_day.is_none());
            } else {
                let fresh = result.unwrap();
                assert_eq!(fresh.len(), 450);
                assert!(fresh.iter().all(|l| l.price == 52. && l.volume == 3e6));
                assert_eq!(report.listing_source_day, Some(source.day.parse().unwrap()));
                assert!(report.problems[0].contains("450/500"));
                assert_eq!(cache.len(), 500);
            }
            assert_eq!(store.universe(&source.day).unwrap(), rows);
            assert!(store.universe(&report.day).unwrap().is_empty());
        }
    }

    fn fixture() -> Fixture {
        let mut listings = vec![
            stock("CHIPA", "Technology", "Semiconductors", 8.0),
            stock("CHIPB", "Technology", "Semiconductors", 6.0),
            stock("CHIPC", "Technology", "Semiconductors", 5.0),
            stock("CHIPD", "Technology", "Semiconductors", 4.0),
            stock("CHIPE", "Technology", "Semiconductors", 3.0),
            stock("CHIPF", "Technology", "Semiconductors", 2.0),
            stock("BANKA", "Finance", "Major Banks", 9.0),
            stock(
                "OLDA",
                "Industrials",
                "Industrial Machinery/Components",
                0.1,
            ),
            stock(
                "OLDB",
                "Industrials",
                "Industrial Machinery/Components",
                -0.2,
            ),
            stock("TINY", "Technology", "Semiconductors", 30.0),
        ];
        listings[9].market_cap = 1.0e8;
        listings.push(Listing {
            symbol: "FUND".into(),
            name: "Some Chip ETF".into(),
            ..stock("FUND", "", "", 12.0)
        });
        Fixture { listings }
    }

    /// A desk that likes chips, sells whatever has "OLD" in its name and buys in list order.
    fn brain() -> Scripted {
        Scripted::new(|agent, subject, _, schema| {
            Ok(match (agent, subject) {
                (Agent::Scout, sector) => json!({
                    "entry": format!("Entry for {sector}."),
                    "driver_headline": 1,
                    "heat": if sector == "chips" { 9 } else { 3 },
                    "outlook": "bullish",
                }),
                (Agent::Strategist, _) => json!({"focus": ["chips"], "thesis": "Chips are hot."}),
                (Agent::Classifier, _) => {
                    let n = schema["properties"]["labels"]["minItems"].as_u64().unwrap();
                    let labels: Vec<Value> = (1..=n)
                        .map(|i| json!({"n": i, "label": "big_deal", "buzz": 3}))
                        .collect();
                    json!({"labels": labels})
                }
                (Agent::Analyst, symbol) => json!({
                    "evidence": 1,
                    "catalyst": "big_deal",
                    "thesis": format!("{symbol} has a live order."),
                    "upside": 7,
                    "kill": "Order cancelled",
                }),
                (Agent::Skeptic, _) => {
                    json!({"support_quote":"lands record AI order", "objection": "Late.", "priced_in": false, "verdict": "stands"})
                }
                (Agent::Manager, subject) if subject.starts_with("exit:") => {
                    let symbol = subject.trim_start_matches("exit:");
                    json!({"approved": true, "source":"headline", "evidence":1,
                        "quote":format!("{symbol} lands record AI order"), "reason":"Supported exit in fixture"})
                }
                (Agent::Manager, "holdings") => {
                    let mut out = serde_json::Map::new();
                    for symbol in schema["required"].as_array().unwrap() {
                        let symbol = symbol.as_str().unwrap();
                        let action = if symbol.starts_with("OLD") {
                            "SELL"
                        } else {
                            "KEEP"
                        };
                        out.insert(
                            symbol.into(),
                            json!({"reason": "because", "action": action}),
                        );
                    }
                    Value::Object(out)
                }
                (Agent::Manager, "purchases") => {
                    let items = &schema["properties"]["buys"];
                    let n = items["maxItems"].as_u64().unwrap() as usize;
                    let allowed = items["items"]["properties"]["symbol"]["enum"]
                        .as_array()
                        .unwrap();
                    let buys: Vec<Value> = allowed
                        .iter()
                        .take(n)
                        .map(|s| json!({"symbol": s, "reason": "best case", "weight": 2}))
                        .collect();
                    json!({"buys": buys})
                }
                (Agent::Manager, "trim") => {
                    let items = &schema["properties"]["sell"];
                    let n = items["maxItems"].as_u64().unwrap() as usize;
                    let kept = items["items"]["properties"]["symbol"]["enum"]
                        .as_array()
                        .unwrap();
                    let sell: Vec<Value> = kept
                        .iter()
                        .take(n)
                        .map(|s| json!({"symbol": s, "reason": "weakest"}))
                        .collect();
                    json!({"sell": sell})
                }
                (Agent::Fundamental | Agent::Reviewer, _) => {
                    anyhow::bail!("unexpected allocation request")
                }
                (Agent::Manager, _) => json!({"note": "Betting on chips."}),
            })
        })
    }

    fn held(symbol: &str) -> Position {
        Position {
            symbol: symbol.into(),
            quantity: 10.0,
            entry: 50.0,
            cost: 500.0 * (1.0 + FEE),
            opened_at: AT - 5.0 * 86400.0,
            ..Position::default()
        }
    }

    #[test]
    fn parallel_research_preserves_each_debate_and_waits_before_management() {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[derive(Debug, Default)]
        struct ConcurrentBrain {
            active: AtomicUsize,
            peak: AtomicUsize,
            completed_cases: Mutex<BTreeSet<String>>,
            finished_debates: Mutex<BTreeSet<String>>,
        }
        impl Brain for ConcurrentBrain {
            fn shared(&self) -> Option<&(dyn Brain + Sync)> {
                Some(self)
            }
            fn workers(&self) -> usize {
                4
            }
            fn model_name(&self, _: Agent) -> String {
                "concurrent-test".into()
            }
            fn take_calls(&self) -> Vec<crate::llm::Call> {
                Vec::new()
            }
            fn ask(
                &self,
                agent: Agent,
                subject: &str,
                system: &str,
                user: &str,
                schema: &serde_json::Value,
            ) -> Result<serde_json::Value> {
                let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
                self.peak.fetch_max(active, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(5));
                if agent == Agent::Skeptic {
                    assert!(self.completed_cases.lock().unwrap().contains(subject));
                    assert!(user.contains(&format!("{subject} has a live order.")));
                }
                if agent == Agent::Manager {
                    assert_eq!(active, 1, "the manager must run alone after research");
                    assert_eq!(self.finished_debates.lock().unwrap().len(), 9);
                }
                let result = brain().ask(agent, subject, system, user, schema);
                if agent == Agent::Analyst {
                    self.completed_cases.lock().unwrap().insert(subject.into());
                } else if agent == Agent::Skeptic {
                    self.finished_debates.lock().unwrap().insert(subject.into());
                }
                self.active.fetch_sub(1, Ordering::SeqCst);
                result
            }
        }
        let store = Store::open(":memory:").unwrap();
        let concurrent = ConcurrentBrain::default();
        let parallel = run(&store, Some(&concurrent), &fixture(), AT, 0.0).unwrap();
        let serial_store = Store::open(":memory:").unwrap();
        let serial = run(&serial_store, Some(&brain()), &fixture(), AT, 0.0).unwrap();
        assert!(concurrent.peak.load(Ordering::SeqCst) > 1);
        assert!(concurrent.peak.load(Ordering::SeqCst) <= 4);
        assert_eq!(parallel.decisions, serial.decisions);
        assert_eq!(
            store.load().unwrap().pending,
            serial_store.load().unwrap().pending
        );
        assert_eq!(parallel.cards, serial.cards);
    }

    #[test]
    fn a_fresh_account_is_fully_invested_by_the_models() {
        let store = Store::open(":memory:").unwrap();
        let brain = brain();
        let report = run(&store, Some(&brain), &fixture(), AT, 240.0).unwrap();
        assert_eq!(report.day, DAY);
        assert_eq!(report.funnel.listed, 11);
        assert_eq!(
            report.funnel.eligible, 9,
            "the fund and the small company are out"
        );
        assert_eq!(report.newsbook.len(), SECTORS.len());
        assert_eq!(report.newsbook[0].sector, "chips");
        assert_eq!(report.focus.sectors, ["chips"]);
        // The six chip stocks come first, then the day's most-buzzed others; never the fund.
        assert_eq!(report.cards.len(), 9);
        assert!(report.cards[..6].iter().all(|c| c.sector == "chips"));
        assert!(
            report
                .cards
                .iter()
                .all(|c| c.symbol != "FUND" && c.case.is_some() && c.rebuttal.is_some())
        );
        assert_eq!(
            report.cards[0].symbol, "CHIPA",
            "the most talked-about stock comes first"
        );
        assert_eq!(report.cards[0].headlines[0].label, "big_deal");
        let buys: Vec<&str> = report
            .decisions
            .iter()
            .filter(|d| d.kind == "BUY")
            .map(|d| d.symbol.as_str())
            .collect();
        assert_eq!(buys.len(), MAX_POSITIONS);
        let state = store.load().unwrap();
        assert_eq!(state.engine, ENGINE);
        assert_eq!(state.pending.len(), MAX_POSITIONS);
        assert!(
            state
                .pending
                .values()
                .all(|o| o.side == "BUY" && o.catalyst == "big_deal")
        );
        assert_eq!(report.note, "Betting on chips.");
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        let stages: Vec<&str> = report
            .metrics
            .stages
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(
            stages[0], "market data and buzz screen",
            "a stage comes before its steps"
        );
        for expected in [
            "data: stock screener",
            "scouts write the sector newsbook",
            "manager decides the book",
        ] {
            assert!(stages.contains(&expected), "{stages:?}");
        }
        assert!(report.metrics.seconds > 0.0);
        assert_eq!(report.metrics.trading.orders_queued, MAX_POSITIONS as u64);
        assert_eq!(store.reports(1).unwrap()[0].0, DAY);
        assert_eq!(store.journal_since(DAY).unwrap().len(), MAX_POSITIONS + 2);
    }

    #[test]
    fn every_holding_is_decided_and_each_sale_is_replaced() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            engine: ENGINE.into(),
            ..State::default()
        };
        for symbol in ["OLDA", "OLDB", "CHIPA"] {
            state.positions.insert(symbol.into(), held(symbol));
        }
        store.save(&state).unwrap();
        let brain = brain();
        let report = run(&store, Some(&brain), &fixture(), AT, 240.0).unwrap();
        let kinds = |kind: &str| -> Vec<String> {
            report
                .decisions
                .iter()
                .filter(|d| d.kind == kind)
                .map(|d| d.symbol.clone())
                .collect()
        };
        assert_eq!(kinds("KEEP"), ["CHIPA"]);
        assert_eq!(kinds("SELL"), ["OLDA", "OLDB"]);
        assert_eq!(
            kinds("BUY").len(),
            6,
            "two sales free money; every argued candidate is bought on the way to eight"
        );
        assert!(!kinds("BUY").contains(&"CHIPA".to_string()));
        let state = store.load().unwrap();
        assert_eq!(
            state.pending.values().filter(|o| o.side == "SELL").count(),
            2
        );
        assert_eq!(
            state.pending.values().filter(|o| o.side == "BUY").count(),
            6
        );
        // The holdings were argued too.
        assert_eq!(brain.count(Agent::Analyst), 3 + 5 + 1);
        // The next day's open fills everything and leaves no cash.
        let next = AT + 86400.0;
        let mut quotes = BTreeMap::new();
        for symbol in state.pending.keys().chain(state.positions.keys()) {
            let mut quote = bars(52.0, 1.0e6);
            quote.bars.push(Bar {
                at: next - 3600.0,
                open: 53.0,
                close: 54.0,
                volume: 1.0e6,
            });
            quotes.insert(symbol.clone(), quote);
        }
        let mut state = state;
        broker::settle(&store, &mut state, &quotes, next).unwrap();
        assert!(state.cash.abs() < 1e-6);
        assert_eq!(state.positions.len(), 7);
        assert!(state.pending.is_empty());
        let equity = state.equity();
        assert!(
            state
                .positions
                .values()
                .filter(|p| p.symbol != "CHIPA")
                .all(|p| p.cost <= 0.25 * equity + 1e-6)
        );
    }

    #[test]
    fn the_takeover_cancels_old_orders_and_trims_an_oversized_book() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            ..State::default()
        };
        for i in 1..=MAX_POSITIONS + 1 {
            let symbol = format!("HELD{i}");
            state.positions.insert(symbol.clone(), held(&symbol));
        }
        state.pending.insert(
            "HELD1".into(),
            Order {
                side: "SELL".into(),
                at: AT - 86400.0 * 3.0,
                ..Order::default()
            },
        );
        store.save(&state).unwrap();
        let brain = brain();
        let report = run(&store, Some(&brain), &fixture(), AT, 240.0).unwrap();
        let state = store.load().unwrap();
        assert!(
            state.positions.contains_key("HELD1"),
            "the old desk's sale was cancelled, not filled"
        );
        assert!(store.events(5).unwrap().iter().any(|e| e.1 == "takeover"));
        let sells = report.decisions.iter().filter(|d| d.kind == "SELL").count();
        assert_eq!(sells, 1, "nine holdings are cut to eight");
        assert_eq!(brain.count(Agent::Manager), 3, "review, trim and note");
        // No automatic purchases of kept holdings.
        assert_eq!(
            report
                .decisions
                .iter()
                .filter(|d| d.kind == "TOP_UP")
                .count(),
            0
        );
        assert_eq!(state.pending.len(), 1);
    }

    #[test]
    fn the_manager_can_sell_a_one_day_holding_without_bad_news() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            engine: ENGINE.into(),
            ..State::default()
        };
        let mut young = held("OLDA");
        young.opened_at = AT - 86400.0;
        young.thesis = "Contract win".into();
        state.positions.insert("OLDA".into(), young);
        state.positions.insert("OLDB".into(), held("OLDB"));
        store.save(&state).unwrap();
        let brain = brain();
        let report = run(&store, Some(&brain), &fixture(), AT, 240.0).unwrap();
        let sell_young = report
            .decisions
            .iter()
            .find(|d| d.symbol == "OLDA")
            .unwrap();
        assert_eq!(sell_young.kind, "SELL");
        assert_eq!(store.load().unwrap().pending["OLDA"].side, "SELL");
        let sell = report
            .decisions
            .iter()
            .find(|d| d.symbol == "OLDB")
            .unwrap();
        assert_eq!(
            sell.kind, "SELL",
            "an older holding is also sold as decided"
        );
    }

    #[test]
    fn valid_sales_survive_a_shortage_of_replacements() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            engine: ENGINE.into(),
            ..State::default()
        };
        for symbol in ["OLDA", "OLDB", "HELD1", "HELD2"] {
            state.positions.insert(symbol.into(), held(symbol));
        }
        store.save(&state).unwrap();
        let inner = brain();
        let brain = Scripted::new(move |agent, subject, user, schema| {
            if agent == Agent::Analyst && subject != "CHIPA" {
                return Ok(
                    json!({"evidence": 0, "catalyst": "none", "thesis": "Nothing new.", "upside": 2, "kill": "n/a"}),
                );
            }
            inner.ask(agent, subject, "", user, schema)
        });
        let report = run(&store, Some(&brain), &fixture(), AT, 240.0).unwrap();
        let kinds = |kind: &str| -> Vec<String> {
            report
                .decisions
                .iter()
                .filter(|d| d.kind == kind)
                .map(|d| d.symbol.clone())
                .collect()
        };
        // Two exits remain valid even when only one replacement qualifies.
        assert_eq!(kinds("SELL"), ["OLDA", "OLDB"]);
        assert_eq!(kinds("BUY"), ["CHIPA"]);
        assert!(!kinds("KEEP").contains(&"OLDA".to_string()));
        assert_eq!(
            brain.count(Agent::Manager),
            5,
            "review, two exit checks, purchases, note"
        );
    }

    #[test]
    fn the_previous_desks_young_holdings_can_be_sold() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            engine: ENGINE.into(),
            ..State::default()
        };
        let mut inherited = held("OLDA");
        inherited.opened_at = AT - 86400.0;
        state.positions.insert("OLDA".into(), inherited);
        store.save(&state).unwrap();
        let brain = brain();
        let report = run(&store, Some(&brain), &fixture(), AT, 240.0).unwrap();
        let sell = report
            .decisions
            .iter()
            .find(|d| d.symbol == "OLDA")
            .unwrap();
        assert_eq!(sell.kind, "SELL");
    }

    #[test]
    fn only_stocks_the_analyst_made_a_case_for_can_be_bought() {
        let store = Store::open(":memory:").unwrap();
        let inner = brain();
        let brain = Scripted::new(move |agent, subject, user, schema| {
            if agent == Agent::Analyst && subject != "CHIPA" {
                return Ok(
                    json!({"evidence": 0, "catalyst": "none", "thesis": "Nothing new.", "upside": 2, "kill": "n/a"}),
                );
            }
            inner.ask(agent, subject, "", user, schema)
        });
        let report = run(&store, Some(&brain), &fixture(), AT, 240.0).unwrap();
        let buys: Vec<&str> = report
            .decisions
            .iter()
            .filter(|d| d.kind == "BUY")
            .map(|d| d.symbol.as_str())
            .collect();
        assert_eq!(buys, ["CHIPA"]);
        assert_eq!(store.load().unwrap().pending.len(), 1);
    }

    #[test]
    fn broken_and_failed_skeptics_are_excluded_from_orders() {
        for fail in [false, true] {
            let store = Store::open(":memory:").unwrap();
            let inner = brain();
            let brain = Scripted::new(move |agent, subject, user, schema| {
                if agent == Agent::Skeptic && subject == "CHIPA" {
                    if fail {
                        anyhow::bail!("skeptic unavailable");
                    }
                    return Ok(json!({"objection": "Unconfirmed earnings beat.",
                        "priced_in": false, "verdict": "broken"}));
                }
                inner.ask(agent, subject, "", user, schema)
            });
            let report = run(&store, Some(&brain), &fixture(), AT, 0.0).unwrap();
            assert!(
                report
                    .cards
                    .iter()
                    .any(|c| c.symbol == "CHIPA" && c.case.is_some())
            );
            assert!(!store.load().unwrap().pending.contains_key("CHIPA"));
        }
    }

    #[test]
    fn the_manager_can_decline_all_replacements_and_keep_cash() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            engine: ENGINE.into(),
            ..State::default()
        };
        state.positions.insert("OLDA".into(), held("OLDA"));
        store.save(&state).unwrap();
        let inner = brain();
        let brain = Scripted::new(move |agent, subject, user, schema| {
            if agent == Agent::Manager && subject == "purchases" {
                assert_eq!(schema["properties"]["buys"]["minItems"], 0);
                return Ok(json!({"buys": []}));
            }
            inner.ask(agent, subject, "", user, schema)
        });
        let report = run(&store, Some(&brain), &fixture(), AT, 0.0).unwrap();
        let mut state = store.load().unwrap();
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending["OLDA"].side, "SELL");
        assert!(report.problems.is_empty());
        let quotes = [(
            "OLDA".into(),
            Quote {
                bars: vec![Bar {
                    at: AT + 86400.0,
                    open: 50.0,
                    close: 50.0,
                    volume: 1.0e6,
                }],
                actions: Vec::new(),
                instrument_type: Some("EQUITY".into()),
            },
        )]
        .into();
        broker::settle(&store, &mut state, &quotes, AT + 90000.0).unwrap();
        assert!(state.positions.is_empty());
        assert!(state.cash > 0.0);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn pending_orders_are_checked_against_their_original_report() {
        let store = Store::open(":memory:").unwrap();
        let report = run(&store, Some(&brain()), &fixture(), AT, 0.0).unwrap();
        let mut state = store.load().unwrap();
        assert!(
            validate_pending(&store, &mut state, AT + 1.0)
                .unwrap()
                .is_empty()
        );
        let mut broken = report.clone();
        broken
            .cards
            .iter_mut()
            .find(|c| c.symbol == "CHIPA")
            .unwrap()
            .rebuttal
            .as_mut()
            .unwrap()
            .verdict = "broken".into();
        store
            .put_report(DAY, AT, &serde_json::to_string(&broken).unwrap())
            .unwrap();
        state.pending.insert(
            "ORPHAN".into(),
            Order {
                side: "BUY".into(),
                at: AT,
                ..Order::default()
            },
        );
        state.pending.insert(
            "EXIT".into(),
            Order {
                side: "SELL".into(),
                at: AT,
                ..Order::default()
            },
        );
        assert_eq!(
            validate_pending(&store, &mut state, AT + 2.0).unwrap(),
            ["CHIPA", "ORPHAN"]
        );
        assert_eq!(state.pending["EXIT"].side, "SELL");
        assert!(state.pending.contains_key("CHIPB"));
        assert!(
            validate_pending(&store, &mut state, AT + 3.0)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store
                .events(10)
                .unwrap()
                .iter()
                .filter(|e| e.1 == "cancelled")
                .count(),
            2
        );
    }

    #[test]
    fn entry_citation_is_recovered_without_treating_it_as_fresh_news() {
        let store = Store::open(":memory:").unwrap();
        let report = run(&store, Some(&brain()), &fixture(), AT, 0.0).unwrap();
        let evidence = entry_evidence(&store, "CHIPA", AT + 86400.0)
            .unwrap()
            .unwrap();
        assert_eq!(
            evidence.title,
            report.cards[0].case.as_ref().unwrap().evidence
        );
        assert!(entry_evidence(&store, "CHIPA", AT - 1.0).unwrap().is_none());
    }

    #[test]
    fn unsupported_exit_checks_keep_the_holding() {
        let store = Store::open(":memory:").unwrap();
        let mut state = State {
            cash: 0.0,
            engine: ENGINE.into(),
            ..State::default()
        };
        state.positions.insert("OLDA".into(), held("OLDA"));
        store.save(&state).unwrap();
        let inner = brain();
        let brain = Scripted::new(move |agent, subject, user, schema| {
            if subject == "exit:OLDA" {
                return Ok(json!({
                    "approved":false, "source":"none", "evidence":0, "quote":"",
                    "reason":"Date arithmetic is wrong; the entry thesis is not disproved."
                }));
            }
            inner.ask(agent, subject, "", user, schema)
        });
        let report = run(&store, Some(&brain), &fixture(), AT, 0.0).unwrap();
        assert!(!report.exit_checks["OLDA"].approved);
        assert!(store.load().unwrap().pending.is_empty());
        assert!(
            report
                .decisions
                .iter()
                .any(|d| d.symbol == "OLDA" && d.kind == "KEEP")
        );
    }

    #[test]
    fn old_pending_exits_are_reviewed_once_without_rewriting_history() {
        let store = Store::open(":memory:").unwrap();
        let mut initial = State {
            cash: 0.0,
            engine: ENGINE.into(),
            ..State::default()
        };
        for symbol in ["OLDA", "OLDB"] {
            initial.positions.insert(symbol.into(), held(symbol));
        }
        store.save(&initial).unwrap();
        let report = run(&store, Some(&brain()), &fixture(), AT, 0.0).unwrap();
        let original = store.reports(1).unwrap();
        let mut state = store.load().unwrap();
        for order in state.pending.values_mut().filter(|o| o.side == "SELL") {
            order.exit_checked = false;
        }
        let inner = brain();
        let reviewer = Scripted::new(move |agent, subject, user, schema| {
            if subject == "exit:OLDA" {
                return Ok(json!({
                    "approved":false, "source":"none", "evidence":0, "quote":"",
                    "reason":"The proposal misattributes entry-day facts."
                }));
            }
            inner.ask(agent, subject, "", user, schema)
        });
        let checks = audit_pending_exits(&store, Some(&reviewer), &mut state, AT + 1.0).unwrap();
        assert!(!checks["OLDA"].approved);
        assert!(checks["OLDB"].approved);
        assert!(!state.pending.contains_key("OLDA"));
        assert!(state.pending["OLDB"].exit_checked);
        assert_eq!(store.reports(1).unwrap(), original);
        assert_eq!(state.positions, store.load().unwrap().positions);
        assert!(store.fills(100).unwrap().is_empty());
        assert_eq!(report.day, DAY);
        assert!(
            audit_pending_exits(&store, Some(&reviewer), &mut state, AT + 2.0)
                .unwrap()
                .is_empty()
        );
        assert_eq!(reviewer.count(Agent::Manager), 2);
        let remembered = memory(&store, DAY, AT + 2.0).unwrap();
        assert!(
            remembered
                .reviews
                .iter()
                .any(|r| r.contains("Cancelled pending sell of OLDA"))
        );
        assert!(
            remembered
                .reviews
                .iter()
                .any(|r| r.contains("misattributes entry-day facts"))
        );
        assert!(memory(&store, DAY, AT).unwrap().reviews.is_empty());
        assert_eq!(
            store.order_reviews(AT + 2.0, Some("OLDA")).unwrap().len(),
            1
        );
        assert!(
            store
                .order_reviews(AT + 2.0, Some("OLD"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn sector_tape_is_an_explicitly_partial_same_session_sample() {
        let a = stock("A", "Technology", "Semiconductors", -50.0);
        let b = stock("B", "Technology", "Semiconductors", 90.0);
        let current = bars(51.0, 1.0e6);
        let session = current.last().unwrap().at;
        let mut stale = current.clone();
        stale.bars.pop();
        let quotes = [("A".into(), current), ("B".into(), stale)].into();
        let line = session_tape(&[&a, &b], &quotes, Some(session));
        assert!(line.contains("1 of 2 eligible stocks"));
        assert!(line.contains("not whole-sector breadth"));
        assert!(line.contains("A +2.0%"));
        assert!(!line.contains("B +90.0%"));
        let empty = session_tape(&[&a, &b], &BTreeMap::new(), Some(session));
        assert!(empty.contains("No session-verified stocks"));
    }

    struct Keyword;
    impl Reader for Keyword {
        fn read(&self, texts: &[String]) -> Result<Vec<crate::sentiment::Tone>> {
            Ok(texts
                .iter()
                .map(|t| {
                    let (label, score) = if t.starts_with("CHIPF") {
                        ("positive", 0.9)
                    } else if t.starts_with("CHIPA") {
                        ("negative", -0.9)
                    } else {
                        ("neutral", 0.0)
                    };
                    crate::sentiment::Tone {
                        label: label.into(),
                        score,
                    }
                })
                .collect())
        }
    }

    #[test]
    fn finbert_tones_every_headline_and_moves_the_screen() {
        let store = Store::open(":memory:").unwrap();
        let brain = brain();
        let report = run_with(&store, Some(&brain), Some(&Keyword), &fixture(), AT, 240.0).unwrap();
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(
            report.funnel.headlines_read, 9,
            "one headline per screened stock"
        );
        let card = |symbol: &str| report.cards.iter().find(|c| c.symbol == symbol).unwrap();
        assert_eq!(card("CHIPF").headlines[0].tone, "positive");
        assert_eq!(card("CHIPA").headlines[0].tone, "negative");
        let item = |symbol: &str| {
            report
                .buzz
                .iter()
                .find(|b| b.listing.symbol == symbol)
                .unwrap()
        };
        assert!(item("CHIPF").news_tone.unwrap() > 0.0);
        // Good news lifts the least-moved chip stock above its neighbour.
        assert!(item("CHIPF").score > item("CHIPE").score);
        let asked = brain.asked.borrow();
        let scout = asked.iter().find(|a| a.0 == Agent::Scout).unwrap();
        assert!(scout.2.contains(
            "by FinBERT, a financial sentiment model: 0 positive, 0 negative, 1 neutral"
        ));
        let analyst = asked
            .iter()
            .find(|a| a.0 == Agent::Analyst && a.1 == "CHIPF")
            .unwrap();
        assert!(analyst.2.contains("[FinBERT: positive +0.90]"));
        assert!(
            report
                .metrics
                .stages
                .iter()
                .any(|s| s.name.starts_with("FinBERT"))
        );
    }

    #[test]
    fn without_a_model_nothing_is_decided() {
        let store = Store::open(":memory:").unwrap();
        let report = run(&store, None, &fixture(), AT, 240.0).unwrap();
        assert!(report.decisions.is_empty());
        assert_eq!(report.problems.len(), 1);
        let state = store.load().unwrap();
        assert!(state.pending.is_empty());
        assert_eq!(state.health["status"], "degraded");
        assert_eq!(store.equity_curve().unwrap().len(), 1);
    }

    #[test]
    fn a_failing_strategist_falls_back_to_the_scouts_heat() {
        let store = Store::open(":memory:").unwrap();
        let inner = brain();
        let brain = Scripted::new(move |agent, subject, user, schema| {
            if agent == Agent::Strategist {
                anyhow::bail!("timeout");
            }
            inner.ask(agent, subject, "", user, schema)
        });
        let report = run(&store, Some(&brain), &fixture(), AT, 240.0).unwrap();
        assert_eq!(report.focus.sectors[0], "chips");
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("Strategist failed"))
        );
        assert_eq!(store.load().unwrap().health["status"], "degraded");
    }

    #[test]
    fn the_tape_summarises_a_sector() {
        let a = stock("A", "", "", 4.0);
        let b = stock("B", "", "", -1.0);
        let c = stock("C", "", "", 1.0);
        assert_eq!(
            tape(&[&a, &b, &c]),
            "3 stocks, median move +1.0%, 66% rose. Biggest gainers: A +4.0%, C +1.0%, B -1.0%"
        );
        assert_eq!(tape(&[]), "no eligible stocks");
    }
    // Exercise the production policy across a Friday ballot and Monday fills,
    // including the statement-independent momentum sleeve and persisted rechecks.
    #[test]
    fn stock_portfolio_friday_to_monday() {
        struct Tape {
            day: chrono::NaiveDate,
        }
        impl Feed for Tape {
            fn listings(&self) -> Result<Vec<Listing>> {
                let mut rows = vec![];
                for (i, sector) in ["Finance", "Health Care", "Industrials", "Consumer Staples"]
                    .iter()
                    .enumerate()
                {
                    for j in 0..3 {
                        rows.push(stock(&format!("AC{i}{j}"), sector, "", 3.));
                    }
                }
                rows.push(Listing {
                    symbol: "SPY".into(),
                    name: "Broad ETF".into(),
                    ..stock("SPY", "", "", 5.)
                });
                Ok(rows)
            }
            fn funds(&self) -> BTreeSet<String> {
                ["SPY".into()].into()
            }
            fn attention(&self) -> (BTreeMap<String, Attention>, Vec<SourceNote>) {
                Default::default()
            }
            fn histories(
                &self,
                symbols: &BTreeSet<String>,
            ) -> (BTreeMap<String, Quote>, BTreeMap<String, String>) {
                let mut q = bars(52., 3e6);
                let shift = crate::execution::timestamp(self.day, 30) as f64 - q.last().unwrap().at;
                for b in &mut q.bars {
                    b.at += shift;
                }
                (
                    symbols.iter().map(|s| (s.clone(), q.clone())).collect(),
                    BTreeMap::new(),
                )
            }
            fn windows(&self, state: &State) -> crate::execution::Prices {
                state
                    .pending
                    .keys()
                    .map(|s| {
                        (
                            s.clone(),
                            crate::execution::Window {
                                sell: Some(52.),
                                buy: Some(52.),
                                whole_only: false,
                            },
                        )
                    })
                    .collect()
            }
            fn ticker_news(&self, syms: &BTreeSet<String>) -> BTreeMap<String, Vec<Headline>> {
                fixture().ticker_news(syms)
            }
            fn topic_news(&self, q: &str) -> (Vec<Headline>, &'static str) {
                fixture().topic_news(q)
            }
        }
        let db = Store::open(":memory:").unwrap();
        let model = Scripted::new(|role, subject, user, schema| match role {
            Agent::Fundamental => Ok(
                json!({"beat_spy_pct":52,"excess_bps":80,"downside_bps":300,"quality":false,"thesis":"Price trend","invalidation":"Trend fails"}),
            ),
            Agent::Manager => {
                let rows = schema["properties"]["choices"]["items"]["properties"]["symbol"]["enum"]
                    .as_array()
                    .unwrap();
                Ok(
                    json!({"choices": rows.iter().map(|s|json!({"symbol":s,"sleeve":"momentum","weight_units":834,"reason":"Momentum","replaces":""})).collect::<Vec<_>>(),"note":"Diversified"}),
                )
            }
            Agent::Reviewer if subject == "holds" => Ok(json!({"reason":"No changes"})),
            Agent::Reviewer => {
                let mut answer = json!({});
                for name in schema["required"].as_array().unwrap() {
                    answer[name.as_str().unwrap()] =
                        json!({"approve":true,"basis":"trend","reason":"Confirmed trade"});
                }
                Ok(answer)
            }
            _ => brain().ask(role, subject, "", user, schema),
        });
        let friday = crate::execution::date(AT);
        let report = run(&db, Some(&model), &Tape { day: friday }, AT, 0.).unwrap();
        crate::verify::check_targets(&db.load().unwrap(), &report).unwrap();
        let mut untrusted = db.load().unwrap();
        untrusted.pending.values_mut().next().unwrap().target_bps = Some(2000);
        assert!(crate::verify::check_targets(&untrusted, &report).is_err());
        let before = db.load().unwrap();
        let rehearsal = crate::verify::preview(&before, &report).unwrap();
        assert_eq!(rehearsal["fills"], 12);
        assert!(rehearsal["cost"].as_f64().unwrap() > 1.9);
        assert_eq!(before, db.load().unwrap());
        assert_eq!(report.research.plan.unwrap().cash_bps, 0);
        assert_eq!(db.load().unwrap().pending.len(), 12);
        assert_eq!(db.fill_count().unwrap(), 0);
        let monday = crate::calendar::next(friday);
        run(
            &db,
            Some(&model),
            &Tape { day: monday },
            AT + 3. * 86400.,
            0.,
        )
        .unwrap();
        let result = db.load().unwrap();
        assert_eq!(result.positions.len(), 12);
        assert!(!result.positions.contains_key("SPY"));
        assert!(result.cash >= 0. && result.cash < 1.);
        assert_eq!(db.fill_count().unwrap(), 12);
        assert_eq!(crate::outcomes::summary(&db).unwrap()["recorded"], 24);
        assert!(
            db.fills(12).unwrap().iter().all(|f| f.at
                == crate::execution::timestamp(monday, 45) as f64
                && f.signal_at == AT)
        );
    }
}
