# Test report: AI Acceptable-Use Topic Filter 1.1.0 (central catalogue, 2026-12-11)

Scope: F10 central catalogue in **merge** mode, loud configuration errors (X3/X4), lint (T10). F9 (LLM Proxy) is split out and not part of this release. Gateway: Flex / Omni 1.14.4 (Local Mode) and managed Omni Gateway `altura-omnigw-a2a`. Toolchain: Rust 1.89.0, PDK 1.10.

## Result summary

| Layer | Result |
|---|---|
| Unit + lifecycle (`cargo test --lib`) | **111 / 111 PASS** (69 from 1.0.2, 29 pure catalogue tests in `central.rs`, 13 lifecycle tests in `central_tests.rs` with simulated ticks and a mocked catalogue upstream) |
| Mutation checks | **27 / 27 mutations KILLED** (`playground/mutation_check.py`, results `playground/mutation-result.json`); first run had 2 survivors (transport error path, pending flag on bodyless requests), fixed with 2 new tests, re-run 27/27 |
| `cargo fmt --check` | clean |
| `cargo clippy --all-targets` | 0 warnings |
| Local Docker (Flex 1.14.4 Local Mode, A2D catalogue mock + A2D LLM REST upstream) | **39 / 39 PASS** (`playground/live-test/catalogue_suite.py`, `gen_local_catalogue_config.py`) |
| Managed smoke | **PASS** (v1 to v2, one bad catalogue, one merge case, Policy Violations seen; Log Search not checkable by API, see gaps) |

## Rules, safeguards and log lines, with the test that proves each

Every row has a unit test and a mutation (the mutation makes at least that test fail).

| Item | Unit tests | Live |
|---|---|---|
| Merge: only-remote / only-local included as is | m01 | LC05, local B12 |
| Merge: terms unioned (no duplicates) | m02 | B11 |
| Merge: stricter action wins; weaker local kept out + warning | m03, m04, l05 | B13 |
| Merge: label / description from central | m05 | |
| Merge: local `exceptTerms` on central topic ignored + warning; central `exceptTerms` kept | m06, m07, m08 | B14, B15 |
| Merge: scope can only widen | m09 | |
| Never-empty guard | s02 | X-empty |
| Malformed / invalid topics | s03, s04 | X-malformed |
| Size and complexity caps (bytes, topics, terms, term length) | s05, s10 | X-huge (term length live; the other caps unit only) |
| Anti-rollback | s06 | X-rollback |
| Unchanged document silent | s07 | |
| HTTP 401/503/timeout rejected, last good kept | s08, s11, s12, lc04 | X-401, X-503, X-slow (reported as http_504) |
| Rejection log dedupe | s09 | |
| `catalogue_loaded` (added/removed ids) | l01 | L03, Z02 |
| `catalogue_rejected` | l02 | all X cases |
| `catalogue_stale` | l03, l04, lc09 | X-stale |
| `catalogue_merge_warning` | l05 | B13, B14 |
| Evidence `catalog` label | l06, lc08 | B19 |
| HTTPS required (loopback exception) | c01, lc07 | B16 |
| Path join (service path + cataloguePath), authorization header sent, never logged | c02, lc06 | |
| Startup `local` (local topics + `aup_catalogue_pending`) | lc02 | B06, B07 |
| Startup `closed` | lc03 | B08, B09 |
| Atomic swap on load | lc01 | L01, L02 |
| `topics` optional only with a service | lc10 | |
| X3: `classifierProtocols: []` is the default | lc11 | |
| X4: `config_invalid` + `x-p4a-config-error`, no value logged, fallback keeps enforcing | lc07, lc12, lc13 | B16, B17, B18 |

## Tommaso checklist (T1-T10) for 1.1.0

| # | Result | Evidence |
|---|---|---|
| T1 Violation volume | PASS | Policy Violation only on block (`violation_wanted`, unit r1; the `closed` startup refusal is an enforcement event). Managed: 17 violations on the smoke instance for the blocked calls only. Documented (Configuration, FAQ). |
| T2 No needless body buffering | PASS | Unchanged path, unit r2 / r2b green. No new buffering: the catalogue poll is a bodyless GET in a background task. |
| T3 A2A auto-detection v0.3 and v1.0 | PASS (unit) | Detection code untouched; unit tests green. The A2D agent-mock matrix was **not re-run** for 1.1.0 (last live run: 1.0.2, 2026-12-11); this release adds no protocol logic. |
| T4 See Also lists only published entries | PASS | Unchanged from 1.0.2 (checked 2026-12-11); no new links. |
| T5 Tag, not SHA | PASS after push | `Cargo.toml` 1.1.0, `exchange.json` 1.1.0, definition and implementation published as 1.1.0, `source_ref` defaults to `v1.1.0` in `build-policy-args.py` and `submit-policy.sh`. |
| T6 Position against existing catalog | PASS | Overview + FAQ + README unchanged on positioning; central catalogue vs vendor stores in README table. |
| T7 External calls documented | PASS | Configuration > Runtime floor: catalogue GET (what is sent, credential, no token refresh, 5 s timeout, least privilege). |
| T8 Runtime floor and state | PASS | Floor 1.12.1; state per gateway worker, in memory, multi-replica behaviour in Configuration and FAQ. |
| T9 Four doc tabs filled | PASS | overview / configuration / examples / faq updated (central catalogue section, example 7, FAQ entries); `policy-args.json` builds once this report exists (description 4.9 k chars). Gap stated in FAQ: Git/Exchange hosting untested. |
| T10 Lint-clean | PASS | fmt clean, clippy 0 warnings. |

## A2D assets

| Asset | ID | Status |
|---|---|---|
| **AI Acceptable-Use Topic Filter Test Catalogue** (REST, base `/`) | `0415cc36-b2ea-447a-b8d9-5a1d202a1cc5` | **kept** (draft). Base URL `https://www.a2d-ai.com/api/platform/0415cc36-b2ea-447a-b8d9-5a1d202a1cc5/api` + `/v1 /v2 /live /empty /rollback /malformed /huge /slow /401 /503`. `/live` scenario `7a9e29f9-69ff-4ebc-a843-a938934ee055` is edited during tests and currently serves a 503 (reset before reuse). |
| AI Acceptable-Use Topic Filter Test LLM REST (upstream) | `a6278262-9d43-4d53-8f05-5c2ecd7ee740` | existing, kept, reused |
| Exchange: definition + implementation 1.1.0 | `ai-acceptable-use-topic-filter`, `ai-acceptable-use-topic-filter-flex` | kept (needed by the UX instance and the submission) |
| Managed smoke instance `altura-ai-acceptable-use-topic-filter-f10-test` (21360594) and its Exchange asset | | **deleted** (instance + hard delete) |
| UX instance 21355824 | | **kept**, updated to 1.1.0 with `catalogueService` = A2D `/v1`, `cataloguePath` `/v1`, one local flag topic (`internal_codename`); 403 on a bomb prompt, 200 on the local flag topic |
| Local Docker bench | | stopped |

A2D quality gate: no errors. Three warning rules remain on every endpoint (response schema, response example, tags): the A2D MCP tools offer no field for them (`update_rest_endpoint` accepts only path, summary, description, method, scenarios).

## Managed smoke (altura-omnigw-a2a, policy 1.1.0)

| Step | Result |
|---|---|
| Catalogue `/v1`, no local topics | PASS: bomb prompt 403 `weapons_war`, falcon prompt 200 (no local topics, so the central catalogue was in force) |
| Switch `cataloguePath` to `/v2` (topics untouched) | PASS: falcon prompt 403 `project_falcon` |
| Valid `/live`, then the mock switched to HTTP 503 | PASS: 8 / 8 probes still 403 after the outage (last good kept). The first probe after a reload was `200` with `x-aup-flag: aup_catalogue_pending` (startup `local`) |
| Merge: local `trebuchet` + local-only topic, weaker local action, local `exceptTerms` | PASS: trebuchet 403, bomb 403, codename 403, "gewehr reinigung" 403 (central `*gewehr*`, local exception ignored), clean 200 |
| Policy Violations (Monitoring, `fetch_monitoring_drill_down`) | 17 on the smoke instance, 0 for unrelated calls |
| Log Search | **not checked**: no API; see gaps |

## Findings and gaps

- **State is per gateway worker, not per replica.** Local Mode logged each `catalogue_stale` three times (three workers). Workers load at slightly different times; on managed one probe was still `aup_catalogue_pending` while others already blocked. Documented in Configuration and FAQ.
- **A2D rate limit (HTTP 429)** hit the catalogue polling when six Local Mode instances polled every 5 s plus the managed instance (30+ `http_429` rejections, last good kept). A shared mock host is a test artefact; production default is 60 s.
- **Timeout surfaces as `http_504`**, not as a transport error, in the gateway's HTTP client (Envoy upstream timeout). Reason string in the log is `http_504`.
- **Schema-invalid configuration:** Local Mode rejects a wrong enum at the gateway ("is not an allowed value") and then runs the API **without the policy**. The new loud errors cover values the schema cannot catch (dates, http URL). Documented in the FAQ.
- **Caps:** the 1 MB, 200-topic and 5,000-term caps are proven by unit tests only (a 1 MB A2D scenario was not worth the cost); the A2D `/huge` endpoint proves the term-length cap.
- **Git / Exchange hosting of the catalogue** was not tested against those services (A2D REST mock only).
- **Log Search** for the catalogue lines was not checked by API (UI only). Lines were verified in the Local Mode container logs; Policy Violations were verified in Monitoring.
- **1.0 live suites** (MCP / A2A / LLM matrix, tier 2, exemptions) were not re-run on 1.1.0; v1.0 behaviour without `catalogueService` is covered by the 69 inherited unit tests plus the config-error and flag tests. Run `playground/live-test/suite.py` before the P4A submission if the full matrix is wanted.
- A2D v2 (`/v2`) is a compact catalogue (4 topics), not a strict superset of `/v1`.
- F9 (LLM Proxy) is not part of this release.
