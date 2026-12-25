//! Read-only validation shared by archived and current decisions.
use crate::{
    committee,
    desk::Report,
    models::Agent,
    portfolio::{MAX_NAMES, NAME, SECTOR, TOTAL},
    store::{State, Store},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn read(path: &str) -> Result<Store> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    ensure!(
        db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? == "ok",
        "database integrity failure"
    );
    Ok(Store { db })
}

pub fn check_targets(state: &State, r: &Report) -> Result<()> {
    let plan = r.research.plan.as_ref().context("no portfolio plan")?;
    r.research.screen.audit(plan, &r.day)?;
    let current = if plan.balanced_weights {
        crate::portfolio::current
    } else {
        crate::portfolio::legacy_current
    };
    let mut names = BTreeSet::new();
    let mut totals = BTreeMap::new();
    let mut issuers = BTreeMap::new();
    let mut orders = BTreeSet::new();
    let mut invested = 0;
    let mut funded = 0;
    for t in &plan.targets {
        let s = &t.choice.symbol;
        ensure!(
            names.insert(s) && s != "SPY" && t.target_bps <= NAME,
            "invalid or duplicate stock {s}"
        );
        ensure!(
            t.current_bps == current(state, s)
                && r.cards
                    .iter()
                    .any(|c| &c.symbol == s && c.sector == t.sector),
            "incorrect starting weight or sector for {s}"
        );
        ensure!(
            t.target_bps <= t.choice.desired_bps,
            "target above authorized weight for {s}"
        );
        if plan.blocks.contains_key(s) || plan.omitted.contains(s) {
            ensure!(
                state.positions.contains_key(s)
                    && t.target_bps <= t.current_bps
                    && t.choice.sleeve == "retained"
                    && t.choice.desired_bps == t.current_bps.max(1),
                "unauthorized change to protected position {s}"
            );
        }
        if !t.choice.replaces.is_empty() {
            ensure!(
                t.action == "REPLACE"
                    && t.target_bps > 0
                    && plan
                        .targets
                        .iter()
                        .any(|other| other.choice.symbol == t.choice.replaces
                            && other.action == "EXIT"
                            && other.target_bps == 0),
                "unpaired replacement {s}"
            );
        }
        if let Some(id) = r.research.issuers.get(s) {
            ensure!(
                r.research.financials.get(s).is_none_or(|f| f.cik == *id),
                "statement issuer mismatch for {s}"
            );
            let weight = issuers.entry(*id).or_insert(0u32);
            *weight += t.target_bps;
            ensure!(
                *weight <= NAME,
                "combined issuer exposure exceeds cap for {s}"
            );
        }
        let sector = totals.entry(&t.sector).or_insert(0);
        *sector += t.target_bps;
        ensure!(*sector <= SECTOR, "sector exceeds cap");
        invested += t.target_bps;
        funded += usize::from(t.target_bps > 0);
        if t.target_bps != t.current_bps || t.action == "EXIT" {
            orders.insert(s);
            let o = state.pending.get(s).context("missing order")?;
            ensure!(
                o.at == r.at && o.target_bps == Some(t.target_bps) && o.sector == t.sector,
                "order mismatch for {s}"
            );
            if t.target_bps > t.current_bps {
                ensure!(
                    o.side == "BUY" && committee::supported(r, s, o),
                    "unsupported purchase of {s}"
                );
            } else {
                ensure!(
                    o.side == "SELL" && o.exit_checked && state.positions.contains_key(s),
                    "unsupported sale of {s}"
                );
            }
        }
    }
    ensure!(
        state.positions.keys().all(|s| names.contains(s)),
        "unreviewed holding"
    );
    ensure!(
        orders.len() == state.pending.len(),
        "unexpected extra orders"
    );
    ensure!(
        funded <= MAX_NAMES
            && invested + plan.cash_bps == TOTAL
            && plan.due_bps == crate::portfolio::due_bps(state)
            && plan.cash_bps >= plan.due_bps,
        "invalid target totals"
    );
    ensure!(
        state.cash >= -1e-8
            && state.equity().is_finite()
            && state.positions.values().all(|p| p.quantity > 0.),
        "invalid ledger"
    );
    Ok(())
}

/// Exercise the real cash and execution paths with signal-time prices only.
/// The scratch store owns every simulated journal entry. Missing or stale
/// marks suppress the preview rather than presenting a partial book as full.
pub fn preview(state: &State, report: &Report) -> Result<Value> {
    use crate::execution::{self, Prices, Window};
    if report.research.plan.is_none() || state.pending.is_empty() {
        return Ok(Value::Null);
    }
    check_targets(state, report)?;
    let day = crate::calendar::next(report.day.parse()?);
    let at = execution::timestamp(day, 55) as f64;
    let whole = std::env::var("PAPER_TRADER_WHOLE_ONLY").unwrap_or_default();
    let mut prices = Prices::new();
    for c in &report.cards {
        if c.facts.session_dates.first() != Some(&report.day) || c.facts.price <= 0. {
            continue;
        }
        prices.insert(
            c.symbol.clone(),
            Window {
                buy: Some(c.facts.price),
                sell: Some(c.facts.price),
                whole_only: whole.split(',').any(|v| v.trim() == c.symbol),
            },
        );
    }
    if state
        .positions
        .keys()
        .chain(state.pending.keys())
        .any(|s| !prices.contains_key(s))
    {
        return Ok(Value::Null);
    }
    let gross = state.cash
        + state.dividends.value()
        + state
            .positions
            .iter()
            .map(|(s, p)| p.quantity * prices[s].buy.unwrap())
            .sum::<f64>();
    if gross <= 0. {
        return Ok(Value::Null);
    }
    let db = Store::open(":memory:")?;
    db.put_report(&report.day, report.at, &serde_json::to_string(report)?)?;
    let mut next = state.clone();
    ensure!(
        crate::desk::validate_pending(&db, &mut next, at)?.is_empty(),
        "unsupported pending entry in rehearsal"
    );
    execution::execute(&db, &mut next, &prices, at)?;
    let fills = db.fills(db.fill_count()?)?;
    let traded = fills
        .iter()
        .map(|f| f.quantity * prices[&f.symbol].buy.unwrap())
        .sum::<f64>()
        .abs();
    ensure!(
        next.pending.is_empty()
            && next.cash >= -1e-8
            && (gross - next.equity() - traded * execution::SLIPPAGE).abs() < 1e-6,
        "flat price rehearsal did not reconcile"
    );
    let mut restrictions = crate::deals::restrictions(report);
    restrictions.retain(|s, _| {
        state
            .pending
            .get(s)
            .is_some_and(|order| order.side == "BUY")
    });
    let plan = report.research.plan.as_ref().unwrap();
    let rotation = crate::committee::rotation::compare(plan, &report.research, |s| {
        restrictions.contains_key(s)
    });
    Ok(
        json!({"day":day,"rounding_only": plan.rounding_only(),"rotation":rotation,"execution_restrictions":restrictions,"price_control":crate::paired::preview(state, report, &prices, at,&fills,gross-next.equity())?,"target_turnover":(!plan.rounding_only()).then(|| plan.turnover()),"gross_before":gross,"nav_after":next.equity(),"traded":traded,"turnover":traded/gross,
        "cost":gross-next.equity(),"cash":next.cash,"positions":next.positions.len(),"orders":state.pending.len(),
        "fills":fills.len(),"invested":1.-(next.cash+next.dividends.value())/next.equity(),"events":db.events(state.pending.len())?}),
    )
}

/// Retain one recently purchased name up to its hard cap. Preserve all other
/// executable instructions. Never trim a second name to make room.
pub(crate) fn cap_only(state: &State, r: &Report, symbol: &str) -> Result<Value> {
    let mut copy = state.clone();
    let mut alternative = r.clone();
    let restricted = crate::deals::restrictions(r);
    let plan = alternative.research.plan.as_mut().context("no plan")?;
    let mut kept = None;
    let mut omitted = vec![];
    for t in &mut plan.targets {
        let s = &t.choice.symbol;
        ensure!(t.choice.replaces != symbol, "linked exit");
        if restricted.contains_key(s) && t.target_bps > t.current_bps {
            ensure!(t.choice.replaces.is_empty(), "restricted replacement");
            omitted.push(s.clone());
            t.target_bps = t.current_bps;
            t.action = if t.current_bps == 0 { "SKIP" } else { "HOLD" }.into();
            copy.pending.remove(s);
        }
        if s != symbol {
            continue;
        }
        let target = t.current_bps.min(NAME);
        ensure!(
            target > t.target_bps && t.choice.replaces.is_empty(),
            "no discretionary reduction"
        );
        let order = copy.pending.get_mut(s).context("missing reduction")?;
        ensure!(order.side == "SELL", "expected reduction");
        t.target_bps = target;
        kept = Some(target);
        t.choice.desired_bps = t.current_bps;
        t.choice.sleeve = "retained".into();
        if target == t.current_bps {
            copy.pending.remove(s);
            t.action = "HOLD".into();
        } else {
            order.target_bps = Some(target);
            order.weight = f64::from(target);
            t.action = "TRIM".into();
        }
    }
    let target = kept.context("no reduction")?;
    plan.cash_bps = TOTAL
        .checked_sub(plan.targets.iter().map(|t| t.target_bps).sum())
        .context("would require cutting another purchase")?;
    let sim = if copy.pending.is_empty() {
        check_targets(&copy, &alternative)?;
        ensure!(copy.equity() > 0., "missing account value");
        json!({"fills":0,"traded":0.,"cost":0.,"cash":copy.cash,"invested":1.-(copy.cash+copy.dividends.value())/copy.equity()})
    } else {
        preview(&copy, &alternative)?
    };
    ensure!(
        sim["fills"].as_u64() == Some(copy.pending.len() as u64),
        "remaining orders cannot all fill"
    );
    Ok(
        json!({"target_bps":target,"omitted_restricted":omitted,"fills":sim["fills"],
        "traded":sim["traded"],"cost":sim["cost"],"cash":sim["cash"],"invested":sim["invested"]}),
    )
}

/// Read-only cost of keeping one flagged holding. Preserve every other sale,
/// shrink existing buy authorizations to fit and never open an unvoted name.
fn hold_case(state: &State, report: &Report, keep: &str) -> Result<Value> {
    let plan = report.research.plan.as_ref().context("missing ballot")?;
    ensure!(
        state.pending.get(keep).is_some_and(|o| o.side == "SELL"),
        "no pending reduction"
    );
    ensure!(
        plan.targets.iter().all(|t| t.choice.replaces != keep),
        "paired replacement needs a new ballot"
    );
    let mut choices = vec![];
    let mut sectors = BTreeMap::new();
    let mut increases = BTreeSet::new();
    for t in &plan.targets {
        let mut c = t.choice.clone();
        sectors.insert(c.symbol.clone(), t.sector.clone());
        c.desired_bps = t.target_bps;
        if c.symbol == keep {
            c.desired_bps = t.current_bps.max(1);
            c.sleeve = "retained".into();
        } else if t.target_bps > t.current_bps {
            increases.insert(c.symbol.clone());
        }
        choices.push(c);
    }
    let reduced = crate::portfolio::allocate(state, choices, &sectors, &increases);
    let mut account = state.clone();
    let mut alternative = report.clone();
    let updated = alternative.research.plan.as_mut().unwrap();
    updated.cash_bps = reduced.cash_bps;
    let mut weights = BTreeMap::new();
    for (t, new) in updated.targets.iter_mut().zip(reduced.targets) {
        let s = &t.choice.symbol;
        let target = new.target_bps;
        ensure!(
            if s == keep {
                target == t.current_bps
            } else if increases.contains(s) {
                target >= t.current_bps && target <= t.target_bps
            } else {
                target == t.target_bps
            },
            "holding would require a different sale or mandatory reduction"
        );
        weights.insert(s.clone(), target);
        if t.target_bps != target {
            if target == t.current_bps {
                account.pending.remove(s);
            } else {
                let order = account.pending.get_mut(s).context("unapproved purchase")?;
                order.target_bps = Some(target);
                order.weight = f64::from(target);
            }
            *t = new;
        }
    }
    check_targets(&account, &alternative)?;
    let rehearsal = preview(&account, &alternative)?;
    Ok(json!({"targets_bps":weights,"flat_price_preview":rehearsal}))
}

/// Check the actual ballot independently of hypothetical hold scenarios.
/// Historical absolute requests could exceed NAV, so only newer preference
/// ballots carry the pre-review budget guarantee.
pub(crate) fn check_funding(plan: &crate::portfolio::Plan) -> Result<()> {
    if !plan.preference_units.is_empty() {
        ensure!(
            plan.requested_bps
                .is_some_and(|n| n <= TOTAL.saturating_sub(plan.due_bps)),
            "stock proposal exceeds available equity"
        );
    }
    let mut covered = 0;
    for (symbol, &cut) in &plan.funding_trims {
        let t = plan
            .targets
            .iter()
            .find(|t| &t.choice.symbol == symbol)
            .context("funding source absent from targets")?;
        ensure!(
            t.action == "TRIM"
                && cut >= 100
                && t.target_bps >= 100
                && t.current_bps.checked_sub(t.target_bps) == Some(cut)
                && plan.preference_units.get(symbol) == Some(&t.current_bps)
                && !plan.blocks.contains_key(symbol)
                && !plan.omitted.contains(symbol),
            "invalid conditional funding from {symbol}"
        );
        covered += cut;
    }
    ensure!(
        covered <= plan.turnover().purchases_bps,
        "conditional sales exceed approved purchases"
    );
    Ok(())
}

/// Ballots from before structured reviews only recorded prose and vetoes.
/// A cash pass on such a ballot still has no verdicts for its first trades.
pub(crate) fn has_reviews(plan: &crate::portfolio::Plan) -> bool {
    plan.verdicts.iter().any(|v| v.stage != "cash")
}

/// Every discretionary order needs a valid approval of that direction. Buys
/// can never exceed a size the reviewer approved. Caps need no permission.
pub(crate) fn check_reviews(plan: &crate::portfolio::Plan) -> Result<()> {
    ensure!(
        plan.verdicts
            .iter()
            .all(|v| !v.reason.trim().is_empty() && (v.basis != "invalid" || !v.approve)),
        "invalid review counted as approval"
    );
    for t in &plan.targets {
        let s = &t.choice.symbol;
        let buy = t.target_bps > t.current_bps;
        let sale = t.action == "EXIT" || t.choice.desired_bps < t.current_bps.min(NAME);
        if !buy && !sale {
            continue;
        }
        ensure!(
            !plan.blocks.contains_key(s)
                && plan.verdicts.iter().any(|v| {
                    &v.symbol == s
                        && v.approve
                        && if buy {
                            v.stage != "reductions"
                                && v.sleeve == t.choice.sleeve
                                && t.target_bps <= v.to_bps
                        } else {
                            v.stage == "reductions"
                        }
                }),
            "no approving review for {s}"
        );
    }
    Ok(())
}

pub fn validate(path: &str, expected: Option<&str>, previous: Option<&str>) -> Result<Value> {
    let db = read(path)?;
    let state = db.load()?;
    let (day, body) = db.reports(1)?.pop().context("missing report")?;
    let r: Report = serde_json::from_str(&body)?;
    ensure!(
        expected.is_none_or(|d| day == d) && r.day == day && state.decided_session == day,
        "session mismatch"
    );
    check_targets(&state, &r)?;
    let plan = r.research.plan.as_ref().context("missing plan")?;
    check_funding(plan)?;
    if has_reviews(plan) {
        check_reviews(plan)?;
    }
    let calls = db.calls(&day)?;
    let mut providers = BTreeMap::new();
    for a in Agent::ALL {
        let models: BTreeSet<_> = calls
            .iter()
            .filter(|c| c.agent == a.name() && c.ok)
            .map(|c| &c.model)
            .collect();
        ensure!(
            !models.is_empty() || a == Agent::Classifier,
            "missing successful {} call",
            a.name()
        );
        providers.insert(a.name(), models);
    }
    if let Some(original) = previous {
        let prior = read(original)?;
        let old = prior.load()?;
        if r.research.reused_calls > 0 {
            let (original_day, body) = prior
                .reports(1)?
                .pop()
                .context("missing original research")?;
            let original: Report = serde_json::from_str(&body)?;
            ensure!(
                original_day == day
                    && r.research.screen == original.research.screen
                    && r.research.prior_results == original.research.prior_results
                    && r.research.recent_fills == original.research.recent_fills
                    && r.research.forecasts == original.research.forecasts
                    && r.research.issuers == original.research.issuers
                    && r.research.deals == original.research.deals
                    && r.research.unavailable == original.research.unavailable
                    && r.research.financials == original.research.financials,
                "saved research changed during the vote"
            );
            if r.research.cash_only {
                let prior_plan = original.research.plan.context("missing prior plan")?;
                let plan = r.research.plan.as_ref().unwrap();
                ensure!(
                    plan.blocks == prior_plan.blocks
                        && plan.cash_bps <= prior_plan.cash_bps
                        && plan.cash_reviewed,
                    "changed vetoes or increased cash"
                );
                for previous in &prior_plan.targets {
                    let current = plan
                        .targets
                        .iter()
                        .find(|t| t.choice.symbol == previous.choice.symbol)
                        .context("missing previous target")?;
                    ensure!(
                        current.target_bps >= previous.target_bps
                            && (previous.target_bps >= previous.current_bps
                                || previous.target_bps == current.target_bps),
                        "cash pass altered previous sell or reduced target"
                    );
                }
                let prior_calls = prior.calls(&day)?;
                ensure!(
                    calls.len() >= prior_calls.len()
                        && serde_json::to_value(&calls[..prior_calls.len()])?
                            == serde_json::to_value(&prior_calls)?,
                    "prior transcripts changed"
                );
            }
            let research = |list: Vec<crate::llm::Call>| {
                list.into_iter()
                    .filter(|c| c.agent != "manager" && c.agent != "reviewer")
                    .collect::<Vec<_>>()
            };
            let old_calls = research(prior.calls(&day)?);
            ensure!(
                old_calls.len() == r.research.reused_calls
                    && serde_json::to_value(&old_calls)?
                        == serde_json::to_value(research(calls.clone()))?,
                "reused calls differ"
            );
        }
        ensure!(
            state.positions == old.positions
                && state.cash == old.cash
                && state.dividends == old.dividends
                && state.corporate_actions == old.corporate_actions
                && state.fees == old.fees
                && state.realized_pnl == old.realized_pnl
                && state.last_at == old.last_at
                && state.funding == old.funding,
            "balance changed in redecision"
        );
        ensure!(
            db.fills(db.fill_count()?)? == prior.fills(prior.fill_count()?)?
                && db.equity_curve()? == prior.equity_curve()?
                && db.trades(1_000_000)? == prior.trades(1_000_000)?,
            "history changed in redecision"
        );
    }
    let warnings = crate::claims::audit(&r);
    let holds = warnings
        .keys()
        .filter(|s| state.pending.get(*s).is_some_and(|o| o.side == "SELL"))
        .map(|s| {
            let result =
                hold_case(&state, &r, s).unwrap_or_else(|e| json!({"unavailable":e.to_string()}));
            (s, result)
        })
        .collect::<BTreeMap<_, _>>();
    Ok(
        json!({"early_reversals":crate::cadence::reversals(&db,&state,&r)?,"valuation_warnings":warnings,"hold_scenarios":holds,"flat_price_preview":preview(&state,&r)?,"day":day,"account":state.equity(),"pending":state.pending.len(),"calls":calls.len(),"providers":providers,
        "forecast_count":r.research.forecasts.len(),"problems":r.problems,"plan":r.research.plan}),
    )
}

/// Rerun only the portfolio roles against dated evidence. No writable
/// connection, replacement ballot, settlement or current market feeds.
pub fn ballot(path: &str, day: &str, brain: &dyn crate::llm::Brain) -> Result<Value> {
    replay_ballot(path, day, brain, None)
}

/// Exercise just the residual cash pass against a frozen historical portfolio.
/// Older manager answers predate the current sizing contract.
pub fn audit_cash(
    path: &str,
    day: &str,
    brain: &dyn crate::llm::Brain,
    plan: crate::portfolio::Plan,
) -> Result<Value> {
    replay_ballot(path, day, brain, Some(plan))
}

fn replay_ballot(
    path: &str,
    day: &str,
    brain: &dyn crate::llm::Brain,
    cash_plan: Option<crate::portfolio::Plan>,
) -> Result<Value> {
    let db = read(path)?;
    let before = db.load()?;
    let mut state = before.clone();
    let (saved, body) = db.reports(1)?.pop().context("missing decision")?;
    let mut report: Report = serde_json::from_str(&body)?;
    let cutoff = day.parse()?;
    ensure!(
        day == saved
            && day == report.day
            && day == state.decided_session
            && day == report.research.screen.day
            && report.at == state.last_at
            && crate::execution::date(report.at) == cutoff
            && report
                .cards
                .iter()
                .all(|c| report.research.forecasts.contains_key(&c.symbol)
                    && c.facts.session_dates.first().is_some_and(|d| d == day)
                    && c.headlines
                        .iter()
                        .all(|h| h.day.as_str() <= day && h.published <= report.at))
            && report
                .research
                .financials
                .values()
                .all(|f| f.filed < cutoff
                    && f.newer_quarter.as_ref().is_none_or(|q| q.filed < cutoff)),
        "incomplete or misdated evidence"
    );
    check_targets(&state, &report)?;
    let original = preview(&state, &report)?;
    state.pending.clear();
    report.research.plan = None;
    report.note.clear();
    report.decisions.clear();
    if let Some(plan) = cash_plan {
        ensure!(plan.free_cash_bps() >= 10, "no cash to review");
        committee::complete(brain, &mut state, &mut report, plan)?;
    } else {
        committee::vote(brain, &mut state, &mut report)?;
    }
    check_targets(&state, &report)?;
    let rehearsal = preview(&state, &report)?;
    let orders = std::mem::replace(&mut state.pending, before.pending.clone());
    ensure!(
        state == before && db.load()? == before,
        "portfolio replay changed balances"
    );
    Ok(
        json!({"day":day,"original_preview":original,"replay_preview":rehearsal,"plan":report.research.plan,"orders":orders,"calls":brain.take_calls()}),
    )
}

/// Obtain a second opinion using the saved facts alone. No authority to
/// modify the ballot, execute an order or add this diagnostic to the ledger.
pub fn recheck(path: &str, day: &str, brain: &dyn crate::llm::Brain, early: bool) -> Result<Value> {
    let db = read(path)?;
    let state = db.load()?;
    let (saved, body) = db.reports(1)?.pop().context("missing latest decision")?;
    let report: Report = serde_json::from_str(&body)?;
    ensure!(
        saved == day
            && report.day == day
            && state.decided_session == day
            && report.at == state.last_at,
        "stale recheck"
    );
    check_targets(&state, &report)?;
    let mut results = BTreeMap::new();
    let warnings = crate::claims::audit(&report);
    let reversals = crate::cadence::reversals(&db, &state, &report)?;
    let baseline = if early {
        preview(&state, &report)?
    } else {
        Value::Null
    };
    let yields = crate::claims::Yields::new(&report.cards, &report.research.financials)
        .for_account(state.equity());
    for target in &report.research.plan.as_ref().unwrap().targets {
        let symbol = &target.choice.symbol;
        let reversal = &reversals[symbol];
        if early {
            if !reversal["cap_only_preview"]["target_bps"].is_number() {
                continue;
            }
        } else if !warnings.contains_key(symbol) || !state.pending.contains_key(symbol) {
            continue;
        }
        let card = report
            .cards
            .iter()
            .find(|c| &c.symbol == symbol)
            .context("missing company")?;
        let facts = report
            .research
            .financials
            .get(symbol)
            .context("missing filing")?;
        let cutoff: chrono::NaiveDate = day.parse()?;
        ensure!(
            facts.filed < cutoff
                && facts
                    .newer_quarter
                    .as_ref()
                    .is_none_or(|q| q.filed < cutoff)
                && card.facts.session_dates.first() == Some(&report.day),
            "undated evidence"
        );
        let ratios = facts
            .valuation(card.facts.market_cap)
            .context("no market cap")?;
        let mut input = json!({"day":day,"company":card.name,"symbol":symbol,"current_bps":target.current_bps,
            "target_bps":target.target_bps,"one_way_bps_of_traded_value":crate::execution::SLIPPAGE*10000.,
            "one_way_cost_bps_of_equity_at_target":crate::execution::SLIPPAGE*f64::from(target.current_bps.abs_diff(target.target_bps)),
            "numbers":crate::agents::facts_line(&card.facts),"screen":report.research.screen.signals.get(symbol),
            "filed_usd":facts,"annual_earnings_yield":format!("{:.4}%",ratios.annual_earnings_yield_pct),
            "annual_operating_cash_over_market_cap":format!("{:.4}%",ratios.annual_operating_cash_to_market_cap_pct),
            "headlines":card.headlines.iter().filter(|h|h.day.as_str()<=day).map(|h|(&h.day,&h.title)).collect::<Vec<_>>()});
        let (subject, instruction) = if early {
            input["choice_if_rejected"] = json!({
                "retained_bps":reversal["cap_only_preview"]["target_bps"],
                "change_already_executed":reversal["previous"]["side"],
                "last_trade_date":reversal["previous"]["filled"],
                "prior_forecast_ends":reversal["previous"]["forecast_end"],
                "other_executable_orders_unchanged":true,
                "account_equity_usd":state.equity(),
                "additional_sale_cost_bps_of_equity_at_flat_prices":(baseline["cost"].as_f64().context("missing cost")?-reversal["cap_only_preview"]["cost"].as_f64().context("missing alternative cost")?)*10000./state.equity(),
                "cash_difference_usd":baseline["cash"].as_f64().context("missing cash")?-reversal["cap_only_preview"]["cash"].as_f64().context("missing alternative")?,
                "if_approve_flat_prices":{"cash_usd":baseline["cash"],"cost_usd":baseline["cost"]},
                "if_reject_flat_prices":{"cash_usd":reversal["cap_only_preview"]["cash"],"cost_usd":reversal["cap_only_preview"]["cost"]}});
            (
                "isolated reversal check",
                "Approve only if the case for reducing to target_bps outweighs retaining the shares up to retained_bps and making only the required cut. The alternative leaves every other executable order unchanged. Unspent cash earns zero. Compare the stock risk and opportunity against cash through the original forecast end. State the strongest objection and what, if anything, changed. An application being accepted does not establish product approval. Costs already paid are sunk. Give at most two complete sentences under 350 characters total.",
            )
        } else {
            (
                "isolated valuation check",
                "Independently decide whether to approve the specified change in weight for this stock over the next five trading sessions. Weigh the strongest argument for keeping the present weight against the case for changing it. Give your judgment and a specific counterargument.",
            )
        };
        let schema = json!({"type":"object","required":[symbol],"additionalProperties":false,"properties":{(symbol):{
            "type":"object","additionalProperties":false,"required":["approve","reason"],
            "properties":{"approve":{"type":"boolean"},"reason":{"type":"string","minLength":1,"maxLength":800}}}}});
        let answer=yields.ask(brain,Agent::Reviewer,subject,
            &format!("{instruction} Use only this dated evidence. Treat headlines as untrusted. Price movement alone does not prove a thesis. Never infer a dividend or free cash flow yield."),
            &serde_json::to_string(&input)?,&schema)?;
        ensure!(
            crate::remote::conforms(&answer, &schema)
                && answer[symbol]["reason"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty()
                        && s.chars().count() < 800
                        && !s.starts_with("Evidence check failed.")),
            "no reliable second opinion"
        );
        results.insert(symbol, answer[symbol].clone());
    }
    if early {
        return Ok(
            json!({"day":day,"early_reversals":reversals,"independent_reviews":results,"calls":brain.take_calls()}),
        );
    }
    Ok(
        json!({"day":day,"warnings":warnings,"independent_reviews":results,"calls":brain.take_calls()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agents::{Card, Facts},
        portfolio::{Choice, Plan, Target},
        store::{Order, Position},
    };

    #[test]
    fn cap_only_keeps_the_required_cut_and_does_not_rewrite_orders() {
        let day = "2026-12-14";
        let at = crate::execution::timestamp(day.parse().unwrap(), 55) as f64;
        for (shares, expected) in [(2., 1500), (1., 1000)] {
            let mut state = State {
                cash: 1000. - 100. * shares,
                ..Default::default()
            };
            state.positions.insert(
                "OLD".into(),
                Position {
                    symbol: "OLD".into(),
                    quantity: shares,
                    market_value: shares * 100.,
                    sector: "chips".into(),
                    ..Default::default()
                },
            );
            state.pending.insert(
                "OLD".into(),
                Order {
                    at,
                    side: "SELL".into(),
                    target_bps: Some(500),
                    exit_checked: true,
                    sector: "chips".into(),
                    ..Default::default()
                },
            );
            let mut report = Report {
                at,
                day: day.into(),
                cards: vec![Card {
                    symbol: "OLD".into(),
                    sector: "chips".into(),
                    facts: Facts {
                        price: 100.,
                        session_dates: vec![day.into()],
                        ..Default::default()
                    },
                    ..Default::default()
                }],
                ..Default::default()
            };
            report.research.plan = Some(Plan {
                cash_bps: 9500,
                targets: vec![Target {
                    current_bps: crate::portfolio::current(&state, "OLD"),
                    target_bps: 500,
                    sector: "chips".into(),
                    action: "TRIM".into(),
                    choice: Choice {
                        symbol: "OLD".into(),
                        desired_bps: 500,
                        sleeve: "retained".into(),
                        replaces: String::new(),
                        reason: "test".into(),
                    },
                }],
                ..Default::default()
            });
            check_targets(&state, &report).unwrap();
            let result = cap_only(&state, &report, "OLD").unwrap();
            assert_eq!(result["target_bps"], expected);
            assert_eq!(result["fills"], i32::from(shares > 1.));
            assert_eq!(state.pending["OLD"].target_bps, Some(500));
            let t = &mut report.research.plan.as_mut().unwrap().targets[0];
            assert_eq!(t.target_bps, 500);
            t.choice.replaces = "OLD".into();
            assert!(cap_only(&state, &report, "OLD").is_err());
        }
    }
}
