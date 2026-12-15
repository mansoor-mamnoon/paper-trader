# Does sustained growth improve stock selection?

## Protocol recorded before running the comparison

The [previous screen](COVERAGE.md) favored high margins and recent price strength. A company can qualify after one unusually good year. Test whether sustained improvements in sales, earnings and operating cash give better results. The market periods and earlier experiments are already visible. This is exploratory.

Use the [checked SEC archive](COVERAGE.md) and the same price histories and dated membership. For each decision, use only [reported facts](https://www.sec.gov/search-filings/edgar-application-programming-interfaces) filed strictly before that date. Require the latest three consecutive annual periods, 350 to 380 days apart, with positive revenue, net income and cash from operations in each. Exclude annual earnings above reported sales and never bridge the tax-inclusive and standard revenue series. Keep the previous rule requiring positive latest year-over-year sales growth, using a newer reported quarter when available. Keep the existing daily gap and one-stock-per-issuer checks.

For each metric calculate both annual percentage changes. Rank stocks by the lower of those two changes for sales, the lower change for earnings, and the lower change for operating cash. Equal-weight the three cross-sectional ranks. A single rebound from a small base cannot dominate both years. A weak year can still reflect accounting timing or acquisitions. This score does not measure per-share growth or the price paid.

Run the primary rule quarterly. Compare it with the previous four-factor rule on exactly the same eligible issuers to isolate the cost of imposing the history requirement. Report the previous unrestricted rule, SPY with dividends reinvested, and the lagged price rank on this sample. Also report the three growth ranks plus the lagged price rank at equal weights. Keep the primary rule fixed regardless of which variant wins.

Carry over the [quarterly protocol](QUALITY.md). Use twelve equal slots, retain qualifying incumbents in the top 36, skip correlations above 0.75, trade at the following open and charge 20 bp each way. Include monthly rebalancing, 50 bp costs, one- and two-month schedule shifts, issuer coverage, turnover, drawdown, rolling-year wins, paired six-month block resampling and single-stock exclusions. Report 2018–22, January 2023–August 2026, the continuous run and the short extension to December 11. Without both independent periods beating SPY at baseline costs, do not advance this rule as a new source of candidates. Passing that check would still require forward testing.

These are historical selection experiments. Past ballots and queued trades stay unchanged.
