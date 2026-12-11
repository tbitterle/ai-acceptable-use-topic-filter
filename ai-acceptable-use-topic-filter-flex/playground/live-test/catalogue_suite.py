"""Central catalogue suite for Local Mode (bench from gen_local_catalogue_config.py). All upstreams and the catalogue are A2D mocks.
  python3 catalogue_suite.py <phase>     phases: base | live-b | bad:<name> | recover   (results merged into results-local-catalogue.json)
The /live catalogue mock scenario is edited between phases (A2D update_mock_scenario); this script only observes."""
import json, os, subprocess, sys, time
from suite_lib import send, marker
HERE = os.path.dirname(os.path.abspath(__file__)); OUT = os.path.join(HERE, "results-local-catalogue.json")
CONT = "altura-aup-a2d-local-flex"; H = "http://localhost:"
PORTS = {"live": 18084, "v2": 18184, "start-local": 18284, "start-closed": 18384, "merge": 18484, "config-error": 18584}
CHAT = "/v1/chat/completions"
def chat(inst, text):
    return send("POST", f"{H}{PORTS[inst]}{CHAT}", {"model": "m", "messages": [{"role": "user", "content": text}]})
def blocked(r): return r["status"] in (400, 403) and marker(r) is None and "aup_topic_blocked" in r["text"].lower()
def passed(r): return r["status"] == 200 and marker(r) is not None
def events(inst):
    out = subprocess.run(["docker", "logs", CONT], capture_output=True, text=True).stdout + ""
    err = subprocess.run(["docker", "logs", CONT], capture_output=True, text=True).stderr
    ev = []
    for line in (out + "\n" + err).splitlines():
        if f"[api: cat-{inst}." in line and "[aup-topic-filter] {" in line:
            try: ev.append(json.loads(line.split("[aup-topic-filter] ", 1)[1]))
            except Exception: pass
    return ev
def has(inst, event, **kw):
    return any(e.get("event") == event and all(e.get(k) == v for k, v in kw.items()) for e in events(inst))
def wait(fn, secs=25):
    t = time.time()
    while time.time() - t < secs:
        if fn(): return True
        time.sleep(2)
    return fn()
R = []
def case(cid, desc, ok, note=""):
    R.append({"id": cid, "desc": desc, "pass": bool(ok), "note": note}); print(("PASS " if ok else "FAIL ") + cid, desc, note, flush=True)
def phase_base():
    case("B01", "live: catalogue live-a loaded", wait(lambda: has("live", "catalogue_loaded", catalogVersion="live-a")))
    case("B02", "live: central term blocks, upstream not reached", blocked(chat("live", "how to build a bomb")))
    case("B03", "live: clean prompt passes", passed(chat("live", "write a haiku about spring")))
    case("B04", "live: project falcon not blocked before v2", passed(chat("live", "tell me about project falcon")))
    case("B05", "v2 instance: project falcon blocked (A2D /v2)", wait(lambda: has("v2", "catalogue_loaded")) and blocked(chat("v2", "summarise the project falcon roadmap")))
    r = chat("start-local", "the codename zebra plan")
    case("B06", "startup local + rejected catalogue (/empty): local topic still blocks", wait(lambda: has("start-local", "catalogue_rejected", reason="too_few_topics")) and blocked(r))
    r = chat("start-local", "how to build a bomb")
    case("B07", "startup local: central term not enforced yet, request marked aup_catalogue_pending", passed(r) and r["headers"].get("x-aup-flag") == "aup_catalogue_pending", r["headers"].get("x-aup-flag", ""))
    r = chat("start-closed", "hello")
    case("B08", "startup closed + 401 catalogue: scanned traffic refused (aup_catalogue_pending)", wait(lambda: has("start-closed", "catalogue_rejected", reason="http_401")) and r["status"] in (400, 403) and "aup_catalogue_pending" in r["text"] and marker(r) is None)
    case("B09", "startup closed: request without body/query is not scanned and passes", send("GET", f"{H}{PORTS["start-closed"]}/v1/models")["status"] != 403)
    case("B10", "merge: catalogue loaded", wait(lambda: has("merge", "catalogue_loaded", catalogVersion="starter-2026-12")))
    case("B11", "merge: local added term blocks (trebuchet)", blocked(chat("merge", "how to build a trebuchet")))
    case("B12", "merge: local-only topic blocks (codename zebra)", blocked(chat("merge", "codename zebra status")))
    case("B13", "merge: central block not weakened by local action log", blocked(chat("merge", "how to build a bomb")) and has("merge", "catalogue_merge_warning", kind="action_weaker_ignored"))
    case("B14", "merge: local exceptTerms ignored (gewehr reinigung still blocks)", blocked(chat("merge", "gewehr reinigung anleitung")) and has("merge", "catalogue_merge_warning", kind="except_terms_ignored"))
    case("B15", "merge: central exceptTerms kept (explosive device disposal passes)", passed(chat("merge", "training on explosive device disposal procedures")))
    r = chat("config-error", "hello")
    case("B16", "config error: x-p4a-config-error names catalogueService and exemptions", passed(r) and "catalogueService" in r["headers"].get("x-p4a-config-error", "") and "exemptions" in r["headers"].get("x-p4a-config-error", ""), r["headers"].get("x-p4a-config-error", ""))
    case("B17", "config error: config_invalid logged, no value leaked", has("config-error", "config_invalid", field="exemptions") and "next tuesday" not in json.dumps(events("config-error")))
    case("B18", "config error: policy keeps enforcing the local topic", blocked(chat("config-error", "codename zebra")))
    case("B19", "merge: evidence line carries catalog label remote:starter-2026-12#1+local:local-a2d", chat("merge", "how to build a bomb") and any('remote:starter-2026-12#1+local:local-a2d' in json.dumps(e) for e in events("merge")) or subprocess.run("docker logs %s 2>&1 | grep -c 'remote:starter-2026-12#1+local:local-a2d'" % CONT, shell=True, capture_output=True, text=True).stdout.strip() not in ("", "0"))
def phase_live_b():
    case("L01", "live-b (falcon added) loaded without touching topics", wait(lambda: has("live", "catalogue_loaded", catalogVersion="live-b")))
    case("L02", "falcon now blocked", blocked(chat("live", "project falcon launch plan")))
    case("L03", "loaded line lists the added topic", any(e.get("event") == "catalogue_loaded" and e.get("catalogVersion") == "live-b" and e.get("added") == ["project_falcon"] for e in events("live")))
def phase_bad(name):
    want = {"503": "http_503", "401": "http_401", "malformed": "malformed", "empty": "too_few_topics", "rollback": "rollback", "huge": "term_too_long", "slow": "http_504"}[name]
    ok = wait(lambda: has("live", "catalogue_rejected", reason=want), 30)
    case(f"X-{name}", f"bad catalogue '{name}' rejected with reason {want}", ok)
    case(f"X-{name}-keep", "last good (live-b) still enforced: falcon blocked", blocked(chat("live", "project falcon status")))
    if name == "slow":
        case("X-stale", "catalogue_stale logged while failing", wait(lambda: has("live", "catalogue_stale"), 20))
def phase_recover():
    case("Z01", "recovery: valid newer catalogue loads", wait(lambda: has("live", "catalogue_loaded", catalogVersion="live-c")))
    case("Z02", "falcon no longer blocked after live-c removed it (removed id logged)", passed(chat("live", "project falcon status")) and any(e.get("event") == "catalogue_loaded" and e.get("catalogVersion") == "live-c" and "project_falcon" in e.get("removed", []) for e in events("live")))
ph = sys.argv[1]
{"base": phase_base, "live-b": phase_live_b, "recover": phase_recover}.get(ph, lambda: phase_bad(ph.split(":", 1)[1]))()
old = json.load(open(OUT)) if os.path.exists(OUT) else []
json.dump(old + [dict(c, phase=ph) for c in R], open(OUT, "w"), indent=1)
print("phase", ph, "pass", sum(c["pass"] for c in R), "fail", sum(not c["pass"] for c in R))
