use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::TextTask;

/// A server that answers each task with an answer of its own: `q-N` gets the
/// task `task-N` and the answer `a-N`. With `timeouts`, POST /api/solve of every
/// even N answers 504 and the answer comes from GET /api/result.
async fn echo_server(timeouts: bool) -> Server {
    Server::start(move |call| {
        let n = match call.path.as_str() {
            "/api/solve" => call.body.as_ref().unwrap()["text"].as_str().unwrap()[2..].to_owned(),
            _ => call.query["task_id"]["task-".len()..].to_owned(),
        };
        let task_id = format!("task-{n}");
        let reply = if call.path == "/api/solve" && timeouts && n.parse::<u32>().unwrap() % 2 == 0 {
            Reply::json(
                504,
                json!({"task_id": task_id, "error": {"code": "solve_timeout", "message": "x"}}),
            )
        } else {
            Reply::json(
                200,
                json!({"task_id": task_id, "status": "completed", "answer": format!("a-{n}")}),
            )
        };
        // Every answer takes a while, so that the calls overlap.
        Reply::After(Duration::from_millis(200), Box::new(reply))
    })
    .await
}

async fn solve_all(skipcap: &SkipCap, count: u32) {
    let handles: Vec<_> = (0..count)
        .map(|n| {
            let skipcap = skipcap.clone();
            tokio::spawn(async move { (n, skipcap.text(TextTask::new(format!("q-{n}"))).await) })
        })
        .collect();
    for handle in handles {
        let (n, solution) = handle.await.unwrap();
        let solution = solution.unwrap();
        assert_eq!(solution.answer, format!("a-{n}"));
        assert_eq!(solution.task_id, format!("task-{n}"));
    }
}

fn keys(server: &Server) -> BTreeSet<String> {
    server
        .calls()
        .iter()
        .filter(|call| call.path == "/api/solve")
        .map(|call| call.header("Idempotency-Key").unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hundred_concurrent_solves_each_get_their_own_answer() {
    let server = echo_server(false).await;
    let skipcap = builder(&server).build().unwrap();
    solve_all(&skipcap, 100).await;
    assert_eq!(server.calls().len(), 100);
    assert_eq!(keys(&server).len(), 100);
    assert!(server.peak() > 50, "at most {} at once", server.peak());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn half_of_them_through_504_and_the_long_wait() {
    let server = echo_server(true).await;
    let skipcap = builder(&server).build().unwrap();
    solve_all(&skipcap, 100).await;
    let paths = server.paths();
    assert_eq!(
        paths.iter().filter(|p| *p == "POST /api/solve").count(),
        100
    );
    assert_eq!(paths.iter().filter(|p| *p == "GET /api/result").count(), 50);
    assert_eq!(keys(&server).len(), 100);
    let waits: BTreeSet<String> = results(&server)
        .iter()
        .map(|c| c.query["task_id"].clone())
        .collect();
    assert_eq!(waits.len(), 50);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_hundred_at_once_are_not_capped() {
    let server = echo_server(false).await;
    let skipcap = builder(&server).build().unwrap();
    solve_all(&skipcap, 200).await;
    assert_eq!(server.calls().len(), 200);
    assert_eq!(keys(&server).len(), 200);
    assert!(server.peak() > 100, "at most {} at once", server.peak());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hundred_at_once_with_a_one_letter_key() {
    let server = echo_server(true).await;
    let skipcap = SkipCap::builder()
        .api_key("k")
        .base_url(&server.url)
        .build()
        .unwrap();
    solve_all(&skipcap, 100).await;
    assert_eq!(
        server
            .paths()
            .iter()
            .filter(|p| *p == "GET /api/result")
            .count(),
        50
    );
    assert_eq!(keys(&server).len(), 100);
}

#[test]
fn the_client_can_be_shared_between_tasks() {
    fn shared<T: Send + Sync + Clone + 'static>() {}
    shared::<SkipCap>();
}
