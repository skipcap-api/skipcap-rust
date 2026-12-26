use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;
use crate::clock::fake::FakeClock;
use crate::{SolveOptions, SubmitOptions, TextTask, Verdict};

#[tokio::test]
async fn the_long_wait_goes_on_through_transient_failures() {
    let server = after_timeout(vec![
        Reply::Close,
        api_error(500, "internal_error"),
        api_error(500, "unknown_status"),
        Reply::text(502, "<html>Bad gateway</html>"),
        api_error(503, "no_slot_available"),
        rate_limited("7"),
        Reply::text(429, "ERROR_RATE_LIMIT"),
        completed("token"),
    ])
    .await;
    let (skipcap, clock) = client(&server);
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "token");
    assert_eq!(results(&server).len(), 8);
    let sleeps = clock.sleeps();
    assert_eq!(sleeps.len(), 7);
    assert_eq!(&sleeps[5..], [7.0, 15.0]);
    assert_eq!(
        server
            .paths()
            .iter()
            .filter(|p| *p == "POST /api/solve")
            .count(),
        1
    );
}

#[tokio::test]
async fn wait_without_an_interval_goes_on_through_transient_failures_too() {
    let busy = api_error(500, "internal_error");
    let server = Server::replies(vec![busy.clone(), busy.clone(), busy, completed("token")]).await;
    let (skipcap, _) = client(&server);
    assert_eq!(skipcap.wait(TASK_ID).await.unwrap().answer, "token");
    assert_eq!(server.calls().len(), 4);
}

#[tokio::test]
async fn retry_after_is_honored_and_cut_to_120_s_while_waiting() {
    let server = Server::replies(vec![
        rate_limited("0"),
        rate_limited("300"),
        completed("token"),
    ])
    .await;
    let (skipcap, clock) = client(&server);
    skipcap.wait(TASK_ID).await.unwrap();
    assert_eq!(clock.sleeps(), [0.0, 120.0]);
}

#[tokio::test]
async fn transient_failures_until_the_deadline_keep_the_last_error() {
    let server = after_timeout(vec![api_error(500, "internal_error")]).await;
    let (skipcap, clock) = client(&server);
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    let Error::DeadlineExceeded { task_id, source } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(task_id.as_deref(), Some(TASK_ID));
    assert_eq!(source.as_deref().and_then(kind), Some(ApiErrorKind::Server));
    assert!(clock.elapsed() <= secs(300));
    assert_eq!(
        server
            .paths()
            .iter()
            .filter(|p| *p == "POST /api/solve")
            .count(),
        1
    );
}

#[tokio::test]
async fn these_end_the_long_wait_at_once() {
    let cases = [
        (
            api_error(404, "task_not_found"),
            Some(ApiErrorKind::NotFound),
        ),
        (
            api_error(400, "invalid_wait"),
            Some(ApiErrorKind::InvalidRequest),
        ),
        (
            api_error(401, "invalid_api_key"),
            Some(ApiErrorKind::Authentication),
        ),
        (
            api_error(429, "quota_exceeded"),
            Some(ApiErrorKind::QuotaExceeded),
        ),
        (api_error(403, "forbidden"), Some(ApiErrorKind::Other)),
        (failed("ERROR_BAD_PROXY"), None),
    ];
    for (reply, expected) in cases {
        let server = after_timeout(vec![reply, completed("token")]).await;
        let (skipcap, clock) = client(&server);
        let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
        assert_eq!(kind(&error), expected, "{error}");
        assert!(!matches!(error, Error::DeadlineExceeded { .. }));
        assert_eq!(results(&server).len(), 1);
        assert!(clock.sleeps().is_empty());
    }
}

#[tokio::test]
async fn result_rate_limit_in_every_form() {
    let forms = [
        (Reply::text(429, "ERROR_RATE_LIMIT"), 15.0),
        (
            Reply::json(429, json!({"status": 0, "request": "ERROR_RATE_LIMIT"})),
            15.0,
        ),
        (rate_limited("5"), 5.0),
    ];
    for (form, pause) in forms {
        let server = Server::replies(vec![form.clone(), completed("token")]).await;
        let (skipcap, clock) = client(&server);
        let solution = skipcap.result(TASK_ID).await.unwrap().unwrap();
        assert_eq!(solution.answer, "token");
        assert_eq!(clock.sleeps(), [pause]);

        let refused = Server::replies(vec![form]).await;
        let (skipcap, _) = client(&refused);
        let error = skipcap.result(TASK_ID).await.unwrap_err();
        assert_eq!(kind(&error), Some(ApiErrorKind::RateLimit));
        assert_eq!(error.code(), Some("ERROR_RATE_LIMIT"));
        assert_eq!(refused.calls().len(), 3);
    }
}

#[tokio::test]
async fn retry_after_above_120_s_ends_a_single_call() {
    let server = Server::replies(vec![rate_limited("121"), completed("token")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap
        .result_with_wait(TASK_ID, secs(10))
        .await
        .unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::RateLimit));
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn idempotency_unavailable_is_repeated_with_the_same_key() {
    let server = Server::replies(vec![
        api_error(503, "idempotency_unavailable"),
        completed("ok"),
    ])
    .await;
    let (skipcap, _) = client(&server);
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "ok");
    let keys: Vec<_> = server
        .calls()
        .iter()
        .map(|c| c.header("Idempotency-Key").unwrap().to_owned())
        .collect();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0], keys[1]);
}

#[tokio::test]
async fn other_idempotency_errors_are_not_repeated() {
    for (status, code) in [
        (400, "invalid_idempotency_key"),
        (409, "idempotency_conflict"),
    ] {
        let server = Server::replies(vec![api_error(status, code), completed("ok")]).await;
        let (skipcap, _) = client(&server);
        let options = SubmitOptions::new().idempotency_key("order-42");
        let error = skipcap
            .submit_with(TextTask::new("2 + 2?"), options)
            .await
            .unwrap_err();
        assert_eq!(kind(&error), Some(ApiErrorKind::InvalidRequest), "{code}");
        assert_eq!(error.code(), Some(code));
        assert_eq!(server.calls().len(), 1);
    }
}

#[tokio::test]
async fn other_409s_stay_a_plain_api_error() {
    let server = Server::replies(vec![api_error(409, "task_not_completed")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.report(TASK_ID, Verdict::Bad).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::Other));
}

#[tokio::test]
async fn less_than_1_s_left_ends_without_another_request() {
    let clock = Arc::new(FakeClock::new());
    let shared = clock.clone();
    let server = Server::start(move |call| {
        if call.path == "/api/solve" {
            shared.advance(std::time::Duration::from_millis(29_500));
            return solve_timeout();
        }
        completed("token")
    })
    .await;
    let skipcap = builder(&server).clock(Clock::Fake(clock)).build().unwrap();
    let options = SolveOptions::new().deadline(secs(30));
    let error = skipcap.solve_with(v2(), options).await.unwrap_err();
    assert!(matches!(error, Error::DeadlineExceeded { .. }));
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn the_wait_asks_for_the_whole_seconds_left() {
    let clock = Arc::new(FakeClock::new());
    let shared = clock.clone();
    let waits = Arc::new(Mutex::new(Vec::new()));
    let seen = waits.clone();
    let server = Server::start(move |call| {
        if call.path == "/api/solve" {
            shared.advance(std::time::Duration::from_millis(500));
            return solve_timeout();
        }
        seen.lock().unwrap().push(call.query["wait"].clone());
        completed("token")
    })
    .await;
    let skipcap = builder(&server).clock(Clock::Fake(clock)).build().unwrap();
    let options = SolveOptions::new().deadline(secs(30));
    skipcap.solve_with(v2(), options).await.unwrap();
    assert_eq!(*waits.lock().unwrap(), ["29"]);
}
