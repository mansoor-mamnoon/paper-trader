//! Replay the December 11 cash review on the archived funded portfolio.
//! The last two responses never existed. Exercise synthetic approvals and
//! vetoes for those names only. No model, market prices or account writes.
use anyhow::{Context, Result, ensure};
use paper_trader::{
    llm::{Brain, Call},
    models::Agent,
    verify,
};
use serde_json::{Value, json};
use std::cell::Cell;

struct Recorded<'a> {
    calls: &'a [Value],
    index: Cell<usize>,
    approve: [bool; 2],
}
impl Brain for Recorded<'_> {
    fn model_name(&self, _: Agent) -> String {
        "archived test".into()
    }
    fn take_calls(&self) -> Vec<Call> {
        vec![]
    }
    fn ask(
        &self,
        agent: Agent,
        subject: &str,
        _: &str,
        user: &str,
        schema: &Value,
    ) -> Result<Value> {
        let i = self.index.get();
        let call = self.calls.get(i).context("unrecorded call")?;
        self.index.set(i + 1);
        ensure!(call["agent"] == agent.name() && call["subject"] == subject && call["ok"] == true);
        let mut answer = call["response"].clone();
        if agent == Agent::Reviewer && subject == "cash" {
            // Archived votes predate the basis field and declined everything.
            // Only their outcome matters to this allocation test.
            for vote in answer
                .as_object_mut()
                .context("invalid archived vote")?
                .values_mut()
            {
                *vote = json!({"approve":false,"basis":"downside","reason":"Archived veto."});
            }
            ensure!(schema["required"] == json!(["ABBV", "GILD", "KO", "MPC", "TGT"]));
            let increases: Vec<Value> = serde_json::from_str(
                user.rsplit_once("\nIncreases ")
                    .context("missing proposed increases")?
                    .1,
            )?;
            for row in increases {
                let key = row["symbol"].as_str().context("missing symbol")?;
                ensure!(
                    row["extra_bps"] == self.calls[i - 1]["response"][key]["extra_bps"],
                    "prematurely clipped {key}"
                );
            }
            for (s, approve) in ["MPC", "TGT"].into_iter().zip(self.approve) {
                ensure!(answer.get(s).is_none());
                answer[s] = json!({"approve":approve,"basis":"downside","reason":"Synthetic decision for the cash allocation test."});
            }
        }
        Ok(answer)
    }
}

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .context("supply the archived December 11 database")?;
    let data: Value =
        serde_json::from_str(include_str!("../docs/review-replay-cost-2026-12-11.json"))?;
    // Every recorded cash purchase was declined. The final weights are
    // exactly the ones entering that pass. Keep the earlier vetoes intact.
    let mut plan: paper_trader::portfolio::Plan = serde_json::from_value(data["plan"].clone())?;
    let calls = data["verdicts"].as_array().context("missing votes")?;
    let cash = &calls[calls
        .iter()
        .position(|c| c["subject"] == "cash")
        .context("missing cash vote")?..];
    ensure!(
        cash.len() == 2
            && cash[1]["response"]
                .as_object()
                .context("missing audit")?
                .values()
                .all(|v| v["approve"] == false)
    );
    plan.cash_reviewed = false;
    plan.constraints.retain(|s| !s.contains("bp declined."));
    for (approve, left) in [
        ([false, false], 1681),
        ([true, false], 1302),
        ([false, true], 741),
        ([true, true], 362),
    ] {
        let model = Recorded {
            calls: cash,
            index: Cell::new(0),
            approve,
        };
        let output = verify::audit_cash(&path, "2026-12-11", &model, plan.clone())?;
        ensure!(model.index.get() == model.calls.len() && output["plan"]["cash_bps"] == left);
        for original in data["plan"]["targets"]
            .as_array()
            .context("missing targets")?
        {
            let s = &original["choice"]["symbol"];
            let extra = if s == "MPC" && approve[0] {
                379
            } else if s == "TGT" && approve[1] {
                940
            } else {
                0
            };
            let new = output["plan"]["targets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["choice"]["symbol"] == *s)
                .context("lost target")?;
            ensure!(
                new["target_bps"] == original["target_bps"].as_u64().unwrap() + extra,
                "wrong weight for {s}"
            );
        }
        println!("Synthetic approvals {approve:?} leave {left} bp unallocated.");
    }
    Ok(())
}
