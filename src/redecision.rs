//! Repeat the latest evening decision from recorded company files and news.
//! No order settlement, current listing, current attention, or post-cutoff observations.
use crate::{
    agents::{self, Card, Facts, ScoutBrief},
    committee,
    config::{HEADLINE_DAYS, HEADLINES_PER_STOCK, MAX_FOCUS, NEWSBOOK_MEMORY, SCOUT_HEADLINES},
    desk::{self, Report},
    execution, fundamentals,
    llm::{Brain, map_questions},
    market,
    metrics::{Lap, Metrics},
    models::Agent,
    sectors::{self, SECTORS},
    store::{self, Store},
};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, time::Instant};

/// Rebuild affected sector samples only from dated listings in the archive.
/// Never reuse a breadth figure that still assigns a moved company to its old group.
fn refresh_sectors(report: &mut Report) {
    let mut changed = std::collections::BTreeSet::new();
    for card in &mut report.cards {
        let sector = report
            .buzz
            .iter()
            .find(|b| b.listing.symbol == card.symbol)
            .map(|b| sectors::sector_of(&b.listing))
            .or_else(|| {
                SECTORS
                    .iter()
                    .find(|s| s.tickers.contains(&card.symbol.as_str()))
            });
        if let Some(s) = sector
            && s.id != card.sector
        {
            changed.insert(std::mem::replace(&mut card.sector, s.id.into()));
            changed.insert(s.id.into());
        }
    }
    for id in changed {
        let sample = report
            .buzz
            .iter()
            .filter(|b| {
                b.session_at
                    .is_some_and(|at| market::day_of(at) == report.day)
                    && sectors::sector_of(&b.listing).id == id
            })
            .map(|b| &b.listing)
            .collect::<Vec<_>>();
        let text = if sample.is_empty() {
            "No dated sample after reclassification".to_owned()
        } else {
            format!(
                "{} archived screen sample only. {}",
                report.day,
                desk::tape(&sample)
            )
        };
        for c in report.cards.iter_mut().filter(|c| c.sector == id) {
            c.sector_tape.clone_from(&text);
        }
        report.tapes.insert(id, text);
    }
}

fn saved(store: &Store, day: &str) -> Result<Report> {
    let (last, body) = store.reports(1)?.pop().context("missing saved decision")?;
    let mut report: Report = serde_json::from_str(&body)?;
    ensure!(
        last == day
            && report.day == day
            && market::day_of(
                market::last_settled(
                    chrono::DateTime::from_timestamp(report.at as i64, 0).context("bad cutoff")?
                )
                .timestamp() as f64
            ) == day,
        "must repeat the most recent recorded exchange session"
    );
    let state = store.load()?;
    ensure!(
        (state.last_at - report.at).abs() < 1e-5
            && state.pending.values().all(|o| o.at == report.at),
        "ledger advanced beyond this decision"
    );
    refresh_sectors(&mut report);
    Ok(report)
}

fn snapshot(store: &Store, day: &str) -> Result<Report> {
    let mut report = saved(store, day)?;
    let since = store::days_before(day, HEADLINE_DAYS);
    // Recover other sectors from that session's actual screened equities only.
    for b in &report.buzz {
        let listing = &b.listing;
        let sym = &listing.symbol;
        if report.cards.iter().any(|c| &c.symbol == sym)
            || b.session_at.is_none_or(|at| market::day_of(at) != day)
            || market::ineligible(listing, &std::collections::BTreeSet::new()).is_some()
            || report.cards.len() >= 34
        {
            continue;
        }
        let sector = sectors::sector_of(listing).id;
        if report.cards.iter().filter(|c| c.sector == sector).count() >= 4 {
            continue;
        }
        report.cards.push(Card {
            symbol: sym.clone(),
            name: listing.company(),
            sector: sector.into(),
            sector_tape: report.tapes.get(sector).cloned().unwrap_or_default(),
            facts: Facts {
                price: listing.price,
                market_cap: listing.market_cap,
                session_dates: vec![day.into()],
                change_1d: listing.change,
                relative_volume: b.relative_volume,
                reddit: b.attention.reddit,
                reddit_before: b.attention.reddit_before,
                trending: b.attention.trending.clone(),
                buzz: b.score,
                ..Facts::default()
            },
            headlines: store.research_headlines(sym, &since, HEADLINES_PER_STOCK)?,
            ..Card::default()
        });
    }
    for card in &mut report.cards {
        card.headlines
            .retain(|h| h.day.as_str() <= day && h.published <= report.at);
        card.case = None;
        card.rebuttal = None;
    }
    report.decisions.clear();
    report.exit_checks.clear();
    report.note.clear();
    report.problems.clear();
    report.newsbook.clear();
    report.metrics = Metrics {
        trading: report.metrics.trading,
        ..Metrics::default()
    };
    report.funnel.candidates = report.cards.iter().filter(|c| c.holding.is_none()).count();
    report.funnel.headlines = report.cards.iter().map(|c| c.headlines.len()).sum();
    report.research = committee::Research {
        replay: true,
        ..committee::Research::default()
    };
    Ok(report)
}

/// Reconstruct the candidate set without today's listing or attention feeds.
/// Reports from before universe capture can supply only a biased subset.
pub fn screened_snapshot(store: &Store, day: &str) -> Result<Report> {
    let mut report = snapshot(store, day)?;
    let held = store
        .load()?
        .positions
        .into_keys()
        .collect::<std::collections::BTreeSet<_>>();
    let cutoff = day.parse()?;
    let mut listings: BTreeMap<_, _> = store
        .universe(day)?
        .into_iter()
        .map(|l| (l.symbol.clone(), l))
        .collect();
    let subset = listings.is_empty();
    if subset {
        for (d, body) in store.reports(60)? {
            if d.as_str() > day {
                continue;
            }
            let prior: Report = serde_json::from_str(&body)?;
            for b in prior.buzz {
                if prior.at <= report.at
                    && b.session_at.is_some_and(|at| at <= report.at)
                    && market::ineligible(&b.listing, &std::collections::BTreeSet::new()).is_none()
                {
                    listings
                        .entry(b.listing.symbol.clone())
                        .or_insert(b.listing);
                }
            }
        }
    }
    let mut symbols = held.clone();
    symbols.extend(listings.keys().cloned());
    symbols.insert("SPY".into());
    let (mut quotes, errors) = market::histories(&symbols);
    if let Some(e) = errors.get("SPY") {
        anyhow::bail!("benchmark history: {e}");
    }
    quotes.retain(|s, q| {
        q.bars.retain(|b| execution::date(b.at) <= cutoff);
        q.actions.retain(|a| a.date <= report.at);
        s == "SPY"
            || held.contains(s)
            || q.last().is_some_and(|b| {
                b.close >= crate::config::MIN_PRICE
                    && b.close * b.volume >= crate::config::MIN_DOLLAR_VOLUME
            })
    });
    let mut screen = crate::risk::Screen::build(&quotes, cutoff, &held)?;
    let mut names = held.clone();
    let since = store::days_before(day, HEADLINE_DAYS);
    let mut cards = vec![];
    for c in &report.cards {
        if held.contains(&c.symbol) {
            cards.push(c.clone());
        }
    }
    for s in screen
        .leaders
        .iter()
        .chain(report.cards.iter().map(|c| &c.symbol))
    {
        if names.len() >= held.len() + 24 {
            break;
        }
        if screen.ceiling(s) == 0 || !names.insert(s.clone()) {
            continue;
        }
        let l = &listings[s];
        let sector = sectors::sector_of(l).id;
        let mut c = report
            .cards
            .iter()
            .find(|c| &c.symbol == s)
            .cloned()
            .unwrap_or_else(|| Card {
                symbol: s.clone(),
                name: l.company(),
                sector: sector.into(),
                sector_tape: report.tapes.get(sector).cloned().unwrap_or_default(),
                ..Card::default()
            });
        c.headlines = store.research_headlines(s, &since, HEADLINES_PER_STOCK)?;
        c.headlines
            .retain(|h| h.day.as_str() <= day && h.published <= report.at);
        let mut f = desk::facts(
            Some(l),
            quotes.get(s),
            None,
            c.facts.buzz,
            c.facts.overnight.clone(),
        );
        f.reddit = c.facts.reddit;
        f.reddit_before = c.facts.reddit_before;
        f.trending = c.facts.trending;
        c.facts = f;
        cards.push(c);
    }
    ensure!(
        held.iter().all(|s| cards.iter().any(|c| c.symbol == *s)),
        "missing held company"
    );
    report.sources.push(crate::buzz::SourceNote {
        name: "Historical stock screen".into(),
        ok: true,
        detail: format!(
            "{} aligned through {day} from {} archived {}. {} history errors.",
            screen.evaluated,
            listings.len(),
            if subset {
                "attention names with last observed market caps"
            } else {
                "eligible listings"
            },
            errors.len()
        ),
    });
    screen.restrict(&names);
    report.research.screen = screen;
    report.research.recent_fills = crate::cadence::recent(store, day)?;
    report.research.prior_results = crate::outcomes::evidence(store, day)?;
    report.cards = cards;
    report.funnel.candidates = names.len() - held.len();
    report.funnel.headlines = report.cards.iter().map(|c| c.headlines.len()).sum();
    Ok(report)
}

/// Publishing a changed pending book is allowed only before the first fill window.
pub fn check_window(day: &str) -> Result<()> {
    let deadline = execution::timestamp(crate::calendar::next(day.parse()?), 35) as f64;
    ensure!(store::now() < deadline, "execution window already began");
    Ok(())
}

/// Repeat the last two roles with the original forecasts and issuer evidence.
/// The archive keeps the original ballot. Only new manager and reviewer calls
/// count towards this run's timings.
pub fn revote(store: &Store, brain: &dyn Brain, day: &str, cash_only: bool) -> Result<Report> {
    let started = Instant::now();
    let mut report = saved(store, day)?;
    let mut state = store.load()?;
    let deadline = execution::timestamp(crate::calendar::next(day.parse()?), 35) as f64;
    ensure!(
        store::now() < deadline,
        "cannot replace a decision after the execution window begins"
    );
    ensure!(
        state.decided_session == day
            && report.research.plan.is_some()
            && report
                .cards
                .iter()
                .all(|c| report.research.forecasts.contains_key(&c.symbol))
            && report
                .research
                .financials
                .values()
                .all(|f| f.filed < execution::date(report.at)
                    && f.newer_quarter
                        .as_ref()
                        .is_none_or(|q| q.filed < execution::date(report.at))),
        "a complete dated portfolio and forecasts are required"
    );
    let prior = store.calls(day)?;
    report.research.reused_calls = prior
        .iter()
        .filter(|c| c.agent != "manager" && c.agent != "reviewer")
        .count();
    ensure!(
        report.research.reused_calls > 0,
        "missing prior transcripts"
    );
    report.research.replay = true;
    report.research.cash_only = cash_only;
    if cash_only {
        crate::verify::check_targets(&state, &report)?;
        ensure!(
            report
                .research
                .plan
                .as_ref()
                .is_some_and(|p| p.free_cash_bps() >= 10 && !p.cash_reviewed)
                && prior.iter().all(|c| c.subject != "cash"),
            "no unreviewed residual cash"
        );
    }
    let prior_plan = report.research.plan.take();
    report.decisions.clear();
    report.note.clear();
    report.metrics = Metrics {
        trading: report.metrics.trading,
        ..Metrics::default()
    };
    let before = state.clone();
    state.pending.clear();
    for a in [Agent::Manager, Agent::Reviewer] {
        report.models.insert(a.name().into(), brain.model_name(a));
    }
    let stage = Lap::start("review saved forecasts and correct portfolio targets");
    if cash_only {
        committee::complete(
            brain,
            &mut state,
            &mut report,
            prior_plan.context("no prior ballot")?,
        )?;
    } else {
        committee::vote(brain, &mut state, &mut report)?;
    }
    report.metrics.stages.push(stage.end());
    ensure!(
        store.load()? == before && store::now() < deadline,
        "ledger or trading window advanced during review"
    );
    desk::finish(store, &mut state, report, Some(brain), started)
}

pub fn run(store: &Store, brain: &dyn Brain, day: &str, for_account: bool) -> Result<Report> {
    if for_account {
        check_window(day)?;
    }
    let started = Instant::now();
    let mut report = screened_snapshot(store, day)?;
    let mut state = store.load()?;
    let before = state.clone();
    let n = store.fill_count()?;
    let curve = store.equity_curve()?;
    state.pending.clear();
    for a in Agent::ALL {
        report.models.insert(a.name().into(), brain.model_name(a));
    }
    let stage = Lap::start("recover saved sector and issuer evidence");
    let mut briefs = vec![];
    for sector in SECTORS {
        let id = sector.id;
        let headlines = store
            .headlines(
                &format!("sector:{id}"),
                &store::days_before(day, 2),
                SCOUT_HEADLINES,
            )?
            .into_iter()
            .filter(|h| h.day.as_str() <= day && h.published <= report.at)
            .map(|h| h.title)
            .collect();
        briefs.push(ScoutBrief {
            day: day.into(),
            sector: id.into(),
            headlines,
            tape: report.tapes.get(id).cloned().unwrap_or_default(),
            names: report
                .buzz
                .iter()
                .filter(|b| sectors::sector_of(&b.listing).id == id)
                .take(6)
                .map(|b| format!("{} {:+.1}% on {day}", b.listing.symbol, b.listing.change))
                .collect(),
            history: store.sector_history(id, day, NEWSBOOK_MEMORY)?,
            ..ScoutBrief::default()
        });
    }
    for result in map_questions(brain, &briefs, agents::scout) {
        report.newsbook.push(result?);
    }
    report.newsbook.sort_by_key(|n| std::cmp::Reverse(n.heat));
    let mut held = BTreeMap::<String, Vec<String>>::new();
    for p in state.positions.values() {
        held.entry(
            report
                .cards
                .iter()
                .find(|c| c.symbol == p.symbol)
                .map_or_else(|| p.sector.clone(), |c| c.sector.clone()),
        )
        .or_default()
        .push(p.symbol.clone());
    }
    report.focus = agents::strategist(
        brain,
        day,
        &report.newsbook,
        &report.tapes,
        &held,
        &store.journal_kind("FOCUS", day, 5)?,
        MAX_FOCUS,
    )?;
    report.metrics.stages.push(stage.end());
    let stage = Lap::start("reclassify saved news and debate the portfolio");
    let labels = map_questions(brain, &report.cards, |b, c| {
        if c.headlines.is_empty() {
            return Ok(vec![]);
        }
        agents::classify(b, &c.symbol, &c.name, &c.headlines)
    });
    for (card, result) in report.cards.iter_mut().zip(labels) {
        for (id, label, buzz) in result? {
            if let Some(h) = card.headlines.iter_mut().find(|h| h.id == id) {
                h.label = label;
                h.buzz = buzz;
            }
        }
    }
    desk::debate(brain, &mut report, 0., started);
    report.metrics.stages.push(stage.end());
    let stage = Lap::start("dated annual statements and independent review");
    let symbols: Vec<_> = report.cards.iter().map(|c| c.symbol.clone()).collect();
    report
        .research
        .set_files(fundamentals::research(&symbols, execution::date(report.at)));
    committee::decide(brain, &mut state, &mut report)?;
    report.metrics.stages.push(stage.end());
    ensure!(
        state.positions == before.positions
            && state.cash == before.cash
            && state.dividends == before.dividends
            && state.corporate_actions == before.corporate_actions
            && state.realized_pnl == before.realized_pnl
            && n == store.fill_count()?
            && curve == store.equity_curve()?,
        "historical accounting changed"
    );
    ensure!(store.load()? == before, "ledger changed during rerun");
    if for_account {
        check_window(day)?;
    }
    desk::finish(store, &mut state, report, Some(brain), started)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_wrong_day_and_advanced_book() {
        let db = Store::open(":memory:").unwrap();
        let day = "2026-12-11";
        let at = 1_797_025_436.;
        let report = Report {
            at,
            day: day.into(),
            ..Report::default()
        };
        db.put_report(day, at, &serde_json::to_string(&report).unwrap())
            .unwrap();
        assert!(snapshot(&db, day).is_err());
        let mut state = db.load().unwrap();
        state.last_at = at;
        db.save(&state).unwrap();
        assert!(snapshot(&db, day).is_ok());
        assert!(snapshot(&db, "2026-12-10").is_err());
    }
}
