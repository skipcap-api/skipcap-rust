use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::json;

use super::*;
use crate::{
    AwsWafTask, GridTask, HCaptchaEnterprisePayload, HCaptchaTask, ImageTask, Numeric, ProxyType,
    RecaptchaV3Task, SolveOptions, Task, TaskProxy, TextTask, TurnstileTask,
};

fn is_uuid_v4(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok_and(|uuid| uuid.get_version_num() == 4)
}

fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[tokio::test]
async fn completed_gives_a_solution_in_one_request() {
    let server = Server::replies(vec![completed_with(
        "W68hP",
        json!({"solve_time_ms": 210, "extra": 1}),
    )])
    .await;
    let (skipcap, clock) = client(&server);
    let task = ImageTask::from_bytes(b"PNG bytes".to_vec())
        .case_sensitive(true)
        .numeric(Numeric::DigitsAndLetters);
    let solution = skipcap.image(task).await.unwrap();

    assert_eq!(solution.task_id, TASK_ID);
    assert_eq!(solution.answer, "W68hP");
    assert_eq!(solution.solve_time_ms, Some(210));
    assert_eq!(solution.user_agent, None);
    assert_eq!(solution.request_id.as_deref(), Some("req_sample"));
    assert_eq!(solution.metadata["extra"], 1);
    let calls = server.calls();
    assert_eq!(server.paths(), ["POST /api/solve"]);
    let call = &calls[0];
    assert_eq!(
        call.body,
        Some(json!({
            "type": "image",
            "image": base64(b"PNG bytes"),
            "options": {"case_sensitive": true, "numeric": 4},
        }))
    );
    assert!(is_uuid_v4(call.header("Idempotency-Key").unwrap()));
    assert_eq!(call.header("User-Agent"), Some("skipcap-rust/0.3.0"));
    assert_eq!(
        call.header("Authorization"),
        Some(&*format!("Bearer {API_KEY}"))
    );
    assert_eq!(call.header("X-Request-ID"), None);
    assert!(clock.sleeps().is_empty());
}

#[tokio::test]
async fn failed_gives_task_failed_with_the_reason_from_the_message() {
    let server = Server::replies(vec![failed("ERROR_BAD_PROXY")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap
        .text(TextTask::new("What is 5 + 3?"))
        .await
        .unwrap_err();
    assert!(matches!(&error, Error::TaskFailed { task_id, code, .. }
        if task_id == TASK_ID && code == "ERROR_BAD_PROXY"));
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn a_failed_task_with_another_code_keeps_that_code() {
    let server = Server::replies(vec![failed_with("some_new_code", "anything")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.text(TextTask::new("2 + 2?")).await.unwrap_err();
    assert_eq!(error.code(), Some("some_new_code"));
}

#[tokio::test]
async fn timeout_504_then_result_wait_gives_the_same_task() {
    let server = after_timeout(vec![completed("03AFcWeA")]).await;
    let (skipcap, _) = client(&server);
    let solution = skipcap.recaptcha_v2(v2()).await.unwrap();

    assert_eq!(solution.answer, "03AFcWeA");
    assert_eq!(server.paths(), ["POST /api/solve", "GET /api/result"]);
    let result = &server.calls()[1];
    assert_eq!(result.query["task_id"], TASK_ID);
    assert_eq!(result.query["wait"], "60");
    assert_eq!(result.header("Idempotency-Key"), None);
}

#[tokio::test]
async fn timeout_504_then_processing_waits_on_the_api_again() {
    let clock = Arc::new(crate::clock::fake::FakeClock::new());
    let shared = clock.clone();
    let results = Mutex::new(0);
    let server = Server::start(move |call| {
        if call.path == "/api/solve" {
            return solve_timeout();
        }
        shared.advance(secs(60));
        let mut results = results.lock().unwrap();
        *results += 1;
        if *results < 3 {
            processing()
        } else {
            completed("token")
        }
    })
    .await;
    let skipcap = builder(&server).clock(Clock::Fake(clock)).build().unwrap();
    let task = TurnstileTask::new("0x4AAA", "https://example.com/");
    assert_eq!(skipcap.turnstile(task).await.unwrap().answer, "token");
    let paths = server.paths();
    assert_eq!(paths.iter().filter(|p| *p == "POST /api/solve").count(), 1);
    assert_eq!(paths.iter().filter(|p| *p == "GET /api/result").count(), 3);
}

#[tokio::test]
async fn timeout_504_for_an_image_is_task_failed_solve_timeout() {
    let server = after_timeout(vec![failed("solve_timeout")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap
        .image(ImageTask::from_base64("iVBORw0K"))
        .await
        .unwrap_err();
    assert!(matches!(&error, Error::TaskFailed { code, .. } if code == "solve_timeout"));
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
async fn the_deadline_gives_deadline_exceeded_with_the_task_id() {
    let clock = Arc::new(crate::clock::fake::FakeClock::new());
    let shared = clock.clone();
    let server = Server::start(move |call| {
        if call.path == "/api/solve" {
            shared.advance(secs(60));
            return solve_timeout();
        }
        shared.advance(secs(call.query["wait"].parse().unwrap()));
        processing()
    })
    .await;
    let skipcap = builder(&server).clock(Clock::Fake(clock)).build().unwrap();
    let task = RecaptchaV3Task::new("6LeIx", "https://example.com/", "login");
    let options = SolveOptions::new().deadline(secs(200));
    let error = skipcap.solve_with(task, options).await.unwrap_err();
    assert!(matches!(&error, Error::DeadlineExceeded { task_id: Some(id), .. } if id == TASK_ID));
    let waits: Vec<String> = results(&server)
        .iter()
        .map(|c| c.query["wait"].clone())
        .collect();
    assert_eq!(waits, ["60", "60", "20"]);
}

#[tokio::test]
async fn a_task_failed_for_a_reason_a_new_task_may_help_is_sent_once_more() {
    let server = Server::replies(vec![failed("ERROR_CAPTCHA_UNSOLVABLE"), completed("ok")]).await;
    let (skipcap, clock) = client(&server);
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "ok");
    assert_eq!(clock.sleeps(), [10.0]);
    let calls = server.calls();
    assert_eq!(calls.len(), 2);
    assert_ne!(
        calls[0].header("Idempotency-Key"),
        calls[1].header("Idempotency-Key")
    );
}

#[tokio::test]
async fn attempts_limit_new_tasks() {
    let server = Server::replies(vec![failed("ERROR_CAPTCHA_UNSOLVABLE")]).await;
    let (skipcap, _) = client(&server);
    let options = SolveOptions::new().attempts(3);
    skipcap.solve_with(v2(), options).await.unwrap_err();
    assert_eq!(server.calls().len(), 3);
}

#[tokio::test]
async fn no_new_task_with_one_attempt_an_own_key_or_a_challenge_page() {
    let challenge = TurnstileTask::new("0x4AAA", "https://example.com/").page_data("8b6e");
    let runs: Vec<(Task, SolveOptions)> = vec![
        (v2().into(), SolveOptions::new().attempts(1)),
        (v2().into(), SolveOptions::new().idempotency_key("my-key")),
        (challenge.into(), SolveOptions::new()),
    ];
    for (task, options) in runs {
        let server =
            Server::replies(vec![failed("ERROR_CAPTCHA_UNSOLVABLE"), completed("ok")]).await;
        let (skipcap, _) = client(&server);
        let error = skipcap.solve_with(task, options).await.unwrap_err();
        assert!(matches!(error, Error::TaskFailed { .. }));
        assert_eq!(server.calls().len(), 1);
    }
}

#[tokio::test]
async fn no_new_task_for_other_failures() {
    let server = Server::replies(vec![failed("ERROR_BAD_PROXY"), completed("ok")]).await;
    let (skipcap, _) = client(&server);
    skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn no_new_task_when_the_pause_does_not_fit_the_deadline() {
    let server = Server::replies(vec![failed("ERROR_CAPTCHA_UNSOLVABLE"), completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let options = SolveOptions::new().deadline(secs(10));
    skipcap.solve_with(v2(), options).await.unwrap_err();
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn task_fields_reach_the_api_under_their_wire_names() {
    let server = Server::replies(vec![completed_with(
        "token",
        json!({"user_agent": "Mozilla/5.0 Sample"}),
    )])
    .await;
    let (skipcap, _) = client(&server);
    let task = TurnstileTask::new("0x4AAA", "https://example.com/")
        .action("managed")
        .data("3f1c")
        .page_data("8b6e")
        .user_agent("Mozilla/5.0 Sample")
        .task_proxy(
            TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("user", "pass"),
        );
    let solution = skipcap.turnstile(task).await.unwrap();
    assert_eq!(solution.user_agent.as_deref(), Some("Mozilla/5.0 Sample"));

    let grid = GridTask::from_base64("R0lG", "Select all buses")
        .rows(4)
        .cols(4);
    skipcap.grid(grid).await.unwrap();
    let v3 = RecaptchaV3Task::new("6LeIx", "https://example.com/login", "login");
    skipcap.recaptcha_v3(v3).await.unwrap();
    skipcap.recaptcha_v2(v2()).await.unwrap();
    skipcap
        .recaptcha_v2(v2().task_proxy(TaskProxy::new(ProxyType::Socks5, "203.0.113.7", 1080)))
        .await
        .unwrap();
    let text = TextTask::new("2 + 2?")
        .numeric(Numeric::DigitsOnly)
        .calc(true)
        .language("en");
    skipcap.text(text).await.unwrap();

    let bodies: Vec<_> = server
        .calls()
        .into_iter()
        .map(|c| c.body.unwrap())
        .collect();
    assert_eq!(
        bodies,
        [
            json!({
                "type": "turnstile",
                "site_key": "0x4AAA",
                "page_url": "https://example.com/",
                "options": {
                    "action": "managed",
                    "data": "3f1c",
                    "page_data": "8b6e",
                    "user_agent": "Mozilla/5.0 Sample",
                    "proxy": {"type": "http", "host": "203.0.113.7", "port": 8080, "login": "user", "password": "pass"},
                },
            }),
            json!({
                "type": "grid",
                "image": "R0lG",
                "options": {"instructions": "Select all buses", "rows": 4, "cols": 4},
            }),
            json!({
                "type": "recaptcha_v3",
                "site_key": "6LeIx",
                "page_url": "https://example.com/login",
                "options": {"action": "login"},
            }),
            json!({
                "type": "recaptcha_v2",
                "site_key": "6LeIxAcTAAAAAJcZVRqyHh71UMIEGNQ_MXjiZKhI",
                "page_url": "https://example.com/login",
            }),
            json!({
                "type": "recaptcha_v2",
                "site_key": "6LeIxAcTAAAAAJcZVRqyHh71UMIEGNQ_MXjiZKhI",
                "page_url": "https://example.com/login",
                "options": {"proxy": {"type": "socks5", "host": "203.0.113.7", "port": 1080}},
            }),
            json!({
                "type": "text",
                "text": "2 + 2?",
                "options": {"numeric": 1, "calc": true, "language": "en"},
            }),
        ]
    );
}

#[tokio::test]
async fn an_image_path_is_read_when_the_task_is_sent() {
    let dir = std::env::temp_dir().join(format!("skipcap-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("captcha.png");
    std::fs::write(&path, b"PNG bytes").unwrap();
    let server = Server::replies(vec![completed("W68hP")]).await;
    let (skipcap, _) = client(&server);
    skipcap.image(ImageTask::from_path(&path)).await.unwrap();
    assert_eq!(
        server.calls()[0].body,
        Some(json!({"type": "image", "image": base64(b"PNG bytes")}))
    );

    let missing = skipcap
        .image(ImageTask::from_path(dir.join("none.png")))
        .await;
    assert!(matches!(missing, Err(Error::Io(_))));
    assert_eq!(server.calls().len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn solve_takes_a_task_of_any_kind() {
    let server = Server::replies(vec![completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let task: Task = v2().into();
    assert_eq!(skipcap.solve(task).await.unwrap().answer, "ok");
}

#[tokio::test]
async fn grid_requires_non_empty_instructions_before_reading_image() {
    let server = Server::replies(vec![completed("click:1")]).await;
    let (skipcap, _) = client(&server);
    for bad in ["", "   \t\n"] {
        let error = skipcap
            .grid(GridTask::from_path("/definitely/nonexistent.png", bad))
            .await
            .unwrap_err();
        assert!(matches!(error, Error::InvalidArgument(_)), "{error:?}");
    }
    assert!(server.calls().is_empty());
}

#[tokio::test]
async fn empty_page_data_is_omitted_and_allows_resend() {
    let server =
        Server::replies(vec![failed("ERROR_CAPTCHA_UNSOLVABLE"), completed("token")]).await;
    let (skipcap, clock) = client(&server);
    let task = TurnstileTask::new("0x4AAA", "https://example.com/").page_data("");
    let solution = skipcap.turnstile(task).await.unwrap();
    assert_eq!(solution.answer, "token");
    assert_eq!(clock.sleeps(), [10.0]);
    let calls = server.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0].body,
        Some(json!({
            "type": "turnstile",
            "site_key": "0x4AAA",
            "page_url": "https://example.com/",
        }))
    );
}

#[tokio::test]
async fn timeout_504_without_task_id_returns_api_error() {
    let server = Server::replies(vec![Reply::json(
        504,
        json!({"error": {"code": "solve_timeout", "message": "Task did not finish in time"}}),
    )])
    .await;
    let (skipcap, _) = client(&server);
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::Server));
    assert_eq!(error.code(), Some("solve_timeout"));
    assert_eq!(server.paths(), ["POST /api/solve"]);
}

#[tokio::test]
async fn aws_waf_url_only_encodes_trimmed_url_and_allows_resend() {
    let server = Server::replies(vec![
        failed("ERROR_CAPTCHA_UNSOLVABLE"),
        completed_with(
            "aws-waf-token",
            json!({"user_agent": "Mozilla/5.0 effective"}),
        ),
    ])
    .await;
    let (skipcap, clock) = client(&server);
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("user", "pass");
    let task = AwsWafTask::new("  https://example.com/protected  ", proxy)
        .key("   ")
        .iv("")
        .challenge_script(" ")
        .captcha_script("")
        .user_agent("   ");
    let solution = skipcap.aws_waf(task).await.unwrap();
    assert_eq!(solution.answer, "aws-waf-token");
    assert_eq!(
        solution.user_agent.as_deref(),
        Some("Mozilla/5.0 effective")
    );
    assert_eq!(clock.sleeps(), [10.0]);
    let calls = server.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0].body,
        Some(json!({
            "type": "aws_waf",
            "website_url": "https://example.com/protected",
            "options": {
                "proxy": {"type": "http", "host": "203.0.113.7", "port": 8080, "login": "user", "password": "pass"},
            },
        }))
    );
}

#[tokio::test]
async fn aws_waf_challenge_params_encode_and_are_not_resent() {
    let server = Server::replies(vec![failed("ERROR_CAPTCHA_UNSOLVABLE"), completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let proxy = TaskProxy::new(ProxyType::Socks5, "203.0.113.7", 1080);
    let task = AwsWafTask::new(" https://example.com/ ", proxy)
        .key(" k-val ")
        .iv(" iv-val ")
        .context(" ctx-val ")
        .challenge_script(" https://example.com/challenge.js ")
        .captcha_script(" https://example.com/captcha.js ")
        .user_agent(" Mozilla/5.0 custom ");
    let error = skipcap.aws_waf(task).await.unwrap_err();
    assert!(matches!(error, Error::TaskFailed { .. }));
    let calls = server.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].body,
        Some(json!({
            "type": "aws_waf",
            "website_url": "https://example.com/",
            "options": {
                "proxy": {"type": "socks5", "host": "203.0.113.7", "port": 1080},
                "key": "k-val",
                "iv": "iv-val",
                "context": "ctx-val",
                "challenge_script": "https://example.com/challenge.js",
                "captcha_script": "https://example.com/captcha.js",
                "user_agent": "Mozilla/5.0 custom",
            },
        }))
    );
}

#[tokio::test]
async fn aws_waf_uses_token_deadline_and_supports_submit() {
    let clock = Arc::new(crate::clock::fake::FakeClock::new());
    let shared = clock.clone();
    let server = Server::start(move |call| {
        if call.path == "/api/submit" {
            return processing();
        }
        if call.path == "/api/solve" {
            shared.advance(secs(60));
            return solve_timeout();
        }
        shared.advance(secs(call.query["wait"].parse().unwrap()));
        processing()
    })
    .await;
    let timeouts = crate::Timeouts {
        image_deadline: secs(65),
        token_deadline: secs(100),
        ..crate::Timeouts::default()
    };
    let skipcap = builder(&server)
        .timeouts(timeouts)
        .clock(Clock::Fake(clock))
        .build()
        .unwrap();
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080);
    let task_id = skipcap
        .submit(AwsWafTask::new("https://example.com/", proxy.clone()))
        .await
        .unwrap();
    assert_eq!(task_id, TASK_ID);
    let error = skipcap
        .aws_waf(AwsWafTask::new("https://example.com/", proxy))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::DeadlineExceeded { .. }));
    let waits: Vec<_> = results(&server)
        .iter()
        .map(|c| c.query["wait"].clone())
        .collect();
    assert_eq!(waits, ["40"]);
}

#[tokio::test]
async fn aws_waf_invalid_arguments_fail_before_any_request() {
    let server = Server::replies(vec![completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080);
    let bad_proxy = TaskProxy::new(ProxyType::Http, "   ", 8080);
    let tasks = [
        AwsWafTask::new("", proxy.clone()),
        AwsWafTask::new("   \t\n", proxy.clone()),
        AwsWafTask::new("https://example.com/", bad_proxy),
        AwsWafTask::new("https://example.com/", proxy.clone()).key("k"),
        AwsWafTask::new("https://example.com/", proxy.clone()).iv("iv"),
        AwsWafTask::new("https://example.com/", proxy.clone()).context("ctx"),
        AwsWafTask::new("https://example.com/", proxy.clone())
            .key("k")
            .iv("iv")
            .context("   "),
        AwsWafTask::new("https://example.com/", proxy.clone())
            .key("k")
            .iv("")
            .context("ctx"),
        AwsWafTask::new("https://example.com/", proxy)
            .key(" ")
            .iv("iv")
            .context("ctx"),
    ];
    for task in tasks {
        let error = skipcap.aws_waf(task).await.unwrap_err();
        assert!(matches!(error, Error::InvalidArgument(_)), "{error:?}");
    }
    assert!(server.calls().is_empty());
}

#[tokio::test]
async fn aws_waf_debug_and_short_json_credentials_are_redacted() {
    let short_proxy =
        TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("usr", "pass");
    let task = AwsWafTask::new("https://example.com/", short_proxy.clone())
        .key("secret-key")
        .iv("secret-iv")
        .context("secret-ctx");
    let debug = format!("{task:?}");
    for secret in ["secret-key", "secret-iv", "secret-ctx", "usr", "pass"] {
        assert!(
            !debug.contains(secret),
            "AwsWafTask Debug leaked {secret}: {debug}"
        );
    }

    let server = Server::replies(vec![Reply::json(
        422,
        json!({
            "error": {
                "code": "invalid_proxy",
                "message": "bad proxy",
                "proxy": {"login": "usr", "password": "pass"}
            }
        }),
    )])
    .await;
    let (skipcap, _) = client(&server);
    let err = skipcap
        .aws_waf(AwsWafTask::new("https://example.com/", short_proxy))
        .await
        .unwrap_err();
    let Error::Api(api_err) = err else {
        panic!("expected ApiError, got {err:?}");
    };
    assert_eq!(
        api_err.body(),
        &json!({
            "error": {
                "code": "invalid_proxy",
                "message": "bad proxy",
                "proxy": {"login": "[redacted]", "password": "[redacted]"}
            }
        })
    );
}

#[tokio::test]
async fn hcaptcha_proxyless_allows_resend_and_reads_resp_key() {
    let server = Server::replies(vec![
        failed("ERROR_CAPTCHA_UNSOLVABLE"),
        completed_with(
            "P1_hcaptcha-token",
            json!({
                "user_agent": "Mozilla/5.0 effective",
                "resp_key": "E0_resp",
                "solve_time_ms": 120
            }),
        ),
    ])
    .await;
    let (skipcap, clock) = client(&server);
    let task = HCaptchaTask::new(
        " 10000000-ffff-ffff-ffff-000000000001 ",
        " https://example.com/register#fragment ",
    );
    let solution = skipcap.hcaptcha(task).await.unwrap();
    assert_eq!(solution.answer, "P1_hcaptcha-token");
    assert_eq!(
        solution.user_agent.as_deref(),
        Some("Mozilla/5.0 effective")
    );
    assert_eq!(solution.resp_key.as_deref(), Some("E0_resp"));
    assert_eq!(solution.solve_time_ms, Some(120));
    assert_eq!(solution.metadata["resp_key"], "E0_resp");
    assert_eq!(clock.sleeps(), [10.0]);
    let calls = server.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0].body,
        Some(json!({
            "type": "hcaptcha",
            "site_key": "10000000-ffff-ffff-ffff-000000000001",
            "website_url": "https://example.com/register#fragment",
        }))
    );
}

#[tokio::test]
async fn hcaptcha_options_encode_enterprise_payload_and_proxy() {
    let server = Server::replies(vec![completed("P1_token")]).await;
    let (skipcap, _) = client(&server);
    let proxy = TaskProxy::new(ProxyType::Socks5, "203.0.113.7", 1080);
    let task = HCaptchaTask::new(
        "10000000-ffff-ffff-ffff-000000000001",
        "https://example.com/register",
    )
    .task_proxy(proxy)
    .is_invisible(true)
    .enterprise_payload(HCaptchaEnterprisePayload::new().rqdata(" rqdata-value "))
    .domain(" hcaptcha.com ")
    .user_agent(" Mozilla/5.0 custom ")
    .fallback_to_actual_ua(false);
    skipcap.hcaptcha(task).await.unwrap();
    let calls = server.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].body,
        Some(json!({
            "type": "hcaptcha",
            "site_key": "10000000-ffff-ffff-ffff-000000000001",
            "website_url": "https://example.com/register",
            "options": {
                "proxy": {"type": "socks5", "host": "203.0.113.7", "port": 1080},
                "is_invisible": true,
                "enterprise_payload": {"rqdata": "rqdata-value"},
                "domain": "hcaptcha.com",
                "user_agent": "Mozilla/5.0 custom",
                "fallback_to_actual_ua": false,
            },
        }))
    );

    let server = Server::replies(vec![completed("P1_token")]).await;
    let (skipcap, _) = client(&server);
    let task = HCaptchaTask::new(
        "10000000-ffff-ffff-ffff-000000000001",
        "https://example.com/register",
    )
    .enterprise_payload(HCaptchaEnterprisePayload::new());
    skipcap.hcaptcha(task).await.unwrap();
    assert_eq!(
        server.calls()[0].body,
        Some(json!({
            "type": "hcaptcha",
            "site_key": "10000000-ffff-ffff-ffff-000000000001",
            "website_url": "https://example.com/register",
            "options": {"enterprise_payload": {}},
        }))
    );
}

#[tokio::test]
async fn hcaptcha_uses_token_deadline_and_supports_submit() {
    let clock = Arc::new(crate::clock::fake::FakeClock::new());
    let shared = clock.clone();
    let server = Server::start(move |call| {
        if call.path == "/api/submit" {
            return processing();
        }
        if call.path == "/api/solve" {
            shared.advance(secs(60));
            return solve_timeout();
        }
        shared.advance(secs(call.query["wait"].parse().unwrap()));
        processing()
    })
    .await;
    let timeouts = crate::Timeouts {
        image_deadline: secs(65),
        token_deadline: secs(100),
        ..crate::Timeouts::default()
    };
    let skipcap = builder(&server)
        .timeouts(timeouts)
        .clock(Clock::Fake(clock))
        .build()
        .unwrap();
    let task = || {
        HCaptchaTask::new(
            "10000000-ffff-ffff-ffff-000000000001",
            "https://example.com/register",
        )
    };
    let task_id = skipcap.submit(task()).await.unwrap();
    assert_eq!(task_id, TASK_ID);
    let error = skipcap.hcaptcha(task()).await.unwrap_err();
    assert!(matches!(error, Error::DeadlineExceeded { .. }));
    let waits: Vec<_> = results(&server)
        .iter()
        .map(|c| c.query["wait"].clone())
        .collect();
    assert_eq!(waits, ["40"]);
}

#[tokio::test]
async fn hcaptcha_invalid_arguments_fail_before_any_request() {
    let server = Server::replies(vec![completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let bad_proxy = TaskProxy::new(ProxyType::Http, " ", 8080);
    let tasks = [
        HCaptchaTask::new("", "https://example.com/register"),
        HCaptchaTask::new("   \t\n", "https://example.com/register"),
        HCaptchaTask::new("10000000-ffff-ffff-ffff-000000000001", ""),
        HCaptchaTask::new("10000000-ffff-ffff-ffff-000000000001", "   "),
        HCaptchaTask::new(
            "10000000-ffff-ffff-ffff-000000000001",
            "https://example.com/",
        )
        .task_proxy(bad_proxy),
    ];
    for task in tasks {
        let error = skipcap.hcaptcha(task).await.unwrap_err();
        assert!(matches!(error, Error::InvalidArgument(_)), "{error:?}");
    }
    assert!(server.calls().is_empty());
}

#[tokio::test]
async fn hcaptcha_debug_hides_rqdata_and_proxy_credentials() {
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("usr", "pass");
    let payload = HCaptchaEnterprisePayload::new().rqdata("secret-rqdata");
    let task = HCaptchaTask::new(
        "10000000-ffff-ffff-ffff-000000000001",
        "https://example.com/register",
    )
    .task_proxy(proxy)
    .enterprise_payload(payload.clone());
    for text in [format!("{task:?}"), format!("{payload:?}")] {
        for secret in ["secret-rqdata", "usr", "pass"] {
            assert!(
                !text.contains(secret),
                "hCaptcha Debug leaked {secret}: {text}"
            );
        }
    }
    assert!(format!("{task:?}").contains("10000000-ffff-ffff-ffff-000000000001"));
}
