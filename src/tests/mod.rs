//! Tests against a local HTTP server; pauses pass at once on a fake clock.

mod akamai_web;
mod balance;
mod billing;
mod client;
mod concurrency;
mod polling;
mod retry;
mod review;
mod server;
mod solve;
mod wait;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::clock::Clock;
use crate::clock::fake::FakeClock;
use crate::{ApiErrorKind, Error, RecaptchaV2Task, SkipCap, SkipCapBuilder};
use server::Reply;
pub(crate) use server::{Call, Server};

pub(crate) const API_KEY: &str = "sk_test_9f8e7d6c5b4a3f2e1d0c";
pub(crate) const TASK_ID: &str = "task_01HSAMPLE";

pub(crate) fn builder(server: &Server) -> SkipCapBuilder {
    SkipCap::builder().api_key(API_KEY).base_url(&server.url)
}

/// A client on a fake clock, and the clock.
pub(crate) fn client(server: &Server) -> (SkipCap, Arc<FakeClock>) {
    client_with(server, |b| b)
}

pub(crate) fn client_with(
    server: &Server,
    settings: impl FnOnce(SkipCapBuilder) -> SkipCapBuilder,
) -> (SkipCap, Arc<FakeClock>) {
    let clock = Arc::new(FakeClock::new());
    let skipcap = settings(builder(server))
        .clock(Clock::Fake(clock.clone()))
        .build()
        .unwrap();
    (skipcap, clock)
}

pub(crate) fn v2() -> RecaptchaV2Task {
    RecaptchaV2Task::new(
        "6LeIxAcTAAAAAJcZVRqyHh71UMIEGNQ_MXjiZKhI",
        "https://example.com/login",
    )
}

pub(crate) fn completed(answer: &str) -> Reply {
    completed_with(answer, json!({"solve_time_ms": 210}))
}

pub(crate) fn completed_with(answer: &str, metadata: Value) -> Reply {
    Reply::json(
        200,
        json!({"task_id": TASK_ID, "status": "completed", "answer": answer, "metadata": metadata}),
    )
}

pub(crate) fn failed(message: &str) -> Reply {
    failed_with("solver_error", message)
}

pub(crate) fn failed_with(code: &str, message: &str) -> Reply {
    Reply::json(
        200,
        json!({"task_id": TASK_ID, "status": "failed", "error": {"code": code, "message": message}}),
    )
}

pub(crate) fn processing() -> Reply {
    Reply::json(200, json!({"task_id": TASK_ID, "status": "processing"}))
}

pub(crate) fn solve_timeout() -> Reply {
    Reply::json(
        504,
        json!({"task_id": TASK_ID, "error": {"code": "solve_timeout", "message": "Task did not finish in time"}}),
    )
}

pub(crate) fn api_error(status: u16, code: &str) -> Reply {
    Reply::json(
        status,
        json!({"error": {"code": code, "message": format!("Sample {code}")}}),
    )
}

pub(crate) fn rate_limited(retry_after: &str) -> Reply {
    api_error(429, "ERROR_RATE_LIMIT").with_header("Retry-After", retry_after)
}

pub(crate) fn kind(error: &Error) -> Option<ApiErrorKind> {
    match error {
        Error::Api(error) => Some(error.kind()),
        _ => None,
    }
}

pub(crate) fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// A server that answers `POST /api/solve` with 504 and `GET /api/result` from
/// `results` in order (the last one repeats).
pub(crate) async fn after_timeout(results: Vec<Reply>) -> Server {
    let count = std::sync::Mutex::new(0usize);
    Server::start(move |call| {
        if call.path == "/api/solve" {
            return solve_timeout();
        }
        let mut count = count.lock().unwrap();
        let reply = results[(*count).min(results.len() - 1)].clone();
        *count += 1;
        reply
    })
    .await
}

pub(crate) fn results(server: &Server) -> Vec<Call> {
    server
        .calls()
        .into_iter()
        .filter(|call| call.path == "/api/result")
        .collect()
}
