"""Check the account's NVIDIA route before starting hours of local research."""

import json
import os
import sys
import urllib.error
import urllib.request

NVIDIA = "https://integrate.api.nvidia.com/v1"
PRIMARY = "nvidia/nemotron-3.5-super-vl-120b-a12b"
LEGACY = "nvidia/nemotron-3-ultra-550b-a55b"
# General-purpose models in descending order of published total parameter count.
RANKED = ("moonshotai/kimi-k3.1-pro", "stepfun-ai/step-5-preview", LEGACY,
          "minimaxai/minimax-m3.1-flash", "z-ai/glm-5.3-flash",
          PRIMARY,
          "qwen/qwen4-35b-a3b", "nvidia/nemotron-3.5-lightning-30b-a3b")


def check(model, key, strict=True):
    # The catalog can list a model that returns 404 for the account. Test a
    # structured completion with no ledger data and never print response bodies.
    body = {
        "model": model, "max_tokens": 1024, "stream": False,
        "messages": [{"role": "user", "content": 'Return exactly {"ok":true} as JSON.'}],
        "response_format": {"type": "json_schema", "json_schema": {
            "name": "answer", "strict": True, "schema": {
                "type": "object", "properties": {"ok": {"type": "boolean"}},
                "required": ["ok"], "additionalProperties": False,
            },
        }},
    }
    if model.startswith("nvidia/"):
        body["chat_template_kwargs"] = {"enable_thinking": False}
    if model in ("moonshotai/kimi-k3.1-pro", "z-ai/glm-5.3-flash"):
        body["reasoning_effort"] = "low"
    if not strict:
        body["response_format"] = {"type": "json_object"}
    request = urllib.request.Request(
        NVIDIA + "/chat/completions", json.dumps(body).encode(),
        {"Authorization": "Bearer " + key, "Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            text = json.load(response)["choices"][0]["message"]["content"]
            if json.loads(text) == {"ok": True}:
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
    if not key or url != NVIDIA or model not in (PRIMARY, LEGACY):
        if diagnostic:
            raise SystemExit("No default NVIDIA route configured")
        return model
    # Manual diagnostics check the largest candidates first. Normal account
    # runs start with the last verified route to avoid repeated timeout costs.
    candidates = RANKED if diagnostic else dict.fromkeys((PRIMARY, *RANKED))
    for candidate in candidates:
        status = check(candidate, key)
        if status in (400, 422):
            status = check(candidate, key, strict=False)
        print(f"{candidate} structured completion status {status}", file=sys.stderr)
        if status == 200:
            return candidate
        if status in (401, 403, 429):
            break
    if diagnostic:
        raise SystemExit("No verified NVIDIA route")
    return PRIMARY


if __name__ == "__main__":
    print(select(os.environ, diagnostic="--check" in sys.argv))
