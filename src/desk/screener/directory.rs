//! Rebuild membership from the exchange directories when the direct Nasdaq
//! screen has aged out. Stored listings supply classification only.
use super::{Listing, NaiveDate, Store, previous};
use crate::{config, http, market};
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

fn directory(text: &str, key: &str, day: NaiveDate) -> Result<BTreeMap<String, String>> {
    let mut lines = text.lines();
    let header: Vec<_> = lines.next().unwrap_or_default().split('|').collect();
    let column = |field| {
        header
            .iter()
            .position(|h| *h == field)
            .ok_or_else(|| anyhow::anyhow!("missing directory field {field}"))
    };
    let symbol = column(key)?;
    let name = column("Security Name")?;
    let fund = column("ETF")?;
    let test = column("Test Issue")?;
    let mut names = BTreeMap::new();
    let mut created = None;
    for line in lines {
        if let Some(stamp) = line.strip_prefix("File Creation Time:") {
            let time = stamp.split('|').next().unwrap_or_default().trim();
            created = Some(chrono::NaiveDateTime::parse_from_str(time, "%m%d%Y%H:%M")?.date());
            continue;
        }
        let cells: Vec<_> = line.split('|').collect();
        if cells.len() == header.len()
            && cells[test] == "N"
            && cells[fund] == "N"
            && market::is_company_stock(cells[name])
        {
            names.insert(
                cells[symbol].trim().to_owned(),
                cells[name].trim().to_owned(),
            );
        }
    }
    ensure!(
        created.is_some_and(|d| d >= previous(day) && d <= day.succ_opt().unwrap()),
        "stale or incomplete {key} directory"
    );
    Ok(names)
}

#[derive(serde::Deserialize)]
struct Capitalization {
    #[serde(rename = "Symbol")]
    symbol: String,
    marketcap: f64,
    #[serde(rename = "price (USD)")]
    price: f64,
}

fn normalized(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn join(
    names: &BTreeMap<String, String>,
    caps: &str,
    store: &Store,
    day: NaiveDate,
) -> Result<Vec<Listing>> {
    // Only carry sector and industry across an exact ticker and registered-name match.
    // Never roll forward a backup price, market cap or eligibility decision.
    let mut sectors = BTreeMap::new();
    let mut stmt = store.db.prepare(
        "SELECT body FROM universes WHERE day < ?1 AND day >= date(?1,'-60 days') ORDER BY day DESC"
    )?;
    for body in stmt.query_map([day.to_string()], |row| row.get::<_, String>(0))? {
        for l in serde_json::from_str::<Vec<Listing>>(&body?)? {
            if names
                .get(&l.symbol)
                .is_some_and(|name| normalized(name) == normalized(&l.name))
            {
                sectors.entry(l.symbol).or_insert((l.sector, l.industry));
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut rows = vec![];
    for record in csv::Reader::from_reader(caps.as_bytes()).deserialize::<Capitalization>() {
        let cap = record?;
        let symbol = cap.symbol.replace('-', ".");
        let Some((sector, industry)) = sectors.get(&symbol) else {
            continue;
        };
        ensure!(
            seen.insert(symbol.clone()),
            "ambiguous capitalization for {symbol}"
        );
        if cap.price.is_finite()
            && cap.price >= config::MIN_PRICE
            && cap.marketcap.is_finite()
            && cap.marketcap >= config::MIN_MARKET_CAP
        {
            rows.push(Listing {
                name: names[&symbol].clone(),
                symbol,
                price: cap.price,
                market_cap: cap.marketcap,
                sector: sector.clone(),
                industry: industry.clone(),
                ..Listing::default()
            });
        }
    }
    ensure!(
        seen.len() * 10 >= sectors.len() * 9,
        "capitalizations cover only {}/{} classified directory stocks",
        seen.len(),
        sectors.len()
    );
    Ok(rows)
}

pub(super) fn listings(store: &Store, day: NaiveDate) -> Result<Vec<Listing>> {
    let mut names = BTreeMap::new();
    for (file, key) in [
        ("nasdaqlisted.txt", "Symbol"),
        ("otherlisted.txt", "ACT Symbol"),
    ] {
        let text = http::get_retry(
            &format!("{}{file}", market::DIRECTORY),
            Duration::from_secs(20),
            2,
        )?;
        let entries = directory(&text, key, day)?;
        ensure!(entries.len() >= 1000, "truncated {file}");
        names.extend(entries);
    }
    let caps = http::get_retry(
        "https://companiesmarketcap.com/?download=csv",
        Duration::from_secs(20),
        2,
    )?;
    let rows = join(&names, &caps, store, day)?;
    ensure!(
        rows.len() >= 500,
        "only {} classified stocks in current directories",
        rows.len()
    );
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_dated_directories_and_reject_funds_and_test_symbols() {
        let day = "2026-12-22".parse().unwrap();
        let body = "Symbol|Security Name|Test Issue|ETF\nA|Example Common Stock|N|N\nB|Test Common Stock|Y|N\nC|Tracker Common Stock|N|Y\nD|Example Preferred Stock|N|N\n";
        assert!(directory(body, "Symbol", day).is_err());
        let file = format!("{body}File Creation Time: 1222202621:31|||\n");
        let names = directory(&file, "Symbol", day).unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(names["A"], "Example Common Stock");
        assert!(directory(&file, "ACT Symbol", day).is_err());
        assert!(directory(&file, "Symbol", "2026-12-24".parse().unwrap()).is_err());
    }

    #[test]
    fn match_registered_name_and_ticker_and_only_reuse_classification() {
        let store = Store::open(":memory:").unwrap();
        let old = Listing {
            symbol: "ABC.B".into(),
            name: "Example, Inc. Common Stock".into(),
            price: 1.,
            market_cap: 1.,
            volume: 99.,
            sector: "Health Care".into(),
            industry: "Medical".into(),
            ..Listing::default()
        };
        let renamed = Listing {
            symbol: "NEW".into(),
            ..old.clone()
        };
        store.save_universe("2026-12-11", &[old, renamed]).unwrap();
        let names = BTreeMap::from([
            ("ABC.B".into(), "Example Inc - Common Stock".into()),
            ("NEW".into(), "Different Inc Common Stock".into()),
        ]);
        let csv = "Symbol,marketcap,price (USD)\nABC-B,7000000000,70\nNEW,9000000000,90\n";
        let day = "2026-12-22".parse().unwrap();
        let rows = join(&names, csv, &store, day).unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.symbol, "ABC.B");
        assert_eq!(row.sector, "Health Care");
        assert_eq!((row.price, row.market_cap, row.volume), (70., 7e9, 0.));
        assert!(join(&names, &format!("{csv}ABC.B,8000000000,80\n"), &store, day).is_err());
        assert!(
            join(
                &names,
                "Symbol,marketcap,price (USD)\nNEW,9000000000,90\n",
                &store,
                day
            )
            .is_err()
        );
    }
}
