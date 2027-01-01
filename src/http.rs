//! One HTTP request to the API, and the retries of one call.

use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT, HeaderMap, USER_AGENT};
use reqwest::{Method, Url};
use serde_json::Value;

use crate::clock::Clock;
use crate::codes;
use crate::error::{AkamaiFailure, ApiError, Error, Result};

pub(crate) const MAX_RETRIES: u32 = 2;
pub(crate) const MAX_RETRY_AFTER: Duration = Duration::from_secs(120);
const REDACTED: &str = "[redacted]";
/// Shorter values are not redacted: replacing them would garble other text.
const MIN_SECRET_CHARS: usize = 8;

pub(crate) struct Transport {
    pub(crate) http: reqwest::Client,
    /// Without a trailing slash; its path is kept.
    pub(crate) base_url: String,
    pub(crate) api_key: String,
    pub(crate) clock: Clock,
}

pub(crate) struct Request<'a> {
    pub(crate) method: Method,
    pub(crate) path: &'static str,
    pub(crate) query: Vec<(&'static str, String)>,
    pub(crate) body: Option<&'a Value>,
    pub(crate) idempotency_key: Option<&'a str>,
    pub(crate) timeout: Duration,
    /// Sensitive values captured from an earlier submit/solve body for follow-up polling.
    pub(crate) extra_secrets: &'a [String],
}

/// An HTTP answer of any status.
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) text: String,
    /// `None` when the body is not JSON.
    pub(crate) json: Option<Value>,
    pub(crate) request_id: Option<String>,
    pub(crate) retry_after: Option<Duration>,
    /// The API key and the login and password of the task proxy, kept out of
    /// errors.
    secrets: Vec<String>,
    /// Non-empty credentials of any length, redacted when echoed under explicit
    /// JSON credential keys (`password`, `login`, etc.).
    exact_field_secrets: Vec<String>,
}

/// A request that got no HTTP answer.
pub(crate) struct Failure {
    /// The request may have reached the API.
    pub(crate) sent: bool,
    pub(crate) timeout: bool,
}

pub(crate) enum Outcome {
    Reply(Reply),
    Failure(Failure),
}

/// How a call is retried.
#[derive(Clone, Copy)]
pub(crate) enum Retry {
    /// The request cannot create a second task: `GET`, a report, or a `POST`
    /// with an idempotency key.
    Safe,
    /// A `POST` without an idempotency key: sent again only when the task was
    /// surely not created.
    Post,
}

impl Reply {
    /// The error code and message of an error answer. `ERROR_RATE_LIMIT` may also
    /// come as plain text or as `{"status": 0, "request": "ERROR_RATE_LIMIT"}`.
    pub(crate) fn error_fields(&self) -> (Option<String>, Option<String>) {
        let Some(body) = &self.json else {
            if self.text.trim() == codes::ERROR_RATE_LIMIT {
                return (Some(codes::ERROR_RATE_LIMIT.to_owned()), None);
            }
            return (None, None);
        };
        let error = &body["error"];
        let message = error["message"].as_str().map(str::to_owned);
        if let Some(code) = error["code"].as_str() {
            return (Some(code.to_owned()), message);
        }
        if body["status"].as_i64() == Some(0) {
            if let Some(request) = body["request"].as_str() {
                return (Some(request.to_owned()), None);
            }
        }
        (None, message)
    }

    fn code(&self) -> Option<String> {
        self.error_fields().0
    }

    pub(crate) fn redact(&self, text: &str) -> String {
        self.secrets.iter().fold(text.to_owned(), |text, secret| {
            text.replace(secret.as_str(), REDACTED)
        })
    }

    pub(crate) fn redact_value(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.redact(text),
            Value::Array(items) => items.iter_mut().for_each(|item| self.redact_value(item)),
            // The SDK reads the task ID of a 504 from the stored body.
            Value::Object(map) => {
                for (name, item) in map.iter_mut() {
                    if name.as_str() == "task_id" {
                        continue;
                    }
                    if is_sensitive_credential_field(name) {
                        if let Value::String(text) = item {
                            if self.exact_field_secrets.iter().any(|s| s == text) {
                                *text = REDACTED.to_owned();
                                continue;
                            }
                        }
                    }
                    self.redact_value(item);
                }
            }
            _ => {}
        }
    }

    fn api_error(&self, message: Option<&str>, keep_answer: bool) -> ApiError {
        let (code, server_message) = self.error_fields();
        let code =
            code.or_else(|| (self.status == 402).then(|| codes::INSUFFICIENT_BALANCE.to_owned()));
        let message = message
            .map(str::to_owned)
            .or(server_message.filter(|m| !m.is_empty()))
            .unwrap_or_else(|| "the API returned an error".to_owned());
        let mut body = self
            .json
            .clone()
            .unwrap_or_else(|| Value::String(self.text.clone()));
        if !keep_answer {
            if let Some(map) = body.as_object_mut() {
                map.remove("answer");
            }
        }
        self.redact_value(&mut body);
        let akamai_failure = body
            .get("error")
            .and_then(|e| e.get("akamai_failure"))
            .and_then(parse_akamai_failure);
        ApiError::new(
            self.status,
            code.map(|c| self.redact(&c)),
            self.redact(&message),
            self.request_id.as_deref().map(|r| self.redact(r)),
            body,
            self.retry_after,
        )
        .with_akamai_failure(akamai_failure)
    }

    /// An answer the SDK cannot read; its `answer`, if any, is not kept.
    pub(crate) fn unexpected(&self) -> Error {
        self.api_error(Some("unexpected response"), false).into()
    }

    fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

impl Outcome {
    /// The 2xx reply, or the error of this outcome.
    pub(crate) fn into_reply(self, request: &Request<'_>, budget: Duration) -> Result<Reply> {
        let target = format!("{} {}", request.method, request.path);
        match self {
            Self::Reply(reply) if reply.is_success() => Ok(reply),
            Self::Reply(reply) => Err(reply.api_error(None, true).into()),
            Self::Failure(Failure { timeout: true, .. }) => Err(Error::Timeout {
                message: format!("{target} timed out after {} s", budget.as_secs_f64()),
            }),
            Self::Failure(Failure { sent, .. }) => Err(Error::Connection {
                message: if sent {
                    format!("{target}: the connection broke before the answer came")
                } else {
                    format!("{target}: could not connect to the API")
                },
            }),
        }
    }

    /// The retry matrix of one call.
    pub(crate) fn retryable(&self, retry: Retry, has_key: bool) -> bool {
        let safe = matches!(retry, Retry::Safe);
        let Self::Reply(reply) = self else {
            return matches!(self, Self::Failure(failure) if safe || !failure.sent);
        };
        let code = reply.code();
        let code = code.as_deref();
        match reply.status {
            429 => code == Some(codes::ERROR_RATE_LIMIT),
            // Without a key the API had no key to keep, so a task may exist.
            503 if code == Some(codes::IDEMPOTENCY_UNAVAILABLE) => has_key,
            503 if code.is_some_and(|c| codes::BEFORE_TASK_503.contains(&c)) => true,
            500.. => {
                safe && code.is_none_or(|c| {
                    c == codes::INTERNAL_ERROR
                        || c == codes::UNKNOWN_STATUS
                        || c == codes::BALANCE_UNAVAILABLE
                })
            }
            _ => false,
        }
    }
}

/// `min(0.5 · 2^retry, 8)` seconds, shortened at random by up to 25 %.
pub(crate) fn backoff(retry: u32) -> Duration {
    let base = (0.5 * 2f64.powi(retry.min(4) as i32)).min(8.0);
    Duration::from_secs_f64(base * (1.0 - 0.25 * random_fraction()))
}

/// A random number in `[0, 1)`, from the random bits of a version 4 UUID.
fn random_fraction() -> f64 {
    (uuid::Uuid::new_v4().as_u128() >> 75) as f64 / (1u64 << 53) as f64
}

/// Seconds; a negative value means no pause, anything else not a number is
/// ignored.
pub(crate) fn parse_retry_after(value: &str) -> Option<Duration> {
    let seconds: f64 = value.trim().parse().ok()?;
    if !seconds.is_finite() {
        return None;
    }
    Duration::try_from_secs_f64(seconds.max(0.0)).ok()
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    parse_retry_after(headers.get("retry-after")?.to_str().ok()?)
}

impl Transport {
    pub(crate) async fn exchange(
        &self,
        request: &Request<'_>,
        budget: Duration,
    ) -> Result<Outcome> {
        let mut url = Url::parse(&format!("{}{}", self.base_url, request.path))
            .map_err(|error| Error::InvalidArgument(format!("invalid base URL: {error}")))?;
        if !request.query.is_empty() {
            url.query_pairs_mut().extend_pairs(&request.query);
        }
        let mut builder = self
            .http
            .request(request.method.clone(), url)
            .bearer_auth(&self.api_key)
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, crate::client::USER_AGENT)
            .timeout(budget);
        if let Some(key) = request.idempotency_key {
            builder = builder.header("Idempotency-Key", key);
        }
        if let Some(body) = request.body {
            builder = builder.json(body);
        }
        // Only the kind of a transport error is kept: its text may name the URL.
        let response = match builder.send().await {
            Ok(response) => response,
            Err(error) => {
                return Ok(Outcome::Failure(Failure {
                    sent: !error.is_connect(),
                    timeout: error.is_timeout(),
                }));
            }
        };
        let status = response.status().as_u16();
        let headers = response.headers();
        let request_id = headers
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let retry_after = retry_after(headers);
        let text = match response.text().await {
            Ok(text) => text,
            // A 402 or 429 is acted on by its status and headers even without
            // its body: a repeat after a 402 could create a paid task once money
            // is there, and a repeat inside the limit window meets the same limit.
            Err(_) if status == 402 || status == 429 => String::new(),
            Err(error) => {
                return Ok(Outcome::Failure(Failure {
                    sent: true,
                    timeout: error.is_timeout(),
                }));
            }
        };
        let json = serde_json::from_str(&text).ok();
        let raw_secrets: Vec<String> = std::iter::once(self.api_key.clone())
            .chain(request.body_secrets())
            .chain(request.extra_secrets.iter().cloned())
            .collect();
        let mut secrets: Vec<String> = raw_secrets
            .iter()
            .filter(|secret| secret.chars().count() >= MIN_SECRET_CHARS)
            .cloned()
            .collect();
        // Sort longest-first so prefix secrets cannot unmask longer suffixes.
        secrets.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        secrets.dedup();
        let exact_field_secrets = raw_secrets
            .into_iter()
            .filter(|secret| !secret.is_empty())
            .collect();
        Ok(Outcome::Reply(Reply {
            status,
            text,
            json,
            request_id,
            retry_after,
            secrets,
            exact_field_secrets,
        }))
    }

    /// One call with its retries: a 2xx reply, or the error.
    pub(crate) async fn call(
        &self,
        request: Request<'_>,
        retry: Retry,
        deadline: Option<Instant>,
        task_id: Option<&str>,
    ) -> Result<Reply> {
        let clock = &self.clock;
        let mut retries = 0;
        loop {
            let mut budget = request.timeout;
            if let Some(deadline) = deadline {
                let left = deadline.saturating_duration_since(clock.now());
                if left.is_zero() {
                    return Err(Error::deadline(task_id, None));
                }
                budget = budget.min(left);
            }
            let outcome = self.exchange(&request, budget).await?;
            let retryable = !balance_limited(&request, &outcome)
                && (cut_balance_limit(&request, &outcome)
                    || outcome.retryable(retry, request.idempotency_key.is_some()));
            let error = match outcome.into_reply(&request, budget) {
                Ok(reply) => return Ok(reply),
                Err(error) => error,
            };
            // A temporary failure once the deadline is used up is the deadline.
            let past_deadline = deadline.is_some_and(|d| clock.now() >= d);
            if past_deadline && error.is_transient() {
                return Err(Error::deadline(task_id, Some(error)));
            }
            if retries == MAX_RETRIES || !retryable {
                return Err(error);
            }
            let pause = error.requested_pause().unwrap_or_else(|| backoff(retries));
            if pause > MAX_RETRY_AFTER {
                return Err(error);
            }
            if deadline.is_some_and(|d| clock.now() + pause >= d) {
                return Err(Error::deadline(task_id, Some(error)));
            }
            clock.sleep(pause).await;
            retries += 1;
        }
    }
}

/// The balance limit is counted per minute, so a repeat without a
/// `Retry-After` of the API would only be refused again.
fn balance_limited(request: &Request<'_>, outcome: &Outcome) -> bool {
    request.path == "/api/balance"
        && matches!(outcome, Outcome::Reply(reply) if reply.status == 429 && reply.retry_after.is_none())
}

/// A balance 429 whose body broke off is still the limit; its `Retry-After`
/// decides the repeat.
fn cut_balance_limit(request: &Request<'_>, outcome: &Outcome) -> bool {
    request.path == "/api/balance"
        && matches!(outcome, Outcome::Reply(reply) if reply.status == 429 && reply.text.is_empty())
}

fn is_sensitive_credential_field(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "password" | "proxy_password" | "proxypassword" | "login" | "proxy_login" | "proxylogin"
    )
}

pub(crate) fn parse_akamai_failure(value: &Value) -> Option<AkamaiFailure> {
    let obj = value.as_object()?;
    Some(AkamaiFailure {
        code: obj.get("code")?.as_str()?.to_owned(),
        disposition: obj.get("disposition")?.as_str()?.to_owned(),
        retryable: obj.get("retryable")?.as_bool()?,
    })
}

impl Request<'_> {
    /// Sensitive values embedded in the request body that must not show in errors.
    fn body_secrets(&self) -> Vec<String> {
        extract_body_secrets(self.body)
    }
}

/// Sensitive values embedded in a task request body so polling keeps redacting them.
pub(crate) fn extract_body_secrets(body: Option<&Value>) -> Vec<String> {
    let mut secrets = Vec::new();
    let Some(body) = body else {
        return secrets;
    };
    if let Some(proxy) = body.get("options").and_then(|o| o.get("proxy")) {
        let part = |name| proxy.get(name).and_then(Value::as_str);
        if let (Some(login), Some(password)) = (part("login"), part("password")) {
            secrets.push(format!("{login}:{password}"));
            secrets.push(password.to_owned());
            secrets.push(login.to_owned());
        }
    }
    if body.get("type").and_then(Value::as_str) == Some("akamai_web") {
        if let Some(cookies) = body.get("cookies").and_then(Value::as_object) {
            for val in cookies.values().filter_map(Value::as_str) {
                if !val.is_empty() {
                    secrets.push(val.to_owned());
                }
            }
        }
        if let Some(mat) = body.get("material").and_then(Value::as_object) {
            for key in [
                "abck",
                "bmsz",
                "sbsd_o",
                "uuid",
                "context",
                "sec_cpt_cookie",
            ] {
                if let Some(val) = mat.get(key).and_then(Value::as_str) {
                    if !val.is_empty() {
                        secrets.push(val.to_owned());
                    }
                }
            }
            if let Some(ch) = mat.get("sec_cpt_challenge").and_then(Value::as_object) {
                for key in ["token", "nonce"] {
                    if let Some(val) = ch.get(key).and_then(Value::as_str) {
                        if !val.is_empty() {
                            secrets.push(val.to_owned());
                        }
                    }
                }
            }
            if let Some(overrides) = mat.get("xhr_overrides").and_then(Value::as_array) {
                for ov in overrides {
                    if let Some(url) = ov.get("url_contains").and_then(Value::as_str) {
                        if !url.is_empty() {
                            secrets.push(url.to_owned());
                        }
                    }
                }
            }
        }
    }
    secrets
}
