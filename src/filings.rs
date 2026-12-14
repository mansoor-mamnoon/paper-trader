//! Compact local archive of reported facts. Keep every filing date and revision,
//! then select the available version separately at each research cutoff.
use crate::{http, issuers, study};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

fn compact(mut data: Value, cik: u64) -> Option<Value> {
    if data["cik"].as_u64() != Some(cik) {
        return None;
    }
    let gaap = data["facts"]["us-gaap"].as_object_mut()?;
    gaap.retain(|k, _| {
        matches!(
            k.as_str(),
            "RevenueFromContractWithCustomerExcludingAssessedTax"
                | "RevenueFromContractWithCustomerIncludingAssessedTax"
                | "Revenues"
                | "SalesRevenueNet"
                | "NetIncomeLoss"
                | "ProfitLoss"
                | "NetCashProvidedByUsedInOperatingActivities"
        )
    });
    let facts = std::mem::take(gaap);
    Some(
        json!({"archive_version":2,"cik":cik,"issuer":data["entityName"],"facts":{"us-gaap":facts}}),
    )
}

fn valid_symbol(s: &str) -> bool {
    s.len() <= 12
        && s.starts_with(|c: char| c.is_ascii_uppercase())
        && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'.')
}

/// Only revisit gaps. A cache collected later cannot replace the decision record.
pub fn coverage(root: &Path, state: &Path) -> Result<Value> {
    let mut snapshot: Value = serde_json::from_slice(&fs::read(state)?)?;
    let report: crate::desk::Report = serde_json::from_value(snapshot["latest"].take())?;
    let day = report.day.parse()?;
    ensure!(!report.cards.is_empty(), "no research cards");
    let mut gaps = Vec::new();
    let mut recovered = 0;
    for card in &report.cards {
        let s = &card.symbol;
        if report.research.financials.contains_key(s) {
            continue;
        }
        ensure!(valid_symbol(s), "invalid symbol");
        let path = root.join("sec").join(format!("{s}.json"));
        let mut row = json!({"symbol":s,"card_name":card.name});
        if path.try_exists()? {
            let data: Value = serde_json::from_slice(&fs::read(&path)?)?;
            let cik = data["cik"]
                .as_u64()
                .filter(|v| *v > 0)
                .context("missing CIK")?;
            row["archive_issuer"] = data["issuer"].clone();
            row["cik"] = json!(cik);
            if report.research.issuers.get(s).is_some_and(|id| *id != cik) {
                row["status"] = json!("issuer_mismatch");
            } else {
                match crate::fundamentals::checked(&data, cik, day) {
                    Ok(f) => {
                        row["status"] = json!("matched");
                        row["profitable"] = json!(f.profitable());
                        row["statement"] = json!(f);
                        recovered += 1;
                    }
                    Err(reason) => {
                        row["status"] = json!("no_eligible_statement");
                        row["reason"] = json!(reason);
                    }
                }
            }
        } else {
            row["status"] = json!("no_archived_file");
        }
        gaps.push(row);
    }
    Ok(
        json!({"day":day,"researched":report.cards.len(),"original_statements":report.cards.len()-gaps.len(),"additional_matches":recovered,"gaps":gaps}),
    )
}

pub fn fetch(root: &Path, extra: &str) -> Result<()> {
    let dir = root.join("sec");
    fs::create_dir_all(&dir)?;
    let (_, mut symbols) = study::roster(root, true)?;
    for s in extra.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        ensure!(valid_symbol(s), "invalid extra symbol");
        symbols.insert(s.to_owned());
    }
    let directory = issuers::directory()?;
    let ids = &directory.companies;
    let mut by_cik = std::collections::BTreeMap::new();
    let mut saved = 0;
    let mut errors = 0;
    let mut consecutive = 0;
    let mut missing = 0;
    for s in symbols.iter().filter(|s| s.as_str() != "SPY") {
        let Some(&cik) = ids.get(&s.replace('.', "-")) else {
            missing += 1;
            continue;
        };
        let file = dir.join(format!("{s}.json"));
        if let Some(earlier) = by_cik.get(&cik) {
            fs::copy(earlier, &file)?;
            saved += 1;
            continue;
        }
        if fs::read(&file)
            .ok()
            .and_then(|x| serde_json::from_slice::<Value>(&x).ok())
            .is_some_and(|v| v["cik"].as_u64() == Some(cik) && v["archive_version"] == 2)
        {
            by_cik.insert(cik, file);
            saved += 1;
            continue;
        }
        std::thread::sleep(Duration::from_millis(250));
        let url = format!("https://data.sec.gov/api/xbrl/companyfacts/CIK{cik:010}.json");
        let result = http::get(&url, Duration::from_secs(30))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .and_then(|v| compact(v, cik));
        if let Some(data) = result {
            let tmp = file.with_extension("tmp");
            fs::write(&tmp, serde_json::to_vec(&data)?)?;
            fs::rename(tmp, &file)?;
            by_cik.insert(cik, file);
            consecutive = 0;
            saved += 1;
            if saved % 50 == 0 {
                eprintln!("{saved} cached");
            }
        } else {
            errors += 1;
            consecutive += 1;
            ensure!(
                consecutive < 5,
                "five consecutive failed SEC responses, stopping"
            );
        }
    }
    eprintln!("{saved} archived, {missing} unavailable identifiers, {errors} failed responses");
    ensure!(saved > 200, "incomplete filing archive");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_names_are_local_tickers() {
        assert!(valid_symbol("BRK.B"));
        for name in ["", "../a", "/XYZ", ".FOO", "A/B", "A\\B"] {
            assert!(!valid_symbol(name));
        }
    }
    #[test]
    fn preserves_revisions_and_rejects_mismatched_issuer() {
        let v = json!({"cik":9,"facts":{"us-gaap":{"Revenues":{"units":{"USD":[{"filed":"2020-01-01"},{"filed":"2021-01-01"}]}},"Other":true}}});
        assert!(compact(v.clone(), 10).is_none());
        let data = compact(v, 9).unwrap();
        assert!(data["facts"]["us-gaap"]["Other"].is_null());
        assert_eq!(
            data["facts"]["us-gaap"]["Revenues"]["units"]["USD"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
}
