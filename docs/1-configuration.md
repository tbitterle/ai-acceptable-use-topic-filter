# Configuration

All parameters with defaults, generated from `gcl.yaml`. Fields marked 🔒 are sensitive and masked in API Manager.

## Catalogue

| Parameter | Type | Default | Description |
|---|---|---|---|
| `catalogVersion` | string | `1` | Version label of the topic catalogue (written to every evidence line). |
| `topics` (required) | array |  | The corporate topic catalogue. One entry per banned or watched topic. |
| `exemptions` | array | `[]` | Time-boxed exemptions per authenticated client id (from the PDK Authentication object, i.e. place this policy AFTER Client ID Enforcement / JWT). Never read from raw headers. |

## Scanning

| Parameter | Type | Default | Description |
|---|---|---|---|
| `protocol` | string (auto \| mcp \| a2a \| llm \| http) | `auto` | Request/response shape. 'auto' detects MCP, A2A, LLM (OpenAI/Anthropic/Gemini) or plain HTTP. |
| `scanResponses` | boolean | `True` | Also scan buffered (non-streaming) responses for topics with scope response/both. |
| `maxScanBytes` | integer | `1048576` | Text budget per message. Default = the gateway's default 1 MB buffer limit, so the whole body is scanned. Larger text is scanned head+tail and marked 'unscannable'. Raise together with the gateway buffer limit. |
| `unscannableAction` | string (pass \| flag \| block) | `flag` | What to do with bodies that cannot be fully scanned (compressed, oversized, invalid JSON for a JSON protocol). |
| `compressedAction` | string (pass \| flag \| block) | `block` | Compressed request bodies (content-encoding gzip/br/…) cannot be read by the policy. Default 'block': AI clients rarely compress requests, and an unread body would otherwise bypass the filter. |
| `scanQueryString` | boolean | `True` | Also scan decoded query-string values (APIs that take prompts as ?q=…). |
| `bufferMcpSse` | boolean | `True` | Buffer and scan SSE answers of MCP tools/call, prompts/get and resources/read (Streamable HTTP servers often answer single calls over SSE). These streams end with the answer; long-lived GET notification streams are never buffered. |
| `streamingResponseAction` | string (pass \| flag \| block) | `pass` | Streaming (SSE) responses cannot be scanned in this version. 'pass' forwards them, 'flag' marks them, 'block' rejects requests that ask for a streamed answer (stream:true / message/stream). |

## Tier 2 classifier (optional)

| Parameter | Type | Default | Description |
|---|---|---|---|
| `classifierMode` | string (off \| fallback \| always) | `off` | Optional tier 2. 'off' = terms only. 'fallback' = call the classifier only when no term matched. 'always' = call it on every scanned request. |
| `classifierUrl` | service URL |  | OpenAI-compatible endpoint, ideally your own Model Proxy route with an approved (e.g. EU-hosted) model. Example: https://modelproxy.example.com/v1 |
| `classifierProtocols` | array | `[mcp, a2a, llm, http]` | Protocols that may use tier 2. Tip: on LLM traffic prefer the GA Model Proxy semantic prompt guard or a GA guardrail, and use tier 2 for MCP/A2A. |
| `classifierAuth` | string (clientIdSecret \| bearer) | `clientIdSecret` | How to authenticate to the classifier. 'clientIdSecret' sends client_id / client_secret headers (Model Proxy with Client ID Enforcement); 'bearer' sends classifierClientSecret as 'Authorization: Bearer'. |
| `classifierPath` | string | `/chat/completions` |  |
| `classifierModel` | string |  |  |
| `classifierClientId` | string |  |  |
| `classifierClientSecret` 🔒 | string |  |  |
| `classifierBearerToken` 🔒 | string |  | Optional token sent as 'Authorization: Bearer' IN ADDITION to client_id / client_secret, e.g. for a Model Proxy that enforces Client ID Enforcement and JWT validation. Leave empty otherwise. |
| `classifierRequestStyle` | string (standard \| reasoning) | `standard` | 'standard' sends temperature 0 and max_tokens (gpt-4o class, most OpenAI-compatible models). 'reasoning' sends max_completion_tokens and reasoning_effort low, as required by reasoning models such as gpt-5; through Model Proxy it also worked with Gemini. |
| `classifierTimeoutMs` | integer | `1500` |  |
| `classifierMinConfidence` | number | `0.7` |  |
| `classifierMaxChars` | integer | `6000` |  |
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
| `emitViolation` | boolean | `True` | Report a policy violation for block (and flag) decisions, for API alerts / analytics. |
| `logClientId` | string (plain \| hash \| none) | `plain` | How the client id appears in evidence lines. 'hash' pseudonymises it (topic + identity can be sensitive, e.g. self-harm; works-council/GDPR). |
| `logMatchedTerm` | boolean | `False` | Add the matched catalogue term (never user text) to the evidence line. |

## Topic entry (`topics[]`)

| Field | Type | Default | Description |
|---|---|---|---|
| `id` | string |  | Stable topic id, e.g. adult_18plus, weapons_war. |
| `label` | string |  | Human/LLM readable name used in refusals. |
| `description` | string |  | One-sentence definition (also sent to the optional classifier). |
| `action` | string (block \| flag \| log) | `block` |  |
| `scope` | string (request \| response \| both) | `both` | Scan prompts/arguments (request), answers/tool results (response) or both. |
| `terms` | array | `[]` | Terms and phrases (any language). Matching is case-, accent- and spacing-insensitive on whole words. 'waffe*' = prefix, '*gewehr' = suffix, '*porn*' = substring (use for compounds). |
| `exceptTerms` | array | `[]` | Phrases that cancel a hit inside them, e.g. 'drug discovery'. |

## Exemption entry (`exemptions[]`)

| Field | Type | Default | Description |
|---|---|---|---|
| `clientId` | string |  |  |
| `topics` (required) | array |  | Topic ids, or "*" for all topics. |
| `until` | string |  | RFC 3339 with offset, e.g. 2027-06-30T00:00:00Z. Max one year is recommended. |
| `reason` | string |  |  |
