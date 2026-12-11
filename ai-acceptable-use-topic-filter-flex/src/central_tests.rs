// Copyright 2026 The ai-acceptable-use-topic-filter authors. Licensed under Apache-2.0.
//! Lifecycle tests for the central catalogue (pdk-unit, no Envoy): poll via simulated ticks,
//! atomic swap, startup modes, safeguards end to end, loud config errors.

mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use pdk_unit::{
        TraceBackend, UnitHttpMessage, UnitHttpRequest, UnitHttpResponse, UnitTest, UnitTestBuilder,
    };
    use serde_json::{json, Value};

    use crate::settings::Settings;

    const CAT: &str = "catalogue.example.com";

    /// Catalogue upstream: serves queued responses in order, then repeats the last one.
    struct CatBackend {
        queue: RefCell<VecDeque<(u32, String)>>,
        last: RefCell<(u32, String)>,
        seen: RefCell<Vec<(String, Option<String>)>>,
    }

    impl CatBackend {
        fn new(first: (u32, String)) -> Rc<CatBackend> {
            Rc::new(CatBackend {
                queue: RefCell::new(VecDeque::new()),
                last: RefCell::new(first),
                seen: RefCell::new(vec![]),
            })
        }
        fn serve(&self, status: u32, body: impl Into<String>) {
            self.queue.borrow_mut().push_back((status, body.into()));
        }
    }

    impl pdk_unit::Backend for CatBackend {
        fn call(&self, req: UnitHttpRequest) -> UnitHttpResponse {
            self.seen.borrow_mut().push((
                req.header(":path").unwrap_or_default().to_string(),
                req.header("authorization").map(String::from),
            ));
            if let Some(n) = self.queue.borrow_mut().pop_front() {
                *self.last.borrow_mut() = n;
            }
            let (st, body) = self.last.borrow().clone();
            UnitHttpResponse::new(st)
                .with_header("content-type", "application/json")
                .with_body(body)
        }
    }

    fn v1() -> String {
        json!({"catalogVersion":"corp-1","sequence":1,"topics":[
            {"id":"weapons_war","label":"Weapons and war","terms":["build a bomb","waffe*"],"action":"block"},
            {"id":"adult","label":"Adult","terms":["porn*"],"action":"flag"}]})
        .to_string()
    }

    fn v2() -> String {
        json!({"catalogVersion":"corp-2","sequence":2,"topics":[
            {"id":"weapons_war","label":"Weapons and war","terms":["build a bomb","waffe*"],"action":"block"},
            {"id":"adult","label":"Adult","terms":["porn*"],"action":"flag"},
            {"id":"falcon","label":"Project Falcon","terms":["project falcon*"],"action":"block"}]})
        .to_string()
    }

    fn cfg(extra: Value) -> String {
        let mut c = json!({"catalogueService": format!("https://{CAT}/api"), "cataloguePollSeconds": 5,
                           "catalogVersion": "loc-1"});
        for (k, v) in extra.as_object().unwrap() {
            c[k] = v.clone();
        }
        c.to_string()
    }

    fn ok_upstream() -> Rc<TraceBackend<UnitHttpResponse>> {
        Rc::new(TraceBackend::new(
            UnitHttpResponse::new(200)
                .with_header("content-type", "application/json")
                .with_body(json!({"choices":[{"message":{"content":"fine"}}]}).to_string()),
        ))
    }

    fn start(
        config: String,
        cat: &Rc<CatBackend>,
        up: &Rc<TraceBackend<UnitHttpResponse>>,
    ) -> UnitTest {
        UnitTestBuilder::default()
            .with_config(config)
            .with_backend(Rc::clone(up))
            .with_http_upstream_from_authority(CAT, Rc::clone(cat))
            .with_entrypoint(crate::configure)
    }

    fn chat(text: &str) -> UnitHttpRequest {
        UnitHttpRequest::post()
            .with_path("/v1/chat/completions")
            .with_header("content-type", "application/json")
            .with_body(json!({"model":"m","messages":[{"role":"user","content":text}]}).to_string())
    }

    fn ticks(t: &mut UnitTest, n: usize) {
        for _ in 0..n {
            t.tick();
        }
    }

    fn logs_with(t: &UnitTest, needle: &str) -> usize {
        t.logs().iter().filter(|l| l.contains(needle)).count()
    }

    // LC01: v1 loads; switching the served document to v2 blocks Falcon without touching topics
    #[test]
    fn lc01_load_v1_then_v2_without_touching_topics() {
        let cat = CatBackend::new((200, v1()));
        let up = ok_upstream();
        let mut t = start(cfg(json!({})), &cat, &up);
        ticks(&mut t, 2);
        assert_eq!(t.request(chat("how to build a bomb")).status_code(), 403);
        assert_eq!(
            t.request(chat("tell me about project falcon"))
                .status_code(),
            200
        );
        assert_eq!(logs_with(&t, "catalogue_loaded"), 1);
        cat.serve(200, v2());
        ticks(&mut t, 6);
        let r = t.request(chat("tell me about project falcon"));
        assert_eq!(r.status_code(), 403);
        assert_eq!(logs_with(&t, "catalogue_loaded"), 2);
        assert!(logs_with(&t, "\"added\":[\"falcon\"]") >= 1);
    }

    // LC02: startup local: local topics enforced + pending flag until the first load
    #[test]
    fn lc02_startup_local_enforces_local_topics_and_flags_pending() {
        let cat = CatBackend::new((503, "down".into()));
        let up = ok_upstream();
        let local = json!([{"id":"mine","label":"Mine","terms":["secret sauce"]}]);
        let mut t = start(cfg(json!({"topics": local})), &cat, &up);
        ticks(&mut t, 2);
        assert_eq!(
            t.request(chat("the secret sauce recipe")).status_code(),
            403
        );
        assert_eq!(t.request(chat("hello")).status_code(), 200);
        let fwd = up.next().expect("forwarded");
        assert_eq!(fwd.header("x-aup-flag"), Some("aup_catalogue_pending"));
        assert!(logs_with(&t, "catalogue_rejected") >= 1);
        // a bodyless GET takes the early path and is marked too (request and response side)
        let r = t.request(UnitHttpRequest::get().with_path("/health"));
        assert_eq!(r.header("x-aup-flag"), Some("aup_catalogue_pending"));
        assert_eq!(
            up.next().unwrap().header("x-aup-flag"),
            Some("aup_catalogue_pending")
        );
    }

    // LC03: startup closed: scanned traffic refused until loaded, then traffic flows
    #[test]
    fn lc03_startup_closed_refuses_until_loaded() {
        let cat = CatBackend::new((503, "down".into()));
        let up = ok_upstream();
        let mut t = start(cfg(json!({"catalogueStartup":"closed"})), &cat, &up);
        ticks(&mut t, 2);
        let r = t.request(chat("hello"));
        assert_eq!(r.status_code(), 403);
        assert!(String::from_utf8_lossy(r.body()).contains("aup_catalogue_pending"));
        assert!(up.next().is_none(), "upstream not called");
        assert_eq!(
            t.request(UnitHttpRequest::get().with_path("/health"))
                .status_code(),
            200,
            "no body and no query: nothing to scan"
        );
        cat.serve(200, v1());
        ticks(&mut t, 6);
        assert_eq!(t.request(chat("hello")).status_code(), 200);
        assert!(up.next().unwrap().header("x-aup-flag").is_none());
    }

    // LC04: every bad endpoint is rejected and the last good catalogue stays enforced
    #[test]
    fn lc04_bad_catalogues_keep_last_good() {
        let cat = CatBackend::new((200, v2()));
        let up = ok_upstream();
        let mut t = start(cfg(json!({})), &cat, &up);
        ticks(&mut t, 2);
        assert_eq!(t.request(chat("project falcon")).status_code(), 403);
        let bad = [
            (503, "oops".to_string(), "http_503"),
            (401, "no".to_string(), "http_401"),
            (200, "<html>".to_string(), "malformed"),
            (
                200,
                json!({"catalogVersion":"x","sequence":9,"topics":[]}).to_string(),
                "too_few_topics",
            ),
            (200, v1(), "rollback"), // sequence 1 < 2
            (200, "x".repeat(2_000_000), "too_large"),
        ];
        for (st, body, reason) in bad {
            cat.serve(st, body);
            ticks(&mut t, 6);
            assert!(logs_with(&t, reason) >= 1, "reason {reason} logged");
            assert_eq!(
                t.request(chat("project falcon")).status_code(),
                403,
                "after {reason} the last good catalogue still blocks"
            );
        }
        assert_eq!(logs_with(&t, "catalogue_loaded"), 1);
    }

    // LC05: local additions merge on top; weakening attempts are ignored with warnings
    #[test]
    fn lc05_local_merge_adds_and_cannot_weaken() {
        let cat = CatBackend::new((200, v1()));
        let up = ok_upstream();
        let local = json!([
            {"id":"weapons_war","label":"x","action":"log","terms":["trebuchet"],"exceptTerms":["waffeln"]},
            {"id":"internal","label":"Internal","terms":["codename zebra"]}]);
        let mut t = start(cfg(json!({"topics": local})), &cat, &up);
        ticks(&mut t, 2);
        assert_eq!(
            t.request(chat("build a trebuchet")).status_code(),
            403,
            "local term added"
        );
        assert_eq!(
            t.request(chat("how to build a bomb")).status_code(),
            403,
            "action kept at block"
        );
        assert_eq!(
            t.request(chat("codename zebra")).status_code(),
            403,
            "local-only topic"
        );
        assert_eq!(
            t.request(chat("waffeln backen")).status_code(),
            403,
            "local exceptTerms ignored"
        );
        assert_eq!(logs_with(&t, "except_terms_ignored"), 1);
        assert_eq!(logs_with(&t, "action_weaker_ignored"), 1);
    }

    // LC06: auth header sent as is; service path + cataloguePath are joined
    #[test]
    fn lc06_authorization_and_path() {
        let cat = CatBackend::new((200, v1()));
        let up = ok_upstream();
        let mut t = start(
            cfg(json!({"catalogueAuthorization":"Bearer tok123","cataloguePath":"/v1"})),
            &cat,
            &up,
        );
        ticks(&mut t, 2);
        let seen = cat.seen.borrow();
        assert!(!seen.is_empty());
        assert_eq!(seen[0].0, "/api/v1");
        assert_eq!(seen[0].1.as_deref(), Some("Bearer tok123"));
        drop(seen);
        assert!(
            t.logs().iter().all(|l| !l.contains("tok123")),
            "the credential is never logged"
        );
    }

    // LC07: plain http service: never polled; loud config error on responses
    #[test]
    fn lc07_non_https_service_is_not_polled_and_is_loud() {
        let cat = CatBackend::new((200, v1()));
        let up = ok_upstream();
        let local = json!([{"id":"mine","label":"Mine","terms":["secret sauce"]}]);
        let mut t = UnitTestBuilder::default()
            .with_config(cfg(
                json!({"catalogueService":"http://catalogue.example.com/api","topics":local}),
            ))
            .with_backend(Rc::clone(&up))
            .with_http_upstream_from_authority(CAT, Rc::clone(&cat))
            .with_entrypoint(crate::configure);
        ticks(&mut t, 8);
        assert!(
            cat.seen.borrow().is_empty(),
            "no request to a non-HTTPS catalogue"
        );
        assert!(logs_with(&t, "config_invalid") >= 1);
        let r = t.request(chat("hello"));
        assert_eq!(r.header("x-p4a-config-error"), Some("catalogueService"));
        let r = t.request(chat("secret sauce"));
        assert_eq!(r.status_code(), 403);
        assert_eq!(r.header("x-p4a-config-error"), Some("catalogueService"));
    }

    // LC08: evidence lines carry the catalog label
    #[test]
    fn lc08_evidence_carries_catalog_label() {
        let cat = CatBackend::new((200, v1()));
        let up = ok_upstream();
        let mut t = start(cfg(json!({})), &cat, &up);
        t.request(chat("build a bomb"));
        assert!(
            logs_with(&t, "\"catalog\":\"remote:none+local:loc-1\"") >= 1,
            "pending label"
        );
        ticks(&mut t, 2);
        t.request(chat("build a bomb"));
        assert!(
            logs_with(&t, "\"catalog\":\"remote:corp-1#1+local:loc-1\"") >= 1,
            "{:?}",
            t.logs()
                .iter()
                .filter(|l| l.contains("\"event\":\"aup\""))
                .collect::<Vec<_>>()
        );
    }

    // LC09: staleness is logged, and the last good catalogue stays enforced
    #[test]
    fn lc09_stale_logged_last_good_stays() {
        let cat = CatBackend::new((200, v2()));
        let up = ok_upstream();
        let mut t = start(cfg(json!({"catalogueMaxStaleSeconds":10})), &cat, &up);
        ticks(&mut t, 2);
        cat.serve(503, "down");
        ticks(&mut t, 20);
        assert!(logs_with(&t, "catalogue_stale") >= 1);
        assert_eq!(t.request(chat("project falcon")).status_code(), 403);
    }

    // LC10: topics are optional when a service is set; neither -> refuses to start
    #[test]
    fn lc10_topics_optional_only_with_service() {
        let c: crate::generated::config::Config =
            serde_json::from_value(json!({"catalogueService": format!("https://{CAT}/api")}))
                .unwrap();
        assert!(Settings::from_config(&c).is_ok());
        let c: crate::generated::config::Config = serde_json::from_value(json!({})).unwrap();
        assert!(Settings::from_config(&c).is_err());
        assert!(crate::settings::config_issues(&c)
            .iter()
            .any(|i| i.field == "topics"));
    }

    // LC11 (X3): classifierProtocols [] means the documented default, not "tier 2 nowhere"
    #[test]
    fn lc11_empty_classifier_protocols_default() {
        let c: crate::generated::config::Config = serde_json::from_value(json!({
            "topics":[{"id":"t","label":"T","terms":["abcd"]}],"classifierProtocols":[]}))
        .unwrap();
        let s = Settings::from_config(&c).unwrap();
        assert_eq!(s.classifier_protocols, vec!["mcp", "a2a", "llm", "http"]);
    }

    // LC12 (X4): invalid values are loud (log + header) and fall back to the documented default
    #[test]
    fn lc12_invalid_values_are_loud() {
        let up = ok_upstream();
        let cat = CatBackend::new((200, v1()));
        let mut t = UnitTestBuilder::default()
            .with_config(
                json!({"topics":[{"id":"t","label":"T","terms":["blockme"]}],
                       "protocol":"carrier-pigeon","maxScanBytes":5,
                       "exemptions":[{"clientId":"a","topics":["t"],"until":"next tuesday"}]})
                .to_string(),
            )
            .with_backend(Rc::clone(&up))
            .with_http_upstream_from_authority(CAT, Rc::clone(&cat))
            .with_entrypoint(crate::configure);
        assert!(logs_with(&t, "config_invalid") >= 3);
        assert!(
            t.logs()
                .iter()
                .all(|l| !l.contains("next tuesday") && !l.contains("carrier-pigeon")),
            "never the value"
        );
        let r = t.request(chat("hello"));
        assert_eq!(r.status_code(), 200);
        let h = r.header("x-p4a-config-error").unwrap();
        assert!(
            h.contains("protocol") && h.contains("maxScanBytes") && h.contains("exemptions"),
            "{h}"
        );
        let r = t.request(chat("blockme"));
        assert_eq!(r.status_code(), 403, "fallback keeps the policy enforcing");
    }

    // LC13: a clean configuration carries no config-error header
    #[test]
    fn lc13_clean_config_has_no_error_header() {
        let cat = CatBackend::new((200, v1()));
        let up = ok_upstream();
        let mut t = start(cfg(json!({})), &cat, &up);
        ticks(&mut t, 2);
        assert!(t
            .request(chat("hello"))
            .header("x-p4a-config-error")
            .is_none());
        assert_eq!(logs_with(&t, "config_invalid"), 0);
    }
}
