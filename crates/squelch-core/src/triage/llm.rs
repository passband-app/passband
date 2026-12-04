//! Shared provider plumbing for both triage stages (Anthropic Messages API +
//! OpenAI Chat Completions): wire types, retry policy, paid-response usage,
//! refusal/permanent-failure classification, [`classify_llm`], and the shared
//! [`LlmOutcome`]/[`classify_into`] verdict shape. Each stage owns only its
//! system prompt, fenced user message, schema, and verdict validation.
//! REDACTION: never log email bodies, subjects, the API key, or raw bodies.

use crate::config::Stage2Provider;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Anthropic Messages API endpoint.
pub const API_URL: &str = "https://api.anthropic.com/v1/messages";
/// OpenAI Chat Completions API endpoint.
pub const OPENAI_API_URL: &str = "https://api.openai.com/v1/chat/completions";
/// Pinned Anthropic API version header value.
const API_VERSION: &str = "2023-06-01";
/// The header a Bifrost gateway reads the per-tenant VIRTUAL KEY from.
///
/// Anthropic's own API takes the credential in `x-api-key`, and the gateway
/// does NOT read that header at all: with only `x-api-key` set it answers 401
/// "virtual key is required. Provide a virtual key via the x-bf-vk header",
/// i.e. it sees no key whatsoever. Sending the value in BOTH is what lets one
/// request shape serve a direct Anthropic endpoint and a fronting gateway,
/// which matters because self-host talks straight to Anthropic while every
/// hosted tenant goes through the gateway.
const GATEWAY_VK_HEADER: &str = "x-bf-vk";
/// Default max_tokens. The verdict itself is a compact JSON object, but on a
/// reasoning model THINKING TOKENS BILL AGAINST THIS CEILING TOO, and thinking
/// runs before the first output byte: a budget sized for the JSON alone
/// truncates every call before the verdict is ever written. Truncation returns
/// reported usage to the caller, which owns any subsequent repair attempt.
pub const MAX_TOKENS: u32 = 8_000;

/// Retry policy for retryable statuses (429 / 5xx / 529): the value every
/// BATCH pass uses, and [`LlmRequest::max_tries`]'s only sane default. Public
/// because a caller that wants a different one has to be able to say "the usual
/// number" without knowing what it is.
pub const MAX_TRIES: u32 = 3;
pub const BACKOFF_CAP: Duration = Duration::from_secs(60);

/// The URL for a provider's production endpoint.
pub fn provider_url(provider: Stage2Provider) -> &'static str {
    match provider {
        Stage2Provider::Anthropic => API_URL,
        Stage2Provider::OpenAI => OPENAI_API_URL,
    }
}

/// A single LLM classification request, shared by both stages. `system` must be
/// the stage's STATIC prompt (identical bytes every call, so prompt caching can
/// apply); `user` is the stage's fenced TRUSTED/UNTRUSTED message. `model` is
/// written verbatim into the request.
pub struct LlmRequest<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub user: &'a str,
    pub schema: serde_json::Value,
    /// Reasoning depth, sent as `output_config.effort` on the Anthropic wire.
    /// This is the ONLY axis separating the two stages now that both run the
    /// same model: Stage-1 thinks briefly over a compact row, Stage-2 thinks
    /// hard over a fully contextualized one. `None` omits the field entirely,
    /// which is what a model without effort support requires.
    pub effort: Option<&'a str>,
    /// How many attempts a RETRYABLE status (429 / 5xx / 529) gets before the
    /// call gives up. [`MAX_TRIES`] for every batch pass; `1` means ONE
    /// attempt, no backoff, and a 429 comes straight back as a failure.
    ///
    /// It is a per-request field rather than a constant because latency budget
    /// is a property of the CALLER, not of the provider. A pass grinding a
    /// queue can afford to sleep 60s and retry; the notify fast lane
    /// (docs/NOTIFY.md §11.5) is a user waiting for their phone to buzz, and
    /// the deliberate lane behind it IS its retry, so a second attempt there
    /// buys nothing and costs the whole window.
    pub max_tries: u32,
    /// The output ceiling for this one call. `None` is [`MAX_TOKENS`], which
    /// every classifier uses; a caller whose answer grows with its input (the
    /// translator, whose output is as long as the mail) sizes its own.
    pub max_tokens: Option<u32>,
    /// Send `thinking: {"type": "disabled"}` on the Anthropic wire. `false`
    /// (every classifier) omits the field, which on the current models means
    /// ADAPTIVE thinking at the default effort. Only a caller whose task is
    /// not reasoning (the translator) and whose model accepts the explicit
    /// off switch sets it: Sonnet 5 does, while Sonnet 5.5, Opus 5.5 and the
    /// Fable family answer it with a 400. Ignored on the OpenAI wire.
    pub disable_thinking: bool,
}

/// The outcome of a single LLM call, generic over the verdict `T`. Every stage
/// and extractor shares this one shape: [`classify_llm`] yields
/// `LlmOutcome<String>` (the raw JSON verdict text) and [`classify_into`] turns
/// that into the caller's own parsed type, so the Refused/Failed halves are
/// never re-declared per stage.
#[derive(Debug)]
pub enum LlmOutcome<T> {
    /// The model's verdict + usage.
    Ok(T, Option<Usage>),
    /// The model declined (`stop_reason == "refusal"` / OpenAI `refusal` field).
    Refused(Option<Usage>),
    /// A permanent (non-retryable, e.g. 400/401/truncation/parse) failure.
    /// Carries a redacted error type and any provider-reported usage.
    Failed(String, Option<Usage>),
}

impl<T> LlmOutcome<T> {
    /// None means the provider did not report usage, not that the call was free.
    pub fn usage(&self) -> Option<Usage> {
        match self {
            Self::Ok(_, usage) | Self::Refused(usage) | Self::Failed(_, usage) => *usage,
        }
    }
}

/// A redacted classification error (transport / retry-exhaustion). Never carries
/// a body or key.
#[derive(Debug)]
pub struct ClassifyError {
    /// A short, redacted description (status code / error type only).
    pub kind: String,
    /// Whether this was a retryable class that exhausted its budget (vs. a hard
    /// transport error). Informational only.
    pub retryable: bool,
    /// The `retry-after` the provider sent with the status that exhausted the
    /// retries (a 429, a 529 or any 5xx saying when to come back), so a caller that
    /// retries no further itself can wait exactly that long instead of a
    /// fixed cooldown. `None` when the provider named no time.
    pub retry_after: Option<Duration>,
}

impl std::fmt::Display for ClassifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "classify error: {} (retryable={})",
            self.kind, self.retryable
        )
    }
}

/// Classify one email against the configured provider, returning the model's raw
/// JSON verdict text for the caller to parse and validate. Both providers consume
/// the IDENTICAL system prompt, fenced user message, and output schema.
///
/// Retry policy: 429 (honors `retry-after`) and 529/5xx retry with exponential
/// backoff (60s cap, [`LlmRequest::max_tries`] attempts, [`MAX_TRIES`] for every
/// batch pass); 400/401 are permanent. Truncation is not retried internally.
/// Every paid response returns its usage
/// to the caller; repair turns belong to the caller's explicit budget.
pub async fn classify_llm(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    provider: Stage2Provider,
    req: &LlmRequest<'_>,
) -> std::result::Result<LlmOutcome<String>, ClassifyError> {
    dispatch(http, url, api_key, provider, req, None, None).await
}

/// [`classify_llm`] with the request's own timeout, for a caller whose
/// deadline may run past the shared client's (the access check under a long
/// `fast_timeout_secs`); see [`classify_agent_step`] for why the client's
/// must not cut it first.
pub async fn classify_llm_within(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    provider: Stage2Provider,
    req: &LlmRequest<'_>,
    request_timeout: Duration,
) -> std::result::Result<LlmOutcome<String>, ClassifyError> {
    dispatch(
        http,
        url,
        api_key,
        provider,
        req,
        None,
        Some(request_timeout),
    )
    .await
}

async fn dispatch(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    provider: Stage2Provider,
    req: &LlmRequest<'_>,
    submission: Option<&ToolSubmission<'_>>,
    request_timeout: Option<Duration>,
) -> std::result::Result<LlmOutcome<String>, ClassifyError> {
    match provider {
        Stage2Provider::Anthropic => {
            classify_anthropic(http, url, api_key, req, submission, request_timeout)
                .await
                .map(|(outcome, _)| outcome)
        }
        Stage2Provider::OpenAI => classify_openai(http, url, api_key, req, request_timeout).await,
    }
}

/// The answer arrives as the input of a client tool rather than through
/// `output_config.format`: the agent step (whose schema is past the strict
/// grammar's limits) and any request carrying a SERVER tool. A server tool's
/// answer cites what it read, and citations and `output_config.format` are
/// rejected together, so a request that searches the web cannot ask for a
/// strict JSON body; it asks for this call instead, and the caller validates
/// what comes back exactly as it would a JSON body.
pub struct ToolSubmission<'a> {
    pub name: &'a str,
    pub description: &'a str,
    /// Anthropic server tools sent beside the submission tool (the web search
    /// tool, for the sender research). Empty for the agent step.
    pub server_tools: &'a [serde_json::Value],
    /// The failure kinds for an answer that never called the tool, and for
    /// one that called it wrongly. Each caller's own, so one feature's
    /// failures never read as another's.
    pub missing_kind: &'a str,
    pub invalid_kind: &'a str,
}

const AGENT_SUBMISSION: ToolSubmission<'static> = ToolSubmission {
    name: AGENT_SUBMISSION_TOOL,
    description: "Submit the next investigation step using the supplied schema.",
    server_tools: &[],
    missing_kind: "missing_agent_submission",
    invalid_kind: "invalid_agent_submission",
};

/// One call with server tools, and how many web searches the provider says it
/// ran (`usage.server_tool_use.web_search_requests`; zero when unreported).
/// Searches are billed per request, beside the tokens.
#[derive(Debug)]
pub struct ServerToolOutcome {
    pub outcome: LlmOutcome<String>,
    pub web_search_requests: u64,
    /// Every URL the searches returned ([`web_search_result_urls`]).
    pub result_urls: Vec<String>,
}

/// The failure kind of a server-tool request on a wire that has none.
pub const SERVER_TOOLS_UNSUPPORTED: &str = "server_tools_unsupported";

/// [`classify_agent_step`]'s shape with Anthropic server tools beside the
/// submission tool. ANTHROPIC WIRE ONLY: the OpenAI transport has no such
/// tools, so it answers [`SERVER_TOOLS_UNSUPPORTED`] WITHOUT a request, and
/// the caller records the feature as unavailable rather than failed. A
/// gateway that refuses the tool answers a 4xx, which comes back as the usual
/// permanent failure ([`is_config_failure`]).
pub async fn classify_with_server_tools(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    provider: Stage2Provider,
    req: &LlmRequest<'_>,
    submission: &ToolSubmission<'_>,
    request_timeout: Duration,
) -> std::result::Result<ServerToolOutcome, ClassifyError> {
    match provider {
        Stage2Provider::Anthropic => {
            let (outcome, server) = classify_anthropic(
                http,
                url,
                api_key,
                req,
                Some(submission),
                Some(request_timeout),
            )
            .await?;
            Ok(ServerToolOutcome {
                outcome,
                web_search_requests: server.web_search_requests,
                result_urls: server.result_urls,
            })
        }
        Stage2Provider::OpenAI => Ok(ServerToolOutcome {
            outcome: LlmOutcome::Failed(SERVER_TOOLS_UNSUPPORTED.into(), None),
            web_search_requests: 0,
            result_urls: Vec::new(),
        }),
    }
}

/// One agent turn. `request_timeout` is this request's own, overriding the
/// client's: the engine's shared client is sized for a Gmail fetch (180 s),
/// and a turn the operator allowed to run longer would otherwise be cut by
/// the client, as a `transport` failure that stands the whole account off,
/// rather than at the turn's deadline as the job's own timeout. The caller
/// wraps the turn in that deadline; this one is the backstop behind it.
///
/// The investigation schema exceeds Anthropic's strict grammar complexity
/// limits, so the agent step is submitted through a native tool instead of
/// `output_config.format`. The tool is NOT forced: Claude Opus 5.5 (and every
/// model after it) answers `tool_choice: tool`/`any` with a 400, so the
/// request sends `auto` and the system prompt tells the model to answer only
/// by calling the tool. A turn that comes back without the call is
/// `missing_agent_submission`, which the agent already spends a repair turn
/// on; it still parses and validates every step before a decision can commit.
/// Other classifiers and the OpenAI transport keep their strict JSON schemas.
pub async fn classify_agent_step(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    provider: Stage2Provider,
    req: &LlmRequest<'_>,
    request_timeout: Duration,
) -> std::result::Result<LlmOutcome<String>, ClassifyError> {
    dispatch(
        http,
        url,
        api_key,
        provider,
        req,
        Some(&AGENT_SUBMISSION),
        Some(request_timeout),
    )
    .await
}

/// The request's own timeout where the caller set one (an agent turn, see
/// [`classify_agent_step`]); the client's otherwise.
fn with_timeout(
    req: reqwest::RequestBuilder,
    timeout: Option<Duration>,
) -> reqwest::RequestBuilder {
    match timeout {
        Some(timeout) => req.timeout(timeout),
        None => req,
    }
}

const AGENT_SUBMISSION_TOOL: &str = "submit_triage_step";

/// A safety-classifier refusal of THIS content, from either lane. Retrying
/// one re-buys the same refusal, thinking tokens included, so the worker
/// fails the row once instead of walking `max_attempts`; the row stays
/// inspectable and can be retried by hand.
pub fn is_content_refusal(kind: &str) -> bool {
    matches!(kind, "agent_refused" | "access_refused")
}

/// [`classify_llm`] plus the verdict parse: deserialize the raw text into `T`,
/// then hand it to `finish` for the caller's own validation/repackaging (its
/// `Err` is a redacted failure kind). Refusals and permanent failures pass
/// through untouched, and a malformed verdict becomes `Failed("json_parse")` —
/// the shape every stage and extractor shares.
pub async fn classify_into<T, U>(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    provider: Stage2Provider,
    req: &LlmRequest<'_>,
    finish: impl FnOnce(T) -> std::result::Result<U, String>,
) -> std::result::Result<LlmOutcome<U>, ClassifyError>
where
    T: serde::de::DeserializeOwned,
{
    let raw = classify_llm(http, url, api_key, provider, req).await?;
    Ok(match raw {
        LlmOutcome::Ok(text, usage) => match serde_json::from_str::<T>(&text) {
            Ok(parsed) => match finish(parsed) {
                Ok(value) => LlmOutcome::Ok(value, usage),
                Err(kind) => LlmOutcome::Failed(kind, usage),
            },
            Err(_) => LlmOutcome::Failed("json_parse".into(), usage),
        },
        LlmOutcome::Refused(usage) => LlmOutcome::Refused(usage),
        LlmOutcome::Failed(kind, usage) => LlmOutcome::Failed(kind, usage),
    })
}

/// Emit a stage's/extractor's production `classify`: the delegation to its own
/// `classify_at` at the RESOLVED endpoint — [`crate::config::ResolvedLlm::url`],
/// which is [`provider_url`] unless the operator routed the Anthropic wire
/// through a gateway. Identical for all four call sites, so it is written once.
/// Leading doc attributes are forwarded.
macro_rules! classify_entrypoint {
    ($(#[$attr:meta])* $cfg:ty, $input:ty, $outcome:ty $(,)?) => {
        $(#[$attr])*
        pub async fn classify(
            http: &reqwest::Client,
            url: &str,
            api_key: &str,
            cfg: &$cfg,
            provider: $crate::config::Stage2Provider,
            input: &$input,
        ) -> std::result::Result<$outcome, $crate::triage::llm::ClassifyError> {
            classify_at(http, url, api_key, cfg, provider, input).await
        }
    };
}
pub(crate) use classify_entrypoint;

#[derive(Debug, Serialize)]
struct MessagesRequest<'a> {
    model: &'a str,
    max_tokens: u32,
    system: Vec<SystemBlock<'a>>,
    messages: Vec<RequestMessage<'a>>,
    output_config: OutputConfig<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<ThinkingConfig>,
}

/// The request's `thinking` block. Only the explicit off switch is ever sent;
/// leaving the field out keeps the model's default.
#[derive(Debug, Serialize)]
struct ThinkingConfig {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Debug, Serialize)]
struct SystemBlock<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_control: Option<CacheControl>,
}

/// The system block's cache marker. `ttl` is the ONE-HOUR duration, not the
/// 5-minute default, and that is a measured choice: on the 5-minute TTL the
/// prefix (system prompt plus the step schema, ~6.6k tokens) missed on 48% of
/// steady-state triage calls, because a mailbox's arrivals are minutes to
/// hours apart. A miss re-writes the whole prefix at 1.25x input price; the
/// 1-hour write costs 2x but happens a few times a day instead of every other
/// call, and it was 31% of the triage bill. Anthropic reports the split in
/// `usage.cache_creation` so [`Usage::cache_creation`] can prove the field
/// survived a fronting gateway (an integration that drops it silently falls
/// back to 5 minutes, and `ephemeral_1h_input_tokens` stays at zero).
#[derive(Debug, Serialize)]
struct CacheControl {
    #[serde(rename = "type")]
    kind: &'static str,
    ttl: &'static str,
}
const CACHE_TTL: &str = "1h";

#[derive(Debug, Serialize)]
struct RequestMessage<'a> {
    role: &'static str,
    content: &'a str,
}

#[derive(Debug, Serialize)]
struct OutputConfig<'a> {
    format: OutputFormat,
    /// Omitted when the configured model has no effort support; sending it to
    /// such a model is a 400, so absence has to stay expressible.
    #[serde(skip_serializing_if = "Option::is_none")]
    effort: Option<&'a str>,
}

#[derive(Debug, Serialize)]
struct OutputFormat {
    #[serde(rename = "type")]
    kind: &'static str,
    schema: serde_json::Value,
}

// ---- OpenAI Chat Completions wire types -----------------------------------

#[derive(Debug, Serialize)]
struct OpenAiRequest<'a> {
    model: &'a str,
    messages: Vec<OpenAiMessage<'a>>,
    max_completion_tokens: u32,
    response_format: OpenAiResponseFormat,
}

#[derive(Debug, Serialize)]
struct OpenAiMessage<'a> {
    role: &'static str,
    content: &'a str,
}

#[derive(Debug, Serialize)]
struct OpenAiResponseFormat {
    #[serde(rename = "type")]
    kind: &'static str,
    json_schema: OpenAiJsonSchema,
}

#[derive(Debug, Serialize)]
struct OpenAiJsonSchema {
    name: &'static str,
    strict: bool,
    schema: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct OpenAiResponse {
    #[serde(default)]
    choices: Vec<OpenAiChoice>,
    #[serde(default)]
    usage: Option<OpenAiUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    #[serde(default)]
    finish_reason: Option<String>,
    #[serde(default)]
    message: Option<OpenAiChoiceMessage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoiceMessage {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    refusal: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAiUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
    #[serde(default)]
    prompt_tokens_details: Option<OpenAiPromptDetails>,
}

#[derive(Debug, Deserialize)]
struct OpenAiPromptDetails {
    #[serde(default)]
    cached_tokens: u64,
}

impl OpenAiUsage {
    /// OpenAI's `prompt_tokens` INCLUDES the cached prefix, reported again in
    /// `prompt_tokens_details.cached_tokens`. Split it the Anthropic way, so
    /// `input_tokens` is the uncached remainder everywhere and a cached read is
    /// priced as one. The wire reports no cache writes; the ledger records zero.
    fn into_usage(self) -> Usage {
        let cached = self
            .prompt_tokens_details
            .map(|details| details.cached_tokens)
            .unwrap_or(0)
            .min(self.prompt_tokens);
        Usage {
            input_tokens: self.prompt_tokens - cached,
            output_tokens: self.completion_tokens,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: cached,
            cache_creation: None,
        }
    }
}

/// The subset of the Anthropic response we consume. `usage` is read raw so
/// the server-tool count (`server_tool_use.web_search_requests`) can be taken
/// beside the token split [`Usage`] keeps.
#[derive(Debug, Deserialize)]
struct MessagesResponse {
    #[serde(default)]
    content: Vec<ContentBlock>,
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    usage: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct ContentBlock {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    input: Option<serde_json::Value>,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
    /// A `web_search_tool_result` block's results: a list of
    /// `web_search_result` objects on success, one error object otherwise.
    #[serde(default)]
    content: Option<serde_json::Value>,
}

/// The URLs the provider's web searches actually returned, in order and
/// without repeats. What a caller may accept as a source: a URL the model
/// writes that no search returned is one it made up.
fn web_search_result_urls(content: &[ContentBlock]) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for block in content
        .iter()
        .filter(|b| b.kind == "web_search_tool_result")
    {
        let Some(serde_json::Value::Array(results)) = &block.content else {
            continue;
        };
        for url in results
            .iter()
            .filter_map(|r| r.get("url").and_then(serde_json::Value::as_str))
        {
            if !urls.iter().any(|u| u == url) {
                urls.push(url.to_string());
            }
        }
    }
    urls
}

/// Token usage — numbers are fine to log. Requests set `cache_control:
/// ephemeral` on the system block, so Anthropic reports the prompt split three
/// ways: `input_tokens` is the UNCACHED remainder only, with cache writes and
/// reads in their own fields — dropping them under-reports the ledger.
#[derive(Debug, Clone, Copy, serde::Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
    /// `cache_creation_input_tokens` split by TTL. Not a ledger column: it
    /// rides along in each run's metadata so an operator can confirm from the
    /// stored usage that the 1-hour TTL ([`CacheControl`]) reached the provider.
    /// Absent when the provider (or a gateway in front of it) did not report it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation: Option<CacheCreationBreakdown>,
}

#[derive(Debug, Clone, Copy, serde::Serialize, Deserialize)]
pub struct CacheCreationBreakdown {
    #[serde(default)]
    pub ephemeral_5m_input_tokens: u64,
    #[serde(default)]
    pub ephemeral_1h_input_tokens: u64,
}

/// The ledger records exactly the split the API reports, so a usage block maps
/// field-for-field onto the store's bump-usage argument.
impl From<Usage> for crate::store::UsageTokens {
    fn from(u: Usage) -> Self {
        Self {
            input: u.input_tokens,
            output: u.output_tokens,
            cache_creation: u.cache_creation_input_tokens,
            cache_read: u.cache_read_input_tokens,
        }
    }
}

async fn classify_anthropic(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    req: &LlmRequest<'_>,
    submission: Option<&ToolSubmission<'_>>,
    request_timeout: Option<Duration>,
) -> std::result::Result<(LlmOutcome<String>, ServerToolUse), ClassifyError> {
    let max_tokens = req.max_tokens.unwrap_or(MAX_TOKENS);

    let body = MessagesRequest {
        model: req.model,
        max_tokens,
        system: vec![SystemBlock {
            kind: "text",
            text: req.system,
            cache_control: Some(CacheControl {
                kind: "ephemeral",
                ttl: CACHE_TTL,
            }),
        }],
        messages: vec![RequestMessage {
            role: "user",
            content: req.user,
        }],
        output_config: OutputConfig {
            format: OutputFormat {
                kind: "json_schema",
                schema: req.schema.clone(),
            },
            effort: req.effort,
        },
        thinking: req
            .disable_thinking
            .then_some(ThinkingConfig { kind: "disabled" }),
    };

    let mut body = serde_json::to_value(body).map_err(|_| ClassifyError {
        kind: "request_encode".into(),
        retryable: false,
        retry_after: None,
    })?;
    if let Some(submission) = submission {
        body["output_config"]
            .as_object_mut()
            .expect("output config object")
            .remove("format");
        let mut tools = vec![serde_json::json!({
            "name": submission.name,
            "description": submission.description,
            "input_schema": req.schema,
        })];
        tools.extend(submission.server_tools.iter().cloned());
        body["tools"] = serde_json::Value::Array(tools);
        body["tool_choice"] = serde_json::json!({
            "type": "auto", "disable_parallel_tool_use": true,
        });
    }

    let build = || {
        let req = with_timeout(http.post(url), request_timeout)
            .header("x-api-key", api_key)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json");
        // See GATEWAY_VK_HEADER: a fronting gateway ignores `x-api-key`
        // entirely, so the credential has to ride this header too or every
        // hosted call 401s. Only when a gateway is actually in front —
        // Anthropic has no use for it, and a credential should not be
        // copied into extra headers on a request that does not need it.
        let req = if is_gateway_url(url) {
            req.header(GATEWAY_VK_HEADER, api_key)
        } else {
            req
        };
        req.json(&body)
    };
    let parsed: MessagesResponse = match send_with_retry(build, req.max_tries).await? {
        SendOk::Body(b) => b,
        SendOk::PermanentFailure(kind) => {
            return Ok((LlmOutcome::Failed(kind, None), ServerToolUse::default()));
        }
    };

    let searches = parsed
        .usage
        .as_ref()
        .and_then(|u| u.pointer("/server_tool_use/web_search_requests"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let usage = parsed
        .usage
        .and_then(|u| serde_json::from_value::<Usage>(u).ok());
    let server = ServerToolUse {
        web_search_requests: searches,
        result_urls: web_search_result_urls(&parsed.content),
    };
    let outcome = anthropic_outcome(
        &parsed.content,
        parsed.stop_reason.as_deref(),
        usage,
        submission,
    );
    Ok((outcome, server))
}

/// What the provider's own tools did on one call.
#[derive(Debug, Default)]
struct ServerToolUse {
    web_search_requests: u64,
    result_urls: Vec<String>,
}

/// Read the verdict out of an Anthropic response: the text block, or the one
/// submission call.
fn anthropic_outcome(
    content: &[ContentBlock],
    stop_reason: Option<&str>,
    usage: Option<Usage>,
    submission: Option<&ToolSubmission<'_>>,
) -> LlmOutcome<String> {
    match stop_reason {
        Some("refusal") => return LlmOutcome::Refused(usage),
        Some("max_tokens") => {
            return LlmOutcome::Failed("max_tokens_truncation".into(), usage);
        }
        // The server-side tool loop ran out of iterations before the model
        // answered. Not resumed: one bounded call is the whole budget.
        Some("pause_turn") => return LlmOutcome::Failed("pause_turn".into(), usage),
        _ => {}
    }

    if let Some(submission) = submission {
        // `server_tool_use` blocks are the provider's own calls (the web
        // searches), not an answer; only a client `tool_use` is.
        let mut calls = content.iter().filter(|block| block.kind == "tool_use");
        let Some(call) = calls.next() else {
            return LlmOutcome::Failed(submission.missing_kind.into(), usage);
        };
        if stop_reason != Some("tool_use")
            || calls.next().is_some()
            || call.name.as_deref() != Some(submission.name)
            || !call
                .input
                .as_ref()
                .is_some_and(serde_json::Value::is_object)
        {
            return LlmOutcome::Failed(submission.invalid_kind.into(), usage);
        }
        return LlmOutcome::Ok(call.input.as_ref().unwrap().to_string(), usage);
    }

    let text = content
        .iter()
        .find(|b| b.kind == "text")
        .and_then(|b| b.text.as_deref());
    match text {
        Some(t) => LlmOutcome::Ok(t.to_string(), usage),
        None => LlmOutcome::Failed("no_text_block".into(), usage),
    }
}

async fn classify_openai(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    req: &LlmRequest<'_>,
    request_timeout: Option<Duration>,
) -> std::result::Result<LlmOutcome<String>, ClassifyError> {
    let max_completion_tokens = req.max_tokens.unwrap_or(MAX_TOKENS);

    let body = OpenAiRequest {
        model: req.model,
        messages: vec![
            OpenAiMessage {
                role: "system",
                content: req.system,
            },
            OpenAiMessage {
                role: "user",
                content: req.user,
            },
        ],
        max_completion_tokens,
        response_format: OpenAiResponseFormat {
            kind: "json_schema",
            json_schema: OpenAiJsonSchema {
                name: "triage",
                strict: true,
                schema: req.schema.clone(),
            },
        },
    };

    let build = || {
        with_timeout(http.post(url), request_timeout)
            .bearer_auth(api_key)
            .header("content-type", "application/json")
            .json(&body)
    };
    let parsed: OpenAiResponse = match send_with_retry(build, req.max_tries).await? {
        SendOk::Body(b) => b,
        SendOk::PermanentFailure(kind) => return Ok(LlmOutcome::Failed(kind, None)),
    };

    let usage = parsed.usage.map(OpenAiUsage::into_usage);
    let choice = match parsed.choices.into_iter().next() {
        Some(c) => c,
        None => return Ok(LlmOutcome::Failed("no_choice".into(), usage)),
    };
    let message = match choice.message {
        Some(m) => m,
        None => return Ok(LlmOutcome::Failed("no_message".into(), usage)),
    };

    if message.refusal.is_some() {
        return Ok(LlmOutcome::Refused(usage));
    }

    if choice.finish_reason.as_deref() == Some("length") {
        return Ok(LlmOutcome::Failed("max_tokens_truncation".into(), usage));
    }

    let text = match message.content {
        Some(t) => t,
        None => return Ok(LlmOutcome::Failed("no_text_block".into(), usage)),
    };
    Ok(LlmOutcome::Ok(text, usage))
}

/// The two success shapes from [`send_with_retry`].
enum SendOk<T> {
    Body(T),
    /// A permanent (400/401) failure with a redacted kind string.
    PermanentFailure(String),
}

/// Provider error-body shape. Both Anthropic and OpenAI use
/// `{"error": {"type": ...}}`; only the redacted `type` is read.
#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    error: Option<ApiErrorInner>,
}

#[derive(Debug, Deserialize)]
struct ApiErrorInner {
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// POST the request, applying the retry policy for retryable statuses.
///
/// `max_tries` is the caller's ([`LlmRequest::max_tries`]), not a constant: 1
/// means one attempt and no sleep at all, which is what a latency-bounded
/// caller needs. Clamped to at least one, since zero attempts would return a
/// retry-exhaustion error for a request that was never sent.
async fn send_with_retry<T, F>(
    build: F,
    max_tries: u32,
) -> std::result::Result<SendOk<T>, ClassifyError>
where
    T: serde::de::DeserializeOwned,
    F: Fn() -> reqwest::RequestBuilder,
{
    let max_tries = max_tries.max(1);
    let mut attempt: u32 = 0;
    loop {
        attempt += 1;
        let send = build().send().await;

        let resp = match send {
            Ok(r) => r,
            Err(_) => {
                if attempt >= max_tries {
                    return Err(ClassifyError {
                        kind: "transport".into(),
                        retryable: true,
                        retry_after: None,
                    });
                }
                sleep_backoff(attempt, None).await;
                continue;
            }
        };

        let status = resp.status();
        if status.is_success() {
            let parsed: T = resp.json().await.map_err(|_| ClassifyError {
                kind: "response_decode".into(),
                retryable: false,
                retry_after: None,
            })?;
            return Ok(SendOk::Body(parsed));
        }

        let code = status.as_u16();
        let retryable = code == 429 || code == 529 || (500..600).contains(&code);
        if retryable {
            let retry_after = parse_retry_after(&resp);
            if attempt >= max_tries {
                // The provider's own "come back in" rides out with the
                // error: a single-try caller (the agent) sets its cooldown
                // from it rather than from a fixed outage interval.
                return Err(ClassifyError {
                    kind: format!("http_{code}"),
                    retryable: true,
                    retry_after,
                });
            }
            sleep_backoff(attempt, retry_after).await;
            continue;
        }

        let kind = resp
            .json::<ApiErrorBody>()
            .await
            .ok()
            .and_then(|b| b.error)
            .and_then(|e| e.kind)
            .unwrap_or_else(|| "unknown".to_string());
        return Ok(SendOk::PermanentFailure(format!("http_{code}:{kind}")));
    }
}

/// Is this Anthropic-wire request going somewhere OTHER than Anthropic's own
/// endpoint — i.e. through an operator-configured gateway?
///
/// Pure and URL-only on purpose: the credential decision in
/// [`classify_anthropic`] must be derivable from the resolved endpoint alone,
/// so no call site can send a virtual key to Anthropic (where it is useless) or
/// withhold one from the gateway (where its absence is a 401 on every row).
/// [`crate::config::Stage2Config::resolve_llm`] is what puts a gateway URL here
/// in the first place, and it only does so when the operator set a base URL.
pub fn is_gateway_url(url: &str) -> bool {
    url != API_URL
}

/// The provider qualifier a fronting gateway needs on a model id.
///
/// Anthropic's own endpoint takes a BARE id and rejects this prefix; the
/// gateway is the opposite, and cannot auto-resolve a provider from a bare id
/// at all. So the prefix is a property of the ENDPOINT, never of the model,
/// which is why it lives beside [`is_gateway_url`] rather than in any
/// model list.
pub const GATEWAY_PROVIDER_PREFIX: &str = "anthropic/";

/// Qualify a model id for a gateway, or `None` if it already is.
///
/// The gateway resolves a provider before it looks at anything else, so a bare
/// `claude-opus-5` answers 400 "could not auto resolve a provider for the
/// request, please specify a provider explicitly" — *before* the virtual key,
/// its allow-list, or the budget are consulted. No amount of allow-list
/// editing can fix that, which is what makes this a wire concern.
///
/// Triage never needs this: the warden hands hosted daemons an already
/// qualified `SQUELCH_WARDEN_LLM_STAGE{1,2}_MODEL`. The ASSISTANT does, because
/// its model is chosen in the app, and the app cannot know the answer: the same
/// setting drives BYOK, which talks straight to Anthropic where the prefix is
/// invalid. Only the daemon knows which endpoint is downstream.
///
/// Any `/` means the caller has already named a provider (`openai/gpt-x`
/// included), and their choice is left alone rather than second-guessed.
pub fn qualify_gateway_model(model: &str) -> Option<String> {
    let trimmed = model.trim();
    if trimmed.is_empty() || trimmed.contains('/') {
        return None;
    }
    Some(format!("{GATEWAY_PROVIDER_PREFIX}{trimmed}"))
}

/// True when a permanent-failure kind is a CONFIG-LEVEL failure: the request
/// was rejected for a reason shared by every queued row, never a fact about the
/// message being classified. A wrong credential (`http_401`/`http_403`), an
/// exhausted gateway budget (`http_402`), a bad endpoint (`http_404`) — and
/// `http_400`, because this daemon builds every request from the same schema,
/// capped body, and configured model, so a 400 means the CONFIGURATION is
/// rejected (the canonical case: a gateway virtual key whose allowed-models
/// list does not contain the configured model answers 400 in 0ms, before any
/// upstream call). Callers must leave the row queued and stop the pass: the
/// remaining rows would fail identically, and a row marked processed here is
/// foreclosed from triage even after the config is fixed, and every verdict
/// silently falls back to the ingest heuristic.
///
/// Row-level permanent kinds (`json_parse`, `max_tokens_truncation`,
/// `response_decode`, `importance_out_of_range`) stay outside this predicate:
/// those ARE facts about the row's response and must mark processed so the row
/// cannot loop.
pub fn is_config_failure(kind: &str) -> bool {
    ["http_400", "http_401", "http_402", "http_403", "http_404"]
        .iter()
        .any(|prefix| kind.starts_with(prefix))
}

/// The `retry-after` the provider sent, in either form the header takes
/// (delta-seconds, or the HTTP-date a gateway in front of the provider may
/// send), at most an hour: the carriers' parser, so a fix to it lands here.
fn parse_retry_after(resp: &reqwest::Response) -> Option<Duration> {
    crate::carriers::retry_after(resp.headers())
}

/// Exponential backoff with a 60s cap; honors a server `retry-after` when
/// given. A `retry-after` of zero (an HTTP-date already past, which the
/// parser reads as "now") is not a wait at all, and a retry loop with no
/// wait is a hammer: the exponential step applies instead.
async fn sleep_backoff(attempt: u32, retry_after: Option<Duration>) {
    let base = retry_after
        .filter(|wait| !wait.is_zero())
        .unwrap_or_else(|| {
            let secs = 1u64 << (attempt.min(6) - 1); // 1,2,4,8,16,32...
            Duration::from_secs(secs)
        });
    tokio::time::sleep(base.min(BACKOFF_CAP)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(content: serde_json::Value) -> Vec<ContentBlock> {
        serde_json::from_value(content).unwrap()
    }

    const RESEARCH_SUBMISSION: ToolSubmission<'static> = ToolSubmission {
        name: "submit_sender_research",
        description: "",
        server_tools: &[],
        missing_kind: "missing_research_submission",
        invalid_kind: "invalid_research_submission",
    };

    /// The basic tool's direct search, and dynamic filtering's search run
    /// from code execution (the pair carries a `caller`, beside the code
    /// execution's own blocks): both put the returned URLs in
    /// `web_search_tool_result` blocks, and an error result is an object,
    /// not a list, and contributes nothing.
    #[test]
    fn search_result_urls_are_read_from_direct_and_code_execution_searches() {
        let content = blocks(serde_json::json!([
            {"type": "server_tool_use", "id": "s1", "name": "web_search", "input": {"query": "a"}},
            {"type": "web_search_tool_result", "tool_use_id": "s1", "content": [
                {"type": "web_search_result", "url": "https://a.example/1", "title": "A"},
                {"type": "web_search_result", "url": "https://a.example/1", "title": "A again"}
            ]},
            {"type": "server_tool_use", "id": "c1", "name": "code_execution", "input": {"code": "x"}},
            {"type": "server_tool_use", "id": "s2", "name": "web_search", "input": {"query": "b"},
             "caller": {"type": "code_execution_20260120", "tool_id": "c1"}},
            {"type": "web_search_tool_result", "tool_use_id": "s2",
             "caller": {"type": "code_execution_20260120", "tool_id": "c1"},
             "content": [{"type": "web_search_result", "url": "https://b.example/2", "title": "B"}]},
            {"type": "code_execution_tool_result", "tool_use_id": "c1",
             "content": {"type": "code_execution_result", "stdout": "https://not-a-result.example"}},
            {"type": "web_search_tool_result", "tool_use_id": "s3",
             "content": {"type": "web_search_tool_result_error", "error_code": "max_uses_exceeded"}}
        ]));
        assert_eq!(
            web_search_result_urls(&content),
            ["https://a.example/1", "https://b.example/2"]
        );
    }

    /// A server-side loop that paused is not resumed: one bounded call is the
    /// whole budget, so it is a (transient) failure, never an answer or a
    /// configuration failure.
    #[test]
    fn a_paused_search_turn_is_a_failure_not_an_answer() {
        let content = blocks(serde_json::json!([
            {"type": "server_tool_use", "id": "s1", "name": "web_search", "input": {"query": "a"}}
        ]));
        match anthropic_outcome(
            &content,
            Some("pause_turn"),
            None,
            Some(&RESEARCH_SUBMISSION),
        ) {
            LlmOutcome::Failed(kind, _) => {
                assert_eq!(kind, "pause_turn");
                assert!(!is_config_failure(&kind));
            }
            other => panic!("expected a failure, got {other:?}"),
        }
        // The submission beside a search block is still the one answer.
        let answered = blocks(serde_json::json!([
            {"type": "server_tool_use", "id": "s1", "name": "web_search", "input": {"query": "a"}},
            {"type": "tool_use", "id": "t1", "name": "submit_sender_research", "input": {"who": "x"}}
        ]));
        assert!(matches!(
            anthropic_outcome(
                &answered,
                Some("tool_use"),
                None,
                Some(&RESEARCH_SUBMISSION)
            ),
            LlmOutcome::Ok(..)
        ));
    }

    /// The gateway takes its virtual key ONLY in `x-bf-vk` — with just
    /// `x-api-key` set it answers 401 "virtual key is required", meaning it saw
    /// no credential at all. Anthropic direct is the opposite: `x-api-key` is
    /// the credential and the gateway header means nothing. So the endpoint,
    /// and only the endpoint, decides.
    #[tokio::test]
    async fn anthropic_agent_submission_preserves_schema_and_rejects_invalid_calls() {
        use axum::{Json, Router, routing::post};
        use serde_json::json;
        for (content, stop, expected) in [
            (
                json!([{"type":"tool_use","name":AGENT_SUBMISSION_TOOL,"input":{"result":{"step":"request_review","question":"test"}}}]),
                "tool_use",
                "ok",
            ),
            (
                json!([{"type":"text","text":"{}"}]),
                "end_turn",
                "missing_agent_submission",
            ),
            (
                json!([{"type":"tool_use","name":"wrong","input":{}}]),
                "tool_use",
                "invalid_agent_submission",
            ),
            (
                json!([{"type":"tool_use","name":AGENT_SUBMISSION_TOOL,"input":"bad"}]),
                "tool_use",
                "invalid_agent_submission",
            ),
            (
                json!([{"type":"tool_use","name":AGENT_SUBMISSION_TOOL,"input":{}},{"type":"tool_use","name":AGENT_SUBMISSION_TOOL,"input":{}}]),
                "tool_use",
                "invalid_agent_submission",
            ),
            (json!([]), "max_tokens", "max_tokens_truncation"),
            (json!([]), "refusal", "refused"),
        ] {
            let schema = crate::triage::agent::decision_schema();
            let expected_schema = schema.clone();
            let app = Router::new().route("/", post(move |Json(body): Json<serde_json::Value>| {
                let content = content.clone();
                let schema = expected_schema.clone();
                async move {
                    assert!(body["output_config"].get("format").is_none());
                    // Classifiers never send `thinking`: the model default stands.
                    assert!(body.get("thinking").is_none());
                    assert_eq!(body["output_config"]["effort"], "low");
                    assert_eq!(body["tools"][0]["input_schema"], schema);
                    assert!(body["tools"][0].get("strict").is_none());
                    // Never forced: a forced tool_choice is a 400 on Opus 5.5.
                    assert_eq!(body["tool_choice"]["type"], "auto");
                    assert!(body["tool_choice"].get("name").is_none());
                    assert_eq!(body["tool_choice"]["disable_parallel_tool_use"], true);
                    Json(json!({"content":content,"stop_reason":stop,"usage":{"input_tokens":11,"output_tokens":7}}))
                }
            }));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            let req = LlmRequest {
                model: "test",
                system: "test",
                user: "test",
                schema,
                effort: Some("low"),
                max_tries: 1,
                max_tokens: None,
                disable_thinking: false,
            };
            let result = classify_agent_step(
                &reqwest::Client::new(),
                &url,
                "test",
                Stage2Provider::Anthropic,
                &req,
                Duration::from_secs(30),
            )
            .await
            .unwrap();
            assert_eq!(result.usage().unwrap().input_tokens, 11);
            match result {
                LlmOutcome::Ok(text, _) => {
                    assert_eq!(expected, "ok");
                    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                    assert_eq!(value["result"]["step"], "request_review");
                }
                LlmOutcome::Failed(kind, _) => assert_eq!(kind, expected),
                LlmOutcome::Refused(_) => assert_eq!(expected, "refused"),
            }
            server.abort();
        }
    }

    #[test]
    fn only_a_gateway_endpoint_gets_the_virtual_key_header() {
        assert!(!is_gateway_url(API_URL));
        assert!(is_gateway_url(
            "https://bifrost.passband.app/anthropic/v1/messages"
        ));
        // A self-hosted gateway on a LAN box is still a gateway.
        assert!(is_gateway_url("http://10.0.0.4:8080/v1/messages"));
    }

    /// The config split is what keeps a bad credential, budget, or model list
    /// from eating the queue: config-shaped 4xx leaves rows queued for after
    /// the fix, while row-level kinds (a malformed response IS a fact about
    /// this row) mark processed so the row cannot loop.
    #[test]
    fn config_failures_split_from_the_row_level_permanent_class_by_kind() {
        assert!(is_config_failure("http_401:authentication_error"));
        assert!(is_config_failure("http_403:permission_error"));
        // The canonical case: a gateway virtual key rejecting the
        // configured model answers 400 for every row alike.
        assert!(is_config_failure("http_400:invalid_request_error"));
        // Gateway budget exhausted: month-scoped config, not a row fact.
        assert!(is_config_failure("http_402:payment_required"));
        assert!(is_config_failure("http_404:not_found_error"));
        assert!(!is_config_failure("max_tokens_truncation"));
        // Refusals are row-level and terminal in both lanes, never config.
        assert!(is_content_refusal("agent_refused"));
        assert!(is_content_refusal("access_refused"));
        assert!(!is_content_refusal("json_parse"));
        assert!(!is_config_failure("agent_refused"));
        assert!(!is_config_failure("json_parse"));
        assert!(!is_config_failure("response_decode"));
        assert!(!is_config_failure("importance_out_of_range"));
    }

    /// A 429 that exhausts the caller's tries carries the provider's
    /// `retry-after` out with it, so a single-try caller (the agent) can
    /// stand off for exactly that long rather than a fixed interval.
    #[tokio::test]
    async fn an_exhausted_throttle_carries_the_providers_retry_after() {
        use axum::{Router, http::StatusCode, routing::post};
        use serde_json::json;
        let app = Router::new().route(
            "/",
            post(|| async {
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    [("retry-after", "7")],
                    axum::Json(json!({"error": {"type": "rate_limit_error"}})),
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let req = LlmRequest {
            model: "test",
            system: "test",
            user: "test",
            schema: json!({"type": "object"}),
            effort: None,
            max_tries: 1,
            max_tokens: None,
            disable_thinking: false,
        };
        let error = classify_agent_step(
            &reqwest::Client::new(),
            &url,
            "test",
            Stage2Provider::Anthropic,
            &req,
            Duration::from_secs(30),
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind, "http_429");
        assert!(error.retryable);
        assert_eq!(error.retry_after, Some(Duration::from_secs(7)));
        server.abort();
    }

    #[tokio::test]
    async fn paid_failures_retain_usage_and_never_retry_behind_the_caller() {
        use axum::{Json, Router, routing::post};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        for (provider, body, kind) in [
            (
                Stage2Provider::Anthropic,
                serde_json::json!({"stop_reason":"refusal","content":[],"usage":{"input_tokens":11,"output_tokens":7}}),
                "refused",
            ),
            (
                Stage2Provider::Anthropic,
                serde_json::json!({"stop_reason":"max_tokens","content":[],"usage":{"input_tokens":11,"output_tokens":7}}),
                "max_tokens_truncation",
            ),
            (
                Stage2Provider::Anthropic,
                serde_json::json!({"stop_reason":"end_turn","content":[],"usage":{"input_tokens":11,"output_tokens":7}}),
                "no_text_block",
            ),
            (
                Stage2Provider::OpenAI,
                serde_json::json!({"choices":[{"message":{"refusal":"no"}}],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
                "refused",
            ),
            (
                Stage2Provider::OpenAI,
                serde_json::json!({"choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
                "no_choice",
            ),
            (
                Stage2Provider::OpenAI,
                serde_json::json!({"choices":[{"message":{"content":"invalid json"}}],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
                "json_parse",
            ),
            (
                Stage2Provider::OpenAI,
                serde_json::json!({"choices":[{"message":{"content":"{}"}}],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
                "invalid_shape",
            ),
        ] {
            let calls = Arc::new(AtomicUsize::new(0));
            let count = calls.clone();
            let app = Router::new().route(
                "/",
                post(move || {
                    count.fetch_add(1, Ordering::SeqCst);
                    let body = body.clone();
                    async move { Json(body) }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            let request = LlmRequest {
                model: "test",
                system: "test",
                user: "test",
                schema: serde_json::json!({}),
                effort: None,
                max_tries: 1,
                max_tokens: None,
                disable_thinking: false,
            };
            let result = classify_into(
                &reqwest::Client::new(),
                &url,
                "test",
                provider,
                &request,
                |_: serde_json::Value| -> Result<(), String> { Err("invalid_shape".into()) },
            )
            .await
            .unwrap();
            assert_eq!(result.usage().unwrap().input_tokens, 11, "{kind}");
            assert_eq!(result.usage().unwrap().output_tokens, 7, "{kind}");
            match result {
                LlmOutcome::Refused(_) => assert_eq!(kind, "refused"),
                LlmOutcome::Failed(actual, _) => assert_eq!(actual, kind),
                _ => panic!("expected failure"),
            }
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            server.abort();
        }
    }

    #[test]
    fn usage_deserializes_cache_token_fields() {
        let u: Usage = serde_json::from_str(
            r#"{"input_tokens":10,"output_tokens":5,
                "cache_creation_input_tokens":700,"cache_read_input_tokens":9000}"#,
        )
        .unwrap();
        assert_eq!(u.input_tokens, 10);
        assert_eq!(u.output_tokens, 5);
        assert_eq!(u.cache_creation_input_tokens, 700);
        assert_eq!(u.cache_read_input_tokens, 9000);
    }

    #[test]
    fn usage_without_cache_fields_defaults_them_to_zero() {
        let u: Usage = serde_json::from_str(r#"{"input_tokens":10,"output_tokens":5}"#).unwrap();
        assert_eq!(u.cache_creation_input_tokens, 0);
        assert_eq!(u.cache_read_input_tokens, 0);
    }

    #[test]
    fn openai_usage_without_cache_details_is_all_uncached() {
        let u = OpenAiUsage {
            prompt_tokens: 42,
            completion_tokens: 7,
            prompt_tokens_details: None,
        }
        .into_usage();
        assert_eq!(u.input_tokens, 42);
        assert_eq!(u.output_tokens, 7);
        assert_eq!(u.cache_creation_input_tokens, 0);
        assert_eq!(u.cache_read_input_tokens, 0);
    }

    /// Cached prompt tokens move out of `input_tokens` into the cache-read
    /// field, so the total prompt (input + cache read) is unchanged and the
    /// cached share is priced as a read.
    #[test]
    fn openai_cached_prompt_tokens_are_reported_as_cache_reads() {
        let wire: OpenAiUsage = serde_json::from_value(serde_json::json!({
            "prompt_tokens": 1000, "completion_tokens": 9,
            "prompt_tokens_details": {"cached_tokens": 640, "audio_tokens": 0}
        }))
        .unwrap();
        let u = wire.into_usage();
        assert_eq!(u.input_tokens, 360);
        assert_eq!(u.cache_read_input_tokens, 640);
        assert_eq!(u.input_tokens + u.cache_read_input_tokens, 1000);
        assert_eq!(u.cache_creation_input_tokens, 0);
        // A provider reporting more cached than prompt tokens cannot underflow.
        let odd = OpenAiUsage {
            prompt_tokens: 5,
            completion_tokens: 0,
            prompt_tokens_details: Some(OpenAiPromptDetails { cached_tokens: 9 }),
        }
        .into_usage();
        assert_eq!((odd.input_tokens, odd.cache_read_input_tokens), (0, 5));
    }
}
