# AI Acceptable-Use Topic Filter 1.1.1: release test gate (2026-12-21)

Commit tested: `be3d83b` (branch `hardening-2026-12-14`, 1.1.1; behaviour identical to 1.1.0, only error text redaction changed). Upstreams: A2D mocks only (MCP, A2A v0.3, A2A v1.0, REST-shaped LLM, REST, central catalogue). Policy `classifierTimeoutMs` 3000. Gateway: managed Omni `altura-omnigw-a2a` and Flex Gateway 1.14.4 Local Mode (compose project `altura-aup-a2d-local`).

## Summary

| Layer | Pass / Total | Notes |
|---|---|---|
| Unit (`cargo test`) | 112 / 112 | fmt clean, clippy 0 warnings |
| Mutation: parse-error redaction | killed | leak of serde Display text fails the canary test |
| Mutation: generated-init redaction | killed | sed step removed: raw dump returns; sed neutered but guard kept: build fails with ERROR; restored: build OK, 0 raw dumps |
| Managed A2D suite | 63 / 63 graded | positive 14/14, negative 12/12, response 5/5, hack 27/27, review T1-T3 5/5; 5 limit cases documented (same as 12-14) |
| Managed central catalogue | 10 / 10 | merge, exceptTerms, closed startup + 401, config-error header, local topic still enforced |
| Managed baseline diffs | 5 / 5 | agent cards v0.3 and v1.0, MCP tools/list, REST clean: ungoverned == governed byte for byte; blocked REST call: upstream sees `UPSTREAM_SAW_BLOCKED_TOPIC` ungoverned, gateway answers 403 governed |
| Local Docker suite | 63 / 63 graded | same suite, same 5 limit cases |
| Local central catalogue | 26 / 26 | base 19, live-b 3, bad:503 2, recover 2 |
| Live negative (canary) | see below | no policy-side leak; log search not API-readable |

No failures. Policy 1.1.1 was verified on the managed gateway (applied version 1.1.1 / implementation 1.1.1; MCP Support resolved by the platform: requested 1.1.3, implementation 1.1.2).

## Mutation checks

1. `config_parse_error` changed to append the serde `{e}` text: `config_parse_error_never_echoes_config_values` FAILS ("secret leaked into error text ... invalid type: string "CANARY-SECRET-7f3a"..."). Restored: passes.
2. Makefile without the `redact-generated-init.sed` step and its two guards: generated `init` again contains `Failed to parse configuration '{}'` and `String::from_utf8_lossy(abi.get_configuration())` (build still succeeds, so the guard is what protects the release). Only the sed step neutered, guards kept: `ERROR: generated init still dumps the raw configuration`, `make: *** [build-asset-files] Error 1`. Restored Makefile: BUILD OK, 0 occurrences of the raw dump, generated init reads "Failed to parse configuration (value withheld). Cause: {:?} at line {} column {}".
3. Limit: the canary unit test covers the helper, not the call site in `configure()`; a change that bypasses the helper there would not be caught by that test.

## Live negative: invalid config + canary `catalogueAuthorization`

Canary `CANARY-SECRET-7f3a9c21`.
- Managed, wrong-type value (`cataloguePollSeconds`/`classifierTimeoutMs` set to the canary string) with canary `catalogueAuthorization`: API Manager rejects the apply with HTTP 400 `PolicyValidationError` ("must be integer", instance path only). The canary is not in the response body. The policy parse path is therefore not reachable on managed through a schema-invalid value.
- Managed, schema-valid but semantically invalid (plain `http` catalogue URL, exemption `until: "next tuesday"`) plus canary `catalogueAuthorization`: policy starts, `x-p4a-config-error: exemptions,catalogueService`, the canary is in no response header or body; local topic still enforced.
- Local Mode (Flex 1.14.4): `cataloguePollSeconds` = canary: the gateway AGENT (not the policy) rejects the binding and logs `strconv.Atoi: parsing "CANARY-SECRET-7f3a9c21"` in its own error line (2 lines). That is platform behaviour in Local Mode and outside the policy; policy `wasm log` lines contain no canary (0 of them). Semantically invalid config (`until` = canary) logs `config_invalid` by field only, header `x-p4a-config-error: exemptions`.
- Not proven: Anypoint Log Search for the managed canary (no API for it; UI/CSV export only). To check by hand: search `CANARY-SECRET-7f3a9c21` around 09:35-09:38 UTC on 2026-12-21 (instance `...-test-canary`, deleted since).

## A2D limitations and notes

- LLM upstream is the A2D REST mock in OpenAI shape (A2D LLM mocks send Content-Type twice; managed returns 500).
- A2D answers chunked, so response-side scans are exercised on chunked bodies.
- Shared-tenant 429: the central catalogue bench with 6 instances polling every 5 s hit `http_429`; one first-call B03 failed transiently and passed on rerun (clean run 19/19).
- The shared catalogue mock `/live` scenario was left on HTTP 503 by an earlier run; it was reset to `live-a` for the bench, edited through live-b, 503 and live-c, and is now left on `live-c` (valid, sequence 12).
- `gen_local_config.py` policyRef updated to `ai-acceptable-use-topic-filter-flex-v1-1` (was v1-0); `a2d-test/setup.py` default fixed to 1.1.1, MCP Support version resolved from Exchange, UX instance excluded from every loop.
- Tier 2 classifier and exemption suites were not part of this gate (unchanged code paths, not re-run).
- Anypoint Monitoring violation volume was not re-measured (`/analytics` events endpoint answers 404 for this org); T1 evidence is from the 12-10/12-11 runs.

## T1-T10

| # | Result | Evidence |
|---|---|---|
| T1 | PASS | `emitViolation` on blocks only, documented in Configuration + FAQ; case T1a (flag forwarded, no refusal). Live violation count from 12-11 run, not re-measured. |
| T2 | PASS | T2a/T2b: binary upload forwarded unbuffered with `aup_unscannable`; octet-stream LLM prompt still scanned. |
| T3 | PASS | T3a/T3b: A2A v0.3 and v1.0 detected in auto mode without version header, managed and local. |
| T4 | PASS, with a caveat | See Also lists only entries marked published when checked 2026-12-11; P4A tools are not loaded in this session, so not re-verified today. Recheck before submit. |
| T5 | OPEN | Cargo.toml and exchange.json say 1.1.1; tag `v1.1.1` does not exist yet (no tags in this gate). |
| T6 | PASS | FAQ names the GA guardrails and says what this policy adds. |
| T7 | PASS | Configuration documents the catalogue call, `catalogueAuthorization` handling, timeout, least privilege. |
| T8 | PASS | Runtime floor 1.12.1 (PDK 1.10) and per-worker state documented. |
| T9 | PASS | Four tabs present (0-overview, 1-configuration, 2-examples, 3-faq); `p4a-document-policy` shape check: keys/order fixed, no custom tabs, FAQ & See Also last. Doc tab writes to p4a not done. |
| T10 | PASS | `cargo fmt --check` clean, `cargo clippy --all-targets` 0 warnings. |

`p4a-verify-requirements`: name/description/URL/category rules not re-submitted (no submission in this gate). Repo shape (unified/split, pdk 1.10 >= 1.8) unchanged. Open before submit: tag `v1.1.1`, `source_ref` pinned to the tag, approved `deliversIdeaId`.

## Teardown

Removed: API instances (managed) test-server, test-agent-v03, test-agent-v10, test-llm, test-api, test-cat-merge, test-cat-closed, test-cat-err, test-canary; Exchange test assets `altura-ai-acceptable-use-topic-filter-test-{server,agent-v03,agent-v10,llm,api}` 1.0.0 (hard-deleted); Docker project `altura-aup-a2d-local` (down). Kept: `altura-ai-acceptable-use-topic-filter-ux` (21355824, policies verified unchanged against the pre-run snapshot), A2D mocks, policy assets 1.1.1 in Exchange.
Snapshot: `snapshots/pre-deploy-20261221-102632-x8/`.
