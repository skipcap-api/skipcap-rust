use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value};

use crate::akamai::AkamaiWebTask;
use crate::clock::Clock;
use crate::error::{Error, Result};
use crate::http::Transport;
use crate::task::{
    AwsWafTask, GridTask, HCaptchaTask, ImageTask, RecaptchaV2Task, RecaptchaV3Task, Task,
    TextTask, TurnstileTask,
};

pub const DEFAULT_BASE_URL: &str = "https://api.skipcap.io";
pub(crate) const USER_AGENT: &str = concat!("skipcap-rust/", env!("CARGO_PKG_VERSION"));
const DEFAULT_ATTEMPTS: u32 = 2;

/// Timeouts of single requests and deadlines of whole calls.
///
/// A timeout covers one whole HTTP request. A deadline covers a whole call
/// such as [`SkipCap::solve`], with every request and pause in it. If a
/// deadline is shorter than the time the task needs, the task may still finish
/// after the call has given up; [`SkipCap::result`] shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Timeouts {
    /// Connecting to the API. Default 5 s. Used by the HTTP client the SDK
    /// creates; a client from [`SkipCapBuilder::http_client`] keeps its own.
    pub connect: Duration,
    /// `POST /api/solve` and `GET /api/result` with `wait`. Default 75 s; the
    /// API holds such a request for up to 60 s, so keep it at 65-75 s. Below
    /// 10 s the client refuses it.
    pub long_request: Duration,
    /// Every other request. Default 30 s.
    pub request: Duration,
    /// [`SkipCap::solve`] of image, text and grid tasks. Default 70 s.
    pub image_deadline: Duration,
    /// [`SkipCap::solve`] of reCAPTCHA, Turnstile, AWS WAF, hCaptcha and
    /// Akamai Web tasks, and [`SkipCap::wait`] without an interval. Default 300 s.
    pub token_deadline: Duration,
    /// [`SkipCap::wait_with`] with an interval. Default 180 s.
    pub poll_deadline: Duration,
}

impl Timeouts {
    fn check(&self) -> Result<()> {
        if self.long_request < crate::flow::MIN_LONG_REQUEST {
            return Err(Error::InvalidArgument(
                "Timeouts::long_request must be at least 10 s; keep it at 65-75 s".to_owned(),
            ));
        }
        Ok(())
    }
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            long_request: Duration::from_secs(75),
            request: Duration::from_secs(30),
            image_deadline: Duration::from_secs(70),
            token_deadline: Duration::from_secs(300),
            poll_deadline: Duration::from_secs(180),
        }
    }
}

/// The answer of a solved task.
///
/// `answer` is the text for image and text tasks, the tiles such as
/// `click:1/4/7` for grids, and the token for reCAPTCHA, Turnstile, AWS WAF and
/// hCaptcha.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct Solution {
    /// The ID of the task, for [`SkipCap::report`] and support.
    pub task_id: String,
    pub answer: String,
    /// How long solving took, when known.
    pub solve_time_ms: Option<u64>,
    /// Turnstile, AWS WAF and hCaptcha: send the token with this User-Agent.
    pub user_agent: Option<String>,
    /// hCaptcha Enterprise: the optional response key returned alongside the
    /// token.
    pub resp_key: Option<String>,
    /// The ID of the API response; quote it when you contact support.
    pub request_id: Option<String>,
    /// Every detail the API returned, as sent.
    pub metadata: Map<String, Value>,
    /// Whether the task was charged; `None` when the API did not say.
    pub billing: Option<Billing>,
}

/// Whether a finished task was charged.
///
/// `reason` is set only when a special rule applied: `client_proxy_failure`
/// means the proxy you passed did not work, so the task is free;
/// `client_proxy_failure_limit` means it did not work, but its free failures
/// are used up, so the task is charged.
/// `client_page_failure` and `client_page_failure_limit` mean the same for
/// the page you passed when it turned out wrong once opened (its site key
/// was not found or did not match, or it led to another host).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Billing {
    pub charged: bool,
    pub reason: Option<String>,
}

impl fmt::Debug for Solution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Solution")
            .field("task_id", &self.task_id)
            .field("solve_time_ms", &self.solve_time_ms)
            .field("user_agent", &self.user_agent)
            .field("request_id", &self.request_id)
            .field("billing", &self.billing)
            .finish_non_exhaustive()
    }
}

/// Whether the answer worked on the target site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Good,
    Bad,
}

impl Verdict {
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Bad => "bad",
        }
    }
}

/// Settings of one [`SkipCap::solve_with`] call.
#[derive(Debug, Clone, Default)]
pub struct SolveOptions {
    pub(crate) deadline: Option<Duration>,
    pub(crate) attempts: Option<u32>,
    pub(crate) idempotency_key: Option<String>,
}

impl SolveOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// The time for the whole call, including a new task after a failed one.
    pub fn deadline(mut self, deadline: Duration) -> Self {
        self.deadline = Some(deadline);
        self
    }

    /// How many tasks to create at most when a task fails for a reason where a
    /// new one may help. `1` turns new tasks off.
    pub fn attempts(mut self, attempts: u32) -> Self {
        self.attempts = Some(attempts);
        self
    }

    /// Your own `Idempotency-Key`; it also turns off new tasks after a failed one.
    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }
}

/// Settings of one [`SkipCap::submit_with`] call.
#[derive(Debug, Clone, Default)]
pub struct SubmitOptions {
    pub(crate) idempotency_key: Option<String>,
}

impl SubmitOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Your own `Idempotency-Key`.
    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }
}

/// Settings of one [`SkipCap::wait_with`] call.
#[derive(Debug, Clone, Default)]
pub struct WaitOptions {
    pub(crate) interval: Option<Duration>,
    pub(crate) deadline: Option<Duration>,
}

impl WaitOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask every `interval` instead of waiting on the API; 5 s suits most tasks.
    pub fn interval(mut self, interval: Duration) -> Self {
        self.interval = Some(interval);
        self
    }

    /// The time for the whole wait. Default 300 s, or 180 s with an interval.
    pub fn deadline(mut self, deadline: Duration) -> Self {
        self.deadline = Some(deadline);
        self
    }
}

pub(crate) type TaskSecretCache = Arc<Mutex<VecDeque<(String, Vec<String>)>>>;

/// Client of the SkipCap API.
///
/// Cloning is cheap and shares the connection. See the [crate docs](crate) for
/// examples.
#[derive(Clone)]
pub struct SkipCap {
    pub(crate) transport: Arc<Transport>,
    pub(crate) timeouts: Timeouts,
    pub(crate) attempts: u32,
    pub(crate) idempotency: bool,
    pub(crate) task_secrets: TaskSecretCache,
}

impl fmt::Debug for SkipCap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SkipCap")
            .field("base_url", &without_credentials(&self.transport.base_url))
            .field("timeouts", &self.timeouts)
            .field("attempts", &self.attempts)
            .field("idempotency", &self.idempotency)
            .finish_non_exhaustive()
    }
}

/// Builds a [`SkipCap`] client.
#[derive(Default)]
pub struct SkipCapBuilder {
    api_key: Option<String>,
    base_url: Option<String>,
    timeouts: Timeouts,
    attempts: Option<u32>,
    idempotency: Option<bool>,
    http_client: Option<reqwest::Client>,
    clock: Clock,
}

impl fmt::Debug for SkipCapBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SkipCapBuilder")
            .field(
                "base_url",
                &self.base_url.as_deref().map(without_credentials),
            )
            .field("timeouts", &self.timeouts)
            .field("attempts", &self.attempts)
            .field("idempotency", &self.idempotency)
            .finish_non_exhaustive()
    }
}

impl SkipCapBuilder {
    /// Default: the `SKIPCAP_API_KEY` environment variable.
    pub fn api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    /// Default: the `SKIPCAP_BASE_URL` environment variable, then
    /// `https://api.skipcap.io`. A path in it is kept.
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    pub fn timeouts(mut self, timeouts: Timeouts) -> Self {
        self.timeouts = timeouts;
        self
    }

    /// How many tasks [`SkipCap::solve`] may create when a task fails for a
    /// reason where a new one may help. Default 2; `1` turns it off.
    pub fn attempts(mut self, attempts: u32) -> Self {
        self.attempts = Some(attempts);
        self
    }

    /// Send an `Idempotency-Key` with every new task, so that a repeated
    /// request never creates a second task. Default `true`.
    pub fn idempotency(mut self, idempotency: bool) -> Self {
        self.idempotency = Some(idempotency);
        self
    }

    /// Your own HTTP client, for a proxy to the API, custom TLS or connection
    /// limits. Its own connect timeout and redirect policy apply; the client the
    /// SDK creates follows no redirects.
    pub fn http_client(mut self, http_client: reqwest::Client) -> Self {
        self.http_client = Some(http_client);
        self
    }

    #[cfg(test)]
    pub(crate) fn clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn build(self) -> Result<SkipCap> {
        let api_key = self
            .api_key
            .or_else(|| env("SKIPCAP_API_KEY"))
            .filter(|key| !key.is_empty())
            .ok_or_else(|| {
                Error::InvalidArgument(
                    "no API key: pass one to SkipCap::builder().api_key() or set SKIPCAP_API_KEY"
                        .to_owned(),
                )
            })?;
        let base_url = self
            .base_url
            .or_else(|| env("SKIPCAP_BASE_URL"))
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());
        match reqwest::Url::parse(&base_url) {
            Ok(url) if matches!(url.scheme(), "http" | "https") && url.has_host() => {}
            Ok(_) => {
                return Err(Error::InvalidArgument(
                    "invalid base URL: must be an http or https URL with a host".to_owned(),
                ));
            }
            Err(error) => {
                return Err(Error::InvalidArgument(format!("invalid base URL: {error}")));
            }
        }
        self.timeouts.check()?;
        let attempts = self.attempts.unwrap_or(DEFAULT_ATTEMPTS);
        if attempts == 0 {
            return Err(Error::InvalidArgument(
                "attempts must be at least 1".to_owned(),
            ));
        }
        let http = match self.http_client {
            Some(http) => http,
            // reqwest sets no limit on connections per host and keeps every idle
            // one, so concurrent calls are never queued by the client. A redirect
            // is returned as an error: a resent POST could create a second task.
            None => reqwest::Client::builder()
                .connect_timeout(self.timeouts.connect)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|error| {
                    Error::InvalidArgument(format!("cannot create the HTTP client: {error}"))
                })?,
        };
        Ok(SkipCap {
            transport: Arc::new(Transport {
                http,
                base_url: base_url.trim_end_matches('/').to_owned(),
                api_key,
                clock: self.clock,
            }),
            timeouts: self.timeouts,
            attempts,
            idempotency: self.idempotency.unwrap_or(true),
            task_secrets: Arc::new(Mutex::new(VecDeque::new())),
        })
    }
}

/// A URL for `Debug`, without a user name or password in it.
fn without_credentials(url: &str) -> String {
    match reqwest::Url::parse(url) {
        Ok(mut url) => {
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.to_string()
        }
        Err(_) => "<invalid URL>".to_owned(),
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

impl SkipCap {
    /// A client with the API key from `SKIPCAP_API_KEY` and default settings.
    pub fn new() -> Result<Self> {
        Self::builder().build()
    }

    pub fn builder() -> SkipCapBuilder {
        SkipCapBuilder::default()
    }

    /// A client with other timeouts that shares this client's connection.
    pub fn with_timeouts(&self, timeouts: Timeouts) -> Result<Self> {
        timeouts.check()?;
        Ok(Self {
            timeouts,
            ..self.clone()
        })
    }

    /// Read the text in an image.
    pub async fn image(&self, task: ImageTask) -> Result<Solution> {
        self.solve(task).await
    }

    /// Answer a question given as text.
    pub async fn text(&self, task: TextTask) -> Result<Solution> {
        self.solve(task).await
    }

    /// Select the matching tiles of a grid image.
    pub async fn grid(&self, task: GridTask) -> Result<Solution> {
        self.solve(task).await
    }

    /// Get a reCAPTCHA v2 token.
    pub async fn recaptcha_v2(&self, task: RecaptchaV2Task) -> Result<Solution> {
        self.solve(task).await
    }

    /// Get a reCAPTCHA v3 token.
    pub async fn recaptcha_v3(&self, task: RecaptchaV3Task) -> Result<Solution> {
        self.solve(task).await
    }

    /// Get a Turnstile token.
    pub async fn turnstile(&self, task: TurnstileTask) -> Result<Solution> {
        self.solve(task).await
    }

    /// Get an AWS WAF token.
    pub async fn aws_waf(&self, task: AwsWafTask) -> Result<Solution> {
        self.solve(task).await
    }

    /// Get an hCaptcha token.
    pub async fn hcaptcha(&self, task: HCaptchaTask) -> Result<Solution> {
        self.solve(task).await
    }

    /// Generate an Akamai Web challenge payload.
    pub async fn akamai_web(&self, task: AkamaiWebTask) -> Result<Solution> {
        self.solve(task).await
    }

    /// Solve a task of any kind in one call and return its [`Solution`].
    ///
    /// If the answer is not ready within the request, the client keeps waiting
    /// for the same task. Fails with [`Error::TaskFailed`] when the task is not
    /// solved and [`Error::DeadlineExceeded`] when the deadline passes first.
    pub async fn solve(&self, task: impl Into<Task>) -> Result<Solution> {
        self.solve_with(task, SolveOptions::default()).await
    }

    /// [`solve`](Self::solve) with settings for this call.
    pub async fn solve_with(
        &self,
        task: impl Into<Task>,
        options: SolveOptions,
    ) -> Result<Solution> {
        self.run_solve(task.into(), options).await
    }

    /// Create a task and return its `task_id` at once.
    ///
    /// Keeps task-bound secrets in a bounded in-memory ring of up to 1,024 recent
    /// `task_id`s on this client so errors from subsequent polling and feedback
    /// calls continue to redact them.
    pub async fn submit(&self, task: impl Into<Task>) -> Result<String> {
        self.submit_with(task, SubmitOptions::default()).await
    }

    /// [`submit`](Self::submit) with settings for this call.
    pub async fn submit_with(
        &self,
        task: impl Into<Task>,
        options: SubmitOptions,
    ) -> Result<String> {
        self.run_submit(task.into(), options).await
    }

    /// One look at the task: its [`Solution`], or `None` while it is still being
    /// solved. Fails with [`Error::TaskFailed`] when the task failed.
    ///
    /// Redacts secrets from the API key and from up to 1,024 recent `task_id`s
    /// tracked by this client.
    pub async fn result(&self, task_id: &str) -> Result<Option<Solution>> {
        self.run_result(task_id, Duration::ZERO).await
    }

    /// [`result`](Self::result), but the API waits up to `wait` (whole seconds,
    /// 60 at most) for the task to finish before it answers.
    pub async fn result_with_wait(
        &self,
        task_id: &str,
        wait: Duration,
    ) -> Result<Option<Solution>> {
        self.run_result(task_id, wait).await
    }

    /// Wait until the task finishes and return its [`Solution`]. The API answers
    /// as soon as the task finishes; the wait ends after 300 s.
    ///
    /// Redacts secrets from the API key and from up to 1,024 recent `task_id`s
    /// tracked by this client.
    pub async fn wait(&self, task_id: &str) -> Result<Solution> {
        self.wait_with(task_id, WaitOptions::default()).await
    }

    /// [`wait`](Self::wait) with settings for this call. With an interval the
    /// client asks every `interval` instead, for up to 180 s.
    pub async fn wait_with(&self, task_id: &str, options: WaitOptions) -> Result<Solution> {
        self.run_wait(task_id, options).await
    }

    /// Tell whether the answer worked on the target site.
    ///
    /// Send it within 5 minutes after the task is solved; a new report for the
    /// same task replaces the previous one. The client never sends a report by
    /// itself. Errors redact secrets from the API key and up to 1,024 recent
    /// `task_id`s tracked by this client.
    pub async fn report(&self, task_id: &str, verdict: Verdict) -> Result<()> {
        self.run_report(task_id, verdict).await
    }
}
