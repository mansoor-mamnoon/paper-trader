//! Completed overnight trading observations. Core-session orders never use these bars.
use crate::{http, parallel};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, Days, NaiveDate, TimeZone, Timelike, Utc, Weekday};
use chrono_tz::America::New_York;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
struct Session {
    day: NaiveDate,
    start: i64,
    end: i64,
}

/// First exchange overnight open, expressed in New York wall-clock time.
pub const LAUNCH_LOCAL: chrono::NaiveDateTime = NaiveDate::from_ymd_opt(2026, 12, 6)
    .unwrap()
    .and_hms_opt(21, 0, 0)
    .unwrap();

impl Session {
    fn completed_this_morning(now: DateTime<Utc>) -> Option<Self> {
        let local = now.with_timezone(&New_York);
        let day = local.date_naive();
        if local.naive_local() < LAUNCH_LOCAL
            || matches!(day.weekday(), Weekday::Sat | Weekday::Sun)
            || !(4 * 60..9 * 60 + 30).contains(&(local.hour() * 60 + local.minute()))
        {
            return None;
        }
        let previous = day.checked_sub_days(Days::new(1))?;
        let start = New_York
            .from_local_datetime(&previous.and_hms_opt(21, 0, 0)?)
            .single()?
            .timestamp();
        let end = New_York
            .from_local_datetime(&day.and_hms_opt(4, 0, 0)?)
            .single()?
            .timestamp();
        Some(Self { day, start, end })
    }

    fn confirmed(self, status: &Value) -> bool {
        let data = &status["data"];
        let start = DateTime::from_timestamp(self.start, 0)
            .unwrap()
            .with_timezone(&New_York);
        data["is235Enabled"] == true
            && data["isBusinessDay"] == true
            && data["trade_Date"] == format!("{}T00:00:00", self.day)
            && data["pmOpenRaw"] == start.format("%Y-%m-%dT%H:%M:%S").to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub first_at: i64,
    pub last_at: i64,
    pub first_open: f64,
    pub last_close: f64,
    pub bars: usize,
}

impl Observation {
    pub fn change_pct(&self) -> f64 {
        (self.last_close / self.first_open - 1.0) * 100.0
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub day: String,
    pub observed_at: i64,
    pub requested: usize,
    pub observations: BTreeMap<String, Observation>,
}

fn observe(symbol: &str, session: Session, payload: &Value) -> Option<Observation> {
    let r = payload["chart"]["result"].get(0)?;
    let m = &r["meta"];
    if !payload["chart"]["error"].is_null()
        || m["symbol"] != symbol
        || m["currency"] != "USD"
        || m["instrumentType"] != "EQUITY"
        || m["dataGranularity"] != "5m"
    {
        return None;
    }
    let prices = &r["indicators"]["quote"][0];
    let mut bars = BTreeMap::new();
    for (i, stamp) in r["timestamp"].as_array()?.iter().enumerate() {
        let Some(at) = stamp.as_i64() else { continue };
        if !(session.start..=session.end - 300).contains(&at) || at % 300 != 0 {
            continue;
        }
        let field = |name: &str| {
            prices[name]
                .get(i)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && *n > 0.0)
        };
        if let (Some(open), Some(close), Some(_)) = (field("open"), field("close"), field("volume"))
        {
            bars.insert(at, (open, close));
        }
    }
    let (&first_at, &(first_open, _)) = bars.first_key_value()?;
    let (&last_at, &(_, last_close)) = bars.last_key_value()?;
    Some(Observation {
        first_at,
        last_at,
        first_open,
        last_close,
        bars: bars.len(),
    })
}

fn fetch(url: &str) -> Result<Value> {
    Ok(serde_json::from_str(&http::get(
        url,
        Duration::from_secs(15),
    )?)?)
}

/// With no confirmed completed session the collector leaves no snapshot.
pub fn collect(now: DateTime<Utc>, symbols: &[String]) -> Result<Option<Snapshot>> {
    let Some(session) = Session::completed_this_morning(now) else {
        return Ok(None);
    };
    let status = fetch("https://api.nasdaq.com/api/market-info")?;
    ensure!(
        status["data"].is_object(),
        "Nasdaq market calendar unavailable"
    );
    if !session.confirmed(&status) {
        return Ok(None);
    }
    let results = parallel::map(symbols, 4, |symbol| {
        let ticker = symbol.replace('.', "-");
        let url = format!(
            "https://query1.finance.yahoo.com/v8/finance/chart/{}?interval=5m&includePrePost=true&period1={}&period2={}",
            http::encode(&ticker),
            session.start,
            session.end
        );
        fetch(&url).map(|v| observe(&ticker, session, &v))
    });
    if !symbols.is_empty() && results.iter().all(Result::is_err) {
        return Err(results.into_iter().next().unwrap().unwrap_err())
            .context("overnight price feed unavailable");
    }
    let observations = symbols
        .iter()
        .cloned()
        .zip(results)
        .filter_map(|(s, r)| Some((s, r.ok()??)))
        .collect();
    Ok(Some(Snapshot {
        day: session.day.to_string(),
        observed_at: now.timestamp(),
        requested: symbols.len(),
        observations,
    }))
}

/// Save the morning watchlist alongside the dashboard data. This job never opens the ledger.
pub fn capture(output: &std::path::Path, now: DateTime<Utc>) -> Result<()> {
    let Some(session) = Session::completed_this_morning(now) else {
        println!("Outside the post-launch overnight research window.");
        return Ok(());
    };
    let dir = output.join("api/overnight");
    let path = dir.join(format!("{}.json", session.day));
    // Keep the first published view immutable for point-in-time replay.
    if path.exists() {
        println!("Overnight snapshot already published.");
        return Ok(());
    }
    let state: Value = serde_json::from_slice(&std::fs::read(output.join("api/state.json"))?)?;
    let mut symbols = std::collections::BTreeSet::new();
    for rows in [&state["positions"], &state["latest"]["cards"]] {
        for row in rows.as_array().context("missing dashboard watchlist")? {
            symbols.insert(row["symbol"].as_str().context("missing ticker")?.to_owned());
        }
    }
    symbols.extend(
        state["pending"]
            .as_object()
            .context("missing orders")?
            .keys()
            .cloned(),
    );
    let Some(mut snapshot) = collect(now, &symbols.into_iter().collect::<Vec<_>>())? else {
        println!("Nasdaq has not confirmed an overnight session for this trade date.");
        return Ok(());
    };
    ensure!(
        !snapshot.observations.is_empty(),
        "no positive-volume overnight bars available; retry later"
    );
    snapshot.observed_at = Utc::now().timestamp();
    std::fs::create_dir_all(&dir)?;
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, serde_json::to_vec(&snapshot)?)?;
    std::fs::rename(temp, path)?;
    println!(
        "Published observations for {} of {} symbols.",
        snapshot.observations.len(),
        snapshot.requested
    );
    Ok(())
}

/// Only read evidence archived by the decision cutoff for this exact session.
pub fn load(output: &std::path::Path, at: DateTime<Utc>) -> Result<Option<Snapshot>> {
    let day = crate::market::day_of(crate::market::last_settled(at).timestamp() as f64);
    let path = output.join("api/overnight").join(format!("{day}.json"));
    let body = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let snapshot: Snapshot = serde_json::from_slice(&body)?;
    Ok((snapshot.day == day
        && snapshot.observed_at <= at.timestamp()
        && Session::completed_this_morning(
            DateTime::from_timestamp(snapshot.observed_at, 0).context("bad snapshot time")?,
        )
        .is_some_and(|s| s.day.to_string() == day))
    .then_some(snapshot))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    #[test]
    fn launch_calendar_and_dst() {
        for time in [
            "2026-12-04T10:00:00Z",
            "2026-12-07T01:59:59Z",
            "2026-12-07T08:59:59Z",
            "2026-12-12T11:00:00Z",
            "2026-12-07T14:30:00Z",
        ] {
            assert!(Session::completed_this_morning(at(time)).is_none());
        }
        let first = Session::completed_this_morning(at("2026-12-07T09:00:00Z")).unwrap();
        assert_eq!(first.start, at("2026-12-07T02:00:00Z").timestamp());
        let mut status = json!({"data":{"is235Enabled":true,"isBusinessDay":true,"trade_Date":"2026-12-07T00:00:00","pmOpenRaw":"2026-12-06T21:00:00"}});
        assert!(first.confirmed(&status));
        for (k, v) in [
            ("is235Enabled", json!(false)),
            ("isBusinessDay", json!(false)),
            ("trade_Date", json!("2026-12-04T00:00:00")),
            ("pmOpenRaw", json!("2026-12-07T04:00:00")),
        ] {
            let mut stale = status.clone();
            stale["data"][k] = v;
            assert!(!first.confirmed(&stale));
        }
        status["data"] = Value::Null;
        assert!(!first.confirmed(&status));
        let summer = Session::completed_this_morning(at("2027-03-15T08:15:00Z")).unwrap();
        assert_eq!(summer.start, at("2027-03-15T01:00:00Z").timestamp());
    }
    #[test]
    fn observations_require_dated_volume_inside_the_confirmed_session() {
        let s = Session::completed_this_morning(at("2026-12-07T09:15:00Z")).unwrap();
        let mut p = json!({"chart":{"result":[{"meta":{"symbol":"EX","currency":"USD","instrumentType":"EQUITY","dataGranularity":"5m"},"timestamp":[s.start-300,s.start,s.start+300,s.end-300,s.end],"indicators":{"quote":[{"open":[1,10,22,11,90],"close":[1,11,22,12,91],"volume":[6,5,0,3,9]}]}}]}});
        let o = observe("EX", s, &p).unwrap();
        assert_eq!((o.first_open, o.last_close, o.bars), (10., 12., 2));
        assert!(observe("OTHER", s, &p).is_none());
        p["chart"]["result"][0]["indicators"]["quote"][0]["volume"] = json!([0, 0, 0, 0, 0]);
        assert!(observe("EX", s, &p).is_none());
    }
}
