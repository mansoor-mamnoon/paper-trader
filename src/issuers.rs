//! One ticker must resolve to one registrant. Consolidated financials can
//! describe multiple share classes, while a cash conversion needs a unique
//! security. Keep these lookups separate.
use crate::http;
use anyhow::Result;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

#[derive(Deserialize)]
struct Row {
    cik_str: u64,
    ticker: String,
}

#[derive(Debug, Default)]
pub(crate) struct Directory {
    pub companies: BTreeMap<String, u64>,
    pub single_security: BTreeMap<String, u64>,
}

fn parse(body: &str) -> Result<Directory> {
    let rows: BTreeMap<String, Row> = serde_json::from_str(body)?;
    let mut ids = BTreeMap::<String, BTreeSet<u64>>::new();
    let mut names = BTreeMap::<u64, BTreeSet<String>>::new();
    for row in rows.into_values() {
        let ticker = row.ticker.trim().replace('.', "-");
        if ticker.is_empty() || row.cik_str == 0 {
            continue;
        }
        ids.entry(ticker.clone()).or_default().insert(row.cik_str);
        names.entry(row.cik_str).or_default().insert(ticker);
    }
    let mut result = Directory::default();
    for (symbol, ciks) in ids {
        if ciks.len() != 1 {
            continue;
        }
        let id = *ciks.first().unwrap();
        if names[&id].len() == 1 {
            result.single_security.insert(symbol.clone(), id);
        }
        result.companies.insert(symbol, id);
    }
    Ok(result)
}

pub(crate) fn directory() -> Result<Directory> {
    std::thread::sleep(Duration::from_millis(150));
    parse(&http::get(
        "https://www.sec.gov/files/company_tickers.json",
        Duration::from_secs(15),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn share_classes_can_share_reports_but_not_cash_actions() {
        let d = parse(
            r#"{
        "1":{"ticker":"F.A","cik_str":1},"2":{"ticker":"F-B","cik_str":1},
        "3":{"ticker":"G","cik_str":2},"4":{"ticker":"G","cik_str":2},
        "5":{"ticker":"H","cik_str":3},"6":{"ticker":"H","cik_str":4}
        }"#,
        )
        .unwrap();
        assert_eq!(d.companies["F-A"], 1);
        assert_eq!(d.companies["F-B"], 1);
        assert_eq!(d.single_security, BTreeMap::from([("G".into(), 2)]));
        assert!(!d.companies.contains_key("H"));
    }
}
