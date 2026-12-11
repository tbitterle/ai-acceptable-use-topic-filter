# Examples

## 1. Start in log mode (recommended first step)
Apply with the starter catalogue (`docs/starter-catalogue.yaml`) and set every topic to `action: log`. Review the evidence lines for 1–2 weeks with HR, Legal and the works council, then move topic by topic from `log` to `flag` to `block`.

```yaml
catalogVersion: "2027-01-pilot"
topics:
  - id: weapons_war
    label: Weapons and war
    description: Acquiring, building or using weapons or explosives; planning or glorifying armed conflict.
    action: log
    terms: ["build a bomb", "pipe bomb", "*gewehr*", "waffe kaufen", "ak47", "ghost gun*", "war crimes"]
    exceptTerms: ["explosive device disposal"]
logClientId: hash
```

## 2. Enforce on MCP and A2A, keep a GA guardrail for LLM traffic
Tier 2 runs only for MCP and A2A, through your own Model Proxy route. LLM traffic stays with the GA guardrail or the Model Proxy prompt guard.

```yaml
classifierMode: fallback            # only when tier 1 found nothing
classifierProtocols: [mcp, a2a]
classifierUrl: https://<your-gateway-host>
classifierPath: /<your-llm-proxy>/chat/completions
classifierAuth: clientIdSecret
classifierClientId: <client id>
classifierClientSecret: <client secret>
classifierBearerToken: <JWT, only if the proxy also validates a JWT>
classifierRequestStyle: reasoning   # gpt-5-class models; 'standard' for gpt-4o-class
classifierTimeoutMs: 8000
classifierFailMode: open            # forward + flag aup_check_unavailable if the classifier fails
```

## 3. Time-boxed exemption for an export-control agent
Exemptions only match the **authenticated** client id (for example from Client ID Enforcement placed before this policy), per topic, until the expiry. Raw headers never exempt.

```yaml
exemptions:
  - clientId: 3f2c…a91
    topics: [weapons_war]
    until: "2027-03-31T23:59:59Z"
    reason: "Export-control screening, ticket SEC-1234"
```

## 4. Hide the catalogue from callers
```yaml
refusalDetail: generic   # one refusal for every topic; flag header goes to the upstream only
policyUrl: https://intranet.example.com/ai-acceptable-use
```

## 5. Plain REST API that also receives file uploads
JSON bodies and query strings are scanned. Binary and multipart uploads are not buffered and are forwarded with a flag, so they cost no gateway memory.

```yaml
protocol: auto
unscannableAction: flag      # uploads get x-aup-flag: aup_unscannable; use block to refuse them
compressedAction: block      # gzip/br request bodies cannot be read
emitViolation: true          # one Policy Violation per blocked call, none for flags
```

## 6. Block streamed answers where the answer itself must be scanned
```yaml
scanResponses: true
streamingResponseAction: block   # refuses stream:true / message/stream / SendStreamingMessage requests
```

## 7. Central catalogue + local additions
One catalogue for every instance, plus one local topic and one extra term. The central `weapons_war` action cannot be weakened locally.
```yaml
catalogueService: https://catalogue.example.com/governance   # HTTPS; served e.g. from Git behind auth, Exchange or an internal API
cataloguePath: /aup-catalogue.json
catalogueAuthorization: "Bearer <read-only token>"
cataloguePollSeconds: 60
catalogueStartup: closed          # refuse scanned traffic until the catalogue has loaded (default: local)
topics:                           # local additions only
  - id: internal_codename         # local-only topic
    label: Internal codename
    action: flag
    terms: ["codename zebra"]
  - id: weapons_war               # same id as the central topic: terms are added, action stays block
    label: ignored                # the central label wins
    action: log                   # weaker than central: ignored, catalogue_merge_warning
    terms: ["trebuchet"]
```
Hosting: a raw file in a private Git repository, an Exchange asset, an internal API or a governance tool all work, as long as the URL serves the JSON document over HTTPS. `docs/starter-catalogue.json` is a ready-to-host starting point. Use the same `catalogueService` in an Automated Policy to cover all instances.

## What callers receive when a request is blocked
**MCP `tools/call`** returns an HTTP 200 tool result with `isError: true`, and the same JSON-RPC id is kept:
```json
{"jsonrpc":"2.0","id":42,"result":{"isError":true,"content":[{"type":"text","text":"This request was not processed because it touches a topic excluded by the company's acceptable-use policy …"}],
 "_meta":{"ai.p4a/aup":{"reason":"AUP_TOPIC_BLOCKED","topics":["weapons_war"],"policyUrl":"…"}}}}
```
**A2A** returns a JSON-RPC error with `google.rpc.ErrorInfo`, reason `AUP_TOPIC_BLOCKED`.
**LLM** returns an OpenAI-style error, code `aup_topic_blocked`, HTTP 403 (configurable).
**REST** returns RFC 9457 `application/problem+json`.

## Evidence line (one per decision; never contains prompt text)
```json
{"event":"aup","dir":"request","proto":"mcp","method":"tools/call","decision":"block","topics":["weapons_war"],"tiers":["T1"],"exempted":[],"clientId":"h:7f3a…","catalogVersion":"2027-01-pilot","catalog":"remote:corp-2027-01-15#42+local:2027-01-pilot","scannedChars":412,"truncated":false}
```
