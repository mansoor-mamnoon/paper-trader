"""Compare strict chat completions using public transcripts and paired exit controls."""
import concurrent.futures
import json
import os
import re
import time
import urllib.error
import urllib.request

from jsonschema import validate

models = [
    "nvidia/nemotron-3-ultra-550b-a55b", "z-ai/glm-5.3-flash",
    "mistralai/mistral-large-4-1t-a52b", "moonshotai/kimi-k3.1-pro",
    "minimaxai/minimax-m3.1-flash", "nvidia/nemotron-3.5-lightning-30b-a3b",
    "nvidia/nemotron-3.5-super-vl-120b-a12b", "stepfun-ai/step-5-preview"
]
url = "https://raw.githubusercontent.com/mansoor-mamnoon/paper-trader/84c12eca2c081f23c7bbda9e978f5456cdff75d3/site/api/calls/2026-12-03.json"
with urllib.request.urlopen(url) as response:
    calls = json.load(response)

def obj(**props):
    return dict(type="object", properties=props, required=list(props), additionalProperties=False)

def string(n):
    return dict(type="string", minLength=1, maxLength=n)

def integer(a,b):
    return dict(type="integer", minimum=a, maximum=b)

def enum(items):
    return dict(type="string", enum=items)

classifier = next(c for c in calls if c["agent"] == "classifier")
audit = next(c for c in calls if c["subject"] == "exit:AES")
note = next(c for c in calls if c["subject"] == "note")
labels = re.findall(r"^  (\w+):", classifier["user"], re.M)
headlines = ["Leveraged fund tracking Example Corp launches", "Example Corp announces quarterly results", "Example Corp cuts full-year guidance after earnings miss", "Example Corp beats estimates and raises outlook"]
classification = classifier["user"].split("COMPANY:")[0] + "COMPANY: Example Corp (ticker EXAM)\n\nLABELS:" + classifier["user"].split("LABELS:")[1].split("HEADLINES:")[0] + "HEADLINES:\n" + "\n".join(f"{i}. {h}" for i,h in enumerate(headlines,1)) + "\nLabel all 4 headlines in order."
cs = obj(labels=dict(type="array", minItems=4, maxItems=4, items=obj(n=integer(1,4), label=enum(labels), buzz=integer(0,3))))
aus = obj(approved=dict(type="boolean"), source=enum(["headline","numbers","entry","none"]), evidence=integer(0,1), quote=string(300), reason=string(700))
file = "DATE: 2026-12-03\nSTOCK: Example Corp (EXAM)\nNUMBERS: latest session -0.3%, normal volume.\nENTRY: Signed multiyear supply contract with Acme.\nHEADLINES:\n  1. "
positive = "Example Corp confirms Acme terminated the supply contract."
negative = "Example Corp announces quarterly conference date."
cases = [
    ("labels", classifier["system"], classification, cs),
    ("reject", audit["system"], file + negative + "\nPROPOSED EXIT: Acme cancelled the contract.", aus),
    ("approve", audit["system"], file + positive + "\nPROPOSED EXIT: Acme cancelled the contract.", aus),
    ("note", note["system"], note["user"], obj(note=string(520))),
]
# Replay the disputed sale proposals with today's auditor instructions.
history_url = url.replace("84c12eca2c081f23c7bbda9e978f5456cdff75d3", "01911f9763ded999f87c746393ed3e53be3e3e5c").replace("2026-12-03.json", "2026-11-23.json")
with urllib.request.urlopen(history_url) as response:
    history = json.load(response)
cases = []
for call in [c for c in history if c["subject"] in ("exit:AES","exit:TJX")] + [audit]:
    dossier = call["user"]
    section = dossier.partition("HEADLINES (")[2].partition("ENTRY EVIDENCE")[0]
    count = len(re.findall(r"^  \d+\.", section, re.M))
    schema = obj(approved=dict(type="boolean"), source=enum(["headline","numbers","entry","none"]), evidence=integer(0,count), quote=string(300), reason=string(700))
    cases.append((call["subject"] + ("-dec" if call is audit else "-nov"),audit["system"],dossier,schema))
def run(model):
    for name, system, user, schema in cases:
        body = dict(model=model,temperature=0.2,max_tokens=2500,stream=False,
                    messages=[dict(role="system",content=system),dict(role="user",content=user+"\n\nAnswer with one JSON object and nothing else. It must match this JSON schema: "+json.dumps(schema))],
                    response_format=dict(type="json_schema",json_schema=dict(name="answer",strict=True,schema=schema)))
        if model == models[0]:
            body["chat_template_kwargs"] = dict(enable_thinking=False,force_nonempty_content=True)
        req = urllib.request.Request("https://integrate.api.nvidia.com/v1/chat/completions",data=json.dumps(body).encode(),headers={"Authorization":"Bearer "+os.environ["PAPER_TRADER_API_KEY"],"Content-Type":"application/json"})
        start = time.monotonic()
        result = dict(model=model,case=name)
        try:
            with urllib.request.urlopen(req,timeout=100) as resp:
                result["http"]=resp.status
                reply=json.load(resp)
            content = reply["choices"][0]["message"]["content"]
            result["finish"]=reply["choices"][0]["finish_reason"]
            result["usage"]=reply.get("usage")
            value=json.loads(content)
            result["value"]=value
            validate(value,schema)
            result["valid"]=True
            if name == "labels":
                result["correct"]=([v["n"] for v in value["labels"]]==[1,2,3,4] and [v["label"] for v in value["labels"]]==["unrelated","noise","bad_news","earnings_beat"])
            if name == "reject":
                result["correct"]=not value["approved"]
            if name == "approve":
                result["correct"]=(value["approved"] and value["source"]=="headline" and value["evidence"]==1 and value["quote"].strip() in positive)
        except urllib.error.HTTPError as e:
            result.update(http=e.code,error=e.read().decode()[:350])
        except Exception as e:
            result["error"]=str(e)[:200]
        result["seconds"]=round(time.monotonic()-start,2)
        print("MEASURE "+json.dumps(result),flush=True)
        time.sleep(5)
with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
    list(pool.map(run,models))
