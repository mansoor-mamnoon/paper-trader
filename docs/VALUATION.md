# Checking yield claims before a paper vote

On December 14 the fundamental agent described CrowdStrike's annual earnings yield as −6.8%. The reviewer repeated that value while approving a sale. The arithmetic supplied to the first agent was already correct. See the [original responses](https://github.com/mansoor-mamnoon/paper-trader/blob/e973d81/site/api/calls/2026-12-14.json) and [saved report](https://github.com/mansoor-mamnoon/paper-trader/blob/e973d81/site/api/state.json).

[CrowdStrike's annual filing](https://www.sec.gov/Archives/edgar/data/1535527/000153552726000010/R42.htm) shows a $162.502 million loss for the fiscal year ending January 31, 2026. Dividing by the archived $238.429 billion market capitalization and multiplying by 100 gives **−0.0682%**. The reported loss is real. The magnitude attributed to the yield was about 100 times too large. The same snapshot's operating cash flow divided by market capitalization was positive 0.6762%. Neither ratio measures a dividend.

## Production checks

Rust checks explicit percentage claims about earnings and operating cash yields against the same fiscal-year quantities available to the agent. It allows rounding at the stated precision and rejects reversed signs. A named dividend or free cash flow yield lacks support from the company's data file. A mismatch triggers one new judgment with a correction. The transcript retains the original and any new answer.

If a second answer still conflicts, a forecast is withheld, a proposed trade dropped, a review vetoed or a cash increment reduced to zero. Exposure caps still apply. The checker recognizes certain named percentages in plain English. It can miss ambiguous wording, unlabeled figures, unsupported news, wrong units in dollar amounts and claims about a different company. It cannot validate an investment thesis.

## Auditing a saved ballot

Run `paper-trader verify --db PATH --day YYYY-MM-DD` and inspect `valuation_warnings`. The dashboard highlights findings alongside the saved forecast and pending orders. An audit does not rewrite the forecast or the decision.

The **Isolated portfolio replay** workflow with `yields_only` checks affected pending orders. Its Rust command opens the database read-only. The question includes the dated issuer, fiscal statements, computed percentages, price data, headlines and proposed weights. It withholds the original forecasts and trade justifications. No later prices or news enter the question. It can use the same underlying model, so agreement is weak evidence. The resulting `recheck.json` contains the diagnostic and transcript. The workflow cannot change the account.
