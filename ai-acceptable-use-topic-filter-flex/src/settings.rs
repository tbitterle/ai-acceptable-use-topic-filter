// Copyright 2026 The ai-acceptable-use-topic-filter authors. Licensed under Apache-2.0.
//! Validated runtime settings built once from the policy configuration.

use chrono::{DateTime, Utc};
use pdk::hl::Service;

use crate::catalog::{compile_terms, Action, Scope, Topic};
use crate::generated::config::Config;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassifierMode {
    Off,
    Fallback,
    Always,
}

#[derive(Clone, Debug)]
pub struct Exemption {
    pub client_id: String,
    pub topics: Vec<String>,
    pub until: DateTime<Utc>,
}

pub struct Settings {
    pub catalog_version: String,
    pub topics: Vec<Topic>,
    pub exemptions: Vec<Exemption>,
    pub protocol: String,
    pub scan_responses: bool,
    pub max_scan_bytes: usize,
    pub unscannable: Action,
    pub unscannable_pass: bool,
    pub compressed: Action,
    pub compressed_pass: bool,
    pub scan_query: bool,
    pub buffer_mcp_sse: bool,
    pub classifier_bearer: bool,
    pub generic_refusal: bool,
    pub streaming: Action,
    pub streaming_pass: bool,
    pub classifier_mode: ClassifierMode,
    pub classifier: Option<Service>,
    pub classifier_protocols: Vec<String>,
    pub classifier_path: String,
    pub classifier_model: String,
    pub classifier_client_id: String,
    pub classifier_client_secret: String,
    pub classifier_bearer_token: String,
    pub classifier_reasoning: bool,
    pub classifier_timeout_ms: u64,
    pub classifier_min_conf: f64,
    pub classifier_max_chars: usize,
    pub classifier_fail_closed: bool,
    pub refusal_message: String,
    pub policy_url: String,
    pub llm_status: u32,
    pub emit_violation: bool,
    pub log_matched_term: bool,
    pub log_client_id: String,
    pub normalize_vendor: bool,
    pub vendor_markers: Vec<String>,
    /// Non-fatal configuration problems, logged once at startup.
    pub warnings: Vec<String>,
}

fn pass_or(s: Option<&str>, default: &str) -> (Action, bool) {
    match s.unwrap_or(default) {
        "pass" => (Action::Log, true),
        other => (Action::parse(Some(other)), false),
    }
}

impl Settings {
    pub fn from_config(c: &Config) -> Result<Settings, String> {
        let mut warnings = Vec::new();
        let mut topics: Vec<Topic> = Vec::new();
        for t in &c.topics {
            let id = t.id.trim().to_string();
            if id.is_empty() {
                return Err("topic with empty id".into());
            }
            if topics.iter().any(|x| x.id == id) {
                return Err(format!("duplicate topic id '{id}'"));
            }
            let (terms, bad) = compile_terms(t.terms.as_deref().unwrap_or(&[]));
            if !bad.is_empty() {
                warnings.push(format!("topic '{id}': ignored weak/empty terms {bad:?}"));
            }
            let (except, bad_ex) = compile_terms(t.except_terms.as_deref().unwrap_or(&[]));
            if !bad_ex.is_empty() {
                warnings.push(format!(
                    "topic '{id}': ignored weak/empty exceptTerms {bad_ex:?}"
                ));
            }
            topics.push(Topic {
                id,
                label: t.label.chars().take(80).collect(),
                description: t
                    .description
                    .clone()
                    .unwrap_or_default()
                    .chars()
                    .take(400)
                    .collect(),
                action: Action::parse(t.action.as_deref()),
                scope: Scope::parse(t.scope.as_deref()),
                terms,
                except,
            });
        }
        if topics.is_empty() {
            return Err("the topic catalogue is empty".into());
        }

        let mut exemptions = Vec::new();
        for e in c.exemptions.as_deref().unwrap_or(&[]) {
            match DateTime::parse_from_rfc3339(&e.until) {
                Ok(d) if !e.client_id.trim().is_empty() => exemptions.push(Exemption {
                    client_id: e.client_id.trim().to_string(),
                    topics: e.topics.clone(),
                    until: d.with_timezone(&Utc),
                }),
                // Fail safe: an exemption that cannot be parsed is NOT granted.
                _ => warnings.push(format!(
                    "exemption for '{}' ignored (bad clientId or until)",
                    e.client_id
                )),
            }
            for tid in &e.topics {
                if tid != "*" && !topics.iter().any(|t| &t.id == tid) {
                    warnings.push(format!(
                        "exemption for '{}' names unknown topic '{tid}'",
                        e.client_id
                    ));
                }
            }
        }

        let classifier_mode = match c.classifier_mode.as_deref().unwrap_or("off") {
            "fallback" => ClassifierMode::Fallback,
            "always" => ClassifierMode::Always,
            _ => ClassifierMode::Off,
        };
        if classifier_mode != ClassifierMode::Off && c.classifier_url.is_none() {
            warnings
                .push("classifierMode is on but classifierUrl is missing: tier 2 disabled".into());
        }
        if classifier_mode == ClassifierMode::Off && topics.iter().any(|t| t.terms.is_empty()) {
            warnings.push(
                "some topics have no terms and the classifier is off: they can never match".into(),
            );
        }
        let (unscannable, unscannable_pass) = pass_or(c.unscannable_action.as_deref(), "flag");
        let (streaming, streaming_pass) = pass_or(c.streaming_response_action.as_deref(), "pass");
        let (compressed, compressed_pass) = pass_or(c.compressed_action.as_deref(), "block");
        let llm_status = match c.llm_refusal_status.unwrap_or(403) {
            s @ 400..=499 => s as u32,
            _ => 403,
        };

        Ok(Settings {
            catalog_version: c.catalog_version.clone().unwrap_or_else(|| "1".into()),
            topics,
            exemptions,
            protocol: c.protocol.clone().unwrap_or_else(|| "auto".into()),
            scan_responses: c.scan_responses.unwrap_or(true),
            max_scan_bytes: c.max_scan_bytes.unwrap_or(1_048_576).clamp(1024, 8_388_608) as usize,
            compressed,
            compressed_pass,
            scan_query: c.scan_query_string.unwrap_or(true),
            buffer_mcp_sse: c.buffer_mcp_sse.unwrap_or(true),
            classifier_bearer: c.classifier_auth.as_deref() == Some("bearer"),
            generic_refusal: c.refusal_detail.as_deref() == Some("generic"),
            unscannable,
            unscannable_pass,
            streaming,
            streaming_pass,
            classifier_mode: if c.classifier_url.is_some() { classifier_mode } else { ClassifierMode::Off },
            classifier: c.classifier_url.clone(),
            classifier_protocols: c
                .classifier_protocols
                .clone()
                .unwrap_or_else(|| ["mcp", "a2a", "llm", "http"].iter().map(|s| s.to_string()).collect()),
            classifier_path: c.classifier_path.clone().unwrap_or_else(|| "/chat/completions".into()),
            classifier_model: c.classifier_model.clone().unwrap_or_default(),
            classifier_client_id: c.classifier_client_id.clone().unwrap_or_default(),
            classifier_client_secret: c.classifier_client_secret.clone().unwrap_or_default(),
            classifier_bearer_token: c.classifier_bearer_token.clone().unwrap_or_default(),
            classifier_reasoning: c.classifier_request_style.as_deref() == Some("reasoning"),
            classifier_timeout_ms: c.classifier_timeout_ms.unwrap_or(1500).clamp(200, 10_000) as u64,
            classifier_min_conf: c.classifier_min_confidence.unwrap_or(0.7),
            classifier_max_chars: c.classifier_max_chars.unwrap_or(6000).clamp(500, 50_000) as usize,
            classifier_fail_closed: c.classifier_fail_mode.as_deref() == Some("closed"),
            refusal_message: c.refusal_message.clone().unwrap_or_else(|| {
                "This request was not processed because it touches a topic excluded by the company's acceptable-use policy: {topics}.".into()
            }),
            policy_url: c.policy_url.clone().unwrap_or_default(),
            llm_status,
            emit_violation: c.emit_violation.unwrap_or(true),
            log_matched_term: c.log_matched_term.unwrap_or(false),
            log_client_id: c.log_client_id.clone().unwrap_or_else(|| "plain".into()),
            normalize_vendor: c.normalize_vendor_refusals.unwrap_or(false),
            vendor_markers: c
                .vendor_refusal_markers
                .clone()
                .unwrap_or_else(|| {
                    ["guardrail", "content safety", "model armor", "aidr", "content policy", "violat"]
                        .iter()
                        .map(|s| s.to_string())
                        .collect()
                })
                .into_iter()
                .map(|m| m.to_lowercase())
                .filter(|m| m.len() >= 3)
                .collect(),
            warnings,
        })
    }

    /// Client id as written to evidence lines: plain, pseudonymised (FNV-1a 64, keyed with the
    /// catalogue version; pseudonymisation, NOT anonymisation) or omitted.
    pub fn log_identity(&self, client_id: Option<&str>) -> Option<String> {
        let cid = client_id?;
        match self.log_client_id.as_str() {
            "none" => None,
            "hash" => {
                let mut h: u64 = 0xcbf29ce484222325;
                for b in self.catalog_version.bytes().chain([0u8]).chain(cid.bytes()) {
                    h ^= b as u64;
                    h = h.wrapping_mul(0x100000001b3);
                }
                Some(format!("h:{h:016x}"))
            }
            _ => Some(cid.to_string()),
        }
    }

    /// Exemptions only ever match an authenticated client id and are capped by `until`.
    pub fn exempt(&self, client_id: Option<&str>, topic_id: &str, now: DateTime<Utc>) -> bool {
        let Some(cid) = client_id else { return false };
        self.exemptions.iter().any(|e| {
            e.client_id == cid
                && now < e.until
                && e.topics.iter().any(|t| t == "*" || t == topic_id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(mode: &str) -> Settings {
        let c: Config = serde_json::from_value(serde_json::json!({
            "topics":[{"id":"t","label":"T","terms":["x1"]}], "catalogVersion":"v7", "logClientId": mode})).unwrap();
        Settings::from_config(&c).unwrap()
    }

    #[test]
    fn s01_log_identity_modes() {
        assert_eq!(
            settings("plain").log_identity(Some("hr-bot")).as_deref(),
            Some("hr-bot")
        );
        assert_eq!(settings("none").log_identity(Some("hr-bot")), None);
        let h = settings("hash").log_identity(Some("hr-bot")).unwrap();
        assert!(h.starts_with("h:") && !h.contains("hr-bot"));
        assert_eq!(
            settings("hash").log_identity(Some("hr-bot")).unwrap(),
            h,
            "stable for correlation"
        );
    }

    #[test]
    fn s02_invalid_catalogue_rejected() {
        let dup: Config = serde_json::from_value(serde_json::json!({
            "topics":[{"id":"t","label":"T"},{"id":"t","label":"T2"}]}))
        .unwrap();
        assert!(Settings::from_config(&dup).is_err());
        let empty: Config = serde_json::from_value(serde_json::json!({"topics":[]})).unwrap();
        assert!(Settings::from_config(&empty).is_err());
        let bad_ex: Config = serde_json::from_value(serde_json::json!({
            "topics":[{"id":"t","label":"T","terms":["abc"]}],
            "exemptions":[{"clientId":"a","topics":["t"],"until":"next tuesday"}]}))
        .unwrap();
        let s = Settings::from_config(&bad_ex).unwrap();
        assert!(
            s.exemptions.is_empty(),
            "unparsable exemption is NOT granted"
        );
    }
}
