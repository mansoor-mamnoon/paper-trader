# Large cash generators

## Protocol recorded before the return calculation

The [sustained growth experiment](PERSISTENCE.md) failed. Percentage growth can look impressive when a company starts from very little. Test a separate hypothesis about scale. Can a low-turnover basket of large cash-generating firms outperform after costs? This is a concentrated bet on scale. It can overpay for expensive shares and may load heavily on a few industries.

Keep exactly the [checked quality universe](COVERAGE.md) with positive latest reported growth, annual profit and operating cash. Use the same dates, exclusion of same-day filings, one share class per issuer, security filters, trading costs, next-open simulation, 12 equal slots, 36-stock retention range, correlation limit and 2018–2026 tests. Require only the original history length. Use the **smaller dollar amount of annual net income and annual operating cash flow** as the primary rank. This gives no extra credit for earnings beyond operating cash flow or for cash flow beyond reported profit. The score ignores valuation, share issuance and capital spending. It has no direct market price input.

Compare with the old four-factor rank on the same eligible names, the original price controls, and ranking by annual revenue alone to distinguish general company size from profits backed by operating cash. Run the same 50 bp cost stress, monthly version, starts shifted one and two months, paired block resampling, single-stock exclusions and short extension as the prior experiment. Preserve the primary result regardless of which control wins.

These are already observed market periods. Do not add this to candidate generation if either of the two independent periods trails SPY. For a positive initial result, check the 50 bp run, timing shifts and single-stock exclusions before assessing a prospective comparison. No result here authorizes a trade or a replay of historical votes.

## First result

The primary rule **failed both periods**. It reduced the size of the worst drawdown by 7.54 percentage points relative to SPY. It also gave up 2.06 points of annualized return. The smaller decline in the recent extension does not undo those results.

The [complete comparison](cash-leaders.json) includes each rebalance, each year and every single-stock exclusion. The first three return columns are annualized. The extension is cumulative from the August 31 close through December 11, 2026. Turnover counts both buys and sells as a multiple of equity per year.

| Rule | 2018–22 | Jan 2023–Aug 2026 | Continuous | Worst drawdown | Turnover | Extension |
|---|---:|---:|---:|---:|---:|---:|
| Earnings backed by cash | 7.98% | 19.18% | 12.59% | 26.16% | 1.83× | −1.36% |
| 50 bp each side | 7.34% | 18.59% | 11.97% | 26.16% | 1.83× | −1.39% |
| Monthly | 8.16% | 18.07% | 12.30% | 26.82% | 2.66× | −1.62% |
| Shift one month | 10.97% | 18.23% | 13.56% | 27.06% | 1.86× | −4.28% |
| Shift two months | 8.84% | 21.54% | 14.11% | 26.83% | 1.68× | −2.74% |
| Rank by revenue | 15.96% | 15.08% | 15.41% | 21.69% | 1.49× | +1.06% |
| Quality on the same stocks | 6.39% | 26.13% | 14.37% | 33.36% | 3.00× | −14.72% |
| Price on the same stocks | 2.67% | 25.30% | 11.72% | 41.64% | 4.25× | −12.38% |
| Price without financial filters | 1.67% | 21.08% | 9.43% | 42.21% | 4.42× | −9.25% |
| SPY reinvested | 9.21% | 22.32% | 14.65% | 33.70% | 0.12× | −7.82% |

On the continuous path the primary rule finished ahead in 46 of 93 overlapping years. The central 95% of block resamples spanned −7.60 to +3.20 percentage points of annualized excess. Excluding each of 45 selected companies separately produced 11.44% without GOOG through 13.53% without LMT. No exclusion erased the deficit. All 35 quality control allocations matched the earlier study. Revenue and earnings can reflect different reporting scopes across industries. Only 28,029 of 52,424 possible company-months passed all filters. Current issuer mappings can favor survivors. The simulation omits historical sector caps, taxes, broker restrictions and intraday timing.

Reproduce with `cargo run --release --locked --offline -- cash-leaders --cache PATH` using the [checked archive](COVERAGE.md).

### Follow-up on the sales control

The sales control cleared SPY over the full sample but lagged substantially from January 2023. Repeat the complete stress battery on the identical sales ranking and verify that all 35 original allocations and all baseline returns match. Report how many exclusions still beat SPY. This comparison is prompted by the observed outcome. The later-period failure stands regardless of the other tests.

## Can we rely on the sales result?

**No.** All 35 quarterly allocations and all baseline returns matched the first comparison. The [sales stress tests](sales-control.json) beat SPY over the continuous period, including at 50 bp each way. Using unrounded returns, the advantage at that cost was only 24.5 basis points a year. Every variant trailed in the later period.

| Sales ranking | 2018–22 | Jan 2023–Aug 2026 | Continuous | Worst drawdown | Turnover | Extension |
|---|---:|---:|---:|---:|---:|---:|
| Quarterly | 15.96% | 15.08% | 15.41% | 21.69% | 1.49× | +1.06% |
| 50 bp each side | 15.34% | 14.60% | 14.90% | 21.69% | 1.49× | +0.93% |
| Monthly | 16.00% | 17.06% | 16.36% | 22.14% | 2.45× | +2.64% |
| Shift one month | 15.15% | 18.50% | 16.17% | 23.11% | 1.71× | −0.56% |
| Shift two months | 14.82% | 16.71% | 15.43% | 28.87% | 1.51× | +0.56% |
| SPY reinvested | 9.21% | 22.32% | 14.65% | 33.70% | 0.12× | −7.82% |

The baseline led in 51 of 93 overlapping one-year periods. The middle 95% of the six-month block resamples spanned −6.29 to +7.66 percentage points of annualized difference. Of 35 single-stock exclusions, 32 still led. Removing BA, GOOG or PG separately erased the advantage. The range ran from 14.27% without PG to 17.63% without CI. These are full replays with different later holdings, so the difference cannot all be attributed to the omitted company.

The sales rule beat SPY in every calendar year from 2018 to 2022. It led in only one of the next four years through August 2026, including the partial year. WMT and UNH appeared in all 35 quarterly portfolios. MCK appeared in 29. Repeated holdings tie the results to a small group of companies. For example, in 2022 the continuous portfolio lost 7.66% against SPY's 18.17% decline. From January to August 2026 it gained only 0.38% against SPY's 13.08%. The short September to December extension reversed that relative direction again. The evidence does not justify allocating money to the sales rule or selecting a preferred trading calendar after observing all the results.

To reproduce, add `--sales-control` to the `cash-leaders` command above. The command without this flag still reproduces the original comparison byte for byte.
