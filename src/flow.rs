//! How the client gets an answer: solve, the long wait, polling and reports.

use std::time::{Duration, Instant};

use reqwest::Method;
use serde_json::{Map, Value, json};

use crate::client::{
    Billing, SkipCap, Solution, SolveOptions, SubmitOptions, Verdict, WaitOptions,
};
use crate::codes;
use crate::error::{Error, Result};
use crate::http::{MAX_RETRY_AFTER, Reply, Request, Retry, backoff, extract_body_secrets};
use crate::task::Task;

const MAX_TRACKED_TASK_SECRETS: usize = 1024;
const MAX_TRACKED_TASK_SECRET_BYTES: usize = 4 * 1024 * 1024;

fn secret_slice_bytes(secrets: &[String]) -> usize {
    secrets.iter().map(String::len).sum()
}

pub(crate) const MAX_WAIT: u64 = 60;
const RESEND_PAUSE: Duration = Duration::from_secs(10);
/// How much sooner than its timeout a waiting request asks the API to answer.
const WAIT_MARGIN: Duration = Duration::from_secs(5);
/// The shortest timeout of a waiting request that leaves room for the wait.
pub(crate) const MIN_LONG_REQUEST: Duration = Duration::from_secs(10);

/// The task ID and the Solution of a task result; `None` while it is processing.
/// A `processing` answer without a task ID is about the `requested` task.
fn task_state(reply: &Reply, requested: Option<&str>) -> Result<(String, Option<Solution>)> {
    let Some(body) = reply.json.as_ref().and_then(Value::as_object) else {
        return Err(reply.unexpected());
    };
    let status = body.get("status").and_then(Value::as_str);
    let task_id = match (task_id_of(body), requested) {
        (Some(task_id), _) => task_id,
        (None, Some(requested)) if status == Some("processing") => requested.to_owned(),
        _ => return Err(reply.unexpected()),
    };
    match status {
        Some("processing") => Ok((task_id, None)),
        Some("completed") => {
            let Some(answer) = body.get("answer").and_then(Value::as_str) else {
                return Err(reply.unexpected());
            };
            let metadata = match body.get("metadata") {
                Some(Value::Object(metadata)) => metadata.clone(),
                _ => Map::new(),
            };
            Ok((
                task_id.clone(),
                Some(Solution {
                    task_id,
                    answer: answer.to_owned(),
                    solve_time_ms: metadata.get("solve_time_ms").and_then(Value::as_u64),
                    user_agent: metadata
                        .get("user_agent")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    resp_key: metadata
                        .get("resp_key")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    request_id: reply.request_id.clone(),
                    metadata,
                    billing: billing_of(body),
                }),
            ))
        }
        Some("failed") => {
            let mut redacted = Value::Object(body.clone());
            reply.redact_value(&mut redacted);
            let error = redacted.get("error").cloned().unwrap_or(Value::Null);
            let Some(code) = error["code"].as_str() else {
                return Err(reply.unexpected());
            };
            // Every CAPTCHA task fails with solver_error; the message names the reason.
            let code = match error["message"].as_str() {
                Some(message) if code == "solver_error" && !message.is_empty() => message,
                _ => code,
            };
            let billing = redacted.as_object().and_then(billing_of);
            Err(Error::TaskFailed {
                task_id,
                code: reply.redact(code),
                billing,
                akamai_failure: crate::http::parse_akamai_failure(&error["akamai_failure"])
                    .map(Box::new),
            })
        }
        _ => Err(reply.unexpected()),
    }
}

/// `None` when billing is missing or malformed; a reason that is not a string
/// is left out.
fn billing_of(body: &Map<String, Value>) -> Option<Billing> {
    let billing = body.get("billing")?;
    Some(Billing {
        charged: billing.get("charged")?.as_bool()?,
        reason: billing
            .get("reason")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

fn task_id_of(body: &Map<String, Value>) -> Option<String> {
    body.get("task_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// The pause before the next look after a temporary failure: what the API
/// asked for, at most [`MAX_RETRY_AFTER`].
fn requested_pause(error: &Error) -> Option<Duration> {
    error
        .requested_pause()
        .map(|pause| pause.min(MAX_RETRY_AFTER))
}

fn retry_of(key: Option<&str>) -> Retry {
    if key.is_some() {
        Retry::Safe
    } else {
        Retry::Post
    }
}

impl SkipCap {
    fn now(&self) -> Instant {
        self.transport.clock.now()
    }

    fn new_key(&self, given: Option<&str>) -> Option<String> {
        match given {
            Some(key) => Some(key.to_owned()),
            None => self.idempotency.then(|| uuid::Uuid::new_v4().to_string()),
        }
    }

    pub(crate) async fn run_solve(&self, task: Task, options: SolveOptions) -> Result<Solution> {
        let length = options.deadline.unwrap_or(if task.is_quick() {
            self.timeouts.image_deadline
        } else {
            self.timeouts.token_deadline
        });
        let end = self.now() + length;
        let mut attempts = options.attempts.unwrap_or(self.attempts);
        if attempts == 0 {
            return Err(Error::InvalidArgument(
                "attempts must be at least 1".to_owned(),
            ));
        }
        // A new task needs a new key, and a key given by the caller is never replaced.
        if options.idempotency_key.is_some() || !task.is_resendable() {
            attempts = 1;
        }
        // The deadline also bounds reading the image file.
        let left = end.saturating_duration_since(self.now());
        let body = match tokio::time::timeout(left, task.body()).await {
            Ok(body) => body?,
            Err(_) => return Err(Error::deadline(None, None)),
        };
        let mut attempt = 1;
        loop {
            let key = self.new_key(options.idempotency_key.as_deref());
            let failure = match self.solve_once(&body, key.as_deref(), end).await {
                Err(failure @ Error::TaskFailed { .. }) => failure,
                outcome => return outcome,
            };
            let resend = failure
                .code()
                .is_some_and(|code| codes::RESEND.contains(&code));
            if attempt == attempts || !resend {
                return Err(failure);
            }
            // A new task would help, but its pause does not fit the deadline.
            if self.now() + RESEND_PAUSE >= end {
                let task_id = failure.task_id().map(str::to_owned);
                return Err(Error::deadline(task_id.as_deref(), Some(failure)));
            }
            self.transport.clock.sleep(RESEND_PAUSE).await;
            attempt += 1;
        }
    }

    fn remember_task_secrets(&self, task_id: &str, body: &Value) {
        let secrets = extract_body_secrets(Some(body));
        if secrets.is_empty() {
            return;
        }
        let entry_bytes = secret_slice_bytes(&secrets);
        if entry_bytes > MAX_TRACKED_TASK_SECRET_BYTES {
            return;
        }
        if let Ok(mut guard) = self.task_secrets.lock() {
            guard.retain(|(id, _)| id != task_id);
            let mut total_bytes: usize = guard.iter().map(|(_, s)| secret_slice_bytes(s)).sum();
            while !guard.is_empty()
                && (guard.len() >= MAX_TRACKED_TASK_SECRETS
                    || total_bytes.saturating_add(entry_bytes) > MAX_TRACKED_TASK_SECRET_BYTES)
            {
                if let Some((_, evicted)) = guard.pop_front() {
                    total_bytes = total_bytes.saturating_sub(secret_slice_bytes(&evicted));
                }
            }
            guard.push_back((task_id.to_owned(), secrets));
        }
    }

    fn secrets_for_task(&self, task_id: &str) -> Vec<String> {
        let Ok(mut guard) = self.task_secrets.lock() else {
            return Vec::new();
        };
        if let Some(pos) = guard.iter().position(|(id, _)| id == task_id) {
            if let Some(entry) = guard.remove(pos) {
                let res = entry.1.clone();
                guard.push_back(entry);
                return res;
            }
        }
        Vec::new()
    }

    async fn solve_once(&self, body: &Value, key: Option<&str>, end: Instant) -> Result<Solution> {
        let extra_secrets = extract_body_secrets(Some(body));
        let request = Request {
            method: Method::POST,
            path: "/api/solve",
            query: Vec::new(),
            body: Some(body),
            idempotency_key: key,
            timeout: self.timeouts.long_request,
            extra_secrets: &[],
        };
        let reply = match self
            .transport
            .call(request, retry_of(key), Some(end), None)
            .await
        {
            Ok(reply) => reply,
            Err(Error::Api(error))
                if error.status() == 504 && error.code() == Some(codes::SOLVE_TIMEOUT) =>
            {
                // The API stopped waiting, but the task goes on: wait for the same task.
                match error.body().as_object().and_then(task_id_of) {
                    Some(task_id) => {
                        self.remember_task_secrets(&task_id, body);
                        return self.long_wait(&task_id, end, &extra_secrets).await;
                    }
                    None => return Err(Error::Api(error)),
                }
            }
            Err(error) => return Err(error),
        };
        if let Some(task_id) = reply
            .json
            .as_ref()
            .and_then(Value::as_object)
            .and_then(task_id_of)
        {
            self.remember_task_secrets(&task_id, body);
        }
        match task_state(&reply, None)? {
            (_, Some(solution)) => Ok(solution),
            (task_id, None) => self.long_wait(&task_id, end, &extra_secrets).await,
        }
    }

    /// `GET /api/result?wait=…` again and again until the deadline. Temporary
    /// failures do not end it: the task goes on.
    async fn long_wait(
        &self,
        task_id: &str,
        end: Instant,
        extra_secrets: &[String],
    ) -> Result<Solution> {
        let clock = &self.transport.clock;
        let mut retries = 0;
        let mut last: Option<Error> = None;
        loop {
            let left = end.saturating_duration_since(self.now());
            if left < Duration::from_secs(1) {
                return Err(Error::deadline(Some(task_id), last));
            }
            // The API must answer well before the request times out.
            let room = self.timeouts.long_request.saturating_sub(WAIT_MARGIN);
            let wait = left.as_secs().min(MAX_WAIT).min(room.as_secs());
            let request = Request {
                method: Method::GET,
                path: "/api/result",
                query: vec![("task_id", task_id.to_owned()), ("wait", wait.to_string())],
                body: None,
                idempotency_key: None,
                timeout: self.timeouts.long_request,
                extra_secrets,
            };
            let budget = request.timeout.min(left);
            let outcome = self.transport.exchange(&request, budget).await?;
            let error = match outcome.into_reply(&request, budget) {
                Ok(reply) => {
                    if let (_, Some(solution)) = task_state(&reply, Some(task_id))? {
                        return Ok(solution);
                    }
                    retries = 0;
                    last = None;
                    continue;
                }
                Err(error) => error,
            };
            // A timeout is transient, so a wait cut by the deadline also goes on here.
            if !error.is_transient() {
                return Err(error);
            }
            let pause = requested_pause(&error).unwrap_or_else(|| backoff(retries));
            if self.now() + pause >= end {
                return Err(Error::deadline(Some(task_id), Some(error)));
            }
            clock.sleep(pause).await;
            retries += 1;
            last = Some(error);
        }
    }

    /// `GET /api/result` at once and then every `interval` until the task
    /// finishes. Temporary failures do not end it, even after the retries of
    /// one request are used up; the deadline does.
    async fn poll(
        &self,
        task_id: &str,
        interval: Duration,
        end: Instant,
        extra_secrets: &[String],
    ) -> Result<Solution> {
        loop {
            let last = match self.get_result(task_id, 0, Some(end), extra_secrets).await {
                Ok(Some(solution)) => return Ok(solution),
                Ok(None) => None,
                Err(error) if error.is_transient() => Some(error),
                Err(error) => return Err(error),
            };
            let pause = last
                .as_ref()
                .and_then(requested_pause)
                .map_or(interval, |pause| pause.max(interval));
            if self.now() + pause >= end {
                return Err(Error::deadline(Some(task_id), last));
            }
            self.transport.clock.sleep(pause).await;
        }
    }

    async fn get_result(
        &self,
        task_id: &str,
        wait: u64,
        end: Option<Instant>,
        extra_secrets: &[String],
    ) -> Result<Option<Solution>> {
        let mut query = vec![("task_id", task_id.to_owned())];
        let mut timeout = self.timeouts.request;
        if wait > 0 {
            query.push(("wait", wait.to_string()));
            timeout = self.timeouts.long_request;
        }
        let request = Request {
            method: Method::GET,
            path: "/api/result",
            query,
            body: None,
            idempotency_key: None,
            timeout,
            extra_secrets,
        };
        let reply = self
            .transport
            .call(request, Retry::Safe, end, Some(task_id))
            .await?;
        Ok(task_state(&reply, Some(task_id))?.1)
    }

    pub(crate) async fn run_submit(&self, task: Task, options: SubmitOptions) -> Result<String> {
        let body = task.body().await?;
        let key = self.new_key(options.idempotency_key.as_deref());
        let request = Request {
            method: Method::POST,
            path: "/api/submit",
            query: Vec::new(),
            body: Some(&body),
            idempotency_key: key.as_deref(),
            timeout: self.timeouts.request,
            extra_secrets: &[],
        };
        let reply = self
            .transport
            .call(request, retry_of(key.as_deref()), None, None)
            .await?;
        let task_id = reply
            .json
            .as_ref()
            .and_then(Value::as_object)
            .and_then(task_id_of)
            .ok_or_else(|| reply.unexpected())?;
        self.remember_task_secrets(&task_id, &body);
        Ok(task_id)
    }

    pub(crate) async fn run_result(
        &self,
        task_id: &str,
        wait: Duration,
    ) -> Result<Option<Solution>> {
        if wait.as_secs() > MAX_WAIT || wait.subsec_nanos() != 0 {
            return Err(Error::InvalidArgument(format!(
                "wait must be whole seconds from 0 to {MAX_WAIT}"
            )));
        }
        let extra = self.secrets_for_task(task_id);
        self.get_result(task_id, wait.as_secs(), None, &extra).await
    }

    pub(crate) async fn run_wait(&self, task_id: &str, options: WaitOptions) -> Result<Solution> {
        let extra = self.secrets_for_task(task_id);
        match options.interval {
            None => {
                let length = options.deadline.unwrap_or(self.timeouts.token_deadline);
                self.long_wait(task_id, self.now() + length, &extra).await
            }
            Some(interval) if interval.is_zero() => Err(Error::InvalidArgument(
                "interval must be positive".to_owned(),
            )),
            Some(interval) => {
                let length = options.deadline.unwrap_or(self.timeouts.poll_deadline);
                self.poll(task_id, interval, self.now() + length, &extra)
                    .await
            }
        }
    }

    pub(crate) async fn run_report(&self, task_id: &str, verdict: Verdict) -> Result<()> {
        let extra = self.secrets_for_task(task_id);
        let body = json!({"task_id": task_id, "result": verdict.wire()});
        let request = Request {
            method: Method::POST,
            path: "/api/report",
            query: Vec::new(),
            body: Some(&body),
            idempotency_key: None,
            timeout: self.timeouts.request,
            extra_secrets: &extra,
        };
        self.transport
            .call(request, Retry::Safe, None, Some(task_id))
            .await?;
        Ok(())
    }
}
