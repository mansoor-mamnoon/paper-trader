# Can the simulator hold what the shareholder receives?

On December 14 the manager approved a 2.39% position in Lantheus (LNTH). The saved file showed a $102 close, 3.78% annualized volatility, no headlines and a five-session forecast of 150 basis points above SPY. The reviewer cited earnings and cash generation. Both agents missed the merger.

The [August agreement](https://www.sec.gov/Archives/edgar/data/1521036/000119312526331138/d167446d8k.htm) and [Lantheus quarterly filing](https://www.sec.gov/Archives/edgar/data/1521036/000119312526448622/lnth-20260930.htm) describe $102.50 cash per share on closing and a nontransferable contingent value right worth up to $12 if milestones are achieved. The cash component was only 49 basis points above the signal price before costs. That spread ignores failure risk, timing and the value of the right. It cannot be compared directly to a five-session relative forecast. Neither completion nor any milestone payment is assumed.

The [dated scan](deal-scan-2026-12-14.json) from the [read-only workflow](https://github.com/mansoor-mamnoon/paper-trader/actions/runs/49484943044) covered all 31 saved issuers. The other merger proxy came from Victory Capital (VCTR). [Victory Capital's filing](https://www.sec.gov/Archives/edgar/data/1570827/000119312526448759/vctr-20260930.htm) describes its purchase of First Eagle. The listed buyer can remain in the portfolio. Financing, dilution and integration risk still matter.

## Rules

* For new decisions Rust reads EDGAR recent submissions once per known issuer. It retains the latest matching filing from 1 to 365 calendar days before the decision. It checks PREM14A, DEFM14A, PREM14C, DEFM14C, SC 14D9, SC 14D9C, SC 13E3 and amendments. A notice alone establishes neither the company's role nor a payout.
* An unknown issuer, failed lookup or unresolved notice prevents an increase. A reviewed buyer needs a matching issuer and filing accession. A new notice requires another review. Missing evidence never requires a liquidation. The filing scan is saved with the decision. A complete outage stops new research.
* The [review register](../data/transaction-terms.json) records the issuer, notice, evidence date, source and role. Evidence takes effect on the day after filing. Add a dated resolution when subsequent evidence warrants it. A reviewed contingent target stays restricted even if the original notice drops out of the scan.
* A standing purchase can expire before execution if the simulator cannot account for what shareholders would receive. A sale explicitly linked to that purchase expires too. Both paper portfolios observe the purchase restriction. The simulator keeps other orders and never creates an unapproved substitute. This is an accounting limitation of this project. It says nothing about order acceptance at a brokerage.

The December 14 vote preceded the scan and stays intact. At unchanged prices the restriction changes the next session's rehearsal from 11 fills to 10 and from $38.85 cash to $61.59. The price-only comparison also excludes the LNTH purchase. Neither portfolio has executed these simulated orders in this rehearsal.

## Blind spots

The register is manual. A deal can first appear in an 8-K, press release or other form outside the screen. A second transaction can obscure an older one. The recent submissions feed may cover less than a year. Older deals, new amendments, cancelled deals, ticker changes and missing identifiers all need attention. A clean scan cannot prove a stock is free of deal risk. Existing holdings still require verified corporate events for settlement. The system cannot value or service contingent rights.

To check the saved issuer list again, run `paper-trader deals --state site/api/state.json` with a valid SEC contact. The result uses the decision date and today's available filing history and review register. Keep the original scan for comparison.
