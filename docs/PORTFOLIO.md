# Individual-stock portfolio

The production desk works in New York exchange sessions. SPY is a reference series only. The objective is compound growth after modeled costs. Daily deployment is a preference subject to evidence, tradability and exposure limits.

1. Settle outstanding instructions in time order using the cash ledger. Reconcile fills and corporate events before doing any research. Save the accounting checkpoint separately from a completed manager decision.
2. Research incumbents alongside candidates from the attention screen and a diversified list of large liquid issuers. Read dated financial statements for quality, price and volume for momentum and attributed headlines for events. Record unavailable evidence.
3. The manager sees all incumbents and eligible candidates even with zero cash. It requests a portfolio of 10–15 companies, starting near 40% quality, 35% momentum and 25% events. Each holding can be kept, increased, trimmed, replaced or closed. A reviewer sees the evidence for proposed changes.
4. Rust reconciles preferences with existing positions, a 15% name cap, a 30% sector cap and a 15-position limit. Allocate residual dollars only to authorized names. Preserve reasons for remaining cash. No funds, shorts, leverage or live order routing.
5. Persist forecasts before outcomes. Measure proposed and skipped names against SPY over the next five sessions. Keep a benchmark and a simple mechanical comparison separate from the funded book.
6. Publish the same versioned report to the account branch and dashboard. Preserve each historical decision before re-running it. A Friday rerun may change Monday orders, never Friday fills or prior equity.

## Modules and checkpoints

| Component | Responsibility |
|---|---|
| `desk.rs` and `redecision.rs` | Live daily research and an isolated repeat of the latest saved session |
| `fundamentals.rs` and `committee.rs` | Match fiscal periods, check filing dates, collect independent forecasts, review the full proposed book |
| `portfolio.rs` | Reserve retained holdings, enforce exposure limits and scale increases down to available room |
| `calendar.rs` and `execution.rs` | Set regular trading windows and settlement dates, apply partial sales, track restricted purchases |
| `broker.rs` and `store.rs` | Value positions, reconcile corporate events and persist accounting and research checkpoints |
| `outcomes.rs` and `verify.rs` | Score matured forecasts and independently validate the order book against its report |
| `graphics.rs` and `site.rs` | Write SVG graphics, dashboard state and transcript data from one account revision |

### From proposals to orders

The manager assigns absolute target weights in basis points. One hundred basis points equal 1% of equity. The suggested strategy mix guides the manager and never forces a portfolio increase. An increase requires eligible evidence and an estimated five-session return above SPY greater than the modeled round-trip cost. A named switch also has to clear that cost relative to its outgoing holding. These estimates come from the model and can be wrong.

Rust keeps the unsold part of every holding first. It applies the single-stock cap and then reduces any remaining sector excess proportionally. Buys can use the remaining sector and cash capacity up to the proposed targets. Largest remainders resolve integer rounding. The reviewer sees the resulting orders and the evidence. Rust withholds the manager’s rationale from review prompts to reduce anchoring. The reviewer can veto a specific change with a reason. Both roles may use the same model. A veto cancels both sides of a named switch. A retained holding can still face a mandatory exposure cut.

Repeated or unexplained instructions are discarded together with linked trades. Omitted holdings are retained subject to caps. The manager gets one correction pass for invalid instructions, omissions, vetoes, over-allocation, binding limits or at least ten basis points of unallocated cash. Revised orders go back through review. If at least ten basis points remain, the manager can propose incremental purchases once. Rust removes vetoed names, planned sales and unavailable capacity. The reviewer must approve each sized increment. Rejected increases stay in cash. The journal reports computed totals. Original proposals remain available in the transcript.

### Order lifecycle

A target is an instruction for one session. Its signal time binds it to a specific report. For an increase, recompute eligibility from that report before using any later price. An execution updates cash, position quantities, cost and the fill journal together. A price gap or restriction may reduce the final quantity. A named replacement expires if the original stock remains in the account after the sale window. Missing trade windows result in explicit expiry events. A subsequent ballot can reconsider the same company.

Daily valuation and the previous order batch commit before model research. A completed ballot records `decided_session` separately. If the decision fails, scheduled retries resume from the saved book. No target should be backdated to a window that elapsed during live inference.

### Replay and publication

The scheduled account job can repeat its latest saved decision with `repeat_day`. It archives the prior SQLite file and checks an independent copy before promotion. The separate experimental replay job only uploads an artifact. A normal export writes `api/state.json`, dated model calls, `account.svg` and, when a plan exists, `allocation.svg`. The published site shares the same architecture SVG as the README.

For a controlled re-vote, use `redecide --revote` or enable `revote` with `repeat_day`. This reuses the prior research through the forecasts and refreshes sector membership against the saved listings and current classification rules. Original research transcripts keep their historical labels. To finish an existing unexecuted ballot that predates the cash review, enable `cash_only` with `repeat_day`. That pass keeps the earlier manager and reviewer calls, prior approvals and vetoes. It cannot run twice on the same ballot. The account must still be on the same session and the next sale window must be in the future.

The broker is a paper approximation. Execution prices, fractional eligibility and cash availability can differ from an individual account. A short observation period cannot establish an investing edge.
