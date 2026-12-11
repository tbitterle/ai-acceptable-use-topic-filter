# Overview

**AI Acceptable-Use Topic Filter** applies one corporate acceptable-use catalogue to every AI asset behind Omni Gateway. Typical topics are adult/18+, weapons and war, extremism, gambling, illicit drugs and self-harm, plus any topics you add. The same catalogue governs three kinds of traffic:

- **LLM** (OpenAI chat/completions/responses, Anthropic messages, Gemini generateContent): prompts, and answers that are not streamed.
- **MCP** (Streamable HTTP): `tools/call` arguments, `prompts/get`, and **tool results**, so it also catches content that a tool pulls in.
- **A2A** (v0.3 and v1.0, JSON-RPC and the v1.0 HTTP+JSON binding): message parts, artifacts and task results.

Plain REST APIs are scanned too (JSON body and query string).

> **Community policy.** Published via p4a.ai under Apache-2.0. **Not a MuleSoft product and not supported by MuleSoft.** It is built on GA PDK 1.10 and GA Omni Gateway features. Test it in a sandbox before production.

## How it decides

1. **Tier 1, catalogue terms** (always on, runs in the gateway, nothing leaves it). Matching ignores case, accents (including precomposed letters such as `ṕ`), spacing, leetspeak, zero-width characters and look-alike letters, and works on whole words. `waffe*` matches a prefix and `*gewehr*` a substring (for compound words). `exceptTerms` cancel a hit, e.g. "drug discovery".
2. **Tier 2, your own classifier** (optional). One zero-shot call to an OpenAI-compatible endpoint you choose, typically a Model Proxy route to an approved model (e.g. European-hosted). It can only **add** hits and can never unblock a tier-1 hit. If it fails, you choose fail-open (flag) or fail-closed (refuse).
3. Each topic has an action:
   - `block`: the gateway answers with a refusal in the caller's own protocol, and the upstream is never called.
   - `flag`: the call is forwarded with an `x-aup-flag` header.
   - `log`: the decision is only logged.

Refusals are protocol-native: an MCP tool result with `isError: true`, an A2A JSON-RPC error with `ErrorInfo` reason `AUP_TOPIC_BLOCKED`, an OpenAI-style error for LLM calls, and `application/problem+json` for REST. Every decision writes one evidence log line, which never contains prompt, tool or answer text. A Policy Violation is raised **only for blocks** (see the FAQ).

## Positioning

The policy sits next to the GA MuleSoft guardrails and does not replace them:
- Regex Prompt Guard and the Model Proxy prompt guard cover LLM prompts only.
- Azure Content Safety, Bedrock Guardrails, Model Armor, F5 and CrowdStrike AIDR give semantic moderation for LLM traffic.
- The A2A v1 Azure / Bedrock guardrails give the same for A2A v1.0.

This policy adds three things:
- One catalogue that also covers **MCP tool arguments and results** and A2A v0.3.
- **Time-boxed exemptions** per authenticated client.
- A deterministic tier that makes **no outbound calls**.

The **FAQ & See Also** tab has the full comparison.

## Key caveat

Only traffic that passes through Omni Gateway or Model Proxy is covered. Two kinds of answer are forwarded unscanned in v1.0: streamed LLM and A2A answers (SSE), and binary or multipart uploads on plain REST APIs. You choose what happens to them with `streamingResponseAction` and `unscannableAction`. Requests are always scanned.

## Central catalogue (v1.1)

Optionally, one catalogue can be served from a single place (`catalogueService`, polled in the background) and merged with local additions that can only add or tighten, never weaken it. Safeguards: HTTPS, authorization header, never-empty guard, anti-rollback, size caps, last good kept, loud log lines. See the Configuration tab.

## Empty configuration

`topics` is required unless a central catalogue is configured. With the starter catalogue (`docs/starter-catalogue.yaml`) and every other field left at its default, you get tier 1 only, request and response scanning, topic-level refusals, and a Policy Violation on blocks. No classifier is called.
