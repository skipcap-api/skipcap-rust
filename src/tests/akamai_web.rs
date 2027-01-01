use serde_json::json;

use super::*;
use crate::{
    AkamaiFailure, AkamaiFamily, AkamaiMaterial, AkamaiScriptUnit, AkamaiSecCptChallenge,
    AkamaiWebTask, AkamaiXhrOverride, Error, codes,
};

#[tokio::test]
async fn akamai_web_encodes_sensor_v3_and_xhr_overrides() {
    let server = Server::replies(vec![completed_with(
        r#"{"payload":"v1_ok"}"#,
        json!({"solve_time_ms": 410}),
    )])
    .await;
    let (skipcap, _) = client(&server);
    let mut cookies = std::collections::BTreeMap::new();
    cookies.insert("ak_bmsc".to_owned(), "secret-ak-bmsc".to_owned());
    cookies.insert(" ".to_owned(), "ignored".to_owned());
    let task = AkamaiWebTask::new(
        "  https://example.com/checkout  ",
        AkamaiMaterial::new(AkamaiFamily::SensorV3)
            .profile(" mac154 ")
            .script_url(" https://example.com/sensor.js ")
            .client_ip(" 203.0.113.10 ")
            .abck("")
            .bmsz("secret-bmsz")
            .script("window._secret=1;")
            .script_hash(format!(" {} ", "a".repeat(64)))
            .script_units(vec![
                AkamaiScriptUnit::new(" https://example.com/sensor.js ", "window._unit=1;"),
                AkamaiScriptUnit::new("   ", "window._inline=1;"),
            ])
            .xhr_overrides(vec![
                AkamaiXhrOverride::new(" /aux/config ", 200, ""),
                AkamaiXhrOverride::new("/aux/token", 201, "secret-body")
                    .content_type(" text/plain "),
            ])
            .timer_ticks(0)
            .mouse_rounds(0)
            .emit_judge_probe(false),
    )
    .user_agent(" Mozilla/5.0 Chrome/136.0 ")
    .accept_language(" en-US,en;q=0.9 ")
    .cookies(cookies);

    let sol = skipcap.akamai_web(task).await.unwrap();
    assert_eq!(sol.answer, r#"{"payload":"v1_ok"}"#);
    assert_eq!(sol.solve_time_ms, Some(410));
    assert_eq!(
        server.calls()[0].body,
        Some(json!({
            "type": "akamai_web",
            "page_url": "https://example.com/checkout",
            "user_agent": "Mozilla/5.0 Chrome/136.0",
            "accept_language": "en-US,en;q=0.9",
            "cookies": {"ak_bmsc": "secret-ak-bmsc"},
            "material": {
                "family": "sensor_v3",
                "profile": "mac154",
                "script_url": "https://example.com/sensor.js",
                "client_ip": "203.0.113.10",
                "abck": "",
                "bmsz": "secret-bmsz",
                "script": "window._secret=1;",
                "script_hash": "a".repeat(64),
                "script_units": [
                    {"src": "https://example.com/sensor.js", "code": "window._unit=1;"},
                    {"src": "", "code": "window._inline=1;"},
                ],
                "xhr_overrides": [
                    {"url_contains": "/aux/config", "status": 200, "body": ""},
                    {"url_contains": "/aux/token", "status": 201, "body": "secret-body", "content_type": "text/plain"},
                ],
                "timer_ticks": 0,
                "mouse_rounds": 0,
                "emit_judge_probe": false,
            }
        }))
    );
}

#[tokio::test]
async fn akamai_web_validation_deadlines_resend_and_redaction() {
    let server = Server::replies(vec![completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let bad = [
        AkamaiWebTask::new("  ", AkamaiMaterial::new(AkamaiFamily::SensorV3)),
        AkamaiWebTask::new(
            "https://example.com/",
            AkamaiMaterial::new(AkamaiFamily::Custom("   ".to_owned())),
        ),
        AkamaiWebTask::sec_cpt(AkamaiMaterial::new(AkamaiFamily::SecCpt).sec_cpt_cookie("  ")),
        AkamaiWebTask::new(
            "https://example.com/",
            AkamaiMaterial::new(AkamaiFamily::SensorV3)
                .script_units(vec![AkamaiScriptUnit::new("", "  ")]),
        ),
        AkamaiWebTask::new(
            "https://example.com/",
            AkamaiMaterial::new(AkamaiFamily::SensorV3)
                .xhr_overrides(vec![AkamaiXhrOverride::new("/x", 99, "")]),
        ),
    ];
    for task in bad {
        let err = skipcap.akamai_web(task).await.unwrap_err();
        assert!(matches!(err, Error::InvalidArgument(_)), "{err:?}");
    }
    assert!(server.calls().is_empty());

    // Uses token_deadline and parses structured AkamaiFailure without resending sec_cpt.
    let sec_cpt = AkamaiWebTask::sec_cpt(
        AkamaiMaterial::new(AkamaiFamily::SecCpt)
            .abck("secret-abck-val")
            .script("secret-inline-script")
            .context("secret-next-context")
            .sec_cpt_cookie("secret-sec-cpt-cookie~1")
            .script_units(vec![AkamaiScriptUnit::new(
                "https://example.com/a.js",
                "secret-unit-code",
            )])
            .xhr_overrides(vec![AkamaiXhrOverride::new(
                "secret-url-needle",
                200,
                "secret-xhr-body",
            )])
            .sec_cpt_challenge(AkamaiSecCptChallenge::new(
                "secret-challenge-token",
                100,
                "secret-challenge-nonce",
                5,
                1,
            )),
    );
    let debug = format!("{sec_cpt:?}");
    for secret in [
        "secret-abck-val",
        "secret-inline-script",
        "secret-next-context",
        "secret-sec-cpt-cookie",
        "secret-unit-code",
        "secret-url-needle",
        "secret-xhr-body",
        "secret-challenge-token",
        "secret-challenge-nonce",
    ] {
        assert!(!debug.contains(secret), "Debug leaked {secret}: {debug}");
    }

    let sec_server = Server::replies(vec![
        Reply::json(
            200,
            json!({
                "task_id": TASK_ID,
                "status": "failed",
                "error": {
                    "code": "runtime_failed",
                    "message": "failed",
                    "akamai_failure": {
                        "code": "runtime_failed",
                        "disposition": "retryable",
                        "retryable": true,
                    },
                },
                "billing": {"charged": false},
            }),
        ),
        completed("ok"),
    ])
    .await;
    let (sec_client, _) = client(&sec_server);
    let sec_err = sec_client.akamai_web(sec_cpt.clone()).await.unwrap_err();
    assert_eq!(sec_err.code(), Some(codes::RUNTIME_FAILED));
    assert_eq!(
        sec_err.akamai_failure(),
        Some(&AkamaiFailure {
            code: "runtime_failed".to_owned(),
            disposition: "retryable".to_owned(),
            retryable: true,
        })
    );
    assert_eq!(sec_server.calls().len(), 1);

    let resend_server = Server::replies(vec![
        Reply::json(
            200,
            json!({
                "task_id": TASK_ID,
                "status": "failed",
                "error": {"code": "runtime_failed", "message": "failed"},
            }),
        ),
        completed("ok2"),
    ])
    .await;
    let (resend_client, _) = client(&resend_server);
    let stateless = AkamaiWebTask::new(
        "https://example.com/",
        AkamaiMaterial::new(AkamaiFamily::SensorV3),
    );
    assert_eq!(
        resend_client
            .akamai_web(stateless.clone())
            .await
            .unwrap()
            .answer,
        "ok2"
    );
    assert_eq!(resend_server.calls().len(), 2);

    let stop_server = Server::replies(vec![
        Reply::json(
            200,
            json!({
                "task_id": TASK_ID,
                "status": "failed",
                "error": {
                    "code": "akamai_error",
                    "message": "rejected",
                    "akamai_failure": {
                        "code": "akamai_error",
                        "disposition": "evidence_only",
                        "retryable": false,
                    },
                },
            }),
        ),
        completed("ok3"),
    ])
    .await;
    let (stop_client, _) = client(&stop_server);
    let stop_err = stop_client.akamai_web(stateless.clone()).await.unwrap_err();
    assert_eq!(stop_err.code(), Some(codes::AKAMAI_ERROR));
    assert_eq!(stop_server.calls().len(), 1);

    for code in [
        codes::AKAMAI_CONTEXT_EXPIRED,
        codes::AKAMAI_CONTEXT_INVALID,
        codes::AKAMAI_SCRIPT_UNAVAILABLE,
    ] {
        let term_server = Server::replies(vec![
            Reply::json(
                200,
                json!({
                    "task_id": TASK_ID,
                    "status": "failed",
                    "error": {
                        "code": code,
                        "message": "terminal",
                        "akamai_failure": {
                            "code": code,
                            "disposition": "terminal",
                            "retryable": false,
                        },
                    },
                }),
            ),
            completed("ok-never"),
        ])
        .await;
        let (term_client, _) = client(&term_server);
        let term_err = term_client.akamai_web(stateless.clone()).await.unwrap_err();
        assert_eq!(term_err.code(), Some(code));
        assert_eq!(term_server.calls().len(), 1);
    }

    let echo_server = Server::replies(vec![Reply::json(
        422,
        json!({
            "error": {
                "code": format!("invalid_params:{API_KEY}"),
                "message": format!("bad secret-sec-cpt-cookie~1 and secret-url-needle and {API_KEY}"),
                "akamai_failure": {
                    "code": "err:secret-url-needle",
                    "disposition": "disp:secret-sec-cpt-cookie~1",
                    "retryable": false,
                }
            }
        }),
    )
    .with_header("X-Request-ID", &format!("req-{API_KEY}"))])
    .await;
    let (echo_client, _) = client(&echo_server);
    let echo_err = echo_client.akamai_web(sec_cpt.clone()).await.unwrap_err();
    let Error::Api(api_err) = echo_err else {
        panic!("expected Api error");
    };
    let af = api_err.akamai_failure().expect("redacted akamai_failure");
    for text in [
        api_err.code().unwrap_or(""),
        api_err.message(),
        api_err.request_id().unwrap_or(""),
        &api_err.body().to_string(),
        &af.code,
        &af.disposition,
    ] {
        assert!(!text.contains("secret-sec-cpt-cookie"), "leaked in {text}");
        assert!(!text.contains("secret-url-needle"), "leaked in {text}");
        assert!(!text.contains(API_KEY), "leaked in {text}");
        assert!(text.contains("[redacted]"), "missing redaction in {text}");
    }

    let fail_server = Server::replies(vec![Reply::json(
        200,
        json!({
            "task_id": TASK_ID,
            "status": "failed",
            "billing": {"charged": false, "reason": format!("why:{API_KEY}")},
            "error": {
                "code": "akamai_error:secret-url-needle",
                "message": "rejected",
                "akamai_failure": {
                    "code": "code:secret-url-needle",
                    "disposition": "disp:secret-sec-cpt-cookie~1",
                    "retryable": false,
                },
            },
        }),
    )])
    .await;
    let (fail_client, _) = client(&fail_server);
    let fail_err = fail_client.akamai_web(sec_cpt).await.unwrap_err();
    let Error::TaskFailed {
        code,
        billing: Some(billing),
        akamai_failure: Some(tf_af),
        ..
    } = fail_err
    else {
        panic!("expected TaskFailed error");
    };
    for text in [
        code.as_str(),
        billing.reason.as_deref().unwrap_or(""),
        tf_af.code.as_str(),
        tf_af.disposition.as_str(),
    ] {
        assert!(!text.contains("secret-sec-cpt-cookie"), "leaked in {text}");
        assert!(!text.contains("secret-url-needle"), "leaked in {text}");
        assert!(!text.contains(API_KEY), "leaked in {text}");
        assert!(text.contains("[redacted]"), "missing redaction in {text}");
    }
}

#[tokio::test]
async fn polling_after_processing_redacts_initial_task_secrets() {
    let mut cookies = std::collections::BTreeMap::new();
    cookies.insert("_abck".to_owned(), "secret-abck-cookie-value".to_owned());
    let task = AkamaiWebTask::new(
        "https://example.com/product",
        AkamaiMaterial::new(AkamaiFamily::SensorV3)
            .script_url("https://example.com/sensor.js")
            .script("function sensor() {}")
            .xhr_overrides(vec![AkamaiXhrOverride::new("secret-url-needle", 200, "{}")]),
    )
    .cookies(cookies);

    let fail_reply = Reply::json(
        200,
        json!({
            "task_id": TASK_ID,
            "status": "failed",
            "billing": {"charged": false, "reason": "why:secret-abck-cookie-value"},
            "error": {
                "code": "akamai_error:secret-url-needle",
                "message": format!("rejected secret-abck-cookie-value and {API_KEY}"),
                "akamai_failure": {
                    "code": "code:secret-url-needle",
                    "disposition": "disp:secret-abck-cookie-value",
                    "retryable": false,
                },
            },
        }),
    );

    // 1. solve() after 504 solve_timeout -> processing -> failed
    let solve_server =
        Server::replies(vec![solve_timeout(), processing(), fail_reply.clone()]).await;
    let (solve_client, _) = client(&solve_server);
    let solve_err = solve_client.akamai_web(task.clone()).await.unwrap_err();
    let solve_display = solve_err.to_string();
    let Error::TaskFailed {
        code,
        billing: Some(billing),
        akamai_failure: Some(af),
        ..
    } = solve_err
    else {
        panic!("expected TaskFailed error");
    };
    for text in [
        solve_display.as_str(),
        code.as_str(),
        billing.reason.as_deref().unwrap_or(""),
        af.code.as_str(),
        af.disposition.as_str(),
    ] {
        assert!(
            !text.contains("secret-abck-cookie-value"),
            "leaked in {text}"
        );
        assert!(!text.contains("secret-url-needle"), "leaked in {text}");
        assert!(!text.contains(API_KEY), "leaked in {text}");
        assert!(text.contains("[redacted]"), "missing redaction in {text}");
    }

    // 2. submit() -> wait_with() with interval -> processing -> failed
    let wait_server = Server::replies(vec![
        Reply::json(200, json!({"task_id": TASK_ID, "status": "processing"})),
        processing(),
        fail_reply,
    ])
    .await;
    let (wait_client, _) = client(&wait_server);
    let submitted_id = wait_client.submit(task.clone()).await.expect("submit id");
    let wait_err = wait_client
        .wait_with(
            &submitted_id,
            crate::WaitOptions::new().interval(std::time::Duration::from_secs(1)),
        )
        .await
        .unwrap_err();
    let wait_display = wait_err.to_string();
    let Error::TaskFailed {
        code: w_code,
        billing: Some(w_billing),
        akamai_failure: Some(w_af),
        ..
    } = wait_err
    else {
        panic!("expected TaskFailed error on wait");
    };
    for text in [
        wait_display.as_str(),
        w_code.as_str(),
        w_billing.reason.as_deref().unwrap_or(""),
        w_af.code.as_str(),
        w_af.disposition.as_str(),
    ] {
        assert!(
            !text.contains("secret-abck-cookie-value"),
            "leaked in {text}"
        );
        assert!(!text.contains("secret-url-needle"), "leaked in {text}");
        assert!(!text.contains(API_KEY), "leaked in {text}");
        assert!(text.contains("[redacted]"), "missing redaction in {text}");
    }

    // 3. submit() -> result() with solver_error message -> redacts message in code
    let solver_err_reply = Reply::json(
        200,
        json!({
            "task_id": TASK_ID,
            "status": "failed",
            "billing": {"charged": false, "reason": "why:secret-abck-cookie-value"},
            "error": {
                "code": "solver_error",
                "message": format!("rejected secret-abck-cookie-value and secret-url-needle and {API_KEY}"),
            },
        }),
    );
    let result_server = Server::replies(vec![
        Reply::json(200, json!({"task_id": TASK_ID, "status": "processing"})),
        solver_err_reply,
    ])
    .await;
    let (result_client, _) = client(&result_server);
    let result_id = result_client.submit(task).await.expect("submit id");
    let result_err = result_client.result(&result_id).await.unwrap_err();
    let result_display = result_err.to_string();
    let Error::TaskFailed {
        code: r_code,
        billing: Some(r_billing),
        ..
    } = result_err
    else {
        panic!("expected TaskFailed error on result");
    };
    for text in [
        result_display.as_str(),
        r_code.as_str(),
        r_billing.reason.as_deref().unwrap_or(""),
    ] {
        assert!(
            !text.contains("secret-abck-cookie-value"),
            "leaked in {text}"
        );
        assert!(!text.contains("secret-url-needle"), "leaked in {text}");
        assert!(!text.contains(API_KEY), "leaked in {text}");
        assert!(text.contains("[redacted]"), "missing redaction in {text}");
    }
}

#[tokio::test]
async fn report_and_followups_redact_task_secrets_from_submit_and_solve() {
    let mut cookies = std::collections::BTreeMap::new();
    cookies.insert("_abck".to_owned(), "secret-abck-cookie-value".to_owned());
    let task = AkamaiWebTask::new(
        "https://example.com/product",
        AkamaiMaterial::new(AkamaiFamily::SensorV3)
            .script_url("https://example.com/sensor.js")
            .script("function sensor() {}")
            .xhr_overrides(vec![AkamaiXhrOverride::new("secret-url-needle", 200, "{}")]),
    )
    .cookies(cookies);

    let report_echo = Reply::json(
        409,
        json!({
            "error": {
                "code": "task_not_completed",
                "message": format!("bad secret-abck-cookie-value and secret-url-needle and {API_KEY}"),
            }
        }),
    );

    // 1. submit() -> report() redacts task secrets
    let submit_server = Server::replies(vec![
        Reply::json(200, json!({"task_id": TASK_ID, "status": "processing"})),
        report_echo.clone(),
    ])
    .await;
    let (submit_client, _) = client(&submit_server);
    let submitted = submit_client.submit(task.clone()).await.expect("submit id");
    let submit_report_err = submit_client
        .report(&submitted, crate::Verdict::Bad)
        .await
        .unwrap_err();
    let submit_text = submit_report_err.to_string();
    assert!(
        !submit_text.contains("secret-abck-cookie-value"),
        "{submit_text}"
    );
    assert!(!submit_text.contains("secret-url-needle"), "{submit_text}");
    assert!(!submit_text.contains(API_KEY), "{submit_text}");
    assert!(submit_text.contains("[redacted]"), "{submit_text}");

    // 2. solve() completed -> report() redacts task secrets
    let solve_server = Server::replies(vec![completed("payload-ok"), report_echo]).await;
    let (solve_client, _) = client(&solve_server);
    let sol = solve_client
        .akamai_web(task.clone())
        .await
        .expect("solve ok");
    let solve_report_err = solve_client
        .report(&sol.task_id, crate::Verdict::Bad)
        .await
        .unwrap_err();
    let solve_text = solve_report_err.to_string();
    assert!(
        !solve_text.contains("secret-abck-cookie-value"),
        "{solve_text}"
    );
    assert!(!solve_text.contains("secret-url-needle"), "{solve_text}");
    assert!(!solve_text.contains(API_KEY), "{solve_text}");
    assert!(solve_text.contains("[redacted]"), "{solve_text}");

    // 3. solve() 504 timeout -> DeadlineExceeded -> follow-up result() redacts task secrets
    let timeout_clock = std::sync::Arc::new(crate::clock::fake::FakeClock::new());
    let server_clock = timeout_clock.clone();
    let timeout_server = Server::start(move |call| {
        if call.path == "/api/solve" {
            return solve_timeout();
        }
        if call.query.get("wait").map(String::as_str) == Some("0")
            || !call.query.contains_key("wait")
        {
            return Reply::json(
                404,
                json!({
                    "error": {
                        "code": "task_not_found",
                        "message": "missing secret-abck-cookie-value and secret-url-needle",
                    }
                }),
            );
        }
        server_clock.advance(secs(3));
        processing()
    })
    .await;
    let timeout_client = builder(&timeout_server)
        .clock(crate::clock::Clock::Fake(timeout_clock))
        .build()
        .unwrap();
    let deadline_err = timeout_client
        .solve_with(
            task,
            crate::SolveOptions::new().deadline(std::time::Duration::from_secs(2)),
        )
        .await
        .unwrap_err();
    let timed_out_id = deadline_err.task_id().expect("task id").to_owned();
    let followup_err = timeout_client.result(&timed_out_id).await.unwrap_err();
    let followup_text = followup_err.to_string();
    assert!(
        !followup_text.contains("secret-abck-cookie-value"),
        "{followup_text}"
    );
    assert!(
        !followup_text.contains("secret-url-needle"),
        "{followup_text}"
    );
    assert!(followup_text.contains("[redacted]"), "{followup_text}");
}

#[tokio::test]
async fn secret_redaction_prefix_overlap_lru_read_refresh_and_byte_cap() {
    let overlap_cookie = format!("{API_KEY}_longer_suffix_999");
    let overlap_server = Server::replies(vec![Reply::json(
        404,
        json!({
            "error": {
                "code": "task_not_found",
                "message": format!("leaked {overlap_cookie}"),
            }
        }),
    )])
    .await;
    let (overlap_client, _) = client(&overlap_server);
    let mut cookies = std::collections::BTreeMap::new();
    cookies.insert("_abck".to_owned(), overlap_cookie.clone());
    let overlap_task = AkamaiWebTask::new(
        "https://example.com/",
        AkamaiMaterial::new(AkamaiFamily::SensorV3)
            .script_url("https://example.com/s.js")
            .script("var x=1;"),
    )
    .cookies(cookies);
    let overlap_err = overlap_client
        .akamai_web(overlap_task)
        .await
        .unwrap_err()
        .to_string();
    assert!(!overlap_err.contains("_longer_suffix_999"), "{overlap_err}");
    assert!(overlap_err.contains("[redacted]"), "{overlap_err}");

    let lru_server = Server::start(move |call| {
        if call.path == "/api/submit" {
            let cookie = call
                .body
                .as_ref()
                .and_then(|v| v["cookies"]["_abck"].as_str())
                .unwrap_or("");
            let id = cookie.strip_prefix("secret-lru-").unwrap_or("x");
            return Reply::json(200, json!({"task_id": id, "status": "processing"}));
        }
        let id = call.query.get("task_id").map(String::as_str).unwrap_or("");
        Reply::json(
            404,
            json!({
                "error": {
                    "code": "task_not_found",
                    "message": format!("secret-lru-{id}"),
                }
            }),
        )
    })
    .await;
    let (lru_client, _) = client(&lru_server);
    for i in 0..1024 {
        let mut c = std::collections::BTreeMap::new();
        c.insert("_abck".to_owned(), format!("secret-lru-t{i}"));
        let t = AkamaiWebTask::new(
            "https://example.com/",
            AkamaiMaterial::new(AkamaiFamily::SensorV3)
                .script_url("https://example.com/s.js")
                .script("var x=1;"),
        )
        .cookies(c);
        lru_client.submit(t).await.unwrap();
    }
    let refresh_err = lru_client.result("t0").await.unwrap_err().to_string();
    assert!(!refresh_err.contains("secret-lru-t0"), "{refresh_err}");

    let mut c_last = std::collections::BTreeMap::new();
    c_last.insert("_abck".to_owned(), "secret-lru-t1024".to_owned());
    lru_client
        .submit(
            AkamaiWebTask::new(
                "https://example.com/",
                AkamaiMaterial::new(AkamaiFamily::SensorV3)
                    .script_url("https://example.com/s.js")
                    .script("var x=1;"),
            )
            .cookies(c_last),
        )
        .await
        .unwrap();

    let kept_err = lru_client.result("t0").await.unwrap_err().to_string();
    assert!(!kept_err.contains("secret-lru-t0"), "{kept_err}");
    let evicted_err = lru_client.result("t1").await.unwrap_err().to_string();
    assert!(evicted_err.contains("secret-lru-t1"), "{evicted_err}");

    // Byte-budget cap (4 MiB) evicts oldest heavy entries.
    let chunk = "k".repeat(1_500_000);
    let byte_server = Server::start({
        let chunk = chunk.clone();
        let next_id = std::sync::atomic::AtomicUsize::new(0);
        move |call| {
            if call.path == "/api/submit" {
                let id = next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Reply::json(
                    200,
                    json!({"task_id": format!("b{id}"), "status": "processing"}),
                );
            }
            Reply::json(
                404,
                json!({"error": {"code": "task_not_found", "message": chunk}}),
            )
        }
    })
    .await;
    let (byte_client, _) = client(&byte_server);
    for _ in 0..3 {
        let mut c = std::collections::BTreeMap::new();
        c.insert("_abck".to_owned(), chunk.clone());
        let t = AkamaiWebTask::new(
            "https://example.com/",
            AkamaiMaterial::new(AkamaiFamily::SensorV3)
                .script_url("https://example.com/s.js")
                .script("var x=1;"),
        )
        .cookies(c);
        byte_client.submit(t).await.unwrap();
    }
    let b0_err = byte_client.result("b0").await.unwrap_err().to_string();
    assert!(
        b0_err.contains(&chunk),
        "expected b0 evicted by 4 MiB byte cap"
    );
}
