<div align="center">
<img src="docs/logo.svg" alt="Paper Trader" width="72">

# Paper Trader

A $1,000 paper account that trades US stocks from news and market attention. NVIDIA Nemotron 3 Ultra handles the research and decisions after each US close. The dashboard publishes holdings, orders, results and model transcripts.

[Dashboard](https://mansoor-mamnoon.github.io/paper-trader/) · [Ops](https://mansoor-mamnoon.github.io/paper-trader/#ops) · [Actions](https://github.com/mansoor-mamnoon/paper-trader/actions)
</div>

## Latest decision review

The December 4 funded replay closed at **$1,004.34** with six holdings, $0 cash and no pending orders. The broker recognized $229.04 from the AES cash merger in the December 3 checkpoint. The original CRWD, NET and QNT buy instructions filled at the December 4 open. The desk then completed 69 model calls. [Verified fills and cash reconciliation](https://github.com/mansoor-mamnoon/paper-trader/blob/2533e7a/archive/2026-12-04-funded/verification.json) · [Archived original ledger and funded checkpoint](https://github.com/mansoor-mamnoon/paper-trader/tree/2533e7a/archive/2026-12-04-funded) · [November 23 decision review](docs/SESSION-2026-11-23.md)

## Daily process

<img src="docs/architecture.svg" alt="Rust gathers data, six model agents decide, Rust keeps the books" width="100%">

Rust settles queued orders at the next session's open, applies fees and slippage, and updates the account. It screens US stocks using Reddit mentions, trending lists, price moves and trading volume. Eligible companies must be worth at least $5 billion, cost at least $3 a share and trade at least $25 million a day. Funds and other non-company securities are excluded.

When a held stock loses its current quote, the desk checks SEC exchange-removal filings for an effective, immediate all-cash common-share merger. It records the redemption and its source, closes the position, and makes the proceeds available for new decisions after settling earlier orders. Ambiguous terms or unavailable filings leave the holding in the ledger for another check. The scheduled job uses the repository variable `SEC_CONTACT` to identify its SEC requests.

FinBERT scores headline sentiment across the screened stocks and holdings. Twelve sector scouts write the newsbook, and a strategist selects up to three sectors with cited driver headlines. The research pool includes eight stocks from those sectors and four from the rest of the market.

A classifier labels headlines. An analyst builds each stock's case from a cited headline or a bullish sector driver. A skeptic checks the case against the same evidence. The manager reviews every holding and chooses any purchases. Rust checks the decisions, queues orders for the next open and saves the account.

## Trading rules

- Up to eight individual stocks, with cash allowed.
- A purchase cannot take a stock above 25% of account equity. Kept holdings receive no automatic top-ups.
- Purchases require a bullish case and completed skeptic research with a verdict of `stands` or `weakened` and a supporting quote matched to the cited source.
- For each holding, the manager identifies the strongest source for selling, weighs the strongest fact for keeping it, then chooses KEEP or SELL. Every proposed ordinary sale receives an independent factual check requiring a supporting quotation. Failed checks retain the holding; position-count trims remain possible.
- Sales fill before purchases, with a 0.1% fee and 0.2% adverse slippage on each side.
- Holdings can be sold at any age. There are no automatic stop-loss or take-profit orders.

## Overnight trading hours

Nasdaq and NYSE Arca scheduled 23/5 equities trading to start Sunday, December 6, 2026 at **9 p.m. New York time** (6 p.m. Pacific). The new overnight session runs from 9 p.m. to 4 a.m. before a trading day. The 8–9 p.m. ET pause, weekends, and exchange holidays still apply. [Nasdaq launch notice](https://www.nasdaqtrader.com/TraderNews.aspx?id=ETA2026-77)

Paper Trader keeps purchases and sales at the next regular opening auction, normally 9:30 a.m. ET. FINRA describes thinner overnight liquidity and wider spreads. The desk's five-minute price bars measure activity and cannot establish a bid, ask, or fillable size. [FINRA guidance](https://syndication.finra.org/content/extended-hours-trading-know-facts-0)

The morning research job first becomes eligible **Monday, December 7 at 4:17 a.m. ET**, after the first overnight session ends. It checks Nasdaq's 23/5 enablement, business day, trade date, and preceding 9 p.m. start before querying Yahoo Finance. It collects positive-volume five-minute bars for holdings, pending orders, and the previous desk's research list. The Stock research tab shows the first and last observed prices and coverage. The evening desk can use the archived observations for the matching date. Missing data leaves the normal daily strategy in place. A 6:17 a.m. ET retry covers a missed or empty first collection.

## Models and memory

| Work | Model | Runtime |
|---|---|---|
| Scout, strategist, classifier, analyst, skeptic, manager | NVIDIA Nemotron 3 Ultra 550B | NVIDIA hosted API |
| Fallback for failed hosted questions | Qwen3.5 9B | llama.cpp on the runner |
| Headline sentiment | ProsusAI FinBERT | Rust with Candle |

The hosted client validates JSON responses, shares rate limits across workers and retries transient failures. Nemotron's constrained requests disable thinking and request nonempty content. Without an API key, the desk uses local inference. The first local run downloads llama.cpp and a 5.7 GB model.

SQLite stores the account, fills, headlines, sector notes, decisions, closed trades and transcripts on the `account` branch. Research includes earlier notes, original entry evidence and order-review outcomes. Current ownership comes from the ledger. The Ops tab shows call timings, failures, data-source requests and the model used for each answer.

## Run locally

Rust 1.88 or later is required.

```sh
cargo test --locked
cargo build --release --locked
./target/release/paper-trader run --db account.sqlite --output site
cp -r web/* site/
python3 -m http.server 8000 --directory site
```

Open `http://localhost:8000`. A new database starts a separate $1,000 account. Existing databases retain their holdings and history.

Set `PAPER_TRADER_API_KEY` in your environment for hosted inference. The hosted configuration uses these defaults:

| Variable | Default |
|---|---|
| `PAPER_TRADER_API_URL` | `https://integrate.api.nvidia.com/v1` |
| `PAPER_TRADER_API_MODEL` | `nvidia/nemotron-3-ultra-550b-a55b` |
| `PAPER_TRADER_API_RPM` | `20` |
| `PAPER_TRADER_API_TPM` | `60000` |
| `PAPER_TRADER_API_TIMEOUT_SECONDS` | `900` |
| `PAPER_TRADER_WORKERS` | `1` |

Use `--minutes` to set a research budget in minutes; the default, `0`, researches every candidate. `--force` repeats an already processed session. `--as-of` accepts an RFC3339 cutoff for historical runs.

## Scheduled runs

GitHub Actions runs after the US close at 22:37 UTC, with catch-up triggers at 00:47 and 03:23 UTC. Completed sessions skip model work. A watchdog checks for missed runs at 07:17 UTC. The account is saved before GitHub Pages publication. A failed deployment gets one retry using the uploaded dashboard.

```sh
gh secret set PAPER_TRADER_API_KEY
gh workflow run account.yml --ref main
```

Schedules can be delayed or dropped. The project uses GitHub's public runners and NVIDIA's free prototyping endpoint; no paid fallback is configured.

## Records and limits

Detailed reviews remain in [docs](docs/), including the [November 19 decision review](docs/DECISIONS-2026-11-19.md), [exit review](docs/DECISIONS-2026-11-20.md) and [November 20 session](docs/SESSION-2026-11-20.md). Earlier provider measurements and replay tooling used DeepSeek. Their validator needs updating before it can validate a Nemotron replay.

No broker is connected. Free news feeds can be late or incomplete, and models can misread them. Daily bars cannot reproduce intraday execution. Historical runs use a current stock universe and models with later knowledge. A short record across changing desk versions cannot establish a trading edge. Nothing here is investment advice.
