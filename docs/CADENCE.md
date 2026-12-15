# Does trading again help during a five-session forecast?

## Test recorded before the first window ends

The agents forecast five trading sessions but can trade every day. Compare two choices after the first session closes. Keep those positions and cash through the fifth close, or accept all subsequent trades in the paper ledger through that close. The first purchase or sale is common to both. The initial test starts at the December 14, 2026 close and ends December 18. Monday's first-day result is known. Tuesday's orders have been proposed. None of the four later sessions has occurred yet.

Use the actual recorded daily fills for sessions two through five. For a purchase multiply shares by the difference between the fifth closing value and the execution price. For a sale reverse the sign. Deduct any fee once. Closing value includes distributions after that fill date through the fifth close. Execution prices already include slippage. The account earns zero interest. Sum the signed effects and divide by the first closing portfolio value. The unchanged part of the portfolio cancels. This also handles buying and selling the same stock inside the window.

Count every trade including mandatory exposure reductions. This comparison measures the effect of all intervening decisions together. It cannot establish whether an individual reversal was justified or whether the alternative would satisfy the risk limits. Require complete daily execution records, a valid initial value, and unambiguous final marks for every traded stock. Leave incomplete windows unscored. Preserve the first successful observation and its date. The agents may use only results observed before the decision day.

Primary windows begin every fifth exchange session from the first screened execution. Report rolling windows separately. Never slide the primary schedule to replace a missing observation. Count turnover in both directions. The relevant result is the difference after actual modeled costs, including losing windows. Never compound overlapping returns or infer a reliable advantage from a few days.

## Which trades deserve another look?

Show the manager and reviewer the latest executed trade for a stock while its original five-session forecast remains open. A proposed trade in the opposite direction deserves an explanation of what changed. Exposure limits still apply. A reduction required by the 15% stock limit is identified separately. Sector limits can also require sales. Prior transaction costs are sunk. Agents can change their minds in response to a material risk or a better opportunity. No automatic minimum holding period applies.

## Before the December 15 session

The [Monday execution record](https://github.com/mansoor-mamnoon/paper-trader/blob/e109a48/site/api/state.json) contains five purchases from Friday's plan. Three have sales queued after a single session. The table shows percentages of total portfolio equity. Forecasts are estimates of excess returns versus SPY in basis points. Each new forecast starts a day later, so the horizons differ.

| Stock | Weight at close | Target | Cut for 15% name cap | Further cut | Friday forecast | Monday forecast |
|---|---:|---:|---:|---:|---:|---:|
| KO | 15.26% | 15.00% | 0.26% | 0.00% | +50 | +50 |
| TGT | 15.21% | 15.00% | 0.21% | 0.00% | +50 | +80 |
| GILD | 15.13% | 12.00% | 0.13% | 3.00% | +150 | +80 |

The GILD case matters because the [LNTH restriction](TRANSACTIONS.md) leaves part of the proposed biotech allocation unused. Keeping GILD at 15% would put biotech at 29.13%, below the 30% cap. Both cases assume unchanged prices. Both keep every other executable target unchanged. The alternative has no authority to trade.

| Scenario | Fills | Traded | Cost | Cash | Invested |
|---|---:|---:|---:|---:|---:|
| GILD at the approved 12% | 10 | $361.42 | $0.72 | $61.59 | 93.53% |
| GILD at the 15% limit | 10 | $332.88 | $0.67 | $33.04 | 96.53% |

The approved cut releases $28.54 more cash, calculated before rounding the two balances to cents. It also reduces exposure to a single company. The alternative leaves the account more invested. Neither observation determines which choice makes more money.

### Isolated review

The [first independent prompt](https://github.com/mansoor-mamnoon/paper-trader/actions/runs/49491761544) used only Monday's saved file and the two feasible allocations. It omitted the manager's thesis, previous verdicts and expected returns. The [original answer](reduction-original-2026-12-14.json) approved the larger cut but confused $28.54 with approximately $28.5 million. That answer is unreliable. This was a separate diagnostic after the ballot, so the arithmetic error cannot explain the original vote.

The manager and reviewer now receive account equity in literal US dollars. They are asked to describe trades in portfolio basis points. Rust checks explicit dollar claims linked to such phrases as freeing cash, sale proceeds and portfolio equity. An amount above the whole account rounded up to the nearest dollar triggers one fresh judgment. A repeated violation drops the affected proposal or vetoes the affected approval. The check cannot catch every wording, can mistake an issuer allocation for an account amount, and cannot verify all figures below account value. The execution engine sizes orders from approved weights and the ledger, independently of these sentences.

## Reproduction and limits

Run `paper-trader verify --db PATH --day YYYY-MM-DD` for the latest saved ballot. Its `early_reversals` field pairs actual transactions with past predictions for the same symbol, signal day and execution day. It considers only the latest matched trade for each stock. Additions can reset that reference. This is a direction check, with no assumption about which tax lot is sold. The earliest full comparison needs the fifth close. The dashboard reports the count of completed windows and how many were scorable. Missing outcomes remain eligible for a retry for 30 calendar days. The score is a mean over complete windows, including the effects of the order sequence. It does not estimate the effect of changing policies permanently.

The read-only command `paper-trader recheck --early-reductions --db PATH --day YYYY-MM-DD` requires a configured model. The isolated replay workflow exposes the same command via `reductions_only`. It considers only early sales where retaining more shares up to the cap would leave other executable targets in place. The ledger, orders and model transcript of the original decision remain untouched. The same model can handle both roles. A repeated answer offers limited independent evidence.
