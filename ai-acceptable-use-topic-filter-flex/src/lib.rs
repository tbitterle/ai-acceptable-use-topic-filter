// Copyright 2026 The ai-acceptable-use-topic-filter authors. Licensed under Apache-2.0.
// Community policy published via p4a.ai. NOT a MuleSoft product, NOT supported by MuleSoft.
//! # AI Acceptable-Use Topic Filter
//!
//! One corporate topic catalogue enforced on LLM, A2A and MCP traffic at Omni Gateway.
//!
//! | tier | what                                                    | egress            |
//! |------|---------------------------------------------------------|-------------------|
//! | T1   | normalised term/phrase matching (multilingual, compounds) | none            |
//! | T2   | optional zero-shot classifier via the customer's Model Proxy route | customer-approved model |
//! | BYO  | optional: normalise rejections of an OOTB guardrail placed after this policy | vendor (existing) |
//!
//! Per topic: block / flag / log, request/response scope. Exemptions only from the PDK
//! `Authentication` object (place AFTER Client ID Enforcement / JWT). Refusals are
//! protocol-native and never echo user content. One evidence line per decision, no bodies.

mod catalog;
mod classifier;
mod extract;
mod generated;
mod refusal;
mod settings;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod corpus_tests;

use std::rc::Rc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use pdk::authentication::{Authentication, AuthenticationHandler};
use pdk::hl::timer::{Clock, Timer};
use pdk::hl::*;
use pdk::logger;
use pdk::policy_violation::PolicyViolations;
use serde_json::{json, Value};

use crate::catalog::{scan, tokens, Action, Dir, Hit};
use crate::classifier::Verdict;
use crate::extract::{Proto, ReqInfo, Sink};
use crate::generated::config::Config;
use crate::settings::{ClassifierMode, Settings};

pub const FLAG_HEADER: &str = "x-aup-flag";
const SCAN_HEADER: &str = "x-aup-response-scan";

/// Synthetic reasons that are not catalogue topics.
const CHECK_UNAVAILABLE: &str = "aup_check_unavailable";
const UNSCANNABLE: &str = "aup_unscannable";
const STREAM_BLOCKED: &str = "aup_streaming_not_permitted";
const VENDOR: &str = "vendor_guardrail";

#[derive(Clone, Default)]
pub struct Ctx {
    proto: Option<Proto>,
    rpc_method: Option<String>,
    rpc_id: Option<Value>,
    client_id: Option<String>,
    flags: Vec<String>,
    scan_response: bool,
    streamed: bool,
}

fn now_of(timer: &Timer) -> DateTime<Utc> {
    timer.now().into()
}

fn client_of(auth: &Authentication) -> (Option<String>, Option<String>) {
    match auth.authentication() {
        Some(a) => (a.client_id, a.client_name.or(a.principal)),
        None => (None, None),
    }
}

struct Evidence<'a> {
    dir: Dir,
    proto: Proto,
    method: &'a str,
    decision: &'a str,
    hits: &'a [Hit],
    exempted: &'a [String],
    synthetic: &'a [&'a str],
    client_id: Option<&'a str>,
    scanned: usize,
    truncated: bool,
}

/// One structured line per decision. Topic ids, tiers and (optionally) the catalogue term —
/// never prompt, tool or answer text.
fn evidence(s: &Settings, e: Evidence) {
    let topics: Vec<&str> = e.hits.iter().map(|h| s.topics[h.topic].id.as_str()).chain(e.synthetic.iter().copied()).collect();
    let tiers: Vec<&str> = e.hits.iter().map(|h| h.tier).collect();
    let mut line = json!({
        "event": "aup",
        "dir": e.dir.as_str(),
        "proto": e.proto.as_str(),
        "method": e.method.chars().take(64).collect::<String>(),
        "decision": e.decision,
        "topics": topics,
        "tiers": tiers,
        "exempted": e.exempted,
        "clientId": s.log_identity(e.client_id),
        "catalogVersion": s.catalog_version,
        "scannedChars": e.scanned,
        "truncated": e.truncated,
    });
    if s.log_matched_term {
        line["terms"] = json!(e.hits.iter().map(|h| h.evidence.as_str()).collect::<Vec<_>>());
    }
    if e.decision == "block" {
        logger::warn!("[aup-topic-filter] {line}");
    } else {
        logger::info!("[aup-topic-filter] {line}");
    }
}

/// Tommaso review T1 (Sunset #1): a Policy Violation is a real enforcement event only.
/// `flag` / `log` decisions never emit one (a busy asset would otherwise flood Policy
/// Violation alerts and mask other policies); they stay visible in `x-aup-flag` + evidence.
pub(crate) fn violation_wanted(emit: bool, decision: &str) -> bool {
    emit && decision == "block"
}

fn violation(s: &Settings, pv: &PolicyViolations, client: &(Option<String>, Option<String>)) {
    if !violation_wanted(s.emit_violation, "block") || pv.policy_violation().is_some() {
        return;
    }
    match client {
        (Some(id), name) => pv.generate_policy_violation_for_client_app(name.clone().unwrap_or_default(), id.clone()),
        _ => pv.generate_policy_violation(),
    }
}

fn labels(s: &Settings, hits: &[Hit], synthetic: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut ids: Vec<String> = hits.iter().map(|h| s.topics[h.topic].id.clone()).collect();
    let mut labs: Vec<String> = hits.iter().map(|h| s.topics[h.topic].label.clone()).collect();
    for syn in synthetic {
        ids.push(syn.to_string());
        labs.push(
            match *syn {
                CHECK_UNAVAILABLE => "content check unavailable",
                UNSCANNABLE => "content could not be checked",
                STREAM_BLOCKED => "streamed answers are not permitted here",
                VENDOR => "security guardrail",
                other => other,
            }
            .to_string(),
        );
    }
    (ids, labs)
}

fn refusal_reply(s: &Settings, proto: Proto, req: Option<&Value>, method: Option<&str>, hits: &[Hit], synthetic: &[&str]) -> refusal::Reply {
    let (ids, labs) = if s.generic_refusal {
        // Anti-oracle: do not reveal which topic (or which tier) fired.
        (vec!["aup_restricted".to_string()], vec!["a restricted topic".to_string()])
    } else {
        labels(s, hits, synthetic)
    };
    let msg = refusal::render(&s.refusal_message, &labs);
    refusal::build(proto, req, method, &refusal::Refusal { message: &msg, topic_ids: &ids, policy_url: &s.policy_url, llm_status: s.llm_status })
}

/// Request-side refusal (answered locally, upstream not called).
fn to_response(mut r: refusal::Reply) -> Response {
    r.headers.push(("x-aup-direction".into(), "request".into()));
    Response::new(r.status).with_headers(r.headers).with_body(r.body)
}

/// Remove exempted hits; returns the exempted topic ids for the evidence line.
fn apply_exemptions(s: &Settings, hits: &mut Vec<Hit>, client: Option<&str>, now: DateTime<Utc>) -> Vec<String> {
    let mut exempted = Vec::new();
    hits.retain(|h| {
        let id = &s.topics[h.topic].id;
        if s.exempt(client, id, now) {
            exempted.push(id.clone());
            false
        } else {
            true
        }
    });
    exempted
}

fn worst(s: &Settings, hits: &[Hit]) -> Option<Action> {
    hits.iter().map(|h| s.topics[h.topic].action).max_by_key(|a| a.rank())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decode ('+' = space). Invalid escapes are kept literally.
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push(h * 16 + l);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decoded query-string values (twice, against double encoding), joined by newlines.
fn query_values(path: &str) -> String {
    let Some((_, q)) = path.split_once('?') else { return String::new() };
    q.split('&')
        .filter_map(|kv| kv.split_once('=').map(|(_, v)| v).or(Some(kv)))
        .map(|v| pct_decode(&pct_decode(v)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_compressed(enc: Option<String>) -> bool {
    enc.map_or(false, |e| !e.trim().is_empty() && !e.eq_ignore_ascii_case("identity"))
}

async fn classify(s: &Settings, client: &HttpClient, text: &str) -> Result<Vec<(usize, f64)>, &'static str> {
    let Some(svc) = s.classifier.as_ref() else { return Ok(vec![]) };
    let body = classifier::build_request(&s.classifier_model, &s.topics, text, s.classifier_max_chars, s.classifier_reasoning);
    let mut headers = vec![("content-type", "application/json"), ("accept", "application/json")];
    let bearer = format!("Bearer {}", s.classifier_client_secret);
    let extra_bearer = format!("Bearer {}", s.classifier_bearer_token);
    if s.classifier_bearer {
        headers.push(("authorization", bearer.as_str()));
    } else {
        if !s.classifier_client_id.is_empty() {
            headers.push(("client_id", s.classifier_client_id.as_str()));
            headers.push(("client_secret", s.classifier_client_secret.as_str()));
        }
        if !s.classifier_bearer_token.is_empty() {
            headers.push(("authorization", extra_bearer.as_str())); // e.g. Model Proxy JWT validation
        }
    }
    let resp = client
        .request(svc)
        .path(&s.classifier_path)
        .headers(headers)
        .body(&body)
        .timeout(Duration::from_millis(s.classifier_timeout_ms))
        .post()
        .await;
    match resp {
        Ok(r) => {
            // Model Proxy reports the model it actually routed to: useful for FinOps and audits.
            if let Some(m) = r.header("x-llm-proxy-llm-model") {
                logger::info!("[aup-topic-filter] classifier model: {m}");
            }
            match classifier::parse_response(r.status_code(), r.body(), &s.topics, s.classifier_min_conf) {
            Verdict::Topics(t) => Ok(t),
            Verdict::Invalid(why) => Err(why),
            }
        }
        Err(_) => Err("classifier_unreachable"),
    }
}

async fn request_filter(
    state: RequestState,
    auth: Authentication,
    s: Rc<Settings>,
    timer: &Timer,
    client: &HttpClient,
    pv: &PolicyViolations,
) -> Flow<Ctx> {
    let hs = state.into_headers_state().await;
    let (method, path, mcp_header, a2a_header, enc, ctype, clen) = {
        let h = hs.handler();
        // A client must never be able to pre-set the flag header the upstream may trust.
        h.remove_header(FLAG_HEADER);
        (
            h.header(":method").unwrap_or_default(),
            h.header(":path").unwrap_or_default(),
            h.header("mcp-protocol-version").is_some() || h.header("mcp-session-id").is_some(),
            h.header("a2a-version").is_some() || h.header("x-a2a-version").is_some(),
            h.header("content-encoding"),
            h.header("content-type").unwrap_or_default().to_ascii_lowercase(),
            h.header("content-length").and_then(|v| v.trim().parse::<usize>().ok()),
        )
    };
    let who = client_of(&auth);
    let base_ctx = |proto: Proto| Ctx {
        proto: Some(proto),
        client_id: who.0.clone(),
        scan_response: s.scan_responses,
        ..Ctx::default()
    };

    let has_body = hs.contains_body() && matches!(method.as_str(), "POST" | "PUT" | "PATCH");
    let query_text = if s.scan_query { query_values(&path) } else { String::new() };
    if !has_body && query_text.trim().is_empty() {
        let proto = extract::detect(&s.protocol, &ReqInfo { path: &path, mcp_header, a2a_header, body: None });
        return Flow::Continue(base_ctx(proto));
    }

    // Tommaso review T2 (Sunset #2): do not buffer bodies that carry no prompt text. Only on
    // plain HTTP traffic (configured `http`, or `auto` with no MCP/A2A/LLM signal in headers or
    // path) and only for binary/multipart content types. AI traffic is always buffered, whatever
    // its content type, so a prompt sent as application/octet-stream cannot bypass the scan.
    if has_body && query_text.trim().is_empty() {
        let header_proto = extract::detect(&s.protocol, &ReqInfo { path: &path, mcp_header, a2a_header, body: None });
        if header_proto == Proto::Http && !extract::ai_path(&path) && extract::is_binary_content_type(&ctype) {
            let mut ctx = base_ctx(Proto::Http);
            if !s.unscannable_pass {
                let syn = [UNSCANNABLE];
                if s.unscannable == Action::Block {
                    evidence(&s, Evidence {
                        dir: Dir::Request, proto: Proto::Http, method: &method, decision: "block", hits: &[], exempted: &[],
                        synthetic: &syn, client_id: who.0.as_deref(), scanned: 0, truncated: false,
                    });
                    violation(&s, pv, &who);
                    return Flow::Break(to_response(refusal_reply(&s, Proto::Http, None, None, &[], &syn)));
                }
                if s.unscannable == Action::Flag {
                    hs.handler().set_header(FLAG_HEADER, UNSCANNABLE);
                    ctx.flags.push(UNSCANNABLE.into());
                }
                evidence(&s, Evidence {
                    dir: Dir::Request, proto: Proto::Http, method: &method,
                    decision: if s.unscannable == Action::Flag { "flag" } else { "log" }, hits: &[], exempted: &[],
                    synthetic: &syn, client_id: who.0.as_deref(), scanned: 0, truncated: clen.map_or(false, |l| l > s.max_scan_bytes),
                });
            }
            ctx.scan_response = false; // binary in, binary out: the response is not text either
            return Flow::Continue(ctx);
        }
    }

    // Buffer headers + body atomically: we may answer locally and must not race the upstream.
    let hb = hs.into_headers_body_state().await;
    let h = hb.handler();
    let raw = if has_body { h.body() } else { Vec::new() };
    let compressed = has_body && is_compressed(enc);
    let json: Option<Value> = if compressed || raw.is_empty() { None } else { serde_json::from_slice(&raw).ok() };
    let proto = extract::detect(&s.protocol, &ReqInfo { path: &path, mcp_header, a2a_header, body: json.as_ref() });
    let rpc_method = extract::jsonrpc_method(json.as_ref());
    let method_label = rpc_method.clone().unwrap_or_else(|| method.clone());
    let now = now_of(timer);

    let mut sink = Sink::new(s.max_scan_bytes);
    sink.push(&query_text);
    let mut scan_it = !query_text.trim().is_empty();
    let mut raw_fallback = false;
    match &json {
        Some(v) => {
            scan_it |= extract::request_text(proto, v, &mut sink);
            // Depth bomb (structure walk incomplete) or duplicate keys (parser differential):
            // also scan the raw bytes.
            raw_fallback = sink.too_deep || extract::has_duplicate_keys(&raw);
        }
        None if compressed => scan_it = true,
        None if raw.is_empty() => {}
        // Invalid JSON (BOM, trailing comma, lenient upstream parsers) or plain text: never skip,
        // scan the raw bytes instead.
        None => {
            scan_it = true;
            raw_fallback = true;
        }
    }
    if raw_fallback {
        sink.push(&String::from_utf8_lossy(&raw));
    }
    if !scan_it {
        let mut ctx = base_ctx(proto);
        ctx.rpc_method = rpc_method;
        ctx.rpc_id = json.as_ref().and_then(|b| b.get("id")).cloned();
        return Flow::Continue(ctx);
    }
    // Only text beyond the scan budget is "unscannable" now; compressed bodies have their own action.
    let unscannable = sink.truncated;

    let text = sink.joined();
    let toks = tokens(&text);
    let mut hits = scan(&s.topics, &toks, Dir::Request);
    let mut exempted = apply_exemptions(&s, &mut hits, who.0.as_deref(), now);

    // Tier 2: only when it can change the outcome.
    let mut synthetic: Vec<&str> = Vec::new();
    let already_blocked = worst(&s, &hits) == Some(Action::Block);
    let call_t2 = !text.trim().is_empty()
        && s.classifier_protocols.iter().any(|p| p == proto.as_str())
        && match s.classifier_mode {
            ClassifierMode::Always => !already_blocked,
            ClassifierMode::Fallback => hits.is_empty(),
            ClassifierMode::Off => false,
        };
    if call_t2 {
        match classify(&s, client, &text).await {
            Ok(found) => {
                let mut t2: Vec<Hit> = found
                    .into_iter()
                    .filter(|(idx, _)| s.topics[*idx].scope.covers(Dir::Request) && !hits.iter().any(|h| h.topic == *idx))
                    .map(|(idx, conf)| Hit { topic: idx, tier: "T2", evidence: format!("confidence={conf:.2}") })
                    .collect();
                exempted.extend(apply_exemptions(&s, &mut t2, who.0.as_deref(), now));
                hits.extend(t2);
            }
            Err(why) => {
                logger::warn!("[aup-topic-filter] classifier error: {why}");
                synthetic.push(CHECK_UNAVAILABLE);
            }
        }
    }

    let streamed = json.as_ref().map_or(false, |b| extract::wants_stream(proto, b, &path));
    let response_topics = s.topics.iter().any(|t| t.scope.covers(Dir::Response));

    // Decide. Order: catalogue block > fail-closed classifier > unscannable block > streaming block.
    let mut block_synth: Vec<&str> = Vec::new();
    if synthetic.contains(&CHECK_UNAVAILABLE) && s.classifier_fail_closed {
        block_synth.push(CHECK_UNAVAILABLE);
    }
    if unscannable && !s.unscannable_pass && s.unscannable == Action::Block {
        block_synth.push(UNSCANNABLE);
    }
    if compressed && !s.compressed_pass && s.compressed == Action::Block {
        block_synth.push(UNSCANNABLE);
    }
    if streamed && s.scan_responses && response_topics && !s.streaming_pass && s.streaming == Action::Block {
        block_synth.push(STREAM_BLOCKED);
    }
    let block_hits: Vec<Hit> = hits.iter().filter(|h| s.topics[h.topic].action == Action::Block).cloned().collect();

    if !block_hits.is_empty() || !block_synth.is_empty() {
        evidence(&s, Evidence {
            dir: Dir::Request, proto, method: &method_label, decision: "block", hits: &block_hits, exempted: &exempted,
            synthetic: &block_synth, client_id: who.0.as_deref(), scanned: sink.chars, truncated: sink.truncated,
        });
        violation(&s, pv, &who);
        let reply = refusal_reply(&s, proto, json.as_ref(), rpc_method.as_deref(), &block_hits, &block_synth);
        return Flow::Break(to_response(reply));
    }

    // Not blocked: collect flags.
    let mut flags: Vec<String> = hits.iter().filter(|h| s.topics[h.topic].action == Action::Flag).map(|h| s.topics[h.topic].id.clone()).collect();
    if synthetic.contains(&CHECK_UNAVAILABLE) {
        flags.push(CHECK_UNAVAILABLE.into());
    }
    if (unscannable && !s.unscannable_pass && s.unscannable == Action::Flag)
        || (compressed && !s.compressed_pass && s.compressed == Action::Flag)
    {
        flags.push(UNSCANNABLE.into());
    }
    if streamed && s.scan_responses && response_topics && !s.streaming_pass && s.streaming == Action::Flag {
        flags.push(STREAM_BLOCKED.into());
    }
    if !flags.is_empty() {
        h.set_header(FLAG_HEADER, &flags.join(","));
        // No Policy Violation for flags (T1): only blocks are enforcement events.
    }
    if !hits.is_empty() || !flags.is_empty() || !exempted.is_empty() {
        let decision = if !flags.is_empty() { "flag" } else if !hits.is_empty() { "log" } else { "exempt" };
        let syn: Vec<&str> = flags.iter().filter(|f| f.starts_with("aup_")).map(|f| f.as_str()).collect();
        evidence(&s, Evidence {
            dir: Dir::Request, proto, method: &method_label, decision, hits: &hits, exempted: &exempted, synthetic: &syn,
            client_id: who.0.as_deref(), scanned: sink.chars, truncated: sink.truncated,
        });
    }

    Flow::Continue(Ctx {
        proto: Some(proto),
        rpc_method,
        rpc_id: json.as_ref().and_then(|b| b.get("id")).cloned(),
        client_id: who.0.clone(),
        flags,
        scan_response: s.scan_responses,
        streamed,
    })
}

fn has_marker(s: &Settings, body: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(&body[..body.len().min(8192)]).to_lowercase();
    s.vendor_markers.iter().any(|m| lower.contains(m.as_str()))
}

/// Response-side refusal (the upstream answered; its answer is replaced).
fn rewrite(h: &dyn HeadersBodyHandler, r: refusal::Reply) {
    h.set_header(":status", &r.status.to_string());
    h.set_header("x-aup-direction", "response");
    for (k, v) in &r.headers {
        if k != "content-length" {
            h.set_header(k, v);
        }
    }
    h.remove_header("content-length");
    h.remove_header("content-encoding");
    if let Err(e) = h.set_body(&r.body) {
        logger::warn!("[aup-topic-filter] could not rewrite response body: {e:?}");
    }
}

/// Wrap a JSON refusal as a single SSE event when the original answer was SSE.
fn as_sse(mut r: refusal::Reply, sse: bool) -> refusal::Reply {
    if !sse {
        return r;
    }
    let mut body = b"event: message\ndata: ".to_vec();
    body.extend_from_slice(&r.body);
    body.extend_from_slice(b"\n\n");
    for (k, v) in r.headers.iter_mut() {
        if k == "content-type" {
            *v = "text/event-stream".into();
        }
        if k == "content-length" {
            *v = body.len().to_string();
        }
    }
    r.body = body;
    r
}

async fn response_filter(state: ResponseState, data: RequestData<Ctx>, s: Rc<Settings>, timer: &Timer) {
    let RequestData::Continue(ctx) = data else { return };
    let Some(proto) = ctx.proto else { return };
    let hs = state.into_headers_state().await;
    let status = hs.status_code();
    let (ctype, enc) = {
        let h = hs.handler();
        if s.generic_refusal {
            // Generic mode hides the catalogue from callers: flags go upstream only, otherwise
            // the response header is a topic oracle (found with the live brute-force probe).
            h.remove_header(FLAG_HEADER);
        } else if !ctx.flags.is_empty() {
            h.set_header(FLAG_HEADER, &ctx.flags.join(","));
        }
        (h.header("content-type").unwrap_or_default().to_ascii_lowercase(), h.header("content-encoding"))
    };
    let rpc = matches!(proto, Proto::Mcp | Proto::A2a);
    let vendor_candidate = s.normalize_vendor && rpc && matches!(status, 400 | 403);
    let response_topics = s.topics.iter().any(|t| t.scope.covers(Dir::Response));
    let want_scan = ctx.scan_response && response_topics && (200..300).contains(&status);
    if !(vendor_candidate || want_scan) || !hs.contains_body() {
        return;
    }
    let sse = ctype.starts_with("text/event-stream");
    // MCP Streamable HTTP answers single calls over SSE; that stream ends with the answer, so it
    // can be buffered. Long-lived streams (GET notifications, LLM/A2A token streams) are not.
    let mcp_sse = sse
        && proto == Proto::Mcp
        && s.buffer_mcp_sse
        && matches!(ctx.rpc_method.as_deref(), Some("tools/call" | "prompts/get" | "resources/read"));
    if (sse && !mcp_sse) || ctx.streamed {
        hs.handler().set_header(SCAN_HEADER, "skipped-stream");
        return;
    }
    if is_compressed(enc) {
        hs.handler().set_header(SCAN_HEADER, "skipped-compressed");
        return;
    }
    if !(ctype.contains("json") || ctype.starts_with("text/")) {
        return;
    }
    if mcp_sse {
        // The answer must be inspected before it is released, so content-length cannot be kept.
        hs.handler().remove_header("content-length");
    }
    let hb = hs.into_headers_body_state().await;
    let h = hb.handler();
    let body = h.body();
    let method = ctx.rpc_method.clone().unwrap_or_default();
    let req_stub = ctx.rpc_id.as_ref().map(|id| json!({ "id": id }));

    // Bring-your-own-guardrail: turn a bare vendor 400/403 into a protocol-native refusal.
    if vendor_candidate {
        if has_marker(&s, &body) {
            evidence(&s, Evidence {
                dir: Dir::Response, proto, method: &method, decision: "block", hits: &[], exempted: &[], synthetic: &[VENDOR],
                client_id: ctx.client_id.as_deref(), scanned: 0, truncated: false,
            });
            rewrite(h, as_sse(refusal_reply(&s, proto, req_stub.as_ref(), ctx.rpc_method.as_deref(), &[], &[VENDOR]), mcp_sse));
        }
        return;
    }

    if body.len() > s.max_scan_bytes {
        h.set_header(SCAN_HEADER, "partial-oversize");
    }
    let mut sink = Sink::new(s.max_scan_bytes);
    let docs: Vec<Value> = if mcp_sse {
        String::from_utf8_lossy(&body)
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
            .collect()
    } else {
        serde_json::from_slice::<Value>(&body).ok().into_iter().collect()
    };
    if docs.is_empty() {
        sink.push(&String::from_utf8_lossy(&body)); // not JSON: scan raw text
    }
    for v in &docs {
        extract::response_text(proto, v, &mut sink);
    }
    if sink.parts.is_empty() && !docs.is_empty() {
        // Unknown answer shape: envelope-aware walk instead of scanning nothing.
        for v in &docs {
            extract::strings(v, &mut sink, 0);
        }
    }
    if sink.too_deep {
        sink.push(&String::from_utf8_lossy(&body));
    }
    let toks = tokens(&sink.joined());
    let mut hits = scan(&s.topics, &toks, Dir::Response);
    let exempted = apply_exemptions(&s, &mut hits, ctx.client_id.as_deref(), now_of(timer));
    if hits.is_empty() {
        if !exempted.is_empty() {
            evidence(&s, Evidence {
                dir: Dir::Response, proto, method: &method, decision: "exempt", hits: &[], exempted: &exempted, synthetic: &[],
                client_id: ctx.client_id.as_deref(), scanned: sink.chars, truncated: sink.truncated,
            });
        }
        return;
    }
    let block_hits: Vec<Hit> = hits.iter().filter(|x| s.topics[x.topic].action == Action::Block).cloned().collect();
    if !block_hits.is_empty() {
        evidence(&s, Evidence {
            dir: Dir::Response, proto, method: &method, decision: "block", hits: &block_hits, exempted: &exempted, synthetic: &[],
            client_id: ctx.client_id.as_deref(), scanned: sink.chars, truncated: sink.truncated,
        });
        rewrite(h, as_sse(refusal_reply(&s, proto, req_stub.as_ref(), ctx.rpc_method.as_deref(), &block_hits, &[]), mcp_sse));
        return;
    }
    let mut flags = ctx.flags.clone();
    for id in hits.iter().filter(|x| s.topics[x.topic].action == Action::Flag).map(|x| &s.topics[x.topic].id) {
        if !flags.contains(id) {
            flags.push(id.clone()); // request and response hit on the same topic: list it once
        }
    }
    if !flags.is_empty() && !s.generic_refusal {
        h.set_header(FLAG_HEADER, &flags.join(","));
    }
    let decision = if flags.len() > ctx.flags.len() { "flag" } else { "log" };
    evidence(&s, Evidence {
        dir: Dir::Response, proto, method: &method, decision, hits: &hits, exempted: &exempted, synthetic: &[],
        client_id: ctx.client_id.as_deref(), scanned: sink.chars, truncated: sink.truncated,
    });
}

#[entrypoint]
async fn configure(
    launcher: Launcher,
    Configuration(bytes): Configuration,
    clock: Clock,
    client: HttpClient,
    policy_violations: PolicyViolations,
) -> Result<()> {
    let config: Config =
        serde_json::from_slice(&bytes).map_err(|e| anyhow!("aup-topic-filter: cannot parse configuration: {e}"))?;
    // A broken catalogue must not silently disable the control: refuse to start (the gateway
    // then reports the policy as failed and API Manager shows the error).
    let settings = Settings::from_config(&config).map_err(|e| anyhow!("aup-topic-filter: invalid configuration: {e}"))?;
    for w in &settings.warnings {
        logger::warn!("[aup-topic-filter] config: {w}");
    }
    let settings = Rc::new(settings);
    let timer = clock.period(Duration::from_secs(1));
    let s_req = Rc::clone(&settings);
    let s_res = Rc::clone(&settings);
    let filter = on_request(|rs, auth| request_filter(rs, auth, Rc::clone(&s_req), &timer, &client, &policy_violations))
        .on_response(|rs, data| response_filter(rs, data, Rc::clone(&s_res), &timer));
    launcher.launch(filter).await?;
    Ok(())
}
