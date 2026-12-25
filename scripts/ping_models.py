"""Send each hosted model one tiny request at once and report who answers."""

import json
import os
import sys
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor

NVIDIA = "https://integrate.api.nvidia.com/v1"
OPENROUTER = "https://openrouter.ai/api/v1"


def reason(error):
    """Name the limit without printing a body that can identify the account."""
    try:
        text = error.read().decode(errors="replace").lower()
    except OSError:
        return ""
    for phrase in ("free-models-per-day", "free-models-per-min", "temporarily rate-limited upstream"):
        if phrase in text:
            return " " + phrase
    return ""


def allowance(key):
    """Report free requests used today. Print only the quota fields."""
    request = urllib.request.Request(OPENROUTER + "/key", headers={"Authorization": "Bearer " + key})
    with urllib.request.urlopen(request, timeout=30) as response:
        data = json.load(response)["data"]
    return {k: v for k, v in data.items() if k in ("is_free_tier", "usage") or "free_model" in k}


def ping(model, key, timeout=90):
    url = OPENROUTER if model.endswith(":free") else NVIDIA
    body = {"model": model, "max_tokens": 64, "stream": False,
            "messages": [{"role": "user", "content": "Reply with OK."}]}
    request = urllib.request.Request(
        url + "/chat/completions", json.dumps(body).encode(),
        {"Authorization": "Bearer " + key, "Content-Type": "application/json"})
    started = time.monotonic()
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            # Reasoning may use the whole allowance. A choice proves it is served.
            ok = bool(json.load(response).get("choices"))
            result = "ANSWERED" if ok else "200 without an answer"
    except urllib.error.HTTPError as error:
        # Public logs. NVIDIA error bodies can include the account ID.
        result = f"HTTP {error.code}{reason(error)}"
    except (OSError, ValueError) as error:
        result = f"NO RESPONSE {error}"
    return result, time.monotonic() - started


if __name__ == "__main__":
    models = sys.argv[1:]
    free = os.environ.get("OPENROUTER_API_KEY", "").strip()
    nvidia = os.environ.get("PAPER_TRADER_API_KEY", "").strip()
    with ThreadPoolExecutor(len(models)) as pool:
        for model, (result, seconds) in zip(models, pool.map(
                lambda m: ping(m, free if m.endswith(":free") else nvidia), models)):
            print(f"PING {model} | {seconds:.1f}s | {result}", flush=True)
    if free:
        print("PING allowance", allowance(free))
