use serde_json::{Value, json};

use super::*;
use crate::{Billing, Solution, codes};

fn completed_billing(billing: Value) -> Reply {
    Reply::json(
        200,
        json!({"task_id": TASK_ID, "status": "completed", "answer": "03AF-token", "billing": billing}),
    )
}

fn proxy_failed(billing: Value) -> Reply {
    Reply::json(
        200,
        json!({
            "task_id": TASK_ID,
            "status": "failed",
            "error": {"code": "proxy_unreachable", "message": "ERROR_BAD_PROXY"},
            "billing": billing,
        }),
    )
}

fn billing(charged: bool, reason: Option<&str>) -> Option<Billing> {
    Some(Billing {
        charged,
        reason: reason.map(str::to_owned),
    })
}

async fn solve(reply: Reply) -> crate::Result<Solution> {
    let server = Server::replies(vec![reply]).await;
    let (skipcap, _) = client(&server);
    skipcap.recaptcha_v2(v2()).await
}

async fn failure(reply: Reply) -> (String, Option<Billing>) {
    match solve(reply).await {
        Err(Error::TaskFailed { code, billing, .. }) => (code, billing),
        other => panic!("want TaskFailed, got {other:?}"),
    }
}

#[tokio::test]
async fn a_completed_task_carries_billing() {
    let solution = solve(completed_billing(json!({"charged": true})))
        .await
        .unwrap();
    assert_eq!(solution.billing, billing(true, None));
}

#[tokio::test]
async fn result_carries_billing_too() {
    let server = Server::replies(vec![completed_billing(json!({"charged": true}))]).await;
    let (skipcap, _) = client(&server);
    let solution = skipcap.result(TASK_ID).await.unwrap().unwrap();
    assert_eq!(solution.billing, billing(true, None));
}

#[tokio::test]
async fn a_failed_proxy_task_is_free() {
    let (code, got) = failure(proxy_failed(
        json!({"charged": false, "reason": "client_proxy_failure"}),
    ))
    .await;
    assert_eq!(code, codes::PROXY_UNREACHABLE);
    assert_eq!(got, billing(false, Some("client_proxy_failure")));
}

#[tokio::test]
async fn a_failed_proxy_task_over_the_free_limit_is_charged() {
    let (_, got) = failure(proxy_failed(
        json!({"charged": true, "reason": "client_proxy_failure_limit"}),
    ))
    .await;
    assert_eq!(got, billing(true, Some("client_proxy_failure_limit")));
}

#[tokio::test]
async fn a_failed_page_task_is_free_until_limit() {
    let (code, got) = failure(Reply::json(
        200,
        json!({
            "task_id": TASK_ID,
            "status": "failed",
            "error": {"code": "solver_error", "message": "ERROR_TURNSTILE_PARAMS"},
            "billing": {"charged": false, "reason": "client_page_failure"},
        }),
    ))
    .await;
    assert_eq!(code, codes::ERROR_TURNSTILE_PARAMS);
    assert_eq!(got, billing(false, Some("client_page_failure")));

    let (code, got) = failure(Reply::json(
        200,
        json!({
            "task_id": TASK_ID,
            "status": "failed",
            "error": {"code": "solver_error", "message": "ERROR_RECAPTCHA_PARAMS"},
            "billing": {"charged": true, "reason": "client_page_failure_limit"},
        }),
    ))
    .await;
    assert_eq!(code, codes::ERROR_RECAPTCHA_PARAMS);
    assert_eq!(got, billing(true, Some("client_page_failure_limit")));
}

#[tokio::test]
async fn an_unknown_reason_is_kept() {
    let solution = solve(completed_billing(
        json!({"charged": false, "reason": "promo"}),
    ))
    .await
    .unwrap();
    assert_eq!(solution.billing, billing(false, Some("promo")));
}

#[tokio::test]
async fn billing_is_none_when_the_answer_has_none() {
    let solution = solve(completed("tok")).await.unwrap();
    assert_eq!(solution.billing, None);
    let (_, got) = failure(failed_with("proxy_unreachable", "ERROR_BAD_PROXY")).await;
    assert_eq!(got, None);
}

#[tokio::test]
async fn malformed_billing_is_none() {
    for value in [
        Value::Null,
        json!("charged"),
        json!([true]),
        json!({}),
        json!({"charged": "true"}),
        json!({"charged": 1}),
    ] {
        let solution = solve(completed_billing(value.clone())).await.unwrap();
        assert_eq!(solution.billing, None, "{value}");
        let (_, got) = failure(proxy_failed(value.clone())).await;
        assert_eq!(got, None, "{value}");
    }
}

#[tokio::test]
async fn a_malformed_reason_is_dropped() {
    let solution = solve(completed_billing(json!({"charged": true, "reason": 7})))
        .await
        .unwrap();
    assert_eq!(solution.billing, billing(true, None));
}
