"""Verify the funded December 4 replay before promoting its ledger."""
import json
import math
import sqlite3
import sys
from datetime import datetime, timezone
from pathlib import Path

def ledger(path):
    db = sqlite3.connect(f"file:{Path(path).resolve()}?mode=ro", uri=True)
    db.row_factory = sqlite3.Row
    assert db.execute("pragma integrity_check").fetchone()[0] == "ok"
    return db

def rows(db, sql, params=()):
    return [dict(row) for row in db.execute(sql, params)]

def snapshot(db):
    return json.loads(db.execute("select body from state").fetchone()[0])

def verify(before, after, site):
    initial, final = snapshot(before), snapshot(after)
    prior = rows(before, "select * from fills order by id")
    fills = rows(after, "select * from fills order by id")
    assert fills[:len(prior)] == prior
    new = fills[len(prior):]
    assert len(new) == 3 and {f["symbol"] for f in new} == {"CRWD", "NET", "QNT"}
    total = 0
    opening = datetime(2026,12,4,14,30,tzinfo=timezone.utc).timestamp()
    for f in new:
        order = initial["pending"][f["symbol"]]
        assert f["at"] == opening and f["signal_at"] == order["at"] and f["side"] == "BUY"
        paid = f["price"] * f["quantity"] + f["fee"]
        assert math.isclose(paid, initial["cash"] * order["weight"] / 7, abs_tol=1e-6)
        total += paid
    assert math.isclose(total + final["cash"], initial["cash"], abs_tol=1e-6)
    assert set(final["positions"]) == {"PANW","TTWO","TJX","QNT","NET","CRWD"}
    assert rows(after,"select * from trades order by id") == rows(before,"select * from trades order by id")
    assert after.execute("select count(*) from events where kind='cash_merger' and message like 'AES %'").fetchone()[0] == 1
    assert site["latest"]["day"] == "2026-12-04" and abs(site["latest"]["at"] - 1796430913.249753) < 0.001
    assert site["latest"]["decisions"] and set(final["pending"]) == set(site["pending"])
    assert set(final["positions"]) == {p["symbol"] for p in site["positions"]}
    assert math.isclose(site["account"]["equity"], final["cash"]+sum(p["market_value"] for p in final["positions"].values()), abs_tol=1e-6)
    calls = rows(after,"select agent,model,ok from calls where day='2026-12-04'")
    assert calls and all(c["ok"] for c in calls) and {c["agent"] for c in calls} == {"scout","strategist","classifier","analyst","skeptic","manager"}
    assert rows(before,"select * from journal where day < '2026-12-04' order by id") == rows(after,"select * from journal where day < '2026-12-04' order by id")
    return {"cash_before": initial["cash"], "fills":new, "closing_equity":site["account"]["equity"],"closing_cash":final["cash"],"pending":{s:o["side"] for s,o in final["pending"].items()},"calls":len(calls),"problems":site["latest"]["problems"]}
if __name__ == "__main__":
    print(json.dumps(verify(ledger(sys.argv[1]),ledger(sys.argv[2]),json.loads(Path(sys.argv[3]).read_text())),indent=2))
