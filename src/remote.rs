//! A large hosted model, reached over the chat-completions API that NVIDIA, Groq,
//! OpenRouter, Google and most other providers share. Free tiers are rate-limited, so the
//! client paces itself, checks every answer against the schema, and gives up cleanly so the
//! local model can take over.

use crate::llm::{Stats, extract_json};
use crate::{http, progress};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// After this many failed questions in a row the hosted model is left alone for the run.
const MAX_FAILURES: u32 = 3;
static NEXT_QUESTION: AtomicU64 = AtomicU64::new(1);

/// A hosted model and its limits.
#[derive(Debug)]
pub struct Remote {
    /// Base URL ending in `/v1` or the provider's equivalent.
    pub url: String,
    key: String,
    pub model: String,
    /// Requests allowed per minute.
    pub rpm: usize,
    /// Tokens allowed per minute, prompt and answer together.
    pub tpm: u64,
    /// Maximum time for one hosted request, including provider queueing.
    pub timeout: Duration,
    /// Whether the provider accepts a JSON schema in `response_format`.
    strict: AtomicBool,
    recent: Mutex<VecDeque<(Instant, u64)>>,
    failures: AtomicU32,
    /// Shared free capacity. A busy reply moves on to the next model at once.
    pooled: bool,
}

/// Upstream free capacity is taken. These refusals do not use the allowance.
#[derive(Debug)]
struct Busy;
impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("free capacity is busy")
    }
}
impl std::error::Error for Busy {}

/// About ten minutes of rounds before a decision moves to the next provider.
const ROUNDS: u32 = 30;
const PAUSE: Duration = Duration::from_secs(20);

const OPENROUTER: &str = "https://openrouter.ai/api/v1";
/// Free models for the few calls that decide trades, strongest first.
const DECISION_MODELS: &str =
    "z-ai/glm-5.3:free particle-ai/particle-1:free prime-intellect/intellect-4:free";

/// Provider errors can name the account and these logs are public. Keep only
/// the short message, never the surrounding body.
fn refusal(status: u16, text: &str) -> anyhow::Error {
    let body: Value = serde_json::from_str(text).unwrap_or_default();
    let message = body["error"]["message"]
        .as_str()
        .unwrap_or("request refused");
    anyhow!(
        "HTTP {status}: {}",
        message.chars().take(160).collect::<String>()
    )
}

/// Whether `value` has the shape `schema` asks for: required keys, enum members, number
/// ranges and array lengths. String lengths are not checked.
pub fn conforms(value: &Value, schema: &Value) -> bool {
    match schema["type"].as_str() {
        Some("object") => {
            let Some(object) = value.as_object() else {
                return false;
            };
            schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .all(|key| {
                    object
                        .get(key)
                        .is_some_and(|v| conforms(v, &schema["properties"][key]))
                })
        }
        Some("array") => {
            let Some(items) = value.as_array() else {
                return false;
            };
            let n = items.len() as u64;
            schema["minItems"].as_u64().is_none_or(|min| n >= min)
                && schema["maxItems"].as_u64().is_none_or(|max| n <= max)
                && items.iter().all(|item| conforms(item, &schema["items"]))
        }
        Some("string") => value.as_str().is_some_and(|text| {
            schema["enum"]
                .as_array()
                .is_none_or(|allowed| allowed.iter().any(|a| a == text))
        }),
        Some("integer") => value.as_i64().is_some_and(|n| {
            schema["minimum"].as_i64().is_none_or(|min| n >= min)
                && schema["maximum"].as_i64().is_none_or(|max| n <= max)
        }),
        Some("boolean") => value.is_boolean(),
        _ => true,
    }
}

/// Hidden reasoning shares the output budget. Models that cannot switch it
/// off need room to finish the JSON answer afterwards.
fn output_budget(model: &str) -> u64 {
    match model {
        _ if model.ends_with(":free") => 24_000,
        "moonshotai/kimi-k3.1-pro"
        | "stepfun-ai/step-5-preview"
        | "minimaxai/minimax-m3.1-flash"
        | "thinkingmachines/inkling-2-small"
        | "thinkingmachines/inkling-2-mini"
        | "z-ai/glm-5.3-flash"
        | "qwen/qwen4-35b-a3b"
        | "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning" => 12_000,
        _ => 2500,
    }
}

/// A rough token count: about three and a half characters each.
pub fn estimate_tokens(text: &str) -> u64 {
    (text.len() as u64 * 2).div_ceil(7)
}

impl Remote {
    /// Read `PAPER_TRADER_API_KEY`, and optionally `PAPER_TRADER_API_URL`,
    /// `PAPER_TRADER_API_MODEL`, `PAPER_TRADER_API_RPM` and `PAPER_TRADER_API_TPM`. With no
    /// key there is no hosted model.
    pub fn from_env() -> Option<Self> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let key = var("PAPER_TRADER_API_KEY")?;
        Some(Remote {
            url: var("PAPER_TRADER_API_URL")
                .unwrap_or_else(|| "https://integrate.api.nvidia.com/v1".into())
                .trim_end_matches('/')
                .to_string(),
            key: key.trim().to_string(),
            model: var("PAPER_TRADER_API_MODEL")
                .unwrap_or_else(|| "nvidia/nemotron-3.5-super-vl-120b-a12b".into()),
            rpm: var("PAPER_TRADER_API_RPM")
                .and_then(|v| v.parse().ok())
                .unwrap_or(20)
                .max(1),
            tpm: var("PAPER_TRADER_API_TPM")
                .and_then(|v| v.parse().ok())
                .unwrap_or(60_000)
                .max(1),
            timeout: Duration::from_secs(
                var("PAPER_TRADER_API_TIMEOUT_SECONDS")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(900)
                    .clamp(1, 3600),
            ),
            strict: AtomicBool::new(true),
            recent: Mutex::new(VecDeque::new()),
            failures: AtomicU32::new(0),
            pooled: false,
        })
    }

    /// Free OpenRouter models for the roles that decide trades. Empty without
    /// `OPENROUTER_API_KEY`. The free tier allows 50 answered requests a day.
    pub fn decisions() -> Vec<Self> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let Some(key) = var("OPENROUTER_API_KEY") else {
            return vec![];
        };
        let models = var("PAPER_TRADER_DECISION_MODELS").unwrap_or_else(|| DECISION_MODELS.into());
        Self::free_routes(key.trim(), &models)
    }

    /// Never send a request that could be billed.
    fn free_routes(key: &str, models: &str) -> Vec<Self> {
        models
            .split_whitespace()
            .filter(|m| {
                let free = m.ends_with(":free");
                if !free {
                    progress::log(&format!("ignoring {m}: not a free OpenRouter model"));
                }
                free
            })
            .map(|model| Remote {
                url: OPENROUTER.into(),
                key: key.into(),
                model: model.into(),
                rpm: 15,
                tpm: 200_000,
                timeout: Duration::from_secs(900),
                strict: AtomicBool::new(true),
                recent: Mutex::new(VecDeque::new()),
                failures: AtomicU32::new(0),
                pooled: true,
            })
            .collect()
    }

    /// Whether the hosted model is still worth asking in this run.
    pub fn usable(&self) -> bool {
        self.failures.load(Ordering::Relaxed) < MAX_FAILURES
    }

    /// How long to wait before sending `tokens` more, given the last minute's traffic.
    #[cfg(test)]
    fn wait_for(&self, tokens: u64, now: Instant) -> Duration {
        let mut recent = self.recent.lock().unwrap();
        Self::delay(&mut recent, self.rpm, self.tpm, tokens, now)
    }

    fn delay(
        recent: &mut VecDeque<(Instant, u64)>,
        rpm: usize,
        tpm: u64,
        tokens: u64,
        now: Instant,
    ) -> Duration {
        while recent
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) >= Duration::from_secs(60))
        {
            recent.pop_front();
        }
        let mut used: u64 = recent.iter().map(|(_, t)| *t).sum();
        let mut count = recent.len();
        let mut wait = Duration::ZERO;
        for (at, spent) in recent.iter() {
            if count < rpm && used + tokens <= tpm {
                break;
            }
            wait = Duration::from_secs(60).saturating_sub(now.duration_since(*at));
            used -= spent;
            count -= 1;
        }
        wait
    }

    /// Reserve quota before sending, so concurrent in-flight requests share the limits.
    fn reserve(&self, tokens: u64) {
        loop {
            let wait = {
                let mut recent = self.recent.lock().unwrap();
                let now = Instant::now();
                let wait = Self::delay(&mut recent, self.rpm, self.tpm, tokens, now);
                if wait.is_zero() {
                    recent.push_back((now, tokens));
                    return;
                }
                wait
            };
            std::thread::sleep(wait + Duration::from_millis(100));
        }
    }

    fn post(&self, system: &str, user: &str, schema: &Value) -> Result<(u16, String)> {
        let mut body = json!({
            "model": self.model,
            "temperature": 0.2,
            "max_tokens": output_budget(&self.model),
            "stream": false,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": format!(
                    "{user}\n\nAnswer with one JSON object and nothing else. It must match this JSON schema: {schema}"
                )},
            ],
        });
        if matches!(
            self.model.as_str(),
            "moonshotai/kimi-k3.1-pro" | "z-ai/glm-5.3-flash" | "thinkingmachines/inkling-2-small"
        ) {
            body["reasoning_effort"] = json!("low");
        }
        if self.model == "deepseek-ai/deepseek-v4.1-flash" {
            // Keep the output budget for the schema answer rather than hidden reasoning.
            body["temperature"] = json!(1.0);
            body["chat_template_kwargs"] =
                json!({"thinking_mode": "chat", "enable_thinking": false});
        }
        if matches!(
            self.model.as_str(),
            "nvidia/nemotron-3.5-super-vl-120b-a12b"
                | "nvidia/nemotron-3.5-lightning-30b-a3b"
                | "qwen/qwen4-35b-a3b"
        ) {
            body["chat_template_kwargs"] = json!({"enable_thinking": false});
        }
        if self.model == "nvidia/nemotron-3-ultra-550b-a55b" {
            // Strict JSON tasks need answer tokens; the previous default spent the
            // entire 2,500-token budget on hidden reasoning and forced local fallback.
            body["chat_template_kwargs"] =
                json!({"enable_thinking": false, "force_nonempty_content": true});
        }
        body["response_format"] = if self.strict.load(Ordering::Relaxed) {
            json!({"type": "json_schema", "json_schema": {"name": "answer", "strict": true, "schema": schema}})
        } else {
            json!({"type": "json_object"})
        };
        http::post_json_auth(
            &format!("{}/chat/completions", self.url),
            &self.key,
            &body.to_string(),
            self.timeout,
        )
    }

    fn attempt(
        &self,
        system: &str,
        user: &str,
        schema: &Value,
        question: u64,
        attempt: u32,
        max_requests: u32,
    ) -> Result<(Value, String, Stats)> {
        let estimate = estimate_tokens(system)
            + estimate_tokens(user)
            + estimate_tokens(&schema.to_string())
            + output_budget(&self.model);
        if estimate > self.tpm {
            bail!(
                "the question is about {estimate} tokens, over the hosted model's {} a minute",
                self.tpm
            );
        }
        for request in 1..=max_requests {
            let waiting = Instant::now();
            self.reserve(estimate);
            progress::log(&format!(
                "hosted #{question}.{attempt}.{request}: sending to {} ({} tokens reserved, {}s timeout, {:.1}s quota wait, schema={})",
                self.model,
                estimate,
                self.timeout.as_secs(),
                waiting.elapsed().as_secs_f64(),
                self.strict.load(Ordering::Relaxed)
            ));
            let started = Instant::now();
            let (status, text) = match self.post(system, user, schema) {
                Ok(response) => response,
                Err(error) => {
                    progress::log(&format!(
                        "hosted #{question}.{attempt}.{request}: transport failure after {:.1}s: {error}",
                        started.elapsed().as_secs_f64()
                    ));
                    return Err(error);
                }
            };
            progress::log(&format!(
                "hosted #{question}.{attempt}.{request}: HTTP {status} after {:.1}s ({} bytes)",
                started.elapsed().as_secs_f64(),
                text.len()
            ));
            if max_requests == 1 && !(200..=299).contains(&status) {
                return Err(refusal(status, &text));
            }
            match status {
                200..=299 => {
                    let reply: Value = serde_json::from_str(&text)?;
                    let prompt = reply["usage"]["prompt_tokens"].as_u64().unwrap_or(estimate);
                    let written = reply["usage"]["completion_tokens"].as_u64().unwrap_or(0);
                    let reasoning =
                        &reply["usage"]["completion_tokens_details"]["reasoning_tokens"];
                    let reasoning_chars = reply["choices"][0]["message"]["reasoning_content"]
                        .as_str()
                        .map_or(0, str::len);
                    progress::log(&format!(
                        "hosted #{question}.{attempt}.{request}: {prompt} prompt tokens, {written} output tokens, reasoning_tokens={reasoning}, reasoning_chars={reasoning_chars}"
                    ));
                    let content = reply["choices"][0]["message"]["content"]
                        .as_str()
                        .filter(|t| !t.trim().is_empty())
                        .ok_or_else(|| anyhow!("empty reply from the hosted model"))?
                        .to_string();
                    // The reservation includes the full output budget. Account for any
                    // underestimate without refunding quota while other calls are in flight.
                    if prompt + written > estimate {
                        self.recent
                            .lock()
                            .unwrap()
                            .push_back((Instant::now(), prompt + written - estimate));
                    }
                    let value = extract_json(&content)?;
                    if !conforms(&value, schema) {
                        bail!("the hosted model's answer does not match the schema");
                    }
                    let seconds = started.elapsed().as_secs_f64().max(0.001);
                    return Ok((
                        value,
                        content,
                        Stats {
                            prompt_tokens: prompt,
                            completion_tokens: written,
                            prompt_per_second: 0.0,
                            tokens_per_second: written as f64 / seconds,
                        },
                    ));
                }
                429 if self.pooled => {
                    // The daily allowance cannot recover during this run.
                    if text.contains("free-models-per-day") {
                        self.failures.store(MAX_FAILURES, Ordering::Relaxed);
                        return Err(refusal(status, &text));
                    }
                    return Err(Busy.into());
                }
                429 => {
                    std::thread::sleep(Duration::from_secs(20));
                }
                500..=599 => std::thread::sleep(Duration::from_secs(5)),
                400 | 422 if self.strict.load(Ordering::Relaxed) => {
                    // Some providers and models take only plain JSON mode.
                    self.strict.store(false, Ordering::Relaxed);
                }
                _ => return Err(refusal(status, &text)),
            }
        }
        bail!("the hosted model kept refusing the request")
    }

    /// One measured request, with no retries or local fallback. Used to compare provider
    /// concurrency without hiding failures behind long retry sequences.
    pub fn probe(
        &self,
        system: &str,
        user: &str,
        schema: &Value,
    ) -> Result<(Value, String, Stats)> {
        let question = NEXT_QUESTION.fetch_add(1, Ordering::Relaxed);
        self.attempt(system, user, schema, question, 1, 1)
    }

    /// Offer a question to each free model in order, then wait and go round
    /// again while they are busy. Running out of rounds closes the pool, so
    /// later questions in the same run do not wait again.
    pub fn ask_pool<'a>(
        pool: &'a [Remote],
        label: &str,
        system: &str,
        user: &str,
        schema: &Value,
    ) -> Result<(&'a Remote, (Value, String, Stats))> {
        Self::rounds(pool, label, (system, user, schema), ROUNDS, PAUSE)
    }

    fn rounds<'a>(
        pool: &'a [Remote],
        label: &str,
        (system, user, schema): (&str, &str, &Value),
        rounds: u32,
        pause: Duration,
    ) -> Result<(&'a Remote, (Value, String, Stats))> {
        let question = NEXT_QUESTION.fetch_add(1, Ordering::Relaxed);
        progress::log(&format!("hosted #{question}: {label}"));
        for round in 1..=rounds {
            if round > 1 {
                std::thread::sleep(pause);
            }
            for remote in pool.iter().filter(|r| r.usable()) {
                match remote.attempt(system, user, schema, question, round, 2) {
                    Ok(answer) => {
                        remote.failures.store(0, Ordering::Relaxed);
                        return Ok((remote, answer));
                    }
                    Err(error) if error.is::<Busy>() => {}
                    Err(error) => {
                        remote.failures.fetch_add(1, Ordering::Relaxed);
                        progress::log(&format!(
                            "hosted #{question}: {} failed: {error}",
                            remote.model
                        ));
                    }
                }
            }
            if !pool.iter().any(Self::usable) {
                bail!("no free model is usable");
            }
        }
        for remote in pool {
            remote.failures.store(MAX_FAILURES, Ordering::Relaxed);
        }
        bail!("free models stayed busy for {rounds} rounds")
    }

    /// Ask the hosted model, trying twice. Three failed questions in a row switch it off
    /// for the rest of the run.
    pub fn ask(&self, system: &str, user: &str, schema: &Value) -> Result<(Value, String, Stats)> {
        self.ask_named("question", system, user, schema)
    }

    /// Ask a named agent question, so request and retry IDs can be traced in parallel logs.
    pub fn ask_named(
        &self,
        label: &str,
        system: &str,
        user: &str,
        schema: &Value,
    ) -> Result<(Value, String, Stats)> {
        let mut last = anyhow!("no attempt made");
        let question = NEXT_QUESTION.fetch_add(1, Ordering::Relaxed);
        progress::log(&format!("hosted #{question}: {label}"));
        for attempt in 1..=2 {
            match self.attempt(system, user, schema, question, attempt, 4) {
                Ok(answer) => {
                    self.failures.store(0, Ordering::Relaxed);
                    return Ok(answer);
                }
                Err(error) => {
                    progress::log(&format!(
                        "hosted #{question}: attempt {attempt}/2 failed: {error}",
                    ));
                    last = error;
                }
            }
        }
        self.failures.fetch_add(1, Ordering::Relaxed);
        Err(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(rpm: usize, tpm: u64) -> Remote {
        Remote {
            url: "http://127.0.0.1:1/v1".into(),
            key: "k".into(),
            model: "m".into(),
            rpm,
            tpm,
            timeout: Duration::from_secs(1),
            strict: AtomicBool::new(true),
            recent: Mutex::new(VecDeque::new()),
            failures: AtomicU32::new(0),
            pooled: false,
        }
    }

    #[test]
    fn only_free_models_can_be_routed_and_errors_hide_the_account() {
        let routes = Remote::free_routes("k", "z-ai/glm-5.3 z-ai/glm-5.3:free a/b:free");
        assert_eq!(
            routes.iter().map(|r| r.model.as_str()).collect::<Vec<_>>(),
            ["z-ai/glm-5.3:free", "a/b:free"]
        );
        assert!(routes.iter().all(|r| r.url == OPENROUTER && r.pooled));
        assert_eq!(Remote::free_routes("k", DECISION_MODELS).len(), 3);
        let error = refusal(
            429,
            r#"{"error":{"message":"daily limit"},"user_id":"user_secret"}"#,
        );
        assert_eq!(error.to_string(), "HTTP 429: daily limit");
        let error = refusal(404, r#"{"detail":"Not found for account 'secret'"}"#);
        assert_eq!(error.to_string(), "HTTP 404: request refused");
    }

    /// Serve the given replies in order, one connection each.
    fn serve(replies: Vec<(u16, &'static str)>) -> String {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for (status, body) in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; length]).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        url
    }

    #[test]
    fn a_busy_pool_waits_for_the_first_free_model_and_stops_at_the_daily_limit() {
        const BUSY: (u16, &str) = (429, r#"{"error":{"message":"Provider returned error"}}"#);
        const DAILY: (u16, &str) = (429, r#"{"error":{"message":"limit free-models-per-day"}}"#);
        const YES: (u16, &str) = (
            200,
            r#"{"choices":[{"message":{"content":"{\"ok\":true}"}}]}"#,
        );
        let schema =
            json!({"type":"object","properties":{"ok":{"type":"boolean"}},"required":["ok"]});
        let pool = |first: Vec<_>, second: Vec<_>| {
            let mut pool = Remote::free_routes("k", "a:free b:free");
            pool[0].url = serve(first);
            pool[1].url = serve(second);
            pool
        };
        let ask = |pool: &[Remote], rounds| {
            Remote::rounds(pool, "q", ("s", "u", &schema), rounds, Duration::ZERO)
                .map(|(r, a)| (r.model.clone(), a.0))
        };
        // Refusals never count as failures. The strongest model goes first.
        let busy = pool(vec![BUSY; 4], vec![BUSY, BUSY, BUSY, YES]);
        assert_eq!(
            ask(&busy, 9).unwrap(),
            ("b:free".into(), json!({"ok":true}))
        );
        assert!(busy.iter().all(Remote::usable));
        // An exhausted allowance ends the wait immediately.
        let spent = pool(vec![DAILY], vec![DAILY]);
        assert!(ask(&spent, 9).is_err());
        assert!(!spent.iter().any(Remote::usable));
        // A pool that never clears is closed for the rest of the run.
        let full = pool(vec![BUSY; 2], vec![BUSY; 2]);
        assert!(ask(&full, 2).is_err());
        assert!(!full.iter().any(Remote::usable));
    }

    #[test]
    fn answers_are_checked_against_the_schema() {
        let schema = json!({"type": "object", "required": ["action", "buys"], "properties": {
            "action": {"type": "string", "enum": ["KEEP", "SELL"]},
            "buys": {"type": "array", "minItems": 1, "maxItems": 2, "items": {"type": "object",
                "required": ["weight"], "properties": {"weight": {"type": "integer", "minimum": 1, "maximum": 3}}}}}});
        assert!(conforms(
            &json!({"action": "KEEP", "buys": [{"weight": 2}]}),
            &schema
        ));
        assert!(!conforms(
            &json!({"action": "HOLD", "buys": [{"weight": 2}]}),
            &schema
        ));
        assert!(!conforms(&json!({"action": "KEEP", "buys": []}), &schema));
        assert!(!conforms(
            &json!({"action": "KEEP", "buys": [{"weight": 9}]}),
            &schema
        ));
        assert!(!conforms(&json!({"buys": [{"weight": 1}]}), &schema));
        assert!(!conforms(&json!("KEEP"), &schema));
    }

    #[test]
    fn requests_are_paced_to_the_limits() {
        let r = remote(2, 1000);
        let now = Instant::now();
        assert!(r.wait_for(400, now).is_zero());
        r.recent.lock().unwrap().push_back((now, 700));
        // 700 + 400 is over the token limit, so wait for the first request to age out.
        assert!(r.wait_for(400, now) > Duration::from_secs(59));
        assert!(r.wait_for(200, now).is_zero());
        r.recent.lock().unwrap().push_back((now, 100));
        // Two requests in the minute is the request limit.
        assert!(r.wait_for(10, now) > Duration::from_secs(59));
        assert_eq!(estimate_tokens("abcdefg"), 2);
    }

    #[test]
    fn concurrent_requests_reserve_quota_before_they_start() {
        let r = remote(8, 800);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| r.reserve(100));
            }
        });
        assert_eq!(r.recent.lock().unwrap().len(), 8);
        assert!(r.wait_for(1, Instant::now()) > Duration::from_secs(59));
    }

    #[test]
    fn a_benchmark_probe_reports_http_errors_without_retrying_or_disabling_the_model() {
        use std::io::{BufRead, BufReader, Read, Write};
        for model in [
            "deepseek-ai/deepseek-v4.1-flash",
            "nvidia/nemotron-3-ultra-550b-a55b",
            "nvidia/nemotron-3.5-super-vl-120b-a12b",
            "nvidia/nemotron-3.5-lightning-30b-a3b",
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
                let mut request = vec![0; length];
                reader.read_exact(&mut request).unwrap();
                let body = r#"{"error":"rate limited"}"#;
                write!(stream, "HTTP/1.1 429 Too Many Requests\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                serde_json::from_slice::<Value>(&request).unwrap()
            });
            let mut r = remote(20, 60_000);
            r.url = format!("http://{address}/v1");
            r.model = model.into();
            let error = r
                .probe("system", "user", &json!({"type":"object"}))
                .unwrap_err();
            assert!(error.to_string().contains("HTTP 429"));
            assert!(
                r.usable(),
                "a probe does not alter the production circuit breaker"
            );
            let body = server.join().unwrap();
            assert_eq!(body["stream"], false);
            if model.starts_with("deepseek") {
                assert_eq!(body["chat_template_kwargs"]["thinking_mode"], "chat");
            } else if model.contains("ultra") {
                assert_eq!(body["chat_template_kwargs"]["force_nonempty_content"], true);
                assert!(body["chat_template_kwargs"].get("thinking_mode").is_none());
            }
            assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
            assert!(body["chat_template_kwargs"].get("thinking").is_none());
        }
    }

    #[test]
    fn an_oversized_question_and_a_dead_server_fail_cleanly() {
        let r = remote(10, 100);
        let schema = json!({"type": "object"});
        let error = r
            .ask("s", &"x".repeat(2000), &schema)
            .unwrap_err()
            .to_string();
        assert!(error.contains("over the hosted model's"), "{error}");
        let r = remote(10, 100_000);
        for _ in 0..MAX_FAILURES {
            assert!(r.usable());
            assert!(r.ask("s", "u", &schema).is_err());
        }
        assert!(!r.usable());
    }
}
