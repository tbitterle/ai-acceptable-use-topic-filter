// Copyright 2026 The ai-acceptable-use-topic-filter authors. Licensed under Apache-2.0.
//! Central catalogue (v1.1): validation of the remote document, merge with the local topics,
//! and the per-replica state machine (anti-rollback, unchanged detection, staleness, log
//! lines). Everything here is pure: the background task in `lib.rs` only fetches bytes and
//! swaps the compiled settings, so every rule below is unit-testable without a gateway.
//!
//! Merge rule: a local entry can only ADD or TIGHTEN, never weaken a central one.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::json;

use crate::catalog::{Action, Scope};
use crate::generated::config::Config;

/// Remote document caps (a malicious or broken catalogue must not exhaust the replica).
pub const MAX_BYTES: usize = 1_048_576;
pub const MAX_TOPICS: usize = 200;
pub const MAX_TERMS: usize = 5_000;
pub const MAX_TERM_CHARS: usize = 200;
/// A persistent failure is logged once, then at most this often.
pub const REJECT_RELOG_SECONDS: i64 = 60;
pub const DEFAULT_PATH: &str = "/aup-catalogue.json";

/// A topic before term compilation: the form both the local config and the remote document
/// are reduced to, so the merge works on plain data.
#[derive(Clone, Debug, PartialEq)]
pub struct RawTopic {
    pub id: String,
    pub label: String,
    pub description: String,
    pub action: Action,
    pub scope: Scope,
    pub terms: Vec<String>,
    pub except_terms: Vec<String>,
}

impl RawTopic {
    pub fn term_count(&self) -> usize {
        self.terms.len() + self.except_terms.len()
    }
}

/// Effective central-catalogue settings after validation (bad values fall back to defaults and
/// are reported as `config_invalid` by `settings::config_issues`).
#[derive(Clone, Debug)]
pub struct CentralCfg {
    pub path: String,
    pub poll_s: i64,
    pub max_stale_s: i64,
    pub min_topics: usize,
    pub closed: bool,
}

impl CentralCfg {
    /// `None` when no catalogueService is configured (v1.0 behaviour).
    pub fn from_config(c: &Config) -> Option<CentralCfg> {
        c.catalogue_service.as_ref()?;
        let path = c
            .catalogue_path
            .clone()
            .filter(|p| p.starts_with('/'))
            .unwrap_or_else(|| DEFAULT_PATH.to_string());
        Some(CentralCfg {
            path,
            poll_s: c.catalogue_poll_seconds.unwrap_or(60).clamp(5, 86_400),
            max_stale_s: c
                .catalogue_max_stale_seconds
                .unwrap_or(600)
                .clamp(10, 604_800),
            min_topics: c.catalogue_min_topics.unwrap_or(1).clamp(1, 200) as usize,
            closed: c.catalogue_startup.as_deref() == Some("closed"),
        })
    }
}

/// HTTPS is required; plain http is only accepted for loopback hosts (local development).
pub fn service_scheme_ok(scheme: &str, host: &str) -> bool {
    scheme.eq_ignore_ascii_case("https")
        || (scheme.eq_ignore_ascii_case("http")
            && matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1"))
}

/// Full request path: path of the service URL (without trailing slash) + cataloguePath.
pub fn join_path(service_path: &str, catalogue_path: &str) -> String {
    let base = service_path.split('?').next().unwrap_or("");
    format!("{}{}", base.trim_end_matches('/'), catalogue_path)
}

// --------------------------------------------------------------------------------- parsing

#[derive(Deserialize)]
struct DocIn {
    #[serde(rename = "catalogVersion")]
    catalog_version: Option<String>,
    sequence: Option<i64>,
    topics: Option<Vec<TopicIn>>,
}

#[derive(Deserialize)]
struct TopicIn {
    id: Option<String>,
    label: Option<String>,
    description: Option<String>,
    action: Option<String>,
    scope: Option<String>,
    terms: Option<Vec<String>>,
    #[serde(rename = "exceptTerms")]
    except_terms: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Remote {
    pub version: String,
    pub sequence: i64,
    pub topics: Vec<RawTopic>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reject {
    Http(u16),
    Unreachable,
    TooLarge(usize),
    Malformed(&'static str),
    TooFewTopics { got: usize, min: usize },
    TooManyTopics(usize),
    TooManyTerms(usize),
    TermTooLong,
    Rollback { got: i64, last: i64 },
    InvalidTopic(&'static str),
}

impl Reject {
    pub fn reason(&self) -> String {
        match self {
            Reject::Http(c) => format!("http_{c}"),
            Reject::Unreachable => "unreachable".into(),
            Reject::TooLarge(_) => "too_large".into(),
            Reject::Malformed(_) => "malformed".into(),
            Reject::TooFewTopics { .. } => "too_few_topics".into(),
            Reject::TooManyTopics(_) => "too_many_topics".into(),
            Reject::TooManyTerms(_) => "too_many_terms".into(),
            Reject::TermTooLong => "term_too_long".into(),
            Reject::Rollback { .. } => "rollback".into(),
            Reject::InvalidTopic(_) => "invalid_topic".into(),
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Reject::Http(c) => format!("status {c}"),
            Reject::Unreachable => "timeout or connection error".into(),
            Reject::TooLarge(n) => format!("{n} bytes > {MAX_BYTES}"),
            Reject::Malformed(w) | Reject::InvalidTopic(w) => (*w).to_string(),
            Reject::TooFewTopics { got, min } => format!("{got} topics < catalogueMinTopics {min}"),
            Reject::TooManyTopics(n) => format!("{n} topics > {MAX_TOPICS}"),
            Reject::TooManyTerms(n) => format!("{n} terms > {MAX_TERMS}"),
            Reject::TermTooLong => format!("a term is longer than {MAX_TERM_CHARS} characters"),
            Reject::Rollback { got, last } => format!("sequence {got} < last loaded {last}"),
        }
    }
}

fn clean(list: Option<Vec<String>>) -> Vec<String> {
    list.unwrap_or_default()
}

/// Structural validation of the remote document. Order: size, JSON shape, caps, content.
pub fn parse_remote(bytes: &[u8], min_topics: usize) -> Result<Remote, Reject> {
    if bytes.len() > MAX_BYTES {
        return Err(Reject::TooLarge(bytes.len()));
    }
    let doc: DocIn = serde_json::from_slice(bytes)
        .map_err(|_| Reject::Malformed("not a catalogue JSON document"))?;
    let version = doc
        .catalog_version
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty() && v.chars().count() <= 64)
        .ok_or(Reject::Malformed(
            "catalogVersion missing, empty or longer than 64",
        ))?;
    let sequence = doc.sequence.filter(|s| *s >= 0).ok_or(Reject::Malformed(
        "sequence missing or not a non-negative integer",
    ))?;
    let topics_in = doc.topics.ok_or(Reject::Malformed("topics missing"))?;
    if topics_in.len() > MAX_TOPICS {
        return Err(Reject::TooManyTopics(topics_in.len()));
    }
    if topics_in.len() < min_topics {
        return Err(Reject::TooFewTopics {
            got: topics_in.len(),
            min: min_topics,
        });
    }
    let mut total = 0usize;
    for t in &topics_in {
        let n = t.terms.as_ref().map_or(0, Vec::len) + t.except_terms.as_ref().map_or(0, Vec::len);
        total += n;
        if total > MAX_TERMS {
            return Err(Reject::TooManyTerms(total));
        }
        if t.terms
            .iter()
            .chain(t.except_terms.iter())
            .flatten()
            .any(|x| x.chars().count() > MAX_TERM_CHARS)
        {
            return Err(Reject::TermTooLong);
        }
    }
    let mut seen = HashSet::new();
    let mut topics = Vec::with_capacity(topics_in.len());
    for t in topics_in {
        let id =
            t.id.map(|i| i.trim().to_string())
                .filter(|i| !i.is_empty())
                .ok_or(Reject::InvalidTopic("topic without id"))?;
        if !seen.insert(id.clone()) {
            return Err(Reject::InvalidTopic("duplicate topic id"));
        }
        let label = t
            .label
            .filter(|l| !l.trim().is_empty())
            .ok_or(Reject::InvalidTopic("topic without label"))?;
        let action = match t.action.as_deref() {
            None | Some("block") => Action::Block,
            Some("flag") => Action::Flag,
            Some("log") => Action::Log,
            Some(_) => return Err(Reject::InvalidTopic("unknown action")),
        };
        let scope = match t.scope.as_deref() {
            None | Some("both") => Scope::Both,
            Some("request") => Scope::Request,
            Some("response") => Scope::Response,
            Some(_) => return Err(Reject::InvalidTopic("unknown scope")),
        };
        topics.push(RawTopic {
            id,
            label: label.chars().take(80).collect(),
            description: t
                .description
                .unwrap_or_default()
                .chars()
                .take(400)
                .collect(),
            action,
            scope,
            terms: clean(t.terms),
            except_terms: clean(t.except_terms),
        });
    }
    Ok(Remote {
        version,
        sequence,
        topics,
    })
}

// ------------------------------------------------------------------------------------ merge

#[derive(Clone, Debug, PartialEq)]
pub struct MergeWarning {
    pub topic: String,
    pub kind: &'static str,
    pub detail: String,
}

fn name(a: Action) -> &'static str {
    match a {
        Action::Block => "block",
        Action::Flag => "flag",
        Action::Log => "log",
    }
}

fn union_terms(a: &[String], b: &[String]) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for t in a.iter().chain(b.iter()) {
        let key = t.trim().to_lowercase();
        if !key.is_empty() && seen.insert(key) {
            out.push(t.trim().to_string());
        }
    }
    out
}

/// Local entries add or tighten; they never weaken a central topic.
pub fn merge(remote: &[RawTopic], local: &[RawTopic]) -> (Vec<RawTopic>, Vec<MergeWarning>) {
    let mut warnings = Vec::new();
    let mut out: Vec<RawTopic> = Vec::with_capacity(remote.len() + local.len());
    for r in remote {
        let Some(l) = local.iter().find(|l| l.id == r.id) else {
            out.push(r.clone());
            continue;
        };
        if !l.except_terms.is_empty() {
            warnings.push(MergeWarning {
                topic: r.id.clone(),
                kind: "except_terms_ignored",
                detail: format!(
                    "{} local exceptTerms ignored: exceptions weaken a central topic, add them to the central catalogue",
                    l.except_terms.len()
                ),
            });
        }
        let action = if l.action.rank() > r.action.rank() {
            l.action
        } else {
            r.action
        };
        if l.action.rank() < r.action.rank() {
            warnings.push(MergeWarning {
                topic: r.id.clone(),
                kind: "action_weaker_ignored",
                detail: format!(
                    "local action {} is weaker than central {}: central kept",
                    name(l.action),
                    name(r.action)
                ),
            });
        }
        // Scope can only widen: request + response = both.
        let scope = if l.scope == r.scope {
            r.scope
        } else {
            Scope::Both
        };
        if r.scope == Scope::Both && l.scope != Scope::Both {
            warnings.push(MergeWarning {
                topic: r.id.clone(),
                kind: "scope_narrower_ignored",
                detail: "local scope is narrower than central: central kept".into(),
            });
        }
        out.push(RawTopic {
            id: r.id.clone(),
            // The central definition wins (label and description also feed tier 2).
            label: r.label.clone(),
            description: r.description.clone(),
            action,
            scope,
            terms: union_terms(&r.terms, &l.terms),
            except_terms: r.except_terms.clone(),
        });
    }
    for l in local {
        if !remote.iter().any(|r| r.id == l.id) {
            out.push(l.clone());
        }
    }
    (out, warnings)
}

// ----------------------------------------------------------------------------------- state

#[derive(Debug, Default)]
pub struct State {
    pub last_seq: Option<i64>,
    pub last_hash: Option<u64>,
    pub ok_at: Option<i64>,
    pub started_at: i64,
    /// `remote:<catalogVersion>#<sequence>` of the catalogue in force; `None` before the first load.
    pub remote_label: Option<String>,
    pub topic_ids: Vec<String>,
    stale_logged_at: Option<i64>,
    last_reject: Option<(String, i64)>,
}

impl State {
    pub fn new(now: i64) -> State {
        State {
            started_at: now,
            ..State::default()
        }
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub merged: Vec<RawTopic>,
    pub version: String,
    pub sequence: i64,
    pub topics: usize,
    pub terms: usize,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub warnings: Vec<MergeWarning>,
}

#[derive(Debug)]
pub enum Outcome {
    Unchanged,
    #[allow(dead_code)] // inspected by the unit tests; production only needs the log lines
    Rejected(Reject),
    Loaded(Box<Loaded>),
}

#[derive(Debug)]
pub struct Step {
    pub outcome: Outcome,
    pub log: Vec<String>,
}

pub fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Evidence `catalog` value.
pub fn evidence_label(remote: Option<&str>, local_version: &str) -> String {
    format!("{}+local:{local_version}", remote.unwrap_or("remote:none"))
}

pub fn line_loaded(l: &Loaded) -> String {
    json!({"event":"catalogue_loaded","catalogVersion":l.version,"sequence":l.sequence,
           "topics":l.topics,"terms":l.terms,"added":l.added,"removed":l.removed})
    .to_string()
}

pub fn line_rejected(r: &Reject, last_good: Option<&str>) -> String {
    json!({"event":"catalogue_rejected","reason":r.reason(),"detail":r.detail(),
           "lastGood":last_good})
    .to_string()
}

pub fn line_stale(age_s: i64, max_s: i64, last_good: Option<&str>) -> String {
    json!({"event":"catalogue_stale","ageSeconds":age_s,"maxStaleSeconds":max_s,
           "lastGood":last_good,"enforcing":last_good.unwrap_or("local topics only")})
    .to_string()
}

pub fn line_merge_warning(w: &MergeWarning) -> String {
    json!({"event":"catalogue_merge_warning","topic":w.topic,"kind":w.kind,"detail":w.detail})
        .to_string()
}

impl State {
    fn reject(&mut self, r: Reject, now: i64) -> Step {
        let reason = r.reason();
        let log = match &self.last_reject {
            Some((prev, at)) if *prev == reason && now - at < REJECT_RELOG_SECONDS => vec![],
            _ => {
                self.last_reject = Some((reason, now));
                vec![line_rejected(&r, self.remote_label.as_deref())]
            }
        };
        Step {
            outcome: Outcome::Rejected(r),
            log,
        }
    }

    /// Process one fetch result. `fetched` is `Err(reject)` for transport errors / non-2xx.
    pub fn handle(
        &mut self,
        fetched: Result<&[u8], Reject>,
        min_topics: usize,
        local: &[RawTopic],
        now: i64,
    ) -> Step {
        let bytes = match fetched {
            Ok(b) => b,
            Err(r) => return self.reject(r, now),
        };
        if bytes.len() > MAX_BYTES {
            return self.reject(Reject::TooLarge(bytes.len()), now);
        }
        let hash = fnv(bytes);
        if self.last_hash == Some(hash) {
            // Same document as the catalogue in force: no recompile, no log noise.
            self.ok_at = Some(now);
            self.stale_logged_at = None;
            self.last_reject = None;
            return Step {
                outcome: Outcome::Unchanged,
                log: vec![],
            };
        }
        let remote = match parse_remote(bytes, min_topics) {
            Ok(r) => r,
            Err(r) => return self.reject(r, now),
        };
        if let Some(last) = self.last_seq {
            if remote.sequence < last {
                return self.reject(
                    Reject::Rollback {
                        got: remote.sequence,
                        last,
                    },
                    now,
                );
            }
        }
        let (merged, warnings) = merge(&remote.topics, local);
        let ids: Vec<String> = merged.iter().map(|t| t.id.clone()).collect();
        let added: Vec<String> = ids
            .iter()
            .filter(|i| !self.topic_ids.contains(i))
            .cloned()
            .collect();
        let removed: Vec<String> = self
            .topic_ids
            .iter()
            .filter(|i| !ids.contains(i))
            .cloned()
            .collect();
        let loaded = Loaded {
            topics: merged.len(),
            terms: merged.iter().map(RawTopic::term_count).sum(),
            merged,
            version: remote.version.clone(),
            sequence: remote.sequence,
            added,
            removed,
            warnings,
        };
        self.last_seq = Some(remote.sequence);
        self.last_hash = Some(hash);
        self.ok_at = Some(now);
        self.stale_logged_at = None;
        self.last_reject = None;
        self.remote_label = Some(format!("remote:{}#{}", remote.version, remote.sequence));
        self.topic_ids = ids;
        let mut log = vec![line_loaded(&loaded)];
        log.extend(loaded.warnings.iter().map(line_merge_warning));
        Step {
            outcome: Outcome::Loaded(Box::new(loaded)),
            log,
        }
    }

    /// `catalogue_stale` once the last successful refresh is older than `max_stale_s`;
    /// repeated at most once per `max_stale_s`. The last good catalogue stays enforced.
    pub fn stale_line(&mut self, now: i64, max_stale_s: i64) -> Option<String> {
        let base = self.ok_at.unwrap_or(self.started_at);
        let age = now - base;
        if age <= max_stale_s {
            return None;
        }
        if let Some(at) = self.stale_logged_at {
            if now - at < max_stale_s {
                return None;
            }
        }
        self.stale_logged_at = Some(now);
        Some(line_stale(age, max_stale_s, self.remote_label.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(id: &str, action: Action, terms: &[&str]) -> RawTopic {
        RawTopic {
            id: id.into(),
            label: format!("{id} label"),
            description: format!("{id} description"),
            action,
            scope: Scope::Both,
            terms: terms.iter().map(|s| s.to_string()).collect(),
            except_terms: vec![],
        }
    }

    fn doc(version: &str, seq: i64, topics: serde_json::Value) -> Vec<u8> {
        json!({"catalogVersion":version,"sequence":seq,"topics":topics})
            .to_string()
            .into_bytes()
    }

    fn two() -> serde_json::Value {
        json!([{"id":"weapons_war","label":"W","terms":["bomb","gewehr*"]},
               {"id":"adult","label":"A","action":"flag","terms":["porn*"]}])
    }

    // ------------------------------------------------------------------ merge rules (M)
    #[test]
    fn m01_topic_only_in_remote_or_local_is_included_as_is() {
        let (m, w) = merge(
            &[rt("r", Action::Block, &["a1"])],
            &[rt("l", Action::Log, &["b1"])],
        );
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].id, "r");
        assert_eq!(m[1], rt("l", Action::Log, &["b1"]));
        assert!(w.is_empty());
    }

    #[test]
    fn m02_same_id_terms_are_unioned_without_duplicates() {
        let (m, _) = merge(
            &[rt("t", Action::Block, &["alpha", "Beta"])],
            &[rt("t", Action::Block, &["beta", "gamma"])],
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].terms, vec!["alpha", "Beta", "gamma"]);
    }

    #[test]
    fn m03_action_is_the_stricter_one() {
        let (m, w) = merge(
            &[rt("t", Action::Log, &["x1"])],
            &[rt("t", Action::Block, &[])],
        );
        assert_eq!(m[0].action, Action::Block, "local tightens log -> block");
        assert!(w.is_empty());
        let (m, _) = merge(
            &[rt("t", Action::Flag, &[])],
            &[rt("t", Action::Block, &[])],
        );
        assert_eq!(m[0].action, Action::Block);
        let (m, _) = merge(&[rt("t", Action::Log, &[])], &[rt("t", Action::Flag, &[])]);
        assert_eq!(m[0].action, Action::Flag);
    }

    #[test]
    fn m04_local_action_weaker_keeps_remote_and_warns() {
        let (m, w) = merge(
            &[rt("t", Action::Block, &["x1"])],
            &[rt("t", Action::Log, &[])],
        );
        assert_eq!(m[0].action, Action::Block, "never weaken");
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].kind, "action_weaker_ignored");
        let (m, w) = merge(&[rt("t", Action::Flag, &[])], &[rt("t", Action::Log, &[])]);
        assert_eq!(m[0].action, Action::Flag);
        assert_eq!(w[0].kind, "action_weaker_ignored");
    }

    #[test]
    fn m05_label_and_description_come_from_remote() {
        let mut l = rt("t", Action::Block, &[]);
        l.label = "local label".into();
        l.description = "local description".into();
        let (m, _) = merge(&[rt("t", Action::Block, &[])], &[l]);
        assert_eq!(m[0].label, "t label");
        assert_eq!(m[0].description, "t description");
    }

    #[test]
    fn m06_local_except_terms_on_remote_topic_are_ignored_with_warning() {
        let mut l = rt("t", Action::Block, &[]);
        l.except_terms = vec!["drug discovery".into()];
        let (m, w) = merge(&[rt("t", Action::Block, &["drug*"])], &[l]);
        assert!(m[0].except_terms.is_empty());
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].kind, "except_terms_ignored");
    }

    #[test]
    fn m07_remote_except_terms_are_kept() {
        let mut r = rt("t", Action::Block, &["drug*"]);
        r.except_terms = vec!["drug discovery".into()];
        let (m, w) = merge(&[r], &[rt("t", Action::Block, &["narcotic"])]);
        assert_eq!(m[0].except_terms, vec!["drug discovery"]);
        assert!(w.is_empty());
    }

    #[test]
    fn m08_local_only_topic_keeps_its_own_except_terms() {
        let mut l = rt("mine", Action::Block, &["falcon*"]);
        l.except_terms = vec!["falcon crest".into()];
        let (m, w) = merge(&[rt("r", Action::Block, &[])], &[l]);
        assert_eq!(m[1].except_terms, vec!["falcon crest"]);
        assert!(w.is_empty());
    }

    #[test]
    fn m09_scope_can_only_widen() {
        let mut l = rt("t", Action::Block, &[]);
        l.scope = Scope::Request;
        let (m, w) = merge(&[rt("t", Action::Block, &[])], &[l.clone()]);
        assert_eq!(m[0].scope, Scope::Both, "central both stays both");
        assert_eq!(w[0].kind, "scope_narrower_ignored");
        let mut r = rt("t", Action::Block, &[]);
        r.scope = Scope::Response;
        let (m, w) = merge(&[r], &[l]);
        assert_eq!(m[0].scope, Scope::Both, "request + response = both");
        assert!(w.is_empty());
    }

    // --------------------------------------------------------------- parse + safeguards (S)
    #[test]
    fn s01_valid_document_parses() {
        let r = parse_remote(&doc("corp-1", 42, two()), 1).unwrap();
        assert_eq!(
            (r.version.as_str(), r.sequence, r.topics.len()),
            ("corp-1", 42, 2)
        );
        assert_eq!(r.topics[1].action, Action::Flag);
    }

    #[test]
    fn s02_never_empty_guard() {
        let e = parse_remote(&doc("v", 1, json!([])), 1).unwrap_err();
        assert_eq!(e.reason(), "too_few_topics");
        let e = parse_remote(&doc("v", 1, two()), 3).unwrap_err();
        assert_eq!(e, Reject::TooFewTopics { got: 2, min: 3 });
    }

    #[test]
    fn s03_malformed_documents_are_rejected() {
        for bad in [
            &b"not json"[..],
            br#"{"catalogVersion":"v","topics":[]}"#, // no sequence
            br#"{"sequence":1,"topics":[]}"#,         // no version
            br#"{"catalogVersion":"v","sequence":1}"#, // no topics
            br#"{"catalogVersion":"v","sequence":-1,"topics":[]}"#,
            br#"{"catalogVersion":"v","sequence":"7","topics":[]}"#,
            b"[]",
            b"",
        ] {
            assert_eq!(parse_remote(bad, 1).unwrap_err().reason(), "malformed");
        }
    }

    #[test]
    fn s04_invalid_topics_are_rejected() {
        for (t, why) in [
            (json!([{"label":"x"}]), "topic without id"),
            (json!([{"id":"a"}]), "topic without label"),
            (
                json!([{"id":"a","label":"x"},{"id":"a","label":"y"}]),
                "duplicate topic id",
            ),
            (
                json!([{"id":"a","label":"x","action":"drop"}]),
                "unknown action",
            ),
            (
                json!([{"id":"a","label":"x","scope":"everywhere"}]),
                "unknown scope",
            ),
        ] {
            let e = parse_remote(&doc("v", 1, t), 1).unwrap_err();
            assert_eq!(
                (e.reason().as_str(), e.detail().as_str()),
                ("invalid_topic", why)
            );
        }
    }

    #[test]
    fn s05_size_and_complexity_caps() {
        let big = vec![b' '; MAX_BYTES + 1];
        assert_eq!(parse_remote(&big, 1).unwrap_err().reason(), "too_large");
        let many: Vec<_> = (0..=MAX_TOPICS)
            .map(|i| json!({"id":format!("t{i}"),"label":"x"}))
            .collect();
        assert_eq!(
            parse_remote(&doc("v", 1, json!(many)), 1)
                .unwrap_err()
                .reason(),
            "too_many_topics"
        );
        let terms: Vec<String> = (0..=MAX_TERMS).map(|i| format!("term{i}")).collect();
        assert_eq!(
            parse_remote(
                &doc("v", 1, json!([{"id":"a","label":"x","terms":terms}])),
                1
            )
            .unwrap_err()
            .reason(),
            "too_many_terms"
        );
        let exact: Vec<String> = (0..MAX_TERMS).map(|i| format!("term{i}")).collect();
        assert!(parse_remote(
            &doc("v", 1, json!([{"id":"a","label":"x","terms":exact}])),
            1
        )
        .is_ok());
        let long = "x".repeat(MAX_TERM_CHARS + 1);
        assert_eq!(
            parse_remote(
                &doc("v", 1, json!([{"id":"a","label":"x","terms":[long]}])),
                1
            )
            .unwrap_err()
            .reason(),
            "term_too_long"
        );
        let ok = "x".repeat(MAX_TERM_CHARS);
        assert!(parse_remote(
            &doc("v", 1, json!([{"id":"a","label":"x","exceptTerms":[ok]}])),
            1
        )
        .is_ok());
        // except terms count against the cap and the length limit too
        let long_ex = "y".repeat(MAX_TERM_CHARS + 1);
        assert_eq!(
            parse_remote(
                &doc(
                    "v",
                    1,
                    json!([{"id":"a","label":"x","exceptTerms":[long_ex]}])
                ),
                1
            )
            .unwrap_err()
            .reason(),
            "term_too_long"
        );
    }

    #[test]
    fn s06_anti_rollback_per_replica() {
        let mut st = State::new(0);
        let a = doc("v", 5, two());
        assert!(matches!(
            st.handle(Ok(&a), 1, &[], 10).outcome,
            Outcome::Loaded(_)
        ));
        let old = doc("v-old", 4, two());
        let s = st.handle(Ok(&old), 1, &[], 20);
        assert!(matches!(
            &s.outcome,
            Outcome::Rejected(Reject::Rollback { got: 4, last: 5 })
        ));
        assert!(s.log[0].contains("catalogue_rejected") && s.log[0].contains("rollback"));
        // equal sequence with different content is allowed (>=)
        let same_seq = doc("v-fix", 5, json!([{"id":"x","label":"X","terms":["xx"]}]));
        assert!(matches!(
            st.handle(Ok(&same_seq), 1, &[], 30).outcome,
            Outcome::Loaded(_)
        ));
        // and a higher one too
        let next = doc("v6", 6, two());
        assert!(matches!(
            st.handle(Ok(&next), 1, &[], 40).outcome,
            Outcome::Loaded(_)
        ));
    }

    #[test]
    fn s07_unchanged_document_is_silent() {
        let mut st = State::new(0);
        let a = doc("v", 1, two());
        assert!(!st.handle(Ok(&a), 1, &[], 10).log.is_empty());
        let s = st.handle(Ok(&a), 1, &[], 20);
        assert!(matches!(s.outcome, Outcome::Unchanged));
        assert!(s.log.is_empty(), "no log noise");
        assert_eq!(
            st.ok_at,
            Some(20),
            "an unchanged fetch still counts as a successful refresh"
        );
    }

    #[test]
    fn s08_transport_errors_are_rejected_and_last_good_label_is_logged() {
        let mut st = State::new(0);
        st.handle(Ok(&doc("v", 3, two())), 1, &[], 10);
        for (r, reason) in [
            (Reject::Http(401), "http_401"),
            (Reject::Http(503), "http_503"),
            (Reject::Unreachable, "unreachable"),
        ] {
            let s = st.handle(Err(r), 1, &[], 100 + reason.len() as i64 * 100);
            assert!(matches!(s.outcome, Outcome::Rejected(_)));
            assert!(
                s.log[0].contains(reason) && s.log[0].contains("remote:v#3"),
                "{}",
                s.log[0]
            );
        }
        assert_eq!(
            st.remote_label.as_deref(),
            Some("remote:v#3"),
            "last good kept"
        );
    }

    #[test]
    fn s09_rejection_log_is_deduplicated_but_repeats() {
        let mut st = State::new(0);
        assert_eq!(st.handle(Err(Reject::Http(503)), 1, &[], 10).log.len(), 1);
        assert!(st.handle(Err(Reject::Http(503)), 1, &[], 15).log.is_empty());
        assert_eq!(
            st.handle(Err(Reject::Http(401)), 1, &[], 16).log.len(),
            1,
            "a different reason logs at once"
        );
        assert_eq!(
            st.handle(Err(Reject::Http(401)), 1, &[], 16 + REJECT_RELOG_SECONDS)
                .log
                .len(),
            1,
            "the same reason repeats after the relog interval"
        );
    }

    #[test]
    fn s10_oversize_body_is_rejected_before_parsing() {
        let mut st = State::new(0);
        let big = vec![b'{'; MAX_BYTES + 5];
        let s = st.handle(Ok(&big), 1, &[], 1);
        assert!(matches!(s.outcome, Outcome::Rejected(Reject::TooLarge(_))));
    }

    #[test]
    fn s11_rejected_document_does_not_replace_last_good() {
        let mut st = State::new(0);
        st.handle(Ok(&doc("v", 1, two())), 1, &[], 5);
        let hash = st.last_hash;
        st.handle(Ok(b"{broken"), 1, &[], 6);
        st.handle(Ok(&doc("v", 2, json!([]))), 1, &[], 7);
        assert_eq!(st.last_hash, hash);
        assert_eq!(st.last_seq, Some(1));
        assert_eq!(st.topic_ids, vec!["weapons_war", "adult"]);
    }

    #[test]
    fn s12_transport_error_keeps_last_good_and_the_same_document_is_unchanged_after() {
        let mut st = State::new(0);
        let a = doc("v", 1, two());
        st.handle(Ok(&a), 1, &[], 5);
        st.handle(Err(Reject::Http(503)), 1, &[], 6);
        assert_eq!(st.topic_ids, vec!["weapons_war", "adult"]);
        assert!(matches!(
            st.handle(Ok(&a), 1, &[], 7).outcome,
            Outcome::Unchanged
        ));
    }

    // ------------------------------------------------------------------ log lines (L)
    #[test]
    fn l01_catalogue_loaded_line_lists_added_and_removed() {
        let mut st = State::new(0);
        let s = st.handle(Ok(&doc("v1", 1, two())), 1, &[], 5);
        let v: serde_json::Value = serde_json::from_str(&s.log[0]).unwrap();
        assert_eq!(v["event"], "catalogue_loaded");
        assert_eq!(
            (v["catalogVersion"].as_str(), v["sequence"].as_i64()),
            (Some("v1"), Some(1))
        );
        assert_eq!(
            (v["topics"].as_u64(), v["terms"].as_u64()),
            (Some(2), Some(3))
        );
        assert_eq!(v["added"], json!(["weapons_war", "adult"]));
        assert_eq!(v["removed"], json!([]));
        let next = doc(
            "v2",
            2,
            json!([{"id":"weapons_war","label":"W","terms":["bomb"]},{"id":"falcon","label":"F","terms":["project falcon*"]}]),
        );
        let s = st.handle(Ok(&next), 1, &[], 9);
        let v: serde_json::Value = serde_json::from_str(&s.log[0]).unwrap();
        assert_eq!(v["added"], json!(["falcon"]));
        assert_eq!(v["removed"], json!(["adult"]));
    }

    #[test]
    fn l02_catalogue_rejected_line_has_reason_detail_and_last_good() {
        let l = line_rejected(&Reject::Rollback { got: 1, last: 9 }, Some("remote:v#9"));
        let v: serde_json::Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["event"], "catalogue_rejected");
        assert_eq!(v["reason"], "rollback");
        assert!(v["detail"].as_str().unwrap().contains("1 < last loaded 9"));
        assert_eq!(v["lastGood"], "remote:v#9");
        let none: serde_json::Value =
            serde_json::from_str(&line_rejected(&Reject::Unreachable, None)).unwrap();
        assert!(none["lastGood"].is_null());
    }

    #[test]
    fn l03_catalogue_stale_after_max_stale_and_repeats_slowly() {
        let mut st = State::new(0);
        st.handle(Ok(&doc("v", 1, two())), 1, &[], 100);
        assert!(st.stale_line(100 + 600, 600).is_none(), "not yet");
        let l = st.stale_line(100 + 601, 600).expect("stale");
        let v: serde_json::Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["event"], "catalogue_stale");
        assert_eq!(v["lastGood"], "remote:v#1");
        assert!(st.stale_line(100 + 700, 600).is_none(), "once per window");
        assert!(
            st.stale_line(100 + 601 + 600, 600).is_some(),
            "repeats after a window"
        );
        // a successful refresh resets it
        st.handle(Ok(&doc("v", 1, two())), 1, &[], 2000);
        assert!(st.stale_line(2100, 600).is_none());
    }

    #[test]
    fn l04_stale_before_first_load_counts_from_start() {
        let mut st = State::new(50);
        assert!(st.stale_line(50 + 600, 600).is_none());
        let l = st.stale_line(50 + 601, 600).unwrap();
        assert!(l.contains("local topics only"));
    }

    #[test]
    fn l05_merge_warning_lines_are_emitted_on_load() {
        let mut local = rt("weapons_war", Action::Log, &["falcon"]);
        local.except_terms = vec!["falcon crest".into()];
        let mut st = State::new(0);
        let s = st.handle(Ok(&doc("v", 1, two())), 1, &[local], 5);
        let warns: Vec<&String> = s
            .log
            .iter()
            .filter(|l| l.contains("catalogue_merge_warning"))
            .collect();
        assert_eq!(warns.len(), 2, "except terms + weaker action");
        assert!(warns.iter().any(|l| l.contains("except_terms_ignored")));
        assert!(warns.iter().any(|l| l.contains("action_weaker_ignored")));
        let Outcome::Loaded(l) = s.outcome else {
            panic!()
        };
        let w = l.merged.iter().find(|t| t.id == "weapons_war").unwrap();
        assert_eq!(w.action, Action::Block);
        assert!(w.terms.contains(&"falcon".to_string()) && w.terms.contains(&"bomb".to_string()));
    }

    #[test]
    fn l06_evidence_label() {
        assert_eq!(
            evidence_label(Some("remote:corp-1#42"), "2026-12"),
            "remote:corp-1#42+local:2026-12"
        );
        assert_eq!(evidence_label(None, "1"), "remote:none+local:1");
    }

    // ------------------------------------------------------------------- config helpers
    #[test]
    fn c01_https_required_except_loopback() {
        assert!(service_scheme_ok("https", "catalogue.example.com"));
        assert!(!service_scheme_ok("http", "catalogue.example.com"));
        assert!(service_scheme_ok("http", "localhost"));
        assert!(service_scheme_ok("http", "127.0.0.1"));
        assert!(!service_scheme_ok("ftp", "localhost"));
    }

    #[test]
    fn c02_join_path() {
        assert_eq!(join_path("/", "/aup-catalogue.json"), "/aup-catalogue.json");
        assert_eq!(join_path("", "/v1"), "/v1");
        assert_eq!(
            join_path("/api/platform/x/api/", "/v1"),
            "/api/platform/x/api/v1"
        );
        assert_eq!(join_path("/base?x=1", "/v1"), "/base/v1");
    }
}
