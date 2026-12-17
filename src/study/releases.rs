//! Compact public 8-K results announcements. A reported event date alone
//! never establishes that the information was available to an investor.
use crate::{http, issuers};
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Duration,
};

#[derive(Debug, Deserialize)]
struct Listing {
    cik: String,
    filings: Index,
}

#[derive(Debug, Deserialize)]
struct Index {
    recent: Rows,
    files: Vec<Part>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    name: String,
    filing_to: NaiveDate,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rows {
    form: Vec<String>,
    items: Vec<String>,
    filing_date: Vec<String>,
    report_date: Vec<String>,
    accession_number: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, Ord, PartialOrd, Clone)]
pub(super) struct Event {
    pub filed: NaiveDate,
    pub reported: NaiveDate,
    pub accession: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Archive {
    pub cik: u64,
    pub events: BTreeSet<Event>,
}

impl Rows {
    fn add(self, events: &mut BTreeSet<Event>) -> Result<()> {
        let n = self.form.len();
        ensure!(
            [
                self.items.len(),
                self.filing_date.len(),
                self.report_date.len(),
                self.accession_number.len()
            ]
            .into_iter()
            .all(|v| v == n),
            "incomplete submission columns"
        );
        for (i, form) in self.form.iter().enumerate() {
            if form != "8-K" || !self.items[i].split(',').any(|v| v.trim() == "2.02") {
                continue;
            }
            let (Ok(filed), Ok(reported)) = (
                self.filing_date[i].parse::<NaiveDate>(),
                self.report_date[i].parse::<NaiveDate>(),
            ) else {
                continue;
            };
            let accession = &self.accession_number[i];
            if filed < start()
                || reported > filed
                || accession.len() != 20
                || !accession.bytes().enumerate().all(|(i, b)| {
                    if i == 10 || i == 13 {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
            {
                continue;
            }
            events.insert(Event {
                filed,
                reported,
                accession: accession.clone(),
            });
        }
        Ok(())
    }
}

fn start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2017, 1, 1).unwrap()
}

fn get(file: &str) -> Result<String> {
    std::thread::sleep(Duration::from_millis(200));
    http::get(
        &format!("https://data.sec.gov/submissions/{file}"),
        Duration::from_secs(25),
    )
}

fn collect(cik: u64, read: impl Fn(&str) -> Result<String>) -> Result<Archive> {
    let prefix = format!("CIK{cik:010}");
    let data: Listing = serde_json::from_str(&read(&format!("{prefix}.json"))?)?;
    ensure!(cik > 0 && data.cik.parse::<u64>()? == cik, "wrong issuer");
    let mut events = BTreeSet::new();
    data.filings.recent.add(&mut events)?;
    for f in data
        .filings
        .files
        .into_iter()
        .filter(|p| p.filing_to >= start())
    {
        let seq = f
            .name
            .strip_prefix(&format!("{prefix}-submissions-"))
            .and_then(|v| v.strip_suffix(".json"))
            .context("unexpected SEC archive name")?;
        ensure!(
            !seq.is_empty() && seq.bytes().all(|c| c.is_ascii_digit()),
            "invalid SEC archive sequence"
        );
        let part: Rows = serde_json::from_str(&read(&f.name)?)?;
        part.add(&mut events)?;
    }
    Ok(Archive { cik, events })
}

pub fn fetch(root: &Path) -> Result<()> {
    let dir = root.join("results");
    fs::create_dir_all(&dir)?;
    let (_, symbols) = super::roster(root, true)?;
    let directory = issuers::directory()?;
    let mut names = BTreeMap::<u64, Vec<String>>::new();
    for s in symbols.into_iter().filter(|s| s != "SPY") {
        if let Some(&id) = directory.companies.get(&s.replace('.', "-")) {
            names.entry(id).or_default().push(s);
        }
    }
    let mut errors = 0;
    let mut consecutive = 0;
    let mut count = 0;
    for (i, (cik, tickers)) in names.iter().enumerate() {
        if i % 50 == 0 {
            eprintln!("{i} issuers checked, {count} results filings, {errors} failures");
        }
        let path = dir.join(format!("{cik}.json"));
        if path.exists() {
            continue;
        }
        match collect(*cik, get) {
            Ok(archive) => {
                count += archive.events.len();
                let tmp = path.with_extension("tmp");
                fs::write(&tmp, serde_json::to_vec(&archive)?)?;
                fs::rename(tmp, path)?;
                consecutive = 0;
            }
            Err(e) => {
                eprintln!("{tickers:?} {e}");
                errors += 1;
                consecutive += 1;
                ensure!(consecutive < 5, "five consecutive SEC failures");
            }
        }
    }
    eprintln!("{} issuers, {count} new events, {errors} gaps", names.len());
    fs::write(dir.join("issuers.json"), serde_json::to_vec(&names)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn validates_issuer_and_parts_and_deduplicates_original_results() {
        let rows = json!({"form":["8-K","8-K/A","8-K"],"filingDate":["2022-01-05","2022-01-06","2022-01-06"],
            "reportDate":["2022-01-04","2022-01-04","2022-01-05"],"items":["9.01, 2.02","2.02","2.020"],
            "accessionNumber":["0000000001-22-000001","0000000001-22-000002","0000000001-22-000003"]});
        let read = |file: &str| {
            Ok(if file == "CIK0000000001-submissions-001.json" {
                rows.to_string()
            } else {
                json!({"cik":"0000000001","filings":{"recent":rows,"files":[{"name":"CIK0000000001-submissions-001.json","filingTo":"2022-01-06"}]}}).to_string()
            })
        };
        let a = collect(1, read).unwrap();
        assert_eq!(a.events.len(), 1);
        assert_eq!(a.events.first().unwrap().reported.to_string(), "2022-01-04");
        assert!(collect(2, read).is_err());
    }
}
