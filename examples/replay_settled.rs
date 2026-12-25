//! Replay a missed evening without editing its checkpoint or posting any fills.
use anyhow::{Result, ensure};
use paper_trader::{
    desk, llm::LocalBrain, progress, replay::AsOf, sentiment::FinBert, site, store::Store, verify,
};
use std::path::Path;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    ensure!(
        args.len() == 4,
        "usage: replay_settled CHECKPOINT DAY NEW_DIRECTORY"
    );
    let (source, day, out) = (&args[1], &args[2], Path::new(&args[3]));
    std::fs::create_dir(out)?;
    let path = out.join("account.sqlite");
    std::fs::copy(source, &path)?;
    let db = path.to_str().unwrap();
    progress::enable(std::time::Duration::from_secs(60));
    {
        let store = Store::open(db)?;
        let feed = AsOf::from_settlement(&store, day)?;
        let brain = LocalBrain::from_env()?;
        let reader = FinBert::load()?;
        let report = desk::run_with(&store, Some(&brain), Some(&reader), &feed, feed.cutoff, 0.)?;
        ensure!(
            report.day == *day && report.research.plan.is_some(),
            "incomplete replay"
        );
        site::export(&store, out.join("site").to_str().unwrap())?;
    }
    let result = verify::validate(db, Some(day), Some(source))?;
    std::fs::write(
        out.join("verification.json"),
        serde_json::to_vec_pretty(&result)?,
    )?;
    println!(
        "Verified isolated replay for {day} using {}",
        result["providers"]
    );
    Ok(())
}
