# AI Acceptable-Use Topic Filter: one corporate topic catalogue for LLM, A2A and MCP

An Omni Gateway policy that applies **one corporate acceptable-use catalogue** to every AI asset behind the gateway. Example topics: adult/18+, weapons and war, extremism, gambling, illicit drugs, self-harm, and any topics you add.

- **LLM**: OpenAI chat/completions/responses, Anthropic messages, Gemini generateContent. Prompts and buffered answers are scanned.
- **MCP**: `tools/call` arguments, `prompts/get`, and **tool results**, which catches indirect content that tools pull in.
- **A2A** (v0.3 + v1): message parts, artifacts and task results.

> **Community policy.** Published via p4a.ai and licensed under Apache-2.0. **Not a MuleSoft product and not supported by MuleSoft.** It is built on GA PDK 1.10 and GA Omni Gateway features. Test in a sandbox before production.

## How it fits next to the GA guardrails

This policy **complements** the GA MuleSoft guardrail integrations and does not replace them. Keep the GA policies for semantic, severity-based moderation:
- Azure Content Safety
- Amazon Bedrock Guardrails
- Google Model Armor
- F5 AI Guardrails
- CrowdStrike
- the Model Proxy *semantic prompt guard*

Add this policy for the parts they don't cover:

| Need | GA today | This policy |
|---|---|---|
| Topic filtering on **MCP** tool arguments and tool results | No MuleSoft OOTB guardrail inspects MCP content | ✅ |
| **One catalogue** across LLM + A2A + MCP | Rules live in each vendor's store | ✅ one versioned config |
| **Exemptions** per authenticated client (e.g. export-control or HR investigation agents) | Not documented for any guardrail | ✅ time-boxed, client-id only |
| **No-egress** deterministic floor (multilingual DE/FR/IT/EN, compounds, obfuscation) | Vendor calls or embeddings | ✅ tier 1 runs in-gateway |
| **Agent-readable refusals** | Mostly bare 403 / vendor bodies | ✅ MCP `isError` result, A2A `ErrorInfo`, OpenAI-style error |
| Normalising rejections from an OOTB guardrail on MCP/A2A | — | ✅ `normalizeVendorRefusals` (lab-validate per vendor) |

## Tiers
1. **T1, local terms** (always on). Matching is case-, accent-, spacing-, leet- and zero-width-insensitive, on whole words. `waffe*` is a prefix, `*gewehr*` a substring for compounds, and `exceptTerms` cancel a hit (e.g. "drug discovery"). Deterministic, no egress.
2. **T2, own classifier** (optional, `classifierMode: fallback|always`). A zero-shot call to an **OpenAI-compatible endpoint you choose**, typically a Model Proxy route to an approved, e.g. EU-hosted, model.
   - Strict JSON answer; only catalogue ids are accepted.
   - It can only **add** hits, so it can never unblock a T1 hit.
   - Fail-open (flag) or fail-closed.
3. **BYO guardrail.** Place this policy *before* a GA guardrail policy. With `normalizeVendorRefusals`, its 400/403 on MCP/A2A becomes a protocol-native refusal and produces the same evidence line.

## Decisions and evidence
- Each topic has an action: `block` (answered locally, upstream not called), `flag` (forwarded with `x-aup-flag`; a client-supplied `x-aup-flag` is always stripped) or `log`.
- `unscannableAction` covers compressed, oversized and unparsable bodies. `streamingResponseAction` covers SSE.
- Every decision writes one log line:
  ```json
  {"event":"aup","dir":"request","proto":"mcp","method":"tools/call","decision":"block","topics":["weapons_war"],"tiers":["T1"],"exempted":[],"clientId":"…","catalogVersion":"2026-12","scannedChars":412,"truncated":false}
  ```
  It **never contains prompt, tool or answer text**. A policy violation is raised for block and flag decisions, so it can feed API alerts.

## Known limits (by design, stated up front)
- **Only traffic through Omni Gateway / Model Proxy is covered.** Direct SaaS use (ChatGPT, Copilot, Gemini apps) needs egress control (SSE/SWG) plus Agent Scanners for discovery.
- **Streamed LLM and A2A answers (SSE) are not scanned** in v1.0. MCP Streamable-HTTP answers to `tools/call`, `prompts/get` and `resources/read` are buffered and scanned (`bufferMcpSse`). The request is always scanned, and `streamingResponseAction: block` can force non-streamed use where needed.
- **Scanned:** JSON bodies (all roles, all argument keys, batches of any size), raw text when the JSON is invalid, too deep or has duplicate keys, and decoded query strings. **Not scanned on the request side:** the URL path and custom headers. Put the policy on AI assets that carry content in the body.
- T1 is a high-precision floor, not semantic understanding. Paraphrases ("rifle scope … shooting people"), base64 and other encodings need T2 or a GA guardrail. Content split across *separate* requests is not correlated.
- Payload buffering counts toward the gateway buffer limit. On Managed Omni Gateway 1.14.4, a 2 MB body was rejected with 413 before the policy ran.
- Classification is probabilistic in T2. Roll out each topic as `log` → `flag` → `block` and review flagged traffic.
- `refusalDetail: topics` lets a caller enumerate which words map to which topic. Use `generic` where that matters; the flag header is then also kept from the caller. Pair the policy with Rate Limiting / Spike Control against brute-force probing.
- `normalizeVendorRefusals` turns *any* later-policy 400/403 whose body matches a marker into an AUP refusal. Keep markers narrow (a marker like `ip address` relabelled an IP-blocklist denial as an AUP block in the live test).

## Layout
```
ai-acceptable-use-topic-filter-definition/   gcl.yaml (schema), exchange.json, Makefile
ai-acceptable-use-topic-filter-flex/         Cargo.toml, src/{lib,catalog,extract,classifier,refusal,settings}.rs, tests, playground/ (local Flex + live-test harness)
docs/                          starter-catalogue.yaml, test-report.md
```

## Build and test
```sh
cd ai-acceptable-use-topic-filter-definition && make build && make release-local   # schema → local Exchange cache
cd ../ai-acceptable-use-topic-filter-flex && cargo +1.89.0 test --lib               # unit + pdk-unit + corpus tests
make build                                                            # wasm32-wasip1 + policy package
make run                                                              # local Flex (needs a registration.yaml)
# live suite against any gateway hosting the policy in front of httpbin /anything:
# playground/live-test/suite.py <gateway-url>/<base-path>   (see docs/test-report.md §5)
```
