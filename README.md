# AI Acceptable-Use Topic Filter: one corporate topic catalogue for LLM, A2A and MCP

An Omni Gateway policy that applies **one corporate acceptable-use catalogue** to every AI asset behind the gateway. Example topics: adult/18+, weapons and war, extremism, gambling, illicit drugs, self-harm, and any topics you add.

- **LLM**: OpenAI chat/completions/responses, Anthropic messages, Gemini generateContent. Prompts and buffered answers are scanned.
- **MCP**: `tools/call` arguments, `prompts/get`, and **tool results**, which catches indirect content that tools pull in.
- **A2A** (v0.3 + v1): message parts, artifacts and task results.

> **Community policy.** Published via p4a.ai and licensed under Apache-2.0. **Not a MuleSoft product and not supported by MuleSoft.** It is built on GA PDK 1.10 and GA Omni Gateway features. Test in a sandbox before production.

**Runtime:** Omni / Flex Gateway 1.12.1 or later (PDK 1.10). No shared state, so any number of replicas behaves the same.

## How it fits next to the GA guardrails

This policy **complements** the GA MuleSoft guardrail integrations and does not replace them. Keep the GA policies for semantic, severity-based moderation:
- Regex Prompt Guard (LLM prompt deny-list)
- A2A v1 Azure / Bedrock guardrails
- Azure Content Safety
- Amazon Bedrock Guardrails
- Google Model Armor
- F5 AI Guardrails
- CrowdStrike
- the Model Proxy *semantic prompt guard*

Add this policy for the parts they don't cover:

| Need | GA today | This policy |
|---|---|---|
| Topic filtering on **MCP** tool arguments and tool results | No MuleSoft OOTB guardrail moderates MCP topics (MCP PII Detector covers PII) | ✅ |
| Topic filtering on **A2A v0.3** | A2A v1 Azure / Bedrock guardrails cover v1.0 | ✅ v0.3 and v1.0 |
| **One catalogue** across LLM + A2A + MCP | Rules live in each vendor's store | ✅ one versioned config, optionally **one central catalogue** for all instances (v1.1, `catalogueService`, merge: local entries add or tighten, never weaken) |
| **Exemptions** per authenticated client (e.g. export-control or HR investigation agents) | Not documented for any guardrail | ✅ time-boxed, client-id only |
| **No-egress** deterministic floor (multilingual terms, compound words, obfuscation) | Vendor calls or embeddings | ✅ tier 1 runs in-gateway |
| **Agent-readable refusals** | Mostly bare 403 / vendor bodies | ✅ MCP `isError` result, A2A `ErrorInfo`, OpenAI-style error |
| Normalising rejections from an OOTB guardrail on MCP/A2A | — | ✅ `normalizeVendorRefusals` (lab-validate per vendor) |

## Central catalogue (v1.1)
Set `catalogueService` (HTTPS) and the policy polls one JSON document in the background (default every 60 s) and merges it with local `topics`. Safeguards: authorization header, never-empty guard, anti-rollback (`sequence`), size caps, last good kept on any failure, `catalogue_loaded` / `catalogue_rejected` / `catalogue_stale` / `catalogue_merge_warning` log lines, `catalog` label on every evidence line. Host it in Git, Exchange, an internal API or a governance tool. A starter is published as [docs/starter-catalogue.json](docs/starter-catalogue.json) (and `.yaml`). Details: Configuration tab. State is per gateway worker, in memory.

## Tiers
1. **T1, local terms** (always on). Matching is case-, accent-, spacing-, leet- and zero-width-insensitive, on whole words. `waffe*` is a prefix, `*gewehr*` a substring for compounds, and `exceptTerms` cancel a hit (e.g. "drug discovery"). Deterministic, no egress.
2. **T2, own classifier** (optional, `classifierMode: fallback|always`). A zero-shot call to an **OpenAI-compatible endpoint you choose**, typically a Model Proxy route to an approved model (e.g. European-hosted).
   - Strict JSON answer; only catalogue ids are accepted.
   - It can only **add** hits, so it can never unblock a T1 hit.
   - Fail-open (flag) or fail-closed.
3. **BYO guardrail.** Place this policy *before* a GA guardrail policy. With `normalizeVendorRefusals`, its 400/403 on MCP/A2A becomes a protocol-native refusal and produces the same evidence line.

## Decisions and evidence
- Each topic has an action: `block` (answered locally, upstream not called), `flag` (forwarded with `x-aup-flag`; a client-supplied `x-aup-flag` is always stripped) or `log`.
- `unscannableAction` covers oversized and unparsable bodies and binary/multipart uploads on plain HTTP (not buffered); `compressedAction` covers compressed bodies. `streamingResponseAction` covers SSE.
- Every decision writes one log line:
  ```json
  {"event":"aup","dir":"request","proto":"mcp","method":"tools/call","decision":"block","topics":["weapons_war"],"tiers":["T1"],"exempted":[],"clientId":"…","catalogVersion":"2026-12","scannedChars":412,"truncated":false}
  ```
  It **never contains prompt, tool or answer text**. A Policy Violation is raised **only for block decisions** (one per refused call), so it can feed API alerts without scaling with traffic.

## Known limits (by design, stated up front)
- **Only traffic through Omni Gateway / Model Proxy is covered.** Direct SaaS use (ChatGPT, Copilot, Gemini apps) needs egress control (SSE/SWG) plus Agent Scanners for discovery.
- **Binary and multipart uploads on plain HTTP APIs are not buffered**; they get `unscannableAction`. AI traffic is always buffered.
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
docs/                          0-overview / 1-configuration / 2-examples / 3-faq (the four P4A doc tabs), starter-catalogue.yaml, test reports
```

## Build and test
```sh
cd ai-acceptable-use-topic-filter-definition && make build && make release-local   # schema → local Exchange cache
cd ../ai-acceptable-use-topic-filter-flex && cargo +1.89.0 test --lib               # unit + pdk-unit + corpus tests
make build                                                            # wasm32-wasip1 + policy package
make run                                                              # local Flex (needs a registration.yaml)
# live suites against A2D mock upstreams (MCP, A2A v0.3/v1.0, LLM, REST), see playground/live-test/README.md
# local: docker compose -f playground/docker-compose.yaml up (host ports 18084.., Local Mode)
```

## Documentation
The four catalog tabs live in `docs/`: [Overview](docs/0-overview.md), [Configuration](docs/1-configuration.md), [Examples](docs/2-examples.md), [FAQ & See Also](docs/3-faq.md). Latest test report: [docs/test-report-2026-12-21-a2d.md](docs/test-report-2026-12-21-a2d.md) (v1.1.1); earlier: [docs/test-report-2026-12-10-a2d.md](docs/test-report-2026-12-10-a2d.md).

## Changes
- **1.1.1** (2026-12-21): security hardening, no behaviour change. Configuration parse errors no longer quote configuration values (sensitive values included): the message carries the error category, line and column only (canary unit test). The PDK-generated `init` gets the same redaction at build time (`redact-generated-init.sed`, run by `make build-asset-files`; the build fails if the raw dump survives).
- **1.1.0**: see the GitHub release / tag `v1.1.0`.
