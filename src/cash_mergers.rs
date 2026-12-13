//! Resolve held common shares against exchange-filed SEC removal notices. A missing
//! quote triggers discovery; only an unconditional cash conversion can close a holding.
use crate::{http, market::Quote, store::State};
use anyhow::{Context, Result, ensure};
use chrono::{NaiveDate, NaiveDateTime, TimeZone};
use chrono_tz::America::New_York;
use regex::Regex;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock, time::Duration};

#[derive(Clone, Debug)]
pub struct CashMerger {
    pub symbol: String,
    pub effective: f64,
    pub price: f64,
    pub filing: String,
}

#[derive(Debug, Default)]
pub struct Discovery {
    pub identities: BTreeMap<String, u64>,
    pub mergers: Vec<CashMerger>,
    pub problems: Vec<String>,
}

fn fetch(url: &str) -> Result<String> {
    // EDGAR requests are serial and spaced below its ten requests/second limit.
    std::thread::sleep(Duration::from_millis(125));
    http::get(url, Duration::from_secs(15))
}

#[derive(Deserialize)]
struct Issuer {
    cik_str: u64,
    ticker: String,
}

pub(crate) fn identities() -> Result<BTreeMap<String, u64>> {
    let issuers: BTreeMap<String, Issuer> =
        serde_json::from_str(&fetch("https://www.sec.gov/files/company_tickers.json")?)?;
    let mut counts = BTreeMap::new();
    for i in issuers.values() {
        *counts.entry(i.cik_str).or_insert(0) += 1;
    }
    // A common-stock notice naming only the issuer cannot identify one of several classes.
    Ok(issuers
        .into_values()
        .filter(|i| counts[&i.cik_str] == 1)
        .map(|i| (i.ticker, i.cik_str))
        .collect())
}

static TERMS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)became effective on ([A-Z]+ [0-9]{1,2}, [0-9]{4})\. Each (?:outstanding )?share of (?:the )?common stock (?:of [^<>]{1,200}? )?was converted into (?:the right to receive )?(?:USD\s+|\$)([0-9]+(?:\.[0-9]+)?) in cash(?:, without interest)?(?:, less any applicable fee, and tax)?\.(?:\s|$)"
).unwrap()
});
static SUSPENSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)this security was suspended from trading on ([A-Z]+ [0-9]{1,2}, [0-9]{4})\.")
        .unwrap()
});

fn parse(filing: &str, cik: u64, symbol: &str, url: String, at: f64) -> Option<CashMerger> {
    let accepted = filing
        .split("<ACCEPTANCE-DATETIME>")
        .nth(1)?
        .lines()
        .next()?;
    let timestamp = NaiveDateTime::parse_from_str(accepted.trim(), "%Y%m%d%H%M%S").ok()?;
    if New_York
        .from_local_datetime(&timestamp)
        .single()?
        .timestamp() as f64
        > at
    {
        return None;
    }
    let issuer = filing.split("<issuer>").nth(1)?.split("</issuer>").next()?;
    if !issuer.contains(&format!("<cik>{cik:010}</cik>"))
        || !filing.contains("<descriptionClassSecurity>Common Stock</descriptionClassSecurity>")
    {
        return None;
    }
    let notice = filing
        .split("<TYPE>EX-99.25")
        .nth(1)?
        .split("</DOCUMENT>")
        .next()?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let lower = notice.to_ascii_lowercase();
    if !lower.contains("right to receive an immediate cash payment")
        || [
            "contingent value",
            "additional consideration",
            "at the election",
            "deferred payment",
        ]
        .iter()
        .any(|term| lower.contains(term))
        || TERMS.find_iter(&notice).count() != 1
    {
        return None;
    }
    let terms = TERMS.captures(&notice)?;
    let date = NaiveDate::parse_from_str(&terms[1], "%B %e, %Y").ok()?;
    let suspension = SUSPENSION.captures(&notice)?;
    if NaiveDate::parse_from_str(&suspension[1], "%B %e, %Y").ok()? != date {
        return None;
    }
    let effective = New_York
        .from_local_datetime(&date.and_hms_opt(9, 30, 0)?)
        .single()?
        .timestamp() as f64;
    let price: f64 = terms[2].parse().ok()?;
    (effective <= at && price.is_finite() && price > 0.0).then(|| CashMerger {
        symbol: symbol.into(),
        effective,
        price,
        filing: url,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recent {
    form: Vec<String>,
    filing_date: Vec<String>,
    accession_number: Vec<String>,
}
#[derive(Deserialize)]
struct Filings {
    recent: Recent,
}
#[derive(Deserialize)]
struct Submissions {
    filings: Filings,
    tickers: Vec<String>,
}

fn lookup(symbol: &str, cik: u64, opened: f64, at: f64) -> Result<Option<CashMerger>> {
    let sub: Submissions = serde_json::from_str(&fetch(&format!(
        "https://data.sec.gov/submissions/CIK{cik:010}.json"
    ))?)?;
    ensure!(
        sub.tickers.is_empty() || sub.tickers.as_slice() == [symbol],
        "ambiguous share class"
    );
    let since = crate::market::day_of(opened);
    let until = crate::market::day_of(at);
    let recent = sub.filings.recent;
    for (i, form) in recent.form.iter().enumerate() {
        let day = recent
            .filing_date
            .get(i)
            .context("missing SEC filing date")?;
        if form != "25-NSE" || day < &since || day > &until {
            continue;
        }
        let id = recent
            .accession_number
            .get(i)
            .context("missing SEC accession")?;
        ensure!(
            id.len() == 20 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-'),
            "invalid SEC accession"
        );
        let url = format!(
            "https://www.sec.gov/Archives/edgar/data/{cik}/{}/{id}.txt",
            id.replace('-', "")
        );
        if let Some(m) = parse(&fetch(&url)?, cik, symbol, url, at)
            && m.effective > opened
        {
            return Ok(Some(m));
        }
    }
    Ok(None)
}

pub fn discover(state: &State, quotes: &BTreeMap<String, Quote>, day: &str, at: f64) -> Discovery {
    let mut result = Discovery::default();
    if state.positions.values().any(|p| p.cik.is_none())
        || state.pending.values().any(|o| o.side == "BUY")
    {
        match identities() {
            Ok(ids) => {
                for symbol in state.positions.keys().chain(state.pending.keys()) {
                    if let Some(&cik) = ids.get(symbol) {
                        result.identities.insert(symbol.clone(), cik);
                    }
                }
            }
            Err(e) => result.problems.push(format!("SEC ticker directory: {e}")),
        }
    }
    for (symbol, p) in &state.positions {
        if quotes
            .get(symbol)
            .and_then(Quote::last)
            .is_some_and(|bar| crate::market::day_of(bar.at).as_str() >= day)
        {
            continue;
        }
        let Some(cik) = p.cik.or_else(|| result.identities.get(symbol).copied()) else {
            result.problems.push(format!(
                "{symbol}: stale or missing quote; issuer identity unavailable"
            ));
            continue;
        };
        match lookup(symbol, cik, p.opened_at, at) {
            Ok(Some(m)) => result.mergers.push(m),
            Ok(None) => result.problems.push(format!(
                "{symbol}: stale or missing quote; no verified cash conversion"
            )),
            Err(e) => result
                .problems
                .push(format!("{symbol}: SEC cash merger lookup: {e}")),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // Same exchange notice format, different issuers and prices. Cutoff is measured
    // against EDGAR acceptance, separately from the date trading stopped.
    fn filing(name: &str, issuer: u64, terms: &str) -> String {
        format!(
            "<ACCEPTANCE-DATETIME>20261202092842\n<issuer><cik>{issuer:010}</cik></issuer><descriptionClassSecurity>Common Stock</descriptionClassSecurity><TYPE>EX-99.25\nright to receive an immediate cash payment. The merger became effective on December 2, 2026. Each share of Common Stock of {name} was converted into {terms}. The Exchange confirms this security was suspended from trading on December 2, 2026.</DOCUMENT>"
        )
    }

    #[test]
    fn recognizes_only_published_unconditional_cash_terms_for_this_issuer() {
        let at = 1_796_404_000.0;
        for (name, cik, price) in [
            ("The AES Corporation", 874_761, 15.0),
            ("Example, Inc.", 42, 31.25),
        ] {
            let notice = filing(
                name,
                cik,
                &format!("USD {price} in cash, without interest, less any applicable fee, and tax"),
            );
            let read =
                |text: &str, issuer, cutoff| parse(text, issuer, "STOCK", String::new(), cutoff);
            let action = read(&notice, cik, at).unwrap();
            assert_eq!(action.price, price);
            assert!(read(&notice, cik + 1, at).is_none());
            assert!(read(&notice, cik, action.effective - 86400.0).is_none());
            assert!(read(&notice.replace("20261202092842", "20261207093000"), cik, at).is_none());
            for other in [
                "USD 2 in cash and one new share",
                "USD 2 in cash plus a contingent value right",
                "USD 0 in cash",
            ] {
                assert!(read(&filing(name, cik, other), cik, at).is_none());
            }
        }
    }
}
