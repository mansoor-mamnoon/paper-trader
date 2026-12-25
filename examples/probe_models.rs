//! Send one hosted model the desk's production requests, without retries.
//! Prints a JSON row per question so a slow route, a missing route and an
//! unusable answer stay distinguishable. Never changes the account.
use anyhow::{Context, Result, ensure};
use paper_trader::{
    bench, progress,
    remote::{Remote, conforms},
    store::Store,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, time::Instant};

/// The latest whole-book ballot is the longest and hardest prompt of the day.
fn ballot(path: &str) -> Result<(String, String, Value, BTreeSet<String>)> {
    let store = Store::open(path)?;
    let day = store.reports(1)?.pop().context("no report")?.0;
    let call = store
        .calls(&day)?
        .into_iter()
        .find(|c| c.agent == "manager" && c.subject == "portfolio" && c.ok)
        .context("no saved manager ballot")?;
    let held = store.load()?.positions.into_keys().collect();
    let choice = json!({"type":"object","properties":{
        "symbol":{"type":"string","maxLength":12},
        "sleeve":{"type":"string","enum":["quality","momentum","event","retained"]},
        "weight_units":{"type":"integer","minimum":0,"maximum":1500},
        "reason":{"type":"string","minLength":1,"maxLength":420},
        "replaces":{"type":"string","maxLength":12}},
        "required":["symbol","sleeve","weight_units","reason","replaces"],"additionalProperties":false});
    let schema = json!({"type":"object","properties":{"choices":{
        "type":"array","minItems":1,"maxItems":30,"items":choice}},
        "required":["choices"],"additionalProperties":false});
    Ok((call.system, call.user, schema, held))
}

fn main() -> Result<()> {
    let path = std::env::args().nth(1).context("supply a saved account")?;
    // A free OpenRouter model takes precedence when its key is supplied.
    let pool = Remote::decisions();
    let remote = Remote::from_env();
    ensure!(remote.is_some() || !pool.is_empty(), "missing API key");
    progress::enable(std::time::Duration::from_secs(60));
    let (system, user, schema, held) = ballot(&path)?;
    let mut questions = bench::questions()
        .into_iter()
        .map(|(name, s, u, spec, check)| (name.to_owned(), s, u, spec, Some(check)))
        .collect::<Vec<_>>();
    questions.push(("manager".into(), system, user, schema, None));
    // Repeat just the hard prompt after changing a model's settings.
    if std::env::args().nth(2).as_deref() == Some("manager") {
        questions.retain(|q| q.0 == "manager");
        let hardest = questions[0].clone();
        questions.push(hardest);
    }
    let mut failed = 0;
    for (name, system, user, schema, check) in questions {
        let started = Instant::now();
        let result = if pool.is_empty() {
            remote.as_ref().unwrap().probe(&system, &user, &schema)
        } else {
            Remote::ask_pool(&pool, &name, &system, &user, &schema).map(|(route, answer)| {
                println!("answered by {}", route.model);
                answer
            })
        };
        let seconds = started.elapsed().as_secs_f64();
        let row = match result {
            Ok((answer, _, stats)) => {
                ensure!(conforms(&answer, &schema), "unchecked answer");
                let score = check.map_or_else(
                    || {
                        let named = answer["choices"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|c| c["symbol"].as_str())
                            .collect::<Vec<_>>();
                        let found = held
                            .iter()
                            .filter(|s| named.iter().filter(|n| *n == s).count() == 1)
                            .count();
                        found as f64 / held.len().max(1) as f64
                    },
                    |f| f(&answer),
                );
                failed = 0;
                json!({"question":name,"ok":true,"score":score,"seconds":seconds,
                    "prompt_tokens":stats.prompt_tokens,"output_tokens":stats.completion_tokens})
            }
            Err(e) => {
                failed += 1;
                json!({"question":name,"ok":false,"seconds":seconds,"error":e.to_string()})
            }
        };
        println!("{row}");
        // Two consecutive failures settle it. Do not wait out every deadline.
        if failed == 2 {
            break;
        }
    }
    Ok(())
}
