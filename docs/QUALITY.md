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

## Follow-up

[Expanding the issuer and sales lookup](COVERAGE.md) changed the results materially. The numbers below preserve the original archive and parser. Use revision `4ec6ee2` for the legacy comparison. The current parser also checks suspicious revenue denominators.

## Reproduction

Use the price cache from the [monthly study](RESEARCH.md). Run `cargo run --release --locked -- filings --cache PATH` with a valid SEC research contact in `SEC_CONTACT`. The manual **Archive reported financials** workflow also produces these files. Extract its JSON files into `PATH/sec/`. The downloader skips valid files already on disk. It records the tags needed by the shared Rust parser and keeps amendments with their filing dates. Keep the same cache for subsequent runs.

Run `cargo run --release --locked --offline -- quality --cache PATH` without network access. The archive needs daily prices through December 11 and sufficient earlier bars for 253 matched sessions before January 2018. The test checks for over 250 aligned histories and at least 100 companies with dated records each month. An incomplete download should never silently report a full test. The price provider's rolling window and later data revisions can change the result.

## Results

**The primary rule failed to beat the benchmark.** In the continuous run, trading quarterly reduced annual traded value by 37.3% relative to trading the same ranks monthly. The annualized return improved by 0.52 percentage points, leaving a 2.63-point deficit against SPY with distributions reinvested. The results are for mechanical selection rules. The agents did not make these historical decisions.

| Rule | 2018–22 | Jan 2023–Aug 2026 | Continuous | Worst continuous drawdown | Annual traded value / equity |
|---|---:|---:|---:|---:|---:|
| Quarterly four-rank rule | 8.62% | 17.60% | 12.02% | 33.39% | 2.94 |
| Same rule at 50 bp | 7.65% | 16.57% | 11.04% | 33.39% | 2.93 |
| Same rule monthly | 9.55% | 14.56% | 11.51% | 30.76% | 4.69 |
| Quarterly shifted one month | 5.50% | 18.21% | 10.40% | 35.53% | 2.85 |
| Quarterly shifted two months | 10.16% | 22.50% | 14.94% | 31.59% | 2.59 |
| Quarterly price rank on qualifying businesses | 2.15% | 31.55% | 13.55% | 42.14% | 4.09 |
| Quarterly original price screen | 1.67% | 21.08% | 9.43% | 42.21% | 4.42 |
| SPY with reinvested distributions | 9.21% | 22.32% | 14.65% | 33.70% | 0.12 |

The first three numeric columns are annualized returns. Each period starts independently. The rule was ahead in 33 of 93 overlapping rolling years. The central 95% of the paired six-month block resamples ranged from −10.18 to +5.32 percentage points of annualized difference. This is a sensitivity check on a single historical path.

The two-month shift led by only 0.29 percentage points. Selecting this calendar after reading the results would bias the estimate. The one-month shift incurred one missing-price loss under the conservative total-loss convention. The primary rule incurred none and held 12 stocks at every quarterly allocation. Excluding each of its 85 distinct stocks individually produced annualized returns from 10.03% without AVGO to 14.91% without BIIB. This includes the effect of replacement choices.

From the August 31 close through December 11, 2026, the primary rule lost 13.77% versus a 7.82% loss for SPY. Every reported variation trailed SPY during this short continuation. These are cumulative figures with August membership frozen. No new allocation rule was promoted.

### Coverage

The [archive job](https://github.com/mansoor-mamnoon/paper-trader/actions/runs/49221088492) saved 467 issuer files from 695 tickers. The directory did not unambiguously identify 207 and 21 requests failed. Of 578 available price histories, 464 had an associated issuer file. The simulation could pair 33,545 of 52,424 month-end index memberships with both a price signal and available financials. Of those, 23,900 passed the growth, profitability and daily price rules. Paired coverage was 58.4% in the earlier period and 71.6% later. These omissions may change the apparent advantage of a rule. The [machine-readable result](quality-study.json) records all primary selections, issuer gaps, controls, calendar checks and exclusions.
