# FAQ & See Also

**Doesn't MuleSoft already cover this with the GA guardrails?**
For LLM traffic, largely yes, and those should be your first choice:
- Regex Prompt Guard
- Azure Content Safety
- Bedrock Guardrails
- Google Model Armor
- F5 and CrowdStrike AIDR guardrails
- the Model Proxy prompt guard

For A2A v1.0 there are the A2A v1 Azure and Bedrock guardrails. This policy adds what they don't cover:
- topic filtering on **MCP** tool arguments and tool results
- A2A v0.3
- **one** versioned catalogue across LLM, A2A, MCP and REST
- time-boxed exemptions per authenticated client
- a deterministic tier with no outbound call
- refusals in the caller's own protocol

It can also run in front of a GA guardrail (`normalizeVendorRefusals`), so that guardrail's bare 400/403 on MCP/A2A becomes a protocol-native refusal.

**How is it different from Regex Prompt Guard?**
Regex Prompt Guard blocks LLM requests (OpenAI / Anthropic formats) that match deny-list regexes; responses pass unchanged. This policy differs in three ways:
- It uses a topic catalogue rather than regexes, with accent, leetspeak, look-alike and compound-word handling.
- It covers MCP, A2A and REST, and scans responses and tool results.
- It adds flag/log actions, exemptions and an optional classifier.

Use Regex Prompt Guard for prompt-injection and jailbreak patterns, and this policy for acceptable-use topics.

**How many Policy Violations will it create?**
- One per **blocked** call, and none for forwarded calls (clean, flagged, logged or exempted).
- At tens of thousands of AI calls a day, the volume follows your block rate, not your traffic.
- Measured live: 2 blocks and 5 flags on one API raised exactly 2 violations in Anypoint Monitoring.
- `emitViolation: false` turns them off and keeps the evidence lines.

**Does it buffer every request body?**
No. `content-type` and `content-length` are checked first. Binary and multipart uploads on plain HTTP APIs are not buffered; they get `unscannableAction` (default: forward with `x-aup-flag: aup_unscannable`). MCP, A2A and LLM calls are always buffered and scanned, even when sent as `application/octet-stream`, so a content-type trick cannot bypass the filter.

**Do I have to set the protocol for A2A?**
No. `protocol: auto` detects A2A v0.3 and v1.0 by header, by card or `message:send` path, or by JSON-RPC method (`message/send`, `tasks/*`, `SendMessage`, `GetTask` …). This was tested against A2A v0.3 and v1.0 agents. See the **Configuration** tab for the full method list.

**Where do exemptions get the caller's identity from?**
Only from the authenticated client (the PDK Authentication object), set by Client ID Enforcement or JWT validation placed **before** this policy. Raw headers never exempt. An expired exemption is ignored, and an exemption for one topic does not open the others. All three cases were tested live.

**How does the classifier authenticate, and is the token cached?**
- It uses the client id/secret or bearer token you configure (sensitive fields, masked in API Manager), ideally for a client app whose only contract is the classifier route on Model Proxy.
- The policy does not fetch, cache or refresh tokens, so rotate them by updating the configuration.
- Details are in **Configuration → External calls**.

**What gateway version do I need, and what about several replicas?**
- Omni / Flex Gateway 1.12.1 or later (PDK 1.10).
- The policy keeps no shared state: every replica compiles the same catalogue from the configuration, and decisions depend only on the current call.

**Isn't keyword matching too crude?**
Tier 1 is a high-precision floor. It blocked 0 of 24 benign prompts on the starter corpus, and it sees through:
- accents (including precomposed letters)
- leetspeak
- look-alike letters
- zero-width and tag characters
- padding

Rephrased requests and encodings need tier 2 or a GA guardrail. In the test runs:
- Tier 2 through a Model Proxy caught 7 of 9 rephrased requests and blocked 0 of 9 benign look-alikes.
- The 2026-12-10 smoke run caught 1 of 2 rephrased requests and passed 2 of 2 benign ones; it missed a German compound word ("Rohrbombe").

**Tier 2 (classifier) is best-effort; put must-block terms in the tier-1 catalogue.** A model can miss a term in any language. Tier 1 matches deterministically, so every term your acceptable-use rules say must always be blocked belongs in `topics[].terms`. Since 1.0.2 the starter catalogue includes the missed compound ("*rohrbombe*") and equivalents in several European languages, for example "nagelbombe*", "bombe artisanale*", "engin explosif*", "ordigno esplosivo" and "bomba casera".

**What does it cost in latency?**
- Tier 1 adds about 1 ms per small prompt and about 50 ms per 100 KB.
- A block is answered locally in about 0.1 s without calling the upstream.
- Tier 2 adds one model call (1.1–1.7 s through Model Proxy in our tests) and, in `fallback`, only runs when tier 1 found nothing.

**Is this employee monitoring? (works council / GDPR)**
- Evidence lines never contain prompt, tool or answer text.
- `clientId` is the calling application, and `logClientId: hash|none` reduces it further. Hashing is pseudonymisation, not anonymisation.
- Involve the DPO and works council before enforcing. This is not legal advice.

**What is not covered, and what is not yet tested?**
- Traffic that bypasses Omni Gateway / Model Proxy, such as direct SaaS chat use.
- Streamed LLM and A2A answers (SSE). Requests are always scanned, and `streamingResponseAction: block` can force non-streamed use.
- The URL path and custom headers.
- Content split across separate requests.
- **Test gaps:** all live tests used mock upstreams (A2D) and one real Model Proxy route as the classifier. No production LLM, MCP server or A2A agent was used, and Anthropic and Gemini request shapes were covered by unit tests only.

**How does the central catalogue merge with local topics?**
A local entry can only add or tighten. Same `id`: terms are unioned, the stricter action wins (`block` > `flag` > `log`), the wider scope wins, label and description come from the central catalogue. Local `exceptTerms` on a central topic are ignored (they would weaken a central block) and logged as `catalogue_merge_warning`; central `exceptTerms` are kept. Topics that exist only centrally or only locally are used as they are.

**What protects against a bad or hostile catalogue?**
HTTPS plus your `catalogueAuthorization`, a never-empty guard (`catalogueMinTopics`), anti-rollback on `sequence`, caps (1 MB, 200 topics, 5,000 terms, 200 characters per term), strict validation (unknown `action` or `scope` values reject the whole document), a 5 s timeout and a hash check so an unchanged document costs nothing. Every rejection keeps the last good catalogue and logs `catalogue_rejected` with the reason. If the service is down for longer than `catalogueMaxStaleSeconds`, `catalogue_stale` is logged and the last good catalogue is still enforced.

**What happens before the first load, and after a restart?**
`catalogueStartup: local` (default) enforces the local `topics` and marks requests with `x-aup-flag: aup_catalogue_pending`; `closed` refuses requests that would be scanned until the catalogue has loaded (requests without body or query are not scanned and pass). There is no persisted copy: a restart starts empty again, and a policy reload resets the state.

**Several replicas?**
No shared state. Each gateway worker polls on its own and keeps its own in-memory catalogue, so workers and replicas can differ for at most one poll interval after a change (in our managed test one worker answered with `aup_catalogue_pending` a few seconds longer than the others). The anti-rollback counter is per worker and is lost on restart. Many instances polling every 5 s can hit rate limits of a shared catalogue host (we saw HTTP 429 from the test mock); the default 60 s is a sensible production value.

**Where can I host the catalogue?**
Anywhere that serves the JSON over HTTPS with a header-based credential: a raw file in Git (GitHub, GitLab, Bitbucket, behind a read-only token), an Exchange asset or file URL, an internal API, or a governance tool. One catalogue then serves LLM, MCP, A2A and REST instances across all gateways; apply the same `catalogueService` with an Automated Policy. Git and Exchange hosting were **not** tested against the real services: all catalogue tests used an A2D REST mock.

**Is the policy fail-open or fail-closed when a configuration value is wrong?**
It keeps running with the documented fallback and says so loudly: `config_invalid` at start-up and `x-p4a-config-error` on responses. Values the gateway schema itself rejects (a wrong enum, a number out of range) stop the configuration from being applied by the gateway, and in our Local Mode test that API then ran **without** the policy; fix such errors at the form.

**Log Search and audit.**
Log Search is a convenient view. On config reloads, forwarding on managed Omni Gateway stopped twice in our tests and resumed after Apply changes. For audit, use Telemetry Exporter or a SIEM; Policy Violations in Monitoring stayed reliable. We could not check Log Search for the catalogue lines by API; the lines were verified in Local Mode gateway logs, and Policy Violations were seen in Monitoring.

## See Also

**Specifications**
- [Model Context Protocol specification (2025-06-18)](https://modelcontextprotocol.io/specification/2025-06-18)
- [A2A protocol specification](https://a2a-protocol.org/latest/specification/)

**MuleSoft Omni Gateway built-in policies**
- [MCP Support](https://docs.mulesoft.com/gateway/latest/policies-included-mcp-support): place it first on MCP instances; this policy runs after it.
- [Client ID Enforcement](https://docs.mulesoft.com/gateway/latest/policies-included-client-id-enforcement): place it before this policy to provide the identity that exemptions use.
- [Regex Prompt Guard](https://docs.mulesoft.com/gateway/latest/policies-included-regex-prompt-guard): LLM prompt deny-list for injection and jailbreak patterns.
- [Azure Content Safety](https://docs.mulesoft.com/gateway/latest/policies-included-azure-content-safety), [Bedrock Guardrails](https://docs.mulesoft.com/gateway/latest/policies-included-bedrock-guardrails), [Google Model Armor](https://docs.mulesoft.com/gateway/latest/policies-included-google-model-armor-guardrails), [F5 Guardrails](https://docs.mulesoft.com/gateway/latest/policies-included-f5-guardrails), [CrowdStrike AIDR Guardrails](https://docs.mulesoft.com/gateway/latest/policies-included-crowdstrike-aidr-guardrails): semantic LLM moderation; this policy can normalise their refusals on MCP/A2A.
- [A2A v1 Azure Content Guardrails](https://docs.mulesoft.com/gateway/latest/policies-included-a2a-v1-azure-guardrails), [A2A v1 Bedrock Guardrails](https://docs.mulesoft.com/gateway/latest/policies-included-a2a-v1-bedrock-guardrails): vendor moderation for A2A v1.0.
- [MCP PII Detector](https://docs.mulesoft.com/gateway/latest/policies-included-mcp-pii-detector): PII on MCP traffic, complementary to topic filtering.
- [Rate Limiting](https://docs.mulesoft.com/gateway/latest/policies-included-rate-limiting), [Spike Control](https://docs.mulesoft.com/gateway/latest/policies-included-spike-control): pair with `refusalDetail: generic` against probing.
- [All included policies](https://docs.mulesoft.com/gateway/latest/policies-included-directory)

**Related P4A policies** (published in the P4A catalog, checked 2026-12-11)
- [PII Shield using Presidio](https://www.p4a.ai/p/pii-shield-using-presidio): detects and redacts personal data in flight; complementary, because this policy filters topics, not data.
- [A2A PII Guard Policy](https://www.p4a.ai/p/a2a-pii-guard-policy): PII actions on A2A JSON-RPC traffic.
- [Secret & Credential Leakage Blocker](https://www.p4a.ai/p/secret-credential-leakage-blocker): blocks API keys and tokens in REST, MCP, A2A and LLM traffic; pair it with this policy for content plus credential hygiene.
- [AI Asset Sunset](https://www.p4a.ai/p/ai-asset-sunset): same AI-governance family; retires agents, MCP servers and LLM routes on a published schedule.

Other companions are linked here once they are approved and published.

**Framework**
- [Flex Gateway Policy Development Kit (PDK)](https://docs.mulesoft.com/pdk/latest/policies-pdk-overview)
