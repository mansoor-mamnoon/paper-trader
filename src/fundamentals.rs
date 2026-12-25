//! Annual and quarterly SEC XBRL facts. Conservatively exclude filings on the cutoff date
//! because Company Facts supplies filing dates without acceptance times.
use crate::{http, issuers};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quarter {
    #[serde(default)]
    pub used_tax_inclusive_revenue: bool,
    pub period: NaiveDate,
    pub filed: NaiveDate,
    pub revenue_usd: f64,
    pub net_income_usd: f64,
    pub revenue_growth_yoy_pct: Option<f64>,
    pub prior_year_net_income_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Financials {
    #[serde(default)]
    pub used_tax_inclusive_revenue: bool,
    #[serde(default)]
    pub newer_quarter: Option<Quarter>,
    pub cik: u64,
    pub period: NaiveDate,
    pub filed: NaiveDate,
    pub revenue_usd: f64,
    pub net_income_usd: f64,
    pub operating_cash_usd: f64,
    pub revenue_growth_pct: Option<f64>,
}
/// The denominator is the screener market cap known to that company file.
/// These are ratios of annual reported values, with no extrapolated quarter.
#[derive(Debug, Clone, Serialize)]
pub struct Valuation {
    pub fiscal_year_end: NaiveDate,
    pub observed_market_cap_usd: f64,
    pub annual_earnings_yield_pct: f64,
    pub annual_operating_cash_to_market_cap_pct: f64,
}

impl Financials {
    pub fn valuation(&self, cap: f64) -> Option<Valuation> {
        (cap.is_finite() && cap > 0.).then_some(Valuation {
            fiscal_year_end: self.period,
            observed_market_cap_usd: cap,
            annual_earnings_yield_pct: self.net_income_usd * 100. / cap,
            annual_operating_cash_to_market_cap_pct: self.operating_cash_usd * 100. / cap,
        })
    }

    pub fn profitable(&self) -> bool {
        self.net_income_usd > 0. && self.operating_cash_usd > 0. && self.revenue_usd > 0.
    }
}

type Periods = BTreeMap<NaiveDate, (NaiveDate, f64)>;

fn periods(v: &Value, tags: &[&str], day: NaiveDate, quarterly: bool) -> Periods {
    let mut rows = Periods::new();
    for tag in tags {
        for item in v["facts"]["us-gaap"][tag]["units"]["USD"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let date = |field: &str| item[field].as_str()?.parse::<NaiveDate>().ok();
            let (Some(filed), Some(start), Some(end), Some(amount)) = (
                date("filed"),
                date("start"),
                date("end"),
                item["val"].as_f64(),
            ) else {
                continue;
            };
            let length = (end - start).num_days();
            let valid = match item["form"].as_str() {
                Some("10-Q" | "10-Q/A") => quarterly && (75..=105).contains(&length),
                Some("10-K" | "10-K/A") => !quarterly && (350..=380).contains(&length),
                _ => false,
            };
            if filed >= day || end > filed || !valid {
                continue;
            }
            if rows.get(&end).is_none_or(|(old, _)| filed > *old) {
                rows.insert(end, (filed, amount));
            }
        }
    }
    rows
}

/// Keep the tax-inclusive concept on its own basis when measuring growth.
fn sales(data: &Value, day: NaiveDate, quarterly: bool) -> (Periods, bool) {
    let standard = periods(
        data,
        &[
            "RevenueFromContractWithCustomerExcludingAssessedTax",
            "Revenues",
            "SalesRevenueNet",
        ],
        day,
        quarterly,
    );
    let inclusive = periods(
        data,
        &["RevenueFromContractWithCustomerIncludingAssessedTax"],
        day,
        quarterly,
    );
    if inclusive.keys().next_back() > standard.keys().next_back() {
        (inclusive, true)
    } else {
        (standard, false)
    }
}

#[derive(Debug)]
pub(crate) struct History {
    pub latest: Financials,
    /// Minimum of the last two annual growth rates for sales, income and
    /// operating cash respectively. Research only. Never impute missing years.
    pub growth_floor: Option<[f64; 3]>,
}

fn growth_floor(sales: &Periods, earnings: &Periods, cash: &Periods) -> Option<[f64; 3]> {
    let mut years = sales.iter().rev();
    let mut annual = [[0.; 3]; 3];
    let mut newer: Option<NaiveDate> = None;
    for row in &mut annual {
        let (&date, &(_, revenue)) = years.next()?;
        if newer.is_some_and(|end| !(350..=380).contains(&(end - date).num_days())) {
            return None;
        }
        *row = [revenue, earnings.get(&date)?.1, cash.get(&date)?.1];
        if row[1] > revenue || row.iter().any(|v| !v.is_finite() || *v <= 0.) {
            return None;
        }
        newer = Some(date);
    }
    let [recent, middle, oldest] = annual;
    let changes = std::array::from_fn(|i| (recent[i] / middle[i]).min(middle[i] / oldest[i]) - 1.);
    changes.iter().all(|v| v.is_finite()).then_some(changes)
}

fn extract_history(data: &Value, cik: u64, day: NaiveDate) -> Option<History> {
    if data["cik"].as_u64() != Some(cik) {
        return None;
    }
    let income_tags = &["NetIncomeLoss", "ProfitLoss"];
    let (annual_sales, used_tax_inclusive_revenue) = sales(data, day, false);
    let earnings = periods(data, income_tags, day, false);
    let cash = periods(
        data,
        &["NetCashProvidedByUsedInOperatingActivities"],
        day,
        false,
    );
    let (&period, &(filed, revenue_usd)) = annual_sales.last_key_value()?;
    if (day - period).num_days() > 550 {
        return None;
    }
    let &(ef, net_income_usd) = earnings.get(&period)?;
    let &(cf, operating_cash_usd) = cash.get(&period)?;
    let revenue_growth_pct = annual_sales
        .range(..period)
        .next_back()
        .filter(|(end, (_, v))| *v > 0. && (350..=380).contains(&(period - **end).num_days()))
        .filter(|(end, (_, v))| earnings.get(end).is_none_or(|(_, income)| income <= v))
        .map(|(_, (_, v))| 100. * (revenue_usd / v - 1.));
    let (quarterly_sales, quarter_inclusive) = sales(data, day, true);
    let quarterly_income = periods(data, income_tags, day, true);
    let newer_quarter = quarterly_sales
        .last_key_value()
        .and_then(|(&end, &(filed, sales))| {
            if end <= period || (day - end).num_days() > 200 || sales <= 0. {
                return None;
            }
            let &(income_filed, income) = quarterly_income.get(&end)?;
            if income > sales {
                return None;
            }
            let prior = quarterly_sales
                .iter()
                .rev()
                .find(|(old, _)| (350..=380).contains(&(end - **old).num_days()))
                .filter(|(old, (_, v))| {
                    quarterly_income
                        .get(old)
                        .is_none_or(|(_, income)| income <= v)
                });
            Some(Quarter {
                used_tax_inclusive_revenue: quarter_inclusive,
                period: end,
                filed: filed.max(income_filed),
                revenue_usd: sales,
                net_income_usd: income,
                revenue_growth_yoy_pct: prior
                    .filter(|(_, (_, v))| *v > 0.)
                    .map(|(_, (_, v))| 100. * (sales / v - 1.)),
                prior_year_net_income_usd: prior
                    .and_then(|(old, _)| quarterly_income.get(old).map(|(_, v)| *v)),
            })
        });
    Some(History {
        growth_floor: growth_floor(&annual_sales, &earnings, &cash),
        latest: Financials {
            used_tax_inclusive_revenue,
            newer_quarter,
            cik,
            period,
            filed: filed.max(ef).max(cf),
            revenue_usd,
            net_income_usd,
            operating_cash_usd,
            revenue_growth_pct,
        },
    })
}

/// A contract-revenue disclosure may be only a fraction of company income.
/// Withhold suspect ratios even when a gain could legitimately explain them.
pub(crate) fn checked(data: &Value, cik: u64, day: NaiveDate) -> Result<Financials, &'static str> {
    checked_history(data, cik, day).map(|h| h.latest)
}

pub(crate) fn checked_history(
    data: &Value,
    cik: u64,
    day: NaiveDate,
) -> Result<History, &'static str> {
    let history = extract_history(data, cik, day).ok_or(
        "No matching recent annual sales, earnings and operating cash flow before the cutoff",
    )?;
    let f = &history.latest;
    if f.revenue_usd <= 0. || f.net_income_usd > f.revenue_usd {
        return Err(
            "Annual sales are nonpositive or below net income. Revenue scope needs review.",
        );
    }
    Ok(history)
}

#[derive(Debug, Default)]
pub struct CompanyFiles {
    pub deals: Option<crate::deals::Scan>,
    pub issuers: BTreeMap<String, u64>,
    pub financials: BTreeMap<String, Financials>,
    pub unavailable: BTreeMap<String, String>,
}

fn gather(
    symbols: &[String],
    ids: Option<&BTreeMap<String, u64>>,
    mut load: impl FnMut(u64) -> Result<Financials, &'static str>,
) -> CompanyFiles {
    let mut result = CompanyFiles::default();
    let mut cache = BTreeMap::new();
    for s in symbols {
        let record = ids
            .ok_or("SEC directory unavailable")
            .and_then(|ids| {
                ids.get(&s.replace('.', "-"))
                    .ok_or("No unique SEC issuer for ticker")
            })
            .and_then(|&cik| {
                result.issuers.insert(s.clone(), cik);
                cache.entry(cik).or_insert_with(|| load(cik)).clone()
            });
        match record {
            Ok(f) => {
                result.financials.insert(s.clone(), f);
            }
            Err(e) => {
                result.unavailable.insert(s.clone(), e.into());
            }
        }
    }
    result
}

pub fn research(symbols: &[String], cutoff: NaiveDate) -> CompanyFiles {
    let directory = issuers::directory().ok();
    let mut files = gather(symbols, directory.as_ref().map(|d| &d.companies), |cik| {
        std::thread::sleep(Duration::from_millis(135));
        let url = format!("https://data.sec.gov/api/xbrl/companyfacts/CIK{cik:010}.json");
        let data = http::get(&url, Duration::from_secs(20)).map_err(|_| "SEC request failed")?;
        let v = serde_json::from_str::<Value>(&data).map_err(|_| "Invalid SEC response")?;
        checked(&v, cik, cutoff)
    });
    let mut scan = crate::deals::scan(&files.issuers, cutoff);
    for s in symbols {
        if !files.issuers.contains_key(s) {
            scan.missing
                .insert(s.clone(), "Issuer unavailable for deal screen".into());
        }
    }
    files.deals = Some(scan);
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn extract(data: &Value, cik: u64, day: NaiveDate) -> Option<Financials> {
        extract_history(data, cik, day).map(|h| h.latest)
    }

    #[test]
    fn weaker_growth_year_uses_only_reported_data_and_matching_periods() {
        let annual = |values: [i32; 3]| {
            let rows: Vec<_> = values
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let y = 2023 + i;
                    json!({"start":format!("{y}-01-01"),"end":format!("{y}-12-31"),
                    "filed":format!("{}-02-01",y+1),"val":v,"form":"10-K"})
                })
                .collect();
            json!({"units":{"USD":rows}})
        };
        let mut data = json!({"cik":8,"facts":{"us-gaap":{
            "Revenues":annual([100,120,180]),"NetIncomeLoss":annual([4,12,9]),
            "NetCashProvidedByUsedInOperatingActivities":annual([10,15,30])}}});
        let day: NaiveDate = "2026-03-01".parse().unwrap();
        let floor = |data: &Value, date| checked_history(data, 8, date).unwrap().growth_floor;
        let v = floor(&data, day).unwrap();
        assert!((v[0] - 0.20).abs() < 1e-9);
        assert_eq!([v[1], v[2]], [-0.25, 0.5]);
        let income = &mut data["facts"]["us-gaap"]["NetIncomeLoss"]["units"]["USD"];
        income
            .as_array_mut()
            .unwrap()
            .push(json!({"form":"10-K/A","filed":"2026-03-01",
            "start":"2023-01-01","end":"2023-12-31","val":-1}));
        assert_eq!(floor(&data, day).unwrap(), v);
        assert!(floor(&data, day.succ_opt().unwrap()).is_none());
        data["facts"]["us-gaap"]["Revenues"]["units"]["USD"][0]["val"] = 3.into();
        assert!(floor(&data, day).is_none());
        data["facts"]["us-gaap"]["Revenues"] = annual([100, 120, 180]);
        data["facts"]["us-gaap"]["NetIncomeLoss"]["units"]["USD"][0]["end"] = "2023-12-30".into();
        assert!(floor(&data, day).is_none());
        for v in data["facts"]["us-gaap"]
            .as_object_mut()
            .unwrap()
            .values_mut()
        {
            v["units"]["USD"][0]["start"] = "2022-01-01".into();
            v["units"]["USD"][0]["end"] = "2022-12-31".into();
        }
        assert!(floor(&data, day).is_none());
    }
    #[test]
    fn shared_issuer_preserves_identity_even_if_statement_is_missing() {
        let ids = BTreeMap::from([("X-A".into(), 1), ("X-B".into(), 1)]);
        let names = ["X.A".into(), "X.B".into(), "OTHER".into()];
        let mut requests = 0;
        let files = gather(&names, Some(&ids), |_| {
            requests += 1;
            Err("request failed")
        });
        assert_eq!(requests, 1);
        assert_eq!(files.issuers["X.A"], files.issuers["X.B"]);
        assert_eq!(files.unavailable["X.B"], "request failed");
        assert_eq!(
            files.unavailable["OTHER"],
            "No unique SEC issuer for ticker"
        );
        assert!(files.financials.is_empty());
        let down = gather(&names, None, |_| unreachable!());
        assert_eq!(down.unavailable.len(), 3);
        assert!(down.issuers.is_empty());
    }
    #[test]
    fn inclusive_revenue_requires_an_earlier_filing_and_a_comparable_prior_year() {
        let old = json!({"start":"2024-01-01","end":"2024-12-31","filed":"2025-02-01","form":"10-K","val":50});
        let new = json!({"start":"2025-01-01","end":"2025-12-31","filed":"2026-02-01","form":"10-K","val":100});
        let tag = "RevenueFromContractWithCustomerIncludingAssessedTax";
        let mut data = json!({"cik":1,"facts":{"us-gaap":{
            "Revenues":{"units":{"USD":[old]}},(tag):{"units":{"USD":[new]}},
            "NetIncomeLoss":{"units":{"USD":[new]}},"NetCashProvidedByUsedInOperatingActivities":{"units":{"USD":[new]}}
        }}});
        let day = "2026-02-01".parse::<NaiveDate>().unwrap();
        assert!(extract(&data, 1, day).is_none());
        let result = extract(&data, 1, day.succ_opt().unwrap()).unwrap();
        assert!(result.used_tax_inclusive_revenue);
        assert!(result.revenue_growth_pct.is_none());
        data["facts"]["us-gaap"][tag]["units"]["USD"] = json!([old, new]);
        assert_eq!(
            extract(&data, 1, day.succ_opt().unwrap())
                .unwrap()
                .revenue_growth_pct,
            Some(100.)
        );
        data["facts"]["us-gaap"]["Revenues"]["units"]["USD"] = json!([old, new]);
        assert!(
            !extract(&data, 1, day.succ_opt().unwrap())
                .unwrap()
                .used_tax_inclusive_revenue
        );
    }

    #[test]
    fn partial_contract_revenue_cannot_support_an_annual_margin() {
        let line = json!({"units":{"USD":[{"start":"2025-01-01","end":"2025-12-31","filed":"2026-02-13","val":1562,"form":"10-K"}]}});
        let mut data = json!({"cik":9,"facts":{"us-gaap":{"RevenueFromContractWithCustomerExcludingAssessedTax":line,"NetIncomeLoss":line,"NetCashProvidedByUsedInOperatingActivities":line}}});
        data["facts"]["us-gaap"]["NetIncomeLoss"]["units"]["USD"][0]["val"] = json!(2211);
        assert!(
            checked(&data, 9, "2026-12-11".parse().unwrap())
                .unwrap_err()
                .contains("Revenue scope")
        );
    }
    #[test]
    fn cutoff_and_matching_period() {
        let line = json!({"units":{"USD":[
            {"start":"2024-01-01","end":"2024-12-31","filed":"2025-02-01","val":80,"form":"10-K"},
            {"start":"2025-01-01","end":"2025-12-31","filed":"2026-02-01","val":100,"form":"10-K"},
            {"start":"2025-01-01","end":"2025-12-31","filed":"2026-12-11","val":-10,"form":"10-K/A"}
        ]}});
        let mut data = json!({"cik":12,"facts":{"us-gaap":{"Revenues":line,"NetIncomeLoss":line,"NetCashProvidedByUsedInOperatingActivities":line}}});
        let day = "2026-12-11".parse::<NaiveDate>().unwrap();
        let f = extract(&data, 12, day).unwrap();
        assert!(f.profitable());
        assert!(f.valuation(0.).is_none());
        let v = f.valuation(2000.).unwrap();
        assert!((v.annual_earnings_yield_pct - 5.).abs() < 1e-9);
        assert!((v.annual_operating_cash_to_market_cap_pct - 5.).abs() < 1e-9);
        assert_eq!(f.revenue_growth_pct, Some(25.));
        assert!(
            !extract(&data, 12, day.succ_opt().unwrap())
                .unwrap()
                .profitable()
        );
        for tag in ["Revenues", "NetIncomeLoss"] {
            let entries = data["facts"]["us-gaap"][tag]["units"]["USD"]
                .as_array_mut()
                .unwrap();
            entries.extend([
                json!({"start":"2025-07-01","end":"2025-09-30","filed":"2025-11-10","form":"10-Q","val":40}),
                json!({"start":"2026-07-01","end":"2026-09-30","filed":"2026-11-10","form":"10-Q","val":50}),
                json!({"start":"2026-01-01","end":"2026-09-30","filed":"2026-11-11","form":"10-Q","val":150}),
                json!({"start":"2026-07-01","end":"2026-09-30","filed":"2026-12-11","form":"10-Q/A","val":5}),
            ]);
        }
        let q = extract(&data, 12, day).unwrap().newer_quarter.unwrap();
        assert_eq!(q.revenue_growth_yoy_pct, Some(25.));
        assert_eq!(q.prior_year_net_income_usd, Some(40.));
        assert!((q.net_income_usd - 50.).abs() < 1e-9);
        data["facts"]["us-gaap"]["NetIncomeLoss"]["units"]["USD"][4]["val"] = json!(70);
        assert!(checked(&data, 12, day).unwrap().newer_quarter.is_none());
        data["facts"]["us-gaap"]["NetIncomeLoss"] = Value::Null;
        assert!(extract(&data, 12, day).is_none());
    }
}
