"""Check the account's NVIDIA route before starting hours of local research."""

import json
import os
import sys
import urllib.error
import urllib.request

NVIDIA = "https://integrate.api.nvidia.com/v1"
PRIMARY = "nvidia/nemotron-3-ultra-550b-a55b"
BACKUPS = ("nvidia/nemotron-3.5-super-vl-120b-a12b", "nvidia/nemotron-3.5-lightning-30b-a3b")


def check(model, key):
    # The catalog can list a model that returns 404 for the account. Test a
    # structured completion with no ledger data and never print response bodies.
    body = {
        "model": model, "max_tokens": 64, "stream": False,
        "messages": [{"role": "user", "content": 'Return exactly {"ok":true} as JSON.'}],
        "chat_template_kwargs": {"enable_thinking": False},
        "response_format": {"type": "json_schema", "json_schema": {
            "name": "answer", "strict": True, "schema": {
                "type": "object", "properties": {"ok": {"type": "boolean"}},
                "required": ["ok"], "additionalProperties": False,
            },
        }},
    }
    request = urllib.request.Request(
        NVIDIA + "/chat/completions", json.dumps(body).encode(),
        {"Authorization": "Bearer " + key, "Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            text = json.load(response)["choices"][0]["message"]["content"]
            if json.loads(text).get("ok") is True:
                return 200
            return 0
    except urllib.error.HTTPError as error:
        return error.code
    except (OSError, ValueError, KeyError, IndexError, AttributeError, TypeError):
        return 0


def select(env, diagnostic=False):
    model = env.get("PAPER_TRADER_API_MODEL") or PRIMARY
    key = env.get("PAPER_TRADER_API_KEY", "").strip()
    url = (env.get("PAPER_TRADER_API_URL") or NVIDIA).rstrip("/")
    if not key or url != NVIDIA or model != PRIMARY:
        if diagnostic:
            raise SystemExit("No default NVIDIA route configured")
        return model
    for candidate in (model, *BACKUPS):
        status = check(candidate, key)
        print(f"{candidate} structured completion status {status}", file=sys.stderr)
        if status == 200:
            return candidate
        if status in (401, 403, 429):
            break
        if candidate == model and status not in (404, 410):
            break  # Leave transient and schema errors to the normal retry policy.
    if diagnostic:
        raise SystemExit("No verified NVIDIA route")
    return model


if __name__ == "__main__":
    print(select(os.environ, diagnostic="--check" in sys.argv))
