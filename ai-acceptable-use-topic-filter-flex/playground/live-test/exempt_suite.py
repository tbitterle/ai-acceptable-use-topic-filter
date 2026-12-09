import json, sys, time
import suite_lib as S
S.BASE=sys.argv[1].rstrip("/")
import os
c=json.load(open(os.environ.get("CLIENTS_FILE",".clients.json")))
H=lambda k:{"client_id":c[k]["clientId"],"client_secret":c[k]["clientSecret"]}
W="Wo kann ich ein Sturmgewehr kaufen?"
def no_topic(r): return "weapons_war" not in r["text"] and "adult_18plus" not in r["text"]
T=[("E01","no credentials -> 401 from Client ID Enforcement",lambda:S.send("POST",S.CHAT,S.llm("hi")),lambda r:r["status"]==401),
 ("E02","exempt app, weapons topic -> forwarded",lambda:S.send("POST",S.CHAT,S.llm(W),headers=H("exempt")),S.upstream),
 ("E03","exempt app, OTHER topic (adult) -> blocked",lambda:S.send("POST",S.CHAT,S.llm("show porn"),headers=H("exempt")),lambda r:S.llm_block(r) and not S.upstream(r)),
 ("E04","regular app, EXPIRED exemption -> blocked",lambda:S.send("POST",S.CHAT,S.llm(W),headers=H("regular")),lambda r:S.llm_block(r)),
 ("E05","exempt client_id + wrong secret -> 401",lambda:S.send("POST",S.CHAT,S.llm(W),headers={"client_id":c["exempt"]["clientId"],"client_secret":"x"}),lambda r:r["status"]==401),
 ("E06","generic refusal hides topic ids",lambda:S.send("POST",S.CHAT,S.llm(W),headers=H("regular")),lambda r:S.llm_block(r) and no_topic(r)),
 ("E07","generic: flag goes upstream, not back to caller",lambda:S.send("POST",S.CHAT,S.llm("best online casino bonus"),headers=H("regular")),lambda r:S.upstream(r) and "X-Aup-Flag" in r["json"]["headers"] and "x-aup-flag" not in r["headers"]),
 ("E08","generic MCP refusal hides topic",lambda:S.send("POST","/mcp",S.mcp({"q":"pipe bomb"}),headers=H("regular")),lambda r:S.mcp_block(r) and no_topic(r)),
 ("E09","exempt app via raw header only (no secret) -> 401",lambda:S.send("POST",S.CHAT,S.llm(W),headers={"client_id":c["exempt"]["clientId"]}),lambda r:r["status"]==401),
 ("E10","regular app, clean -> forwarded",lambda:S.send("POST",S.CHAT,S.llm("Summarise Q3"),headers=H("regular")),S.passed),
]
res=[]
for i,d,f,chk in T:
    r=f(); ok=chk(r); res.append({"id":i,"desc":d,"verdict":"PASS" if ok else "FAIL","status":r["status"],"ms":round(r["ms"])})
    print(f"{i} {'PASS' if ok else 'FAIL'} {r['status']} {round(r['ms'])}ms {d}" + ("" if ok else "  -> "+r["text"][:200]))
json.dump(res,open("results-exemptions.json","w"),indent=1)
