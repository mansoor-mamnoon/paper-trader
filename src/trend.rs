//! Lagged strength and risk from completed, aligned sessions only.
use crate::{execution::date, market::Quote};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const HISTORY: usize = 253;
pub const CORRELATION: f64 = 0.75;
pub const GAP: f64 = 0.05;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Signal {
    pub score: f64,
    pub excess_12_1: f64,
    pub excess_6_1: f64,
    pub above_200: f64,
    pub volatility: f64,
    pub day_return: f64,
}
impl Signal {
    pub fn leader(&self) -> bool {
        self.score > 0. && self.above_200 > 0. && self.day_return < GAP
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Session {
    pub day: NaiveDate,
    pub open: f64,
    pub close: f64,
    pub dividend: f64,
}

/// The feed quotes historical OHLC and distributions in split-adjusted units.
/// Credit cash distributions only to shares held before that day's open.
pub fn series(q: &Quote, through: NaiveDate) -> Vec<Session> {
    let mut dividends = BTreeMap::new();
    for event in q.actions.iter().filter(|a| a.kind == "dividends") {
        *dividends.entry(date(event.date)).or_insert(0.) += event.amount.unwrap_or(0.);
    }
    q.bars
        .iter()
        .filter_map(|b| {
            let day = date(b.at);
            (day <= through && b.volume > 0. && b.close > 0. && b.open > 0.).then(|| Session {
                day,
                open: b.open,
                close: b.close,
                dividend: dividends.get(&day).copied().unwrap_or_default(),
            })
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Observation {
    pub signal: Signal,
    pub returns: Vec<f64>,
}

fn growth(bars: &[Session]) -> f64 {
    bars.windows(2)
        .map(|p| (p[1].close + p[1].dividend) / p[0].close)
        .product()
}

pub fn observe(stock: &[Session], index: &[Session], day: NaiveDate) -> Option<Observation> {
    let trailing = |bars: &[Session]| {
        let end = bars.partition_point(|b| b.day <= day);
        end.checked_sub(HISTORY).map(|start| start..end)
    };
    let s = &stock[trailing(stock)?];
    let b = &index[trailing(index)?];
    if b[252].day != day
        || s.iter().zip(b).any(|(a, i)| a.day != i.day)
        || b.windows(2).any(|p| p[0].day >= p[1].day)
    {
        return None;
    }
    let returns = s[189..]
        .windows(2)
        .map(|p| (p[1].close + p[1].dividend) / p[0].close - 1.)
        .collect::<Vec<_>>();
    let mean = returns.iter().sum::<f64>() / 63.;
    let vol = (returns.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / 62.).sqrt();
    let excess_12_1 = growth(&s[..=231]) - growth(&b[..=231]);
    let excess_6_1 = growth(&s[126..=231]) - growth(&b[126..=231]);
    let signal = Signal {
        score: f64::midpoint(excess_12_1, excess_6_1) / vol.max(0.01),
        excess_12_1,
        excess_6_1,
        above_200: s[252].close / (s[53..].iter().map(|v| v.close).sum::<f64>() / 200.) - 1.,
        volatility: vol * 252_f64.sqrt(),
        day_return: returns[62],
    };
    signal
        .score
        .is_finite()
        .then_some(Observation { signal, returns })
}

pub fn correlation(a: &Observation, b: &Observation) -> f64 {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (x, y) = (mean(&a.returns), mean(&b.returns));
    let (mut xy, mut xx, mut yy) = (0., 0., 0.);
    for (u, v) in a.returns.iter().zip(&b.returns) {
        xy += (u - x) * (v - y);
        xx += (u - x).powi(2);
        yy += (v - y).powi(2);
    }
    if xx * yy <= 1e-20 {
        0.
    } else {
        (xy / (xx * yy).sqrt()).clamp(-1., 1.)
    }
}

pub fn leaders(universe: &BTreeMap<String, Observation>, limit: usize) -> Vec<String> {
    with_buffer(universe, limit, |_| false)
}

pub fn with_buffer(
    universe: &BTreeMap<String, Observation>,
    limit: usize,
    held: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut ranked = universe
        .iter()
        .filter(|(_, o)| o.signal.leader())
        .collect::<Vec<_>>();
    ranked.sort_by(|a, b| b.1.signal.score.total_cmp(&a.1.signal.score));
    select(universe, ranked, limit, held)
}

pub(crate) fn select(
    universe: &BTreeMap<String, Observation>,
    mut ranked: Vec<(&String, &Observation)>,
    limit: usize,
    held: impl Fn(&str) -> bool,
) -> Vec<String> {
    let end = ranked.len().min(3 * limit);
    ranked[..end].sort_by_key(|(s, _)| !held(s));
    let mut picks = Vec::new();
    for (s, o) in ranked {
        if picks.len() == limit {
            break;
        }
        if picks
            .iter()
            .all(|p| correlation(o, &universe[p]) <= CORRELATION)
        {
            picks.push(s.clone());
        }
    }
    picks
}

#[cfg(test)]
mod tests {
    use super::*;
    fn series_for(slope: f64) -> Vec<Session> {
        let d: NaiveDate = "2024-01-01".parse().unwrap();
        (0..260)
            .map(|i| Session {
                day: d + chrono::Days::new(i),
                open: 100.,
                close: 100. + slope * i as f64,
                dividend: 0.,
            })
            .collect()
    }
    #[test]
    fn future_changes_cannot_change_a_rank_and_entries_do_not_chase_jumps() {
        let b = series_for(0.);
        let mut s = series_for(0.1);
        let d = b[252].day;
        let first = observe(&s, &b, d).unwrap();
        assert!(first.signal.leader());
        s[253].close *= 5.;
        assert_eq!(first.signal, observe(&s, &b, d).unwrap().signal);
        s[252].close *= 1.08;
        let spike = observe(&s, &b, d).unwrap();
        assert_eq!(first.signal.excess_12_1, spike.signal.excess_12_1);
        assert!(!spike.signal.leader());
        s.remove(120);
        assert!(observe(&s, &b, d).is_none());
    }
    #[test]
    fn duplicate_price_paths_get_one_slot() {
        let b = series_for(0.);
        let s = series_for(0.1);
        let o = observe(&s, &b, b[252].day).unwrap();
        assert!((correlation(&o, &o) - 1.).abs() < 1e-9);
        assert_eq!(
            leaders(
                &BTreeMap::from([("A".into(), o.clone()), ("B".into(), o)]),
                12
            ),
            ["A"]
        );
    }
}
