# Configuration

All parameters with defaults, generated from `gcl.yaml`. Fields marked 🔒 are sensitive and masked in API Manager.

## Catalogue

| Parameter | Type | Default | Description |
|---|---|---|---|
| `catalogVersion` | string | `1` | Version label of the topic catalogue (written to every evidence line). |
| `topics` (required unless `catalogueService` is set) | array | `[]` | The corporate topic catalogue. One entry per banned or watched topic. With a central catalogue these are **local additions** merged on top of it. |
| `exemptions` | array | `[]` | Time-boxed exemptions per authenticated client id (from the PDK Authentication object, i.e. place this policy AFTER Client ID Enforcement / JWT). Never read from raw headers. |

## Central catalogue (v1.1)

Optional. Without `catalogueService` the policy behaves exactly as in v1.0 (local `topics` only). With it, one catalogue served from a single place governs every instance, and each instance can still add its own topics and terms.

| Parameter | Type | Default | Description |
|---|---|---|---|
| `catalogueService` | service URL | | Base URL of the central catalogue. **HTTPS required** (plain `http` only for `localhost` / `127.0.0.1`). The path of this URL is kept and `cataloguePath` is appended. |
| `cataloguePath` | string (`^/`) | `/aup-catalogue.json` | Path of the catalogue document. |
| `catalogueAuthorization` 🔒 | string | | Header value sent as `Authorization`, as is (for example `Bearer ...`). |
| `cataloguePollSeconds` | integer 5-86400 | `60` | Background poll interval. Never on the request path. |
| `catalogueMaxStaleSeconds` | integer 10-604800 | `600` | Without a successful refresh for this long, `catalogue_stale` is logged. The last good catalogue stays enforced. |
| `catalogueMinTopics` | integer 1-200 | `1` | Never-empty guard: a catalogue with fewer topics is rejected. |
| `catalogueStartup` | `local` / `closed` | `local` | Before the first successful load. `local` enforces the local `topics` only and marks requests with `x-aup-flag: aup_catalogue_pending`. `closed` refuses requests that would be scanned until the catalogue has loaded. |

**Remote document** (same topic schema as `topics`; a ready-to-host starter is `docs/starter-catalogue.json`):

```json
{"catalogVersion": "corp-2027-01-15", "sequence": 42,
 "topics": [{"id": "weapons_war", "label": "Weapons and war", "description": "...",
             "action": "block", "terms": ["..."], "exceptTerms": ["..."]}]}
```

`catalogVersion` (text, at most 64 characters) and `sequence` (integer, raise it with every release) are required.

**Merge rules: a local entry can only add or tighten, never weaken a central topic.**

| Case | Result |
|---|---|
| Topic only in the central catalogue, or only local | Included as is |
| Same `id` in both | `terms` = union; `action` = the stricter one (`block` > `flag` > `log`); `scope` = the wider one; `label` and `description` = central |
| Local `exceptTerms` on a central topic | **Ignored**, with a `catalogue_merge_warning` (exceptions weaken a central block and belong in the central catalogue) |
| Central `exceptTerms` | Kept |
| Local `action` weaker than central | Central action kept, `catalogue_merge_warning` |

**Safeguards**

| Safeguard | Behaviour |
|---|---|
| HTTPS + `catalogueAuthorization` | Only the owner of the catalogue can serve it |
| Never-empty | Fewer than `catalogueMinTopics` topics: rejected, last good kept |
| Anti-rollback | `sequence` must be at least the last loaded one (per worker, in memory); a lower one is rejected |
| Size and complexity caps | At most 1 MB, 200 topics, 5,000 terms (terms plus `exceptTerms`), 200 characters per term; otherwise rejected |
| Malformed, non-2xx, timeout (5 s) | Rejected, last good kept |
| Unchanged document | Hash compare: no recompile, no log line |
| Evidence | Every evidence line carries `"catalog": "remote:<catalogVersion>#<sequence>+local:<catalogVersion>"` |

**Log lines** (JSON after the `[aup-topic-filter]` prefix): `catalogue_loaded` (version, sequence, topic and term counts, added and removed topic ids), `catalogue_rejected` (reason such as `http_503`, `malformed`, `too_few_topics`, `rollback`, `too_large`, `term_too_long`, plus `lastGood`; repeated rejections are logged once and then at most once a minute), `catalogue_stale`, `catalogue_merge_warning` (`except_terms_ignored`, `action_weaker_ignored`, `scope_narrower_ignored`).

## Loud configuration errors

Values the form cannot enforce (for example an `until` date that is not RFC 3339, a plain `http` catalogue URL) never fail silently. At start-up the policy logs one `config_invalid` line per problem (field and reason, never the value), and every response carries `x-p4a-config-error: <field>[,<field>]`. The policy keeps running with the documented fallback: an invalid exemption is **not** granted, a non-HTTPS catalogue is **not** loaded, a value outside its range is clamped. `classifierProtocols: []` is treated as the default (all protocols). A configuration without `topics` and without `catalogueService` is refused at start-up.

## Scanning

| Parameter | Type | Default | Description |
|---|---|---|---|
| `protocol` | string (auto \| mcp \| a2a \| llm \| http) | `auto` | Request/response shape. 'auto' detects MCP, A2A, LLM (OpenAI/Anthropic/Gemini) or plain HTTP. |
| `scanResponses` | boolean | `True` | Also scan buffered (non-streaming) responses for topics with scope response/both. |
| `maxScanBytes` | integer | `1048576` | Text budget per message. Default = the gateway's default 1 MB buffer limit, so the whole body is scanned. Larger text is scanned head+tail and marked 'unscannable'. Raise together with the gateway buffer limit. |
| `unscannableAction` | string (pass \| flag \| block) | `flag` | What to do with bodies that cannot be fully scanned: oversized text, and binary or multipart uploads on plain HTTP APIs. Those uploads are recognised from `content-type` and are **not buffered**, so they cost no gateway memory. AI traffic (MCP, A2A, LLM) is always buffered and scanned, whatever its content-type. With `flag` the call is forwarded with `x-aup-flag: aup_unscannable`. |
| `compressedAction` | string (pass \| flag \| block) | `block` | Compressed request bodies (content-encoding gzip/br/…) cannot be read by the policy. Default 'block': AI clients rarely compress requests, and an unread body would otherwise bypass the filter. |
| `scanQueryString` | boolean | `True` | Also scan decoded query-string values (APIs that take prompts as ?q=…). |
| `bufferMcpSse` | boolean | `True` | Buffer and scan SSE answers of MCP tools/call, prompts/get and resources/read (Streamable HTTP servers often answer single calls over SSE). These streams end with the answer; long-lived GET notification streams are never buffered. |
| `streamingResponseAction` | string (pass \| flag \| block) | `pass` | Streaming (SSE) responses cannot be scanned in this version. 'pass' forwards them, 'flag' marks them, 'block' rejects requests that ask for a streamed answer (stream:true / message/stream). |

## Tier 2 classifier (optional)

| Parameter | Type | Default | Description |
|---|---|---|---|
| `classifierMode` | string (off \| fallback \| always) | `off` | Optional tier 2. 'off' = terms only. 'fallback' = call the classifier only when no term matched. 'always' = call it on every scanned request. |
| `classifierUrl` | service URL |  | OpenAI-compatible endpoint, ideally your own Model Proxy route with an approved model (e.g. European-hosted). Example: https://modelproxy.example.com/v1 |
| `classifierProtocols` | array | `[mcp, a2a, llm, http]` | Protocols that may use tier 2. Tip: on LLM traffic prefer the GA Model Proxy semantic prompt guard or a GA guardrail, and use tier 2 for MCP/A2A. |
| `classifierAuth` | string (clientIdSecret \| bearer) | `clientIdSecret` | How to authenticate to the classifier. 'clientIdSecret' sends client_id / client_secret headers (Model Proxy with Client ID Enforcement); 'bearer' sends classifierClientSecret as 'Authorization: Bearer'. |
| `classifierPath` | string | `/chat/completions` | Path appended to `classifierUrl`, e.g. `/<llm-proxy-label>/chat/completions`. |
| `classifierModel` | string |  | Model name sent in the request; leave empty when the route picks the model. |
| `classifierClientId` | string |  | client_id of the client app allowed to call the classifier route. |
| `classifierClientSecret` 🔒 | string |  | client_secret (`clientIdSecret`) or the token (`bearer`). |
| `classifierBearerToken` 🔒 | string |  | Optional token sent as 'Authorization: Bearer' IN ADDITION to client_id / client_secret, e.g. for a Model Proxy that enforces Client ID Enforcement and JWT validation. Leave empty otherwise. |
| `classifierRequestStyle` | string (standard \| reasoning) | `standard` | 'standard' sends temperature 0 and max_tokens (gpt-4o class, most OpenAI-compatible models). 'reasoning' sends max_completion_tokens and reasoning_effort low, as required by reasoning models such as gpt-5; through Model Proxy it also worked with Gemini. |
| `classifierTimeoutMs` | integer | `1500` | Timeout of the classifier call (200–10000). Hosted models through Model Proxy answered in 1.1–1.7 s in our tests, so set **3000 or more**. On timeout, `classifierFailMode` applies. |
| `classifierMinConfidence` | number | `0.7` | Minimum confidence (0–1) for a classifier topic to count. |
| `classifierMaxChars` | integer | `6000` | Maximum characters sent to the classifier (500–50000); longer text is sent as head + tail. |
| `classifierFailMode` | string (open \| closed) | `open` | open = forward and flag on classifier error; closed = refuse. |

## Refusals and vendor guardrails

| Parameter | Type | Default | Description |
|---|---|---|---|
| `refusalMessage` | string | `This request was not processed because it touches a topic excluded by the company's acceptable-use policy: {topics}.` | Refusal text. {topics} is replaced by the topic labels. Never echoes user content. |
| `refusalDetail` | string (topics \| generic) | `topics` | 'topics' names the matched topics in refusals (helps agents and users). 'generic' hides them, so probing cannot learn which term or topic fired (anti-oracle); the x-aup-flag header then goes to the upstream only, not back to the caller. Evidence lines always keep the full detail. |
| `policyUrl` | string |  | Link to the internal AI acceptable-use policy, added to refusals. |
| `llmRefusalStatus` | integer | `403` | HTTP status for LLM refusals (403 like the MuleSoft guardrail policies, or 400 like OpenAI). |
| `normalizeVendorRefusals` | boolean | `False` | Bring-your-own-guardrail mode. Place this policy BEFORE an OOTB guardrail policy (Azure Content Safety, Bedrock, Model Armor, F5, CrowdStrike AIDR). When that guardrail rejects an MCP or A2A call with a bare 400/403, the rejection is rewritten into an MCP tool error / A2A ErrorInfo and logged with the same evidence line. |
| `vendorRefusalMarkers` | array | `[guardrail, content safety, model armor, aidr, content policy, violat]` | Case-insensitive substrings that identify a guardrail rejection body. |

## Evidence and logging

| Parameter | Type | Default | Description |
|---|---|---|---|
| `emitViolation` | boolean | `True` | Report a Policy Violation for **block decisions only**: one per refused call, never for forwarded calls. Flag and log decisions never emit one; they show up in the `x-aup-flag` header and the evidence line. The volume therefore equals the number of blocks. See *Policy Violation volume* below. |
| `logClientId` | string (plain \| hash \| none) | `plain` | How the client id appears in evidence lines. 'hash' pseudonymises it (topic + identity can be sensitive, e.g. self-harm; works-council/GDPR). |
| `logMatchedTerm` | boolean | `False` | Add the matched catalogue term (never user text) to the evidence line. |

## Topic entry (`topics[]`)

| Field | Type | Default | Description |
|---|---|---|---|
| `id` | string |  | Stable topic id, e.g. adult_18plus, weapons_war. |
| `label` | string |  | Human/LLM readable name used in refusals. |
| `description` | string |  | One-sentence definition (also sent to the optional classifier). |
| `action` | string (block \| flag \| log) | `block` | `block` refuses locally, `flag` forwards with `x-aup-flag`, `log` records only. |
| `scope` | string (request \| response \| both) | `both` | Scan prompts/arguments (request), answers/tool results (response) or both. |
| `terms` | array | `[]` | Terms and phrases (any language). Matching is case-, accent- and spacing-insensitive on whole words. 'waffe*' = prefix, '*gewehr' = suffix, '*porn*' = substring (use for compounds). |
| `exceptTerms` | array | `[]` | Phrases that cancel a hit inside them, e.g. 'drug discovery'. |

## Exemption entry (`exemptions[]`)

| Field | Type | Default | Description |
|---|---|---|---|
| `clientId` | string |  | Authenticated client id (from Client ID Enforcement / JWT placed before this policy). |
| `topics` (required) | array |  | Topic ids, or "*" for all topics. |
| `until` | string |  | RFC 3339 with offset, e.g. 2027-06-30T00:00:00Z. Max one year is recommended. |
| `reason` | string |  | Free text written to the evidence line (ticket, approver). |

## Policy Violation volume (T1)

- A Policy Violation is raised once per **blocked** call, and only when `emitViolation: true`.
- Forwarded calls never raise one, whether clean, flagged, logged or exempted.
- At tens of thousands of AI calls a day, violation volume therefore tracks your block rate, not your traffic.
- Proven live on a Managed Omni Gateway: 2 blocks and 5 flags on the same API raised exactly 2 violations in Anypoint Monitoring.
- Set `emitViolation: false` if you only want the evidence log lines.

## Body buffering (T2)

- The policy reads `content-type` and `content-length` from the headers first.
- Binary and multipart uploads on plain HTTP APIs (`multipart/*`, `image/*`, `audio/*`, `video/*`, `application/octet-stream`, `pdf`, `zip`, `gzip` …) are **not buffered**. They take the headers-only path and get `unscannableAction`.
- MCP, A2A and LLM requests are always buffered, even if a client sends them as `application/octet-stream`. This stops a content-type trick from bypassing the filter.
- Compressed requests get `compressedAction` (default `block`).
- The buffer is bounded by the gateway buffer limit. On Managed Omni Gateway 1.14.4, a 2 MB body was rejected with 413 before the policy ran.

## Protocol detection (T3)

With `protocol: auto` the policy detects:
- **MCP** by a JSON-RPC MCP method (`initialize`, `tools/*`, `prompts/*`, `resources/*` …) or the `Mcp-Protocol-Version` / `Mcp-Session-Id` headers.
- **A2A** by the `a2a-version` header, the `/.well-known/agent*` card paths, the v1.0 HTTP+JSON paths (`/message:send`, `/message:stream`, `/v1/message:*`), or a JSON-RPC A2A method after the body is read. Both method sets are recognised:
  - v0.3: `message/send`, `message/stream`, `tasks/get`, `tasks/cancel`, `tasks/resubscribe`, `tasks/pushNotificationConfig/*`, `agent/getAuthenticatedExtendedCard`
  - v1.0: `SendMessage`, `SendStreamingMessage`, `GetTask`, `ListTasks`, `CancelTask`, `SubscribeToTask`, `*TaskPushNotificationConfig`, `GetExtendedAgentCard`
- **LLM** by the OpenAI, Anthropic and Gemini paths and body shapes.

Set `protocol` explicitly only if one API carries a shape that auto-detection would read differently.

## External calls: the tier 2 classifier (T7)

The tier 2 classifier is the only external service the policy calls, and only if `classifierMode` is not `off`.

- **Credential:** a client app you create in Anypoint (Access Management → Connected Apps / API Manager client app). Give it a contract **only** on the classifier route, e.g. one Model Proxy route to an approved model. It needs no other permission.
  - `clientIdSecret` sends `client_id` / `client_secret` headers. This matches Client ID Enforcement on Model Proxy: [Client ID Enforcement](https://docs.mulesoft.com/gateway/latest/policies-included-client-id-enforcement).
  - `bearer` sends `classifierClientSecret` as `Authorization: Bearer`.
  - `classifierBearerToken` adds a bearer token next to client id/secret, for a proxy that also validates a JWT.
- **Storage:** the values sit in the policy configuration as sensitive fields. They are masked in API Manager and delivered to the gateway with the policy config.
- **Lifetime, refresh and caching:** the policy does **not** obtain, cache or refresh tokens. It sends exactly what is configured on each classifier call. A JWT in `classifierBearerToken` has the lifetime you gave it, so rotate it (and the client secret) by updating the policy configuration before it expires.
- **Data sent:** at most `classifierMaxChars` characters of the scanned text, the topic ids and descriptions, and an instruction to answer with strict JSON. Nothing is sent when tier 1 already blocked the call (`fallback`).
- **Failure:** timeout or a non-2xx answer applies `classifierFailMode`. `open` forwards the call with `x-aup-flag: aup_check_unavailable`; `closed` refuses it.

## Runtime floor and state (T8)

- **Minimum gateway:** Omni / Flex Gateway **1.12.1** (PDK 1.10, `MIN_FLEX_VERSION` in the implementation Makefile). Tested on Managed Omni Gateway 1.14.4 and Flex Gateway 1.14.4 in Local Mode.
- **State:** without a central catalogue none: the catalogue and exemptions are compiled from the configuration on each replica, and each decision depends only on the current call. With a central catalogue, each gateway **worker** keeps its own in-memory copy (last loaded `sequence`, hash, compiled topics). There is no DataStorage and no shared cache, so replicas and workers can differ for at most one poll interval after a change, and a worker that has never loaded stays on the `catalogueStartup` behaviour. Restarting a replica resets the anti-rollback counter.
- **External call (catalogue):** a plain `GET` of `cataloguePath` with `Accept: application/json` and, if set, the `Authorization` header. Nothing else is sent: no prompt text, no client ids, no topic names. The credential is the sensitive field `catalogueAuthorization`; the policy does not fetch, cache or refresh tokens, so rotate it by updating the policy configuration. Timeout 5 s. Least privilege: a read-only credential on that one file (for example a fine-grained read-only token on one repository path, or an Exchange / API credential scoped to the catalogue asset).
