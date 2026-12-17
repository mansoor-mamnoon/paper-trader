# Do stocks continue to outperform after a favorable results announcement?

## Protocol written before calculating returns

Test whether the market reaction around a reported event helps pick individual stocks for the next month. The hypothesis comes from [research on returns around earnings announcements](https://citeseerx.ist.psu.edu/document?doi=3cb316e8f28bc359cbb92fe985c9011a2998198f&repid=rep1&type=pdf). This study uses a different portfolio, timing rule and data source. Both historical periods have already been used to study other strategies. Treat every result as exploratory.

Use [SEC submissions](https://www.sec.gov/search-filings/edgar-application-programming-interfaces) including available older partitions back to 2017. Require an original [Form 8-K with Item 2.02](https://www.sec.gov/files/form8-k.pdf#page=14). The reported event date can differ from an earnings release, especially for a filing with several items. Exclude amendments, missing dates, reports filed over seven calendar days after the event and filings dated on or after the signal close. Use the latest reported event known then, at most 100 calendar days old. Skip an incomplete reaction window. Never substitute a previous event because the latest one had an unfavorable reaction.

For each stock and SPY compute the two-session total return from the close before the event through the close after the event session. For a nontrading event date start with the next session. Subtract SPY's return from the stock's return. Require a positive difference. Use the original [price study](RESEARCH.md) membership and 253 aligned daily observations, at most one security per SEC issuer in alphabetical order. Exclude stocks up at least 5% or down at least 8% on the signal day. No additional fundamental screen.

Rank at month end by the excess reaction and trade at the next open. Reserve 12 equal slots. Prefer incumbents remaining in the top 36 and skip candidates with a 63-session return correlation above 0.75 to a prior pick. Keep unfilled slots in cash. Use the same cost and distribution conventions as the price study. Record shortfalls, coverage and missing-mark losses. Compare the following portfolios.

- Primary monthly signal with 20 bp one-way slippage. Repeat with 50 bp.
- The same signal without preferring incumbents.
- The same positive-reaction universe ranked by the original lagged price score, with the same retention and correlation rules.
- The initial primary basket held through the end of each period. Dividends accumulate as cash.
- The original buffered price screen and SPY with reinvested distributions.

Start independently in January 2018 and January 2023. End the first panel in December 2022 and the second in August 2026. Also carry the original holdings continuously through August 2026, then report the separate change through December 11 using frozen end-of-August membership. Show compound growth, turnover, drawdown, rolling 12-month wins and the middle 95% of 5,000 paired six-month block resamples. On the continuous panel replay after removing each primary pick in turn, including all subsequent portfolio decisions.

Do not promote the signal if it trails SPY in either panel, fails the higher-cost comparison, or owes its continuous advantage to one company. Meeting these checks would justify a prospective paper comparison only. The experiment omits sector limits, order constraints and taxes. It uses the existing historical simulator's ex-date dividend cash and next opening prices. Missing issuers and price histories, current identifier mapping, disclosure delays and the many strategies previously examined can bias results.

### What does an individual rebalance add?

The initial buy-and-hold comparison can be sensitive to the first twelve names. Before looking at the results, add a second comparison for each monthly decision after initial entry. Clone the exact portfolio at the previous close including cash. Keep it unchanged for one calendar month, including any distributions and missing-mark losses. Compare the changed and unchanged portfolios at that month's final close. Divide the dollar difference by the previous close's value. Count wins and losses, report the arithmetic mean, and keep each observation. This measures whether the typical rebalance helped immediately after costs. Longer effects can be different. The starting portfolios change every month, so these differences cannot be compounded into a strategy.
