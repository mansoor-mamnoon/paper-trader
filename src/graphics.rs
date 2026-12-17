//! Data graphics for GitHub and Pages, rendered from the same ledger as the API.
use crate::{portfolio::Plan, store::State};
use std::fmt::Write;

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn snapshot(state: &State, day: &str) -> String {
    let equity = state.equity();
    let invested = if equity > 0. {
        (1. - (state.cash + state.dividends.value()) / equity) * 100.
    } else {
        0.
    };
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" role="img" viewBox="0 0 920 158">
<title>Paper portfolio for {}</title><rect width="920" height="158" rx="14" fill="#10151f"/>
<g font-family="Arial,sans-serif" fill="#ffffff"><text x="26" y="31" font-size="15" font-weight="bold" fill="#ffe14d">PAPER ACCOUNT   /   {}</text>
<text x="894" y="31" font-size="14" text-anchor="end">{} stocks held · {} orders queued</text>"##,
        escape(day),
        escape(day),
        state.positions.len(),
        state.pending.len()
    );
    for (i, (label, value)) in [
        ("EQUITY", format!("${equity:.2}")),
        ("INVESTED", format!("{invested:.2}%")),
        ("CASH", format!("${:.2}", state.cash)),
        (
            "SPY REFERENCE",
            state
                .benchmark_value
                .map_or_else(|| "—".into(), |b| format!("${b:.2}")),
        ),
    ]
    .iter()
    .enumerate()
    {
        let x = 26 + 223 * i;
        let _ = write!(
            svg,
            r##"<text x="{x}" y="71" font-size="13" fill="#b6c6e2">{label}</text><text x="{x}" y="111" font-size="33" font-weight="bold">{value}</text>"##
        );
    }
    let _ = write!(
        svg,
        r##"</g><rect x="26" y="133" rx="3" width="868" height="6" fill="#495465"/><rect x="26" y="133" rx="3" width="{:.2}" height="6" fill="#ffe14d"/></svg>"##,
        8.68 * invested.clamp(0., 100.)
    );
    svg
}

pub fn allocation(plan: &Plan) -> String {
    let mut rows: Vec<_> = plan
        .targets
        .iter()
        .filter(|t| t.target_bps + t.current_bps > 0)
        .collect();
    rows.sort_by_key(|t| std::cmp::Reverse(t.target_bps));
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" role="img" viewBox="0 0 800 {}"><title>Current and proposed weights as percentages of account equity</title>
<rect width="100%" height="100%" fill="white"/>
<g font-family="Arial,sans-serif" font-size="15" fill="#10151f">
<text x="4" y="20">Stock</text><text x="108" y="20">Strategy</text><text x="271" y="20" text-anchor="end">Held</text><text x="669" y="20" text-anchor="end">Target</text><text x="703" y="20">Action</text>"##,
        40 + rows.len() * 36
    );
    let max = rows
        .iter()
        .map(|t| t.current_bps.max(t.target_bps))
        .max()
        .unwrap_or(1)
        .max(1);
    for (i, t) in rows.iter().enumerate() {
        let scale = |n| 300. * f64::from(n) / f64::from(max);
        let ink = match t.target_bps.cmp(&t.current_bps) {
            std::cmp::Ordering::Greater => "#087f45",
            std::cmp::Ordering::Less => "#b4382e",
            std::cmp::Ordering::Equal => "#44505f",
        };
        let _ = write!(
            out,
            r##"<g transform="translate(0,{})"><text x="4" y="22" font-weight="bold">{}</text><text x="108" y="22">{}</text>
<text x="271" y="22" text-anchor="end">{:.2}%</text><rect x="289" y="7" height="7" width="{:.2}" fill="#a3b3c9"/>
<rect x="289" y="17" height="9" width="{:.2}" fill="#152338"/>
<text x="669" y="22" text-anchor="end" font-weight="bold">{:.2}%</text><text x="703" y="22" fill="{ink}" font-weight="bold">{}</text></g>"##,
            32 + i * 36,
            escape(&t.choice.symbol),
            escape(&t.choice.sleeve),
            f64::from(t.current_bps) / 100.,
            scale(t.current_bps),
            scale(t.target_bps),
            f64::from(t.target_bps) / 100.,
            escape(&t.action)
        );
    }
    out.push_str("</g></svg>");
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn dynamic_values_are_escaped() {
        let svg = super::snapshot(&crate::store::State::default(), "<day&>");
        assert!(svg.contains("&lt;day&amp;&gt;") && svg.contains("$1000.00"));
    }
}
