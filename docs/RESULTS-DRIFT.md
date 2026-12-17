# Do stocks continue to outperform after a favorable results announcement?

## Protocol written before calculating returns

Test whether the market reaction around a reported event helps pick individual stocks for the next month. The hypothesis comes from [research on returns around earnings announcements](https://citeseerx.ist.psu.edu/document?doi=3cb316e8f28bc359cbb92fe985c9011a2998198f&repid=rep1&type=pdf). This study uses a different portfolio, timing rule and data source. Both historical periods have already been used to study other strategies. Treat every result as exploratory.

Use [SEC submissions](https://www.sec.gov/search-filings/edgar-application-programming-interfaces) including available older partitions back to 2017. Require an original [Form 8-K with Item 2.02](https://www.sec.gov/files/form8-k.pdf#page=14). The reported event date can differ from an earnings release, especially for a filing with several items. Exclude amendments, missing dates, reports filed over seven calendar days after the event and filings dated on or after the signal close. Use the latest reported event known then, at most 100 calendar days old. Skip an incomplete reaction window. Never substitute a previous event because the latest one had an unfavorable reaction.

For each stock and SPY compute the two-session total return from the close before the event through the close after the event session. For a nontrading event date start with the next session. Subtract SPY's return from the stock's return. Require a positive difference. Use the original [price study](RESEARCH.md) membership and 253 aligned daily observations, at most one security per SEC issuer in alphabetical order. Exclude stocks up at least 5% or down at least 8% on the signal day. No additional fundamental screen.

Rank at month end by the excess reaction and trade at the next open. Reserve 12 equal slots. Prefer incumbents remaining in the top 36 and skip candidates with a 63-session return correlation above 0.75 to a prior pick. Keep unfilled slots in cash. Use the same cost and distribution conventions as the price study. Record shortfalls, coverage and missing-mark losses. Compare the following portfolios.

- Primary monthly signal with 20 bp one-way slippage. Repeat with 50 bp.
- The same signal without preferring incumbents.
- The same positive-reaction universe ranked by the original lagged price score, with the same retention and correlation rules.
- The initial primary basket held through the end of each period. Dividends accumulate as cash.
- The original buffered price screen and SPY with reinvested distributions.

Start independently in January 2018 and January 2023. End the first panel in December 2022 and the second in August 2026. Also carry the original holdings continuously through August 2026, then report the separate change through December 11 using frozen end-of-August membership. Show compound growth, turnover, drawdown, rolling 12-month wins and the middle 95% of 5,000 paired six-month block resamples. On the continuous panel replay after removing each primary pick in turn, including all subsequent portfolio decisions.

Do not promote the signal if it trails SPY in either panel, fails the higher-cost comparison, or owes its continuous advantage to one company. Meeting these checks would justify a prospective paper comparison only. The experiment omits sector limits, order constraints and taxes. It uses the existing historical simulator's ex-date dividend cash and next opening prices. Missing issuers and price histories, current identifier mapping, disclosure delays and the many strategies previously examined can bias results.

### What does an individual rebalance add?

The initial buy-and-hold comparison can be sensitive to the first twelve names. Before looking at the results, add a second comparison for each monthly decision after initial entry. Clone the exact portfolio at the previous close including cash. Keep it unchanged for one calendar month, including any distributions and missing-mark losses. Compare the changed and unchanged portfolios at that month's final close. Divide the dollar difference by the previous close's value. Count wins and losses, report the arithmetic mean, and keep each observation. This measures whether the typical rebalance helped immediately after costs. Longer effects can be different. The starting portfolios change every month, so these differences cannot be compounded into a strategy.

## Result

**Reject this rule.** It trailed SPY by 8.55 percentage points per year on the continuous path. The initial twelve stocks did better left alone. Trading the reaction basket also lagged ranking the same eligible stocks by the original lagged price signal. The [full replay](results-drift.json) preserves every decision date, the selected filing accessions and the monthly holding comparisons.

| Selection | 2018–22 | Jan 2023–Aug 2026 | Continuous | Worst drawdown | Annual trading / equity |
|---|---:|---:|---:|---:|---:|
| Positive results reaction | 0.70% | 14.82% | 6.10% | 42.12% | 9.22× |
| Same selections at 50 bp | −2.05% | 11.62% | 3.20% | 44.31% | 9.21× |
| No preference for incumbents | −0.53% | 16.34% | 6.40% | 42.97% | 10.66× |
| Lagged price rank among positive reactions | 6.87% | 18.75% | 11.61% | 43.10% | 9.09× |
| Hold initial twelve stocks | 4.90% | 12.22% | 14.60% | 45.03% | 0.12× |
| Original buffered price screen | 3.64% | 28.74% | 13.42% | 46.51% | 7.40× |
| SPY reinvested | 9.21% | 22.32% | 14.65% | 33.70% | 0.12× |

The first three return columns use compound annual growth. Drawdown and trading use the continuous path. The primary book beat SPY in 10 of 93 overlapping twelve-month windows. The middle 95% of block resamples ran from −15.55 to −0.28 percentage points of annualized excess. Removing one issuer at a time produced 256 portfolios. All trailed SPY, from 5.03% without DELL to 7.31% without EPAM. The separate August 31 to December 11 extension lost 6.71% against a 7.82% SPY decline.

After initial entry, **43 of 103** continuous monthly switches added value by month-end. The other 60 hurt. The arithmetic mean was −0.318 percentage points per month. The early and later independently initialized periods each averaged about −0.30 points. This evidence concerns this specific trading rule. It cannot determine whether the agent portfolio should rebalance daily or how an individual earnings release should affect a particular investment.

## Coverage and verification

The [archive run](https://github.com/mansoor-mamnoon/paper-trader/actions/runs/49997584070) collected 22,999 dated Item 2.02 events for 575 mapped issuers. These counts include records outside the trading window. Of 52,424 possible member-months, 46,943 had aligned histories, 46,132 had qualifying event dates and 22,668 passed the positive reaction and other filters. The primary rule filled all twelve slots every month. No continuous portfolio recorded a missing-mark loss. This does not solve selection bias from unavailable histories.

The independent [Rust audit](../examples/audit_drift.rs) reads raw price files and the membership CSV, checks which filing was public for every selected stock, recomputes the two-session reaction and solves for the after-cost portfolio by bisection. It verified 1,248 stock selections across 104 entries and 2,177 daily marks. One initial dollar ended at $1.6677407087 versus $3.2579140237 for SPY. The SPY and buffered price controls agreed with the earlier study for all three panels. The audit also reproduced every monthly hold difference. It rejected a nonmember substituted into the opening basket and an annual return inflated by ten basis points. The audit checks the selected evidence and account path. It does not independently establish the completeness of the SEC or price data.

## Reproduction

Use a fresh copy of the [original price cache](RESEARCH.md). The [frozen SEC dates](results-filings-2026-12-16.tar.gz) contain only the issuer map and filing metadata. Their SHA-256 is `e3930a4509d379ec0f894cfe35140a09551f1d9ecd73fddabe921f05b9278009`. Repeating the experiment with this archive and the original price files produced byte-identical results. Historical prices and identifiers can change between downloads.

For a fresh SEC collection, replace the extraction command with `cargo run --release --locked -- filings --results --cache PATH` or use the archive workflow's `results` input and place the JSON files in `PATH/results/`.

```sh
tar -xzf docs/results-filings-2026-12-16.tar.gz -C PATH
cargo run --release --locked --offline -- drift --cache PATH > replay.json
cargo run --locked --offline --example audit_drift -- PATH replay.json
```
