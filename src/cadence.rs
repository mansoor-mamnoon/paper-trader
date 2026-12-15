//! Review executions that would be reversed before their forecast matures.
pub(crate) mod scoring;
use crate::{
    calendar,
    desk::Report,
    execution, portfolio,
    store::{State, Store},
};
use anyhow::Result;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentFill {
    pub side: String,
    pub filled: NaiveDate,
    pub forecast_end: NaiveDate,
    pub sessions_completed: u32,
    pub original_excess_bps: i32,
    pub original_target_bps: u32,
}

/// A prediction by itself is never proof that shares changed hands. Join by
/// symbol and exact exchange dates, then keep the last actual trade per stock.
pub(crate) fn recent(db: &Store, day: &str) -> Result<BTreeMap<String, RecentFill>> {
    let decision = day.parse::<NaiveDate>()?;
    let mut stmt = db.db.prepare(
        "SELECT p.day,p.start,p.end,p.symbol,p.target,
        json_extract(p.forecast,'$.excess_bps'),f.signal_at,f.at,f.side
        FROM predictions p JOIN fills f ON f.symbol=p.symbol
        WHERE p.start<=?1 AND p.end>?1 AND p.day<?1 AND f.signal_at IS NOT NULL
        AND f.quantity>0 AND f.price>0 AND f.side IN ('BUY','SELL')
        ORDER BY f.at, f.id",
    )?;
    let mut result = BTreeMap::new();
    let mut rows = stmt.query([day])?;
    while let Some(row) = rows.next()? {
        let filled = execution::date(row.get(7)?);
        if execution::date(row.get(6)?).to_string() != row.get::<_, String>(0)?
            || filled.to_string() != row.get::<_, String>(1)?
        {
            continue;
        }
        let forecast_end = row.get::<_, String>(2)?.parse()?;
        let dates: [NaiveDate; 5] = sessions(filled);
        let Some(index) = dates.iter().position(|&d| d == decision) else {
            continue;
        };
        if dates[4] != forecast_end || index >= 4 {
            continue;
        }
        if let Some(original_excess_bps) = row.get(5)? {
            result.insert(
                row.get(3)?,
                RecentFill {
                    side: row.get(8)?,
                    filled,
                    forecast_end,
                    sessions_completed: index as u32 + 1,
                    original_excess_bps,
                    original_target_bps: row.get(4)?,
                },
            );
        }
    }
    Ok(result)
}

fn sessions(first: NaiveDate) -> [NaiveDate; 5] {
    let mut day = first;
    std::array::from_fn(|_| {
        let current = day;
        day = calendar::next(day);
        current
    })
}

pub(crate) fn reversals(db: &Store, state: &State, r: &Report) -> Result<Value> {
    let mut out = json!({});
    let Some(plan) = &r.research.plan else {
        return Ok(out);
    };
    if state.decided_session != r.day || state.last_at != r.at {
        return Ok(out);
    }
    let fills = recent(db, &r.day)?;
    for t in &plan.targets {
        let s = &t.choice.symbol;
        let Some((previous, order)) = fills.get(s).zip(state.pending.get(s)) else {
            continue;
        };
        if order.at != r.at || order.side == previous.side || order.target_bps != Some(t.target_bps)
        {
            continue;
        }
        let amount = t.target_bps.abs_diff(t.current_bps);
        let required = t.current_bps.saturating_sub(portfolio::NAME).min(amount);
        let alternative = if order.side == "SELL" && amount > required {
            crate::verify::cap_only(state, r, s)
                .unwrap_or_else(|err| json!({"unavailable":err.to_string()}))
        } else {
            Value::Null
        };
        out[s] = json!({"cap_only_preview":alternative,"previous":previous,"side":order.side,"change_bps":amount,
            "stock_cap_bps":required,"beyond_stock_cap_bps":amount-required,
            "new_excess_bps":r.research.forecasts.get(s).map(|f|f.excess_bps)});
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::timestamp;

    #[test]
    fn matches_an_executed_signal_only_until_its_fifth_close() {
        let db = Store::open(":memory:").unwrap();
        db.db
            .execute_batch(
                r#"INSERT INTO predictions(day,symbol,start,end,target,forecast) VALUES
        ('2026-12-18','X','2026-12-21','2026-12-28',1200,'{"excess_bps":130}'),
        ('2026-12-21','X','2026-12-22','2026-12-29',800,'{"excess_bps":60}'),
        ('2026-12-21','Y','2026-12-22','2026-12-29',800,'{"excess_bps":25}');"#,
            )
            .unwrap();
        let at = |day: &str| timestamp(day.parse().unwrap(), 45) as f64;
        let mut f = crate::store::Fill {
            signal_at: at("2026-12-18"),
            at: at("2026-12-21"),
            side: "BUY".into(),
            symbol: "X".into(),
            quantity: 2.,
            price: 40.,
            ..Default::default()
        };
        db.fill(&f).unwrap();
        assert!(recent(&db, "2026-12-18").unwrap().is_empty());
        assert_eq!(
            recent(&db, "2026-12-21").unwrap()["X"].sessions_completed,
            1
        );
        assert_eq!(
            recent(&db, "2026-12-24").unwrap()["X"].sessions_completed,
            4
        );
        assert!(recent(&db, "2026-12-28").unwrap().is_empty());
        f.at = at("2026-12-22");
        db.fill(&f).unwrap();
        assert_eq!(
            recent(&db, "2026-12-22").unwrap()["X"].original_excess_bps,
            130
        );
        f.signal_at = at("2026-12-21");
        f.side = "SELL".into();
        db.fill(&f).unwrap();
        let result = recent(&db, "2026-12-22").unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result["X"].side, "SELL");
        assert_eq!(result["X"].original_excess_bps, 60);
        assert!(recent(&db, "2026-12-29").unwrap().is_empty());
    }
}
