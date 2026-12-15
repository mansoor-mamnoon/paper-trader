# Checking yield claims before a paper vote

On December 14 the fundamental agent described CrowdStrike's annual earnings yield as −6.8%. The reviewer repeated that value while approving a sale. The arithmetic supplied to the first agent was already correct. See the [original responses](https://github.com/mansoor-mamnoon/paper-trader/blob/e973d81/site/api/calls/2026-12-14.json) and [saved report](https://github.com/mansoor-mamnoon/paper-trader/blob/e973d81/site/api/state.json).

[CrowdStrike's annual filing](https://www.sec.gov/Archives/edgar/data/1535527/000153552726000010/R42.htm) shows a $162.502 million loss for the fiscal year ending January 31, 2026. Dividing by the archived $238.429 billion market capitalization and multiplying by 100 gives **−0.0682%**. The reported loss is real. The magnitude attributed to the yield was about 100 times too large. The same snapshot's operating cash flow divided by market capitalization was positive 0.6762%. Neither ratio measures a dividend.

## Production checks

Rust checks explicit percentage claims about earnings and operating cash yields against the same fiscal-year quantities available to the agent. It allows rounding at the stated precision and rejects reversed signs. A named dividend or free cash flow yield lacks support from the company's data file. A mismatch triggers one new judgment with a correction. The transcript retains the original and any new answer.

If a second answer still conflicts, a forecast is withheld, a proposed trade dropped, a review vetoed or a cash increment reduced to zero. Exposure caps still apply. The checker recognizes certain named percentages in plain English. It can miss ambiguous wording, unlabeled figures, unsupported news, wrong units in dollar amounts and claims about a different company. It cannot validate an investment thesis.

## Incomplete forecast text

In the December 14 record, 26 of 31 forecast explanations reached exactly 220 characters without ending punctuation. Several stop in the middle of a word. This can hide a qualification or the risk behind an estimate. The original answers are preserved. The dashboard flags suspected clipping on older ballots.

New forecasts request a short explanation and an invalidation, with room in the response format for 480 and 240 characters respectively. Empty or oversized text and text at the exact limit without terminal punctuation trigger the same single retry as a yield error. Rust counts Unicode characters. A second failure excludes the forecast from purchase eligibility. This check can miss a fragment below the limit or flag a complete phrase at the boundary. It cannot tell whether the analysis is correct.

## Auditing a saved ballot

Run `paper-trader verify --db PATH --day YYYY-MM-DD` and inspect `valuation_warnings`. The dashboard highlights findings alongside the saved forecast and pending orders. An audit does not rewrite the forecast or the decision.

The **Isolated portfolio replay** workflow with `yields_only` checks affected pending orders. Its Rust command opens the database read-only. The question includes the dated issuer, fiscal statements, computed percentages, price data, headlines and proposed weights. It withholds the original forecasts and trade justifications. No later prices or news enter the question. It can use the same underlying model, so agreement is weak evidence. The resulting `recheck.json` contains the diagnostic and transcript. The workflow cannot change the account.

## Monday's pre-open diagnostic

The [isolated review](https://github.com/mansoor-mamnoon/paper-trader/actions/runs/49483552070) used the same model on Monday's saved CRWD file. The model returned `approve: false` on reducing the position from 8.62% to zero. It used the corrected earnings yield of approximately −0.07%, mentioned newer quarterly growth and profitability, and questioned the strength of selling pressure. The last sentence of its explanation was truncated. The [saved result](valuation-review-2026-12-14.json) retains that defect.

The conflicting opinions do not establish what caused the change. The second question omitted the old thesis and the rest of the portfolio. The diagnostic has no authority to overturn the original order. The original CRWD sale remains in the December 14 ballot.

### What would keeping it cost?

The `hold_scenarios` field in `verify` keeps one flagged holding at its original weight, preserves all other sales, and scales the authorized increases down to available capital. It refuses a case requiring another sale, breaking a named replacement or violating the caps. The first rehearsal assumed unchanged prices for December 15 and preceded the [LNTH restriction](TRANSACTIONS.md). The figures below preserve that earlier calculation.

| Paper scenario | Stocks | Orders | Traded | Slippage | Ending cash |
|---|---:|---:|---:|---:|---:|
| Monday's approved targets | 11 | 11 | $384.12 | $0.77 | $38.85 |
| Keep CRWD at 8.62% | 12 | 10 | $259.00 | $0.52 | $0.01 |

Keeping the stock uses the unallocated 4.10% and reduces planned purchases by another 4.52% of equity. The scenario preserves all six intended increases at smaller sizes. It changes exposure to CRWD as well as the purchase amounts, so the $0.25 cost saving cannot establish which portfolio will perform better.

### After the LNTH restriction

At the same prices, the original plan now fills 10 of 11 orders, trades $361.42 and leaves $61.59 after $0.72 of costs. Keeping CRWD instead would fill 9 of 10 orders, trade $241.16 and leave $17.88 after $0.48 of costs. The simulator expires LNTH in each case and leaves the unused amount in cash. Neither scenario is an execution record.
