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
