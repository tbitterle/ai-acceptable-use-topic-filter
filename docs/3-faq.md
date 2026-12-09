# FAQ

**Doesn't MuleSoft already cover this with the GA guardrails?**
For LLM traffic, largely yes. Azure Content Safety, Amazon Bedrock Guardrails (denied topics), Google Model Armor, F5 AI Guardrails and the Model Proxy prompt guard should be your first choice. This policy adds what they don't cover:
- MCP tool arguments and tool results
- one catalogue across LLM, A2A and MCP
- client-bound exemptions
- a no-egress deterministic floor
- agent-readable refusals

**Can it replace Rogue Agent Detection or the Kill Switch?**
No. Those detect agent *behaviour* and stop agents. This policy classifies *topics*. They work together: repeated violations raise policy violations, which can feed alerts and a Kill Switch decision.

**Isn't keyword matching too crude?**
Tier 1 is a high-precision floor:
- On the starter corpus it blocked 0 of 24 benign prompts.
- It sees through look-alike letters, accents, leetspeak, zero-width and tag characters, spacing and padding.
- Rephrased requests, encodings and languages the catalogue doesn't list need tier 2 or a GA guardrail.
- In the live test, tier 2 through a Model Proxy caught 7 of 9 rephrased requests and blocked 0 of 9 benign look-alikes.

**What does it cost in latency?**
Tier 1 adds about 1 ms per small prompt and about 50 ms per 100 KB (measured on a Managed Omni Gateway). A block is answered locally in about 85 ms without calling the upstream. Tier 2 adds one model call (about 0.8 s median on a small Gemini model) and only runs when tier 1 found nothing (`fallback`).

**Can a prompt trick tier 2 into unblocking?**
No. The user text is sent as data, the answer must be strict JSON with catalogue ids, and tier 2 can only **add** hits, never remove a tier-1 hit.

**Is this employee monitoring? (works council / GDPR)**
- Evidence lines never contain prompt, tool or answer text.
- `clientId` is the calling application, and `logClientId: hash|none` reduces it further. Hashing is pseudonymisation, not anonymisation.
- Involve the DPO and works council before enforcing. This is not legal advice.

**Are streamed answers scanned?**
- Streamed LLM and A2A answers (SSE) are not scanned in v1.0; the request is always scanned.
- MCP Streamable-HTTP answers to `tools/call`, `prompts/get` and `resources/read` are buffered and scanned.
- `streamingResponseAction: block` can force non-streamed use.

**How do I keep 50 instances on the same catalogue?**
- Apply the policy as an Omni Gateway automated policy per environment.
- `catalogVersion` is written to every evidence line, so drift shows up in one log query.
- Loading the catalogue from Exchange or a URL is on the roadmap.

**What does it not cover?**
- Traffic that doesn't pass through Omni Gateway / Model Proxy, such as direct SaaS chat use.
- The URL path and custom headers, which aren't scanned on the request side.
- Content split across separate requests.
