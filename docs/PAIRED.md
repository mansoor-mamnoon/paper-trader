# Do the agents earn their trading costs?

Record the comparison before the next fills. The old decision score uses target weights and a common reference price. This test uses share quantities and both execution windows.

For each screened ballot start three books with exactly the same cash, existing positions and funding restrictions.

* The desk executes the final approved paper orders.
* The price rule uses only that ballot's saved lagged-strength leaders with dated company cards. Give each the same weight up to its risk limits. Redistribute excess in screen order among names with available room, in one-basis-point increments. Enforce the same name, sector, volatility and correlation ceilings and avoid duplicate known issuers. Sell holdings outside this list. Keep unused capacity in cash. This comparison bypasses model judgments and has no authority to trade the account.
* Holding the opening book unchanged supplies the common reference.

Compare the executed changes against holding through the first and fifth closes. Use the same cash simulator, 6:35 a.m. Pacific sales, 6:45 a.m. purchases, fractional restrictions, price penalties and starting inventory in both active books. Record partial executions and expiries. Compare paired results only. Measure signed shares times the difference between the closing mark including intervening distributions and the actual execution price, less any explicit fees. Divide by the same prior gross closing value. The opening inventory and cash cancel algebraically. Do not assume liquidation at the end. Exclude a dividend on the trade date itself. Never infer the return of a missing security from the rest.

Each comparison isolates one decision. Later instructions do not alter earlier samples. The five-session windows overlap. These are incremental diagnostic returns, not a compounded alternative account. The screen draws from the existing desk's research pool and can favor names the desk already held. The historical price test and live SPY comparison remain separate. No model is promoted by this experiment.

## First observation on December 14, 2026

The [saved Friday comparison](https://github.com/mansoor-mamnoon/paper-trader/blob/185954a/site/api/state.json) was published before the next open. At unchanged prices the agent and price-rule portfolios would cost $2.78 and $3.51 to rebalance. The rehearsal could not predict their returns.

The [Monday close](https://github.com/mansoor-mamnoon/paper-trader/blob/e973d81/site/api/state.json) recorded ten agent fills and seventeen price-rule fills. Starting gross value was $956.26. The account fell 0.39% against a 1.11% decline in SPY. The $953.39 legacy net liquidation mark on Friday already assumed exit costs. Using that lower value to compute the new strategy's starting return would overstate performance.

| Choice | Closing value | Difference from holding |
|---|---:|---:|
| Keep Friday's holdings | $931.10 | $0 |
| Price leaders | $949.70 | +$18.60 |
| Agent decisions | $952.49 | +$21.39 |

The price rule and holding values are reconstructed by subtracting the respective paired differences from the account. The difference between agent decisions and the price rule was $2.79, or 29.2 basis points of starting assets. Slippage on the account's ten fills was $2.81 and is already included.

The five purchases contributed **−$3.75** by the close, measured as quantity times Monday's closing mark minus execution price for each purchase. Sales contributed the remaining **+$25.14** against holding. The positive relative result came from reducing existing positions. It gives little evidence for the new stock picks. This is one observation. The five-session window for Friday's decision ends on December 18.

A [trade-by-trade reconstruction](SCREEN-2026-12-11.md#how-much-did-the-agents-add) attributed $22.07 of each portfolio’s advantage to the same TTWO sale. That one trade explains more than the agents’ entire gain relative to holding. Removing its contribution leaves −$0.68 for the agents and −$3.47 for the price rule. This comparison leaves the other trade sizes unchanged.

The database stores the comparison inputs in `paired_trials` and the two horizons in `paired_scores`. An absent execution bar leaves the pair unscored. Missing closing observations are retried for 30 days. Portfolio roles see only pairs that had both matured and been scored before the decision date.
