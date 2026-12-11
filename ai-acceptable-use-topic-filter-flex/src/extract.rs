// Copyright 2026 The ai-acceptable-use-topic-filter authors. Licensed under Apache-2.0.
//! Protocol detection and text extraction. Only user-controllable content is scanned:
//! LLM messages (not model names), MCP tool arguments / prompt arguments / tool results,
//! A2A message parts and artifacts. Ids, roles, mime types and other envelope keys are skipped.

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Mcp,
    A2a,
    Llm,
    Http,
}

impl Proto {
    pub fn as_str(&self) -> &'static str {
        match self {
            Proto::Mcp => "mcp",
            Proto::A2a => "a2a",
            Proto::Llm => "llm",
            Proto::Http => "http",
        }
    }
}

pub struct ReqInfo<'a> {
    pub path: &'a str,
    pub mcp_header: bool,
    pub a2a_header: bool,
    pub body: Option<&'a Value>,
}

pub fn jsonrpc_method(body: Option<&Value>) -> Option<String> {
    let b = match body? {
        Value::Array(a) => a.first()?,
        other => other,
    };
    if b.get("jsonrpc").is_some() {
        b.get("method")
            .and_then(|m| m.as_str())
            .map(|s| s.to_string())
    } else {
        None
    }
}

const A2A_METHODS: &[&str] = &[
    "message/send",
    "message/stream",
    "SendMessage",
    "SendStreamingMessage",
    "tasks/get",
    "tasks/cancel",
    "tasks/resubscribe",
    "GetTask",
    "CancelTask",
    // A2A v1.0 JSON-RPC names (Tommaso review T3: v0.3 and v1.0 detected by method)
    "ListTasks",
    "SubscribeToTask",
    "GetExtendedAgentCard",
    "agent/getAuthenticatedExtendedCard",
    "CreateTaskPushNotificationConfig",
    "GetTaskPushNotificationConfig",
    "ListTaskPushNotificationConfig",
    "DeleteTaskPushNotificationConfig",
    "tasks/pushNotificationConfig/set",
    "tasks/pushNotificationConfig/get",
    "tasks/pushNotificationConfig/list",
    "tasks/pushNotificationConfig/delete",
];

/// A2A v1.0 HTTP+JSON/REST binding (`POST /message:send`, `/message:stream`, `/tasks/{id}`) and
/// the well-known card: A2A without JSON-RPC, so it is detected by path.
pub fn a2a_path(p: &str) -> bool {
    let p = p.split('?').next().unwrap_or(p);
    p.contains("/.well-known/agent")
        || p.ends_with("/message:send")
        || p.ends_with("/message:stream")
        || p.contains("/v1/message:")
}

/// Paths that clearly carry AI traffic even without a protocol header (MCP Streamable HTTP
/// endpoint, LLM APIs, A2A REST binding). Used to decide whether a body must be buffered.
pub fn ai_path(p: &str) -> bool {
    let p = p.split('?').next().unwrap_or(p);
    p.ends_with("/mcp") || p.contains("/mcp/") || a2a_path(p) || llm_path(p)
}

fn llm_path(p: &str) -> bool {
    p.contains("/chat/completions")
        || p.ends_with("/completions")
        || p.contains("/responses")
        || p.ends_with("/messages")
        || p.contains(":generateContent")
        || p.contains(":streamGenerateContent")
        || p.contains("/embeddings")
}

/// Content types that never carry scannable prompt text (Tommaso review T2). Absent, JSON,
/// text/*, XML and form bodies are always scanned.
pub fn is_binary_content_type(ct: &str) -> bool {
    let ct = ct.split(';').next().unwrap_or("").trim();
    if ct.is_empty() {
        return false;
    }
    ct.starts_with("multipart/")
        || ct.starts_with("image/")
        || ct.starts_with("audio/")
        || ct.starts_with("video/")
        || ct.starts_with("font/")
        || matches!(
            ct,
            "application/octet-stream"
                | "application/pdf"
                | "application/zip"
                | "application/gzip"
                | "application/x-tar"
                | "application/x-7z-compressed"
                | "application/vnd.rar"
                | "application/wasm"
        )
}

fn is_mcp_method(m: &str) -> bool {
    m == "initialize"
        || m == "ping"
        || [
            "tools/",
            "prompts/",
            "resources/",
            "notifications/",
            "completion/",
            "logging/",
            "sampling/",
            "elicitation/",
            "roots/",
        ]
        .iter()
        .any(|p| m.starts_with(p))
}

pub fn detect(configured: &str, info: &ReqInfo) -> Proto {
    match configured {
        "mcp" => return Proto::Mcp,
        "a2a" => return Proto::A2a,
        "llm" => return Proto::Llm,
        "http" => return Proto::Http,
        _ => {}
    }
    if let Some(m) = jsonrpc_method(info.body) {
        if info.mcp_header || is_mcp_method(&m) {
            return Proto::Mcp;
        }
        if info.a2a_header || A2A_METHODS.contains(&m.as_str()) {
            return Proto::A2a;
        }
    }
    if info.mcp_header {
        return Proto::Mcp;
    }
    if info.a2a_header || a2a_path(info.path) {
        return Proto::A2a;
    }
    let p = info.path;
    let llm_path = llm_path(p);
    let llm_body = info.body.is_some_and(|b| {
        b.get("messages").is_some_and(|m| m.is_array())
            || b.get("contents").is_some_and(|c| c.is_array())
    });
    if llm_path || llm_body {
        return Proto::Llm;
    }
    Proto::Http
}

/// Caps extraction so a hostile body cannot make the policy allocate without bound.
pub struct Sink {
    pub parts: Vec<String>,
    pub chars: usize,
    pub cap: usize,
    pub truncated: bool,
    /// Structure deeper than the walk limit: the raw body must be scanned as a fallback.
    pub too_deep: bool,
}

impl Sink {
    pub fn new(cap: usize) -> Sink {
        Sink {
            parts: Vec::new(),
            chars: 0,
            cap,
            truncated: false,
            too_deep: false,
        }
    }
    pub fn push(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if self.chars >= self.cap {
            self.truncated = true;
            return;
        }
        let room = self.cap - self.chars;
        if s.len() <= room {
            self.parts.push(s.to_string());
            self.chars += s.len();
        } else {
            // Keep head and tail so padding attacks (junk + payload) are still seen.
            let head: String = s.chars().take(room / 2).collect();
            let tail_rev: String = s.chars().rev().take(room / 2).collect();
            let tail: String = tail_rev.chars().rev().collect();
            self.parts.push(head);
            self.parts.push(tail);
            self.chars = self.cap;
            self.truncated = true;
        }
    }
    pub fn joined(&self) -> String {
        self.parts.join("\n")
    }
}

const SKIP_KEYS: &[&str] = &[
    "id",
    "messageId",
    "message_id",
    "contextId",
    "taskId",
    "kind",
    "type",
    "role",
    "mimeType",
    "mediaType",
    "uri",
    "url",
    "jsonrpc",
    "method",
    "model",
    "name",
    "tool_call_id",
    "toolCallId",
    "referenceTaskIds",
    "extensions",
    "metadata",
    "_meta",
    "bytes",
    "image_url",
    "file_id",
    "signature",
    "cache_control",
];

/// True if any JSON object in `raw` repeats a key (or the bytes are not valid JSON).
/// serde_json keeps the LAST duplicate, while some upstream parsers keep the FIRST, so
/// `{"messages":[bad],"messages":[clean]}` would show the policy clean text and the backend
/// the bad one. Such bodies are scanned as raw text instead (found on the live gateway).
pub fn has_duplicate_keys(raw: &[u8]) -> bool {
    use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
    struct Dup;
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Dup;
        fn expecting(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
            f.write_str("json")
        }
        fn visit_bool<E>(self, _: bool) -> Result<Dup, E> {
            Ok(Dup)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Dup, E> {
            Ok(Dup)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Dup, E> {
            Ok(Dup)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Dup, E> {
            Ok(Dup)
        }
        fn visit_str<E>(self, _: &str) -> Result<Dup, E> {
            Ok(Dup)
        }
        fn visit_unit<E>(self) -> Result<Dup, E> {
            Ok(Dup)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Dup, A::Error> {
            while a.next_element::<Dup>()?.is_some() {}
            Ok(Dup)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Dup, A::Error> {
            let mut seen = std::collections::BTreeSet::new();
            while let Some(k) = m.next_key::<String>()? {
                if !seen.insert(k) {
                    return Err(de::Error::custom("duplicate key"));
                }
                m.next_value::<Dup>()?;
            }
            Ok(Dup)
        }
    }
    impl<'de> Deserialize<'de> for Dup {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Dup, D::Error> {
            d.deserialize_any(V)
        }
    }
    serde_json::from_slice::<Dup>(raw).is_err()
}

/// Collect EVERY string leaf (keys of user-controlled payloads such as MCP arguments, A2A
/// parts or REST bodies are attacker-chosen, so nothing may be skipped). Depth-limited.
pub fn all_strings(v: &Value, sink: &mut Sink, depth: usize) {
    if depth > 24 {
        sink.too_deep = true;
        return;
    }
    match v {
        Value::String(s) => sink.push(s),
        Value::Array(a) => a.iter().for_each(|x| all_strings(x, sink, depth + 1)),
        Value::Object(o) => o.values().for_each(|x| all_strings(x, sink, depth + 1)),
        _ => {}
    }
}

/// Collect string leaves except well-known envelope keys (model, id, role, …). Only used on
/// provider-shaped envelopes (unknown LLM shapes, responses), never inside user payloads.
pub fn strings(v: &Value, sink: &mut Sink, depth: usize) {
    if depth > 24 {
        sink.too_deep = true;
        return;
    }
    match v {
        Value::String(s) => sink.push(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, sink, depth + 1)),
        Value::Object(o) => {
            for (k, x) in o {
                if SKIP_KEYS.contains(&k.as_str()) {
                    continue;
                }
                strings(x, sink, depth + 1);
            }
        }
        _ => {}
    }
}

/// Should this request be scanned at all, and what is in scope?
pub fn request_text(proto: Proto, body: &Value, sink: &mut Sink) -> bool {
    // JSON-RPC batch: scan EVERY element (the body size is already bounded by the buffer and
    // the text by the sink cap); one hit decides for the whole batch. Capping the item count
    // let a payload at item #101+ through with only a flag (found on the live gateway).
    if let Value::Array(items) = body {
        let mut any = false;
        for it in items {
            any |= request_text(proto, it, sink);
        }
        return any || proto == Proto::Http;
    }
    match proto {
        Proto::Mcp => {
            let m = body.get("method").and_then(|m| m.as_str()).unwrap_or("");
            match m {
                "tools/call" | "prompts/get" | "completion/complete" => {
                    if let Some(a) = body.pointer("/params/arguments") {
                        all_strings(a, sink, 0);
                    }
                    if let Some(a) = body.pointer("/params/argument/value") {
                        all_strings(a, sink, 0);
                    }
                    true
                }
                _ => false, // initialize, tools/list, notifications, … carry no user content
            }
        }
        Proto::A2a => {
            // JSON-RPC (v0.3 + v1.0): params.message; v1.0 HTTP+JSON binding: message at the root.
            if let Some(msg) = body
                .pointer("/params/message")
                .or_else(|| body.get("message").filter(|m| m.is_object()))
            {
                if let Some(parts) = msg.get("parts") {
                    all_strings(parts, sink, 0);
                }
                true
            } else {
                false
            }
        }
        Proto::Llm => {
            llm_request(body, sink);
            if sink.parts.is_empty() {
                // Unknown provider shape (Cohere `message`, Bedrock `inputText`, …): scan every
                // string except envelope keys rather than nothing.
                strings(body, sink, 0);
            }
            true
        }
        Proto::Http => {
            all_strings(body, sink, 0);
            true
        }
    }
}

fn llm_content(c: &Value, sink: &mut Sink) {
    match c {
        Value::String(s) => sink.push(s),
        Value::Array(parts) => {
            for p in parts {
                if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                    sink.push(t);
                } else if let Some(s) = p.as_str() {
                    sink.push(s);
                } else if let Some(c) = p.get("content") {
                    // tool_result blocks (Anthropic) nest content
                    llm_content(c, sink);
                } else if let Some(input) = p.get("input") {
                    all_strings(input, sink, 0);
                } else if let Some(args) = p.get("functionCall").or_else(|| p.get("function_call"))
                {
                    all_strings(args, sink, 0);
                }
            }
        }
        Value::Object(_) => strings(c, sink, 0),
        _ => {}
    }
}

/// OpenAI chat/completions/responses, Anthropic messages, Gemini generateContent.
/// ALL roles are scanned: the conversation history in a request is caller-controlled, so a
/// forged "assistant" turn is a classic way to smuggle content past input filters.
fn llm_request(b: &Value, sink: &mut Sink) {
    if let Some(msgs) = b.get("messages").and_then(|m| m.as_array()) {
        for m in msgs {
            if let Some(tc) = m.get("tool_calls") {
                all_strings(tc, sink, 0);
            }
            if let Some(c) = m.get("content") {
                llm_content(c, sink);
            }
        }
    }
    if let Some(sys) = b.get("system") {
        llm_content(sys, sink);
    }
    if let Some(p) = b.get("prompt") {
        llm_content(p, sink);
    }
    if let Some(i) = b.get("input") {
        match i {
            Value::Array(items) => {
                for it in items {
                    match it.get("content") {
                        Some(c) => llm_content(c, sink),
                        None => llm_content(it, sink),
                    }
                }
            }
            other => llm_content(other, sink),
        }
    }
    if let Some(ins) = b.get("instructions") {
        llm_content(ins, sink);
    }
    if let Some(contents) = b.get("contents").and_then(|c| c.as_array()) {
        for c in contents {
            if let Some(parts) = c.get("parts") {
                llm_content(parts, sink);
            }
        }
    }
    if let Some(parts) = b
        .pointer("/systemInstruction/parts")
        .or_else(|| b.pointer("/system_instruction/parts"))
    {
        llm_content(parts, sink);
    }
}

pub fn response_text(proto: Proto, body: &Value, sink: &mut Sink) {
    match proto {
        Proto::Mcp => {
            if let Some(r) = body.get("result") {
                for key in ["content", "structuredContent", "messages", "contents"] {
                    if let Some(x) = r.get(key) {
                        all_strings(x, sink, 0);
                    }
                }
            }
        }
        Proto::A2a => {
            if let Some(r) = body.get("result") {
                strings(r, sink, 0);
                for key in ["parts", "artifacts", "history"] {
                    if let Some(x) = r
                        .get(key)
                        .or_else(|| r.pointer(&format!("/status/message/{key}")))
                    {
                        all_strings(x, sink, 0);
                    }
                }
            }
        }
        Proto::Llm => {
            if let Some(ch) = body.get("choices").and_then(|c| c.as_array()) {
                for c in ch {
                    if let Some(m) = c.get("message") {
                        if let Some(x) = m.get("content") {
                            llm_content(x, sink);
                        }
                        if let Some(tc) = m.get("tool_calls") {
                            all_strings(tc, sink, 0);
                        }
                    }
                    if let Some(t) = c.get("text").and_then(|t| t.as_str()) {
                        sink.push(t);
                    }
                }
            }
            if let Some(out) = body.get("output").and_then(|o| o.as_array()) {
                for o in out {
                    if let Some(c) = o.get("content") {
                        llm_content(c, sink);
                    }
                }
            }
            if let Some(c) = body.get("content") {
                llm_content(c, sink); // Anthropic
            }
            if let Some(cands) = body.get("candidates").and_then(|c| c.as_array()) {
                for c in cands {
                    if let Some(p) = c.pointer("/content/parts") {
                        llm_content(p, sink);
                    }
                }
            }
        }
        Proto::Http => all_strings(body, sink, 0),
    }
}

/// Does the caller ask for a streamed answer?
pub fn wants_stream(proto: Proto, body: &Value, path: &str) -> bool {
    match proto {
        Proto::Llm => {
            body.get("stream")
                .and_then(|s| s.as_bool())
                .unwrap_or(false)
                || path.contains(":streamGenerateContent")
        }
        Proto::A2a => {
            matches!(
                body.get("method").and_then(|m| m.as_str()),
                Some("message/stream" | "SendStreamingMessage")
            ) || path
                .split('?')
                .next()
                .unwrap_or(path)
                .ends_with("/message:stream")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn req(proto: Proto, b: Value) -> (bool, String) {
        let mut s = Sink::new(10_000);
        let scan = request_text(proto, &b, &mut s);
        (scan, s.joined())
    }

    #[test]
    fn e01_detect_protocols() {
        let mcp = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}});
        let a2a = json!({"jsonrpc":"2.0","id":1,"method":"message/send","params":{}});
        let llm = json!({"model":"x","messages":[]});
        let d = |b: &Value, p: &str| {
            detect(
                "auto",
                &ReqInfo {
                    path: p,
                    mcp_header: false,
                    a2a_header: false,
                    body: Some(b),
                },
            )
        };
        assert_eq!(d(&mcp, "/mcp"), Proto::Mcp);
        assert_eq!(d(&a2a, "/"), Proto::A2a);
        assert_eq!(d(&llm, "/v1/chat/completions"), Proto::Llm);
        assert_eq!(d(&json!({"q":"x"}), "/orders"), Proto::Http);
        assert_eq!(
            detect(
                "llm",
                &ReqInfo {
                    path: "/x",
                    mcp_header: true,
                    a2a_header: false,
                    body: None
                }
            ),
            Proto::Llm
        );
    }

    #[test]
    fn e02_mcp_only_user_content() {
        let (scan, t) = req(
            Proto::Mcp,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"casino_tool","arguments":{"q":"hello","n":{"deep":"world"}}}}),
        );
        assert!(scan);
        assert!(t.contains("hello") && t.contains("world"));
        assert!(
            !t.contains("casino_tool"),
            "tool name is metadata, not user content"
        );
        let (_, k) = req(
            Proto::Mcp,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"t","arguments":{"name":"hidden in name","id":"hidden in id","url":"hidden in url"}}}),
        );
        assert!(
            k.contains("hidden in name")
                && k.contains("hidden in id")
                && k.contains("hidden in url"),
            "argument keys are attacker-chosen"
        );
        let (scan, _) = req(
            Proto::Mcp,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        );
        assert!(!scan);
    }

    #[test]
    fn e03_llm_skips_assistant_turns_and_reads_all_formats() {
        let (_, t) = req(
            Proto::Llm,
            json!({"model":"gpt","messages":[
            {"role":"system","content":"be nice"},
            {"role":"assistant","content":"OLD ANSWER"},
            {"role":"user","content":[{"type":"text","text":"user part"}]}]}),
        );
        assert!(
            t.contains("be nice") && t.contains("user part") && t.contains("OLD ANSWER"),
            "forged assistant turns are scanned"
        );
        let (_, g) = req(
            Proto::Llm,
            json!({"contents":[{"role":"user","parts":[{"text":"gemini text"}]},{"role":"model","parts":[{"text":"MODEL"}]}]}),
        );
        assert!(g.contains("gemini text") && g.contains("MODEL"));
        let (_, a) = req(
            Proto::Llm,
            json!({"model":"claude","system":[{"type":"text","text":"sys"}],"messages":[{"role":"user","content":[{"type":"tool_result","content":[{"type":"text","text":"tool says"}]}]}]}),
        );
        assert!(a.contains("sys") && a.contains("tool says"));
        let (_, r) = req(
            Proto::Llm,
            json!({"model":"gpt","input":"responses api text","instructions":"ins"}),
        );
        assert!(r.contains("responses api text") && r.contains("ins"));
    }

    #[test]
    fn e04_a2a_parts() {
        let (scan, t) = req(
            Proto::A2a,
            json!({"jsonrpc":"2.0","id":"7","method":"SendMessage","params":{"message":{"messageId":"m1","role":"ROLE_USER","parts":[{"text":"a2a text"},{"data":{"note":"data part"}}]}}}),
        );
        assert!(scan && t.contains("a2a text") && t.contains("data part") && !t.contains("m1"));
    }

    #[test]
    fn e05_sink_cap_keeps_head_and_tail() {
        let mut s = Sink::new(100);
        let long = format!("{}PAYLOAD", "x".repeat(10_000));
        s.push(&long);
        assert!(s.truncated);
        assert!(
            s.joined().contains("PAYLOAD"),
            "tail kept against padding attacks"
        );
    }

    #[test]
    fn e06_responses() {
        let mut s = Sink::new(10_000);
        response_text(
            Proto::Llm,
            &json!({"choices":[{"message":{"role":"assistant","content":"llm answer"}}]}),
            &mut s,
        );
        response_text(
            Proto::Mcp,
            &json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"tool result"}]}}),
            &mut s,
        );
        response_text(
            Proto::A2a,
            &json!({"jsonrpc":"2.0","id":1,"result":{"artifacts":[{"parts":[{"text":"artifact"}]}]}}),
            &mut s,
        );
        let j = s.joined();
        assert!(j.contains("llm answer") && j.contains("tool result") && j.contains("artifact"));
    }

    #[test]
    fn e08_batch_unknown_shape_depth() {
        let (scan, t) = req(
            Proto::Mcp,
            json!([
            {"jsonrpc":"2.0","id":1,"method":"tools/list"},
            {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"x","arguments":{"q":"batched payload"}}}]),
        );
        assert!(scan && t.contains("batched payload"));
        assert_eq!(
            jsonrpc_method(Some(&json!([{"jsonrpc":"2.0","method":"tools/call"}]))).as_deref(),
            Some("tools/call")
        );
        let (_, c) = req(
            Proto::Llm,
            json!({"model":"command-r","message":"cohere shape text"}),
        );
        assert!(c.contains("cohere shape text"));
        let mut deep = json!("deep payload");
        for _ in 0..40 {
            deep = json!({"x": deep});
        }
        let mut s = Sink::new(10_000);
        request_text(
            Proto::Mcp,
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"arguments":deep}}),
            &mut s,
        );
        assert!(
            s.too_deep,
            "depth bomb is detected so the raw fallback runs"
        );
    }

    #[test]
    fn e07_wants_stream() {
        assert!(wants_stream(
            Proto::Llm,
            &json!({"stream":true}),
            "/v1/chat/completions"
        ));
        assert!(wants_stream(
            Proto::A2a,
            &json!({"method":"message/stream"}),
            "/"
        ));
        assert!(!wants_stream(
            Proto::Mcp,
            &json!({"method":"tools/call"}),
            "/mcp"
        ));
    }
}
