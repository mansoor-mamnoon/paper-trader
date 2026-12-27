<div align="center">
<img src="docs/logo.svg" alt="Paper Trader" width="72">

# Paper Trader

Eight agent roles manage a $1,000 paper account of individual US stocks. Rust checks their portfolio, simulates cash-account trades and publishes the evidence behind each decision.

[Dashboard](https://mansoor-mamnoon.github.io/paper-trader/) · [Research](https://mansoor-mamnoon.github.io/paper-trader/#desk) · [Operations](https://mansoor-mamnoon.github.io/paper-trader/#ops) · [Account runs](https://github.com/mansoor-mamnoon/paper-trader/actions/workflows/account.yml)
</div>

## Latest published session

[![Current account value, cash, holdings and SPY reference](https://raw.githubusercontent.com/mansoor-mamnoon/paper-trader/account/site/account.svg)](https://mansoor-mamnoon.github.io/paper-trader/)

The [account branch](https://github.com/mansoor-mamnoon/paper-trader/tree/account) holds the ledger and [dashboard data](https://mansoor-mamnoon.github.io/paper-trader/api/state.json). Rust regenerates both graphics on export. Open the dashboard for the session date, order status and model transcripts. A visible tab checks for updates every minute. GitHub may cache images.

### Held and proposed weights

![Current and target weights by company, strategy and action](https://raw.githubusercontent.com/mansoor-mamnoon/paper-trader/account/site/allocation.svg)

Light bars show held weights. Dark bars show the reviewed plan for the next regular session. Orders can expire or fill for less than the proposed change. The Rust `verify` command simulates the same orders at unchanged closing prices in a separate in-memory account. Its `flat_price_preview` measures turnover, slippage and residual cash without posting a fill.

The dashboard’s **Compare model preferences and reviewed targets** table shows each stock’s current weight, the manager’s sizing preference and the final target. The manager works with one budget that includes existing holdings. If cash runs short, qualifying purchases can share funding with partial trims of flexible holdings. Each trim depends on a better forecast after trading costs and approval of both sides. [See how the desk sizes orders](docs/PORTFOLIO.md#one-budget-for-the-whole-portfolio).

[December 23 and 24 allocation audit](docs/BUDGET-2026-12-24.md#reruns-after-the-review-fix) · The initial reviews vetoed every change. After strategy-specific review and a single cost check, the December 23 research replay proposed five orders. The December 24 account decision proposed four orders for December 28. The audit distinguishes proposed weights from fills.

The December 14 plan illustrates two checks. A [review of transaction filings](docs/TRANSACTIONS.md) found that Lantheus shareholders could receive a contingent right the simulator cannot carry. The approved LNTH purchase was marked for expiry. Victory Capital is the buyer in a separate transaction and remains eligible. At unchanged prices the desk would fill 10 of 11 orders and invest 93.53% of the account. The [switching cost comparison](docs/PORTFOLIO.md#does-a-switch-cover-costs) also flags the PANW trim. The agent forecasts alone fall 9.9 basis points short of covering the cost of switching into the proposed purchase mix.

## Does it beat the benchmark?

**No reliable edge has been demonstrated.** In a [monthly screen test](docs/RESEARCH.md) from January 2018 through August 2026, keeping strong incumbents earned 13.42% annualized after simulated costs. SPY with reinvested dividends earned 14.65%. The screen lost 46.51% from peak to trough versus 33.70% for SPY. It led in only 41 of 93 overlapping one-year windows.

A [separate quarterly test](docs/QUALITY.md) ranked profitable, growing stocks using dated financials and price strength. It reduced traded value by 37% versus monthly rebalancing of those ranks. It earned 12.02% annualized versus 14.65% for reinvested SPY and lagged in both independent periods. The initial test could match only 64% of company-months with prices and financials.

[Expanding the filing archive and checking sales figures](docs/COVERAGE.md) raised matched coverage to 77.2%. Quarterly returns rose to 14.37% annualized, still below SPY’s 14.65%. The revenue check alone changed the stock list at 34 of 35 reviews. From the August 31 close through December 11, 2026, this version lost 14.72% against a 7.82% loss for SPY. The rule remains research-only.

Two more quarterly tests missed the benchmark in both periods. [Sustained growth](docs/PERSISTENCE.md) earned 11.95% annualized and [earnings backed by operating cash](docs/CASH-LEADERS.md) earned 12.59%. Their results cover 2018 through August 2026.

**The strongest full-period comparison was ranking profitable, growing companies by sales alone.** It earned 15.41% annualized against 14.65% for SPY and had a smaller drawdown. But it trailed by 7.24 percentage points annually from January 2023 through August 2026. [Timing, cost and stock exclusion checks](docs/CASH-LEADERS.md#can-we-rely-on-the-sales-result) show why it remains research-only.

The original price screen did better in the later period. Both periods are published, including a higher-cost simulation. The historical data omit 117 of 695 symbols, and the retention rule was added after seeing initial results. The agent portfolio must earn its own record prospectively. A positive model forecast is an uncalibrated opinion. Eight roles can share one model and the same errors.

A [test of favorable reactions to results announcements](docs/RESULTS-DRIFT.md) returned **6.10% annualized against 14.65% for SPY** over 104 months. Sixty of 103 rebalances lost to keeping the prior holdings for another month. The initial twelve stocks returned 14.60% if held without further trading. The rule failed in both periods and stays out of the account.

The [ledger before the screen](https://github.com/mansoor-mamnoon/paper-trader/tree/a86ce27abd03683dc8bf59fd045e1027caac3a80) recorded $9,198.60 in traded value from a $1,000 start. Only 3 of 28 closed trades made money. Closed trades exclude open holdings and span earlier policies. Starting with the new screen, Rust separately compares the proposed changes against keeping the previous weights for five sessions. It counts both sides of trading costs. The manager and reviewer see only previously matured results. A separate turnover check estimates which sales the exposure limits require and how much additional trading the agents propose.

The [December 16 audit](docs/CADENCE.md#december-16-audit) found a loss of **0.70% versus 1.30% for SPY** since the December 11 close. The 0.59 percentage point lead uses unrounded results from only three sessions. The [matched execution comparison](docs/PAIRED.md) shows that Monday's trades beat holding by $21.39. Tuesday and Wednesday trailed holding by $7.12 and $0.36. The first [five-session comparison](docs/CADENCE.md) needs the December 18 close.

[Reconstructing the December 14 fills](docs/SCREEN-2026-12-11.md#how-much-did-the-agents-add) showed that selling TTWO contributed $22.07 of Monday’s $21.39 advantage over holding. The other nine trades together lost $0.68. The mechanical price rule also sold TTWO. The agents beat it by $2.79. All three later votes trailed the original paper account. The final replay traded 37.8% less but ended $4.52 behind. The second vote exposed a cash allocation error. Rust now reviews every eligible increase before dividing funds among approvals.

The December 16 audit also found an early GILD dividend credit on too few shares and a TGT sale created by rounding. The historical ledger keeps the dividend error. The simulator will expire the rounding-only order. New ballots round the whole portfolio together. Two [separate GILD reviews](docs/CADENCE.md#isolated-review) gave opposite answers with faulty arithmetic. Rust now checks explicitly labeled trading cost rates and retries explanations cut off at their character limit.

## How the desk works

![Company evidence, eight agents, exposure checks, execution and outcome measurement](docs/architecture.svg)

1. Rust reconciles the previous session’s instructions. It screens US company stocks with a minimum $5 billion market cap, $3 price and $25 million daily turnover. SPY is a price benchmark only. Funds cannot enter the portfolio.
2. Sector scouts and a strategist identify events. A headline classifier, analyst and skeptic examine each company. The price screen samples the 20 largest eligible companies per sector, a rotating fifth of the rest and the attention leaders. It checks 253 sessions against SPY. Up to 12 lagged strength candidates get priority alongside holdings.
3. A fundamental researcher reads price data, headlines and dated annual SEC financials and newer quarterly comparisons. It estimates the probability of beating SPY, the expected excess return, downside and what would invalidate the thesis. Rust computes annual earnings and operating cash relative to observed market value. Statements can be stale. Rust checks [yield percentages and possible truncation](docs/VALUATION.md) and requests one fresh judgment if either check fails. Model prose can still contain other unsupported claims. Missing financials disqualify a quality allocation. The desk records gaps and checks known SEC issuer IDs to prevent buying a second share class. New purchases require a completed transaction check. Merger proxies and related notices pause increases until the issuer role is reviewed.
4. The manager ranks purchases and chooses relative sizes for the whole book even when cash is zero. Rust fits the proposal within 100% of equity before review and reserves unpaid dividends. The reviewer checks reductions and purchases in separate calls, with an explicit verdict per discretionary trade. [Sales justified by a better investment](docs/PORTFOLIO.md#sales-that-depend-on-an-alternative-purchase) must still have a qualifying alternative after purchase vetoes. Independent risk and thesis exits remain available. Quality and momentum can qualify without a fresh news catalyst. Rust can request one revision for invalid or incomplete instructions, unused cash or a failed purchase plan. The manager can open, add, hold, trim, exit or replace. Rust applies the limits and records the target for each order.
5. Forecasts are saved for both selected and skipped stocks. The five-session scorecard compares stock returns above SPY from the next session’s 6:45 a.m. Pacific bar through the fifth close. It includes an equal-name comparison using the highest attention scores and a Brier score for probability accuracy. These diagnostics include intervening distributions and exclude trading costs. Missing prices or ambiguous splits leave forecasts unscored. The funded account is measured separately.

See the [architecture](docs/PORTFOLIO.md), [allocator](src/portfolio.rs), [agent contracts](src/committee.rs) and [cash simulator](src/execution.rs).

## Deployment policy

| Preference | Implementation |
|---|---|
| Individual stocks only | Aim for 10–15 names, maximum 15 |
| Diversification | Targets capped at 15% per company and 30% per sector |
| Budget | Stock targets, free cash and unpaid dividends total 100%. A vetoed purchase cannot leave a funding trim without enough approved buys. |
| Quality | Positive net income and operating cash in matched annual SEC facts, plus a favorable business assessment |
| Momentum | Positive average 12- and 6-month excess returns ending 21 sessions ago, and a close above the 200-session mean |
| Events | Cited company-specific bullish case and completed skeptic check. A priced-in story cannot qualify as an event |
| Cash | At 0.10% free cash, review each proposed increase before sharing cash among approvals. Vetoes and planned sales stay in force. |

New risk requires a five-session forecast of excess return above the modeled 40 basis point round trip. A named replacement also needs that much forecast improvement over the outgoing stock. This is a consistency check on uncalibrated estimates. It cannot establish a trading edge.

A stock cannot be increased on a day it gains 5% or more, falls 8% or more, or lacks aligned history. A correlation above 0.75 with another researched stock lowers its maximum buy target to 10%. Annualized volatility of at least 50% or 80% lowers the ceiling to 8% or 5%. The tightest applicable limit wins. Small discretionary requests to resize an existing holding by less than one percentage point are normally held back. Exits and required exposure cuts can proceed.

The manager has no fixed split between strategies. A retained holding can stay in the book without qualifying for an increase. Evidence, exposure limits, price moves, funding restrictions, minimum orders and rounding can leave cash or fewer names. Every position involves risk. Holding only stocks can produce significant drawdowns.

## Paper execution

The simulator estimates sales at **6:35 a.m. Pacific** and buys at **6:45 a.m. Pacific** (9:35 and 9:45 a.m. Eastern) using the next session’s positive-volume five-minute bars. It records these after the close. Missing windows expire. A $1 minimum purchase, cent budgets, four-decimal share sizing, zero modeled online commission and 0.2% adverse price adjustment per side are simulation assumptions. Set the `PAPER_TRADER_WHOLE_ONLY` environment or repository variable to comma-separated symbols to limit fractional trading. Position cost is tracked on an average-cost basis. Earlier ledger entries retain the historical fee and opening-price model. Earlier marks used estimated liquidation value. New daily marks use closing prices, which can produce a one-time valuation change at the transition.

Sales can fund buys. The simulator tracks unsettled proceeds and restricts resale of quantities bought with them until the next settlement day. It adjusts splits from provider events and checks SEC exchange-removal notices for verified cash mergers. Ordinary dividends use prior-close holdings. Amounts due count toward equity and stay unavailable for buying until the close on or after a matching Nasdaq payment date. Provider dates can differ from actual broker credits. It does not model broker-specific eligibility changes, taxes, industry fees, order-book depth, queue priority or guaranteed fills. No live brokerage account is connected.

Reference materials include [Schwab fractional share availability](https://www.schwab.com/fractional-shares), [cash account guidance](https://www.schwab.com/learn/story/avoid-these-violations-when-trading-cash), [pricing](https://www.schwab.com/pricing) and [US exchange holidays](https://www.nyse.com/trade/hours-calendars).

Overnight observations are research only. The separate morning job checks market status before collecting positive-volume bars for the watchlist. The evening desk uses matching dated observations when available.

## Models and memory

| Work | Model | Runtime |
|---|---|---|
| Scout, strategist, classifier, analyst, skeptic, fundamental researcher, manager, reviewer | NVIDIA Nemotron 3.5 Super 120B | NVIDIA hosted API |
| Fallback for failed hosted questions | Qwen3.5 9B | llama.cpp on the runner |
| Headline sentiment | ProsusAI FinBERT | Rust with Candle |

The hosted client validates JSON responses, shares rate limits across workers and retries transient failures. The scheduled account checks a small structured answer before research. It tries Super first, then other [ranked models](scripts/select_model.py) on the same NVIDIA endpoint. The manual **Check hosted model** workflow starts with the largest candidate and stops at the first valid response. It sends no account data. A catalog entry alone does not establish access. The local Qwen fallback has a 65,536-token context for full portfolio reviews. Without an API key, the desk uses local inference. The first local run downloads llama.cpp and a 5.7 GB model.

SQLite stores the account, fills, headlines, sector notes, decisions, closed trades and transcripts on the `account` branch. Research includes earlier notes, original entry evidence and order-review outcomes. Current ownership comes from the ledger. The Ops tab shows call timings, failures, data-source requests and the model used for each answer.

## Run locally

Rust 1.88 or later is required.

```sh
cargo test --locked
cargo build --release --locked
./target/release/paper-trader run --db account.sqlite --output site
cp -r web/* docs/architecture.svg site/
python3 -m http.server 8000 --directory site
```

Open `http://localhost:8000`. A new database starts a separate $1,000 account. Existing databases retain their holdings and history.

Set `PAPER_TRADER_API_KEY` in your environment for hosted inference. The hosted configuration uses these defaults:

| Variable | Default |
|---|---|
| `PAPER_TRADER_API_URL` | `https://integrate.api.nvidia.com/v1` |
| `PAPER_TRADER_API_MODEL` | `nvidia/nemotron-3.5-super-vl-120b-a12b` |
| `PAPER_TRADER_API_RPM` | `20` |
| `PAPER_TRADER_API_TPM` | `60000` |
| `PAPER_TRADER_API_TIMEOUT_SECONDS` | `900` |
| `PAPER_TRADER_WORKERS` | `1` |

Set `SEC_CONTACT` to identify SEC data requests. Use `--minutes` to limit optional research. The default covers all candidates. Use a separate database for experimental `run --as-of` sessions. That feed reconstructs historical bars with current listings and an approximate attention history.

## Scheduled and repeated sessions

The dashboard shows the last decision and the next decision window in New York time using the same calendar as the watchdog. The account makes one new decision per US equity session. On holidays and weekends a scheduled check may succeed without making a new decision. For example, after Thursday, December 24, 2026, the next session was Monday, December 28. Its decision window opened at 4:30 p.m. Eastern.

The [account workflow](.github/workflows/account.yml) is scheduled for 4:37 p.m. New York time on weekdays, with backups at 00:47 and 03:23 UTC the following day. GitHub can delay or drop scheduled runs. The desk skips completed decisions and saves the ledger before publishing the dashboard.

The [watchdog](scripts/watchdog.py) checks at minutes 11 and 41 of every hour Monday through Saturday UTC. It reads [the saved decision and next settlement](https://github.com/mansoor-mamnoon/paper-trader/blob/account/site/api/schedule.json) directly from the account branch. Rust calculates settlement 30 minutes after the next trading close, including holidays and early closes. An overdue decision triggers a normal run unless one is active or started within ten minutes. After three attempts since settlement within a rolling 12 hours, the watchdog fails visibly. Check the [account logs](https://github.com/mansoor-mamnoon/paper-trader/actions/workflows/account.yml) for provider or data errors. A successful workflow alone cannot clear an overdue decision.

For a backup independent of GitHub cron, run `/usr/bin/python3 scripts/install-trigger.py` on a Mac with an authenticated GitHub CLI and write access to this repository. This installs a copy of the watchdog under `~/Library/Application Support/paper-trader/`. Run the installer again after changing the script. It checks every ten minutes while awake and catches up on wake. See `~/Library/Logs/paper-trader-trigger.log`. Both paths need GitHub API and Actions availability.

If the Nasdaq stock screener times out or returns fewer than 3,000 stocks, the [backup screen](src/desk/screener.rs) looks back at most five trading sessions for a direct Nasdaq list. It requires an intact snapshot of at least 500 distinct eligible stocks. A backup list cannot seed another backup. Rust validates current and prior closing prices, current volume and stock type against Yahoo Finance. It excludes split conflicts and checks the saved price against the snapshot session or its preceding close within 0.5%. It stops before processing the account if fewer than 90% of the saved stocks pass. Normal eligibility and execution checks still apply.

If no intact direct screen remains within five trading sessions, the [directory fallback](src/desk/screener/directory.rs) checks both Nasdaq Trader exchange directories and excludes funds and test issues. It uses saved sector and industry labels only for matching tickers and registered names from the past 60 days. The CompaniesMarketCap CSV must cover at least 90% of these matches. At least 500 stocks must pass the price and capitalization filters. At least 90% of those stocks must have validated Yahoo bars and a current close within 0.5% of the CSV price. Neither backup resets the five-session limit.

If the final Yahoo daily close is null, the desk can use the same response’s regular-market price for the latest settled session. The bar must start at the regular open, its positive volume must match the regular-market volume, and the price must fall within the day's range allowing half a cent for rounding. The quote timestamp must fall between the scheduled close and settlement 30 minutes later. A valid daily close always takes priority. The run log counts recoveries.

The dashboard flags these sessions. The backup can miss newly listed or newly eligible stocks. It estimates market capitalization from the original implied share count and the fresh close. A successful workflow can therefore report degraded data coverage. An early failure can leave the last completed dashboard published. Check the session date before using it.

```sh
gh secret set PAPER_TRADER_API_KEY
gh workflow run account.yml --ref main
```

To repeat the most recent evening, use **Stock paper account → Run workflow → repeat_day** with the recorded session date. The workflow archives the original database, runs the eight roles on a temporary copy and checks fills, trades and equity before promotion. It preserves the prior accounting while replacing that evening’s proposals. It uses the saved screen, dated headlines, measured prices and SEC annual and quarterly filings dated before the session. The account workflow refuses a replacement once the next sale window begins. The original screen may have retained only a subset of the market. Repeating a decision is retrospective research. A new model can contain knowledge from later dates.

For a controlled correction before the next execution window, select `revote` with `repeat_day`. Only the manager and reviewer run again. The workflow verifies that saved forecasts, annual financials and upstream transcripts remain unchanged. The new vote can replace pending paper orders. Run metrics count fresh calls, while the transcript includes reused research. The optional `cash_only` workflow setting with `repeat_day` handles an existing ballot that has yet to review residual cash.

If settlement completed but the evening decision failed and the execution window has passed, **Replay missed decision** accepts the account commit after that settlement, the session date and a verified NVIDIA model ID. This read-only workflow reconstructs the research on a copy. It uses the saved stock list, filters news and prices at the original cutoff and omits live popularity feeds. News availability and model knowledge can change. The workflow compares balances, positions, equity, fills and trades with the checkpoint and uploads an isolated artifact. It cannot submit historical orders to the paper account.

For a research-only comparison, run the **Isolated portfolio replay** workflow. It writes an artifact and has read-only repository permissions. The Rust `verify` command checks the manager’s plan against the serialized orders and optionally compares the balances, fills, equity history and closed trades with an original database.

```sh
./target/release/paper-trader verify --db trial/account.sqlite --previous snapshot/account.sqlite
```

## Reading the record

The [December 11 screened rerun](docs/SCREEN-2026-12-11.md) records both votes, turnover, unsupported claims and the proposed Monday trades. The [earlier December 11 decision review](docs/DECISIONS-2026-12-11.md) traces the original ballot, vetoes, corrections and pending orders. The [historical reviews](docs/) document earlier policies. The series spans several models, changes in valuation and execution rules, and reruns. An archived result cannot establish a profitable strategy. Model forecasts are uncalibrated. Use the [run log](https://github.com/mansoor-mamnoon/paper-trader/actions) to investigate missing or delayed updates.
