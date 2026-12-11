# Live test harness (A2D mock upstreams)
Every upstream is an **A2D mock** (no httpbin, no echo container). Each mock answers with an `UPSTREAM_SAW_*`
marker chosen by conditional scenarios, so a governed call proves what reached the upstream:

| Marker | Meaning |
|---|---|
| `UPSTREAM_SAW_CLEAN` | clean call forwarded |
| `UPSTREAM_SAW_FLAGGED` / `UPSTREAM_SAW_FLAG_HEADER` | flag topic forwarded / `x-aup-flag` header reached the upstream |
| `UPSTREAM_SAW_BLOCKED_TOPIC` | a blocked term reached the upstream (must never appear through the gateway, except for exemptions) |
| `UPSTREAM_SAW_RESPCANARY` / `UPSTREAM_SAW_RESPADULT` | the mock answers with a response-side trigger |

Refusals carry `x-aup-direction: request|response`, so request- and response-side blocks are told apart.
Python 3.10+, `pip install pyyaml`.

| Script | What it does |
|---|---|
| `gen_local_config.py` | writes `../config/api.yaml` for Local Mode: one instance per protocol (env `A2D_LLM`, `A2D_MCP`, `A2D_A2A03`, `A2D_A2A10`, `A2D_REST`, optional `A2D_CLASSIFIER` → tier 2 on :8086) |
| `suite.py` | positive, negative, response, 26 hack, review (T1–T3) and limit cases; env `AUP_LLM`, `AUP_MCP`, `AUP_A2A03`, `AUP_A2A10`, `AUP_REST` |
| `gen_local_catalogue_config.py` + `catalogue_suite.py` | central catalogue bench (v1.1): six Local Mode instances in front of the A2D catalogue mock `AI Acceptable-Use Topic Filter Test Catalogue` (`/v1 /v2 /live /empty /rollback /malformed /huge /slow /401 /503`); `catalogue_suite.py base|live-b|bad:<name>|recover`, the `/live` scenario is edited in A2D between phases; env `A2D_LLM`, `A2D_CAT` |
| `t2_suite.py` | tier 2 against an A2D classifier mock (paraphrases, benign, low confidence, timeout/503); `FAIL_MODE=open\|closed` |
| `exempt_suite.py` | exemptions + generic refusal behind Client ID Enforcement; `CLIENTS_FILE` with `exempt`/`regular` apps |

Known A2D limits:
- **A2D LLM mocks send `Content-Type` twice.** Managed Omni Gateway answers 500 when such a mock is the upstream, so the LLM upstream is an A2D **REST** mock in the OpenAI chat-completions shape. As the tier 2 *classifier* (called by the policy's HTTP client), the LLM mock works.
- **All A2D answers are chunked** (no `Content-Length`). Response-side scanning works on them (R01–R05).
- **Shared-tenant rate limit:** `send()` backs off and retries on "Rate limit exceeded".
