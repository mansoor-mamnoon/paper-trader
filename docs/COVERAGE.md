# Filing coverage check

The [quarterly comparison](QUALITY.md) used the same list of issuers as cash-merger discovery. That mapping excludes a company if more than one listed security shares its SEC identifier. An issuer-wide statement can be used for analysis of each common share class. A security-specific redemption still requires the stricter check.

Before evaluating the new archive, keep the existing stock selection factors, periods, calendar shifts, thresholds, transaction costs and price cache fixed. For analysis, accept any ticker mapping to exactly one issuer. Where multiple symbols share a known company, keep one representative in the fundamental ranking, breaking ties alphabetically. Leave the original price-only control unchanged. Test the previously omitted tax-inclusive contract revenue tag as a separately identified fallback. Use it only when more current, and never compare tax-inclusive sales against another revenue basis for growth. Keep the prior experiment reproducible with its original files.

Report the impact on matched histories, company-months, annualized returns and drawdowns. Repeat the filing availability check for Friday's company list without rewriting its archived evidence or decisions. This exercise measures sensitivity to missing data. It cannot correct changes in ticker ownership or other selection bias.

## Expanded sample

The [December archive](https://github.com/mansoor-mamnoon/paper-trader/actions/runs/49222706923) saved 558 ticker files for 554 distinct SEC registrants. It found no usable identifier for 114 symbols and 27 requests failed. All 467 previous files matched on issuer ID and previously collected facts. Matched price histories with an issuer file increased from 464 to 554 out of 578. A file alone does not establish that a usable report existed at the decision date.

| Matched observations | Original | Expanded |
|---|---:|---:|
| 2018–22 | 58.4% | 73.1% |
| Jan 2023–Aug 2026 | 71.6% | 88.1% |
| Full period | 33,545 / 52,424 | 41,646 / 52,424 |
| Eligible rows after filters | 23,900 | 28,848 |

The [expanded results](quality-expanded.json) use the protocol above. For comparison, removing only the tax-inclusive tag from the expanded files matched 39,775 observations and earned 11.18% annualized. The revenue definition alone materially changed the holdings and returns.

## Additional check prompted by a filing

[Huntington's 2025 disclosure](https://www.sec.gov/Archives/edgar/data/49196/000004919626000015/R51.htm) shows why a larger sample can still mislead. Its $1.562 billion customer-contract figure covers part of noninterest income. Dividing $2.211 billion of company earnings by that amount produces a meaningless 142% margin. The company also reports [net interest income of $5.991 billion](https://www.sec.gov/Archives/edgar/data/49196/000119312526103202/hban_ars_2026.pdf#page=188).

Keep the expanded result above. Measure sensitivity to excluding cases where net earnings exceed reported sales, both for annual inputs and newer quarterly comparisons. This check is retrospective. It can discard real gains from other sources and still miss partial sales below that threshold. Do not select the rule on whether its returns improve.

## How much did the data matter?

The first three return columns are annualized. The final column shows cumulative returns from the August 31 close through December 11, 2026 using frozen August membership. Trading counts both directions as a multiple of equity. The baseline assumes 20 basis points each way. The two calendar periods start independently and the continuous book carries its existing stocks into 2023.

| Test | 2018–22 | Jan 2023–Aug 2026 | Continuous | Worst drawdown | Annual trading | Short extension |
|---|---:|---:|---:|---:|---:|---:|
| Original | 8.62% | 17.60% | 12.02% | 33.39% | 2.94× | -13.77% |
| Expanded | 11.17% | 19.91% | 14.00% | 34.00% | 3.08× | -17.45% |
| Expanded with margin check | 6.39% | 26.13% | 14.37% | 33.36% | 3.00× | -14.72% |
| Monthly with check | 8.27% | 22.74% | 14.41% | 31.87% | 5.10× | -17.80% |
| Quarterly at 50 bp with check | 5.41% | 25.02% | 13.35% | 33.82% | 2.99× | -14.86% |
| Shifted one month with check | 8.51% | 24.46% | 15.34% | 35.17% | 3.11× | -14.94% |
| Shifted two months with check | 6.43% | 24.27% | 13.31% | 31.97% | 2.92× | -12.46% |
| Price rank on qualifying stocks with check | 2.67% | 25.30% | 11.72% | 41.64% | 4.25× | -12.38% |
| Price screen only | 1.67% | 21.08% | 9.43% | 42.21% | 4.42× | -9.25% |
| SPY reinvested | 9.21% | 22.32% | 14.65% | 33.70% | 0.12× | -7.82% |

The [margin check](quality-checked.json) left 40,450 matched observations and 28,029 eligible rows. It changed the stock list at 34 of 35 quarterly reviews compared with the expanded sample. The latest rule was ahead of SPY in 47 of 93 overlapping years. The central 95% of six-month block resamples ranged from −7.06 to +6.95 percentage points in annualized difference. Removing one selected stock at a time gave annualized returns ranging from 12.59% without L to 15.67% without ADI across 93 exclusions.

The only calendar shift ahead over the full period also trailed during the extension. The advantage changed sign between periods and data definitions. No version gives a reliable reason to replace the portfolio agents. The screen and its controls were simulated separately from their decisions. The production desk uses the validation checks for new evidence. It does not adopt the quarterly rule.

## Friday's eight gaps

The [published snapshot](https://github.com/mansoor-mamnoon/paper-trader/blob/07e3a670e050605cc0a804190ae3da512514b53d/site/api/state.json) had 17 statements for 25 stocks. [Rechecking only the gaps](coverage-2026-12-11.json) found three more usable reports dated before December 11. Only TJX passed the simple positive earnings and operating cash flow test. Neither profitability nor missing evidence establishes that a particular order should change.

| Company | Later audit of information dated before Friday |
|---|---|
| CRWD | Sales including assessed tax matched. Annual net loss of $162.5 million. |
| TJX | Sales including assessed tax matched. Annual earnings of $5.494 billion and operating cash flow of $6.874 billion. |
| MSTR | Annual net loss of $3.848 billion and negative operating cash flow. |
| HBAN | Excluded for the revenue issue described above. |
| QNT, SN, NAVN, XOM | No file in this archive. This does not establish that no filing exists. |

The archive came later and uses current ticker mappings. None of the recovered information entered Friday's ballot. Future runs can benefit from a better lookup without rewriting that history.

## Reproduction

Use the [price cache](RESEARCH.md) and extract the reported-facts artifact into its `sec/` directory. The artifact retention period is 30 days. A new download can change the results. For the exact initial and expanded runs, use revision `4ec6ee2` with their respective archives. The original archive is linked in [the first study](QUALITY.md). The tag-only check used a copy of the expanded archive with just `facts.us-gaap.RevenueFromContractWithCustomerIncludingAssessedTax` removed per file. Revision `35c30c5` adds the margin check. The snapshot command reads the remote account branch's archived commit.

```sh
git fetch origin account
git show 07e3a670e050605cc0a804190ae3da512514b53d:site/api/state.json > friday.json
cargo run --release --locked -- coverage --cache PATH --state friday.json
cargo run --release --locked -- quality --cache PATH
```
