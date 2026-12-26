//! The rules from the review of all SDKs (C1–C15, R1–R5), one test or more each.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::clock::fake::FakeClock;
use crate::codes;
use crate::error::ApiError;
use crate::http::parse_retry_after;
use crate::{
    ImageTask, ProxyType, RecaptchaV2Task, SolveOptions, TaskProxy, TextTask, Timeouts,
    TurnstileTask, WaitOptions,
};

fn every(seconds: u64) -> WaitOptions {
    WaitOptions::new().interval(secs(seconds))
}

fn api_kind(status: u16, code: Option<&str>) -> ApiErrorKind {
    ApiError::new(
        status,
        code.map(str::to_owned),
        String::new(),
        None,
        Value::Null,
        None,
    )
    .kind()
}

/// A client whose fake clock the server moves too.
async fn shared_clock(
    handler: impl Fn(&Call, &FakeClock) -> Reply + Send + Sync + 'static,
) -> (Server, SkipCap) {
    let clock = Arc::new(FakeClock::new());
    let shared = clock.clone();
    let server = Server::start(move |call| handler(call, &shared)).await;
    let skipcap = builder(&server).clock(Clock::Fake(clock)).build().unwrap();
    (server, skipcap)
}

#[tokio::test]
async fn c1_after_the_retries_of_a_poll_the_next_waits_for_the_asked_pause() {
    let server = Server::replies(vec![
        rate_limited("30"),
        rate_limited("30"),
        rate_limited("30"),
        completed("token"),
    ])
    .await;
    let (skipcap, clock) = client(&server);
    skipcap.wait_with(TASK_ID, every(5)).await.unwrap();
    assert_eq!(clock.sleeps(), [30.0, 30.0, 30.0]);

    let server = Server::replies(vec![
        Reply::text(429, "ERROR_RATE_LIMIT"),
        completed("token"),
    ])
    .await;
    let (skipcap, clock) = client(&server);
    skipcap.wait_with(TASK_ID, every(5)).await.unwrap();
    assert_eq!(clock.sleeps(), [15.0]);
}

#[tokio::test]
async fn c1_a_pause_that_does_not_fit_ends_polling_at_once() {
    let server = Server::replies(vec![rate_limited("20")]).await;
    let (skipcap, clock) = client(&server);
    let error = skipcap
        .wait_with(TASK_ID, every(5).deadline(secs(45)))
        .await
        .unwrap_err();
    let Error::DeadlineExceeded { source, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(
        source.as_deref().and_then(kind),
        Some(ApiErrorKind::RateLimit)
    );
    assert_eq!(server.calls().len(), 3);
    assert_eq!(clock.sleeps(), [20.0, 20.0]);
}

#[tokio::test]
async fn c2_a_new_task_that_does_not_fit_the_deadline_is_deadline_exceeded() {
    let server = Server::replies(vec![failed("ERROR_CAPTCHA_UNSOLVABLE"), completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let options = SolveOptions::new().deadline(secs(10));
    let error = skipcap.solve_with(v2(), options).await.unwrap_err();
    let Error::DeadlineExceeded { task_id, source } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(task_id.as_deref(), Some(TASK_ID));
    assert!(
        matches!(source.as_deref(), Some(Error::TaskFailed { code, .. })
        if code == "ERROR_CAPTCHA_UNSOLVABLE")
    );
    assert_eq!(server.calls().len(), 1);

    // Without attempts left it stays the failure of the task.
    let server = Server::replies(vec![failed("ERROR_CAPTCHA_UNSOLVABLE")]).await;
    let (skipcap, _) = client(&server);
    let options = SolveOptions::new().attempts(1).deadline(secs(10));
    let error = skipcap.solve_with(v2(), options).await.unwrap_err();
    assert!(matches!(error, Error::TaskFailed { .. }), "{error:?}");
}

#[test]
fn c3_error_kinds_need_status_and_code() {
    use ApiErrorKind::*;
    assert_eq!(api_kind(429, Some("ERROR_RATE_LIMIT")), RateLimit);
    assert_eq!(api_kind(429, Some("quota_exceeded")), QuotaExceeded);
    assert_eq!(api_kind(429, None), Other);
    assert_eq!(api_kind(429, Some("some_new_code")), Other);
    assert_eq!(api_kind(409, Some("idempotency_conflict")), InvalidRequest);
    assert_eq!(api_kind(409, Some("task_not_completed")), Other);
    assert_eq!(api_kind(500, Some("idempotency_conflict")), Server);
    assert_eq!(api_kind(503, Some("quota_exceeded")), Server);
    assert_eq!(api_kind(502, None), Server);
    assert_eq!(api_kind(401, Some("ERROR_RATE_LIMIT")), Authentication);
    assert_eq!(api_kind(422, None), InvalidRequest);
}

#[tokio::test]
async fn c3_a_429_without_a_code_is_a_plain_api_error_and_not_repeated() {
    let server = Server::replies(vec![Reply::text(429, "<html>Too many</html>")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.submit(TextTask::new("2 + 2?")).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::Other));
    assert_eq!(error.code(), None);
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn c4_idempotency_unavailable_is_repeated_only_with_a_key() {
    let server = Server::replies(vec![
        api_error(503, "idempotency_unavailable"),
        completed("ok"),
    ])
    .await;
    let (skipcap, _) = client_with(&server, |b| b.idempotency(false));
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(error.code(), Some("idempotency_unavailable"));
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn c5_the_wait_leaves_5_s_to_the_request_timeout() {
    let server = after_timeout(vec![api_error(500, "internal_error"), completed("token")]).await;
    let timeouts = Timeouts {
        long_request: secs(30),
        ..Timeouts::default()
    };
    let (skipcap, _) = client_with(&server, |b| b.timeouts(timeouts));
    skipcap.recaptcha_v2(v2()).await.unwrap();
    let waits: Vec<_> = results(&server)
        .iter()
        .map(|c| c.query["wait"].clone())
        .collect();
    assert_eq!(waits, ["25", "25"]);
}

#[tokio::test]
async fn c6_a_429_without_a_code_keeps_the_waits_going() {
    let gateway = Reply::text(429, "<html>Too many</html>");
    let server = after_timeout(vec![gateway.clone(), completed("token")]).await;
    let (skipcap, _) = client(&server);
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "token");

    let server = Server::replies(vec![
        gateway.clone(),
        gateway.clone(),
        gateway,
        completed("token"),
    ])
    .await;
    let (skipcap, _) = client(&server);
    assert_eq!(
        skipcap.wait_with(TASK_ID, every(5)).await.unwrap().answer,
        "token"
    );
    assert_eq!(server.calls().len(), 4);
}

#[tokio::test]
async fn r3_status_comes_before_code_in_both_waits() {
    for (reply, expected) in [
        (
            api_error(401, "internal_error"),
            ApiErrorKind::Authentication,
        ),
        (api_error(409, "ERROR_RATE_LIMIT"), ApiErrorKind::Other),
    ] {
        let server = after_timeout(vec![reply.clone(), completed("token")]).await;
        let (skipcap, _) = client(&server);
        let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
        assert_eq!(kind(&error), Some(expected));
        assert_eq!(results(&server).len(), 1);

        let server = Server::replies(vec![reply, completed("token")]).await;
        let (skipcap, _) = client(&server);
        let error = skipcap.wait_with(TASK_ID, every(5)).await.unwrap_err();
        assert_eq!(kind(&error), Some(expected));
        assert_eq!(server.calls().len(), 1);
    }
    let busy = api_error(503, "quota_exceeded");
    let server = after_timeout(vec![busy.clone(), completed("token")]).await;
    let (skipcap, _) = client(&server);
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "token");
    let server = Server::replies(vec![busy, completed("token")]).await;
    let (skipcap, _) = client(&server);
    assert_eq!(
        skipcap.wait_with(TASK_ID, every(5)).await.unwrap().answer,
        "token"
    );
}

#[tokio::test]
async fn c7_a_waiting_request_timeout_below_10_s_is_refused() {
    let short = Timeouts {
        long_request: Duration::from_millis(9_999),
        ..Timeouts::default()
    };
    let server = Server::replies(vec![completed("ok")]).await;
    let built = builder(&server).timeouts(short).build();
    assert!(matches!(built, Err(Error::InvalidArgument(_))));
    let (skipcap, _) = client(&server);
    assert!(matches!(
        skipcap.with_timeouts(short),
        Err(Error::InvalidArgument(_))
    ));
    assert!(server.calls().is_empty());
}

#[test]
fn c8_retry_after_in_seconds() {
    assert_eq!(parse_retry_after(" 7 "), Some(secs(7)));
    assert_eq!(parse_retry_after("1.5"), Some(Duration::from_millis(1500)));
    assert_eq!(parse_retry_after("-3"), Some(Duration::ZERO));
    for absent in [
        "",
        "soon",
        "NaN",
        "inf",
        "-inf",
        "Wed, 21 Oct 2026 07:28:00 GMT",
    ] {
        assert_eq!(parse_retry_after(absent), None, "{absent}");
    }
}

#[tokio::test]
async fn c8_a_negative_retry_after_means_no_pause() {
    let server = Server::replies(vec![rate_limited("-5"), completed("token")]).await;
    let (skipcap, clock) = client(&server);
    skipcap.result(TASK_ID).await.unwrap();
    assert_eq!(clock.sleeps(), [0.0]);
}

#[tokio::test]
async fn c9_secrets_echoed_by_a_server_are_redacted() {
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080)
        .credentials("proxy-user", "secret-pass");
    let server = Server::start(move |call| {
        let echo = format!(
            "bad {} and {} at http://proxy-user:secret-pass@203.0.113.7:8080",
            call.header("Authorization").unwrap_or_default(),
            call.body
                .as_ref()
                .map(|b| b["options"]["proxy"].to_string())
                .unwrap_or_default()
        );
        Reply::json(
            400,
            json!({"error": {"code": "invalid_proxy", "message": echo}, "echo": echo}),
        )
    })
    .await;
    let (skipcap, _) = client(&server);
    let task = TurnstileTask::new("0x4AAA", "https://example.com/").task_proxy(proxy);
    let error = skipcap.turnstile(task).await.unwrap_err();
    let Error::Api(api) = &error else {
        panic!("{error:?}")
    };
    for text in [
        error.to_string(),
        format!("{error:?}"),
        api.body().to_string(),
    ] {
        assert!(
            !text.contains(API_KEY)
                && !text.contains("secret-pass")
                && !text.contains("proxy-user"),
            "{text}"
        );
    }
    assert!(api.message().contains("[redacted]"));
}

#[tokio::test]
async fn c9_proxy_unreachable_keeps_the_proxy_out_and_is_not_sent_again() {
    let echo = "ERROR_BAD_PROXY http://proxy-user:secret-pass@203.0.113.7:8080";
    let server = Server::replies(vec![
        failed_with(codes::PROXY_UNREACHABLE, echo),
        completed("ok"),
    ])
    .await;
    let (skipcap, _) = client(&server);
    let proxy = TaskProxy::new(ProxyType::Socks5, "203.0.113.7", 1080)
        .credentials("proxy-user", "secret-pass");
    let task = RecaptchaV2Task::new("6LeIx", "https://example.com/").task_proxy(proxy);
    let error = skipcap.recaptcha_v2(task).await.unwrap_err();
    assert!(
        matches!(&error, Error::TaskFailed { code, .. } if code == codes::PROXY_UNREACHABLE),
        "{error:?}"
    );
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(
            !text.contains("secret-pass") && !text.contains("proxy-user"),
            "{text}"
        );
    }
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn a_wrong_task_proxy_fails_before_any_request() {
    let server = Server::replies(vec![completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let host = "203.0.113.7";
    for proxy in [
        TaskProxy::new(ProxyType::Http, "", 8080),
        TaskProxy::new(ProxyType::Http, "   \t", 8080),
        TaskProxy::new(ProxyType::Http, host, 0),
        TaskProxy::new(ProxyType::Http, host, 80).credentials("user", ""),
        TaskProxy::new(ProxyType::Http, host, 80).credentials("", "secret-pass"),
    ] {
        assert!(matches!(proxy.validate(), Err(Error::InvalidArgument(_))));
        let task = TurnstileTask::new("0x4AAA", "https://example.com/").task_proxy(proxy);
        let error = skipcap.turnstile(task).await.unwrap_err();
        assert!(matches!(error, Error::InvalidArgument(_)), "{error:?}");
        assert!(!error.to_string().contains("secret-pass"));
    }
    let valid = TaskProxy::new(ProxyType::Http, host, 8080).credentials("user", "secret-pass");
    assert!(valid.validate().is_ok());
    assert!(server.calls().is_empty());
}

#[tokio::test]
async fn an_empty_login_and_password_are_not_sent() {
    let task: crate::Task = TurnstileTask::new("0x4AAA", "https://example.com/")
        .task_proxy(TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("", ""))
        .into();
    let body = task.body().await.unwrap();
    assert_eq!(
        body["options"]["proxy"],
        json!({"type": "http", "host": "203.0.113.7", "port": 8080})
    );
}

#[tokio::test]
async fn secrets_are_counted_in_code_points() {
    // "пароль1" is 7 code points but 13 bytes: too short to hide.
    for (password, hidden) in [("пароль12", true), ("пароль1", false)] {
        let server = Server::replies(vec![Reply::json(
            422,
            json!({"error": {"code": "invalid_proxy", "message": "bad пароль12 and пароль1"}}),
        )])
        .await;
        let (skipcap, _) = client(&server);
        let proxy =
            TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("логин", password);
        let task = TurnstileTask::new("0x4AAA", "https://example.com/").task_proxy(proxy);
        let error = skipcap.turnstile(task).await.unwrap_err();
        assert_eq!(
            !error.to_string().contains("пароль12 "),
            hidden,
            "{password}: {error}"
        );
    }
}

#[tokio::test]
async fn c9_an_unexpected_success_keeps_no_answer() {
    let server = Server::replies(vec![Reply::json(
        200,
        json!({"status": "completed", "answer": "03AF-secret-token"}),
    )])
    .await;
    let (skipcap, _) = client(&server);
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    let Error::Api(api) = &error else {
        panic!("{error:?}")
    };
    assert_eq!(api.message(), "unexpected response");
    assert_eq!(api.body(), &json!({"status": "completed"}));
}

#[tokio::test]
async fn c9_no_transport_error_is_kept_and_debug_hides_secrets() {
    let broken = Server::replies(vec![Reply::Close]).await;
    let (skipcap, _) = client(&broken);
    let error = skipcap.result(TASK_ID).await.unwrap_err();
    assert!(error.is_connection());
    assert!(std::error::Error::source(&error).is_none());

    let server = Server::replies(vec![Reply::json(
        500,
        json!({"error": {"code": "internal_error", "message": "x"}, "secret": "raw-body"}),
    )])
    .await;
    let (skipcap, _) = client_with(&server, |b| b.idempotency(false));
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert!(!format!("{error:?}").contains("raw-body"), "{error:?}");

    let with_user = SkipCap::builder()
        .api_key(API_KEY)
        .base_url("https://user:url-secret@gateway.example/skipcap");
    assert!(!format!("{with_user:?}").contains("url-secret"));
    let client = with_user.build().unwrap();
    let text = format!("{client:?}");
    assert!(
        !text.contains("url-secret") && text.contains("gateway.example"),
        "{text}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn c10_r5_the_deadline_also_bounds_reading_the_image() {
    let dir = std::env::temp_dir().join(format!("skipcap-fifo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("captcha.png");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let server = Server::replies(vec![completed("ok")]).await;
    let skipcap = builder(&server).build().unwrap();
    let options = SolveOptions::new().deadline(Duration::from_millis(100));
    let error = skipcap
        .solve_with(ImageTask::from_path(&fifo), options)
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::DeadlineExceeded { task_id: None, .. }),
        "{error:?}"
    );
    assert!(server.calls().is_empty());
    // Lets the read that still waits on the pipe end.
    drop(std::fs::OpenOptions::new().write(true).open(&fifo).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn c11_an_error_message_without_a_code_is_kept() {
    let server = Server::replies(vec![Reply::json(
        500,
        json!({"error": {"message": "Gateway is down"}}),
    )])
    .await;
    let (skipcap, _) = client(&server);
    let error = skipcap.result(TASK_ID).await.unwrap_err();
    let Error::Api(api) = &error else {
        panic!("{error:?}")
    };
    assert_eq!(api.message(), "Gateway is down");
    assert_eq!(api.code(), None);
}

#[tokio::test]
async fn c12_a_ready_answer_at_the_deadline_is_returned() {
    let (_, skipcap) = shared_clock(|_, clock| {
        clock.advance(secs(31));
        completed("token")
    })
    .await;
    let options = SolveOptions::new().deadline(secs(30));
    assert_eq!(
        skipcap.solve_with(v2(), options).await.unwrap().answer,
        "token"
    );

    let (_, skipcap) = shared_clock(|call, clock| {
        if call.path == "/api/solve" {
            return solve_timeout();
        }
        clock.advance(secs(31));
        completed("token")
    })
    .await;
    let options = SolveOptions::new().deadline(secs(30));
    assert_eq!(
        skipcap.solve_with(v2(), options).await.unwrap().answer,
        "token"
    );
}

#[tokio::test]
async fn c12_a_failure_after_the_deadline_is_deadline_exceeded() {
    for reply in [api_error(500, "internal_error"), Reply::Close] {
        let (server, skipcap) = shared_clock(move |_, clock| {
            clock.advance(secs(31));
            reply.clone()
        })
        .await;
        let options = SolveOptions::new().deadline(secs(30));
        let error = skipcap.solve_with(v2(), options).await.unwrap_err();
        let Error::DeadlineExceeded {
            task_id: None,
            source: Some(_),
        } = &error
        else {
            panic!("{error:?}");
        };
        assert_eq!(server.calls().len(), 1);
    }
}

#[tokio::test]
async fn c13_r1_a_redirect_is_not_followed() {
    let target = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}/api/solve", listener.local_addr().unwrap())
    };
    let server = Server::replies(vec![Reply::text(307, "").with_header("Location", &target)]).await;
    let (skipcap, clock) = client_with(&server, |b| b.idempotency(false));
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    let Error::Api(api) = &error else {
        panic!("{error:?}")
    };
    assert_eq!((api.status(), api.kind()), (307, ApiErrorKind::Other));
    assert_eq!(server.calls().len(), 1);
    assert!(clock.sleeps().is_empty());
}

#[tokio::test]
async fn c15_processing_without_a_task_id_is_the_requested_task() {
    let bare = Reply::json(200, json!({"status": "processing"}));
    let server = after_timeout(vec![bare.clone(), completed("token")]).await;
    let (skipcap, _) = client(&server);
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "token");

    let server = Server::replies(vec![bare]).await;
    let (skipcap, _) = client(&server);
    assert!(skipcap.result(TASK_ID).await.unwrap().is_none());

    let server = Server::replies(vec![Reply::json(
        200,
        json!({"status": "failed", "error": {"code": "x"}}),
    )])
    .await;
    let (skipcap, _) = client(&server);
    let error = skipcap.result(TASK_ID).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::Other), "{error:?}");
}

#[tokio::test]
async fn r4_result_wait_must_be_whole_seconds_up_to_60() {
    let server = Server::replies(vec![processing()]).await;
    let (skipcap, _) = client(&server);
    for wait in [
        Duration::from_millis(60_500),
        Duration::from_millis(500),
        secs(61),
    ] {
        let error = skipcap.result_with_wait(TASK_ID, wait).await.unwrap_err();
        assert!(matches!(error, Error::InvalidArgument(_)), "{wait:?}");
    }
    assert!(server.calls().is_empty());
    skipcap.result_with_wait(TASK_ID, secs(60)).await.unwrap();
    assert_eq!(server.calls()[0].query["wait"], "60");
}

#[tokio::test]
async fn c9_a_short_api_key_garbles_nothing() {
    let server = after_timeout(vec![completed("token-k")]).await;
    let skipcap = SkipCap::builder()
        .api_key("k")
        .base_url(&server.url)
        .build()
        .unwrap();
    let solution = skipcap.recaptcha_v2(v2()).await.unwrap();
    assert_eq!(solution.answer, "token-k");
    assert_eq!(results(&server)[0].query["task_id"], TASK_ID);

    let server = Server::replies(vec![api_error(400, "invalid_task_kind")]).await;
    let skipcap = SkipCap::builder()
        .api_key("k")
        .base_url(&server.url)
        .build()
        .unwrap();
    let error = skipcap.result(TASK_ID).await.unwrap_err();
    assert_eq!(error.code(), Some("invalid_task_kind"));
    assert!(!error.to_string().contains("[redacted]"), "{error}");
}

#[tokio::test]
async fn c9_a_long_secret_in_a_task_id_field_is_left_alone() {
    let server = Server::start(|call| {
        if call.path == "/api/solve" {
            return Reply::json(
                504,
                json!({"task_id": format!("{API_KEY}-task"), "error": {"code": "solve_timeout"}}),
            );
        }
        completed("token")
    })
    .await;
    let (skipcap, _) = client(&server);
    skipcap.recaptcha_v2(v2()).await.unwrap();
    assert_eq!(
        results(&server)[0].query["task_id"],
        format!("{API_KEY}-task")
    );
}
