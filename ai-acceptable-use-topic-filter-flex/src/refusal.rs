// Copyright 2026 The ai-acceptable-use-topic-filter authors. Licensed under Apache-2.0.
//! Protocol-native refusals. They never echo user content: only topic ids/labels, the
//! configured message and the policy URL.

use serde_json::{json, Value};

use crate::extract::Proto;

pub const REASON: &str = "AUP_TOPIC_BLOCKED";

pub struct Reply {
    pub status: u32,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub struct Refusal<'a> {
    pub message: &'a str,
    pub topic_ids: &'a [String],
    pub policy_url: &'a str,
    pub llm_status: u32,
}

fn reply(status: u32, ctype: &str, body: Value, topic_ids: &[String]) -> Reply {
    let bytes = body.to_string().into_bytes();
    Reply {
        status,
        headers: vec![
            ("content-type".into(), ctype.into()),
            ("cache-control".into(), "no-store".into()),
            ("x-aup-decision".into(), "block".into()),
            ("x-aup-topics".into(), topic_ids.join(",")),
            ("content-length".into(), bytes.len().to_string()),
        ],
        body: bytes,
    }
}

fn rpc_id(req: Option<&Value>) -> Value {
    req.and_then(|b| b.get("id"))
        .cloned()
        .unwrap_or(Value::Null)
}

fn text_with_link(r: &Refusal) -> String {
    if r.policy_url.is_empty() {
        r.message.to_string()
    } else {
        format!("{} See {}", r.message, r.policy_url)
    }
}

/// `id` = JSON-RPC id of the original request (MCP / A2A).
pub fn build(
    proto: Proto,
    req_body: Option<&Value>,
    rpc_method: Option<&str>,
    r: &Refusal,
) -> Reply {
    let data = json!({ "reason": REASON, "topics": r.topic_ids, "policyUrl": r.policy_url });
    match proto {
        Proto::Mcp => {
            let id = rpc_id(req_body);
            if rpc_method == Some("tools/call") {
                // A tool result the model can read and reason about (instead of retrying blindly).
                reply(
                    200,
                    "application/json",
                    json!({"jsonrpc":"2.0","id":id,"result":{
                        "content":[{"type":"text","text":text_with_link(r)}],
                        "isError":true,
                        "_meta":{"ai.p4a/aup":data}}}),
                    r.topic_ids,
                )
            } else {
                reply(
                    200,
                    "application/json",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32001,"message":r.message,"data":data}}),
                    r.topic_ids,
                )
            }
        }
        Proto::A2a => {
            let id = rpc_id(req_body);
            reply(
                200,
                "application/json",
                json!({"jsonrpc":"2.0","id":id,"error":{
                    "code":-32001,
                    "message":r.message,
                    "data":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":REASON,"domain":"p4a.ai",
                             "metadata":{"topics":r.topic_ids.join(","),"policyUrl":r.policy_url}}]}}),
                r.topic_ids,
            )
        }
        Proto::Llm => reply(
            r.llm_status,
            "application/json",
            json!({"error":{"message":text_with_link(r),"type":"content_policy_violation","code":"aup_topic_blocked",
                            "param":Value::Null,"topics":r.topic_ids}}),
            r.topic_ids,
        ),
        Proto::Http => reply(
            403,
            "application/problem+json",
            json!({"type":"https://p4a.ai/problems/aup-topic-blocked","title":"Blocked by acceptable-use policy",
                   "status":403,"detail":r.message,"topics":r.topic_ids,"policyUrl":r.policy_url}),
            r.topic_ids,
        ),
    }
}

/// Render the configured template. `{topics}` → labels. Labels come from config, not users.
pub fn render(template: &str, labels: &[String]) -> String {
    let t = template.replace("{topics}", &labels.join(", "));
    t.chars().take(600).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r<'a>(ids: &'a [String]) -> Refusal<'a> {
        Refusal {
            message: "Blocked: Weapons",
            topic_ids: ids,
            policy_url: "https://intranet/aup",
            llm_status: 403,
        }
    }

    #[test]
    fn r01_mcp_tool_call_is_readable_tool_error() {
        let ids = vec!["weapons_war".to_string()];
        let req = json!({"jsonrpc":"2.0","id":42,"method":"tools/call"});
        let rep = build(Proto::Mcp, Some(&req), Some("tools/call"), &r(&ids));
        let v: Value = serde_json::from_slice(&rep.body).unwrap();
        assert_eq!(rep.status, 200);
        assert_eq!(v["id"], 42);
        assert_eq!(v["result"]["isError"], true);
        assert!(v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("https://intranet/aup"));
    }

    #[test]
    fn r02_a2a_error_info_and_llm_openai_shape() {
        let ids = vec!["adult_18plus".to_string()];
        let req = json!({"jsonrpc":"2.0","id":"abc","method":"SendMessage"});
        let v: Value = serde_json::from_slice(
            &build(Proto::A2a, Some(&req), Some("SendMessage"), &r(&ids)).body,
        )
        .unwrap();
        assert_eq!(v["id"], "abc");
        assert_eq!(v["error"]["data"][0]["reason"], REASON);
        let l = build(Proto::Llm, None, None, &r(&ids));
        assert_eq!(l.status, 403);
        let v: Value = serde_json::from_slice(&l.body).unwrap();
        assert_eq!(v["error"]["code"], "aup_topic_blocked");
    }

    #[test]
    fn r03_render_never_needs_user_text() {
        assert_eq!(
            render(
                "Excluded: {topics}.",
                &["Gambling".into(), "Weapons".into()]
            ),
            "Excluded: Gambling, Weapons."
        );
    }
}
