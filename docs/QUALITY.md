# Quarterly stock study

## Design recorded before the first run

Can a lower-turnover mix of business quality and growth improve on the monthly price screen? Run all comparisons on the same three periods as the [price test](RESEARCH.md). Those price results are already known. This is exploratory. Keep the published price test unchanged.

The starting universe is historical index membership with matched daily stock and SPY bars. Use [SEC Company Facts](https://www.sec.gov/search-filings/edgar-application-programming-interfaces) and the same annual and quarterly filing parser as the agent desk. Exclude filings on or after each decision date. Select the latest available values for each period, including amendments only after their filing dates. Positive annual sales, net income and operating cash flow are required. Use the latest reported quarterly year-over-year sales growth when available, otherwise annual sales growth. Require positive growth. Skip a stock at a daily gain of 5% or more or a loss of 8% or more.

Rank the remaining stocks on annual net margin, annual operating cash flow divided by annual revenue, sales growth, and the existing volatility-scaled lagged price signal. Give the four ranks equal weight. Higher wins. Break final ties alphabetically. Retain incumbents still in the top 36, subject to the 0.75 pair correlation limit. Target 12 equal-weight stocks. Hold unused slots in cash. Use the first session of January, April, July and October for execution, based on the previous session's close. Charge 20 bp each way and repeat at 50 bp.

Compare with SPY with reinvested distributions, the original buffered price screen on the same quarterly schedule, and a quarterly price ranking restricted to the same profitable, growing companies. Run two timing checks with the same initial entry but subsequent reviews shifted by one and two months. Record the monthly version of the same four-rank rule. Report the original quarterly result regardless of other variants. Keep all controls visible.

The SEC ticker directory is current. Excluding ambiguous issuers and missing histories introduces selection bias, particularly for acquisitions, delistings and renamed companies. Some businesses report incompatible tags. Financial companies and asset-light companies can have very different margins. The study has no historical sector assignments, ignores taxes and uses opening prices. It is a selection experiment, independent of funded agent votes. No historical winner automatically changes the pending account.

### Short extension and concentration check

The original price cache also includes September 1 through December 11, 2026. As a separate check, carry the continuous portfolios past the August 31 close with the final August membership frozen for new selections. Compare cumulative returns through December 11 without annualizing this short interval. The period includes dates already examined in the live account. It is neither blind nor a true forward record.

Measure dependence on individual winners by excluding each stock that the continuous quarterly rule selected, one at a time, and replaying every allocation without that stock through August 31. Report the range of realized annualized growth rates across those exclusions. Do not use this test to screen out particular stocks. It measures fragility, including changes to subsequent decisions.

## Reproduction

Use the price cache from the [monthly study](RESEARCH.md). Run `cargo run --release --locked -- filings --cache PATH` with a valid SEC research contact in `SEC_CONTACT`. The manual **Archive reported financials** workflow also produces these files. Extract its JSON files into `PATH/sec/`. The downloader skips valid files already on disk. It records the tags needed by the shared Rust parser and keeps amendments with their filing dates. Keep the same cache for subsequent runs.

Run `cargo run --release --locked --offline -- quality --cache PATH` without network access. The archive needs daily prices through December 11 and sufficient earlier bars for 253 matched sessions before January 2018. The test checks for over 250 aligned histories and at least 100 companies with dated records each month. An incomplete download should never silently report a full test. The price provider's rolling window and later data revisions can change the result.
