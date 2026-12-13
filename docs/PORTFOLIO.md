# Individual-stock portfolio

The production desk works in New York exchange sessions. SPY is a reference series only. The objective is compound growth after modeled costs. Daily deployment is a preference subject to evidence, tradability and exposure limits.

1. Settle outstanding instructions in time order using the cash ledger. Reconcile fills and corporate events before doing any research. Save the accounting checkpoint separately from a completed manager decision.
2. Research incumbents alongside candidates from the attention screen and a diversified list of large liquid issuers. Read dated financial statements for quality, price and volume for momentum and attributed headlines for events. Record unavailable evidence.
3. The manager sees the entire opportunity set even with zero cash. It requests a portfolio of 10–15 companies, starting near 40% quality, 35% momentum and 25% events. Each holding can be kept, increased, trimmed, replaced or closed. A reviewer sees the evidence for proposed changes.
4. Rust reconciles preferences with existing positions, a 15% name cap, a 30% sector cap and a 15-position limit. Allocate residual dollars only to authorized names. Preserve reasons for remaining cash. No funds, shorts, leverage or live order routing.
5. Persist forecasts before outcomes. Measure proposed and skipped names against SPY over the next five sessions. Keep a benchmark and a simple mechanical comparison separate from the funded book.
6. Publish the same versioned report to the account branch and dashboard. Preserve each historical decision before re-running it. A Friday rerun may change Monday orders, never Friday fills or prior equity.

## Modules and checkpoints

| Component | Responsibility |
|---|---|
| `desk.rs` and `redecision.rs` | Live daily research and an isolated repeat of the latest saved session |
| `fundamentals.rs` and `committee.rs` | Match fiscal periods, check filing dates, collect independent forecasts, review the full proposed book |
| `portfolio.rs` | Normalize positive preferences within sleeves, then distribute remaining basis points subject to portfolio limits |
| `calendar.rs` and `execution.rs` | Set regular trading windows and settlement dates, apply partial sales, track restricted purchases |
| `broker.rs` and `store.rs` | Value positions, reconcile corporate events and persist accounting and research checkpoints |
| `outcomes.rs` and `verify.rs` | Score matured forecasts and independently validate the order book against its report |
| `graphics.rs` and `site.rs` | Write SVG graphics, dashboard state and transcript data from one account revision |

### Order lifecycle

A target is an instruction for one session. Its signal time binds it to a specific report. For an increase, recompute eligibility from that report before using any later price. An execution updates cash, position quantities, cost and the fill journal together. A price gap or restriction may reduce the final quantity. Missing trade windows result in explicit expiry events. A subsequent ballot can reconsider the same company.

Daily valuation and the previous order batch commit before model research. A completed ballot records `decided_session` separately. If the decision fails, scheduled retries resume from the saved book. No target should be backdated to a window that elapsed during live inference.

### Replay and publication

The scheduled account job can repeat its latest saved decision with `repeat_day`. It archives the prior SQLite file and checks an independent copy before promotion. The separate experimental replay job only uploads an artifact. A normal export writes `api/state.json`, dated model calls, `account.svg` and, when a plan exists, `allocation.svg`. The published site shares the same architecture SVG as the README.

The broker is a paper approximation. Execution prices, fractional eligibility and cash availability can differ from an individual account. A short observation period cannot establish an investing edge.
