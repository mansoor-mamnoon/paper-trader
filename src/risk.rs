//! Risk and candidate evidence. The desk stores these inputs with each decision.
use crate::{
    market::Quote,
    portfolio::{self, Plan},
    trend::{self, Observation, Signal},
};
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Screen {
    pub day: String,
    pub evaluated: usize,
    pub leaders: Vec<String>,
    pub retained: Vec<String>,
    pub signals: BTreeMap<String, Signal>,
    pub correlated: BTreeMap<String, Vec<String>>,
}

impl Screen {
    pub fn build(
        quotes: &BTreeMap<String, Quote>,
        day: NaiveDate,
        held: &BTreeSet<String>,
    ) -> Result<Self> {
        let index = trend::series(quotes.get("SPY").context("missing SPY history")?, day);
        ensure!(
            index.len() >= trend::HISTORY && index.last().is_some_and(|b| b.day == day),
            "missing dated benchmark bars"
        );
        let universe: BTreeMap<String, Observation> = quotes
            .iter()
            .filter(|(s, q)| s.as_str() != "SPY" && q.is_stock())
            .filter_map(|(s, q)| {
                Some((
                    s.clone(),
                    trend::observe(&trend::series(q, day), &index, day)?,
                ))
            })
            .collect();
        ensure!(universe.len() >= 12, "insufficient aligned stock histories");
        let leaders = trend::with_buffer(&universe, 12, |s| held.contains(s));
        let retained = leaders
            .iter()
            .filter(|s| held.contains(*s))
            .cloned()
            .collect();
        let mut correlated = BTreeMap::<String, Vec<String>>::new();
        for (i, (s, a)) in universe.iter().enumerate() {
            for (t, b) in universe.iter().skip(i + 1) {
                if trend::correlation(a, b) > trend::CORRELATION {
                    correlated.entry(s.clone()).or_default().push(t.clone());
                    correlated.entry(t.clone()).or_default().push(s.clone());
                }
            }
        }
        Ok(Self {
            day: day.to_string(),
            evaluated: universe.len(),
            leaders,
            retained,
            signals: universe.into_iter().map(|(s, o)| (s, o.signal)).collect(),
            correlated,
        })
    }
    pub fn restrict(&mut self, names: &BTreeSet<String>) {
        self.signals.retain(|s, _| names.contains(s));
        self.correlated.retain(|s, list| {
            list.retain(|v| names.contains(v));
            names.contains(s) && !list.is_empty()
        });
    }
    /// The ceiling applies to new risk. Ordinary drift alone never forces a
    /// sale to a volatility limit. Hard name and sector limits still bind.
    pub fn ceiling(&self, s: &str) -> u32 {
        if self.day.is_empty() {
            return portfolio::NAME;
        }
        let Some(signal) = self.signals.get(s) else {
            return 0;
        };
        if signal.day_return >= trend::GAP || signal.day_return <= -0.08 {
            return 0;
        }
        let vol_limit = if signal.volatility >= 0.8 {
            500
        } else if signal.volatility >= 0.5 {
            800
        } else {
            portfolio::NAME
        };
        if self.correlated.contains_key(s) {
            vol_limit.min(1000)
        } else {
            vol_limit
        }
    }
    pub fn audit(&self, plan: &Plan, day: &str) -> Result<()> {
        if self.day.is_empty() {
            return Ok(());
        }
        ensure!(self.day == day, "stale screen");
        for t in &plan.targets {
            if t.target_bps > t.current_bps {
                let s = &t.choice.symbol;
                ensure!(
                    t.target_bps <= self.ceiling(s),
                    "ineligible or excessive increase for {s}"
                );
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_gap_or_incomplete_history_cannot_be_disguised_as_quality() {
        let mut screen = Screen {
            day: "2026-12-11".into(),
            ..Screen::default()
        };
        assert_eq!(screen.ceiling("A"), 0);
        screen.signals.insert(
            "A".into(),
            Signal {
                day_return: 0.05,
                score: 7.,
                volatility: 0.3,
                excess_12_1: 0.2,
                excess_6_1: 0.1,
                above_200: 0.2,
            },
        );
        assert_eq!(screen.ceiling("A"), 0);
        screen.signals.get_mut("A").unwrap().day_return = 0.03;
        assert_eq!(screen.ceiling("A"), 1500);
        screen.correlated.insert("A".into(), vec!["B".into()]);
        assert_eq!(screen.ceiling("A"), 1000);
        screen.signals.get_mut("A").unwrap().volatility = 0.81;
        assert_eq!(screen.ceiling("A"), 500);
    }
}
