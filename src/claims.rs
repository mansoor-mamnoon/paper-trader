//! Check explicit annual yield percentages against the fiscal data supplied
//! to this decision and detect likely clipping of forecast explanations.
use crate::{
    agents::Card,
    desk::Report,
    fundamentals::{Financials, Valuation},
    llm::Brain,
    models::Agent,
};
use anyhow::{Result, ensure};
use regex::Regex;
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};

static CLAIMS: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    let label = r"(?P<label>earnings|operating cash(?: flow)?|cash(?: flow)?|ocf|dividend|free cash flow|fcf)\s+yield";
    let pct = r"(?P<number>[+\-−]?(?:\d+(?:\.\d+)?|\.\d+))\s*(?:[%％]|percent\b)";
    [
        Regex::new(&format!(
            r"(?i)\b{label}\s*(?:(?:is|of|at|only|about|was)\s+)?[:(=~≈ ]*{pct}"
        ))
        .unwrap(),
        Regex::new(&format!(r"(?i){pct}\s+{label}\b")).unwrap(),
    ]
});

/// Only check monetary claims tied to trading or the account. Issuer
/// financials, quoted share prices and corporate cash flows can exceed NAV.
fn impossible_amount(text: &str, nav: f64) -> bool {
    static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?ix)\b(?:free(?:s|ing|d)?(?:\s+up)?|deploy(?:s|ing|ed)?|allocat(?:e|es|ed|ing)|releas(?:e|es|ed|ing)|(?:portfolio|account)\s+(?:value|cash|equity)|sale\s+proceeds|slippage|trading\s+costs?)\s*(?:(?:of|is|about|around|roughly|approximately)\s*)?[:=~≈]*\s*(?:\$|USD\s*)\s*(?P<val>\d[\d,]*(?:\.\d+)?|\.\d+)\s*(?P<scale>thousand|million|billion|trillion|mm|bn|[kmbt])?\b"
    ).unwrap()
    });
    AMOUNT.captures_iter(text).any(|c| {
        let Ok(amount) = c["val"]
            .trim_end_matches(',')
            .replace(',', "")
            .parse::<f64>()
        else {
            return false;
        };
        let scale = match c
            .name("scale")
            .map(|s| s.as_str().to_ascii_lowercase())
            .as_deref()
        {
            Some("k" | "thousand") => 1e3,
            Some("m" | "mm" | "million") => 1e6,
            Some("b" | "bn" | "billion") => 1e9,
            Some("t" | "trillion") => 1e12,
            _ => 1.,
        };
        amount * scale > nav.ceil()
    })
}

/// Only interpret explicitly labeled rates. A weight change is not a rate
/// and the cost as a fraction of NAV depends on the executed trade size.
fn wrong_rate(text: &str) -> bool {
    static RATES: LazyLock<[Regex; 2]> = LazyLock::new(|| {
        let rate = r"(?P<n>\d+(?:\.\d+)?|\.\d+)\s*(?:bps?\b|basis points?\b)";
        let label = r"(?P<side>one[- ]way|round[- ]trip)\s+(?:friction|costs?|slippage)\b";
        [
            Regex::new(&format!(r"(?i){rate}\s+(?:(?:in|of)\s+)?{label}")).unwrap(),
            Regex::new(&format!(
                r"(?i){label}\s*(?:(?:is|of|at)\s+|[:=~≈]\s*)?{rate}"
            ))
            .unwrap(),
        ]
    });
    RATES.iter().any(|regex| {
        regex.captures_iter(text).any(|c| {
            let end = c.get(0).unwrap().end();
            let rest = text[end..].trim_start().to_ascii_lowercase();
            if ["of equity", "of nav", "of account", "of portfolio"]
                .iter()
                .any(|s| rest.starts_with(s))
            {
                return false;
            }
            let sides = if c["side"].to_ascii_lowercase().starts_with("one") {
                1.
            } else {
                2.
            };
            let expected = crate::execution::SLIPPAGE * 10000. * sides;
            c["n"]
                .parse::<f64>()
                .is_ok_and(|n| (expected - n).abs() > 1e-8)
        })
    })
}

#[derive(Debug, Default)]
pub(crate) struct Yields(BTreeMap<String, Valuation>, Option<f64>);
impl Yields {
    pub fn new(cards: &[Card], financials: &BTreeMap<String, Financials>) -> Self {
        Self(
            cards
                .iter()
                .filter_map(|c| {
                    Some((
                        c.symbol.clone(),
                        financials.get(&c.symbol)?.valuation(c.facts.market_cap)?,
                    ))
                })
                .collect(),
            None,
        )
    }
    pub fn one(card: &Card, f: Option<&Financials>) -> Self {
        Self(
            f.and_then(|v| v.valuation(card.facts.market_cap))
                .map(|v| (card.symbol.clone(), v))
                .into_iter()
                .collect(),
            None,
        )
    }
    pub fn for_account(mut self, equity: f64) -> Self {
        self.1 = Some(equity);
        self
    }

    fn mismatch(&self, s: &str, text: &str) -> Option<String> {
        if let Some(nav) = self.1
            && impossible_amount(text, nav)
        {
            return Some(format!(
                "{s} cites an account amount larger than the entire USD {nav:.2} portfolio. Explain weight changes only in basis points. Never use corporate reporting units for account cash."
            ));
        }
        if self.1.is_some() && wrong_rate(text) {
            return Some(format!(
                "{s} quotes an incorrect slippage rate. Use the supplied costs. Do not estimate or quote friction in your answer."
            ));
        }
        for regex in CLAIMS.iter() {
            for capture in regex.captures_iter(text) {
                let label = capture["label"].to_ascii_lowercase();
                let number = capture["number"].replace('−', "-");
                let Ok(value) = number.parse::<f64>() else {
                    continue;
                };
                let expected = self.0.get(s).and_then(|v| match label.as_str() {
                    "earnings" => Some(v.annual_earnings_yield_pct),
                    "dividend" | "free cash flow" | "fcf" => None,
                    _ => Some(v.annual_operating_cash_to_market_cap_pct),
                });
                let Some(verified) = expected else {
                    return Some(format!("{s} {label} yield is unavailable. Do not cite it."));
                };
                // Allow the stated precision, including trailing zeroes.
                let places = number
                    .split_once('.')
                    .map_or(0, |(_, frac)| frac.len().min(10));
                let tolerance = 0.5 / 10_f64.powi(places as i32) + 1e-9;
                if (verified - value).abs() > tolerance || verified * value < 0. {
                    return Some(format!(
                        "{s} annual {label} yield is {verified:.4}%. The reported {number}% does not match."
                    ));
                }
            }
        }
        None
    }

    pub(crate) fn findings(
        &self,
        role: Agent,
        subject: &str,
        response: &Value,
        schema: &Value,
    ) -> BTreeMap<String, String> {
        let mut issues = BTreeMap::new();
        let mut inspect = |s: &str, row: &Value, spec: &Value, field: &str| {
            let text = row[field].as_str().unwrap_or_default();
            if let Some(reason) = self.mismatch(s, text) {
                issues.insert(s.to_owned(), reason);
            }
            if let Some(limit) = spec["properties"][field]["maxLength"].as_u64() {
                let n = text.chars().count() as u64;
                if text.trim().is_empty()
                    || n > limit
                    || (n == limit && !text.trim_end().ends_with(['.', '!', '?']))
                {
                    issues.entry(s.to_owned()).or_default().push_str(&format!(
                        " {s} {field} appears incomplete. Write one short complete sentence well below {limit} characters."
                    ));
                }
            }
        };
        if role == Agent::Fundamental {
            for field in ["thesis", "invalidation"] {
                inspect(subject, response, schema, field);
            }
        } else if role == Agent::Manager && subject == "portfolio" {
            let spec = &schema["properties"]["choices"]["items"];
            for row in response["choices"].as_array().into_iter().flatten() {
                if let Some(s) = row["symbol"].as_str() {
                    inspect(s, row, spec, "reason");
                }
            }
        } else if role == Agent::Reviewer && subject == "holds" {
            inspect(subject, response, schema, "reason");
        } else if let Some(rows) = response.as_object() {
            for (s, row) in rows {
                inspect(s, row, &schema["properties"][s], "reason");
            }
        }
        issues
    }

    /// A correction is a new judgment, never an edit to the recorded answer.
    pub fn ask(
        &self,
        brain: &dyn Brain,
        role: Agent,
        subject: &str,
        system: &str,
        user: &str,
        schema: &Value,
    ) -> Result<Value> {
        let system = format!(
            "{system} Annual yield fields already use percentage points. Do not multiply by 100. Prefer explaining the implication without quoting a yield."
        );
        let system = match self.1 {
            Some(nav) => format!(
                "{system} Total paper account equity is USD {nav:.2}. All account cash and costs are literal US dollars. Describe trades in basis points of equity. Do not quote account dollar amounts. Slippage per side is {} bp of traded value. Use supplied cost estimates without calculating or quoting costs. Give one short complete sentence per reason.",
                crate::execution::SLIPPAGE * 10000.
            ),
            None => system,
        };
        let mut answer = brain.ask(role, subject, &system, user, schema)?;
        let mut issues = self.findings(role, subject, &answer, schema);
        if issues.is_empty() {
            return Ok(answer);
        }
        let corrections = issues.values().cloned().collect::<Vec<_>>().join(" ");
        let corrected = format!(
            "{user}\nEvidence check. {corrections} Reassess the decision from the original evidence. Return the entire answer again. Omit yield figures from your explanation."
        );
        answer = brain.ask(role, subject, &system, &corrected, schema)?;
        ensure!(
            crate::remote::conforms(&answer, schema),
            "invalid corrected response"
        );
        issues = self.findings(role, subject, &answer, schema);
        if issues.is_empty() {
            return Ok(answer);
        }
        ensure!(
            role != Agent::Fundamental,
            "Forecast rejected for {subject}. {}",
            issues[subject].trim()
        );
        if role == Agent::Reviewer && subject == "holds" {
            answer["reason"] = "The hold review failed its evidence check twice. No discretionary trades were authorized.".into();
        } else if role == Agent::Manager && subject == "portfolio" {
            // An omitted holding is protected by the existing reconciliation path.
            let rows = answer["choices"].as_array_mut().unwrap();
            for row in rows.iter() {
                if let (Some(s), Some(old)) = (row["symbol"].as_str(), row["replaces"].as_str())
                    && !old.is_empty()
                    && (issues.contains_key(s) || issues.contains_key(old))
                {
                    issues.entry(s.into()).or_default();
                    issues.entry(old.into()).or_default();
                }
            }
            rows.retain(|row| {
                row["symbol"]
                    .as_str()
                    .is_some_and(|s| !issues.contains_key(s))
            });
        } else {
            for (s, reason) in issues {
                if role == Agent::Reviewer {
                    answer[&s]["approve"] = false.into();
                } else {
                    answer[&s]["extra_bps"] = 0.into();
                }
                answer[&s]["reason"] = format!("Evidence check failed. {reason}").into();
            }
        }
        Ok(answer)
    }
}

// Only the published, per-symbol verdicts count. Rejected drafts in the raw
// transcript remain available for review without being treated as approvals.
fn review_notes(text: &str) -> Vec<(&str, &str)> {
    static HEADER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|\s)([A-Z][A-Z.\-]{0,11})(?: \+\d+ bp)? · ").unwrap());
    let headings = HEADER.captures_iter(text).collect::<Vec<_>>();
    headings
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let end = headings
                .get(i + 1)
                .map_or(text.len(), |v| v.get(0).unwrap().start());
            (
                h.get(1).unwrap().as_str(),
                &text[h.get(0).unwrap().end()..end],
            )
        })
        .collect()
}

pub(crate) fn audit(r: &Report) -> BTreeMap<String, String> {
    let yields = Yields::new(&r.cards, &r.research.financials);
    let mut issues = BTreeMap::new();
    for (s, f) in &r.research.forecasts {
        if let Some(reason) = yields.mismatch(s, &f.thesis) {
            issues.insert(s.clone(), reason);
        }
    }
    if let Some(plan) = &r.research.plan {
        for (s, note) in review_notes(&plan.review) {
            if let Some(reason) = yields.mismatch(s, note) {
                issues.insert(s.to_owned(), reason);
            }
        }
        for t in &plan.targets {
            let s = &t.choice.symbol;
            if let Some(reason) = yields.mismatch(s, &t.choice.reason) {
                issues.insert(s.clone(), reason);
            }
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::testing::Scripted;
    use serde_json::json;

    fn sample() -> Yields {
        Yields(
            BTreeMap::from([(
                "TEST".into(),
                Valuation {
                    observed_market_cap_usd: 238_428_505_133.,
                    fiscal_year_end: "2026-01-31".parse().unwrap(),
                    annual_earnings_yield_pct: -0.068_155_44,
                    annual_operating_cash_to_market_cap_pct: 0.67624,
                },
            )]),
            None,
        )
    }

    #[test]
    fn truncated_reasons_cannot_approve_trades_or_overrule_holds() {
        let row = json!({"properties":{"reason":{"maxLength":9}}});
        let spec = json!({"properties":{"KO":row}});
        let bad = Scripted::new(|_, subject, _, _| {
            Ok(match subject {
                "holds" => json!({"reason":"Keep the "}),
                "portfolio" => {
                    json!({"choices":[{"symbol":"KO","reason":"Sell the "},{"symbol":"A","reason":"Fine."}]})
                }
                _ => json!({"KO":{"reason":"Risk of (","approve":true}}),
            })
        });
        let y = sample();
        let review = y
            .ask(&bad, Agent::Reviewer, "reductions", "", "", &spec)
            .unwrap();
        assert_eq!(review["KO"]["approve"], false);
        let held = y.ask(&bad, Agent::Reviewer, "holds", "", "", &row).unwrap();
        assert!(held["reason"].as_str().unwrap().contains("failed"));
        let choices = json!({"properties":{"choices":{"items":row}}});
        let plan = y
            .ask(&bad, Agent::Manager, "portfolio", "", "", &choices)
            .unwrap();
        assert_eq!(plan["choices"].as_array().unwrap().len(), 1);
        assert_eq!(plan["choices"][0]["symbol"], "A");
    }

    #[test]
    fn isolated_review_cannot_misstate_the_traded_value_rate() {
        let record: Value = serde_json::from_str(include_str!(
            "../docs/reduction-corrected-units-2026-12-14.json"
        ))
        .unwrap();
        let reason = record["independent_reviews"]["GILD"]["reason"]
            .as_str()
            .unwrap();
        assert!(wrong_rate(reason));
        assert!(wrong_rate("One-way slippage of 62.6 bps"));
        for valid in [
            "40 bp round-trip cost",
            "one way friction is 20 basis points",
            "0.626 bp of equity",
            "round trip costs 1.252 bp of NAV",
            "sold 313 bps",
        ] {
            assert!(!wrong_rate(valid), "{valid}");
        }
        let bad = Scripted::new(move |_, _, _, _| Ok(record["independent_reviews"].clone()));
        let review = sample()
            .for_account(952.49)
            .ask(
                &bad,
                Agent::Reviewer,
                "reductions",
                "",
                "",
                &serde_json::json!({}),
            )
            .unwrap();
        assert_eq!(bad.count(Agent::Reviewer), 2);
        assert!(
            review["GILD"]["reason"]
                .as_str()
                .unwrap()
                .contains("Evidence check failed")
        );
    }

    #[test]
    fn company_dollars_cannot_be_applied_to_broker_cash() {
        let data: Value =
            serde_json::from_str(include_str!("../docs/reduction-original-2026-12-14.json"))
                .unwrap();
        let text = data["independent_reviews"]["GILD"]["reason"]
            .as_str()
            .unwrap();
        for bad in [
            text,
            "Freeing up $28.5 million",
            "allocate USD 5,000",
            "Portfolio cash: $1.2k",
            "Releases ~$9M",
        ] {
            assert!(impossible_amount(bad, 952.49), "{bad}");
        }
        for valid in [
            "frees ~$28.5 cash",
            "$10B operating cash",
            "Market cap $206B",
            "Slippage $0.67",
            "cash flow of $2M",
            "Free cash flow $35 billion",
        ] {
            assert!(!impossible_amount(valid, 952.49), "{valid}");
        }
        let bad = Scripted::new(|_, _, _, _| {
            Ok(json!({"GILD":{"approve":true,"reason":"frees ~$28.5M cash"}}))
        });
        let verdict = sample()
            .for_account(952.49)
            .ask(&bad, Agent::Reviewer, "reductions", "", "", &json!({}))
            .unwrap();
        assert_eq!(bad.count(Agent::Reviewer), 2);
        assert_eq!(verdict["GILD"]["approve"], false);
    }

    #[test]
    fn percentages_are_already_scaled_and_rounded_at_the_quoted_precision() {
        let y = sample();
        for text in [
            "negative earnings yield (-6.8%)",
            "−6.8% earnings yield",
            "earnings yield of 0.068%",
            "6.76% operating cash flow yield",
            "free cash flow yield 0.68%",
            "3% dividend yield",
        ] {
            assert!(y.mismatch("TEST", text).is_some(), "{text}");
        }
        for text in [
            "negative earnings yield (−0.068%)",
            "-0.07% earnings yield",
            "0.68% cash yield",
            "earnings yield -0.1 percent",
            "operating cash yield of 0.6762%",
            "Shares fell 6.8%. Earnings yield negative.",
        ] {
            assert!(y.mismatch("TEST", text).is_none(), "{text}");
        }
        assert!(y.mismatch("MISSING", "0.68% cash yield").is_some());
    }

    #[test]
    fn archived_review_yields_are_assigned_to_the_correct_company() {
        let notes = review_notes(
            "ONE · Weak volume. TEST · Negative earnings yield (-6.8%). NEXT +25 bp · No cash yield cited.",
        );
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[1], ("TEST", "Negative earnings yield (-6.8%)."));
        assert_eq!(notes[2].0, "NEXT");
        assert!(sample().mismatch(notes[1].0, notes[1].1).is_some());
    }

    #[test]
    fn clipped_forecasts_get_one_retry_and_cannot_authorize_a_purchase() {
        let spec =
            json!({"properties":{"thesis":{"maxLength":12},"invalidation":{"maxLength":12}}});
        let run = |brain: &Scripted| sample().ask(brain, Agent::Fundamental, "TEST", "", "", &spec);
        let fixed = Scripted::new(|_, _, user, _| {
            Ok(if user.contains("incomplete") {
                json!({"thesis":"Sales rose.", "invalidation":"Costs swell."})
            } else {
                json!({"thesis":"Sales grew b", "invalidation":"Costs swell."})
            })
        });
        assert_eq!(run(&fixed).unwrap()["thesis"], "Sales rose.");
        assert_eq!(fixed.count(Agent::Fundamental), 2);
        for bad in ["", "Revenue fell", "Longer than twelve."] {
            let broken = Scripted::new(move |_, _, _, _| {
                Ok(json!({"thesis":"Growth.", "invalidation":bad}))
            });
            assert!(run(&broken).is_err());
            assert_eq!(broken.count(Agent::Fundamental), 2);
        }
    }

    #[test]
    fn one_new_judgment_must_resolve_the_error() {
        let brain = Scripted::new(|_, _, user, _| {
            Ok(if user.contains("-0.0682%") {
                json!({"thesis":"Small annual loss","excess_bps":5})
            } else {
                json!({"thesis":"Earnings yield -6.8%","excess_bps":-180})
            })
        });
        let answer = sample()
            .ask(
                &brain,
                Agent::Fundamental,
                "TEST",
                "system",
                "evidence",
                &json!({}),
            )
            .unwrap();
        assert_eq!(answer["excess_bps"], 5);
        assert_eq!(brain.count(Agent::Fundamental), 2);
        let wrong = Scripted::new(|_, _, _, _| Ok(json!({"thesis":"earnings yield -6.8%"})));
        assert!(
            sample()
                .ask(&wrong, Agent::Fundamental, "TEST", "", "", &json!({}))
                .is_err()
        );
        assert_eq!(wrong.count(Agent::Fundamental), 2);
    }

    #[test]
    fn repeated_false_claim_cannot_approve_a_sale_or_cash_increase() {
        let bad = Scripted::new(|_, _, _, _| {
            Ok(
                json!({"TEST":{"approve":true,"extra_bps":700,"reason":"-6.8% earnings yield"},"GOOD":{"approve":true,"reason":"Recurring sales"}}),
            )
        });
        for subject in ["reductions", "purchases", "cash"] {
            let result = sample()
                .ask(&bad, Agent::Reviewer, subject, "", "", &json!({}))
                .unwrap();
            assert_eq!(result["TEST"]["approve"], false);
            assert_eq!(result["GOOD"]["approve"], true);
        }
        let result = sample()
            .ask(&bad, Agent::Manager, "cash", "", "", &json!({}))
            .unwrap();
        assert_eq!(result["TEST"]["extra_bps"], 0);
    }
}
