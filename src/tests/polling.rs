use serde_json::json;

use super::*;
use crate::{TextTask, Verdict, WaitOptions};

fn every(seconds: u64) -> WaitOptions {
    WaitOptions::new().interval(secs(seconds))
}

#[tokio::test]
async fn submit_returns_the_task_id() {
    let server = Server::replies(vec![processing()]).await;
    let (skipcap, _) = client(&server);
    assert_eq!(
        skipcap.submit(TextTask::new("2 + 2?")).await.unwrap(),
        TASK_ID
    );
    assert_eq!(server.paths(), ["POST /api/submit"]);
    assert_eq!(
        server.calls()[0].body,
        Some(json!({"type": "text", "text": "2 + 2?"}))
    );
}

#[tokio::test]
async fn polling_asks_at_once_and_again_after_temporary_errors() {
    let server = Server::replies(vec![
        processing(),
        api_error(500, "unknown_status"),
        api_error(500, "unknown_status"),
        api_error(500, "unknown_status"),
        Reply::Close,
        Reply::Close,
        Reply::Close,
        api_error(503, "no_slot_available"),
        api_error(503, "no_slot_available"),
        api_error(503, "no_slot_available"),
        processing(),
        completed("token"),
    ])
    .await;
    let (skipcap, clock) = client(&server);
    let solution = skipcap.wait_with(TASK_ID, every(5)).await.unwrap();
    assert_eq!(solution.answer, "token");
    assert_eq!(server.calls().len(), 12);
    assert!(server.calls().iter().all(|c| !c.query.contains_key("wait")));
    // Each poll retries twice on its own; 5 s pass between the polls.
    let sleeps = clock.sleeps();
    assert_eq!(sleeps.iter().filter(|s| **s == 5.0).count(), 5);
    assert_eq!(sleeps.len(), 5 + 3 * 2);
}

#[tokio::test]
async fn polling_requests_at_once_and_every_interval() {
    let server = Server::replies(vec![processing(), processing(), completed("tok")]).await;
    let (skipcap, clock) = client(&server);
    skipcap.wait_with(TASK_ID, every(5)).await.unwrap();
    assert_eq!(clock.sleeps(), [5.0, 5.0]);
}

#[tokio::test]
async fn polling_stops_at_its_deadline() {
    let server = Server::replies(vec![processing()]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap
        .wait_with(TASK_ID, every(5).deadline(secs(20)))
        .await
        .unwrap_err();
    assert!(matches!(&error, Error::DeadlineExceeded { task_id: Some(id), .. } if id == TASK_ID));
    assert_eq!(server.calls().len(), 4);
}

#[tokio::test]
async fn polling_deadline_is_180_s_and_keeps_the_last_error() {
    let server = Server::replies(vec![processing()]).await;
    let (skipcap, clock) = client(&server);
    let error = skipcap.wait_with(TASK_ID, every(5)).await.unwrap_err();
    assert!(matches!(error, Error::DeadlineExceeded { .. }));
    assert_eq!(server.calls().len(), 36);
    assert!(clock.elapsed() < secs(180));

    let server = Server::replies(vec![api_error(500, "internal_error")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.wait_with(TASK_ID, every(5)).await.unwrap_err();
    let Error::DeadlineExceeded { source, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(source.as_deref().and_then(kind), Some(ApiErrorKind::Server));
}

#[tokio::test]
async fn polling_stops_on_other_errors_and_on_a_failed_task() {
    let server = Server::replies(vec![api_error(404, "task_not_found")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.wait_with(TASK_ID, every(5)).await.unwrap_err();
    assert_eq!(kind(&error), Some(ApiErrorKind::NotFound));
    assert_eq!(server.calls().len(), 1);

    let server = Server::replies(vec![processing(), failed("ERROR_CAPTCHA_UNSOLVABLE")]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.wait_with(TASK_ID, every(5)).await.unwrap_err();
    assert_eq!(error.code(), Some("ERROR_CAPTCHA_UNSOLVABLE"));
    assert_eq!(server.calls().len(), 2);
}

#[tokio::test]
async fn polling_needs_a_positive_interval() {
    let server = Server::replies(vec![processing()]).await;
    let (skipcap, _) = client(&server);
    let error = skipcap.wait_with(TASK_ID, every(0)).await.unwrap_err();
    assert!(matches!(error, Error::InvalidArgument(_)));
    assert!(server.calls().is_empty());
}

#[tokio::test]
async fn wait_without_an_interval_waits_on_the_api() {
    let server = Server::replies(vec![processing(), completed("token")]).await;
    let (skipcap, clock) = client(&server);
    assert_eq!(skipcap.wait(TASK_ID).await.unwrap().answer, "token");
    let waits: Vec<_> = server
        .calls()
        .iter()
        .map(|c| c.query["wait"].clone())
        .collect();
    assert_eq!(waits, ["60", "60"]);
    assert!(clock.sleeps().is_empty());
}

#[tokio::test]
async fn result_is_none_while_processing_and_passes_wait_on() {
    let server = Server::replies(vec![processing(), completed("token")]).await;
    let (skipcap, _) = client(&server);
    assert!(skipcap.result(TASK_ID).await.unwrap().is_none());
    let solution = skipcap.result_with_wait(TASK_ID, secs(30)).await.unwrap();
    assert_eq!(solution.unwrap().answer, "token");
    let calls = server.calls();
    assert!(!calls[0].query.contains_key("wait"));
    assert_eq!(calls[1].query["wait"], "30");

    let error = skipcap
        .result_with_wait(TASK_ID, secs(61))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidArgument(_)));
    assert_eq!(server.calls().len(), 2);
}

#[tokio::test]
async fn report_sends_the_verdict_and_solve_never_sends_one() {
    let server = Server::start(|call| match call.path.as_str() {
        "/api/report" => Reply::json(
            200,
            json!({"task_id": TASK_ID, "result": "bad", "status": "recorded"}),
        ),
        _ => failed("ERROR_CAPTCHA_UNSOLVABLE"),
    })
    .await;
    let (skipcap, _) = client(&server);
    skipcap.recaptcha_v2(v2()).await.unwrap_err();
    assert!(!server.paths().contains(&"POST /api/report".to_owned()));

    skipcap.report(TASK_ID, Verdict::Bad).await.unwrap();
    let report = server.calls().pop().unwrap();
    assert_eq!(report.path, "/api/report");
    assert_eq!(
        report.body,
        Some(json!({"task_id": TASK_ID, "result": "bad"}))
    );
    skipcap.report(TASK_ID, Verdict::Good).await.unwrap();
    let report = server.calls().pop().unwrap();
    assert_eq!(
        report.body,
        Some(json!({"task_id": TASK_ID, "result": "good"}))
    );
}

#[tokio::test]
async fn report_is_repeated_on_5xx_but_not_on_409() {
    let server = Server::replies(vec![
        api_error(500, "internal_error"),
        Reply::json(
            200,
            json!({"task_id": TASK_ID, "result": "good", "status": "recorded"}),
        ),
    ])
    .await;
    let (skipcap, _) = client(&server);
    skipcap.report(TASK_ID, Verdict::Good).await.unwrap();
    assert_eq!(server.calls().len(), 2);

    for code in ["task_not_completed", "report_window_expired"] {
        let server = Server::replies(vec![api_error(409, code)]).await;
        let (skipcap, _) = client(&server);
        let error = skipcap.report(TASK_ID, Verdict::Bad).await.unwrap_err();
        assert_eq!(kind(&error), Some(ApiErrorKind::Other), "{code}");
        assert_eq!(error.code(), Some(code));
        assert_eq!(server.calls().len(), 1);
    }
}
