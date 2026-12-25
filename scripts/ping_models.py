"""Send each hosted model one tiny request at once and report who answers."""

import json
import os
import sys
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor

URL = "https://integrate.api.nvidia.com/v1/chat/completions"


def ping(model, key, timeout=90):
    body = {"model": model, "max_tokens": 64, "stream": False,
            "messages": [{"role": "user", "content": "Reply with OK."}]}
    request = urllib.request.Request(
        URL, json.dumps(body).encode(),
        {"Authorization": "Bearer " + key, "Content-Type": "application/json"})
    started = time.monotonic()
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            # Reasoning may use the whole allowance. A choice proves it is served.
            ok = bool(json.load(response).get("choices"))
            result = "ANSWERED" if ok else "200 without an answer"
    except urllib.error.HTTPError as error:
        # Public logs. NVIDIA error bodies can include the account ID.
        result = f"HTTP {error.code}"
    except (OSError, ValueError) as error:
        result = f"NO RESPONSE {error}"
    return result, time.monotonic() - started


if __name__ == "__main__":
    models = sys.argv[1:]
    key = os.environ["PAPER_TRADER_API_KEY"].strip()
    with ThreadPoolExecutor(len(models)) as pool:
        for model, (result, seconds) in zip(models, pool.map(lambda m: ping(m, key), models)):
            print(f"PING {model} | {seconds:.1f}s | {result}", flush=True)
