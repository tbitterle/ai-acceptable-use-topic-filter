use serde::Deserialize;
#[derive(Deserialize, Clone, Debug)]
pub struct Exemptions0Config {
    #[serde(alias = "clientId")]
    pub client_id: String,
    #[serde(alias = "reason")]
    pub reason: Option<String>,
    #[serde(alias = "topics")]
    pub topics: Vec<String>,
    #[serde(alias = "until")]
    pub until: String,
}
#[derive(Deserialize, Clone, Debug)]
pub struct Topics0Config {
    #[serde(alias = "action")]
    pub action: Option<String>,
    #[serde(alias = "description")]
    pub description: Option<String>,
    #[serde(alias = "exceptTerms")]
    pub except_terms: Option<Vec<String>>,
    #[serde(alias = "id")]
    pub id: String,
    #[serde(alias = "label")]
    pub label: String,
    #[serde(alias = "scope")]
    pub scope: Option<String>,
    #[serde(alias = "terms")]
    pub terms: Option<Vec<String>>,
}
#[derive(Deserialize, Clone, Debug)]
pub struct Config {
    #[serde(alias = "bufferMcpSse")]
    pub buffer_mcp_sse: Option<bool>,
    #[serde(alias = "catalogVersion")]
    pub catalog_version: Option<String>,
    #[serde(alias = "catalogueAuthorization")]
    pub catalogue_authorization: Option<String>,
    #[serde(alias = "catalogueMaxStaleSeconds")]
    pub catalogue_max_stale_seconds: Option<i64>,
    #[serde(alias = "catalogueMinTopics")]
    pub catalogue_min_topics: Option<i64>,
    #[serde(alias = "cataloguePath")]
    pub catalogue_path: Option<String>,
    #[serde(alias = "cataloguePollSeconds")]
    pub catalogue_poll_seconds: Option<i64>,
    #[serde(
        alias = "catalogueService",
        default,
        deserialize_with = "pdk::serde::deserialize_service_opt"
    )]
    pub catalogue_service: Option<pdk::hl::Service>,
    #[serde(alias = "catalogueStartup")]
    pub catalogue_startup: Option<String>,
    #[serde(alias = "classifierAuth")]
    pub classifier_auth: Option<String>,
    #[serde(alias = "classifierBearerToken")]
    pub classifier_bearer_token: Option<String>,
    #[serde(alias = "classifierClientId")]
    pub classifier_client_id: Option<String>,
    #[serde(alias = "classifierClientSecret")]
    pub classifier_client_secret: Option<String>,
    #[serde(alias = "classifierFailMode")]
    pub classifier_fail_mode: Option<String>,
    #[serde(alias = "classifierMaxChars")]
    pub classifier_max_chars: Option<i64>,
    #[serde(alias = "classifierMinConfidence")]
    pub classifier_min_confidence: Option<f64>,
    #[serde(alias = "classifierMode")]
    pub classifier_mode: Option<String>,
    #[serde(alias = "classifierModel")]
    pub classifier_model: Option<String>,
    #[serde(alias = "classifierPath")]
    pub classifier_path: Option<String>,
    #[serde(alias = "classifierProtocols")]
    pub classifier_protocols: Option<Vec<String>>,
    #[serde(alias = "classifierRequestStyle")]
    pub classifier_request_style: Option<String>,
    #[serde(alias = "classifierTimeoutMs")]
    pub classifier_timeout_ms: Option<i64>,
    #[serde(
        alias = "classifierUrl",
        default,
        deserialize_with = "pdk::serde::deserialize_service_opt"
    )]
    pub classifier_url: Option<pdk::hl::Service>,
    #[serde(alias = "compressedAction")]
    pub compressed_action: Option<String>,
    #[serde(alias = "emitViolation")]
    pub emit_violation: Option<bool>,
    #[serde(alias = "exemptions")]
    pub exemptions: Option<Vec<Exemptions0Config>>,
    #[serde(alias = "llmRefusalStatus")]
    pub llm_refusal_status: Option<i64>,
    #[serde(alias = "logClientId")]
    pub log_client_id: Option<String>,
    #[serde(alias = "logMatchedTerm")]
    pub log_matched_term: Option<bool>,
    #[serde(alias = "maxScanBytes")]
    pub max_scan_bytes: Option<i64>,
    #[serde(alias = "normalizeVendorRefusals")]
    pub normalize_vendor_refusals: Option<bool>,
    #[serde(alias = "policyUrl")]
    pub policy_url: Option<String>,
    #[serde(alias = "protocol")]
    pub protocol: Option<String>,
    #[serde(alias = "refusalDetail")]
    pub refusal_detail: Option<String>,
    #[serde(alias = "refusalMessage")]
    pub refusal_message: Option<String>,
    #[serde(alias = "scanQueryString")]
    pub scan_query_string: Option<bool>,
    #[serde(alias = "scanResponses")]
    pub scan_responses: Option<bool>,
    #[serde(alias = "streamingResponseAction")]
    pub streaming_response_action: Option<String>,
    #[serde(alias = "topics")]
    pub topics: Option<Vec<Topics0Config>>,
    #[serde(alias = "unscannableAction")]
    pub unscannable_action: Option<String>,
    #[serde(alias = "vendorRefusalMarkers")]
    pub vendor_refusal_markers: Option<Vec<String>>,
}
#[pdk::hl::entrypoint_flex]
fn init(abi: &dyn pdk::flex_abi::api::FlexAbi) -> Result<(), anyhow::Error> {
    let config: Config = serde_json::from_slice(abi.get_configuration()).map_err(|err| {
        anyhow::anyhow!(
            "Failed to parse configuration (value withheld). Cause: {:?} at line {} column {}",
            err.classify(),
            err.line(),
            err.column()
        )
    })?;
    if config.catalogue_service.is_some() {
        let service = config.catalogue_service.unwrap();
        abi.service_create(service)?;
    }
    if config.classifier_url.is_some() {
        let service = config.classifier_url.unwrap();
        abi.service_create(service)?;
    }
    abi.setup()?;
    Ok(())
}
