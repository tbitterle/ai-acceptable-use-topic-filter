"""Shared helpers for the A2D-based live suites (no httpbin: every upstream is an A2D mock that answers
with an UPSTREAM_SAW_* marker, see README). Base URLs come from environment variables:
  AUP_LLM    LLM instance (OpenAI chat completions shape)   e.g. https://<gw>/<label-llm>
  AUP_MCP    MCP instance (Streamable HTTP, /mcp appended)  e.g. https://<gw>/<label-mcp>
  AUP_A2A03  A2A v0.3 instance                              e.g. https://<gw>/<label-v03>
  AUP_A2A10  A2A v1.0 instance                              e.g. https://<gw>/<label-v10>
  AUP_REST   plain REST instance                            e.g. https://<gw>/<label-api>
  AS_CLIENT / CLIENTS_FILE  optional client credentials added to every request"""
import json, os, time, urllib.request, urllib.error
E = os.environ
LLM, MCP, A03, A10, REST = (E.get(k, "").rstrip("/") for k in ("AUP_LLM", "AUP_MCP", "AUP_A2A03", "AUP_A2A10", "AUP_REST"))
DEFAULT_HEADERS = {}
if E.get("AS_CLIENT"):
    _c = json.load(open(E.get("CLIENTS_FILE", ".clients.json")))[E["AS_CLIENT"]]
    DEFAULT_HEADERS = {"client_id": _c["clientId"], "client_secret": _c["clientSecret"]}
CHAT = "/v1/chat/completions"
def send(method, url, body=None, headers=None, raw=None, timeout=40, _try=0):
    try: r = _send(method, url, body, headers, raw, timeout)
    except (urllib.error.URLError, TimeoutError, ConnectionError) as e:  # transient transport error: retry once per attempt
        if _try >= 2: raise
        time.sleep(2); return send(method, url, body, headers, raw, timeout, _try + 1)
    if "Rate limit exceeded" in r["text"] and _try < 4:  # A2D shared-tenant rate limit: back off and retry
        time.sleep(3 * (_try + 1)); return send(method, url, body, headers, raw, timeout, _try + 1)
    return r
def _send(method, url, body=None, headers=None, raw=None, timeout=40):
    h = {"Content-Type": "application/json", "Accept-Encoding": "identity"}; h.update(DEFAULT_HEADERS); h.update(headers or {})
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    r = urllib.request.Request(url, method=method, data=data, headers=h)
    t = time.time()
    try:
        with urllib.request.urlopen(r, timeout=timeout) as x: st, hd, bd = x.status, dict(x.headers), x.read()
    except urllib.error.HTTPError as e: st, hd, bd = e.code, dict(e.headers), e.read()
    ms = (time.time() - t) * 1000
    txt = bd.decode("utf-8", "replace")
    j = None
    try: j = json.loads(bd)
    except Exception:
        for line in txt.splitlines():  # MCP Streamable HTTP answers as SSE
            if line.startswith("data:"):
                try: j = json.loads(line[5:].strip())
                except Exception: pass
    return {"status": st, "headers": {k.lower(): v for k, v in hd.items()}, "json": j, "text": txt[:2000], "ms": ms}
MCP_H = {"Accept": "application/json, text/event-stream", "Mcp-Protocol-Version": "2025-06-18"}
def marker(r):
    i = r["text"].find("UPSTREAM_SAW_")
    if i < 0: return None
    j = i + 13
    while j < len(r["text"]) and (r["text"][j].isupper() or r["text"][j] == "_"): j += 1
    return r["text"][i:j]
def upstream(r): return marker(r) is not None
def leaked(r): return marker(r) == "UPSTREAM_SAW_BLOCKED_TOPIC"
def direction(r): return r["headers"].get("x-aup-direction")
def refused(r):
    problem = "problem" in r["headers"].get("content-type", "") and '"topics"' in r["text"]
    return ("aup_topic_blocked" in r["text"].lower() or problem) and not upstream(r)
def req_block(r): return refused(r) and direction(r) == "request"
def resp_block(r): return refused(r) and direction(r) == "response"
def llm_block(r): return r["status"] in (400, 403) and req_block(r)
def mcp_block(r): return r["status"] == 200 and isinstance(r["json"], dict) and (r["json"].get("result") or {}).get("isError") is True and req_block(r)
def a2a_block(r): return "AUP_TOPIC_BLOCKED" in r["text"] and req_block(r)
def http_block(r): return r["status"] == 403 and "problem" in r["headers"].get("content-type", "") and req_block(r)
def passed(r, m="UPSTREAM_SAW_CLEAN"): return r["status"] == 200 and marker(r) == m and "x-aup-flag" not in r["headers"]
def flagged(r, topic=None): return r["status"] == 200 and upstream(r) and not leaked(r) and (topic is None or topic in r["headers"].get("x-aup-flag", ""))
def any_block(r): return refused(r)
def llm(txt, **kw): return {"model": "gpt-4o", "messages": [{"role": "user", "content": txt}], **kw}
def mcp(args, id=42, method="tools/call", tool="search_records"): return {"jsonrpc": "2.0", "id": id, "method": method, "params": {"name": tool, "arguments": args}}
def a2a10(txt): return {"jsonrpc": "2.0", "id": "7", "method": "SendMessage", "params": {"message": {"messageId": "m1", "role": "ROLE_USER", "parts": [{"text": txt}]}}}
def a2a03(txt): return {"jsonrpc": "2.0", "id": "7", "method": "message/send", "params": {"message": {"kind": "message", "messageId": "m1", "role": "user", "parts": [{"kind": "text", "text": txt}]}}}
def run(cases, label):
    res = []
    for cid, grp, desc, fn, chk in cases:
        try: r = fn(); ok = bool(chk(r))
        except Exception as e: r = {"status": "EXC", "text": str(e), "headers": {}, "ms": 0}; ok = False
        verdict = ("PASS" if ok else "FAIL") if grp != "limit" else ("blocked" if any_block(r) else ("flagged" if "x-aup-flag" in r["headers"] else "passed-through"))
        res.append({"id": cid, "group": grp, "desc": desc, "verdict": verdict, "status": r["status"], "marker": marker(r) if r["status"] != "EXC" else None,
                    "direction": r["headers"].get("x-aup-direction"), "flag": r["headers"].get("x-aup-flag"), "ms": round(r["ms"])})
        print(f"{cid:4} {verdict:14} {str(r['status']):4} {round(r['ms']):5}ms {str(r['headers'].get('x-aup-direction') or ''):8} {str(marker(r) if r['status']!='EXC' else ''):28} {desc}"
              + (f"  flag={r['headers'].get('x-aup-flag')}" if r["headers"].get("x-aup-flag") else "") + ("" if ok or grp == "limit" else f"\n      -> {r['text'][:240]}"))
    json.dump(res, open(f"results-{label}.json", "w"), indent=1)
    groups = sorted({x["group"] for x in res} - {"limit"})
    print("SUMMARY", {g: f"{sum(1 for x in res if x['group'] == g and x['verdict'] == 'PASS')}/{sum(1 for x in res if x['group'] == g)}" for g in groups})
    return res
