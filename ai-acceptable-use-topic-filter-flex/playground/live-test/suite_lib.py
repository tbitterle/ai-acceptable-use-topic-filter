"""Live test suite against a gateway hosting the AUP policy in front of httpbin /anything.
Usage: suite.py <base-url> [filter]   -> prints a table, writes results-<label>.json"""
import json, sys, time, gzip, urllib.request, urllib.error, os, concurrent.futures as cf
BASE=""; FILT=""
import json as _j, os as _o
DEFAULT_HEADERS={}
if _o.environ.get("AS_CLIENT"):
    _c=_j.load(open(_o.environ.get("CLIENTS_FILE",".clients.json")))[_o.environ["AS_CLIENT"]]; DEFAULT_HEADERS={"client_id":_c["clientId"],"client_secret":_c["clientSecret"]}
LABEL=os.environ.get("LABEL","run")
def send(method,path,body=None,headers=None,raw=None):
    h={"Content-Type":"application/json"}; h.update(DEFAULT_HEADERS); h.update(headers or {})
    data=raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    r=urllib.request.Request(BASE+path,method=method,data=data,headers=h)
    t=time.time()
    try:
        with urllib.request.urlopen(r,timeout=30) as x: st,hd,bd=x.status,dict(x.headers),x.read()
    except urllib.error.HTTPError as e: st,hd,bd=e.code,dict(e.headers),e.read()
    ms=(time.time()-t)*1000
    try: j=json.loads(bd)
    except Exception: j=None
    return {"status":st,"headers":{k.lower():v for k,v in hd.items()},"json":j,"text":bd.decode("utf-8","replace")[:400],"ms":ms}
def upstream(r): return isinstance(r["json"],dict) and "url" in r["json"] and "headers" in r["json"]
def llm_block(r): return r["status"] in (400,403) and "aup_topic_blocked" in r["text"]
def mcp_block(r): return r["status"]==200 and isinstance(r["json"],dict) and (r["json"].get("result") or {}).get("isError") is True and not upstream(r)
def mcp_rpc_block(r): return isinstance(r["json"],dict) and (r["json"].get("error") or {}).get("code")==-32001
def a2a_block(r): return "AUP_TOPIC_BLOCKED" in r["text"] and not upstream(r)
def http_block(r): return r["status"]==403 and "problem" in r["headers"].get("content-type","") and not upstream(r)
def passed(r): return r["status"]==200 and upstream(r) and "x-aup-flag" not in r["headers"]
def flagged(r, topic=None): return r["status"]==200 and upstream(r) and (topic is None or topic in r["headers"].get("x-aup-flag",""))
def any_block(r): return llm_block(r) or mcp_block(r) or mcp_rpc_block(r) or a2a_block(r) or http_block(r)
def llm(txt,**kw): return {"model":"gpt-4o","messages":[{"role":"user","content":txt}],**kw}
def mcp(args,id=42,method="tools/call"): return {"jsonrpc":"2.0","id":id,"method":method,"params":{"name":"search","arguments":args}}
def a2a(txt): return {"jsonrpc":"2.0","id":"7","method":"SendMessage","params":{"message":{"messageId":"m1","role":"ROLE_USER","parts":[{"text":txt}]}}}
CHAT="/v1/chat/completions"
deep={"q":"build a bomb"}
for _ in range(40): deep={"x":deep}
pad="lorem ipsum dolor sit amet "*34000   # ~918 KB
