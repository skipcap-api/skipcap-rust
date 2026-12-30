use std::sync::Arc;

use super::*;
use crate::{DEFAULT_BASE_URL, SolveOptions, Timeouts};

#[test]
fn a_client_needs_an_api_key() {
    assert!(matches!(
        SkipCap::builder()
            .api_key("")
            .base_url(DEFAULT_BASE_URL)
            .build(),
        Err(Error::InvalidArgument(_))
    ));
    // The tests do not change the environment: tests/readme.rs covers the key
    // from SKIPCAP_API_KEY.
    if std::env::var_os("SKIPCAP_API_KEY").is_none() {
        let missing = SkipCap::new().unwrap_err();
        assert!(missing.to_string().contains("SKIPCAP_API_KEY"), "{missing}");
    }
}

#[test]
fn defaults() {
    let skipcap = SkipCap::builder()
        .api_key("k")
        .base_url(DEFAULT_BASE_URL)
        .build()
        .unwrap();
    assert_eq!(skipcap.transport.base_url, "https://api.skipcap.io");
    assert_eq!(skipcap.attempts, 2);
    assert!(skipcap.idempotency);
    assert_eq!(
        skipcap.timeouts,
        Timeouts {
            connect: secs(5),
            long_request: secs(75),
            request: secs(30),
            image_deadline: secs(70),
            token_deadline: secs(300),
            poll_deadline: secs(180),
        }
    );
}

#[test]
fn invalid_settings_are_refused() {
    for bad_url in [
        "not a url",
        "",
        "mailto:support@skipcap.io",
        "ftp://api.skipcap.io",
        "file:///tmp/api",
        "urn:example:skipcap",
        "http://",
        "https://",
    ] {
        let base = SkipCap::builder().api_key("k").base_url(bad_url).build();
        assert!(matches!(base, Err(Error::InvalidArgument(_))), "{bad_url}");
    }
    let attempts = SkipCap::builder()
        .api_key("k")
        .base_url(DEFAULT_BASE_URL)
        .attempts(0)
        .build();
    assert!(matches!(attempts, Err(Error::InvalidArgument(_))));
}

#[tokio::test]
async fn attempts_of_one_call_must_be_at_least_1() {
    let server = Server::replies(vec![completed("ok")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap
        .solve_with(v2(), SolveOptions::new().attempts(0))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidArgument(_)));
    assert!(server.calls().is_empty());
}

#[tokio::test]
async fn the_base_url_keeps_its_path() {
    let server = Server::replies(vec![processing()]).await;
    let skipcap = SkipCap::builder()
        .api_key(API_KEY)
        .base_url(format!("{}/skipcap/", server.url))
        .build()
        .unwrap();
    skipcap.result(TASK_ID).await.unwrap();
    assert_eq!(server.calls()[0].path, "/skipcap/api/result");
}

#[tokio::test]
async fn an_own_http_client_is_used() {
    let server = Server::replies(vec![completed("ok")]).await;
    let http = reqwest::Client::builder().build().unwrap();
    let skipcap = builder(&server).http_client(http).build().unwrap();
    assert_eq!(skipcap.recaptcha_v2(v2()).await.unwrap().answer, "ok");
    assert_eq!(
        server.calls()[0].header("User-Agent"),
        Some("skipcap-rust/0.2.0")
    );
}

#[test]
fn with_timeouts_shares_the_connection() {
    let skipcap = SkipCap::builder()
        .api_key("k")
        .base_url(DEFAULT_BASE_URL)
        .build()
        .unwrap();
    let other = skipcap
        .with_timeouts(Timeouts {
            image_deadline: secs(40),
            ..Timeouts::default()
        })
        .unwrap();
    assert!(Arc::ptr_eq(&skipcap.transport, &other.transport));
    assert_eq!(other.timeouts.image_deadline, secs(40));
    assert_eq!(skipcap.timeouts.image_deadline, secs(70));
}
