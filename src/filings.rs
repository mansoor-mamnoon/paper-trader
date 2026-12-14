//! Compact local archive of reported facts. Keep every filing date and revision,
//! then select the available version separately at each research cutoff.
use crate::{http, issuers, study};
use anyhow::{Result, ensure};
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

pub fn fetch(root: &Path, extra: &str) -> Result<()> {
    let dir = root.join("sec");
    fs::create_dir_all(&dir)?;
    let (_, mut symbols) = study::roster(root, true)?;
    for s in extra.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        ensure!(
            s.len() <= 12
                && s.as_bytes()[0].is_ascii_uppercase()
                && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'.'),
            "invalid extra symbol"
        );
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
