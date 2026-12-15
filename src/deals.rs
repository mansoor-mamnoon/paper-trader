//! Detect dated transaction notices that can break the assumption of an
//! ordinary continuing business. The filing alone never authorizes a payout.
use crate::{desk::Report, http};
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, thread, time::Duration};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Notice {
    #[serde(default)]
    pub review: Option<Review>,
    pub form: String,
    pub filed: NaiveDate,
    pub accession: String,
    pub url: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct Scan {
    pub cutoff: String,
    pub checked: BTreeMap<String, u64>,
    pub notices: BTreeMap<String, Notice>,
    pub missing: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    ContingentTarget,
    ContinuingAcquirer,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Review {
    pub cik: u64,
    pub accession: String,
    pub evidence_filed: NaiveDate,
    pub role: Role,
    pub description: String,
    pub source: String,
    #[serde(default)]
    pub resolved_filed: Option<NaiveDate>,
}
static TERMS: std::sync::LazyLock<Vec<Review>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/transaction-terms.json"))
        .expect("valid reviewed transaction terms")
});
fn active(cik: u64, day: NaiveDate) -> impl Iterator<Item = &'static Review> {
    TERMS.iter().filter(move |t| {
        t.cik == cik && t.evidence_filed < day && t.resolved_filed.is_none_or(|d| d >= day)
    })
}

/// A previously authorized purchase still requires a conversion the simulator
/// can represent. Only reviewed target terms block an existing instruction.
pub(crate) fn restrictions(r: &Report) -> BTreeMap<String, Review> {
    let Ok(day) = r.day.parse() else {
        return BTreeMap::new();
    };
    r.research
        .issuers
        .iter()
        .filter_map(|(s, &id)| {
            let terms = active(id, day).find(|t| t.role == Role::ContingentTarget)?;
            Some((s.clone(), terms.clone()))
        })
        .collect()
}

impl Scan {
    pub(crate) fn permits(&self, symbol: &str, issuer: Option<&u64>, day: &str) -> bool {
        self.cutoff == day
            && issuer.is_some()
            && self.checked.get(symbol) == issuer
            && self.notices.get(symbol).is_none_or(|n| {
                n.review.as_ref().is_some_and(|v| {
                    v.role == Role::ContinuingAcquirer
                        && Some(&v.cik) == issuer
                        && v.accession == n.accession
                        && day
                            .parse::<NaiveDate>()
                            .is_ok_and(|d| v.evidence_filed < d && n.filed < d)
                })
            })
            && issuer
                .zip(day.parse().ok())
                .is_some_and(|(&id, d)| !active(id, d).any(|t| t.role == Role::ContingentTarget))
            && !self.missing.contains_key(symbol)
    }
}

#[derive(Deserialize)]
struct FilingData {
    cik: String,
    filings: Filings,
}
#[derive(Deserialize)]
struct Filings {
    recent: Recent,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recent {
    form: Vec<String>,
    filing_date: Vec<String>,
    accession_number: Vec<String>,
}

fn inspect(raw: &str, cik: u64, cutoff: NaiveDate) -> Result<Option<Notice>> {
    let data: FilingData = serde_json::from_str(raw)?;
    ensure!(
        cik != 0 && data.cik.parse::<u64>()? == cik,
        "issuer mismatch"
    );
    let recent = data.filings.recent;
    ensure!(
        !recent.form.is_empty()
            && recent.form.len() == recent.filing_date.len()
            && recent.form.len() == recent.accession_number.len(),
        "incomplete submission records"
    );
    let mut latest: Option<Notice> = None;
    for ((form, date), id) in recent
        .form
        .into_iter()
        .zip(recent.filing_date)
        .zip(recent.accession_number)
    {
        let base = form.strip_suffix("/A").unwrap_or(&form);
        if !matches!(
            base,
            "PREM14A" | "DEFM14A" | "PREM14C" | "DEFM14C" | "SC 14D9" | "SC 14D9C" | "SC 13E3"
        ) {
            continue;
        }
        let filed = date.parse::<NaiveDate>()?;
        if !(1..=365).contains(&(cutoff - filed).num_days())
            || latest.as_ref().is_some_and(|n| n.filed >= filed)
        {
            continue;
        }
        ensure!(
            id.len() == 20
                && id.bytes().enumerate().all(|(i, b)| if i == 10 || i == 13 {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }),
            "invalid filing accession"
        );
        let review = active(cik, cutoff).find(|v| v.accession == id).cloned();
        latest = Some(Notice {
            review,
            form,
            filed,
            url: format!(
                "https://www.sec.gov/Archives/edgar/data/{cik}/{}/{id}-index.html",
                id.replace('-', "")
            ),
            accession: id,
        });
    }
    Ok(latest)
}

pub(crate) fn scan(ids: &BTreeMap<String, u64>, cutoff: NaiveDate) -> Scan {
    let mut out = Scan {
        cutoff: cutoff.to_string(),
        ..Scan::default()
    };
    let mut cache = BTreeMap::new();
    for (s, &cik) in ids {
        let found = cache.entry(cik).or_insert_with(|| {
            thread::sleep(Duration::from_millis(160));
            let url = format!("https://data.sec.gov/submissions/CIK{cik:010}.json");
            http::get(&url, Duration::from_secs(15)).and_then(|data| inspect(&data, cik, cutoff))
        });
        match found {
            Ok(notice) => {
                out.checked.insert(s.clone(), cik);
                if let Some(n) = notice {
                    out.notices.insert(s.clone(), n.clone());
                }
            }
            Err(_) => {
                out.missing.insert(
                    s.clone(),
                    "SEC submissions unavailable or incomplete".into(),
                );
            }
        }
    }
    out
}

/// Scan only identities saved with the ballot. No vote or market data update.
pub fn audit(snapshot: &str) -> Result<Scan> {
    let mut data: serde_json::Value = serde_json::from_slice(&std::fs::read(snapshot)?)?;
    let report: Report = serde_json::from_value(data["latest"].take())?;
    let day = report.day.parse().context("missing ballot date")?;
    let mut result = scan(&report.research.issuers, day);
    for c in report.cards {
        if !report.research.issuers.contains_key(&c.symbol) {
            result.missing.insert(c.symbol, "No saved issuer ID".into());
        }
    }
    ensure!(!result.checked.is_empty(), "no issuer records available");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clearance_is_specific_to_the_issuer_notice_and_evidence_date() {
        let mut scan: Scan =
            serde_json::from_str(include_str!("../docs/deal-scan-2026-12-14.json")).unwrap();
        let day = "2026-12-14";
        let voter = 1_570_827;
        let permits = |scan: &Scan| scan.permits("VCTR", Some(&voter), day);
        assert_eq!(scan.checked.len(), 31);
        assert!(!permits(&scan));
        assert!(scan.permits("AAPL", Some(&320_193), day));
        assert!(!scan.permits("AAPL", None, day));
        scan.missing.insert("AAPL".into(), "unavailable".into());
        assert!(!scan.permits("AAPL", Some(&320_193), day));
        for (s, n) in &mut scan.notices {
            let cik = scan.checked[s];
            let data = serde_json::json!({"cik":cik.to_string(),"filings":{"recent":{
                "form":[n.form],"filingDate":[n.filed],"accessionNumber":[n.accession]}}})
            .to_string();
            let notice = |date: &str| inspect(&data, cik, date.parse().unwrap()).unwrap().unwrap();
            assert!(notice("2026-11-05").review.is_none());
            assert!(notice("2026-11-06").review.is_some());
            *n = notice(day);
        }
        assert!(!scan.permits("LNTH", Some(&1_521_036), day));
        scan.notices.remove("LNTH");
        assert!(!scan.permits("LNTH", Some(&1_521_036), day));
        assert!(permits(&scan));
        assert!(!scan.permits("VCTR", Some(&1_521_036), day));
        assert!(!scan.permits("VCTR", Some(&voter), "2026-12-15"));
        scan.notices.get_mut("VCTR").unwrap().accession.push('1');
        assert!(!permits(&scan));
    }

    #[test]
    fn excludes_future_same_day_ordinary_and_expired_filings() {
        let day = "2026-12-14".parse().unwrap();
        let mut data = serde_json::json!({"cik":"0000025","filings":{"recent":{
            "form":["SC 14D9/A","DEFM14A","DEFM14A","PREM14A","DEF 14A"],
            "filingDate":["2026-04-01","2026-12-15","2026-12-14","2025-10-01","2026-11-01"],
            "accessionNumber":vec!["0000000025-26-000015";5]}}});
        let n = inspect(&data.to_string(), 25, day).unwrap().unwrap();
        assert_eq!(n.form, "SC 14D9/A");
        assert!(inspect(&data.to_string(), 26, day).is_err());
        data["filings"]["recent"]["form"][0] = "8-K".into();
        assert!(inspect(&data.to_string(), 25, day).unwrap().is_none());
        data["filings"]["recent"]["form"][0] = "DEFM14A".into();
        data["filings"]["recent"]["accessionNumber"][0] = "../".into();
        assert!(inspect(&data.to_string(), 25, day).is_err());
    }
}
