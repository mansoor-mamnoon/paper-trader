# Does sustained growth improve stock selection?

## Protocol recorded before running the comparison

The [previous screen](COVERAGE.md) favored high margins and recent price strength. A company can qualify after one unusually good year. Test whether sustained improvements in sales, earnings and operating cash give better results. The market periods and earlier experiments are already visible. This is exploratory.

Use the [checked SEC archive](COVERAGE.md) and the same price histories and dated membership. For each decision, use only [reported facts](https://www.sec.gov/search-filings/edgar-application-programming-interfaces) filed strictly before that date. Require the latest three consecutive annual periods, 350 to 380 days apart, with positive revenue, net income and cash from operations in each. Exclude annual earnings above reported sales and never bridge the tax-inclusive and standard revenue series. Keep the previous rule requiring positive latest year-over-year sales growth, using a newer reported quarter when available. Keep the existing daily gap and one-stock-per-issuer checks.

For each metric calculate both annual percentage changes. Rank stocks by the lower of those two changes for sales, the lower change for earnings, and the lower change for operating cash. Equal-weight the three cross-sectional ranks. A single rebound from a small base cannot dominate both years. A weak year can still reflect accounting timing or acquisitions. This score does not measure per-share growth or the price paid.

Run the primary rule quarterly. Compare it with the previous four-factor rule on exactly the same eligible issuers to isolate the cost of imposing the history requirement. Report the previous unrestricted rule, SPY with dividends reinvested, and the lagged price rank on this sample. Also report the three growth ranks plus the lagged price rank at equal weights. Keep the primary rule fixed regardless of which variant wins.

Carry over the [quarterly protocol](QUALITY.md). Use twelve equal slots, retain qualifying incumbents in the top 36, skip correlations above 0.75, trade at the following open and charge 20 bp each way. Include monthly rebalancing, 50 bp costs, one- and two-month schedule shifts, issuer coverage, turnover, drawdown, rolling-year wins, paired six-month block resampling and single-stock exclusions. Report 2018–22, January 2023–August 2026, the continuous run and the short extension to December 11. Without both independent periods beating SPY at baseline costs, do not advance this rule as a new source of candidates. Passing that check would still require forward testing.

These are historical selection experiments. Past ballots and queued trades stay unchanged.

## Results

**Rejected for candidate selection.** The quarterly rule trailed SPY in both periods and the prior rank on the same companies. It led in 31 of 93 overlapping one-year periods and traded 2.51 times equity annually. Removing one of the 92 selected stocks at a time produced annualized returns ranging from 11.04% without HWM to 13.85% without SNPS. All 92 results lagged SPY. The middle 95% of paired block resamples ranged from −9.64 to +4.71 percentage points of annualized excess.

The first three return columns are annualized. The final column is cumulative from August 31 through December 11, 2026 with August membership frozen. Each period starts independently. The continuous portfolio carries its positions across the split.

| Quarterly rule unless indicated | 2018–22 | Jan 2023–Aug 2026 | Continuous | Worst drawdown | Extension |
|---|---:|---:|---:|---:|---:|
| Sustained growth | 8.28% | 16.66% | 11.95% | 34.02% | −0.22% |
| 50 bp per side | 7.45% | 15.76% | 11.11% | 34.40% | −0.33% |
| Monthly | 8.83% | 11.61% | 10.28% | 32.21% | −8.80% |
| Shift one month | 3.62% | 19.39% | 10.29% | 37.72% | −9.64% |
| Shift two months | 9.17% | 8.10% | 9.59% | 32.16% | −5.24% |
| Sustained growth plus price | 6.18% | 16.03% | 10.32% | 35.04% | −7.40% |
| Price on same stocks | 2.33% | 19.95% | 9.76% | 40.24% | −9.13% |
| Quality on same stocks | 8.87% | 17.78% | 12.92% | 33.29% | −5.45% |
| Prior quality rule | 6.39% | 26.13% | 14.37% | 33.36% | −14.72% |
| SPY reinvested | 9.21% | 22.32% | 14.65% | 33.70% | −7.82% |

The shorter sample explains some of the gap. Of 52,424 potential company-months, 40,450 matched current annual reports and 32,820 met the history requirements. After growth, daily price and duplicate issuer checks, 24,773 qualified. Requiring that history alone lowered the old rank's continuous return by 1.46 percentage points, then changing the rank cost another 0.96 points using unrounded returns. These differences describe this path and do not establish causation. The extension's relative gain is far too short to reverse the decision.

Reproduce with `cargo run --release --locked --offline -- persistence --cache PATH` using the [quality archive](QUALITY.md). The [full results](persistence.json) contain the selections, annual returns, controls, exclusions and diagnostics. Every quarterly selection of the prior unrestricted rule matched the previous study. The original quality command reproduced its published JSON byte for byte. No held position triggered a missing-mark loss. Delisted companies, current issuer mappings, historical revisions and absent sector limits still constrain interpretation.
