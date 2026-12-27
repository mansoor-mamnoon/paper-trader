"use strict";
// Paper Trader dashboard: reads api/state.json written by the Rust desk.

const $ = (id) => document.getElementById(id);
const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const usd = (v) => (v == null || isNaN(v) ? "–" : "$" + Number(v).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 }));
const pct = (v) => (v == null || isNaN(v) ? "–" : (v >= 0 ? "+" : "") + Number(v).toFixed(2) + "%");
const tone = (v) => (v > 0 ? "pos" : v < 0 ? "neg" : "");
const date = (t) => (t ? new Date(t * 1000).toLocaleDateString("en-US", { month: "short", day: "numeric" }) : "–");
const when = (t) => (t ? new Date(t * 1000).toLocaleString("en-US", { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }) : "–");
let DATA = null;
let SECTOR_NAMES = {};
const sectorName = (id) => SECTOR_NAMES[id] || id || "";
let CARD_SECTOR = {};
const sectorOf = (symbol, id) => sectorName(CARD_SECTOR[symbol] || id);

function tabs() {
  const buttons = [...document.querySelectorAll(".tabs button")];
  const show = (name) => {
    buttons.forEach((b) => b.setAttribute("aria-selected", String(b.dataset.tab === name)));
    document.querySelectorAll(".view").forEach((v) => (v.hidden = v.id !== "view-" + name));
    if (name === "history") loadCalls();
  };
  buttons.forEach((b) => b.addEventListener("click", () => { history.replaceState(null, "", "#" + b.dataset.tab); show(b.dataset.tab); }));
  const start = location.hash.slice(1);
  show(buttons.some((b) => b.dataset.tab === start) ? start : "today");
}

function stats(d) {
  const a = d.account;
  const positions = d.positions.reduce((s, p) => s + (p.market_value || 0), 0);
  const cells = [
    ["Equity", usd(a.equity), `<span class="${tone(a.return_pct)}">${pct(a.return_pct)}</span> since ${usd(a.start)}`],
    ["SPY price", usd(a.benchmark), `${pct(a.benchmark_return_pct)} over the same days`],
    ["Invested", usd(positions), `cash ${usd(a.cash)}` + (a.dividends_due ? ` · dividends due ${usd(a.dividends_due)}` : "")],
    ["Realized", usd(a.realized_pnl), `fees ${usd(a.fees)}, max drawdown ${(a.max_drawdown * 100).toFixed(1)}%`],
  ];
  $("stats").innerHTML = cells.map(([l, v, s]) => `<div class="card stat"><span class="label">${l}</span><strong>${v}</strong><small>${s}</small></div>`).join("");
}

function chart(points) {
  const svg = $("chart");
  if (!points.length) { svg.innerHTML = '<text x="20" y="40">No history yet</text>'; return; }
  const W = 900, H = 260, L = 56, R = 12, T = 14, B = 28;
  const values = points.flatMap((p) => [p.equity, p.benchmark]);
  let lo = Math.min(...values), hi = Math.max(...values);
  const pad = Math.max((hi - lo) * 0.12, 5); lo -= pad; hi += pad;
  const t0 = points[0].at, t1 = points[points.length - 1].at || t0 + 1;
  const x = (t) => L + ((t - t0) / Math.max(t1 - t0, 1)) * (W - L - R);
  const y = (v) => T + (1 - (v - lo) / (hi - lo)) * (H - T - B);
  const line = (k) => points.map((p, i) => (i ? "L" : "M") + x(p.at).toFixed(1) + " " + y(p[k]).toFixed(1)).join(" ");
  let grid = "";
  for (let i = 0; i <= 4; i++) {
    const v = lo + ((hi - lo) * i) / 4;
    grid += `<line class="grid" x1="${L}" x2="${W - R}" y1="${y(v)}" y2="${y(v)}"/><text x="4" y="${y(v) + 4}">$${v.toFixed(0)}</text>`;
  }
  grid += `<text x="${L}" y="${H - 6}">${date(t0)}</text><text x="${W - R - 50}" y="${H - 6}">${date(t1)}</text>`;
  svg.innerHTML = grid + `<path class="spy" d="${line("benchmark")}"/><path class="acct" d="${line("equity")}"/>`;
}

function holdings(d) {
  $("held-count").textContent = `${d.positions.length} of ${d.rules.max_positions}`;
  if (!d.positions.length) { $("holdings").innerHTML = '<p class="muted small">Nothing held yet. Orders are evaluated during the next session.</p>'; return; }
  const rows = d.positions
    .slice()
    .sort((a, b) => b.market_value - a.market_value)
    .map((p) => {
      const r = p.cost ? (p.market_value / p.cost - 1) * 100 : 0;
      return `<tr><td><b class="mono">${esc(p.symbol)}</b><div class="small muted">${esc(sectorOf(p.symbol, p.sector))}</div>${p.thesis ? `<div class="small">${esc(p.thesis)}</div>` : ""}</td>
        <td class="num">${usd(p.market_value)}</td><td class="num ${tone(r)}">${pct(r)}</td><td class="num">${date(p.opened_at)}</td></tr>`;
    }).join("");
  $("holdings").innerHTML = `<table><thead><tr><th>Stock</th><th class="num">Value</th><th class="num">Return</th><th class="num">Since</th></tr></thead><tbody>${rows}</tbody></table>`;
}

function pending(d) {
  const orders = Object.entries(d.pending || {});
  if (!orders.length) { $("pending").innerHTML = '<p class="muted small">No orders waiting.</p>'; return; }
  const total = orders.filter(([, o]) => o.side === "BUY").reduce((s, [, o]) => s + (o.weight || 1), 0);
  $("pending").innerHTML = '<ul class="list">' + orders
    .sort((a, b) => a[1].side.localeCompare(b[1].side) * -1)
    .map(([s, o]) => {
      const rounding = d.flat_price_preview?.rounding_only;
      const blocked = rounding || d.flat_price_preview?.execution_restrictions?.[s];
      const share = o.target_bps != null ? ` · target ${(o.target_bps/100).toFixed(2)}%` : o.side === "BUY" && total ? ` · ${Math.round(((o.weight || 1) / total) * 100)}% of the cash` : "";
      return `<li><div class="line"><span class="badge ${o.side.toLowerCase()}">${o.side}</span><b>${esc(s)}</b>${blocked ? '<span class="badge hot">Will expire</span>' : ""}<span class="small muted">${esc(sectorOf(s, o.sector))}${share}${o.target_bps != null ? " · portfolio review" : o.side === "SELL" && o.exit_checked ? " · fact-checked" : ""}</span></div><div class="small">${rounding ? "The rounded weights added to more than 100%. The original ballot called for holding every stock. No sale is required." : esc(o.reason)}</div></li>`;
    }).join("") + '</ul><p class="small muted" style="margin-top:8px">Target orders use 6:35 a.m. Pacific sale prices and 6:45 a.m. Pacific purchase prices. The simulator records fills after the close. Missing data can prevent a fill.</p>';
}

function today(d) {
  const r = d.latest;
  if (!r) { $("decisions").innerHTML = '<li class="muted">The desk has not run yet.</li>'; return; }
  $("today-day").textContent = r.day;
  const focus = (r.focus?.sectors || []).map(sectorName);
  $("focus").innerHTML = focus.length ? `<b>Sector focus:</b> ${esc(focus.join(", "))}. ${esc(r.focus.thesis)}` : esc(r.focus?.thesis || "");
  const order = { SELL: 0, BUY: 1, TOP_UP: 2, KEEP: 3 };
  const list = (r.decisions || []).slice().sort((a, b) => (order[a.kind] ?? 9) - (order[b.kind] ?? 9));
  $("decisions").innerHTML = list.length
    ? list.map((e) => `<li><div class="line"><span class="badge ${e.kind.toLowerCase()}">${e.kind.replace("_", " ")}</span><b>${esc(e.symbol)}</b></div><details><summary>Decision reason</summary><p class="small">${esc(e.text)}</p></details></li>`).join("")
    : '<li class="muted small">No decisions recorded for this day.</li>';
  const cancellations = (d.events || []).filter(([at, kind, message]) =>
    at >= r.at && kind === "cancelled" && message.startsWith("Cancelled pending "));
  if (cancellations.length) {
    $("decisions").innerHTML += cancellations.map(([at, , message]) =>
      `<li><span class="badge">ORDER CANCELLED</span> <span class="small muted">${esc(when(at))}</span><div class="small">${esc(message)}</div></li>`).join("");
  }
  const exitChecks = Object.entries(r.exit_checks || {});
  if (exitChecks.length) {
    $("decisions").innerHTML += `<li><details><summary>Exit checks (${exitChecks.length})</summary><ul class="list">` + exitChecks.map(([symbol, check]) =>
      `<li><span class="badge">EXIT CHECK</span> <b>${esc(symbol)}</b> · ${check.approved ? "approved" : "blocked"}<div class="small">${esc(check.reason)}</div>${check.proposed ? `<details><summary>Original proposed exit (model claim)</summary><p class="small">${esc(check.proposed)}</p></details>` : ""}${check.quote ? `<div class="small muted">Evidence: ${esc(check.quote)}</div>` : ""}</li>`).join("") + '</ul></details></li>';
  }
  $("note").innerHTML = r.note ? `<details><summary>Manager's note</summary><p class="small">${esc(r.note)}</p></details>` : "";
  const problems = r.problems || [];
  if (problems.length) {
    $("notice").hidden = false;
    $("notice").innerHTML = `${problems.length} problem${problems.length > 1 ? "s" : ""} in the ${esc(r.day)} run: ` + problems.slice(0, 3).map(esc).join("; ") + (problems.length > 3 ? " …" : "");
  }
}

function newsbook(d) {
  const focus = new Set(d.latest?.focus?.sectors || []);
  const bySector = {};
  for (const n of d.newsbook || []) (bySector[n.sector] ||= []).push(n);
  const ids = Object.keys(bySector).sort((a, b) => (focus.has(b) - focus.has(a)) || (bySector[b][0].heat - bySector[a][0].heat));
  $("sectors").innerHTML = ids.length ? ids.map((id) => {
    const [now, ...before] = bySector[id];
    return `<div class="card sector ${focus.has(id) ? "focus" : ""}">
      <div class="head"><h3>${esc(sectorName(id))}</h3><span class="badge ${now.outlook === "bullish" ? "buy" : now.outlook === "bearish" ? "hot" : ""}">${esc(now.outlook)}</span></div>
      <div class="label">${esc(now.day)} · heat ${now.heat}/10</div><div class="heat"><span style="width:${now.heat * 10}%"></span></div>
      <p class="small"><b>${now.driver ? esc(now.driver) : "No cited driver"}</b> ${esc(now.entry)}</p>
      ${now.day === d.latest?.day && d.latest?.tapes?.[id] ? `<details><summary>Recorded sector sample</summary><p class="small muted">${esc(d.latest.tapes[id])}</p></details>` : ""}
      ${before.length ? `<details><summary>Earlier entries (${before.length})</summary><ul class="list">${before.map((n) => `<li><span class="label">${esc(n.day)} · heat ${n.heat}</span><br>${esc(n.entry)}</li>`).join("")}</ul></details>` : ""}
    </div>`;
  }).join("") : '<div class="card muted">The newsbook is empty until the desk runs.</div>';
}

function factsLine(f) {
  const bits = [`${pct(f.change_1d)} today`];
  if (f.overnight) bits.push(`${pct(100 * (f.overnight.last_close / f.overnight.first_open - 1))} across observed overnight bars`);
  if (f.change_5d != null) bits.push(`${pct(f.change_5d)} 5d`);
  if (f.relative_volume != null) bits.push(`volume ${f.relative_volume.toFixed(1)}x`);
  if (f.reddit) bits.push(`Reddit ${f.reddit} (was ${f.reddit_before})`);
  if (f.trending?.length) bits.push("trending on " + f.trending.join(", "));
  return bits.join(" · ");
}

async function overnightResearch() {
  const day = new Intl.DateTimeFormat("sv-SE", { timeZone: "America/New_York" }).format(new Date());
  if (day < "2026-12-07") return;
  try {
    const response = await fetch(`api/overnight/${day}.json`, { cache: "no-store" });
    if (!response.ok) return;
    const snapshot = await response.json();
    if (snapshot.day !== day) return;
    const rows = Object.entries(snapshot.observations).map(([symbol, o]) =>
      [esc(symbol), usd(o.first_open), usd(o.last_close), pct(100 * (o.last_close / o.first_open - 1)), o.bars]);
    if (!rows.length) return;
    $("overnight").innerHTML = `<h2>Overnight research · ${esc(day)}</h2><p class="small muted">Observed five-minute bars with reported volume, 9 p.m. to 4 a.m. ET. Data available for ${rows.length} of ${snapshot.requested} watchlist symbols.</p>` +
      table(["Stock", "First observed open", "Last observed close", "Move", "Bars"], rows);
    $("overnight").hidden = false;
  } catch { /* The morning snapshot is optional. */ }
}

function dealNote(d, symbol) {
  const scan = d.latest?.research?.deals;
  const notice = scan?.notices?.[symbol];
  const blocked = d.flat_price_preview?.execution_restrictions?.[symbol];
  const review = blocked || notice?.review;
  const evidence = review?.source || notice?.url;
  const link = evidence?.startsWith("https://www.sec.gov/Archives/") ? ` <a href="${esc(evidence)}" rel="noopener">SEC filing</a>` : "";
  if (review) return esc(review.description) + link;
  if (notice) return `${esc(notice.form)} filed ${esc(notice.filed)}. Purchases paused pending review.${link}`;
  return scan && !scan.checked?.[symbol] ? "No transaction check available. Purchases paused." : "";
}

function desk(d) {
  const r = d.latest;
  const screen = r?.research?.screen;
  const cards = r?.cards || [];
  const scan = r?.research?.deals;
  const clipped = new Set(Object.entries(r?.research?.forecasts || {})
    .filter(([,f]) => !scan && [...(f.thesis || "")].length === 220 && !/[.!?]$/.test(f.thesis.trim()))
    .map(([s]) => s));
  const gaps = cards.filter(c => !r?.research?.financials?.[c.symbol]).map(c => c.symbol);
  $("screen").hidden = !screen?.day;
  if (screen?.day) {
    const note = r.sources?.find(s => s.name === "Historical stock screen");
    $("screen").innerHTML = `<div class="head"><h2>Lagged strength</h2><span class="label">${screen.evaluated} aligned histories</span></div>
      <p class="mono small">${esc(screen.leaders.join(" · ") || "No qualifying stocks")}</p>
      <p class="small muted">Research shortlist only. Returns compare each stock with SPY and exclude the most recent 21 sessions. ${esc(note?.detail)}</p>
      <p class="small">Annual SEC statements matched for ${cards.length-gaps.length} of ${cards.length} stocks at decision time.${gaps.length ? " Missing for " + esc(gaps.join(", ")) + "." : ""}</p>
      ${clipped.size ? `<p class="small"><b>${clipped.size} forecast explanations may be cut off.</b> They reach the old 220-character limit without ending punctuation. <a href="https://github.com/mansoor-mamnoon/paper-trader/blob/main/docs/VALUATION.md#incomplete-forecast-text">How new forecasts are checked</a></p>` : ""}
      ${scan ? `<p class="small">SEC transaction checks completed for ${cards.filter(c => scan.checked[c.symbol]).length} of ${cards.length} stocks. Notices found for ${esc(Object.keys(scan.notices).join(", ") || "no issuers")}.</p>` : ""}`;
  }
  const decided = {};
  for (const e of r?.decisions || []) decided[e.symbol] = e.kind;
  $("cards").innerHTML = cards.length ? cards.map((c) => {
    const heads = (c.headlines || []).map((h) => `<li><span class="badge ${["noise", "unrelated"].includes(h.label) ? "" : h.label === "bad_news" ? "hot" : "buy"}">${esc(h.label || "unlabelled")}${h.label ? " " + h.buzz : ""}</span> ${h.tone ? `<span class="badge tone ${esc(h.tone)}" title="FinBERT tone, -1 to +1">${esc(h.tone)} ${(h.tone_score >= 0 ? "+" : "") + Number(h.tone_score).toFixed(2)}</span> ` : ""}${h.link ? `<a href="${esc(h.link)}" rel="noopener">${esc(h.title)}</a>` : esc(h.title)} <span class="muted">${h.published > 0 ? "Published " + esc(new Date(h.published * 1000).toISOString().slice(0, 10)) : "Publication date unknown"} · first seen ${esc(h.day)}</span></li>`).join("");
    const verdict = decided[c.symbol];
    const forecast = r.research?.forecasts?.[c.symbol];
    const annual = r.research?.financials?.[c.symbol];
    const warning = d.valuation_warnings?.[c.symbol];
    const transaction = dealNote(d, c.symbol);
    const signal = screen?.signals?.[c.symbol], quarter = annual?.newer_quarter;
    const peers = screen?.correlated?.[c.symbol] || [];
    return `<div class="card" style="margin-top:18px">
      <div class="head"><div class="line"><b class="mono" style="font-size:1.1rem">${esc(c.symbol)}</b><span>${esc(c.name)}</span>${c.holding ? '<span class="badge keep">held</span>' : '<span class="badge">candidate</span>'}${verdict ? `<span class="badge ${verdict.toLowerCase()}">${verdict.replace("_", " ")}</span>` : ""}</div><span class="label">${esc(sectorName(c.sector))}</span></div>
      <p class="small mono">${esc(factsLine(c.facts))}</p>
      ${signal ? `<p class="small">Lagged excess over SPY · 12 months ${pct(100*signal.excess_12_1)} · 6 months ${pct(100*signal.excess_6_1)} · Annualized volatility ${(100*signal.volatility).toFixed(1)}% · vs 200-day average ${pct(100*signal.above_200)}${peers.length ? " · Correlation above 0.75 with " + esc(peers.join(", ")) : ""}</p>` : ""}
      <p class="small muted">${annual ? `<a href="https://www.sec.gov/edgar/browse/?CIK=${encodeURIComponent(annual.cik)}" rel="noopener">SEC financials</a> · Year ended ${esc(annual.period)} · Filed ${esc(annual.filed)} · Sales${annual.used_tax_inclusive_revenue ? " including assessed tax" : ""} ${usd(annual.revenue_usd)} · Net income ${usd(annual.net_income_usd)} · Operating cash ${usd(annual.operating_cash_usd)}` : esc(r.research?.unavailable?.[c.symbol] || "No qualifying annual statement available.")}</p>
      ${quarter ? `<p class="small">Quarter ended ${esc(quarter.period)} · Filed ${esc(quarter.filed)} · Sales${quarter.used_tax_inclusive_revenue ? " including assessed tax" : ""} ${usd(quarter.revenue_usd)} · Year-over-year change ${pct(quarter.revenue_growth_yoy_pct)} · Net income ${usd(quarter.net_income_usd)}</p>` : ""}
      ${transaction ? `<p class="small"><b>Transaction review</b> · ${transaction}</p>` : ""}
      ${warning ? `<p class="small"><span class="badge hot">Yield discrepancy</span> ${esc(warning)} Original forecast preserved below.</p>` : ""}
      ${forecast ? `<div class="forecast"><span class="label">Five sessions · uncalibrated estimate</span><p>${forecast.beat_spy_pct}% chance of beating SPY · ${pct(forecast.excess_bps/100)} expected excess · ${(forecast.downside_bps/100).toFixed(2)}% downside scenario</p><p>${esc(forecast.thesis)}${clipped.has(c.symbol) ? ' <span class="badge hot">Possibly cut off</span>' : ""}</p><p><i>Invalidated by ${esc(forecast.invalidation)}</i></p></div>` : ""}
      ${c.sector_tape || r.tapes?.[c.sector] ? `<details><summary>Recorded sector sample</summary><p class="small muted">${esc(c.sector_tape || r.tapes[c.sector])}</p></details>` : ""}
      ${heads ? `<ul class="heads">${heads}</ul>` : '<p class="small muted">No headlines found.</p>'}
      ${c.holding?.entry_evidence ? `<p class="small"><b>Entry evidence (historical context):</b> ${esc(c.holding.entry_evidence.title)}</p>` : ""}
      ${(c.holding?.reviews || []).length ? `<details><summary>Prior order review outcomes</summary><ul class="list">${c.holding.reviews.map((review) => `<li class="small">${esc(review)}</li>`).join("")}</ul></details>` : ""}
      <div class="argue">
        <div><span class="label">Analyst${c.case ? ` · ${esc(c.case.catalyst)} · upside ${c.case.upside}/10` : ""}</span><p class="small">${c.case ? esc(c.case.thesis) + (c.case.evidence ? `<br><b>Rests on:</b> ${esc(c.case.evidence)}` : "") + `<br><i>Wrong if: ${esc(c.case.kill)}</i>` : "No case was made."}</p></div>
        <div class="skeptic"><span class="label">Skeptic${c.rebuttal ? ` · case ${esc(c.rebuttal.verdict)}${c.rebuttal.priced_in ? " · priced in" : ""}` : ""}</span><p class="small">${c.rebuttal ? esc(c.rebuttal.objection) : "No rebuttal."}</p>${c.rebuttal && "support_quote" in c.rebuttal ? `<p class="small muted">${c.rebuttal.support_quote ? "Purchase evidence: " + esc(c.rebuttal.support_quote) : "No verified purchase citation."}</p>` : ""}</div>
      </div></div>`;
  }).join("") : '<div class="card muted">No stocks were argued yet.</div>';
}

function historyView(d) {
  $("days").innerHTML = (d.days || []).map((day) => {
    const moves = (day.decisions || []).filter((e) => !["KEEP","HOLD","SKIP"].includes(e.kind)).map((e) => `<span class="badge ${e.kind.toLowerCase()}">${e.kind.replace("_", " ")} ${esc(e.symbol)}</span>`).join(" ");
    const kept = (day.decisions || []).filter((e) => ["KEEP","HOLD"].includes(e.kind)).map((e) => e.symbol);
    return `<li><div class="line"><b>${esc(day.day)}</b><span class="small muted">${esc((day.focus?.sectors || []).map(sectorName).join(", "))}</span></div>
      <div style="margin:6px 0">${moves || '<span class="small muted">No changes.</span>'}${kept.length ? ` <span class="small muted">kept ${esc(kept.join(", "))}</span>` : ""}</div>
      ${day.note ? `<div class="small">${esc(day.note)}</div>` : ""}
      <div class="small muted mono">${day.funnel ? `${day.funnel.eligible} eligible · ${day.funnel.screened} screened · ${day.funnel.candidates} candidates · ${day.funnel.calls} model calls · ${Math.round(day.funnel.minutes)} min` : ""}</div></li>`;
  }).join("") || '<li class="muted">No days yet.</li>';
  const trades = d.trades || [];
  $("trades").innerHTML = trades.length ? `<table><thead><tr><th>Stock</th><th>Catalyst</th><th class="num">Return</th><th class="num">Held</th><th>Why sold</th></tr></thead><tbody>${trades.map((t) => `<tr><td><b class="mono">${esc(t.symbol)}</b></td><td>${esc(t.catalyst || "–")}</td><td class="num ${tone(t.return_pct)}">${pct(t.return_pct)}</td><td class="num">${Math.max(0, Math.round((t.closed_at - t.opened_at) / 86400))}d</td><td class="small">${esc(t.exit_reason)}</td></tr>`).join("")}</tbody></table>` : '<p class="muted small">No closed trades yet.</p>';
  const fills = d.fills || [];
  const nyTime = new Intl.DateTimeFormat("en-US", { timeZone: "America/New_York", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
  const timestamp = (t) => t > 0 ? nyTime.format(t * 1000) : "–";
  $("fills").innerHTML = fills.length ? `<table><thead><tr><th>Ordered (ET)</th><th>Filled (ET)</th><th>Side</th><th>Stock</th><th class="num">Shares</th><th class="num">Price</th><th class="num">P&amp;L</th></tr></thead><tbody>${fills.slice(0, 60).map((f) => `<tr><td>${timestamp(f.signal_at)}</td><td>${timestamp(f.at)}</td><td><span class="badge ${f.side.toLowerCase()}">${f.side}</span></td><td><b class="mono">${esc(f.symbol)}</b></td><td class="num">${f.quantity.toFixed(4)}</td><td class="num">${usd(f.price)}</td><td class="num ${tone(f.realized_pnl)}">${f.side === "SELL" ? usd(f.realized_pnl) : ""}</td></tr>`).join("")}</tbody></table>` : '<p class="muted small">No fills yet.</p>';
}

let callsLoaded = false;
async function loadCalls() {
  if (callsLoaded || !DATA?.latest?.day) return;
  callsLoaded = true;
  try {
    const res = await fetch(`api/calls/${DATA.latest.day}.json`, { cache: "no-store" });
    if (!res.ok) throw new Error(res.status);
    const calls = await res.json();
    $("calls").innerHTML = calls.map((c) => `<details><summary>${esc(c.agent)} · ${esc(c.subject)} · ${esc(c.model)} · ${c.seconds.toFixed(0)}s ${c.ok ? "" : "· FAILED"}</summary><p class="label" style="margin-top:8px">Asked</p><pre class="transcript">${esc(c.user)}</pre><p class="label">Answered</p><pre class="transcript">${esc(c.response)}</pre></details>`).join("");
  } catch {
    $("calls").innerHTML = '<p class="muted small">No transcripts for this day.</p>';
  }
}

function how(d) {
  $("agents").innerHTML = `<table><thead><tr><th>Agent</th><th>Job</th><th>Model</th></tr></thead><tbody>${d.desk.agents.map((a) => `<tr><td><b class="mono">${esc(a.name)}</b></td><td class="small">${esc(a.job)}</td><td class="small">${esc(d.latest?.models?.[a.name] || a.model)}</td></tr>`).join("")}<tr><td><b class="mono">finbert</b></td><td class="small">Scores headline sentiment from -1 to +1</td><td class="small">ProsusAI FinBERT, run in Rust</td></tr></tbody></table>`;
  const r = d.rules;
  $("rules").innerHTML = [
    `Aim for ${r.min_positions ?? 10}–${r.max_positions} individual US stocks. SPY is only a benchmark.`,
    `Companies must be worth at least $${(r.min_market_cap / 1e9).toFixed(0)} billion, trade at $${r.min_price} or more and record $${(r.min_dollar_volume / 1e6).toFixed(0)} million in daily turnover.`,
    `Target limits are ${r.max_weight * 100}% per company and ${(r.max_sector ?? 0.30)*100}% per sector. Weights can drift after execution.`,
    "New buys require 253 aligned sessions. A gain of 5% or a decline of 8% prevents increases that day. High volatility and correlation can lower the permitted weight.",
    "The trend ranking compares six- and twelve-month returns with SPY, ending 21 trading days ago. It favors persistent strength above the 200-day average and gives qualifying holdings priority.",
    "Quality, momentum and events are separate ways to qualify. Retained holdings can stay without qualifying for an increase.",
    `An increase needs a forecast above SPY by more than ${Math.round(r.slippage * 20000)} basis points, the modeled round-trip cost. Forecasts can be wrong.`,
    "When a sale depends on a better investment, the remaining purchases must still justify it after vetoes and trading costs. The reviewer can separately approve sales for risk or a broken thesis.",
    "The manager ranks purchases and expresses each preference in units. The desk fits the proposal into one 100% budget, including cash and unpaid dividends.",
    "When cash runs short, the desk can shrink purchases and propose partial trims of flexible holdings. The purchase mix must beat each funding source after estimated costs. The reviewer can veto either side. Exposure limits can still require a sale.",
    `Target trades model zero online commission and ${(r.slippage * 100).toFixed(1)}% adverse slippage per side. Sale-funded shares are restricted until settlement.`,
    "Dividends use the share count before the ex-date. Unpaid amounts count toward equity. The simulator credits cash after the close on or after a matching Nasdaq payment date.",
    "If a holding stops quoting, the broker checks SEC exchange notices for a cash merger. A verified redemption credits cash for future decisions and appears in closed trades.",
    "Overnight observations inform research. Day orders use positive-volume regular-session bars, sales first.",
    "Holdings can be sold at any age. There are no automatic stop-loss or take-profit orders.",
  ].map((t) => `<li>${esc(t)}</li>`).join("");
  const sources = d.latest?.sources || [];
  const sourceDay = d.latest?.listing_source_day;
  let stocks = "Nasdaq stock screener for US listings.";
  if (sourceDay && sourceDay === d.latest.day) {
    stocks = "Backup screen using Nasdaq Trader exchange directories, CompaniesMarketCap estimates and fresh Yahoo Finance prices and volume. Only stocks with a matching saved industry classification qualify.";
  } else if (sourceDay) {
    stocks = `Backup screen using the ${sourceDay} stock list and fresh Yahoo Finance prices and volume. Market caps are estimates. Newly eligible stocks may be missing.`;
  }
  const fixed = [stocks, "Nasdaq Trader symbol directory: the list of funds to exclude", "SEC Company Facts for annual filings and newer reported quarters", "Yahoo Finance for daily bars, regular-session execution windows and issuer news", "Google News and Bing News: sector news searches"];
  $("sources").innerHTML = fixed.map((t) => `<li>${esc(t)}</li>`).join("") + sources.map((s) => `<li>${esc(s.name)}: <span class="${s.ok ? "pos" : "neg"}">${s.ok ? "answered" : "failed"}</span> <span class="muted">${esc(s.detail)}</span></li>`).join("");
}

const secs = (v) => {
  if (v == null || isNaN(v)) return "–";
  if (v >= 3600) return `${Math.floor(v / 3600)}h ${Math.round((v % 3600) / 60)}m`;
  if (v >= 60) return `${Math.floor(v / 60)}m ${Math.round(v % 60)}s`;
  return `${v.toFixed(v < 10 ? 1 : 0)}s`;
};
const num = (v) => (v == null || isNaN(v) ? "–" : Number(v).toLocaleString("en-US", { maximumFractionDigits: 1 }));
const table = (head, rows) => rows.length
  ? `<table><thead><tr>${head.map((h) => `<th class="${h.endsWith(" ") ? "" : "num"}">${h.trim()}</th>`).join("")}</tr></thead><tbody>${rows.map((r) => `<tr>${r.map((c, i) => `<td class="${i === 0 ? "" : "num"}">${c}</td>`).join("")}</tr>`).join("")}</tbody></table>`
  : '<p class="muted small">Nothing recorded for this run yet.</p>';

function ops(d) {
  const r = d.latest;
  const m = r?.metrics;
  if (!m || !m.seconds) {
    $("ops-stages").innerHTML = '<p class="muted small">The next run records its metrics here.</p>';
    return;
  }
  $("ops-day").textContent = `${r.day} · run ${secs(m.seconds)}`;
  const agents = m.agents || [];
  const writeTps = m.model_seconds ? agents.reduce((s, a) => s + a.completion_tokens, 0) / Math.max(1, agents.reduce((s, a) => s + (a.tokens_per_second ? a.completion_tokens / a.tokens_per_second : 0), 0)) : 0;
  const calls = agents.reduce((s, a) => s + a.calls, 0);
  const failed = agents.reduce((s, a) => s + a.failures, 0);
  const cells = [
    ["Run time", secs(m.seconds), `${m.workers || 1} model workers · ${secs(m.model_seconds)} summed call time; concurrent calls overlap`],
    ["Model calls", num(calls), `${failed} failed · ${secs(calls ? m.model_seconds / calls : 0)} each on average`],
    ["Tokens", `${num(m.prompt_tokens / 1000)}k in`, `${num(m.completion_tokens / 1000)}k out · writes ${num(writeTps)} tokens/s`],
    ["Turnover", `${num(m.trading?.turnover_pct)}%`, `${m.trading?.fills ?? 0} fills · fees ${usd(m.trading?.fees)}`],
  ];
  $("ops-stats").innerHTML = cells.map(([l, v, s]) => `<div class="card stat"><span class="label">${l}</span><strong>${v}</strong><small>${s}</small></div>`).join("");
  const stages = m.stages || [];
  const top = Math.max(...stages.map((st) => st.seconds), 1);
  $("ops-stages").innerHTML = '<div class="bars">' + stages.map((st) => {
    const sub = st.name.includes(": ");
    return `<div class="barrow ${sub ? "sub" : ""}"><span>${esc(st.name)}</span><span class="track"><i style="width:${Math.max(0.5, (st.seconds / top) * 100)}%"></i></span><span class="num">${secs(st.seconds)}</span></div>`;
  }).join("") + `</div><p class="small muted" style="margin-top:10px">Indented rows are steps inside the first stage. Total run ${secs(m.seconds)}.</p>`;
  $("ops-agents").innerHTML = table(["Agent ", "Calls", "Failed", "Total", "Average", "Slowest", "Tokens in", "Tokens out", "Read tok/s", "Write tok/s"],
    agents.map((a) => [`<b class="mono">${esc(a.agent)}</b><div class="small muted">${esc(a.model)}</div>`, a.calls, a.failures, secs(a.seconds), secs(a.seconds / Math.max(1, a.calls)), secs(a.max_seconds), num(a.prompt_tokens), num(a.completion_tokens), num(a.prompt_per_second), num(a.tokens_per_second)]));
  $("ops-slowest").innerHTML = table(["Call ", "Time", "In", "Out"],
    (m.slowest || []).map((c) => [`${esc(c.agent)} · ${esc(c.subject)}`, secs(c.seconds), num(c.prompt_tokens), num(c.completion_tokens)]));
  $("ops-model").innerHTML = table(["Event ", "Time"],
    (m.model || []).map((e) => [`<b>${esc(e.kind)}</b> ${esc(e.model)}<div class="small muted">${esc(e.detail)}</div>`, secs(e.seconds)]));
  $("ops-sources").innerHTML = table(["Source ", "Requests", "Failed", "Average", "Slowest", "Total", "Data"],
    (m.sources || []).slice().sort((a, b) => b.total_ms - a.total_ms).map((x) => [esc(x.source), x.requests, x.failures, secs(x.total_ms / Math.max(1, x.requests) / 1000), secs(x.max_ms / 1000), secs(x.total_ms / 1000), `${num(x.bytes / 1e6)} MB`]));
  const mc = m.machine || {};
  $("ops-machine").innerHTML = [
    ["Trigger", mc.trigger],
    ["Run", mc.run_id ? `<a href="https://github.com/mansoor-mamnoon/paper-trader/actions/runs/${esc(mc.run_id)}">${esc(mc.run_id)}</a>` : "local"],
    ["Code", mc.git_sha ? `<a href="https://github.com/mansoor-mamnoon/paper-trader/commit/${esc(mc.git_sha)}">${esc(mc.git_sha)}</a>` : "–"],
    ["Machine", `${esc(mc.os)} · ${mc.cores} cores · ${num((mc.ram_mb || 0) / 1024)} GB`],
    ["CPU", esc(mc.cpu || "–")],
    ["Started", when(m.started_at)],
    ["Ledger size", `${num((m.database_bytes || 0) / 1e6)} MB`],
  ].map(([k, v]) => `<li><b>${k}:</b> ${v}</li>`).join("");
  const t = m.trading || {};
  $("ops-trading").innerHTML = [
    ["Fills at this open", t.fills ?? 0],
    ["Bought", usd(t.bought)],
    ["Sold", usd(t.sold)],
    ["Fees", usd(t.fees)],
    ["Turnover", `${num(t.turnover_pct)}% of the account`],
    ["Next-session orders", t.orders_queued ?? 0],
    ["Funnel", r.funnel ? `${num(r.funnel.listed)} ${r.listing_source_day ? "revalidated from " + esc(r.listing_source_day) : "listed"} → ${num(r.funnel.eligible)} eligible → ${r.funnel.screened} screened → ${r.funnel.candidates} candidates · ${r.funnel.headlines} headlines argued · ${r.funnel.headlines_read ?? 0} fresh headlines read by FinBERT` : "–"],
  ].map(([k, v]) => `<li><b>${k}:</b> ${v}</li>`).join("");
  $("ops-history").innerHTML = table(["Day ", "Run", "Model", "Calls", "Failed", "Tokens in", "Tokens out", "Turnover", "Fees", "Problems"],
    (d.days || []).map((day) => {
      const x = day.metrics || {};
      const n = (x.agents || []).reduce((s, a) => s + a.calls, 0);
      const f = (x.agents || []).reduce((s, a) => s + a.failures, 0);
      return [esc(day.day), secs(x.seconds || (day.funnel?.minutes || 0) * 60), secs(x.model_seconds), n || day.funnel?.calls || 0, f, num(x.prompt_tokens), num(x.completion_tokens), x.trading ? `${num(x.trading.turnover_pct)}%` : "–", x.trading ? usd(x.trading.fees) : "–", (day.problems || []).length];
    }));
  const problems = (r.problems || []).map((p) => `<li><span class="badge hot">problem</span> ${esc(p)}</li>`);
  const events = (d.events || []).map(([at, kind, msg]) => `<li><span class="badge">${esc(kind)}</span> <span class="muted">${when(at)}</span> ${esc(msg)}</li>`);
  $("ops-events").innerHTML = problems.concat(events).join("") || '<li class="muted">None.</li>';
}

function paired(d) {
  const box = $("paired");
  const rows = d.outcomes?.paired || [];
  const sim = d.flat_price_preview, control = sim?.price_control;
  box.hidden = !control && !rows.length;
  if (box.hidden) return;
  const bp = v => v == null ? "—" : (v > 0 ? "+" : "") + (10000*v).toFixed(1);
  const recent = d.recent_comparisons || [];
  const dollars = n => n == null ? "—" : `<span class="${tone(n)}">${n < 0 ? "−" : n > 0 ? "+" : ""}${usd(Math.abs(n))}</span>`;
  const comparison = control ? [
    ["Agents",sim.fills,usd(sim.traded),usd(sim.cost),usd(sim.cash)],
    ["Price leaders",control.fills,usd(control.traded),usd(control.cost),usd(control.cash)]
  ] : [];
  const names = control ? Object.entries(control.targets_bps).filter(([,n]) => n > 0)
    .map(([s,n]) => esc(s)+" "+(n/100).toFixed(2)+"%") : [];
  box.innerHTML = `<div class="head"><h2>Did the agents add value?</h2><span class="label">Matched paper trades</span></div>
    ${control ? `<p class="small">Rehearsal at unchanged prices for ${esc(sim.day)}. Both portfolios start with the same holdings and cash. Only the agents’ orders enter the paper account.</p>
    <div class="scroll">${table(["Decision","Fills","Traded","Slippage","Cash left"],comparison)}</div>
    <details><summary>Price rule · ${names.length} target stocks</summary><p class="small mono">${names.join(" · ") || "All cash"}</p></details>` : ""}
    ${rows.length ? `<p class="small">Average difference after costs, in basis points. A positive final column favors the agents. 100 basis points equal one percentage point.</p>
    <div class="scroll">${table(["Through","Scored","Agents vs hold","Price rule vs hold","Agents vs price rule"],
      rows.map(x => [x.sessions === 1 ? "First close" : "Fifth close",x.scored+" / "+x.recorded,bp(x.desk_vs_hold),bp(x.screen_vs_hold),bp(x.desk_vs_screen)]))}</div>` :
    '<p class="small">No paired results yet. The first comparison needs closing prices after the orders execute.</p>'}
    ${recent.length ? `<details id="daily-comparison" open><summary>Each trading day versus holding</summary>
    <div class="scroll">${table(["First close","Agent fills","Agents","Price rule"], recent.map(r => [esc(r.close), r.fills, dollars(r.agent_usd), dollars(r.rule_usd)]))}</div>
    <p class="small muted">Each amount measures the difference from leaving that morning’s starting positions unchanged through the close. Each day has a different starting account. A dash means the comparison is incomplete.</p></details>` : ""}
    <p class="small muted">The price rule spreads capital across the saved price leaders within exposure limits. Each comparison uses filled quantities and prices from both trading windows. Missing data can leave a pair unscored. Five-session windows overlap. <a href="https://github.com/mansoor-mamnoon/paper-trader/blob/main/docs/PAIRED.md">Read the method</a></p>`;
}

function cadence(d) {
  const box = $("cadence"), c = d.outcomes?.cadence;
  const reversals = Object.entries(d.early_reversals || {});
  box.hidden = !c && !reversals.length;
  if (box.hidden) return;
  const pctWeight = x => (x / 100).toFixed(2) + "%";
  reversals.sort((a,b) => b[1].beyond_stock_cap_bps - a[1].beyond_stock_cap_bps);
  const notes = reversals.map(([s,x]) => {
    const a = x.cap_only_preview;
    const prev = x.previous;
    const cap = x.side === "SELL" && x.stock_cap_bps > 0 ? x.beyond_stock_cap_bps ?
      ` The 15% stock cap requires selling ${pctWeight(x.stock_cap_bps)} of equity. The remaining ${pctWeight(x.beyond_stock_cap_bps)} goes beyond that limit.` : " This entire cut brings the stock back to the 15% limit." : "";
    const forecast = x.new_excess_bps == null || !x.beyond_stock_cap_bps ? "" : ` The new five-session forecast versus SPY changed from ${pct(prev.original_excess_bps/100)} to ${pct(x.new_excess_bps/100)}.`;
    const alternative = a?.target_bps != null ? ` Keeping ${esc(s)} at ${pctWeight(a.target_bps)} instead would leave ${usd(a.cash)} cash and ${(100*a.invested).toFixed(2)}% invested at unchanged prices. Other executable targets stay fixed.` : "";
    return `<li><b>${esc(s)}</b> · ${x.side === "SELL" ? "Sell" : "Buy"} ${pctWeight(x.change_bps)} of equity after ${prev.sessions_completed} of 5 sessions.${cap}${forecast}${alternative}</li>`;
  });
  const row = (label,r) => [label, r.scored + " / " + r.due, r.scored ? r.ahead + " / " + r.scored : "—",
    r.mean_daily_vs_frozen == null ? "—" : pct(r.mean_daily_vs_frozen*100), r.mean_turnover == null ? "—" : (r.mean_turnover*100).toFixed(2) + "%"];
  box.innerHTML = `<div class="head"><h2>Does trading again pay?</h2><span class="label">Five-session comparison</span></div>
    ${notes.length ? `<p class="small">Orders that would reverse part or all of a recent trade before its forecast ends</p><ul class="list small">${notes.join("")}</ul>` : ""}
    ${c ? `<p class="small">Compare the next four sessions of actual paper trades with keeping the first closing portfolio unchanged. Latest period · ${esc(c.latest_start)} to ${esc(c.latest_end)}.</p>
    ${c.rolling.due ? `<div class="scroll">${table(["Windows","Scored / due","Ahead","Mean vs holding","Mean traded"],[row("Non-overlapping",c.non_overlapping),row("Rolling",c.rolling)])}</div>` :
    '<p class="small muted">Waiting for the fifth close. No results yet.</p>'}` : ""}
    <p class="small muted">Positive differences favor daily trading after costs. Rolling periods share trading days. The alternatives shown here cannot change orders. <a href="https://github.com/mansoor-mamnoon/paper-trader/blob/main/docs/CADENCE.md">Review the comparison</a></p>`;
}

function budget(p) {
  const box = $("budget");
  if (!box) return; // A cached page may predate this panel.
  const prefs = p.preference_units || {};
  box.hidden = !Object.keys(prefs).length;
  if (box.hidden) return; // Older reports only contain absolute requests.
  const weight = bps => (bps / 100).toFixed(2) + "%";
  const stocks = p.targets.reduce((sum, t) => sum + t.target_bps, 0);
  const cash = p.cash_bps - (p.due_bps || 0);
  const total = stocks + p.cash_bps;
  const trims = Object.entries(p.funding_trims || {});
  const target = new Map(p.targets.map(t => [t.choice.symbol, t]));
  const symbols = new Set([...target.keys(), ...Object.keys(prefs)]);
  const rows = [...symbols].map(symbol => {
    const t = target.get(symbol);
    const result = p.blocks?.[symbol] ? "Veto" : p.funding_trims?.[symbol] ? "Fund buys" : t?.action || "Skipped";
    return [`<b class="mono">${esc(symbol)}</b>`, weight(t?.current_bps || 0),
      esc(prefs[symbol] ?? "—"), weight(t?.target_bps || 0), esc(result)];
  });
  const funding = trims.map(([s,b]) => `<b>${esc(s)}</b> ${weight(b)}`).join(" · ");
  box.innerHTML = `<div class="line"><span class="badge ${total === 10000 ? "keep" : "hot"}">${weight(total)} total</span>
    <span>${weight(stocks)} stocks</span><span>${weight(cash)} free cash</span>
    ${p.due_bps ? `<span>${weight(p.due_bps)} dividends due</span>` : ""}</div>
    ${funding ? `<p class="small">Proposed trims to fund buys · ${funding}</p>` : ""}
    <details><summary>Compare model preferences and reviewed targets</summary>
    <p class="small muted">The last manager vote expressed preferences in units. A preference of 100 units allows up to 1% of equity. That vote sent a proposal to review with ${weight(p.requested_bps)} to stocks. A separate cash review can increase final targets.</p>
    <div class="scroll">${table(["Stock ", "Held", "Units", "Target", "Review"], rows)}</div>
    <p class="small muted">Funding trims depend on approved buys. The order list shows what is pending for the next session.</p></details>${verdicts(p)}`;
}

// Every recorded opinion across both votes, including ones sent back.
function verdicts(p) {
  const rows = p.verdicts || [];
  if (!rows.length) return "";
  const redone = rows.filter(v => v.correction).length;
  return `<details><summary>${rows.length} review ${rows.length === 1 ? "decision" : "decisions"}${redone ? ` · ${redone} sent back for a second answer` : ""}</summary>
    <div class="scroll">${table(["Stock ", "Change", "Decision", "Basis", "Reason"], rows.map(v => [
      `<b class="mono">${esc(v.symbol)}</b>`,
      `${(v.from_bps / 100).toFixed(2)}% → ${(v.to_bps / 100).toFixed(2)}%`,
      v.approve ? "Approved" : v.basis === "invalid" ? "No valid review" : "Veto",
      esc(v.basis.replace("_", " ")),
      esc(v.reason) + (v.correction ? `<br><span class="muted">Sent back once · ${esc(v.correction)}</span>` : "")]))}</div>
    <p class="small muted">Rust deducts trading costs before review. Quality and momentum purchases do not need news. An answer that breaks either rule is asked again once. A second failure leaves the holding unchanged.</p></details>`;
}

function portfolio(d) {
  paired(d);
  cadence(d);
  const research = d.latest?.research, p = research?.plan, o = d.outcomes;
  const f = d.forward;
  $("forward").hidden = !f;
  if (f) {
    $("forward").innerHTML = `<div class="head"><h2>Since the new screen</h2><span class="label">${esc(f.start)} through ${esc(f.through)}</span></div>
      <div class="line">Paper account <b>${pct(100*f.return)}</b> · SPY with dividends <b>${pct(100*f.spy_return)}</b> · Difference <b class="${tone(f.excess)}">${(100*f.excess).toFixed(2)} pp</b></div>
      <p class="small muted">Measured from ${usd(f.basis)} at closing prices. Includes simulated trading costs and holds SPY distributions in cash. The earlier ledger used estimated sale proceeds to value stocks. <a href="https://github.com/mansoor-mamnoon/paper-trader/blob/main/docs/CADENCE.md#december-16-audit">December 16 audit and dividend error</a></p>`;
  }
  $("allocation").hidden = !p;
  $("outcomes").hidden = !o?.recorded;
  if (p) {
    $("plan-day").textContent = d.latest.day + (research.reused_calls ? ` · New vote using ${research.reused_calls} saved research calls` : research.replay ? " · Rerun" : "");
    budget(p);
    $("allocation-plot").src = "allocation.svg?v=" + d.generated_at;
    const mix = {quality:0, momentum:0, event:0, cash:p.cash_bps - (p.due_bps || 0)};
    if (p.due_bps) mix["dividends due"] = p.due_bps;
    for (const t of p.targets) if (t.target_bps) mix[t.choice.sleeve] = (mix[t.choice.sleeve] || 0) + t.target_bps;
    $("mix").innerHTML = Object.entries(mix).map(([k,v]) => `<span>${esc(k)} <b>${(v/100).toFixed(2)}%</b></span>`).join("");
    const warnings = Object.entries(d.valuation_warnings || {}).filter(([s]) => d.pending?.[s]).map(([,message]) => message);
    $("valuation-warnings").hidden = !warnings.length;
    $("valuation-warnings").textContent = "Pending order evidence · " + warnings.join(" ") + " The original rationale is preserved in the decision record.";
    if (warnings.length) {
      const method = document.createElement("a");
      method.href = "https://github.com/mansoor-mamnoon/paper-trader/blob/main/docs/VALUATION.md";
      method.textContent = "Review the arithmetic and second opinion";
      $("valuation-warnings").append(" ", method);
    }
    const sim = d.flat_price_preview;
    const restricted = Object.keys(sim?.execution_restrictions || {});
    $("deal-restrictions").hidden = !restricted.length;
    $("deal-restrictions").innerHTML = restricted.map(s => `<p><b>${esc(s)} · Purchase will expire</b> · The chart includes the approved ${(d.pending[s].target_bps/100).toFixed(2)}% target. ${dealNote(d, s)}</p>`).join("") +
      '<a href="https://github.com/mansoor-mamnoon/paper-trader/blob/main/docs/TRANSACTIONS.md">How merger terms affect both paper portfolios</a>';
    const rotation = sim?.rotation;
    $("rotation").hidden = !rotation;
    if (rotation) {
      const flags = Object.entries(rotation.net_advantage_bps).filter(([,v]) => v <= 0);
      $("rotation").hidden = !flags.length;
      $("rotation").innerHTML = flags.map(([s,v]) => `<b>${esc(s)} · ${v.toFixed(1)} bp after costs</b> · The five-session forecast for the planned mix of purchases falls short of covering the ${rotation.round_trip_bps} bp cost of switching from ${esc(s)}. A risk reduction can still justify a sale. `).join(" ") +
        '<a href="https://github.com/mansoor-mamnoon/paper-trader/blob/main/docs/PORTFOLIO.md#does-a-switch-cover-costs">Check the assumptions</a>';
    }
    $("preview").hidden = !sim;
    if (sim) $("preview").textContent = `If prices stay flat on ${sim.day}, the simulator fills ${sim.fills} of ${sim.orders} orders, trades ${usd(sim.traded)}, charges ${usd(sim.cost)} in slippage and leaves ${usd(sim.cash)} cash (${(100*sim.invested).toFixed(2)}% invested). Actual prices and availability can change.`;
    if (sim?.rounding_only) $("preview").textContent = `The ${sim.day} sale will expire. Rounding made the holdings appear to exceed 100%. All stock and sector weights were within limits. No trades are scheduled to fill.`;
    if (sim?.target_turnover) {
      const t = sim.target_turnover;
      $("preview").textContent += ` The caps require selling at least ${(t.minimum_sales_for_caps_bps/100).toFixed(2)}% of equity. Additional proposed sales total ${(t.additional_sales_bps/100).toFixed(2)}%.`;
    }
    const vetoes = Object.entries(p.blocks || {}).map(([symbol,reason]) => symbol + " · " + reason);
    $("review").textContent = ["Reviewer · " + p.review, ...vetoes].join(" ");
    const due = Object.values(d.account.receivables || {}).map(c => `${c.symbol} dividend of ${usd(c.rate * c.quantity)} · ${c.payable ? "payable " + c.payable : "awaiting a confirmed payment date"}`);
    $("constraints").textContent = [...p.constraints, "Settled cash " + usd(d.funding?.settled), ...due].join(" ");
  }
  if (o?.recorded) {
    const relative = v => v == null ? "—" : pct(v*100);
    const changes = o.changes;
    const prior = research?.prior_results;
    const bands = prior?.five_session_forecasts || [];
    $("outcomes").innerHTML = `<div class="head"><h2>Five-session scorecard</h2><span class="label">${o.scored} / ${o.recorded} scored</span></div>
      <div class="line">Target stocks <b>${relative(o.selected)}</b> · Skipped stocks <b>${relative(o.skipped)}</b> · Top buzz <b>${relative(o.buzz)}</b> · Brier score <b>${o.brier?.toFixed(3) ?? "—"}</b></div>
      <p class="small muted">Mean stock return above SPY from the next 6:45 a.m. Pacific bar through the fifth close, including intervening distributions and before costs. Missing prices or unclear splits leave forecasts unscored. Lower Brier scores are better. Always predicting 50% scores 0.250.</p>
      ${changes?.recorded ? `<div class="line"><b>Changes vs holding</b> · ${changes.scored} / ${changes.recorded} complete · Mean after costs <b>${relative(changes.mean_net)}</b> · Ahead on ${changes.win_rate == null ? "—" : (100*changes.win_rate).toFixed(1) + "%"} of days</div>
      <p class="small muted">Compares proposed weights with keeping the prior allocation for five sessions. Costs apply to both buys and sells. A missing leg leaves the whole decision unscored. Windows overlap and simulated fills can differ.</p>` : ""}
      ${bands.length ? `<details><summary>Forecast accuracy available to the agents before ${esc(prior.ended_before)}</summary>
        <div class="scroll">${table(["Estimate","Calls","Decision days","Predicted","Beat SPY","Brier"],bands.map(b => [esc(b.probability_band),b.forecasts,b.decision_days,b.predicted_pct+"%",b.beat_spy_pct+"%",b.brier.toFixed(3)]))}</div></details>` : ""}`;
  }
}

// The exchange calendar and early closes come from the same Rust export
// the watchdog reads. Never infer missed sessions from elapsed days.
function sessionStatus(schedule, now = Date.now()) {
  const due = Date.parse(schedule?.next_settlement);
  if (!schedule?.decided_session || !Number.isFinite(due)) return "";
  const zone = { timeZone: "America/New_York" };
  const day = new Date(due).toLocaleDateString("en-US", { ...zone, weekday: "long", month: "short", day: "numeric" });
  const time = new Date(due).toLocaleTimeString("en-US", { ...zone, hour: "numeric", minute: "2-digit", timeZoneName: "short" });
  const next = now < due ? "Next decision window" : "Awaiting the decision for the window that opened";
  return `Last decision ${schedule.decided_session} · ${next} ${day} at ${time}. No new decisions on weekends or exchange holidays.`;
}

async function updateSessionStatus(data) {
  const box = $("session-status");
  if (!box) return;
  let status = "";
  try {
    const res = await fetch("api/schedule.json", {cache: "no-store"});
    if (res.ok) {
      const schedule = await res.json();
      if (schedule.decided_session === data.latest?.day) status = sessionStatus(schedule);
    }
  } catch { /* A missing schedule must not prevent the account from rendering. */ }
  if (data !== DATA) return;
  box.textContent = status;
  box.hidden = !status;
}

async function main() {
  try {
    const res = await fetch("api/state.json", { cache: "no-store" });
    if (!res.ok) throw new Error("HTTP " + res.status);
    const next = await res.json();
    if (DATA && DATA.generated_at === next.generated_at) {
      void updateSessionStatus(DATA);
      $("notice").textContent = $("notice").dataset.status;
      return;
    }
    DATA = next;
    void updateSessionStatus(DATA);
    callsLoaded = false;
    $("notice").hidden = true;
    CARD_SECTOR = {};
    if (location.hash === "#history") void loadCalls();
  } catch (error) {
    $("notice").hidden = false;
    $("notice").textContent = "Could not load the account data: " + error.message;
    return;
  }
  for (const s of DATA.desk.sectors) SECTOR_NAMES[s.id] = s.name;
  for (const c of DATA.latest?.cards || []) CARD_SECTOR[c.symbol] = c.sector;
  void overnightResearch();
  portfolio(DATA); stats(DATA); chart(DATA.equity || []); holdings(DATA); pending(DATA); today(DATA);
  newsbook(DATA); desk(DATA); historyView(DATA); ops(DATA); how(DATA);
  const notice = $("notice");
  if (notice.hidden) {
    notice.hidden = false;
    notice.textContent = `Session ${DATA.latest?.day ?? "pending"} · Updated ${when(DATA.latest?.metrics?.finished_at || DATA.generated_at)}`;
  }
  notice.dataset.status = notice.textContent;
}
tabs();
void main();
setInterval(() => { if (!document.hidden) void main(); }, 60000);
document.addEventListener("visibilitychange", () => { if (!document.hidden) void main(); });
