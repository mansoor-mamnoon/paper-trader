# Individual-stock portfolio

The production desk works in New York exchange sessions. SPY is a reference series only. The objective is compound growth after modeled costs. Daily deployment is a preference subject to evidence, tradability and exposure limits.

1. Settle outstanding instructions in time order using the cash ledger. Reconcile fills and corporate events before doing any research. Save the accounting checkpoint separately from a completed manager decision.
2. Research incumbents alongside candidates from the attention screen and a diversified list of large liquid issuers. Read dated financial statements for quality, price and volume for momentum and attributed headlines for events. Record unavailable evidence.
3. The manager sees all incumbents and eligible candidates even with zero cash. It requests a portfolio of 10–15 companies with no fixed strategy mix. Each holding can be kept, increased, trimmed, replaced or closed. A reviewer sees the evidence for proposed changes.
4. Rust reconciles preferences with existing positions, a 15% name cap, a 30% sector cap and a 15-position limit. Allocate residual dollars only to authorized names. Preserve reasons for remaining cash. No funds, shorts, leverage or live order routing.
5. Persist forecasts before outcomes. Measure proposed and skipped names against SPY over the next five sessions. Keep a benchmark and a simple mechanical comparison separate from the funded book.
6. Publish the same versioned report to the account branch and dashboard. Preserve each historical decision before re-running it. A Friday rerun may change Monday orders, never Friday fills or prior equity.

## Modules and checkpoints

| Component | Responsibility |
|---|---|
| `desk.rs` and `redecision.rs` | Live daily research and an isolated repeat of the latest saved session |
| `deals.rs` | [Screen transaction filings](TRANSACTIONS.md), match reviewed terms and identify unsupported purchases |
| `fundamentals.rs` and `committee.rs` | Match fiscal periods, check filing dates, collect independent forecasts, review the full proposed book |
| `trend.rs`, `risk.rs` and `study.rs` | Compute aligned returns, volatility, pair correlations and the [historical comparisons](RESEARCH.md) |
| `paired.rs` and `paired/scoring.rs` | Replay the saved price leaders in isolation, then compare both sets of fills against holding at the first and fifth closes |
| `cadence.rs` and `cadence/scoring.rs` | Identify reversals during open forecasts and [compare repeated trading with holding](CADENCE.md) through the fifth close |
| `forward.rs` | Compare gross closing marks after actual paper costs against SPY with distributions in cash |
| `committee/review.rs` | [Check each verdict against the rules for its strategy](#what-the-reviewer-may-decide) and ask again about faulty ones |
| `portfolio.rs` | Enforce exposure limits and size increases within the funded budget |
| `calendar.rs` and `execution.rs` | Set regular trading windows and settlement dates, apply partial sales, track restricted purchases |
| `broker.rs` and `store.rs` | Value positions, reconcile corporate events and persist accounting and research checkpoints |
| `outcomes.rs` and `verify.rs` | Score matured forecasts and independently validate the order book against its report |
| `graphics.rs` and `site.rs` | Write SVG graphics, dashboard state and transcript data from one account revision |

### Search and scoring

Each live run saves the eligible stock list. It requests two years of prices for holdings, outstanding and maturing orders, the 60 leading attention names, up to 20 large issuers per sector and one rotating fifth of the remainder. The screen requires 253 dates matching SPY. Returns use split-adjusted prices and cash dividends. Ranking uses the average of two lagged excess returns divided by trailing 63-session daily volatility, with a 1% floor. Incumbents still in the top 36 eligible names receive priority. The shortlist skips closely correlated pairs. Agents can reject the entire shortlist. Being researched confers no right to funding.

The first screened decision is a retrospective rerun. Older reports lacked full membership, so it draws from past attention lists, which favor newsworthy stocks. Historical prices can be revised, a ticker can change owners and the latest recorded capitalization can be stale. SEC quality evidence requires matched annual income and operating cash flow. Newer reported quarters use only 75–105 day periods and exclude same-day filings.

The [SEC directory](https://www.sec.gov/files/company_tickers.json) can link several tickers to the same issuer. Rust requests one set of statements per known issuer. It prefers an existing holding and otherwise considers the first eligible share class alphabetically for increases. This also applies to the cash review. A known company cannot bypass the 15% cap through multiple symbols. For decisions with the transaction screen, a missing issuer ID prevents any increase. Older reports can lack this check. Merger payments still require an unambiguous security. When the newer sales disclosure includes assessed tax, growth uses a comparable prior period or stays unreported. [Filing coverage checks](COVERAGE.md) show the remaining limitations.

The original curve preserves the legacy net liquidation marks and price-only SPY history. The forward comparison starts at the preceding gross close before the first screened fills. It compares realized paper costs and marked holdings against SPY closing prices plus cash dividends. A stale holding or ambiguous benchmark history pauses comparison. The separate five-session diagnostics start at the same 6:45 a.m. Pacific reference bar for each stock and SPY, before costs. Only the final ballot counts for unscored names. Overlapping forecasts share market events.

### Did trading improve the result?

At the next settlement the desk freezes each proposed change in weight from the saved ballot. For each changed stock, multiply its weight change by its five-session return, then deduct 0.20% of the absolute weight change. Sum the contributions. Unchanged positions cancel and unused cash earns zero. A switch of 10% from one stock into another costs 0.04% of portfolio value. A missing quote for either side leaves the entire decision unscored. The comparison uses the same 6:45 a.m. Pacific reference time for every stock and ignores the ten-minute execution gap, rounding, partial fills and later decisions. Use the actual ledger to judge portfolio performance.

Both portfolio roles receive each forecast band's prediction count, distinct decision days, predicted and realized beat rates, average excess return and Brier score. They also receive the average net advantage of rebalancing over holding. Only windows ending before the decision date contribute. These overlapping observations provide feedback and cannot establish independent samples.

### One budget for the whole portfolio

The manager sees the stock budget after reserving unpaid dividends, the amount already invested, free capacity and remaining stock slots. It names every holding, ranks new purchases and returns a sizing preference in `weight_units` for each stock. A preference of 100 units allows up to 1% of equity. The manager can explicitly trim or exit to fund a purchase. Matching a current weight authorizes a flexible hold. Zero on a holding requests an exit. The model no longer assigns final portfolio percentages.

Rust checks eligibility, name limits, slots and sector capacity before it computes the funding gap. The desk first uses free cash and explicit reductions. When unpaired demand still exceeds available capital, the desk can split the gap between smaller purchases and conditional sales. A flexible holding can contribute only when the estimated five-session return of the purchase mix beats its forecast by more than the modeled 40 bp round trip. Missing forecasts, omitted holdings, vetoes and mandatory cuts cannot supply additional flexible capital. Ballots containing a named replacement use the explicit paired-sale rules instead.

Each qualifying holding reserves at least 100 bp. The remainder forms a shared pool. The pool bears its proportional share of the shortfall against the total eligible purchase demand. Rust divides that share among funding sources by capacity, dropping cuts below 100 bp and recalculating. For example, with no cash, 800 units of purchases and 800 bp of flexible capacity, the desk proposes 400 bp of buys and 400 bp of trims. If the reviewer vetoes every purchase, those trims disappear. If only some purchases survive, the desk recalculates the need within the reviewed ceilings and rechecks the advantage after costs. A partial trim cannot become an exit through this rule.

The final manager preferences are saved in `preference_units`. For these ballots, `requested_bps` measures the funded stock allocation sent to review. Older ballots recorded the sum of the original requests in this field. The dashboard compares preferences with the final plan, identifies conditional `funding_trims` and includes free cash and unpaid dividends in the total. Every funded target is an integer number of basis points. One hundred basis points equal 1% of equity.

### From proposals to orders

Quality, lagged strength and company events are distinct ways to qualify for an increase. An increase requires eligible evidence and an estimated five-session return above SPY greater than the modeled round-trip cost. A named switch also has to clear that cost relative to its outgoing holding. These estimates come from the model and can be wrong.

Rust applies the single-stock cap and reduces any remaining sector excess proportionally. Eligible increases share sector capacity and the funds available after sizing any conditional trims. Largest remainders resolve integer rounding. The reviewer sees the resulting orders, the evidence, the minimum sales required to meet exposure limits, any additional sales and estimated portfolio trading costs. The minimum first caps each existing holding by name, then caps the retained total in each sector. This avoids counting the same reduction twice. The manager receives the same cost breakdown on a correction pass. Each proposed discretionary purchase and reduction requires an explicit decision with a reason. Separate calls distinguish reasons to retain a holding from reasons to reject a purchase. Lack of a new headline alone cannot disqualify a quality or momentum thesis. Rust withholds the manager’s rationale from review prompts to reduce anchoring. The reviewer can veto a specific change with a reason. Both roles may use the same model. A veto cancels both sides of a named switch. A retained holding can still face a mandatory exposure cut.

Repeated or unexplained instructions are discarded together with linked trades. Omitted holdings are retained subject to caps. The manager gets one correction pass for invalid instructions, omissions, at least ten basis points of unused cash or a veto or skipped purchase when no increases survived. A fully funded plan can keep approved partial purchases even when another name did not fit. Revised orders go back through review. If at least ten basis points remain, the manager can propose incremental purchases once. Rust removes vetoed names, planned sales and unavailable capacity. The reviewer sees every eligible request at its individual ceiling before Rust reserves any shared capacity. A yes authorizes any size up to that amount. Unapproved increases receive nothing. If new stock slots run out, the largest approved requests get first choice, with ticker order breaking ties. Rust scales approved increases proportionally within sectors and then across the remaining cash budget, assigning leftover basis points by largest remainder. The desk drops sub-100 bp additions to unchanged screened holdings and resizes the remaining requests. Unpaid dividends stay reserved. Any balance without a supported purchase stays in cash.

The [December 11 replay](SCREEN-2026-12-11.md#how-much-did-the-agents-add) exposed why approval order matters. A previous version reserved the entire budget for ABBV, GILD and KO before their review. All three were vetoed. MPC and TGT never reached that reviewer. The [regression check](../examples/audit_cash.rs) uses the saved responses and tests all four possible outcomes for the two missing decisions.

The journal reports computed totals. Original proposals remain available in the transcript.

### Does a switch cover costs?

A named replacement must beat its outgoing holding by more than the round-trip cost in the agent forecasts. When no replacement is named, Rust also asks what would happen if a dollar of a proposed reduction went into the proposed purchase mix. It weights each purchase forecast by the **increase** in allocation, excludes both sides of named replacements and subtracts the incumbent forecast and two trading costs. The order preview also removes restricted purchases. A missing purchase forecast suppresses the calculation. A missing incumbent estimate leaves that comparison blank.

The reviewer sees this calculation before voting and the manager sees it on a correction pass. For a nonpositive difference the reviewer is asked to identify a specific risk or thesis change. A mandatory cut still applies. The diagnostic considers requested reductions below the single-stock cap. Sector constraints can also influence them. It does not trace cash or assign every dollar of a sale to purchases.

#### Sales that depend on an alternative purchase

The reviewer now identifies the basis for each proposed discretionary sale. A risk reduction or a broken investment thesis must justify selling even if the proceeds sit in cash. Rejecting a new buy thesis or marking a headline as priced in is insufficient by itself. A hold verdict prevents a discretionary sale. Rust continues to enforce mandatory caps.

For sales justified by a better investment, Rust repeats the comparison **after** purchase vetoes and sizing. A named replacement still needs its own approved pair and a positive forecast difference net of costs. For other switches, the weighted purchase mix must clear the outgoing forecast by more than the round-trip cost. Restricted and named purchases cannot support this mix. An absent forecast or a missing purchase mix blocks the opportunity-based sale.

A 300 bp reduction below the stock cap needs at least 300 bp of available increases. Two sales cannot use the same 300 bp twice. Allocate capacity first to the highest forecast advantage and use alphabetical order for ties. Block the entire discretionary request if the remaining capacity falls short. Recalculate the book after new vetoes because a blocked sale can shrink other purchases. A separate cash top-up can add purchases later but cannot revive a blocked sale. Reviewer comments describe the proposal. The final vetoes and order list govern execution.

These checks apply to a decision at fixed marks. Realized fills can differ when prices change or market data are missing. They cannot verify a model's interpretation of risk or its forecast accuracy. The protocol does not claim this change increases returns.

#### December 14 example

The eligible increases in ABBV, VCTR, ORCL, LLY and UNH total 19.04% of equity. Their weighted five-session forecast is 150.1 basis points above SPY. Replacing a dollar of PANW at its forecast of 120 bp leaves **−9.9 bp** after 40 bp of costs. This is per dollar exchanged. The comparable figures for GILD and CRWD are +30.1 bp and +290.1 bp. The [CRWD valuation error](VALUATION.md) makes its forecast especially suspect.

The original reviewer described PANW's 20-session gain as reversed. The saved price changes were −2.20% over one session, −5.50% over five and **+33.48%** over twenty. A pullback erased only part of the gain. Its 65.59% annualized volatility gives a separate reason to reduce concentration. The 8% ceiling limits new buying and does not require a sale of an existing 14.74% stake. The original trim remains in the record. All these forecasts are uncalibrated and the new comparison was computed after the vote.

### What the reviewer may decide

Rust handles arithmetic and the reviewer handles judgment.

| Question | Decided by |
|---|---|
| Does a switch cover both trading costs? | Rust. The reviewer sees only the net advantage and compares it with zero. |
| Does a purchase need fresh news? | Its strategy. Only an event purchase does. Quality and momentum files omit the event rating and the skeptic's objection to it. |
| Does a funding trim need a broken thesis? | No. It is a relative choice and is approved as `rotation` or vetoed as `hold`. |
| Is the forecast credible, the price reasonable and the risk acceptable? | The reviewer, who can veto on any of these. |

Each verdict names a basis allowed for that trade. Rust checks the reason for a second cost test, an event test on a quality or momentum purchase and a broken-thesis or event test on a conditional trim. A faulty row goes back once with the rule it broke. Valid rows stand. Approvals and vetoes face the same check and the second answer can go either way. If the second answer also fails, the trade is refused and recorded as `invalid`.

The text check matches wording. It can miss a faulty argument phrased differently and it can send back a sound one. It cannot tell whether a reason is true.

`verdicts` stores every decision from both votes with its size, basis, reason and any correction. Before saving, and again in `verify`, Rust requires an approving verdict for each discretionary order. A purchase cannot exceed its reviewed size. Older ballots have no `verdicts` and keep their original checks.

### Order lifecycle

A target is an instruction for one session. Its signal time binds it to a specific report. For an increase, recompute eligibility from that report before using any later price. An execution updates cash, position quantities, cost and the fill journal together. A price gap or restriction may reduce the final quantity. A named replacement expires if the original stock remains in the account after the sale window. Missing trade windows result in explicit expiry events. A subsequent ballot can reconsider the same company.

Daily valuation and the previous order batch commit before model research. A completed ballot records `decided_session` separately. If the decision fails, scheduled retries resume from the saved book. No target should be backdated to a window that elapsed during live inference.

### Replay and publication

The scheduled account job can repeat its latest saved decision with `repeat_day`. It archives the prior SQLite file and checks an independent copy before promotion. The separate experimental replay job only uploads an artifact. A normal export writes `api/state.json`, dated model calls, `account.svg` and, when a plan exists, `allocation.svg`. The published site shares the same architecture SVG as the README.

For a controlled re-vote, use `redecide --revote` or enable `revote` with `repeat_day`. This reuses the prior research through the forecasts and refreshes sector membership against the saved listings and current classification rules. Original research transcripts keep their historical labels. To finish an existing unexecuted ballot that predates the cash review, enable `cash_only` with `repeat_day`. That pass keeps the earlier manager and reviewer calls, prior approvals and vetoes. It cannot run twice on the same ballot. The account must still be on the same session and the next sale window must be in the future.

The broker is a paper approximation. Execution prices, fractional eligibility and cash availability can differ from an individual account. A short observation period cannot establish an investing edge.
