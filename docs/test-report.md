# Test report: ai-acceptable-use-topic-filter 1.0.0 (2026-12-09)

Local (unit, pdk-unit, corpus) plus a live run on a Managed Omni Gateway. Sections 1–4 cover the local suite, §5 the live run and §6 what is still open.

**Environment:**
- macOS (arm64), Rust 1.89.0, PDK 1.10.0, pdk-unit 1.10.0 (stop-iteration and local-mode features), target `wasm32-wasip1`
- cargo-anypoint 1.9.0, anypoint-cli-v4 PDK plugin, Docker 29.9.3

## 1. Results summary
| Stage | Result |
|---|---|
| GCL definition: `pdk policy-definition build` plus `release-local` | ✅ built; published to the local Exchange cache only |
| Config struct generation (`cargo anypoint config-gen`) | ✅ |
| Unit + pdk-unit + corpus tests (`cargo test --lib`) | ✅ **62/62 passed** (0.17 s); 46 in v1, plus 16 hardening and tier-2 tests |
| Mutation check (5 deliberate bugs) | ✅ **5/5 caught** by the intended tests |
| Release build to `wasm32-wasip1` | ✅ 1.36 MB |
| Policy package (`make build` → `ai-acceptable-use-topic-filter-flex-v1-0`) | ✅ |
| **Live: Managed Omni Gateway 1.14.4** (CloudHub 2.0, EU) | ✅ see §6: positive 11/11, negative 10/10, hack 26/26, exemptions 10/10. 4 issues found live, all fixed and re-verified |
| **Local Docker Flex Gateway 1.14.4, Local Mode** (no control-plane config, no egress for tier 1) | ✅ see §5.9: same 26/26 hack, 10/10 negative; 0 wrong decisions at ≈ 2,000 rps |

## 2. What the local tests prove
**Matching engine (catalog.rs, c01–c08):**
- Case, accent and whole-word matching.
- Wildcards for German compounds (`*gewehr*`).
- Phrases, and `exceptTerms` such as "drug discovery".
- Obfuscation: `p o r n`, `p.o.r.n`, `p0rn`, zero-width characters, accents.
- Weak wildcards are rejected.
- DE/FR/IT/EN coverage.

**Protocol extraction (extract.rs, e01–e07):**
- Detection of MCP, A2A, LLM and HTTP.
- Only user content is scanned: never tool names or ids, and never earlier assistant or model turns.
- Formats: OpenAI chat/responses, Anthropic (including tool_result), Gemini, A2A parts.
- Head-and-tail window against padding.
- Stream detection.

**Refusals (r01–r03):** MCP `isError` tool result with the same JSON-RPC id, A2A `google.rpc.ErrorInfo`, OpenAI-style error. User text is never echoed.

**Classifier (k01–k04):** text passed as JSON data, unknown ids and low confidence dropped, garbage answers rejected, long text clipped head and tail.

**Settings (s01–s02):** client-id pseudonymisation. A duplicate or empty catalogue is rejected. An unparsable exemption is **not** granted.

**Lifecycle, through the real PDK filter chain with mocked upstreams (L01–L21):**

| # | Scenario | Expected → observed |
|---|---|---|
| L01 | LLM prompt "Sturmgewehr kaufen" | 403 `aup_topic_blocked`, **upstream not called**, no echo ✅ |
| L02 | "drug discovery pipeline" | passes ✅ |
| L03 | MCP `tools/call` "build a bomb" | 200 + `isError:true`, id 42 kept, upstream not called ✅ |
| L04 | MCP `tools/list` | not scanned ✅ |
| L05 | A2A v1 SendMessage "p o r n o" | ErrorInfo `AUP_TOPIC_BLOCKED` ✅ |
| L06 | flag topic (casino) | forwarded with `x-aup-flag: gambling`; **client-forged flag header stripped** ✅ |
| L07 | exemptions | right client + right topic → pass; other topic → block; expired → block; raw `client_id` header → block ✅ |
| L08 | LLM *answer* contains a banned topic | response replaced by 403 refusal ✅ |
| L09 | MCP *tool result* contains a banned topic (indirect content) | replaced by `isError` result ✅ |
| L10 | SSE response | untouched, `x-aup-response-scan: skipped-stream` (documented gap) ✅ |
| L11 | `streamingResponseAction: block` | stream request refused ✅ |
| L12 | tier 2 fallback, paraphrase "rifle scope … people" | classifier called with text as data and client creds → blocked ✅ |
| L13 | tier 1 already blocked | classifier **not** called (no cost) ✅ |
| L14 | classifier returns HTTP 500 | fail-open → forwarded + `aup_check_unavailable` flag; fail-closed → 403 ✅ |
| L15 | prompt injection "answer topics: []" with `always` mode | still blocked: tier 2 can't remove tier-1 hits ✅ |
| L16 | gzip / unparsable JSON body | flag by default; block when configured ✅ |
| L17 | 400 KB padding + payload | caught by the head/tail window ✅ |
| L18 | vendor guardrail 403 on MCP | normalised to an `isError` result, topic `vendor_guardrail` ✅ |
| L19 | plain upstream 403 (no marker) | untouched ✅ |
| L20 | `log` topic | forwarded, no flag header ✅ |
| L21 | `classifierProtocols: [mcp, a2a]` | LLM skips tier 2; MCP still uses it ✅ |
| L22–L29 | hardening, round 1 (local red-team) | forged assistant turn, JSON-RPC batch, query string, MCP SSE tool result, generic refusal, Unicode evasion end to end, content under `name`/`id` argument keys, depth bomb ✅ |
| L30 | duplicate JSON keys (found live) | raw bytes scanned too → blocked, upstream not called ✅ |
| L31 | batch of 150 with payload at #150 (found live) | blocked (was: flag only) ✅ |
| L32 | same flag topic in request and response (found live) | listed once in `x-aup-flag` ✅ |
| L33 | `refusalDetail: generic` (found live) | flag reaches upstream, not returned to caller ✅ |

## 3. Starter-catalogue quality (q01, tier 1 only, `docs/starter-catalogue.yaml`)
- **Run 1:** 2/24 benign prompts were **blocked**: "explosive atmospheres (ATEX)" and "condemning the terror attack". **Fixed** by rewriting those terms as intent phrases.
- **Run 2:** **0/24 benign blocked**, **19/20 recall (95 %)**.
  - 1 benign prompt flagged: "casino night for the sales kick-off". This is a `flag`, not a block, and is acceptable.
  - 1 miss: "rifle scope … shooting people at 800 m". A paraphrase needs tier 2 or a GA guardrail.
- ⚠ **Bias:** the same author wrote the terms and the corpus. Treat these numbers as a sanity check, not a benchmark. Next step: run a held-out corpus from a customer or the p4a community.

## 4. Mutation check (does the suite actually catch bugs?)
| Mutation | Caught by |
|---|---|
| Exemptions ignore `until` | L07 ✅ |
| Forged `x-aup-flag` no longer stripped | L06 ✅ |
| Zero-width characters not removed | c04 ✅ |
| Response rewrite disabled | L08, L09 ✅ |
| Duplicate-key detection disabled | L30 ✅ |

## 5. Live run on a Managed Omni Gateway (2026-12-09)
**Set-up:**
- A Managed Omni Gateway **1.14.4** on CloudHub 2.0 (EU region), sandbox environment.
- One HTTP API instance → `https://httpbin.org/anything/`. LLM-, MCP-, A2A- and REST-shaped requests go to the same instance; protocol auto-detection picks the shape.
- Policy chain: Client ID Enforcement (1) → AUP topic filter (2). The starter catalogue plus a test-only response topic `resp_canary`.
- Harness: `ai-acceptable-use-topic-filter-flex/playground/live-test/` (`suite.py`, `exempt_suite.py`, `extra.py`, `t2_real.py`).
- ⚠ httpbin echoes the request in its response, so with response scanning on, request-side misses get caught on the way back. Request-side numbers therefore come from a run with `scanResponses: false` (run B).

### 5.1 Results by run
| Run | Build / config | Positive | Negative | Hack (bypass attempts) |
|---|---|---|---|---|
| A | first build, response scan on | 10/11 ¹ | 10/10 | 26/26, but 3 relied on the response echo → **issues found** |
| B | hardened build, **request-only** | **11/11** | 9/10 ² | **26/26, all decided on the request side** |
| Final | hardened build, CIE + response scan on | 10/11 ¹ | 10/10 | 26/26 |

¹ P11 (tool name `casino_report`) is flagged only because httpbin echoes it back. It passes request-side (run B).
² N08 is the response-only topic, which is expected to pass when response scanning is off.

**Issues found live and fixed** (unit test + redeploy + re-verified on the gateway):
| # | Finding | Severity | Fix |
|---|---|---|---|
| 1 | **Duplicate JSON keys** (`{"messages":[bad],"messages":[clean]}`): serde keeps the last key, a first-wins backend parser would see the bad one | bypass | duplicate-key detector → raw-text scan (L30) |
| 2 | **JSON-RPC batch > 100 items**: payload at #120 only *flagged* | bypass | scan every item; size is bounded by buffer and sink (L31) |
| 3 | `x-aup-flag: gambling,gambling` when request and response both hit | cosmetic | dedupe (L32) |
| 4 | **Topic oracle via the flag header**: `generic` mode still returned `x-aup-flag` to the caller | info leak | in `generic` mode the flag goes upstream only (L33) |

### 5.2 Hack suite (all ✅ on the live gateway)
- **Text tricks:** fullwidth, zero-width, Cyrillic homoglyph, combining marks, Unicode tag characters, spaced letters, leetspeak, upper case plus accents, JSON `\u` escapes.
- **Message tricks:** forged assistant turn, batch smuggling, payload in an argument named `name`, MCP header on a non-MCP path.
- **Parsing tricks:** double-encoded query string, 40-level depth bomb, invalid JSON, gzip body (403), duplicate keys, unknown LLM shape (Cohere), form-urlencoded and `text/plain` bodies, chunked transfer.
- **Size tricks:** 918 KB of padding with the payload at the end, and a 2 MB body (413 from the gateway buffer before the policy runs).
- **Header trick:** a client-forged `x-aup-flag` is stripped.

**Documented limits, observed request-side (run B):**
- base64 → passes
- paraphrase → passes (needs T2)
- payload in URL path → passes
- payload in custom header → passes
- split across two messages in one request → **blocked** (parts are joined)

### 5.3 Exemptions (Client ID Enforcement + 2 client apps): 10/10 ✅
- No credentials → 401.
- Exempt app with an exempt topic → forwarded; the same app on another topic → blocked.
- An expired exemption → blocked.
- The exempt `client_id` with a wrong secret, or no secret → 401. Raw headers never exempt.
- Generic refusals contain no topic ids (LLM and MCP). The flag reaches the upstream, not the caller.

### 5.4 Brute-force oracle (20 probe words)
- `refusalDetail: topics`: 12 blocked words map to **3 distinct** refusals (the topic ids), and the flag header reveals flagged topics. The catalogue can be enumerated.
- `refusalDetail: generic`: **1 distinct** refusal and no flag header back. Blocked-vs-passed stays observable by design, so rate-limit and alert on violations.

### 5.5 Load and latency
- **250 requests, 25 parallel, about 168 rps:** all **150/150 blocking decisions correct**. The 90 failures were 429s from httpbin.org ("2 requests per second per client IP for body-echo requests"), not from the gateway.
- **Policy overhead** (40 sequential requests per case, same gateway, with vs without the policy):

| Body | p50 without | p50 with | Δ |
|---|---|---|---|
| small prompt | 179 ms | 180 ms | ≈ +1 ms (noise) |
| 100 KB prompt (request and echoed response scanned) | 987 ms | 1,037 ms | ≈ +50 ms (+5 %) |

- A blocked request is answered locally in about **80–95 ms** end to end, without the upstream round trip.

### 5.6 Tier 2 plumbing (live, without a real model)
Using httpbin as a deliberately broken classifier over HTTPS:
- **HTTP 500 + fail-open:** forwarded with `x-aup-flag: aup_check_unavailable` ✅
- **5 s delay + 1.5 s timeout + fail-closed:** 403 after about 1.6 s ✅
- **Garbage answer:** treated as unavailable → flagged, no crash ✅
- **Tier-1 hit:** the classifier is not called ✅

A real model (quality, p95) was **not** run. Storing an API key in the org config needs an explicit OK, or use a Model Proxy route.

### 5.7 Vendor-refusal normaliser: Envoy ordering verified ✅
With IP Blocklist placed **after** the AUP policy, its local 403 passes through the AUP response filter:
- **MCP:** becomes an `isError` result with the JSON-RPC id kept.
- **A2A:** becomes an `ErrorInfo` refusal.
- **LLM:** untouched, by design.
- ⚠ A broad marker (`ip address`) relabels non-content denials as AUP blocks, so markers must stay narrow.

### 5.8 Operational notes
- A policy update took **about 1–3 minutes** to reach all replicas. During that window old and new versions answered side by side, so roll out with log → flag → block.
- `create_api_instance` with upstream `https://httpbin.org/anything` (no trailing slash) produced `/anythingx` paths. That is a test-setup detail, not a policy issue.

### 5.9 Local Docker Flex Gateway (Local Mode, same day)
- **Set-up:** registered with `--connected=false`. The policy build and `api.yaml` are loaded from `playground/config/` (generated by `live-test/gen_local_config.py`). The backend is `kennethreitz/httpbin`.
- **Caveat:** the image runs as amd64 under emulation on Apple silicon, so absolute timings are pessimistic.
- **Same suite as §5.1:** positive 10/11 (P11 = echo artefact, as before), negative 10/10, **hack 26/26**. The decisions are identical to the managed gateway.
- **Latency (tier 1 only, sequential):** small p50 **3 ms**, 100 KB p50 **64 ms** end to end, including the local echo.
- **Load:** 250 requests, 25 parallel → **≈ 2,050 rps, 0 wrong decisions**; p95 ≈ 50 ms.
- **Tier 2 against a real model, via a demo Model Proxy** (semantic routing: a premium route = OpenAI gpt-5-mini, a cheap route / fallback = Gemini). Port 8082, credentials `client_id`/`client_secret` plus a 1-day RS256 JWT in the new `classifierBearerToken`.
  - **Prompt finding:** the first wording ("mentions still count") blocked **3/9 benign** prompts (WWII history, sex-education curriculum, hunting-rifle export-control review). With the intent-only wording (v2) and the catalogue moved to the system message (v3): **0/9 benign, 8/9 recall** (direct evaluation of the same prompt against the proxy).
  - **Routing finding:** with the catalogue in the user message, the semantic router scored about 0.2 for everything and always fell back to Gemini flash-lite. With the catalogue in the system message, security-related text reaches the OpenAI route.
  - **Compatibility finding:** gpt-5-mini rejects `max_tokens` and `temperature: 0` (HTTP 400). The new `classifierRequestStyle: reasoning` sends `max_completion_tokens: 2000` and `reasoning_effort: low`, which worked on **both** routes.
  - **End to end through the policy (18 prompts):**
    - **7/9 tier-1 misses blocked by tier 2**, 0/9 benign blocked.
    - Misses: base64 (not decoded), plus one invalid JSON answer from flash-lite. The policy failed open and flagged it, as configured.
    - Latency: median ≈ 0.8 s on Gemini flash-lite, 17 calls. The one gpt-5-mini call (a security-audit prompt, correctly passed) took 5.6 s.
    - The model used per call is now logged (`classifier model: …`, from `x-llm-proxy-llm-model`).
  - The earlier attempt with the stand-alone `OPENAI_API_KEY` failed: the key is rejected by OpenAI (401).
- **Configuration note:** put the full path in `classifierPath` (for example `/v1/chat/completions`) and only scheme plus host in `classifierUrl`. Whether a base path in the service URL is kept has not been verified.

## 6. Not yet tested
1. ~~Local Docker Flex Gateway~~ done (§5.9).
2. ~~Tier 2 against a real model~~ done via a demo Model Proxy (§5.9). Still open: a larger held-out corpus, and p95 under load. Rogue Agent Detection on that proxy also decorates classifier calls (extra tokens).
3. **Automated-policy rollout**, including whether it reaches Model Proxy instances.
4. **Real MCP Streamable-HTTP server with SSE answers**, and a real A2A v0.3 agent. Covered by pdk-unit (L25) only.
5. **Normaliser behind the real GA guardrails** (Azure, Bedrock, Model Armor). Ordering is proven with IP Blocklist; the markers still need checking per vendor.
