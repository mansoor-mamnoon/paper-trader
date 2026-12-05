//! Reconstruct December 3 settlement before reapplying that evening's recorded buy ballot.
use anyhow::{Context, Result, ensure};
use paper_trader::{broker, cash_mergers, market, store::Store};
use std::collections::BTreeMap;

fn main() -> Result<()> {
    let store = Store::open(
        &std::env::args()
            .nth(1)
            .context("pass a copy of the December 3 database")?,
    )?;
    let mut state = store.load()?;
    let at = state.last_at;
    let day = market::day_of(at);
    ensure!(
        day == "2026-12-03" && state.pending.len() == 4 && state.cash == 0.0,
        "unexpected starting account"
    );
    let mut subject = state.clone();
    subject.positions.retain(|s, _| s == "AES");
    let verified = cash_mergers::discover(&subject, &BTreeMap::new(), &day, at);
    ensure!(
        verified.mergers.len() == 1 && verified.mergers[0].symbol == "AES",
        "missing merger: {:?}",
        verified.problems
    );
    let entitlement = state.positions["AES"].quantity * verified.mergers[0].price;
    let tx = store.begin_settlement(&state)?;
    let mut ballot = std::mem::take(&mut state.pending);
    ensure!(ballot.remove("AES").is_some_and(|o| o.side == "SELL"));
    ensure!(["CRWD", "NET", "QNT"].iter().all(|s| {
        ballot
            .get(*s)
            .is_some_and(|o| o.side == "BUY" && o.at == at)
    }));
    broker::settle_with_mergers(&store, &mut state, &BTreeMap::new(), at, &verified.mergers)?;
    ensure!(state.cash == entitlement && !state.positions.contains_key("AES"));
    state.pending = ballot;
    store.save(&state)?;
    tx.commit()?;
    println!("December 3 funded cash {entitlement:.8}; restored three original buy instructions.");
    Ok(())
}
