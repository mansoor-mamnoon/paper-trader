//! The six agents: what each one is told, what it is shown and what it must answer.
//!
//! Every answer is JSON held to a schema by the model server, so a choice is always one of
//! the allowed values: a real sector, a stock on the list, KEEP or SELL.

use crate::llm::Brain;
use crate::models::Agent;
use crate::sectors::{self, SECTORS};
use crate::store::{Entry, SectorNote, Tagged};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The kinds of catalyst a headline can be, with what each means.
pub const CATALYSTS: [(&str, &str); 12] = [
    (
        "product_launch",
        "a new product, model, drug or service people are excited about",
    ),
    (
        "big_deal",
        "a major contract, partnership, investment or customer win",
    ),
    (
        "earnings_beat",
        "results well above expectations or guidance raised",
    ),
    (
        "upgrade",
        "an analyst upgrade or a sharply higher price target",
    ),
    (
        "approval",
        "a regulatory or FDA approval, or a decisive court win",
    ),
    (
        "policy",
        "legislation, government spending, tariffs or rules that help the business",
    ),
    ("takeover", "a merger, acquisition or buyout approach"),
    (
        "retail_frenzy",
        "viral retail attention, a short squeeze or meme momentum",
    ),
    (
        "demand_boom",
        "surging demand, sales, prices or an industry-wide boom",
    ),
    (
        "bad_news",
        "a miss, guidance cut, downgrade, probe, recall, dilution or serious lawsuit",
    ),
    (
        "noise",
        "executive changes, routine filings, dividends, conference appearances, market wraps, opinion pieces, lists",
    ),
    ("unrelated", "not about this company"),
];

/// Catalyst labels that are reasons to buy.
pub fn bullish_labels() -> Vec<&'static str> {
    CATALYSTS
        .iter()
        .map(|(label, _)| *label)
        .filter(|l| !matches!(*l, "bad_news" | "noise" | "unrelated"))
        .collect()
}

/// What the tape and the crowd say about one stock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overnight: Option<crate::overnight::Observation>,
    /// Most recent dated bars, newest first, for distinguishing calendar and trading days.
    #[serde(default)]
    pub session_dates: Vec<String>,
    pub price: f64,
    pub market_cap: f64,
    pub change_1d: f64,
    pub change_5d: Option<f64>,
    pub change_20d: Option<f64>,
    pub relative_volume: Option<f64>,
    pub below_high: Option<f64>,
    pub reddit: u32,
    pub reddit_before: u32,
    pub trending: Vec<String>,
    pub buzz: f64,
}

/// The analyst's case for owning a stock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Case {
    pub catalyst: String,
    pub thesis: String,
    /// 1 to 10.
    pub upside: i64,
    /// What would prove the case wrong.
    pub kill: String,
    /// The headline the analyst rests the case on. Empty when the case rests on the
    /// sector's driver or there is no case.
    #[serde(default)]
    pub evidence: String,
}

/// The skeptic's answer to the case.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rebuttal {
    /// Exact source passage the skeptic found supports new exposure.
    #[serde(default)]
    pub support_quote: String,
    pub objection: String,
    pub priced_in: bool,
    /// `stands`, `weakened` or `broken`.
    pub verdict: String,
}

/// What the account already has riding on a stock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Holding {
    pub cost: f64,
    pub market_value: f64,
    pub pnl_pct: f64,
    pub days_held: i64,
    /// The case made when it was bought.
    pub thesis: String,
    /// Original cited headline, retained independently of today's news window.
    #[serde(default)]
    pub entry_evidence: Option<Tagged>,
    /// Earlier decisions about it, newest first.
    pub history: Vec<Entry>,
    /// Later order reviews, kept separate from original historical claims.
    #[serde(default)]
    pub reviews: Vec<String>,
}

/// Everything the desk knows about one stock today.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub symbol: String,
    pub name: String,
    /// Newsbook sector id.
    pub sector: String,
    /// Verified sector sample, independent of the scout narrative.
    #[serde(default)]
    pub sector_tape: String,
    pub facts: Facts,
    pub headlines: Vec<Tagged>,
    pub holding: Option<Holding>,
    pub case: Option<Case>,
    pub rebuttal: Option<Rebuttal>,
}

/// New exposure requires an actual catalyst and a completed, unbroken debate.
/// A missing skeptic is a research failure, not an implicit endorsement.
pub fn purchase_eligible(card: &Card) -> bool {
    card.case
        .as_ref()
        .is_some_and(|case| bullish_labels().contains(&case.catalyst.as_str()))
        && card.rebuttal.as_ref().is_some_and(|r| {
            !r.support_quote.is_empty() && matches!(r.verdict.as_str(), "stands" | "weakened")
        })
}

fn text(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn string(max: u32) -> Value {
    json!({"type": "string", "minLength": 1, "maxLength": max})
}

fn object(properties: &Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

fn signed(value: f64) -> String {
    format!("{value:+.1}%")
}

fn money(value: f64) -> String {
    if value >= 1.0e12 {
        format!("${:.1} trillion", value / 1.0e12)
    } else if value >= 1.0e9 {
        format!("${:.1} billion", value / 1.0e9)
    } else {
        format!("${:.0} million", value / 1.0e6)
    }
}

/// The numbers about a stock in one or two lines.
pub fn facts_line(facts: &Facts) -> String {
    let mut line = if facts.price > 0.0 {
        format!("Price ${:.2}", facts.price)
    } else {
        "Current price unavailable".into()
    };
    if facts.market_cap > 0.0 {
        let _ = write!(line, ", company worth {}", money(facts.market_cap));
    }
    if facts.price > 0.0 {
        let _ = write!(line, ". Latest session {}", signed(facts.change_1d));
    }
    if let Some(v) = facts.change_5d {
        let _ = write!(line, ", 5 sessions {}", signed(v));
    }
    if let Some(v) = facts.change_20d {
        let _ = write!(line, ", 20 sessions {}", signed(v));
    }
    if let Some(v) = facts.relative_volume {
        let _ = write!(line, ". Volume {v:.1}x its 20-session average");
    }
    if let Some(v) = facts.below_high {
        let _ = write!(line, ". {v:.0}% below its 3-month high");
    }
    line.push_str(". ");
    if facts.reddit > 0 || facts.reddit_before > 0 {
        let _ = write!(
            line,
            "Reddit mentions in the last 24 hours: {} (the day before: {}). ",
            facts.reddit, facts.reddit_before
        );
    } else {
        line.push_str("No notable Reddit chatter. ");
    }
    if !facts.trending.is_empty() {
        let _ = write!(line, "Trending on {}.", facts.trending.join(" and "));
    }
    if !facts.session_dates.is_empty() {
        let _ = write!(
            line,
            " Observed trading sessions (newest first): {}.",
            facts.session_dates.join(", ")
        );
    }
    line.trim().to_string()
}

fn headline_lines(headlines: &[Tagged], today: &str) -> String {
    if headlines.is_empty() {
        return "  (no headlines found)\n".into();
    }
    let mut out = String::new();
    for (i, h) in headlines.iter().enumerate() {
        let published_day = chrono::DateTime::from_timestamp(h.published as i64, 0)
            .filter(|_| h.published > 0.0)
            .map(|at| at.format("%Y-%m-%d").to_string());
        let when = if published_day.as_deref() == Some(today) {
            "today"
        } else {
            published_day
                .as_deref()
                .unwrap_or("publication date unknown")
        };
        let label = if h.label.is_empty() {
            String::new()
        } else {
            format!(" [{}, buzz {}/3]", h.label, h.buzz)
        };
        let tone = if h.tone.is_empty() {
            String::new()
        } else {
            format!(" [FinBERT: {} {:+.2}]", h.tone, h.tone_score)
        };
        let source = if h.source.is_empty() {
            String::new()
        } else {
            format!(" ({})", h.source)
        };
        let _ = writeln!(out, "  {}. {when}{label}{tone}: {}{source}", i + 1, h.title);
    }
    out
}

fn entry_line(h: &Tagged) -> String {
    let date = chrono::DateTime::from_timestamp(h.published as i64, 0)
        .filter(|_| h.published > 0.0)
        .map_or_else(
            || "date unknown".to_string(),
            |d| d.format("%Y-%m-%d").to_string(),
        );
    format!(
        "ENTRY EVIDENCE (historical context, not a new catalyst): {date}: {}",
        h.title
    )
}

/// Signal-time evidence shared by both researchers.
fn current_dossier(card: &Card, sector_note: Option<&SectorNote>, today: &str) -> String {
    let mut out = format!(
        "DATE: {today} (calendar date; fiscal-year labels are not publication dates)\nSTOCK: {} ({})\nSECTOR: {}\n",
        card.symbol,
        card.name,
        sectors::name_of(&card.sector)
    );
    if !card.sector_tape.is_empty() {
        let _ = writeln!(
            out,
            "VERIFIED SECTOR SAMPLE (authoritative over model commentary): {}",
            card.sector_tape
        );
    }
    out.push_str("NUMBERS describe the latest completed session. A headline publication date is not its event date. Headline price moves may refer to earlier sessions and must not replace NUMBERS. Classifier labels and sentiment are model opinions, not independent verification.\n");
    if let Some(note) = sector_note {
        let _ = writeln!(
            out,
            "SECTOR NEWSBOOK TODAY (heat {}/10, {}): {}",
            note.heat, note.outlook, note.entry
        );
        let _ = writeln!(out, "Sector driver source: {}", note.driver);
    }
    let _ = writeln!(out, "NUMBERS: {}", facts_line(&card.facts));
    write_overnight(&mut out, card);
    let _ = write!(
        out,
        "HEADLINES (published on the day shown; the label and buzz score are the classifier's; FinBERT is a separate small model that scores each headline's tone from -1 to +1 and is a second opinion: a bullish label on a headline FinBERT reads as negative deserves a second look):\n{}",
        headline_lines(&card.headlines, today)
    );
    out
}

pub fn dossier(card: &Card, sector_note: Option<&SectorNote>, today: &str) -> String {
    let mut out = current_dossier(card, sector_note, today);
    if let Some(headline) = card
        .holding
        .as_ref()
        .and_then(|h| h.entry_evidence.as_ref())
    {
        let _ = writeln!(out, "{}", entry_line(headline));
    }
    if let Some(holding) = &card.holding {
        let _ = writeln!(
            out,
            "THE ACCOUNT OWNS THIS STOCK: held {} days, ${:.2} paid, now worth ${:.2} ({}).",
            holding.days_held,
            holding.cost,
            holding.market_value,
            signed(holding.pnl_pct)
        );
        if !holding.thesis.is_empty() {
            let _ = writeln!(
                out,
                "Historical entry thesis (claims, not current facts): {}",
                holding.thesis
            );
        }
        for entry in &holding.history {
            let _ = writeln!(
                out,
                "  {} original journal proposal {} (not proof of execution): {}",
                entry.day, entry.kind, entry.text
            );
        }
    }
    if let Some(holding) = &card.holding {
        for review in &holding.reviews {
            let _ = writeln!(out, "ORDER REVIEW OUTCOME: {review}");
        }
    }
    out
}

fn write_overnight(out: &mut String, card: &Card) {
    if let Some(o) = &card.facts.overnight {
        let _ = writeln!(
            out,
            "OVERNIGHT RESEARCH: first to last observed price {:+.2}% across {} positive-volume five-minute bars. Coverage may be partial. Use as context only; the regular session provides execution prices.",
            o.change_pct(),
            o.bars
        );
    }
}

/// A stock in a few lines, as the manager reads it.
pub fn summary(card: &Card) -> String {
    let mut out = format!(
        "{} ({}), {}. {}\n",
        card.symbol,
        card.name,
        sectors::name_of(&card.sector),
        facts_line(&card.facts)
    );
    write_overnight(&mut out, card);
    if let Some(holding) = &card.holding {
        let _ = writeln!(
            out,
            "  Owned {} days, {} so far. Bought because: {}",
            holding.days_held,
            signed(holding.pnl_pct),
            if holding.thesis.is_empty() {
                "(bought by the previous desk on a momentum ranking, with no news case)"
            } else {
                &holding.thesis
            }
        );
        if let Some(h) = &holding.entry_evidence {
            let _ = writeln!(out, "{}", entry_line(h));
        }
        for entry in holding.history.iter().take(3) {
            let _ = writeln!(
                out,
                "  {} original journal proposal {} (not proof of execution): {}",
                entry.day, entry.kind, entry.text
            );
        }
    }
    if let Some(holding) = &card.holding {
        for review in &holding.reviews {
            let _ = writeln!(out, "  ORDER REVIEW OUTCOME: {review}");
        }
    }
    for (index, h) in card
        .headlines
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            card.holding.is_some()
                || (h.buzz >= 2 && !matches!(h.label.as_str(), "noise" | "unrelated"))
        })
        .take(if card.holding.is_some() {
            card.headlines.len()
        } else {
            3
        })
    {
        let published = chrono::DateTime::from_timestamp(h.published as i64, 0)
            .filter(|_| h.published > 0.0)
            .map_or_else(|| "unknown".into(), |at| at.format("%Y-%m-%d").to_string());
        let _ = writeln!(
            out,
            "  H{} (published {published}, {}): {}",
            index + 1,
            h.label,
            h.title
        );
    }
    match &card.case {
        Some(case) => {
            let _ = writeln!(
                out,
                "  Analyst (upside {}/10, catalyst {}): {} Wrong if: {}",
                case.upside, case.catalyst, case.thesis, case.kill
            );
            if !case.evidence.is_empty() {
                let _ = writeln!(out, "  Rests on the headline: {}", case.evidence);
            }
        }
        None => out.push_str("  Analyst: no case was made.\n"),
    }
    if let Some(rebuttal) = &card.rebuttal {
        let _ = writeln!(
            out,
            "  Skeptic (case {}{}): {}",
            rebuttal.verdict,
            if rebuttal.priced_in {
                ", claims move is priced in"
            } else {
                ""
            },
            rebuttal.objection
        );
    }
    out
}

const SCOUT: &str = "You keep one sector's page in a trading desk's newsbook. Each day you write what happened in the sector that could move its stocks over the next few days: laws passed or moving through, government money, demand, prices, big deals, product launches, approvals, and waves of investor excitement. Name companies and tickers when the headlines do. Compare with your earlier entries and say what is new, what is still going, and what has faded. Ignore executive changes, routine filings, dividends and generic market commentary. Use only what you are shown. Tape percentages describe only the disclosed sample, never the whole sector; preserve the coverage qualification. Prefer the numeric tape to earlier model commentary. Write concise, complete sentences within the field limits. Heat is how much is happening for investors: 0 is nothing, 5 is a normal busy day, 10 is the story everyone is talking about.";

/// What a scout is shown.
#[derive(Clone, Debug, Default)]
pub struct ScoutBrief {
    pub day: String,
    pub sector: String,
    /// How the sector's stocks traded, in one line.
    pub tape: String,
    /// The sector's most-buzzed stocks, one per line.
    pub names: Vec<String>,
    pub headlines: Vec<String>,
    /// FinBERT's count of positive, negative and neutral headlines, in one line.
    pub tone: String,
    /// Earlier entries, newest first.
    pub history: Vec<SectorNote>,
}

/// Write one sector's newsbook entry.
pub fn scout(brain: &dyn Brain, brief: &ScoutBrief) -> Result<SectorNote> {
    let mut user = format!(
        "SECTOR: {}\nDATE: {}\nTAPE: {}\n\nMOST TALKED-ABOUT STOCKS IN THE SECTOR TODAY:\n",
        sectors::name_of(&brief.sector),
        brief.day,
        brief.tape
    );
    if brief.names.is_empty() {
        user.push_str("  (none stood out)\n");
    }
    for name in &brief.names {
        let _ = writeln!(user, "  - {name}");
    }
    user.push_str("\nHEADLINES FROM THE LAST TWO DAYS:\n");
    if brief.headlines.is_empty() {
        user.push_str("  (no headlines found)\n");
    }
    for headline in &brief.headlines {
        let _ = writeln!(user, "  - {headline}");
    }
    if !brief.tone.is_empty() {
        let _ = writeln!(
            user,
            "  Tone of these headlines by FinBERT, a financial sentiment model: {}",
            brief.tone
        );
    }
    user.push_str("\nYOUR EARLIER ENTRIES:\n");
    if brief.history.is_empty() {
        user.push_str("  (none: this is the first entry)\n");
    }
    for note in &brief.history {
        let _ = writeln!(
            user,
            "  {} (heat {}, {}): {}",
            note.day, note.heat, note.outlook, note.entry
        );
    }
    user.push_str("\nWrite today's entry. In driver_headline select the numbered source reporting the sector's business or policy event, or 0 if none qualifies. Executive changes, price reactions and commentary alone cannot qualify.");
    let schema = object(
        &json!({
            "entry": string(480),
            "driver_headline": {"type":"integer","minimum":0,"maximum":brief.headlines.len()},
            "heat": {"type": "integer", "minimum": 0, "maximum": 10},
            "outlook": {"type": "string", "enum": ["bullish", "neutral", "bearish"]},
        }),
        &["entry", "driver_headline", "heat", "outlook"],
    );
    let answer = brain.ask(Agent::Scout, &brief.sector, SCOUT, &user, &schema)?;
    let entry = text(&answer, "entry");
    if entry.is_empty() {
        bail!("the scout wrote nothing");
    }
    Ok(SectorNote {
        day: brief.day.clone(),
        sector: brief.sector.clone(),
        heat: answer["heat"].as_i64().unwrap_or(0).clamp(0, 10),
        outlook: text(&answer, "outlook"),
        entry,
        driver: answer["driver_headline"]
            .as_u64()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| brief.headlines.get(i as usize))
            .cloned()
            .unwrap_or_default(),
    })
}

const STRATEGIST: &str = "You set sector strategy for a small stock account that trades news buzz and may hold cash. Read the sector newsbook and choose up to three sectors where excitement is strongest and most likely to keep pushing prices up over the next few days. Prefer sectors with a concrete driver, such as a law, a spending wave, a product cycle or a wave of deals, over sectors that are merely busy. Only select sectors with a cited business or policy driver. Ignore executive changes, price recaps and unsupported explanations for a rally. Concentrate: fewer sectors is better. Numeric tape is authoritative over scout narratives and earlier choices. Preserve sample coverage: a buzz-selected sample does not establish whole-sector breadth. Never turn 10% advancing into zero gainers. Write concise, complete sentences within the field limits. Your earlier choices are shown so you can stay with a story that is working or leave one that has faded.";

/// The strategist's choice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    pub sectors: Vec<String>,
    pub thesis: String,
}

/// Choose the sectors to trade from today's newsbook.
pub fn strategist(
    brain: &dyn Brain,
    day: &str,
    notes: &[SectorNote],
    tapes: &BTreeMap<String, String>,
    held: &BTreeMap<String, Vec<String>>,
    earlier: &[Entry],
    max: usize,
) -> Result<Focus> {
    let mut user = format!("DATE: {day}\n\nTODAY'S NEWSBOOK:\n");
    for note in notes {
        let _ = writeln!(
            user,
            "- {} [id {}]: heat {}/10, {}. Driver: {}. {}\n  Tape: {}",
            sectors::name_of(&note.sector),
            note.sector,
            note.heat,
            note.outlook,
            note.driver,
            note.entry,
            tapes.get(&note.sector).map_or("unknown", String::as_str)
        );
    }
    user.push_str("\nWHAT THE ACCOUNT HOLDS NOW:\n");
    if held.is_empty() {
        user.push_str("  (nothing)\n");
    }
    for (sector, symbols) in held {
        let _ = writeln!(
            user,
            "  {}: {}",
            sectors::name_of(sector),
            symbols.join(", ")
        );
    }
    user.push_str("\nYOUR EARLIER CHOICES:\n");
    if earlier.is_empty() {
        user.push_str("  (none yet)\n");
    }
    for entry in earlier {
        let _ = writeln!(user, "  {}: {}", entry.day, entry.text);
    }
    let _ = write!(
        user,
        "\nChoose zero to {max} sector ids with qualifying business events and explain the choice in two or three sentences."
    );
    let ids: Vec<&str> = notes
        .iter()
        .filter(|n| !n.driver.is_empty())
        .map(|n| n.sector.as_str())
        .collect();
    if ids.is_empty() {
        return Ok(Focus {
            sectors: Vec::new(),
            thesis: "No sector had a cited driver.".into(),
        });
    }
    let schema = object(
        &json!({
            "thesis": string(500),
            "focus": {"type": "array", "minItems": 0, "maxItems": max, "items": {"type": "string", "enum": ids}},
        }),
        &["thesis", "focus"],
    );
    let answer = brain.ask(Agent::Strategist, "sectors", STRATEGIST, &user, &schema)?;
    let mut chosen = Vec::new();
    for id in answer["focus"].as_array().into_iter().flatten() {
        if let Some(id) = id.as_str()
            && ids.contains(&id)
            && !chosen.contains(&id.to_string())
            && chosen.len() < max
        {
            chosen.push(id.to_string());
        }
    }
    Ok(Focus {
        sectors: chosen,
        thesis: text(&answer, "thesis"),
    })
}

const CLASSIFIER: &str = "You label news headlines for a trading desk that buys stocks on fresh buzz. For each numbered headline about the named company, choose the one label that fits and score its buzz from 0 to 3: 0 is nothing an investor would act on, 1 is minor, 2 is a real catalyst, 3 is a major catalyst that people will be talking about. Judge only what the headline says. Classify the subject of the event. A headline about a leveraged fund tracking this stock is unrelated. A results release without an explicit beat or guidance increase is noise. A price move or executive change alone is noise even when it affects peers. A headline about another company, or about the market in general, is unrelated.";

/// Label a batch of one stock's headlines. Returns `(headline id, label, buzz)`.
pub fn classify(
    brain: &dyn Brain,
    symbol: &str,
    company: &str,
    batch: &[Tagged],
) -> Result<Vec<(i64, String, i64)>> {
    let mut user = format!("COMPANY: {company} (ticker {symbol})\n\nLABELS:\n");
    for (label, meaning) in CATALYSTS {
        let _ = writeln!(user, "  {label}: {meaning}");
    }
    user.push_str("\nHEADLINES:\n");
    for (i, h) in batch.iter().enumerate() {
        let _ = writeln!(user, "  {}. {}", i + 1, h.title);
    }
    let _ = write!(user, "\nLabel all {} headlines in order.", batch.len());
    let labels: Vec<&str> = CATALYSTS.iter().map(|(l, _)| *l).collect();
    let schema = object(
        &json!({"labels": {
            "type": "array", "minItems": batch.len(), "maxItems": batch.len(),
            "items": object(
                &json!({
                    "n": {"type": "integer", "minimum": 1, "maximum": batch.len()},
                    "label": {"type": "string", "enum": labels},
                    "buzz": {"type": "integer", "minimum": 0, "maximum": 3},
                }),
                &["n", "label", "buzz"],
            ),
        }}),
        &["labels"],
    );
    let answer = brain.ask(Agent::Classifier, symbol, CLASSIFIER, &user, &schema)?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (position, item) in answer["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let n = item["n"].as_u64().map_or(position + 1, |n| n as usize);
        let Some(headline) = n.checked_sub(1).and_then(|i| batch.get(i)) else {
            continue;
        };
        let label = text(item, "label");
        if !labels.contains(&label.as_str()) || !seen.insert(headline.id) {
            continue;
        }
        let buzz = if matches!(label.as_str(), "noise" | "unrelated") {
            0
        } else {
            item["buzz"].as_i64().unwrap_or(0).clamp(0, 3)
        };
        out.push((headline.id, label, buzz));
    }
    if out.is_empty() {
        bail!("the classifier labelled nothing");
    }
    Ok(out)
}

const ANALYST: &str = "You are the analyst on a trading desk that buys stocks on news buzz. Make the strongest honest case for owning this stock over the next few days. What counts: a fresh catalyst people are excited about, such as a product launch, a big deal, a policy tailwind, a results beat, an approval, a takeover approach, a demand boom or a surge of retail attention, and signs the crowd is arriving, such as rising Reddit mentions, trending lists and unusual volume. A strong sector driver counts when it clearly lifts this company's business: higher oil prices for an oil producer, a law or a spending wave that funds its products, a boom in its industry; label it policy or demand_boom. Results that beat expectations or raise guidance count as earnings_beat. What does not count: executive changes, routine filings, dividends, conference appearances, or the mere fact that the price has been rising. An upcoming earnings date is neither a reason to buy nor a reason to avoid. Use only the facts in the file and never invent news. If the file holds no real catalyst, say so plainly, choose catalyst none and score the upside low. Upside is 1 to 10: how likely and how far the stock rises over the next few days.";

fn case_schema(headlines: usize) -> Value {
    let mut labels = bullish_labels();
    labels.push("none");
    object(
        &json!({
            "evidence": {"type": "integer", "minimum": 0, "maximum": headlines},
            "catalyst": {"type": "string", "enum": labels},
            "thesis": string(420),
            "upside": {"type": "integer", "minimum": 1, "maximum": 10},
            "kill": string(180),
        }),
        &["evidence", "catalyst", "thesis", "upside", "kill"],
    )
}

/// Catalysts that may rest on the sector's driver with no company headline.
fn sector_catalyst(label: &str) -> bool {
    matches!(label, "policy" | "demand_boom")
}

/// Make the case for one stock.
pub fn analyst(
    brain: &dyn Brain,
    card: &Card,
    note: Option<&SectorNote>,
    today: &str,
) -> Result<Case> {
    let user = format!(
        "{}\nFirst give in `evidence` the number from HEADLINES only for the one headline that your case rests on, or 0 if no headline supports a case. Quote only what that headline says: do not add names, numbers or events it does not contain. Then state the main catalyst, the case in one or two concise complete sentences within the field limit, the upside score, and in `kill` the one development that would prove the case wrong.",
        current_dossier(card, note, today)
    );
    let schema = case_schema(card.headlines.len());
    let answer = brain.ask(Agent::Analyst, &card.symbol, ANALYST, &user, &schema)?;
    let mut thesis = text(&answer, "thesis");
    if thesis.is_empty() {
        bail!("the analyst wrote no case");
    }
    let mut catalyst = text(&answer, "catalyst");
    let mut upside = answer["upside"].as_i64().unwrap_or(1).clamp(1, 10);
    let cited = answer["evidence"]
        .as_u64()
        .and_then(|n| (n as usize).checked_sub(1))
        .and_then(|i| card.headlines.get(i))
        .filter(|h| bullish_labels().contains(&h.label.as_str()) && h.buzz >= 2);
    // A case must rest on a real headline, or on the sector's driver for a sector catalyst.
    let sector_support = answer["evidence"].as_u64() == Some(0)
        && sector_catalyst(&catalyst)
        && note.is_some_and(|n| {
            n.day == today
                && n.sector == card.sector
                && n.outlook == "bullish"
                && !n.driver.trim().is_empty()
        });
    if catalyst != "none" && cited.is_none() && !sector_support {
        thesis = format!(
            "No qualifying current source was cited for new exposure. The analyst had said: {thesis}"
        );
        catalyst = "none".into();
        upside = upside.min(3);
    }
    Ok(Case {
        evidence: if catalyst == "none" {
            String::new()
        } else {
            cited.map(|h| h.title.clone()).unwrap_or_default()
        },
        catalyst,
        thesis,
        upside,
        kill: text(&answer, "kill"),
    })
}

const SKEPTIC: &str = "You are the skeptic on a trading desk that buys stocks on news buzz. The analyst has made a case for a stock. Attack it using the same file. Is the catalyst real, about this company, and fresh, or is it old news? Has the price already made the move, so a buyer today is late? Is the buzz fading compared with yesterday? Did the analyst lean on something the file does not say? Use the explicit DATE in the file for date arithmetic. Fiscal labels such as Q3 2027 can be reported during calendar 2026; they do not make a published report future or fabricated. Distinguish the current analyst case from the historical entry thesis: do not attribute entry-day volume or social claims to today's analyst. A lack of new headlines is not proof the entry thesis is false. A price move alone is not proof that a catalyst is fully priced in. Respect the date and source of each claim, including conflicting current and entry headlines. Give the single strongest objection in one concise complete sentence within the field limit. Then give your verdict. Stands: the objection is minor. Weakened: the catalyst is real but the timing, the price or the fading buzz makes the trade worse than the analyst says; most honest cases with a flaw are this. Broken: the catalyst is false, is not about this company, is contradicted by the file, or the headline the analyst cites does not say what the analyst claims. You only ever argue against buying: if the analyst found no catalyst, agree and say what makes the stock worth avoiding, and never make the case for it yourself. Do not object for the sake of it: if the case is good, say it stands.";

/// Attack the analyst's case for one stock.
pub fn skeptic(
    brain: &dyn Brain,
    card: &Card,
    case: &Case,
    note: Option<&SectorNote>,
    today: &str,
) -> Result<Rebuttal> {
    // Critique today's case without importing entry-day statistics as current claims.
    let historical = card
        .holding
        .as_ref()
        .and_then(|h| h.entry_evidence.as_ref())
        .map(entry_line)
        .unwrap_or_default();
    let source = if case.catalyst == "none" {
        ""
    } else if case.evidence.is_empty() {
        note.map_or("", |n| n.driver.as_str())
    } else {
        &case.evidence
    };
    let user = format!(
        "{}\n{historical}\nTHE ANALYST'S CASE (catalyst {}, upside {}/10): {}\nThe headline the analyst rests it on: {}\nThe analyst says the case is wrong if: {}\n\nSource for new exposure: {source}\nIndependently decide if this source explicitly reports the claimed catalyst for this company or an applicable sector business driver. For supported cases, copy a contiguous phrase of at least two words establishing the event into support_quote. Otherwise return an empty support_quote. A fund tracking the company is a different security. A results announcement does not establish a beat. A price rally, CEO change or higher trading volume does not establish increased business demand. Distinguish evidence of a deal or target raise from claims about its size or return. Check each material claim against its attributed source. Give your strongest objection, say whether the move is already priced in, and give your verdict.",
        current_dossier(card, note, today),
        case.catalyst,
        case.upside,
        case.thesis,
        if case.catalyst == "none" {
            "(no qualifying current catalyst)"
        } else if case.evidence.is_empty() {
            "(none: it rests on the sector's driver)"
        } else {
            &case.evidence
        },
        case.kill
    );
    let schema = object(
        &json!({
            "support_quote": {"type":"string", "maxLength":350},
            "objection": string(360),
            "priced_in": {"type": "boolean"},
            "verdict": {"type": "string", "enum": ["stands", "weakened", "broken"]},
        }),
        &["support_quote", "objection", "priced_in", "verdict"],
    );
    let answer = brain.ask(Agent::Skeptic, &card.symbol, SKEPTIC, &user, &schema)?;
    let quote = text(&answer, "support_quote");
    let support_quote = if quote.split_whitespace().count() >= 2 && source.contains(&quote) {
        quote
    } else {
        String::new()
    };
    Ok(Rebuttal {
        support_quote,
        objection: text(&answer, "objection"),
        priced_in: answer["priced_in"].as_bool().unwrap_or(false),
        verdict: text(&answer, "verdict"),
    })
}

const MANAGER: &str = "You manage a $1,000 stock account that trades news buzz. Rules you cannot change: cash is allowed when evidence is weak, it holds at most eight individual stocks, no stock may grow past a quarter of the account by purchase, and every holding is decided again every day. Your choices must pass the evidence checks. Earlier notes and decisions are historical model claims, not facts or fills. Order review outcomes supersede cancelled proposals; do not repeat rejected reasons without new supporting evidence. Use DATE for calendar arithmetic. Holding is the default. Sell a stock when its case is broken: bad news, the catalyst has clearly played out, or the buzz and the volume have died away for several days. Also sell when a candidate is clearly better after the cost of swapping. A quiet day or a small dip is not a reason to sell. A stock bought on a false or unsupported thesis should be sold. A lack of new headlines does not invalidate an existing thesis. Distinguish a factual contradiction from a quiet day; a price dip alone does not prove a catalyst is priced in. Do not sell because of an executive change or an upcoming earnings date. Each swap costs about 0.6% in fees and slippage, so a replacement must clearly beat what it replaces after that cost; do not swap one story for another that is only slightly better. There is no minimum holding period: you may sell any holding, including one bought at the latest open, when the evidence supports replacing it after costs. Buy only stocks the analyst made a case for; the skeptic tells you what could go wrong, not what to buy. Broken or missing skeptic research disqualifies a new purchase. Do not treat speculative rebounds, distance below highs or small weights as repairs for weak evidence. Cash is preferable to a forced replacement. Use the verified sector samples and current NUMBERS over narratives, headline moves and historical notes. Attribute each material figure, target and date to its own headline. An upgrade and a separate article about possible upside do not establish the same target. Distinguish current and historical outlooks when they conflict. Headline publication today does not prove the underlying event is new. Classifier labels are model opinions. Weigh the analyst against the skeptic and decide. Write concise, complete sentences within the field limits.";

/// What the manager remembers from earlier days.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    /// The manager's notes to itself, newest first.
    pub notes: Vec<Entry>,
    /// Recent keep, sell and buy decisions, newest first.
    pub decisions: Vec<Entry>,
    /// Closed trades in one line each, newest first.
    pub trades: Vec<String>,
    /// The account's record by catalyst in one line each.
    pub record: Vec<String>,
    #[serde(default)]
    pub reviews: Vec<String>,
}

fn memory_text(memory: &Memory) -> String {
    let mut out =
        String::from("HISTORICAL MODEL NOTES (claims and intentions, not verified executions):\n");
    if memory.notes.is_empty() {
        out.push_str("  (none yet)\n");
    }
    for note in &memory.notes {
        let _ = writeln!(out, "  {}: {}", note.day, note.text);
    }
    out.push_str("ORIGINAL JOURNAL PROPOSALS (orders may have been cancelled):\n");
    if memory.decisions.is_empty() {
        out.push_str("  (none yet)\n");
    }
    for entry in &memory.decisions {
        let _ = writeln!(
            out,
            "  {} {} {}: {}",
            entry.day, entry.kind, entry.symbol, entry.text
        );
    }
    if !memory.trades.is_empty() {
        out.push_str("CLOSED TRADES:\n");
        for trade in &memory.trades {
            let _ = writeln!(out, "  {trade}");
        }
    }
    if !memory.record.is_empty() {
        out.push_str("THE ACCOUNT'S RECORD BY CATALYST:\n");
        for line in &memory.record {
            let _ = writeln!(out, "  {line}");
        }
    }
    out.push_str("ORDER REVIEW OUTCOMES (supersede conflicting historical proposals):\n");
    for review in &memory.reviews {
        let _ = writeln!(out, "  {review}");
    }
    out
}

fn cards_text(title: &str, cards: &[&Card]) -> String {
    let mut out = format!("{title}:\n");
    if cards.is_empty() {
        out.push_str("  (none)\n");
    }
    for card in cards {
        out.push_str(&summary(card));
    }
    out
}

/// What the manager is shown for every decision of the day.
#[derive(Clone, Debug)]
pub struct Book<'a> {
    pub day: &'a str,
    pub focus: &'a Focus,
    pub memory: &'a Memory,
    pub holdings: Vec<&'a Card>,
    pub candidates: Vec<&'a Card>,
    pub account_status: String,
    pub tapes: BTreeMap<String, String>,
}

fn book_text(book: &Book) -> String {
    let focus: Vec<&str> = book
        .focus
        .sectors
        .iter()
        .map(|s| sectors::name_of(s))
        .collect();
    let tapes = book
        .tapes
        .iter()
        .map(|(sector, tape)| format!("{sector}: {tape}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "DATE: {}\nCURRENT LEDGER (authoritative for ownership; notes are not fills): {}\n\n{}\nTODAY'S SECTOR FOCUS (model opinion): {}. {}\nVERIFIED SECTOR SAMPLES (authoritative over model commentary):\n{}\n\n{}\n{}",
        book.day,
        book.account_status,
        memory_text(book.memory),
        if focus.is_empty() {
            "none chosen".to_string()
        } else {
            focus.join("; ")
        },
        book.focus.thesis,
        tapes,
        cards_text("HOLDINGS", &book.holdings),
        cards_text("CANDIDATES YOU COULD BUY INSTEAD", &book.candidates),
    )
}

/// The manager and independent exit reviewer apply the same evidence standard.
const EXIT_STANDARD: &str = "Assess what changed since entry. Check the original dated entry source, subsequent order-review corrections, and any contrary headline. Verify quoted numbers, their time horizons, and event dates against this holding's own file. A failed new-buy case, one quiet session, or missing current headlines does not establish that a holding thesis failed. Verified bad news, thesis failure, material deterioration, or a demonstrably better replacement after switching costs can justify a sale. Separate observable evidence from the portfolio judgment.";

/// Decide KEEP or SELL for every holding. Returns `symbol -> (sell, reason)` and always
/// covers every holding, or fails.
pub fn review(brain: &dyn Brain, book: &Book) -> Result<BTreeMap<String, (bool, String)>> {
    if book.holdings.is_empty() {
        return Ok(BTreeMap::new());
    }
    let symbols: Vec<&str> = book.holdings.iter().map(|c| c.symbol.as_str()).collect();
    let mut properties = serde_json::Map::new();
    for card in &book.holdings {
        let mut sources = vec!["none".to_string(), "numbers".to_string()];
        if card
            .holding
            .as_ref()
            .is_some_and(|h| h.entry_evidence.is_some())
        {
            sources.push("entry".into());
        }
        sources.extend((1..=card.headlines.len()).map(|i| format!("H{i}")));
        properties.insert(
            card.symbol.clone(),
            object(
                &json!({
                    "exit_source": {"type":"string","enum":sources},
                    "case_for_keeping": string(160),
                    "reason": string(360),
                    "action": {"type": "string", "enum": ["KEEP", "SELL"]}
                }),
                &["exit_source", "case_for_keeping", "reason", "action"],
            ),
        );
    }
    let schema = object(&Value::Object(properties), &symbols);
    let user = format!(
        "{}\n{EXIT_STANDARD}\nDecide every holding now: {}. First choose the strongest source supporting an exit for this specific holding (H-number, numbers, entry, or none). Then state the strongest dated fact favoring KEEP. Weigh them in reason and choose the action last. Use KEEP when the exit premise fails that comparison. Choose SELL when the facts justify it even if the entry once had merit. Never infer an obligation to sell from available replacements or from a broken purchase verdict.",
        book_text(book),
        symbols.join(", ")
    );
    let answer = brain.ask(Agent::Manager, "holdings", MANAGER, &user, &schema)?;
    let mut out = BTreeMap::new();
    for symbol in symbols {
        let action = text(&answer[symbol], "action");
        if action != "KEEP" && action != "SELL" {
            return Err(anyhow!("the manager gave no decision for {symbol}"));
        }
        let mut reason = text(&answer[symbol], "reason");
        if action == "SELL" {
            let source = text(&answer[symbol], "exit_source");
            let counter = text(&answer[symbol], "case_for_keeping");
            let _ = write!(
                reason,
                " Manager's cited exit source: {source}. Case for keeping: {counter}"
            );
        }
        out.insert(symbol.to_string(), (action == "SELL", reason));
    }
    Ok(out)
}

/// A factual check of a proposed exit, kept beside the decision for inspection.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExitCheck {
    pub approved: bool,
    pub proposed: String,
    pub reason: String,
    pub source: String,
    pub evidence: usize,
    pub quote: String,
}

/// Check a sale from the raw dossier and current analyst, without repeating the skeptic.
/// Approval must quote an actual source; errors keep the position rather than create an exit.
pub fn audit_exit(
    brain: &dyn Brain,
    card: &Card,
    note: Option<&SectorNote>,
    today: &str,
    proposed: &str,
) -> Result<ExitCheck> {
    let system = "You check factual support for a proposed stock sale. You are not required to agree with the manager or sell. Use only the supplied file. Current NUMBERS and the verified sector sample take precedence over headline price moves and model commentary. A headline published today may recap an earlier event; a bullish classifier label or FinBERT score cannot establish event freshness or business truth. Distinguish observed facts from investment judgments; do not demand proof that a catalyst is false when a supported risk assessment justifies an exit. Correct date arithmetic against DATE; fiscal Q3 2027 can be reported in calendar 2026. Compare today's analyst only with today's numbers; entry-thesis statistics describe the earlier entry day. Missing fresh headlines or an absent buy case do not invalidate an existing position. A one-day price move or proximity to a high alone does not prove a catalyst is exhausted. Reject a sale whose core reason is a date error, misattributed historical claim, missing context, or unsupported assertion. Approve when verified bad news, thesis failure, material deterioration or a supported risk assessment actually justifies this exit after costs. Quote the exact source supporting your finding. A valid quotation alone is not enough: the source must support the proposed conclusion. For an approved exit select headline and its 1-based number, numbers (current NUMBERS line), or entry (original entry headline). If evidence is insufficient, reject and explain the uncertainty; do not invent prices, dates or business facts.";
    let user = format!(
        "{EXIT_STANDARD}\n{}\nCURRENT ANALYST (separate from entry thesis): {}\nPROPOSED EXIT: {proposed}\nReturn approved, the source and exact quote, then a complete factual reason. evidence is a headline number only for source headline, otherwise 0.",
        dossier(card, note, today),
        card.case
            .as_ref()
            .map_or("No current case", |c| c.thesis.as_str())
    );
    let schema = object(
        &json!({
            "approved": {"type":"boolean"},
            "source": {"type":"string", "enum":["headline","numbers","entry","none"]},
            "evidence": {"type":"integer", "minimum":0, "maximum":card.headlines.len()},
            "quote": string(300), "reason": string(700),
        }),
        &["approved", "source", "evidence", "quote", "reason"],
    );
    let answer = brain.ask(
        Agent::Manager,
        &format!("exit:{}", card.symbol),
        system,
        &user,
        &schema,
    )?;
    let mut check = ExitCheck {
        approved: answer["approved"]
            .as_bool()
            .ok_or_else(|| anyhow!("exit check missing approval"))?,
        proposed: proposed.into(),
        reason: text(&answer, "reason"),
        source: text(&answer, "source"),
        evidence: answer["evidence"].as_u64().unwrap_or(0) as usize,
        quote: text(&answer, "quote"),
    };
    let source = match check.source.as_str() {
        "headline" => check
            .evidence
            .checked_sub(1)
            .and_then(|i| card.headlines.get(i))
            .map(|h| h.title.clone()),
        "numbers" if check.evidence == 0 => Some(facts_line(&card.facts)),
        "entry" if check.evidence == 0 => card
            .holding
            .as_ref()
            .and_then(|h| h.entry_evidence.as_ref())
            .map(|h| h.title.clone()),
        _ => None,
    };
    if check.reason.is_empty() {
        bail!("exit check missing reason");
    }
    if check.approved
        && (check.quote.is_empty() || !source.is_some_and(|s| s.contains(&check.quote)))
    {
        check.approved = false;
        check.reason = "Exit blocked: the auditor did not quote a real supporting source.".into();
    }
    Ok(check)
}

/// Choose exactly `count` more holdings to sell from `kept`, because the book is over its
/// size. Returns `symbol -> reason`.
pub fn trim(
    brain: &dyn Brain,
    book: &Book,
    kept: &[String],
    count: usize,
) -> Result<BTreeMap<String, String>> {
    let user = format!(
        "{}\nThe account holds more stocks than its limit of eight. You kept {}. Choose exactly {count} of them to sell: the ones with the weakest catalyst and the least buzz.",
        book_text(book),
        kept.join(", ")
    );
    let schema = object(
        &json!({"sell": {
            "type": "array", "minItems": count, "maxItems": count,
            "items": object(
                &json!({"symbol": {"type": "string", "enum": kept}, "reason": string(220)}),
                &["symbol", "reason"],
            ),
        }}),
        &["sell"],
    );
    let answer = brain.ask(Agent::Manager, "trim", MANAGER, &user, &schema)?;
    let mut out = BTreeMap::new();
    for item in answer["sell"].as_array().into_iter().flatten() {
        let symbol = text(item, "symbol");
        if kept.contains(&symbol) && out.len() < count {
            out.insert(symbol, text(item, "reason"));
        }
    }
    Ok(out)
}

/// One purchase the manager chose.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Purchase {
    pub symbol: String,
    /// 1 to 3: its share of the money relative to the other purchases.
    pub weight: i64,
    pub reason: String,
}

/// Choose up to `count` stocks to buy from `allowed`, including none.
pub fn pick(
    brain: &dyn Brain,
    book: &Book,
    allowed: &[String],
    count: usize,
    already: &[String],
) -> Result<Vec<Purchase>> {
    let mut user = format!(
        "{}\nMoney is available. Choose zero to {count} different stocks to buy from this list; choose fewer or none when the cases do not clearly justify new exposure after costs. Unallocated cash is allowed: {}.",
        book_text(book),
        allowed.join(", ")
    );
    if !already.is_empty() {
        let _ = write!(user, " You have already chosen {}.", already.join(", "));
    }
    user.push_str(" Give each a weight from 1 to 3: a stock with weight 3 gets three times the money of a stock with weight 1. Prefer today's focus sectors, the strongest analyst cases and the cases the skeptic could not break.");
    let schema = object(
        &json!({"buys": {
            "type": "array", "minItems": 0, "maxItems": count,
            "items": object(
                &json!({
                    "symbol": {"type": "string", "enum": allowed},
                    "reason": string(240),
                    "weight": {"type": "integer", "minimum": 1, "maximum": 3},
                }),
                &["symbol", "reason", "weight"],
            ),
        }}),
        &["buys"],
    );
    let answer = brain.ask(Agent::Manager, "purchases", MANAGER, &user, &schema)?;
    let mut out: Vec<Purchase> = Vec::new();
    for item in answer["buys"].as_array().into_iter().flatten() {
        let symbol = text(item, "symbol");
        if allowed.contains(&symbol) && out.iter().all(|p| p.symbol != symbol) && out.len() < count
        {
            out.push(Purchase {
                symbol,
                weight: item["weight"].as_i64().unwrap_or(1).clamp(1, 3),
                reason: text(item, "reason"),
            });
        }
    }
    Ok(out)
}

/// The manager's note to itself for tomorrow.
pub fn note(brain: &dyn Brain, book: &Book, decisions: &[Entry]) -> Result<String> {
    let mut user = format!(
        "{}\nFINAL DECISIONS (KEEP retains a position; BUY and SELL are instructions for the next open):\n",
        book_text(book)
    );
    if decisions.is_empty() {
        user.push_str("  (no changes)\n");
    }
    for entry in decisions {
        let _ = writeln!(user, "  {} {}: {}", entry.kind, entry.symbol, entry.text);
    }
    user.push_str("\nWrite a note to yourself for tomorrow in two or three sentences: what you are betting on, what you expect to happen, and what would change your mind for each named holding. Tie each exit condition to its own stock and distinguish targets from observed returns.");
    user.push_str("\nDescribe intended future exposure. Pending sells are not filled yet: do not claim the book already holds cash or that positions have already been sold.\n");
    let schema = object(&json!({"note": string(520)}), &["note"]);
    let answer = brain.ask(Agent::Manager, "note", MANAGER, &user, &schema)?;
    Ok(text(&answer, "note"))
}

/// Check that every sector id the agents may choose exists.
pub fn sector_ids() -> Vec<&'static str> {
    SECTORS.iter().map(|s| s.id).collect()
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use crate::llm::Call;
    use std::cell::RefCell;

    type Script = Box<dyn Fn(Agent, &str, &str, &Value) -> Result<Value>>;

    /// A brain that answers from a closure and records what it was asked.
    pub struct Scripted {
        script: Script,
        pub asked: RefCell<Vec<(Agent, String, String, Value)>>,
    }

    impl std::fmt::Debug for Scripted {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Scripted")
        }
    }

    impl Scripted {
        pub fn new(script: impl Fn(Agent, &str, &str, &Value) -> Result<Value> + 'static) -> Self {
            Scripted {
                script: Box::new(script),
                asked: RefCell::new(Vec::new()),
            }
        }

        pub fn count(&self, agent: Agent) -> usize {
            self.asked.borrow().iter().filter(|a| a.0 == agent).count()
        }
    }

    impl Brain for Scripted {
        fn ask(
            &self,
            agent: Agent,
            subject: &str,
            _: &str,
            user: &str,
            schema: &Value,
        ) -> Result<Value> {
            self.asked.borrow_mut().push((
                agent,
                subject.to_string(),
                user.to_string(),
                schema.clone(),
            ));
            (self.script)(agent, subject, user, schema)
        }

        fn model_name(&self, _: Agent) -> String {
            "scripted".into()
        }

        fn take_calls(&self) -> Vec<Call> {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Scripted;
    use super::*;

    fn card(symbol: &str, held: bool) -> Card {
        Card {
            symbol: symbol.into(),
            name: format!("{symbol} Corp"),
            sector: "chips".into(),
            sector_tape: String::new(),
            facts: Facts {
                session_dates: vec!["2026-11-23".into(), "2026-11-20".into()],
                price: 100.0,
                market_cap: 5.0e10,
                change_1d: 4.2,
                change_5d: Some(9.0),
                relative_volume: Some(2.5),
                reddit: 120,
                reddit_before: 40,
                trending: vec!["Yahoo".into()],
                ..Facts::default()
            },
            headlines: vec![
                Tagged {
                    id: 1,
                    day: "2026-11-13".into(),
                    published: 1_794_560_400.0,
                    title: format!("{symbol} wins $2B AI contract"),
                    source: "Reuters".into(),
                    label: "big_deal".into(),
                    buzz: 3,
                    ..Tagged::default()
                },
                Tagged {
                    id: 2,
                    day: "2026-11-12".into(),
                    published: 1_794_474_000.0,
                    title: format!("{symbol} names new CFO"),
                    label: "noise".into(),
                    ..Tagged::default()
                },
            ],
            holding: held.then(|| Holding {
                cost: 200.0,
                market_value: 210.0,
                pnl_pct: 5.0,
                days_held: 3,
                thesis: "Contract win".into(),
                entry_evidence: None,
                reviews: Vec::new(),
                history: vec![Entry {
                    day: "2026-11-12".into(),
                    kind: "KEEP".into(),
                    text: "still running".into(),
                    ..Entry::default()
                }],
            }),
            case: Some(Case {
                catalyst: "big_deal".into(),
                thesis: "Contract is new money.".into(),
                upside: 7,
                kill: "Contract cancelled".into(),
                evidence: String::new(),
            }),
            rebuttal: Some(Rebuttal {
                support_quote: "wins $2B AI contract".into(),
                objection: "Up 9% already.".into(),
                priced_in: true,
                verdict: "weakened".into(),
            }),
        }
    }

    #[test]
    fn the_dossier_carries_numbers_news_and_history() {
        let text = dossier(&card("ACME", true), None, "2026-11-13");
        for expected in [
            "ACME (ACME Corp)",
            "AI chips and semiconductors",
            "Latest session +4.2%, 5 sessions +9.0%",
            "Observed trading sessions (newest first): 2026-11-23, 2026-11-20",
            "Volume 2.5x",
            "Reddit mentions in the last 24 hours: 120 (the day before: 40)",
            "Trending on Yahoo",
            "today [big_deal, buzz 3/3]: ACME wins $2B AI contract (Reuters)",
            "2026-11-12 [noise, buzz 0/3]: ACME names new CFO",
            "held 3 days",
            "2026-11-12 original journal proposal KEEP (not proof of execution): still running",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in\n{text}");
        }
        let brief = summary(&card("ACME", true));
        assert!(brief.contains("Skeptic (case weakened, claims move is priced in)"));
        assert!(brief.contains("H1 (published 2026-11-13, big_deal)"));
        assert!(brief.contains("names new CFO"));
        assert!(!summary(&card("ACME", false)).contains("names new CFO"));
    }

    fn book<'a>(
        focus: &'a Focus,
        memory: &'a Memory,
        holdings: &'a [Card],
        candidates: &'a [Card],
    ) -> Book<'a> {
        Book {
            day: "2026-11-13",
            focus,
            memory,
            holdings: holdings.iter().collect(),
            candidates: candidates.iter().collect(),
            account_status: "Test ledger".into(),
            tapes: BTreeMap::new(),
        }
    }

    #[test]
    fn the_manager_must_decide_every_holding() {
        let holdings = [card("AAA", true), card("BBB", true)];
        let candidates = [card("CCC", false)];
        let (focus, memory) = (Focus::default(), Memory::default());
        let book = book(&focus, &memory, &holdings, &candidates);
        let brain = Scripted::new(|_, _, _, schema| {
            assert_eq!(schema["required"], json!(["AAA", "BBB"]));
            let fields = &schema["properties"]["BBB"]["properties"];
            assert_eq!(
                fields["exit_source"]["enum"],
                json!(["none", "numbers", "H1", "H2"])
            );
            assert_eq!(
                fields.as_object().unwrap().keys().collect::<Vec<_>>(),
                ["exit_source", "case_for_keeping", "reason", "action"]
            );
            Ok(
                json!({"AAA": {"action": "KEEP", "reason": "live"}, "BBB": {"exit_source":"H2","case_for_keeping":"Original contract remains in place.","action": "SELL", "reason": "faded"}}),
            )
        });
        let verdicts = review(&brain, &book).unwrap();
        assert_eq!(verdicts["AAA"], (false, "live".to_string()));
        assert!(verdicts["BBB"].0);
        assert!(
            verdicts["BBB"]
                .1
                .contains("Original contract remains in place")
        );
        assert!(verdicts["BBB"].1.contains("H2"));
        assert!(brain.asked.borrow()[0].2.contains("H2 (published"));
        let asked = brain.asked.borrow();
        assert!(asked[0].2.contains("CANDIDATES YOU COULD BUY INSTEAD"));
        assert!(asked[0].2.contains("CCC (CCC Corp)"));
        drop(asked);
        let partial =
            Scripted::new(|_, _, _, _| Ok(json!({"AAA": {"action": "KEEP", "reason": "x"}})));
        assert!(review(&partial, &book).is_err());
    }

    #[test]
    fn cancelled_orders_and_current_ownership_reach_future_decisions() {
        let mut stock = card("AES", true);
        let correction = "Cancelled pending sell of AES after factual review: December 2 is 13 days away, not 18 months.";
        let holding = stock.holding.as_mut().unwrap();
        holding.reviews.push(correction.into());
        holding.history[0].kind = "SELL".into();
        holding.history[0].text = "18-month closing timeline".into();
        assert!(dossier(&stock, None, "2026-11-20").contains(correction));
        assert!(summary(&stock).contains(correction));
        let holdings = [stock];
        let memory = Memory {
            reviews: vec![correction.into()],
            notes: vec![Entry {
                text: "Account is 100% cash".into(),
                ..Entry::default()
            }],
            ..Memory::default()
        };
        let focus = Focus::default();
        let mut book = book(&focus, &memory, &holdings, &[]);
        book.account_status = "Cash $0.00; currently held: AES; pending orders: none".into();
        let brain = Scripted::new(move |_, _, user, _| {
            assert!(user.contains(correction));
            assert!(user.contains("CURRENT LEDGER (authoritative for ownership"));
            assert!(user.contains("Cash $0.00; currently held: AES"));
            assert!(user.contains("not proof of execution"));
            assert!(user.contains("claims and intentions, not verified executions"));
            Ok(json!({"AES":{"action":"KEEP","reason":"Original exit was cancelled"}}))
        });
        assert!(!review(&brain, &book).unwrap()["AES"].0);
    }

    #[test]
    fn purchases_are_distinct_and_from_the_list() {
        let candidates = [card("CCC", false), card("DDD", false)];
        let (focus, memory) = (Focus::default(), Memory::default());
        let book = book(&focus, &memory, &[], &candidates);
        let brain = Scripted::new(|_, _, _, _| {
            Ok(json!({"buys": [
                {"symbol": "CCC", "weight": 3, "reason": "best"},
                {"symbol": "CCC", "weight": 1, "reason": "again"},
                {"symbol": "ZZZ", "weight": 9, "reason": "not offered"}]}))
        });
        let allowed = vec!["CCC".to_string(), "DDD".to_string()];
        let picks = pick(&brain, &book, &allowed, 2, &[]).unwrap();
        assert_eq!(picks.len(), 1);
        assert_eq!((picks[0].symbol.as_str(), picks[0].weight), ("CCC", 3));
    }

    #[test]
    fn schemas_ask_for_the_choice_before_its_justification() {
        let candidates = [card("CCC", false)];
        let (focus, memory) = (Focus::default(), Memory::default());
        let book = book(&focus, &memory, &[], &candidates);
        let brain = Scripted::new(|_, _, _, schema| {
            let item = &schema["properties"]["buys"]["items"]["properties"];
            let keys: Vec<&String> = item.as_object().unwrap().keys().collect();
            assert_eq!(keys, ["symbol", "reason", "weight"]);
            Ok(json!({"buys": [{"symbol": "CCC", "reason": "r", "weight": 1}]}))
        });
        pick(&brain, &book, &["CCC".to_string()], 1, &[]).unwrap();
    }

    #[test]
    fn a_case_must_rest_on_a_real_headline() {
        let stock = card("ACME", false);
        let ask = |evidence: u64, catalyst: &'static str| {
            let brain = Scripted::new(move |_, _, user, schema| {
                assert!(user.contains("1. today [big_deal"));
                assert_eq!(schema["properties"]["evidence"]["maximum"], 2);
                Ok(
                    json!({"evidence": evidence, "catalyst": catalyst, "thesis": "Because.", "upside": 8, "kill": "x"}),
                )
            });
            analyst(&brain, &stock, None, "2026-11-13").unwrap()
        };
        let good = ask(1, "big_deal");
        assert_eq!(good.catalyst, "big_deal");
        assert_eq!(good.evidence, "ACME wins $2B AI contract");
        // Headline 2 is noise, and 0 cites nothing: neither can carry a case.
        for evidence in [2, 0] {
            let bad = ask(evidence, "takeover");
            assert_eq!(bad.catalyst, "none");
            assert!(bad.upside <= 3 && bad.evidence.is_empty());
            assert!(bad.thesis.starts_with("No qualifying current source"));
        }
        // A sector catalyst may rest on the newsbook when there is an entry.
        let note = SectorNote {
            day: "2026-11-13".into(),
            sector: "chips".into(),
            outlook: "bullish".into(),
            driver: "AI spending".into(),
            ..SectorNote::default()
        };
        let brain = Scripted::new(|_, _, _, _| {
            Ok(
                json!({"evidence": 0, "catalyst": "demand_boom", "thesis": "Oil.", "upside": 6, "kill": "x"}),
            )
        });
        assert_eq!(
            analyst(&brain, &stock, Some(&note), "2026-11-13")
                .unwrap()
                .catalyst,
            "demand_boom"
        );
    }

    #[test]
    fn broken_or_missing_research_cannot_fund_a_purchase() {
        let mut stock = card("NVDA", false);
        assert!(purchase_eligible(&stock));
        stock.rebuttal.as_mut().unwrap().support_quote.clear();
        assert!(!purchase_eligible(&stock));
        stock.rebuttal.as_mut().unwrap().support_quote = "wins $2B AI contract".into();
        stock.rebuttal.as_mut().unwrap().verdict = "broken".into();
        assert!(!purchase_eligible(&stock));
        stock.rebuttal = None;
        assert!(!purchase_eligible(&stock));
        stock.rebuttal = Some(Rebuttal {
            verdict: "stands".into(),
            ..Rebuttal::default()
        });
        stock.case.as_mut().unwrap().catalyst = "none".into();
        assert!(!purchase_eligible(&stock));
    }

    #[test]
    fn an_empty_sector_note_cannot_rescue_invalid_evidence() {
        let mut stock = card("ACME", false);
        stock.headlines[0].label.clear();
        let brain = Scripted::new(|_, _, _, _| {
            Ok(json!({
                "evidence": 1, "catalyst": "demand_boom", "thesis": "Claim.",
                "upside": 8, "kill": "x"
            }))
        });
        let result = analyst(&brain, &stock, Some(&SectorNote::default()), "2026-11-13").unwrap();
        assert_eq!(result.catalyst, "none");
        stock.headlines[0].label = "big_deal".into();
        stock.headlines[0].buzz = 1;
        assert_eq!(
            analyst(&brain, &stock, None, "2026-11-13")
                .unwrap()
                .catalyst,
            "none"
        );
    }

    #[test]
    fn a_skeptic_cannot_qualify_a_candidate_with_another_sources_quote() {
        let mut stock = card("SYM", false);
        let case = stock.case.as_mut().unwrap();
        case.evidence = "Symbotic Reports Fourth Quarter and Fiscal Year 2026 Results".into();
        let brain = Scripted::new(|_, _, _, _| {
            Ok(json!({
                "support_quote":"raised guidance", "objection":"Late", "priced_in":true, "verdict":"weakened"
            }))
        });
        stock.rebuttal = Some(
            skeptic(
                &brain,
                &stock,
                stock.case.as_ref().unwrap(),
                None,
                "2026-11-23",
            )
            .unwrap(),
        );
        assert!(!purchase_eligible(&stock));
    }

    #[test]
    fn the_skeptic_sees_current_claims_and_a_calendar_date() {
        let mut stock = card("TJX", true);
        stock.holding.as_mut().unwrap().thesis = "Yesterday 2.8x volume and 5x Reddit".into();
        stock.holding.as_mut().unwrap().entry_evidence = Some(Tagged {
            title: "Historical CEO outlook".into(),
            ..Tagged::default()
        });
        assert!(summary(&stock).contains("Historical CEO outlook"));
        let analyst_brain = Scripted::new(|_, _, user, _| {
            assert!(!user.contains("Historical CEO outlook"));
            assert!(!user.contains("Yesterday 2.8x volume"));
            Ok(
                json!({"evidence":0,"catalyst":"none","thesis":"No new catalyst.","upside":1,"kill":"n/a"}),
            )
        });
        analyst(&analyst_brain, &stock, None, "2026-11-19").unwrap();
        let brain = Scripted::new(|_, _, user, _| {
            assert!(user.contains("Historical CEO outlook"));
            assert!(user.contains("DATE: 2026-11-19"));
            assert!(!user.contains("Yesterday 2.8x volume"));
            Ok(json!({"objection":"Current risk", "priced_in":false, "verdict":"weakened"}))
        });
        skeptic(
            &brain,
            &stock,
            stock.case.as_ref().unwrap(),
            None,
            "2026-11-19",
        )
        .unwrap();
    }

    #[test]
    fn raw_tape_reaches_the_manager_and_exit_checker_despite_conflicting_narratives() {
        let tape = "Verified 2026-11-20 bars for 20 of 151 eligible stocks (buzz-selected sample, not whole-sector breadth): 10% rose";
        let mut stock = card("PANW", true);
        stock.sector_tape = tape.into();
        stock.facts.change_1d = -5.1;
        stock.headlines[0].title = "Palo Alto Networks Stocks Jump 6.42%".into();
        let holdings = [stock];
        let focus = Focus {
            thesis: "Software has zero gainers".into(),
            ..Focus::default()
        };
        let memory = Memory::default();
        let mut book = book(&focus, &memory, &holdings, &[]);
        book.tapes.insert("software".into(), tape.into());
        let brain = Scripted::new(move |_, subject, user, _| {
            assert!(user.contains(tape));
            assert!(user.contains("authoritative over model commentary"));
            assert!(user.contains("Latest session -5.1%"));
            if subject == "holdings" {
                Ok(json!({"PANW":{"action":"KEEP","reason":"Use numeric tape"}}))
            } else {
                assert!(user.contains("publication date is not its event date"));
                Ok(
                    json!({"approved":false,"source":"none","evidence":0,"quote":"", "reason":"Headline move is not current tape"}),
                )
            }
        });
        review(&brain, &book).unwrap();
        audit_exit(&brain, &holdings[0], None, "2026-11-20", "Zero gainers").unwrap();
    }

    #[test]
    fn an_exit_approval_cannot_quote_invented_evidence() {
        let stock = card("AES", true);
        for (quote, approved) in [
            ("December 2026 is 18 months away", false),
            ("AES wins $2B AI contract", true),
        ] {
            let brain = Scripted::new(move |_, _, _, _| {
                Ok(json!({
                    "approved":true, "source":"headline", "evidence":1,
                    "quote":quote, "reason":"Checked reason"
                }))
            });
            assert_eq!(
                audit_exit(&brain, &stock, None, "2026-11-19", "Proposed sale")
                    .unwrap()
                    .approved,
                approved
            );
        }
    }

    #[test]
    fn the_classifier_maps_labels_back_to_headlines() {
        let batch = card("ACME", false).headlines;
        let brain = Scripted::new(|_, _, user, _| {
            assert!(user.contains("1. ACME wins $2B AI contract"));
            Ok(json!({"labels": [
                {"n": 2, "label": "noise", "buzz": 2},
                {"n": 1, "label": "big_deal", "buzz": 3},
                {"n": 7, "label": "policy", "buzz": 1}]}))
        });
        let labels = classify(&brain, "ACME", "ACME Corp", &batch).unwrap();
        assert_eq!(
            labels,
            [(2, "noise".to_string(), 0), (1, "big_deal".to_string(), 3)]
        );
    }

    #[test]
    fn the_strategist_only_keeps_real_distinct_sectors() {
        let notes: Vec<SectorNote> = ["chips", "clean"]
            .iter()
            .map(|s| SectorNote {
                day: "2026-11-13".into(),
                sector: (*s).into(),
                heat: 7,
                outlook: "bullish".into(),
                entry: "Busy.".into(),
                driver: "bill".into(),
            })
            .collect();
        let brain = Scripted::new(|_, _, _, schema| {
            assert_eq!(
                schema["properties"]["focus"]["items"]["enum"],
                json!(["chips", "clean"])
            );
            Ok(json!({"focus": ["clean", "clean", "moon"], "thesis": "Bill passed."}))
        });
        let focus = strategist(
            &brain,
            "2026-11-13",
            &notes,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &[],
            3,
        )
        .unwrap();
        assert_eq!(focus.sectors, ["clean"]);
        assert!(bullish_labels().contains(&"policy") && !bullish_labels().contains(&"noise"));
        assert_eq!(sector_ids().len(), SECTORS.len());
    }
}
