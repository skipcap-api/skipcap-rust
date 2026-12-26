use super::*;
use crate::{Balance, TextTask, codes};

const ON_BALANCE: &str = r#"{"currency":"USD","limited":true,"real":"9.4820","bonus":"0.6000","frozen":"0.0000","available":"10.0700","bonus_expires_at":"2027-11-27T10:00:00Z","bonus_expiring":"0.6000"}"#;

fn on_balance() -> Reply {
    Reply::text(200, ON_BALANCE)
}

async fn read_balance(replies: Vec<Reply>) -> (crate::Result<Balance>, Server, Arc<FakeClock>) {
    let server = Server::replies(replies).await;
    let (skipcap, clock) = client(&server);
    (skipcap.balance().await, server, clock)
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

fn api(error: &Error) -> &crate::ApiError {
    match error {
        Error::Api(error) => error,
        other => panic!("want an API error, got {other:?}"),
    }
}

#[tokio::test]
async fn balance_of_an_account_on_balance() {
    let (balance, server, _) = read_balance(vec![on_balance()]).await;
    let want = Balance {
        limited: true,
        real: some("9.4820"),
        bonus: some("0.6000"),
        frozen: some("0.0000"),
        available: some("10.0700"),
        bonus_expires_at: some("2027-11-27T10:00:00Z"),
        bonus_expiring: some("0.6000"),
    };
    assert_eq!(balance.unwrap(), want);
    let calls = server.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].method.as_str(), calls[0].path.as_str()),
        ("GET", "/api/balance")
    );
    assert!(calls[0].query.is_empty() && calls[0].body.is_none());
    assert_eq!(
        calls[0].header("authorization"),
        Some(format!("Bearer {API_KEY}").as_str())
    );
}

#[tokio::test]
async fn balance_without_bonus() {
    let (balance, _, _) = read_balance(vec![Reply::json(
        200,
        json!({"currency": "USD", "limited": true, "real": "1.0000", "bonus": "0.0000",
            "frozen": "0.0000", "available": "0.9500", "bonus_expires_at": null, "bonus_expiring": null}),
    )])
    .await;
    let balance = balance.unwrap();
    assert!(balance.limited);
    assert_eq!(balance.available, some("0.9500"));
    assert_eq!(
        (balance.bonus_expires_at, balance.bonus_expiring),
        (None, None)
    );
}

#[tokio::test]
async fn balance_of_an_account_not_limited() {
    let (balance, _, _) = read_balance(vec![Reply::json(
        200,
        json!({"currency": "USD", "limited": false}),
    )])
    .await;
    assert_eq!(balance.unwrap(), Balance::default());
}

#[tokio::test]
async fn balance_sums_keep_every_digit() {
    let big = "123456789012345678.0001";
    let body = ON_BALANCE.replace(r#""10.0700""#, &format!("\"{big}\""));
    let (balance, _, _) = read_balance(vec![Reply::text(200, &body)]).await;
    assert_eq!(balance.unwrap().available, some(big));
}

#[tokio::test]
async fn a_balance_that_is_not_one_is_unexpected() {
    for body in [
        ON_BALANCE.replace(r#""9.4820""#, "9.482"),
        ON_BALANCE.replace(r#""9.4820""#, r#""9.48""#),
        ON_BALANCE.replace(r#""9.4820""#, r#""9.4820\n""#),
        ON_BALANCE.replace(r#""9.4820""#, "null"),
        ON_BALANCE.replace(r#""USD""#, r#""EUR""#),
        ON_BALANCE.replace(r#""limited":true"#, r#""limited":"true""#),
        ON_BALANCE.replace(r#""bonus_expiring":"0.6000""#, r#""bonus_expiring":"soon""#),
        ON_BALANCE.replace(r#""2027-11-27T10:00:00Z""#, r#""soon""#),
        ON_BALANCE.replace(r#""2027-11-27T10:00:00Z""#, r#""""#),
        ON_BALANCE.replace(r#""2027-11-27T10:00:00Z""#, r#""2027-11-27""#),
        ON_BALANCE.replace(r#""2027-11-27T10:00:00Z""#, r#""2027-13-01T00:00:00Z""#),
        ON_BALANCE.replace(r#""2027-11-27T10:00:00Z""#, "null"),
        ON_BALANCE.replace(r#""bonus_expiring":"0.6000""#, r#""bonus_expiring":null"#),
        ON_BALANCE.replace(r#","bonus_expiring":"0.6000""#, ""),
        r#"{"currency":"USD"}"#.to_owned(),
        r#"{"currency":"USD","limited":true}"#.to_owned(),
        "not json".to_owned(),
    ] {
        let (balance, _, _) = read_balance(vec![Reply::text(200, &body)]).await;
        let error = balance.unwrap_err();
        let error = api(&error);
        assert_eq!(
            (error.kind(), error.status(), error.message()),
            (ApiErrorKind::Other, 200, "unexpected response"),
            "{body}"
        );
    }
}

#[tokio::test]
async fn balance_unavailable_is_repeated() {
    let (balance, server, _) = read_balance(vec![
        api_error(503, codes::BALANCE_UNAVAILABLE),
        on_balance(),
    ])
    .await;
    assert_eq!(balance.unwrap().available, some("10.0700"));
    assert_eq!(server.calls().len(), 2);

    let (balance, server, _) = read_balance(vec![api_error(503, codes::BALANCE_UNAVAILABLE)]).await;
    let error = balance.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::Server));
    assert_eq!(error.code(), Some(codes::BALANCE_UNAVAILABLE));
    assert_eq!(server.calls().len(), 3);
}

// The balance limit is per minute: without Retry-After the 429 comes back at once.
#[tokio::test]
async fn balance_after_too_many_requests() {
    let (balance, server, clock) = read_balance(vec![
        Reply::text(429, r#"{"status":0,"request":"ERROR_RATE_LIMIT"}"#),
        on_balance(),
    ])
    .await;
    assert_eq!(kind(&balance.unwrap_err()), Some(ApiErrorKind::RateLimit));
    assert_eq!(server.calls().len(), 1);
    assert!(clock.sleeps().is_empty());

    let (balance, _, clock) = read_balance(vec![
        Reply::text(429, r#"{"status":0,"request":"ERROR_RATE_LIMIT"}"#)
            .with_header("Retry-After", "2"),
        on_balance(),
    ])
    .await;
    assert_eq!(balance.unwrap().real, some("9.4820"));
    assert_eq!(clock.sleeps(), vec![2.0]);
}

// A balance 429 whose body broke off is still a 429: no repeat inside the window.
#[tokio::test]
async fn balance_limit_without_its_body() {
    let (balance, server, _) = read_balance(vec![
        Reply::Cut(429, r#"{"status":0,"requ"#.to_owned()),
        on_balance(),
    ])
    .await;
    let error = balance.unwrap_err();
    assert_eq!(api(&error).status(), 429);
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn balance_limit_without_its_body_keeps_its_retry_after() {
    let (balance, server, clock) = read_balance(vec![
        Reply::CutAfter(429, r#"{"status":0,"requ"#.to_owned(), 1),
        on_balance(),
    ])
    .await;
    assert_eq!(balance.unwrap().real, some("9.4820"));
    assert_eq!(server.calls().len(), 2);
    assert_eq!(clock.sleeps(), vec![1.0]);
}

#[tokio::test]
async fn balance_of_a_key_without_the_scope() {
    let (balance, server, _) = read_balance(vec![api_error(403, codes::INSUFFICIENT_SCOPE)]).await;
    let error = balance.unwrap_err();
    let api = api(&error);
    assert_eq!(
        (api.kind(), api.status(), api.code()),
        (ApiErrorKind::Other, 403, Some(codes::INSUFFICIENT_SCOPE))
    );
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn insufficient_balance_is_its_own_error() {
    for submit in [false, true] {
        let server = Server::replies(vec![
            api_error(402, codes::INSUFFICIENT_BALANCE),
            completed("token"),
        ])
        .await;
        let (skipcap, _) = client(&server);
        let error = if submit {
            skipcap
                .submit(TextTask::new("2 + 2"))
                .await
                .map(|_| ())
                .unwrap_err()
        } else {
            skipcap.recaptcha_v2(v2()).await.map(|_| ()).unwrap_err()
        };
        let api = api(&error);
        assert_eq!(
            (api.kind(), api.status(), api.code(), api.request_id()),
            (
                ApiErrorKind::InsufficientBalance,
                402,
                Some(codes::INSUFFICIENT_BALANCE),
                Some("req_sample")
            ),
            "submit {submit}"
        );
        assert_eq!(server.calls().len(), 1, "submit {submit}");
        assert!(error.to_string().contains("insufficient_balance"));
    }
}

#[tokio::test]
async fn a_402_with_another_code_is_an_api_error() {
    let server = Server::replies(vec![api_error(402, "brand_new_code")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::Other));
}

#[tokio::test]
async fn a_new_task_after_a_failed_one_meets_the_balance() {
    let server = Server::replies(vec![
        failed(codes::ERROR_CAPTCHA_UNSOLVABLE),
        api_error(402, codes::INSUFFICIENT_BALANCE),
    ])
    .await;
    let (skipcap, _) = client(&server);
    let error = skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::InsufficientBalance));
    let solves = server
        .calls()
        .iter()
        .filter(|call| call.path == "/api/solve")
        .count();
    assert_eq!(solves, 2);
}

// A 402 whose body broke off is still final: a repeat could create a paid task.
#[tokio::test]
async fn insufficient_balance_without_its_body() {
    for body in [r#"{"error":{"code":"insufficient_bal"#, ""] {
        let server =
            Server::replies(vec![Reply::Cut(402, body.to_owned()), completed("token")]).await;
        let (skipcap, _) = client(&server);
        let error = skipcap.submit(TextTask::new("2 + 2")).await.unwrap_err();
        let api = api(&error);
        assert_eq!(
            (api.kind(), api.code()),
            (
                ApiErrorKind::InsufficientBalance,
                Some(codes::INSUFFICIENT_BALANCE)
            ),
            "{body:?}"
        );
        assert_eq!(server.calls().len(), 1, "{body:?}");
        assert!(server.calls()[0].header("idempotency-key").is_some());
    }
}

// The same strings in every SDK.
const GOOD_EXPIRIES: [&str; 5] = [
    "2027-11-27T10:00:00Z",
    "2027-11-27T10:00:00.123+03:00",
    "2027-03-28T02:30:00Z",
    "2027-02-30T00:00:00Z",
    "2027-11-27T23:59:59-23:59",
];
const BAD_EXPIRIES: [&str; 15] = [
    "",
    "soon",
    "2027-11-27",
    "2027-11-27T1:00:00Z",
    "2027-11-27T24:00:00Z",
    "2027-11-27T10:00:60Z",
    "2027-11-27T10:00:00+99:99",
    "2027-11-27T10:00:00+0\u{e9}:0",
    "2027-13-01T00:00:00Z",
    "2027-00-10T00:00:00Z",
    "2027-11-32T00:00:00Z",
    "2027-11-27t10:00:00z",
    "\u{ff12}027-11-27T10:00:00Z",
    "2027-11-27T10:00:00Z\n",
    "2027-11-27T10:00:00",
];

fn with_expiry(expiry: &str) -> String {
    ON_BALANCE.replace(
        r#""2027-11-27T10:00:00Z""#,
        &serde_json::to_string(expiry).unwrap(),
    )
}

#[tokio::test]
async fn balance_expiry_format() {
    for expiry in GOOD_EXPIRIES {
        let (balance, _, _) = read_balance(vec![Reply::text(200, &with_expiry(expiry))]).await;
        assert_eq!(balance.unwrap().bonus_expires_at.as_deref(), Some(expiry));
    }
    for expiry in BAD_EXPIRIES {
        let (balance, _, _) = read_balance(vec![Reply::text(200, &with_expiry(expiry))]).await;
        let error = balance.unwrap_err();
        assert_eq!(api(&error).message(), "unexpected response", "{expiry:?}");
    }
}

#[test]
fn earlier_api_error_kinds_keep_their_discriminants() {
    use crate::ApiErrorKind as K;
    let kinds = [
        K::Authentication,
        K::RateLimit,
        K::QuotaExceeded,
        K::InvalidRequest,
        K::NotFound,
        K::Server,
        K::Other,
    ];
    for (value, kind) in kinds.into_iter().enumerate() {
        assert_eq!(kind as usize, value);
    }
    assert_eq!(K::InsufficientBalance as usize, 7);
}
