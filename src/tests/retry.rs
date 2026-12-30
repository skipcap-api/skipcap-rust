use std::time::Duration;

use serde_json::json;

use super::*;
use crate::{
    AwsWafTask, HCaptchaEnterprisePayload, HCaptchaTask, ImageTask, ProxyType, RecaptchaV2Task,
    SolveOptions, SubmitOptions, TaskProxy, TextTask, Timeouts, TurnstileTask, Verdict, codes,
};

fn no_key(server: &Server) -> (SkipCap, Arc<FakeClock>) {
    client_with(server, |b| b.idempotency(false))
}

fn short_request() -> Timeouts {
    Timeouts {
        request: Duration::from_millis(50),
        ..Timeouts::default()
    }
}

/// A base URL where nothing listens.
async fn closed_port() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    url
}

#[tokio::test]
async fn a_500_on_solve_without_an_idempotency_key_is_not_repeated() {
    let server = Server::replies(vec![api_error(500, "internal_error"), completed("ok")]).await;
    let (skipcap, _) = no_key(&server);
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::Server));
    assert_eq!(error.code(), Some("internal_error"));
    assert_eq!(server.calls().len(), 1);
    assert_eq!(server.calls()[0].header("Idempotency-Key"), None);
}

#[tokio::test]
async fn a_500_on_solve_with_an_idempotency_key_is_repeated_with_the_same_key() {
    let server = Server::replies(vec![
        api_error(500, "internal_error"),
        api_error(500, "unknown_status"),
        completed("ok"),
    ])
    .await;
    let (skipcap, _) = client(&server);
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "ok");
    let calls = server.calls();
    assert_eq!(calls.len(), 3);
    assert!(
        calls
            .iter()
            .all(|c| c.header("Idempotency-Key") == calls[0].header("Idempotency-Key"))
    );
}

#[tokio::test]
async fn an_own_idempotency_key_is_sent_unchanged_in_every_repeat() {
    let server = Server::replies(vec![api_error(500, "internal_error"), processing()]).await;
    let (skipcap, _) = client(&server);
    let options = SubmitOptions::new().idempotency_key("order-42");
    skipcap
        .submit_with(TextTask::new("2 + 2?"), options)
        .await
        .unwrap();
    let keys: Vec<_> = server
        .calls()
        .iter()
        .map(|c| c.header("Idempotency-Key").map(str::to_owned))
        .collect();
    assert_eq!(
        keys,
        [Some("order-42".to_owned()), Some("order-42".to_owned())]
    );
}

#[tokio::test]
async fn rate_limit_as_text_and_as_json_pauses_15_s_then_again() {
    let forms = [
        Reply::text(429, "ERROR_RATE_LIMIT"),
        Reply::json(429, json!({"status": 0, "request": "ERROR_RATE_LIMIT"})),
    ];
    for form in forms {
        let server = Server::replies(vec![form, completed("ok")]).await;
        let (skipcap, clock) = no_key(&server);
        let solution = skipcap.image(ImageTask::from_base64("AAAA")).await.unwrap();
        assert_eq!(solution.answer, "ok");
        assert_eq!(clock.sleeps(), [15.0]);
    }
    let server = Server::replies(vec![Reply::text(429, "ERROR_RATE_LIMIT")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap
        .image(ImageTask::from_base64("AAAA"))
        .await
        .unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::RateLimit));
    assert_eq!(error.code(), Some("ERROR_RATE_LIMIT"));
    assert_eq!(server.calls().len(), 3);
}

#[tokio::test]
async fn retry_after_sets_the_pause() {
    let server = Server::replies(vec![rate_limited("3"), processing()]).await;
    let (skipcap, clock) = client(&server);
    skipcap.result(TASK_ID).await.unwrap();
    assert_eq!(clock.sleeps(), [3.0]);
}

#[tokio::test]
async fn quota_exceeded_is_not_repeated_and_is_not_a_rate_limit() {
    let server = Server::replies(vec![api_error(429, "quota_exceeded"), completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::QuotaExceeded));
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn never_repeated_not_configured_409_and_other_4xx() {
    let cases = [
        (
            api_error(503, "recaptcha_not_configured"),
            ApiErrorKind::Server,
        ),
        (
            api_error(503, codes::AWS_WAF_NOT_CONFIGURED),
            ApiErrorKind::Server,
        ),
        (
            api_error(503, codes::HCAPTCHA_NOT_CONFIGURED),
            ApiErrorKind::Server,
        ),
        (api_error(409, "task_not_completed"), ApiErrorKind::Other),
        (
            api_error(422, "invalid_page_url"),
            ApiErrorKind::InvalidRequest,
        ),
        (
            api_error(422, codes::INVALID_PARAMS),
            ApiErrorKind::InvalidRequest,
        ),
        (
            api_error(401, "invalid_api_key"),
            ApiErrorKind::Authentication,
        ),
    ];
    for (reply, expected) in cases {
        let server = Server::replies(vec![reply, completed("ok")]).await;
        let (skipcap, _) = client(&server);
        let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
        assert_eq!(kind(&error), Some(expected));
        assert_eq!(server.calls().len(), 1);
    }
    let server = Server::replies(vec![api_error(409, "report_window_expired")]).await;
    let (skipcap, _) = client(&server);
    skipcap.report(TASK_ID, Verdict::Good).await.unwrap_err();
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn a_503_before_the_task_exists_is_repeated_even_without_a_key() {
    let server = Server::replies(vec![
        api_error(503, "no_slot_available"),
        api_error(503, "quota_unavailable"),
        completed("ok"),
    ])
    .await;
    let (skipcap, _) = no_key(&server);
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "ok");
    assert_eq!(server.calls().len(), 3);
}

#[tokio::test]
async fn result_is_repeated_at_most_twice() {
    let server = Server::replies(vec![api_error(500, "internal_error")]).await;
    let (skipcap, clock) = client(&server);
    let error = skipcap.result(TASK_ID).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::Server));
    assert_eq!(server.calls().len(), 3);
    let sleeps = clock.sleeps();
    assert!((0.375..=0.5).contains(&sleeps[0]) && (0.75..=1.0).contains(&sleeps[1]));
}

#[tokio::test]
async fn a_5xx_that_is_not_json_is_a_server_error_with_the_raw_text() {
    let server = Server::replies(vec![Reply::text(502, "<html>Bad gateway</html>")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.result(TASK_ID).await.unwrap_err();
    let Error::Api(api) = &error else {
        panic!("{error:?}")
    };
    assert_eq!(api.kind(), ApiErrorKind::Server);
    assert_eq!(api.code(), None);
    assert_eq!(api.body(), &json!("<html>Bad gateway</html>"));
    assert_eq!(server.calls().len(), 3);

    let post = Server::replies(vec![Reply::text(502, "<html>Bad gateway</html>")]).await;
    let (skipcap, _) = no_key(&post);
    skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(post.calls().len(), 1);
}

#[tokio::test]
async fn a_post_without_a_key_is_repeated_after_a_refused_connection_only() {
    let clock = Arc::new(FakeClock::new());
    let skipcap = SkipCap::builder()
        .api_key(API_KEY)
        .base_url(closed_port().await)
        .idempotency(false)
        .clock(Clock::Fake(clock.clone()))
        .build()
        .unwrap();
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert!(matches!(error, Error::Connection { .. }), "{error:?}");
    assert_eq!(clock.sleeps().len(), 2);

    let broken = Server::replies(vec![Reply::Close]).await;
    let (skipcap, _) = no_key(&broken);
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert!(error.is_connection() && !error.is_timeout(), "{error:?}");
    assert_eq!(broken.calls().len(), 1);

    let keyed = Server::replies(vec![Reply::Close]).await;
    let (skipcap, _) = client(&keyed);
    skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(keyed.calls().len(), 3);
}

#[tokio::test]
async fn a_request_timeout_is_a_timeout_error_and_result_is_repeated() {
    let server = Server::replies(vec![Reply::Hang]).await;
    let (skipcap, _) = client_with(&server, |b| b.timeouts(short_request()));
    let error = skipcap.result(TASK_ID).await.unwrap_err();
    assert!(error.is_timeout() && error.is_connection(), "{error:?}");
    assert_eq!(server.calls().len(), 3);

    let post = Server::replies(vec![Reply::Hang]).await;
    let (skipcap, _) = client_with(&post, |b| b.timeouts(short_request()).idempotency(false));
    let error = skipcap.submit(v2()).await.unwrap_err();
    assert!(error.is_timeout(), "{error:?}");
    assert_eq!(post.calls().len(), 1);
}

#[tokio::test]
async fn the_deadline_also_stops_a_request_in_flight() {
    let server = Server::replies(vec![Reply::Hang]).await;
    let skipcap = builder(&server).build().unwrap();
    let options = SolveOptions::new().deadline(Duration::from_millis(100));
    let error = skipcap.solve_with(v2(), options).await.unwrap_err();
    assert!(
        matches!(&error, Error::DeadlineExceeded { task_id: None, .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn temporary_server_errors_without_idempotency_past_deadline_return_deadline_exceeded() {
    for reply in [
        api_error(500, "internal_error"),
        api_error(503, "idempotency_unavailable"),
    ] {
        let clock = Arc::new(FakeClock::new());
        let shared = clock.clone();
        let server = Server::start(move |_| {
            shared.advance(secs(31));
            reply.clone()
        })
        .await;
        let skipcap = builder(&server)
            .idempotency(false)
            .clock(Clock::Fake(clock))
            .build()
            .unwrap();
        let options = SolveOptions::new().deadline(secs(30));
        let error = skipcap.solve_with(v2(), options).await.unwrap_err();
        assert!(
            matches!(
                &error,
                Error::DeadlineExceeded {
                    task_id: None,
                    source: Some(_),
                }
            ),
            "{error:?}"
        );
        assert_eq!(server.calls().len(), 1);
    }
}

#[tokio::test]
async fn error_texts_and_debug_output_never_carry_secrets() {
    let mut errors = Vec::new();
    for reply in [
        api_error(401, "invalid_api_key"),
        api_error(404, "task_not_found"),
        failed("ERROR_CAPTCHA_UNSOLVABLE"),
    ] {
        let server = Server::replies(vec![reply]).await;
        errors.push(client(&server).0.result(TASK_ID).await.unwrap_err());
    }
    let broken = Server::replies(vec![Reply::Close]).await;
    errors.push(client(&broken).0.result(TASK_ID).await.unwrap_err());
    let slow = Server::replies(vec![Reply::Hang]).await;
    let (skipcap, _) = client_with(&slow, |b| b.timeouts(short_request()));
    errors.push(skipcap.result(TASK_ID).await.unwrap_err());
    let busy = after_timeout(vec![api_error(500, "internal_error")]).await;
    let (skipcap, _) = client(&busy);
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080)
        .credentials("proxy-user", "secret-pass");
    let task = TurnstileTask::new("0x4AAA", "https://example.com/").task_proxy(proxy.clone());
    let v2_task = RecaptchaV2Task::new("6LeIx", "https://example.com/").task_proxy(proxy.clone());
    let aws_waf_task = AwsWafTask::new("https://example.com/", proxy.clone());
    let hcaptcha_task = HCaptchaTask::new(
        "10000000-ffff-ffff-ffff-000000000001",
        "https://example.com/register",
    )
    .task_proxy(proxy.clone())
    .enterprise_payload(HCaptchaEnterprisePayload::new().rqdata("secret-rqdata"));
    errors.push(skipcap.turnstile(task.clone()).await.unwrap_err());
    errors.push(skipcap.aws_waf(aws_waf_task.clone()).await.unwrap_err());
    errors.push(skipcap.hcaptcha(hcaptcha_task.clone()).await.unwrap_err());

    for error in &errors {
        for text in [
            error.to_string(),
            format!("{error:?}"),
            format!("{error:#?}"),
        ] {
            assert!(!text.contains(API_KEY), "{text}");
            assert!(!text.contains("secret-pass"), "{text}");
            assert!(!text.contains("secret-rqdata"), "{text}");
            assert!(!text.contains("proxy-user"), "{text}");
        }
    }
    let server = Server::replies(vec![completed("03AFcWeA-secret-token")]).await;
    let (skipcap, _) = client(&server);
    let solution = skipcap.recaptcha_v2(v2()).await.unwrap();
    let image = ImageTask::from_bytes(b"PNG-secret-bytes".to_vec());
    let base64 = ImageTask::from_base64("c2VjcmV0LWltYWdl");
    for text in [
        format!("{skipcap:?}"),
        format!("{:?}", SkipCap::builder().api_key(API_KEY)),
        format!("{solution:?}"),
        format!("{task:?}"),
        format!("{v2_task:?}"),
        format!("{aws_waf_task:?}"),
        format!("{hcaptcha_task:?}"),
        format!("{proxy:?}"),
        format!("{proxy:#?}"),
        format!("{image:?}"),
        format!("{base64:?}"),
    ] {
        for secret in [
            API_KEY,
            "secret-token",
            "secret-pass",
            "secret-rqdata",
            "PNG-secret",
            "c2VjcmV0LWltYWdl",
        ] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}
