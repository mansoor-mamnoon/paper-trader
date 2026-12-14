# Testing the stock screen

## Protocol recorded before the first run

The question is whether persistent strength offers useful evidence beyond recent attention. Use [dated S&P 500 memberships](https://github.com/fja05680/sp500/tree/a2430f2af0c79ddf0748e91de11bdeb1616ab5a7) and daily USD bars from the same provider as the desk. Membership is carried forward from the last available observation. Use January 2018 through December 2022 for development. Reserve January 2023 through August 2026 for a separate chronological check. Report both, including losses.

At each month end, calculate trailing 12-month and 6-month returns ending 21 sessions earlier, relative to SPY. Average those two differences and divide by daily volatility over the last 63 sessions, with a volatility floor. This is a hypothesis inspired by [Kenneth French's prior-month exclusion](https://mba.tuck.dartmouth.edu/pages/Faculty/ken.French/Data_Library/det_10_port_form_pr_12_2.html). It reduces the influence of a recent news spike. Require positive relative strength and a close above the trailing 200-session mean. Avoid entries immediately after a gain of at least 5%. Rank, then choose up to 12 stocks, skipping names with daily correlation above 0.75 to an earlier pick. Use equal dollar targets. Leave missing slots in cash. No shorting or borrowing.

Compare with SPY and a mechanical control buying the 12 largest one-day gainers among the same available names. Rebalance at the following session's open. Include distributions, charge 20 basis points per traded dollar and stress at 50. Report drawdown and turnover. Where prices disappear during a holding, record the loss and count it. Report unavailable histories. Downloaded histories can omit delisted stocks, contain ticker changes or reflect restatements. These biases limit interpretation even with historical membership.

The test isolates stock selection. It cannot reproduce the past decisions of a modern language model, the desk's exact intraday windows or a fully investable index. Evaluate the funded policy separately on forward observations from the saved ledger. Keep prior accounting history and historical ballots. No reported test can guarantee future excess returns.

## First result

[Machine-readable data](screen-study.json) include 104 monthly decisions. The lagged screen returned 2.86% annualized versus 8.90% for SPY during development. In the later panel, it returned 23.88% versus 21.87% with a deeper 28.36% drawdown versus 18.31%. Raising one-way costs to 50 basis points reduced its later annualized return to 19.30%. Selecting the prior day's biggest gainers trailed SPY in both panels. The trend result is too fragile to justify deploying it alone.

The experiment counts an initial purchase cost on SPY. It holds distributions in cash until a rebalance. SPY has no subsequent rebalance. The periods reset independently. Historical price data are incomplete. Available observations covered 85.5% and 95.0% of possible stock-months. No selected stock triggered the missing-quote loss convention. This is a price-screen experiment only.

## Follow-up hypothesis

A turnover buffer can reduce forced sales of recent winners. Keep an existing name while it remains among the top 36 eligible names, subject to correlation limits. Fill empty slots with the same original ranking. Compare on both disclosed periods, including the 50 bp stress. Both periods are already visible. This follow-up is exploratory.

The buffer reduced later annual traded value from 12.55 to 7.07 times equity. Later annualized return was 28.74% at 20 bp and 26.04% at 50 bp. Earlier annualized return was 3.64% with a 46.51% drawdown. This is evidence to test lower turnover, with substantial regime risk. It is insufficient evidence of reliable outperformance.

Run `cargo run --release --locked -- study --cache /path/to/cache --fetch` once. Omit `--fetch` to repeat offline. Keep the cache unchanged for replication. The provider revises histories and the ten-year window rolls forward. The original snapshot had 578 usable histories out of 695, excluding SPY. The 117 unavailable names are listed in the result file.

## Robustness checks

Keep all existing rules and results. Run one continuous book through both periods, including positions carried into 2023. Compare the buffered screen with SPY with distributions reinvested at the ex-date close. Count wins across overlapping rolling 12-month periods. For a sensitivity check, resample paired monthly returns in six-month circular blocks, 5,000 times with a fixed seed. Report the middle 95% of differences in compound annual growth rates. These are retrospective diagnostics. They cannot correct selection bias, missing stocks or tuning on observed data.

| Period | Buffered screen | Higher costs | SPY reinvested | Rolling years ahead |
|---|---:|---:|---:|---:|
| 2018–2022 | 3.64% | 1.27% | 9.21% | 8 of 49 |
| Jan 2023–Aug 2026 | 28.74% | 26.04% | 22.32% | 24 of 33 |
| Continuous | 13.42% | 10.93% | 14.65% | 41 of 93 |

Returns are annualized, with one-way costs of 20 bp or 50 bp for the stock portfolios. The reinvested comparison uses the same 20 bp entry charge, followed by costless reinvestment at the ex-date close. Its maximum peak-to-trough loss was 33.70% over the continuous run, compared with 46.51% for the buffered screen. The unbuffered screen earned 11.18% and buying one-day winners earned 5.70% annualized.

The full-period screen lagged the reinvested proxy by 1.23 percentage points annually. The central 95% of the block resamples ranged from a deficit of 11.48 percentage points to an advantage of 10.31 points. The later window alone also spans zero. These data do not establish a dependable advantage. The continuous book carries its actual holdings into January 2023, so its return cannot be reconstructed by multiplying the two independent periods.
