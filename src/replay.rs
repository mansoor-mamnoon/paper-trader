//! Running the desk as of an earlier moment. Every source is cut at the cutoff so the
//! models see only what was known then: bars end at the last session before it, headlines
//! must have been published before it, and Reddit counts are the ones from a day earlier.
//! Trending lists have no history, so a replay goes without them.

use crate::buzz::{self, Attention, SourceNote};
use crate::config::MIN_MARKET_CAP;
use crate::desk::Feed;
use crate::market::{self, Listing, Quote};
use crate::news::{self, Headline};
use anyhow::{Result, bail};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// The public sources, cut at `cutoff` (epoch seconds).
#[derive(Debug)]
pub struct AsOf {
    pub cutoff: f64,
    cache: RefCell<BTreeMap<String, Quote>>,
    saved: Option<Vec<Listing>>,
}

impl AsOf {
    /// Reconstruct research after an interrupted decision, on a private copy.
    pub fn from_settlement(store: &crate::store::Store, day: &str) -> Result<Self> {
        let state = store.load()?;
        let now = chrono::DateTime::from_timestamp(state.last_at as i64, 0)
            .ok_or_else(|| anyhow::anyhow!("invalid settlement time"))?;
        anyhow::ensure!(
            market::day_of(market::last_settled(now).timestamp() as f64) == day
                && state.decided_session.as_str() < day
                && state.pending.is_empty(),
            "checkpoint must match the requested session and have no decision or pending orders"
        );
        let rows = store.universe(day)?;
        anyhow::ensure!(rows.len() >= 500, "missing or truncated saved stock list");
        let mut feed = Self::new(state.last_at);
        feed.saved = Some(rows);
        Ok(feed)
    }

    pub fn new(cutoff: f64) -> Self {
        AsOf {
            cutoff,
            cache: RefCell::new(BTreeMap::new()),
            saved: None,
        }
    }
}

/// Drop bars and corporate actions from after the cutoff.
pub fn truncate(mut quote: Quote, cutoff: f64) -> Option<Quote> {
    let last = market::last_settled(chrono::DateTime::from_timestamp(cutoff as i64, 0)?);
    quote.bars.retain(|b| b.at < last.timestamp() as f64);
    quote.actions.retain(|a| a.date < cutoff);
    (quote.bars.len() >= 21).then_some(quote)
}

/// Replace a listing's latest-session numbers with the last session before the cutoff.
pub fn rewind(listing: &mut Listing, quote: &Quote) -> bool {
    let (Some(last), Some(change)) = (quote.last(), quote.change(1)) else {
        return false;
    };
    listing.price = last.close;
    listing.change = change;
    listing.volume = last.volume;
    true
}

/// Keep only headlines published before the cutoff. Undated ones are dropped because
/// nothing shows they were known then.
pub fn published_before(items: Vec<Headline>, cutoff: f64) -> Vec<Headline> {
    items
        .into_iter()
        .filter(|h| h.published > 0.0 && h.published < cutoff)
        .collect()
}

/// Shift Reddit counts back a day and drop trending lists.
pub fn shift_attention(mut attention: BTreeMap<String, Attention>) -> BTreeMap<String, Attention> {
    for seen in attention.values_mut() {
        seen.reddit = seen.reddit_before;
        seen.reddit_before = 0;
        seen.trending.clear();
    }
    attention.retain(|_, seen| seen.reddit > 0);
    attention
}

impl AsOf {
    fn fetch(&self, symbols: &BTreeSet<String>) -> BTreeMap<String, String> {
        let missing: BTreeSet<String> = symbols
            .iter()
            .filter(|s| !self.cache.borrow().contains_key(*s))
            .cloned()
            .collect();
        let (quotes, mut errors) = market::histories(&missing);
        let mut cache = self.cache.borrow_mut();
        for (symbol, quote) in quotes {
            match truncate(quote, self.cutoff) {
                Some(quote) => {
                    cache.insert(symbol, quote);
                }
                None => {
                    errors.insert(symbol, "too few sessions before the cutoff".into());
                }
            }
        }
        errors
    }
}

impl Feed for AsOf {
    fn settled_replay(&self) -> bool {
        self.saved.is_some()
    }
    fn wall_clock(&self) -> Option<f64> {
        self.saved.as_ref().map(|_| self.cutoff)
    }
    fn statements(&self, symbols: &[String], day: &str) -> crate::fundamentals::CompanyFiles {
        if self.saved.is_some() {
            return crate::fundamentals::research(symbols, day.parse().expect("session date"));
        }
        crate::fundamentals::CompanyFiles::default()
    }
    fn cash_mergers(
        &self,
        state: &crate::store::State,
        quotes: &BTreeMap<String, Quote>,
        day: &str,
        at: f64,
    ) -> crate::cash_mergers::Discovery {
        crate::cash_mergers::discover(state, quotes, day, at.min(self.cutoff))
    }

    fn listings(&self) -> Result<Vec<Listing>> {
        if let Some(rows) = &self.saved {
            return Ok(rows.clone());
        }
        let mut rows = market::listings()?;
        // Only companies that could pass the screen need their history; the rest keep
        // today's numbers, which only ever fail them.
        let wanted: BTreeSet<String> = rows
            .iter()
            .filter(|l| market::is_company_stock(&l.name) && l.market_cap >= MIN_MARKET_CAP)
            .map(|l| l.symbol.clone())
            .collect();
        crate::progress::log(&format!(
            "replay: fetching history for {} companies",
            wanted.len()
        ));
        self.fetch(&wanted);
        let cache = self.cache.borrow();
        rows.retain_mut(|l| {
            !wanted.contains(&l.symbol) || cache.get(&l.symbol).is_some_and(|q| rewind(l, q))
        });
        if rows.len() < 1000 {
            bail!(
                "replay: only {} listings have history before the cutoff",
                rows.len()
            );
        }
        Ok(rows)
    }

    fn funds(&self) -> BTreeSet<String> {
        if self.saved.is_some() {
            // Already filtered by the exchange directory at the checkpoint.
            return BTreeSet::new();
        }
        market::fund_symbols()
    }

    fn attention(&self) -> (BTreeMap<String, Attention>, Vec<SourceNote>) {
        if self.saved.is_some() {
            return (BTreeMap::new(), vec![SourceNote {
                name:"Settlement replay".into(),ok:true,
                detail:"Archived eligible list, dated headlines and closing bars. Live popularity feeds excluded.".into(),
            }]);
        }
        let (attention, mut notes) = buzz::gather();
        notes.push(SourceNote {
            name: "Replay".into(),
            ok: true,
            detail: "Reddit counts from the day before; trending lists have no history and were left out".into(),
        });
        (shift_attention(attention), notes)
    }

    fn histories(
        &self,
        symbols: &BTreeSet<String>,
    ) -> (BTreeMap<String, Quote>, BTreeMap<String, String>) {
        let errors = self.fetch(symbols);
        let cache = self.cache.borrow();
        let quotes = symbols
            .iter()
            .filter_map(|s| cache.get(s).map(|q| (s.clone(), q.clone())))
            .collect();
        (quotes, errors)
    }

    fn ticker_news(&self, symbols: &BTreeSet<String>) -> BTreeMap<String, Vec<Headline>> {
        news::for_tickers(symbols)
            .into_iter()
            .map(|(s, items)| (s, published_before(items, self.cutoff)))
            .collect()
    }

    fn topic_news(&self, query: &str) -> (Vec<Headline>, &'static str) {
        let day = market::day_of(self.cutoff);
        let date = chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d").unwrap_or_default();
        let window = format!(
            "after:{} before:{}",
            date - chrono::Duration::days(3),
            date + chrono::Duration::days(1)
        );
        let (items, source) = news::for_topic_window(query, &window);
        (published_before(items, self.cutoff), source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::{Action, Bar};

    fn quote(n: usize) -> Quote {
        Quote {
            bars: (0..n)
                .map(|i| Bar {
                    at: i as f64 * 10.0,
                    open: 1.0,
                    close: 1.0 + i as f64,
                    volume: 100.0 + i as f64,
                })
                .collect(),
            actions: vec![Action {
                kind: "splits".into(),
                date: 1000.0,
                amount: None,
                numerator: Some(2.0),
                denominator: Some(1.0),
            }],
            instrument_type: Some("EQUITY".into()),
        }
    }

    #[test]
    fn replay_needs_the_exact_settled_day_and_frozen_list() {
        let store = crate::store::Store::open(":memory:").unwrap();
        let mut state = store.load().unwrap();
        let day = "2026-12-23";
        state.last_at = chrono::DateTime::parse_from_rfc3339("2026-12-24T01:47:41Z")
            .unwrap()
            .timestamp() as f64;
        state.decided_session = "2026-12-22".into();
        store.save(&state).unwrap();
        assert!(AsOf::from_settlement(&store, day).is_err());
        let saved: Vec<_> = (0..500)
            .map(|n| Listing {
                symbol: format!("S{n}"),
                ..Listing::default()
            })
            .collect();
        store.save_universe(day, &saved).unwrap();
        assert!(AsOf::from_settlement(&store, "2026-12-24").is_err());
        let replay = AsOf::from_settlement(&store, day).unwrap();
        assert!(replay.settled_replay());
        assert_eq!(replay.wall_clock(), Some(state.last_at));
        assert_eq!(replay.listings().unwrap(), saved);
        assert!(replay.attention().0.is_empty());
        assert!(!AsOf::new(state.last_at).settled_replay());
        state.decided_session = day.into();
        store.save(&state).unwrap();
        assert!(AsOf::from_settlement(&store, day).is_err());
    }

    #[test]
    fn nothing_after_the_cutoff_survives() {
        let base = chrono::DateTime::parse_from_rfc3339("2026-12-11T14:30:00Z")
            .unwrap()
            .timestamp() as f64;
        let mut history = quote(40);
        for (i, b) in history.bars.iter_mut().enumerate() {
            b.at = base + (i as f64 - 30.) * 86400.;
        }
        history.actions[0].date += base + 86400.;
        let cut = truncate(history, base + 3600.).unwrap();
        assert_eq!(cut.bars.len(), 30);
        assert!(cut.actions.is_empty());
        assert!(truncate(quote(40), 150.0).is_none());
        let mut listing = Listing::default();
        assert!(rewind(&mut listing, &cut));
        assert!((listing.price - 30.0).abs() < 1e-9);
        assert!((listing.volume - 129.0).abs() < 1e-9);
        assert!((listing.change - (30.0 / 29.0 - 1.0) * 100.0).abs() < 1e-9);
        let items = vec![
            Headline {
                title: "before".into(),
                published: 10.0,
                ..Headline::default()
            },
            Headline {
                title: "after".into(),
                published: 500.0,
                ..Headline::default()
            },
            Headline {
                title: "undated".into(),
                ..Headline::default()
            },
        ];
        let kept = published_before(items, 300.0);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].title, "before");
    }

    #[test]
    fn attention_moves_back_a_day() {
        let mut map = BTreeMap::new();
        map.insert(
            "A".to_string(),
            Attention {
                reddit: 50,
                reddit_before: 20,
                trending: vec!["Yahoo".into()],
            },
        );
        map.insert(
            "B".to_string(),
            Attention {
                reddit: 50,
                reddit_before: 0,
                trending: vec![],
            },
        );
        let shifted = shift_attention(map);
        assert_eq!(shifted.len(), 1);
        assert_eq!(shifted["A"].reddit, 20);
        assert!(shifted["A"].trending.is_empty());
    }
}
