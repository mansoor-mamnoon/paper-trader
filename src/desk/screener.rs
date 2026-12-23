//! A missing bulk screener must never turn yesterday's quotes into today's.
//! Use a recent full screen only for membership, names and a share-count estimate.
mod directory;

use super::{Feed, Listing, Quote, Report, Store};
use crate::{calendar, execution::date, progress};
use anyhow::{Result, ensure};
use chrono::NaiveDate;
use std::collections::{BTreeMap, BTreeSet};

fn previous(mut day: NaiveDate) -> NaiveDate {
    loop {
        day = day.pred_opt().expect("valid session");
        if calendar::trading(day) {
            return day;
        }
    }
}

fn membership(store: &Store, day: NaiveDate) -> Result<Option<(NaiveDate, Vec<Listing>)>> {
    let oldest = (0..5).fold(day, |d, _| previous(d));
    for (saved, body) in store.reports(7)? {
        let source = saved.parse::<NaiveDate>()?;
        if source >= day || source < oldest || !calendar::trading(source) {
            continue;
        }
        let r: Report = serde_json::from_str(&body)?;
        // Never compound exclusions or carry forward an estimated market cap.
        if r.day != saved || r.listing_source_day.is_some() || r.funnel.listed < 3000 {
            continue;
        }
        let rows = store.universe(&saved)?;
        if rows.len() >= 500
            && rows.len() == r.funnel.eligible
            && rows
                .iter()
                .map(|l| &l.symbol)
                .collect::<BTreeSet<_>>()
                .len()
                == rows.len()
        {
            return Ok(Some((source, rows)));
        }
    }
    Ok(None)
}

fn reprice(
    l: &Listing,
    q: &Quote,
    source: NaiveDate,
    day: NaiveDate,
    prior: NaiveDate,
) -> Option<Listing> {
    let [.., prev, now] = q.bars.as_slice() else {
        return None;
    };
    if !q.is_stock()
        || date(now.at) != day
        || date(prev.at) != prior
        || ![now.close, prev.close, now.volume, l.market_cap, l.price]
            .iter()
            .all(|v| v.is_finite() && *v > 0.)
        || q.actions
            .iter()
            .any(|a| a.kind == "splits" && date(a.date) >= source && date(a.date) <= day)
    {
        return None;
    }
    // Nasdaq can still show the preceding close when the snapshot is
    // taken. Only the share-count estimate uses this historical price.
    let matches = |d| {
        q.bars
            .iter()
            .rev()
            .find(|b| date(b.at) == d)
            .is_some_and(|b| (b.close / l.price - 1.).abs() <= 0.005)
    };
    if !matches(source) && (source == day || !matches(previous(source))) {
        return None;
    }
    Some(Listing {
        price: now.close,
        volume: now.volume,
        change: 100. * (now.close / prev.close - 1.),
        market_cap: l.market_cap / l.price * now.close,
        ..l.clone()
    })
}

pub(super) fn recover(
    store: &Store,
    feed: &dyn Feed,
    report: &mut Report,
    cache: &mut BTreeMap<String, Quote>,
    error: &anyhow::Error,
) -> Result<Vec<Listing>> {
    let day = report.day.parse()?;
    let prior = previous(day);
    let (source, rows) = if let Some(snapshot) = membership(store, day)? {
        snapshot
    } else {
        progress::log("No recent direct Nasdaq screen. Checking current exchange directories");
        (day, directory::listings(store, day)?)
    };
    progress::log(&format!(
        "Nasdaq screener unavailable ({error}). Checking {} stocks from {source} against {day} daily bars",
        rows.len()
    ));
    let names = rows.iter().map(|l| l.symbol.clone()).collect();
    let (mut prices, _) = feed.histories(&names);
    for q in prices.values_mut() {
        q.bars.retain(|b| date(b.at) <= day);
    }
    let fresh: Vec<_> = rows
        .iter()
        .filter_map(|l| reprice(l, prices.get(&l.symbol)?, source, day, prior))
        .collect();
    ensure!(
        fresh.len() * 10 >= rows.len() * 9,
        "only {}/{} stocks from {source} have validated prices for {day} (90% required)",
        fresh.len(),
        rows.len()
    );
    let note = if source == day {
        format!(
            "Nasdaq screener unavailable ({error}). Validated {}/{} stocks from Nasdaq Trader directories against CompaniesMarketCap and {day} Yahoo bars. Stocks without a known classification are excluded.",
            fresh.len(),
            rows.len()
        )
    } else {
        format!(
            "Nasdaq screener unavailable ({error}). Updated {}/{} eligible stocks from {source} with {day} Yahoo closes and volume. Market caps use estimated share counts. New listings and newly eligible stocks may be missing.",
            fresh.len(),
            rows.len()
        )
    };
    progress::log(&note);
    report.problems.push(note);
    report.listing_source_day = Some(source);
    *cache = prices;
    Ok(fresh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        execution::timestamp,
        market::{Action, Bar},
    };

    #[test]
    fn refresh_uses_current_data_and_rejects_stale_or_incompatible_bars() {
        let day = "2026-12-17".parse().unwrap();
        let prior = previous(day);
        let old = Listing {
            price: 100.,
            market_cap: 10e9,
            volume: 12.,
            ..Listing::default()
        };
        let bar = |d, close| Bar {
            at: timestamp(d, 30) as f64,
            close,
            volume: 1_234_567.,
            ..Bar::default()
        };
        let mut q = Quote {
            instrument_type: Some("EQUITY".into()),
            bars: vec![bar(prior, 100.), bar(day, 110.)],
            actions: vec![],
        };
        let price = |q: &Quote| reprice(&old, q, prior, day, prior);
        // A new directory screen must match the current close, even if a stale
        // capitalization feed exactly matches the prior close.
        assert!(reprice(&old, &q, day, day, prior).is_none());
        let current = Listing {
            price: 110.,
            ..old.clone()
        };
        assert!(reprice(&current, &q, day, day, prior).is_some());
        let row = price(&q).unwrap();
        assert_eq!(
            (row.price, row.volume, row.market_cap),
            (110., 1_234_567., 11e9)
        );
        assert!((row.change - 10.).abs() < 1e-7);
        q.instrument_type = Some("ETF".into());
        assert!(price(&q).is_none());
        q.instrument_type = Some("EQUITY".into());
        q.bars[1].volume = 0.;
        assert!(price(&q).is_none());
        q.bars[1] = bar(prior, 110.);
        assert!(price(&q).is_none());
        q.bars[1] = bar(day, 110.);
        q.bars[0] = bar(previous(prior), 100.);
        assert!(price(&q).is_none());
        q.bars[0] = bar(prior, 50.);
        assert!(price(&q).is_none());
        q.bars[0] = bar(prior, 100.);
        q.actions.push(Action {
            kind: "splits".into(),
            date: q.bars[1].at,
            amount: None,
            numerator: Some(2.),
            denominator: Some(1.),
        });
        assert!(price(&q).is_none());
    }

    #[test]
    fn lagged_screener_price_does_not_erase_a_large_one_day_move() {
        let day = "2026-12-17".parse().unwrap();
        let source = previous(day);
        let l = Listing {
            price: 57.01,
            market_cap: 11_402_000_000.,
            ..Listing::default()
        };
        let bar = |d, close| Bar {
            at: timestamp(d, 30) as f64,
            close,
            volume: 1e6,
            ..Bar::default()
        };
        let mut q = Quote {
            instrument_type: Some("EQUITY".into()),
            bars: vec![
                bar(previous(source), 57.02),
                bar(source, 53.79),
                bar(day, 55.),
            ],
            actions: vec![],
        };
        let row = reprice(&l, &q, source, day, source).unwrap();
        assert_eq!(row.price, 55.);
        assert!((row.change - 100. * (55. / 53.79 - 1.)).abs() < 1e-8);
        q.bars[0].at = timestamp(previous(previous(source)), 30) as f64;
        assert!(reprice(&l, &q, source, day, source).is_none());
    }

    #[test]
    fn only_complete_prior_direct_snapshots_are_reused() {
        let store = Store::open(":memory:").unwrap();
        let rows: Vec<_> = (0..500)
            .map(|i| Listing {
                symbol: format!("STK{i}"),
                ..Listing::default()
            })
            .collect();
        let mut r = Report {
            day: "2026-12-11".into(),
            ..Report::default()
        };
        r.funnel.listed = 6500;
        r.funnel.eligible = rows.len();
        let save = |r: &Report| {
            store
                .put_report(&r.day, 0., &serde_json::to_string(r).unwrap())
                .unwrap();
        };
        let eligible = |d: &str| membership(&store, d.parse().unwrap()).unwrap().is_some();
        save(&r);
        assert!(!eligible("2026-12-14"));
        store.save_universe(&r.day, &rows).unwrap();
        assert!(!eligible("2026-12-11"));
        assert!(eligible("2026-12-18"));
        assert!(!eligible("2026-12-21"));
        r.listing_source_day = Some("2026-12-10".parse().unwrap());
        save(&r);
        assert!(!eligible("2026-12-14"));
    }
}
