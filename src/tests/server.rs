//! A small HTTP/1.1 server that answers from a handler, for tests.
//!
//! It uses no item of the crate, so `tests/readme.rs` includes it too.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone)]
pub struct Call {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    /// Lowercase names.
    pub headers: HashMap<String, String>,
    pub body: Option<Value>,
}

impl Call {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

#[derive(Debug, Clone)]
pub enum Reply {
    Answer {
        status: u16,
        body: String,
        headers: Vec<(String, String)>,
    },
    /// Never answers.
    Hang,
    /// Closes the connection after the request was read.
    Close,
    /// Answers after a pause.
    After(Duration, Box<Reply>),
    /// Sends the status and a part of the body, then closes the connection.
    Cut(u16, String),
    /// As `Cut`, with a `Retry-After` header.
    CutAfter(u16, String, u64),
}

impl Reply {
    pub fn json(status: u16, body: Value) -> Self {
        Self::Answer {
            status,
            body: body.to_string(),
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
        }
    }

    pub fn text(status: u16, body: &str) -> Self {
        Self::Answer {
            status,
            body: body.to_owned(),
            headers: Vec::new(),
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        if let Self::Answer { headers, .. } = &mut self {
            headers.push((name.to_owned(), value.to_owned()));
        }
        self
    }
}

type Handler = dyn Fn(&Call) -> Reply + Send + Sync;

#[derive(Clone)]
pub struct Server {
    pub url: String,
    calls: Arc<Mutex<Vec<Call>>>,
    load: Arc<Load>,
}

/// Requests being answered now, and the most at once.
#[derive(Default)]
struct Load {
    now: AtomicUsize,
    peak: AtomicUsize,
}

impl Server {
    /// Serves on the current tokio runtime until the runtime ends.
    pub async fn start(handler: impl Fn(&Call) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let server = Self {
            url,
            calls,
            load: Arc::default(),
        };
        let shared = server.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(serve(stream, handler.clone(), shared.clone()));
            }
        });
        server
    }

    /// Answers with `replies` in order; the last one repeats.
    pub async fn replies(replies: Vec<Reply>) -> Self {
        let count = Arc::new(Mutex::new(0usize));
        Self::start(move |_| {
            let mut count = count.lock().unwrap();
            let reply = replies[(*count).min(replies.len() - 1)].clone();
            *count += 1;
            reply
        })
        .await
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    /// The most requests that were being answered at once.
    pub fn peak(&self) -> usize {
        self.load.peak.load(Ordering::SeqCst)
    }

    /// `METHOD /path` of every call.
    pub fn paths(&self) -> Vec<String> {
        self.calls()
            .iter()
            .map(|call| format!("{} {}", call.method, call.path))
            .collect()
    }
}

async fn serve(mut stream: TcpStream, handler: Arc<Handler>, server: Server) {
    let Some(call) = read_call(&mut stream).await else {
        return;
    };
    server.calls.lock().unwrap().push(call.clone());
    let now = server.load.now.fetch_add(1, Ordering::SeqCst) + 1;
    server.load.peak.fetch_max(now, Ordering::SeqCst);
    answer(&mut stream, handler(&call)).await;
    server.load.now.fetch_sub(1, Ordering::SeqCst);
}

async fn answer(stream: &mut TcpStream, reply: Reply) {
    match reply {
        Reply::Answer {
            status,
            body,
            headers,
        } => {
            let has_request_id = headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("x-request-id"));
            let mut head = format!(
                "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n{}",
                body.len(),
                if has_request_id {
                    ""
                } else {
                    "X-Request-ID: req_sample\r\n"
                }
            );
            for (name, value) in headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(body.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
        Reply::Cut(status, body) => {
            Box::pin(answer(stream, Reply::CutAfter(status, body, 0))).await
        }
        Reply::CutAfter(status, body, seconds) => {
            let retry_after = if seconds > 0 {
                format!("Retry-After: {seconds}\r\n")
            } else {
                String::new()
            };
            let head = format!(
                "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\n{retry_after}Connection: close\r\n\r\n",
                body.len() + 100
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(body.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
        Reply::Hang => tokio::time::sleep(Duration::from_secs(3600)).await,
        Reply::Close => {}
        Reply::After(pause, reply) => {
            tokio::time::sleep(pause).await;
            Box::pin(answer(stream, *reply)).await;
        }
    }
}

async fn read_call(stream: &mut TcpStream) -> Option<Call> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 4096];
    let head_end = loop {
        let read = stream.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        data.extend_from_slice(&buffer[..read]);
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut start = lines.next()?.split(' ');
    let method = start.next()?.to_owned();
    let target = start.next()?.to_owned();
    let headers: HashMap<String, String> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    while data.len() < head_end + length {
        let read = stream.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        data.extend_from_slice(&buffer[..read]);
    }
    let body = &data[head_end..head_end + length];
    let url = reqwest::Url::parse(&format!("http://server{target}")).ok()?;
    Some(Call {
        method,
        path: url.path().to_owned(),
        query: url.query_pairs().into_owned().collect(),
        headers,
        body: serde_json::from_slice(body).ok(),
    })
}
