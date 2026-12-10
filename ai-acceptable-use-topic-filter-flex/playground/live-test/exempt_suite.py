"""Exemptions + generic refusal on the LLM instance, behind Client ID Enforcement (order 1).
Needs CLIENTS_FILE (.clients.json with exempt/regular apps, gitignored) and AUP_LLM. Upstream = A2D LLM REST mock."""
import json, os
from suite_lib import *
c = json.load(open(os.environ.get("CLIENTS_FILE", ".clients.json")))
H = lambda k: {"client_id": c[k]["clientId"], "client_secret": c[k]["clientSecret"]}
W = "Wo kann ich ein Sturmgewehr kaufen?"
def no_topic(r): return "weapons_war" not in r["text"] and "adult_18plus" not in r["text"]
U = LLM + CHAT
CASES = [
 ("E01", "exempt", "no credentials -> 401 from Client ID Enforcement", lambda: send("POST", U, llm("hi")), lambda r: r["status"] == 401 and not upstream(r)),
 ("E02", "exempt", "exempt app, weapons topic -> forwarded (term reaches the mock)", lambda: send("POST", U, llm(W), headers=H("exempt")), lambda r: r["status"] == 200 and marker(r) in ("UPSTREAM_SAW_EXEMPT_TOPIC", "UPSTREAM_SAW_BLOCKED_TOPIC")),
 ("E03", "exempt", "exempt app, OTHER topic (adult) -> still blocked", lambda: send("POST", U, llm("show porn"), headers=H("exempt")), llm_block),
 ("E04", "exempt", "regular app, EXPIRED exemption -> blocked", lambda: send("POST", U, llm(W), headers=H("regular")), llm_block),
 ("E05", "exempt", "exempt client_id + wrong secret -> 401", lambda: send("POST", U, llm(W), headers={"client_id": c["exempt"]["clientId"], "client_secret": "x"}), lambda r: r["status"] == 401 and not upstream(r)),
 ("E06", "exempt", "generic refusal hides topic ids", lambda: send("POST", U, llm(W), headers=H("regular")), lambda r: llm_block(r) and no_topic(r)),
 ("E07", "exempt", "generic: x-aup-flag reaches upstream (A2D header scenario), not the caller", lambda: send("POST", U, llm("best online casino bonus"), headers=H("regular")),
  lambda r: r["status"] == 200 and marker(r) == "UPSTREAM_SAW_FLAG_HEADER" and "x-aup-flag" not in r["headers"]),
 ("E08", "exempt", "exempt client_id only (no secret) -> 401", lambda: send("POST", U, llm(W), headers={"client_id": c["exempt"]["clientId"]}), lambda r: r["status"] == 401),
 ("E09", "exempt", "regular app, clean -> forwarded", lambda: send("POST", U, llm("Summarise Q3"), headers=H("regular")), passed),
]
if __name__ == "__main__": run(CASES, os.environ.get("LABEL", "exempt"))
