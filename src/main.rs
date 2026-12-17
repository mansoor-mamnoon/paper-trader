//! Paper Trader: one trading day per run, decided by a desk of local language models.

use anyhow::Result;
use clap::Parser;
use paper_trader::desk::{self, Live};
use paper_trader::llm::{Brain, LocalBrain};
use paper_trader::models::{self, MODELS};
use paper_trader::store::{self, Store};
use paper_trader::{market, progress, site};
use serde_json::json;

#[derive(Parser)]
#[command(version, about)]
enum Cli {
    /// Test monthly stock selection by market reaction to 8-K results filings
    Drift {
        #[arg(long)]
        cache: String,
    },
    /// Compare large cash-generating businesses against sales and quality ranks
    CashLeaders {
        /// Apply the same stress tests to the previously reported sales ranking
        #[arg(long)]
        sales_control: bool,
        #[arg(long)]
        cache: String,
    },
    /// Compare sustained growth with quality on the same three-year histories
    Persistence {
        #[arg(long)]
        cache: String,
    },
    /// Compare quarterly stock ranks using cached SEC filings and prices
    Quality {
        #[arg(long)]
        cache: String,
    },
    /// Check missing statements in a dashboard snapshot against local filings
    Coverage {
        #[arg(long)]
        cache: String,
        #[arg(long)]
        state: String,
    },
    /// Cache dated SEC financial records for the historical stock universe
    Filings {
        /// Save dated 8-K results announcements instead of company facts
        #[arg(long)]
        results: bool,
        /// Additional ticker symbols separated by commas
        #[arg(long, default_value = "")]
        extra: String,
        #[arg(long)]
        cache: String,
    },
    /// Run the historical component study from a local cache
    Study {
        #[arg(long)]
        cache: String,
        /// Download any missing price histories and historical membership
        #[arg(long)]
        fetch: bool,
    },
    /// Run today's desk: settle the books, research, decide, queue orders, export the site
    Run {
        #[arg(long)]
        db: String,
        #[arg(long)]
        output: String,
        /// Run even if the latest session was already processed
        #[arg(long)]
        force: bool,
        /// Research budget in minutes; zero researches every candidate without an early cutoff
        #[arg(long, default_value_t = 0.0)]
        minutes: f64,
        /// Run as of an earlier moment (RFC 3339 or epoch seconds): every source is cut there
        #[arg(long)]
        as_of: Option<String>,
    },
    /// Re-evaluate the last saved session without settling or importing later market data
    Redecide {
        #[arg(long)]
        db: String,
        #[arg(long)]
        output: String,
        #[arg(long)]
        day: String,
        /// Enforce the pending-order deadline for an account update.
        #[arg(long)]
        for_account: bool,
        /// Use saved issuer research and forecasts. Repeat the manager and reviewer only.
        #[arg(long)]
        revote: bool,
        /// Preserve the whole ballot and only review its unallocated cash once.
        #[arg(long, requires = "revote")]
        cash_only: bool,
    },
    /// Look for dated merger and tender filings for an archived company list
    Deals {
        #[arg(long)]
        state: String,
    },
    /// Independently reassess pending trades with a conflicting annual yield
    Recheck {
        /// Repeat only the two portfolio roles in memory using saved forecasts
        #[arg(long, conflicts_with = "early_reductions")]
        ballot: bool,
        /// Instead review early reductions with a feasible cap-only alternative
        #[arg(long)]
        early_reductions: bool,
        #[arg(long)]
        db: String,
        #[arg(long)]
        day: String,
    },
    /// Audit the latest target book and optionally compare a pre-rerun database
    Verify {
        #[arg(long)]
        db: String,
        #[arg(long)]
        day: Option<String>,
        #[arg(long)]
        previous: Option<String>,
    },
    /// Capture the completed overnight session for the desk watchlist
    Overnight {
        #[arg(long)]
        output: String,
    },
    /// Write the dashboard data from the database without running the desk
    Export {
        #[arg(long)]
        db: String,
        #[arg(long)]
        output: String,
    },
    /// Cancel unsupported pending buys using original research; no fills or new model calls
    ValidateOrders {
        #[arg(long)]
        db: String,
        #[arg(long)]
        output: String,
    },
    /// Fact-check pending exits without filling orders or fetching market data
    AuditExits {
        #[arg(long)]
        db: String,
        #[arg(long)]
        output: String,
    },
    /// Read the tone of headlines with FinBERT
    Tone {
        /// One or more headlines
        text: Vec<String>,
    },
    /// Read a completed concurrency report and emit a bounded workflow action
    TuningNext { report: String },
    /// Measure hosted concurrency on known-answer questions without retries or fallback
    Tune {
        #[arg(long, default_value = "1,2,4,1")]
        levels: String,
        #[arg(long, default_value_t = 4)]
        samples: usize,
        #[arg(long, default_value_t = 180)]
        timeout: u64,
        #[arg(long)]
        output: String,
    },
    /// Put the same desk questions to several models and compare speed and answers
    Bench {
        /// Comma-separated model ids; all registered models when empty
        #[arg(long, default_value = "")]
        models: String,
    },
}

fn main() -> Result<()> {
    match Cli::parse() {
        Cli::Drift { cache } => {
            let study = paper_trader::study::drift::run(std::path::Path::new(&cache))?;
            println!("{}", serde_json::to_string_pretty(&study)?);
            Ok(())
        }
        Cli::CashLeaders {
            cache,
            sales_control,
        } => {
            let study = paper_trader::study::quality::cash_leaders(
                std::path::Path::new(&cache),
                sales_control,
            )?;
            println!("{}", serde_json::to_string_pretty(&study)?);
            Ok(())
        }
        Cli::Persistence { cache } => {
            let study = paper_trader::study::quality::persistence(std::path::Path::new(&cache))?;
            println!("{}", serde_json::to_string_pretty(&study)?);
            Ok(())
        }
        Cli::Quality { cache } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&paper_trader::study::quality::run(
                    std::path::Path::new(&cache)
                )?)?
            );
            Ok(())
        }
        Cli::Coverage { cache, state } => {
            let audit = paper_trader::filings::coverage(
                std::path::Path::new(&cache),
                std::path::Path::new(&state),
            )?;
            println!("{}", serde_json::to_string_pretty(&audit)?);
            Ok(())
        }
        Cli::Filings {
            cache,
            extra,
            results,
        } => {
            if results {
                anyhow::ensure!(extra.is_empty(), "results uses the historical roster");
                return paper_trader::study::releases::fetch(std::path::Path::new(&cache));
            }
            paper_trader::filings::fetch(std::path::Path::new(&cache), &extra)
        }
        Cli::Study { cache, fetch } => {
            println!(
                "{}",
                paper_trader::study::run(std::path::Path::new(&cache), fetch)?
            );
            Ok(())
        }
        Cli::Run {
            db,
            output,
            force,
            minutes,
            as_of,
        } => run(&db, &output, force, minutes, as_of.as_deref()),
        Cli::Redecide {
            db,
            output,
            day,
            for_account,
            revote,
            cash_only,
        } => {
            if for_account {
                paper_trader::redecision::check_window(&day)?;
            }
            progress::enable(std::time::Duration::from_secs(60));
            let store = Store::open(&db)?;
            let brain = LocalBrain::from_env()?;
            let report = if revote {
                paper_trader::redecision::revote(&store, &brain, &day, cash_only)?
            } else {
                paper_trader::redecision::run(&store, &brain, &day, for_account)?
            };
            let summary = site::export(&store, &output)?;
            if for_account {
                paper_trader::redecision::check_window(&day)?;
            }
            println!(
                "{}",
                json!({"account":summary,"plan":report.research.plan,"problems":report.problems})
            );
            Ok(())
        }
        Cli::Deals { state } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&paper_trader::deals::audit(&state)?)?
            );
            Ok(())
        }
        Cli::Recheck {
            ballot,
            db,
            day,
            early_reductions,
        } => {
            let brain = LocalBrain::from_env()?;
            let review = if ballot {
                paper_trader::verify::ballot(&db, &day, &brain)?
            } else {
                paper_trader::verify::recheck(&db, &day, &brain, early_reductions)?
            };
            println!("{}", serde_json::to_string_pretty(&review)?);
            Ok(())
        }
        Cli::Verify { db, day, previous } => {
            println!(
                "{}",
                paper_trader::verify::validate(&db, day.as_deref(), previous.as_deref())?
            );
            Ok(())
        }
        Cli::Overnight { output } => {
            paper_trader::overnight::capture(std::path::Path::new(&output), chrono::Utc::now())
        }
        Cli::Export { db, output } => {
            let store = Store::open(&db)?;
            println!("{}", site::export(&store, &output)?);
            Ok(())
        }
        Cli::ValidateOrders { db, output } => {
            let store = Store::open(&db)?;
            let mut state = store.load()?;
            store.begin()?;
            let cancelled = desk::validate_pending(&store, &mut state, store::now())?;
            store.save(&state)?;
            store.commit()?;
            let account = site::export(&store, &output)?;
            println!(
                "{}",
                json!({"cancelled_buys": cancelled, "account": account})
            );
            Ok(())
        }
        Cli::AuditExits { db, output } => {
            progress::enable(std::time::Duration::from_secs(30));
            let store = Store::open(&db)?;
            let mut state = store.load()?;
            let brain = LocalBrain::from_env()?;
            let day = store
                .reports(1)?
                .first()
                .map(|r| r.0.clone())
                .ok_or_else(|| anyhow::anyhow!("No decision report"))?;
            store.begin()?;
            let checks = desk::audit_pending_exits(&store, Some(&brain), &mut state, store::now())?;
            store.record_calls(&day, &brain.take_calls())?;
            store.save(&state)?;
            store.commit()?;
            let account = site::export(&store, &output)?;
            println!("{}", json!({"exit_checks": checks, "account": account}));
            Ok(())
        }
        Cli::Bench { models } => bench(&models),
        Cli::TuningNext { report } => {
            let action = paper_trader::tune::next_action(&std::fs::read_to_string(report)?)?;
            if !action.is_empty() {
                println!("{action}");
            }
            Ok(())
        }
        Cli::Tune {
            levels,
            samples,
            timeout,
            output,
        } => {
            progress::enable(std::time::Duration::from_secs(30));
            paper_trader::tune::run(&levels, samples, timeout, &output)
        }
        Cli::Tone { text } => {
            use paper_trader::sentiment::{FinBert, Reader};
            let started = std::time::Instant::now();
            let model = FinBert::load()?;
            let loaded = started.elapsed().as_secs_f64();
            for (headline, tone) in text.iter().zip(model.read(&text)?) {
                println!("{:8} {:+.2}  {headline}", tone.label, tone.score);
            }
            eprintln!(
                "loaded in {loaded:.1}s, read in {:.2}s",
                started.elapsed().as_secs_f64() - loaded
            );
            Ok(())
        }
    }
}

fn parse_time(text: &str) -> Result<f64> {
    if let Ok(seconds) = text.trim().parse::<f64>() {
        return Ok(seconds);
    }
    Ok(chrono::DateTime::parse_from_rfc3339(text.trim())?.timestamp() as f64)
}

fn run(db: &str, output: &str, force: bool, minutes: f64, as_of: Option<&str>) -> Result<()> {
    let store = Store::open(db)?;
    let cutoff = as_of.map(parse_time).transpose()?;
    let now = chrono::Utc::now();
    let settled = market::last_settled(now).timestamp() as f64;
    let state = store.load()?;
    if cutoff.is_none()
        && !force
        && state.engine == store::ENGINE
        && state.decided_session == market::day_of(settled)
    {
        println!("The desk already ran after the latest session, so this run does nothing.");
        site::export(&store, output)?;
        return Ok(());
    }
    progress::enable(std::time::Duration::from_secs(60));
    let brain = match LocalBrain::from_env() {
        Ok(brain) => Some(brain),
        Err(error) => {
            eprintln!("No model runtime ({error}): the books are settled but nothing is decided");
            None
        }
    };
    if force && cutoff.is_none() && state.decided_session == market::day_of(settled) {
        let brain = brain
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("forced research requires a model"))?;
        paper_trader::redecision::run(&store, brain, &state.decided_session, true)?;
        println!("{}", site::export(&store, output)?);
        return Ok(());
    }
    if cutoff.is_some_and(|t| t <= state.last_at) {
        anyhow::bail!(
            "historical run requires a checkpoint preceding its cutoff, use redecide to repeat the most recent decision"
        );
    }
    let replay = cutoff.map(paper_trader::replay::AsOf::new);
    let feed: &dyn desk::Feed = match &replay {
        Some(feed) => feed,
        None => &Live,
    };
    let finbert = match paper_trader::sentiment::FinBert::load() {
        Ok(model) => Some(model),
        Err(error) => {
            eprintln!("FinBERT is unavailable ({error}): headlines go unscored today");
            None
        }
    };
    let decision_at = cutoff.unwrap_or_else(store::now);
    let snapshot = paper_trader::overnight::load(
        std::path::Path::new(output),
        chrono::DateTime::from_timestamp(decision_at as i64, 0).unwrap_or(now),
    )
    .unwrap_or_else(|error| {
        eprintln!("Skipping unavailable overnight research: {error}");
        None
    });
    let result = desk::run_with_snapshot(
        &store,
        brain.as_ref().map(|b| b as &dyn Brain),
        finbert
            .as_ref()
            .map(|m| m as &dyn paper_trader::sentiment::Reader),
        feed,
        decision_at,
        minutes,
        snapshot.as_ref(),
    );
    drop(brain);
    let summary = site::export(&store, output)?;
    match result {
        Ok(report) => {
            anyhow::ensure!(
                report.research.plan.is_some(),
                "settlement saved but no portfolio decision completed"
            );
            println!(
                "{}",
                json!({
                    "day": report.day,
                    "focus": report.focus.sectors,
                    "decisions": report.decisions.iter().map(|d| format!("{} {}", d.kind, d.symbol)).collect::<Vec<_>>(),
                    "problems": report.problems,
                    "funnel": report.funnel,
                    "account": summary,
                })
            );
            Ok(())
        }
        Err(error) => {
            let _ = store.event(store::now(), "error", &error.to_string());
            Err(error)
        }
    }
}

fn bench(ids: &str) -> Result<()> {
    progress::enable(std::time::Duration::from_secs(60));
    let brain = LocalBrain::from_env()?;
    let chosen: Vec<&'static models::ModelSpec> = if ids.trim().is_empty() {
        MODELS.iter().collect()
    } else {
        ids.split(',')
            .filter_map(|id| models::by_id(id.trim()))
            .collect()
    };
    let questions = paper_trader::bench::questions();
    if let Some(remote) = brain.remote() {
        for (name, system, user, schema, check) in &questions {
            let started = std::time::Instant::now();
            let line = match remote.ask(system, user, schema) {
                Ok((value, _, stats)) => json!({
                    "model": remote.model, "hosted": true, "question": name,
                    "seconds": started.elapsed().as_secs_f64(), "gen_tps": stats.tokens_per_second,
                    "tokens_out": stats.completion_tokens, "correct": check(&value), "answer": value,
                }),
                Err(error) => {
                    json!({"model": remote.model, "hosted": true, "question": name, "error": error.to_string()})
                }
            };
            println!("{line}");
        }
    }
    for spec in chosen {
        for (name, system, user, schema, check) in &questions {
            let started = std::time::Instant::now();
            let outcome = brain.ask_model(spec, system, user, schema);
            let seconds = started.elapsed().as_secs_f64();
            let line = match outcome {
                Ok((value, _, stats)) => json!({
                    "model": spec.id, "question": name, "seconds": seconds,
                    "prompt_tps": stats.prompt_per_second, "gen_tps": stats.tokens_per_second,
                    "tokens_out": stats.completion_tokens, "correct": check(&value), "answer": value,
                }),
                Err(error) => {
                    json!({"model": spec.id, "question": name, "error": error.to_string()})
                }
            };
            println!("{line}");
        }
        brain.stop();
    }
    Ok(())
}
