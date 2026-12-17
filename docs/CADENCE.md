# Does trading again help during a five-session forecast?

## Test recorded before the first window ends

The agents forecast five trading sessions but can trade every day. Compare two choices after the first session closes. Keep those positions and cash through the fifth close, or accept all subsequent trades in the paper ledger through that close. The first purchase or sale is common to both. The initial test starts at the December 14, 2026 close and ends December 18. At registration on Monday, the first close was known and the remaining four sessions were still ahead.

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

The [second diagnostic](https://github.com/mansoor-mamnoon/paper-trader/actions/runs/49492288582) used the same Monday evidence with clearer account units. The [answer](reduction-corrected-units-2026-12-14.json) opposed the trim and claimed a 62.6 basis point round-trip cost. Both diagnostic votes are unreliable. Neither placed an order.

At the target weights a 313 bp sale trades 3.13% of equity. The assumed one-way cost of 20 bp on traded value comes to **0.626 bp of equity**. Reinvesting the same principal would double the estimate to 1.252 bp. At flat prices the difference between the 12% and 15% choices costs $0.0571, about 0.60 bp of equity. Rust now supplies the direct and incremental cost estimates and checks explicitly labeled one-way and round-trip rates. Other wording and arithmetic can still pass. Explanations that end abruptly at the schema length limit get one retry. A repeated failure removes the affected permission. The raw transcripts stay available.

## December 16 audit

The [Wednesday ledger](https://github.com/mansoor-mamnoon/paper-trader/tree/b0daf0c) has $949.52 in equity and $0.03 cash across 13 holdings. The account lost 0.70% from the December 11 closing basis of $956.26. SPY lost 1.30% on the same dates. The difference using unrounded figures was +0.59 percentage points. Three observations give very little evidence about persistent returns.

Each row compares that morning's changes with keeping the starting holdings until the close. These are counterfactual dollar differences after simulated slippage. Each comparison starts over with the actual account. Adding them would give a misleading estimate of a continuous hold strategy.

| Close | Agent fills | Agents versus holding | Price rule versus holding |
|---|---:|---:|---:|
| December 14 | 10 | +$21.39 | +$18.60 |
| December 15 | 10 | −$7.12 | −$13.70 |
| December 16 | 4 | −$0.36 | +$3.40 |

The LNTH purchase expired on Tuesday because its contingent right is unsupported. The 0.1795 GILD shares sold at $156.706 added $0.41 versus holding those shares to Tuesday's close and $0.26 through Wednesday's close, assuming the proceeds stayed in cash. Selling 0.1472 PANW shares cost $2.63 versus holding through Tuesday and $4.93 through Wednesday. These isolated comparisons ignore what the proceeds could fund. The Wednesday KO sale cost $1.76 through that close. The AAPL, AMZN and GOOG purchases together added $1.40, leaving a $0.36 shortfall. One close cannot validate a five-session prediction.

### Dividend discrepancy

[Gilead declared $0.82 per share payable December 30](https://investors.gilead.com/news/news-details/2026/Gilead-Sciences-Announces-Third-Quarter-2026-Financial-Results/default.aspx). [Shares went ex-dividend December 15](https://www.nasdaq.com/articles/gild-ex-dividend-reminder-12-15-26). The [ordinary cash dividend entitlement](https://www.investor.gov/introduction-investing/investing-basics/glossary/ex-dividend-dates-when-are-you-entitled-stock-and) belonged to the 0.903 shares held before Tuesday's sale. The event first appeared in the ledger on Wednesday. The old simulator credited 0.7235 × $0.82 = $0.59327 as spendable cash that morning. It should have recorded 0.903 × $0.82 = $0.74046 due, leaving a $0.14719 understatement and an early cash credit. Both sides of the isolated GILD comparison earn the same dividend.

The published ledger retains this error. No past fills or returns have been rewritten. The new code starts with the next session. It keeps prior-close share counts for 31 calendar days and checks recent exits for late dividend reports. Rust counts an ordinary distribution in equity when observed, then moves it to spendable cash after the close on or after the payment date. The [Nasdaq history](https://www.nasdaq.com/market-activity/stocks/gild/dividend-history) must give a unique matching ex-date, USD cash amount and valid payment date. An unresolved payment stays unavailable and is retried. Late events outside the saved period, missing sessions, split ambiguities and issuer changes can still cause omissions. The simulator does not verify actual broker credits.

### A false sale

Wednesday's 13 holdings rounded individually to 10,001 bp. The prior allocator forced a 1 bp trim in TGT even though its actual weight was 14.7985% and consumer stocks totaled 24.30%. A flat-price rehearsal sold about $0.065. Opening price moves could have enlarged that sale. New allocations divide the rounded invested total among sectors and then stocks by largest remainder. A previous all-hold order expires only when the original rounded weights explain the entire excess and even the upper bounds of their rounding errors leave both stock and sector limits intact. A rerun of the saved Wednesday ballot gives zero fills for Thursday. The recorded order and original explanation remain visible.

## Reproduction and limits

Run `paper-trader verify --db PATH --day YYYY-MM-DD` for the latest saved ballot. Its `early_reversals` field pairs actual transactions with past predictions for the same symbol, signal day and execution day. It considers only the latest matched trade for each stock. Additions can reset that reference. This is a direction check, with no assumption about which tax lot is sold. The earliest full comparison needs the fifth close. The dashboard reports the count of completed windows and how many were scorable. Missing outcomes remain eligible for a retry for 30 calendar days. The score is a mean over complete windows, including the effects of the order sequence. It does not estimate the effect of changing policies permanently.

The read-only command `paper-trader recheck --early-reductions --db PATH --day YYYY-MM-DD` requires a configured model. The isolated replay workflow exposes the same command via `reductions_only`. It considers only early sales where retaining more shares up to the cap would leave other executable targets in place. The ledger, orders and model transcript of the original decision remain untouched. The same model can handle both roles. A repeated answer offers limited independent evidence.
