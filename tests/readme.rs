//! Every `rust,no_run` block of README.md runs here against a mocked API.
//! The blocks are copied below; `readme_blocks_are_the_examples_below` keeps the
//! copies equal to the README.

#[path = "../src/tests/server.rs"]
#[allow(dead_code)]
mod server;

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde_json::json;
use server::{Call, Reply, Server};

fn reply(call: &Call) -> Reply {
    let task = "task_01HSAMPLE";
    match call.path.as_str() {
        "/api/solve" => Reply::json(
            200,
            json!({"task_id": task, "status": "completed", "answer": "ANSWER",
                "metadata": {"solve_time_ms": 180, "user_agent": "Mozilla/5.0 Sample"}}),
        ),
        "/api/submit" => Reply::json(200, json!({"task_id": task, "status": "processing"})),
        "/api/result" => Reply::json(
            200,
            json!({"task_id": task, "status": "completed", "answer": "ANSWER"}),
        ),
        "/api/report" => Reply::json(
            200,
            json!({"task_id": task, "result": "good", "status": "recorded"}),
        ),
        "/api/balance" => Reply::json(
            200,
            json!({"currency": "USD", "limited": true, "real": "9.4820", "bonus": "0.6000",
                "frozen": "0.0000", "available": "10.0700",
                "bonus_expires_at": "2027-11-27T10:00:00Z", "bonus_expiring": "0.6000"}),
        ),
        _ => Reply::text(404, "not found"),
    }
}

/// Starts the mocked API once, points the examples at it and makes a folder
/// with their image files the working directory.
fn api() -> &'static Server {
    static API: OnceLock<Server> = OnceLock::new();
    API.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                sender.send(Server::start(reply).await).unwrap();
                std::future::pending::<()>().await;
            });
        });
        let server = receiver.recv().unwrap();
        let dir = std::env::temp_dir().join(format!("skipcap-readme-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("captcha.png"), b"PNG bytes").unwrap();
        std::fs::write(dir.join("grid.png"), b"PNG bytes").unwrap();
        std::env::set_current_dir(&dir).unwrap();
        // SAFETY: every test of this file waits here until the variables are
        // set, and nothing else in this process reads the environment meanwhile.
        unsafe {
            std::env::set_var("SKIPCAP_API_KEY", "sk_readme_example");
            std::env::set_var("SKIPCAP_BASE_URL", &server.url);
        }
        server
    })
}

macro_rules! example {
    ($name:ident { $($code:tt)* }) => {
        mod $name {
            $($code)*

            pub fn run() {
                if let Err(error) = main() {
                    panic!("{}: {error}", stringify!($name));
                }
            }
        }
    };
}

#[test]
fn readme_examples_run_against_a_mocked_api() {
    let server = api();
    quick_start::run();
    image_bytes::run();
    text::run();
    grid::run();
    recaptcha_v2::run();
    recaptcha_v2_proxy::run();
    recaptcha_v3::run();
    turnstile::run();
    challenge_page::run();
    aws_waf::run();
    hcaptcha::run();
    akamai_web::run();
    any_task::run();
    deadline::run();
    submit_and_wait::run();
    poll_with_interval::run();
    result_with_wait::run();
    report::run();
    balance::run();
    errors::run();
    configuration::run();
    many_tasks::run();
    let paths: BTreeSet<String> = server.calls().into_iter().map(|c| c.path).collect();
    for path in [
        "/api/solve",
        "/api/submit",
        "/api/result",
        "/api/report",
        "/api/balance",
    ] {
        assert!(paths.contains(path), "no example calls {path}");
    }
    assert!(
        server
            .calls()
            .iter()
            .all(|c| c.header("Authorization") == Some("Bearer sk_readme_example"))
    );
}

fn normalized(code: &str) -> String {
    code.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn readme_blocks_are_the_examples_below() {
    let readme = include_str!("../README.md");
    let this = normalized(include_str!("readme.rs"));
    let blocks: Vec<&str> = readme
        .split("```rust,no_run\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap())
        .collect();
    assert!(blocks.len() >= 10, "only {} examples", blocks.len());
    for block in blocks {
        assert!(
            this.contains(&normalized(block)),
            "not in tests/readme.rs:\n{block}"
        );
    }
}

example!(quick_start {
use skipcap::{ImageTask, SkipCap};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let solution = client.image(ImageTask::from_path("captcha.png")).await?;
    println!("{}", solution.answer);
    Ok(())
}
});

example!(image_bytes {
use skipcap::{ImageTask, Numeric, SkipCap};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = SkipCap::new()?;
    let bytes = std::fs::read("captcha.png")?;
    let task = ImageTask::from_bytes(bytes)
        .case_sensitive(true)
        .numeric(Numeric::DigitsAndLetters);
    let solution = client.image(task).await?;
    println!("{}", solution.answer);
    Ok(())
}
});

example!(text {
use skipcap::{SkipCap, TextTask};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let solution = client.text(TextTask::new("What is 5 + 3?")).await?;
    println!("{}", solution.answer);
    Ok(())
}
});

example!(grid {
use skipcap::{GridTask, SkipCap};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let task = GridTask::from_path("grid.png", "Select all images with traffic lights")
        .rows(3)
        .cols(3);
    let solution = client.grid(task).await?;
    println!("{}", solution.answer); // such as "click:1/4/7", or "click:none"
    Ok(())
}
});

example!(recaptcha_v2 {
use skipcap::{RecaptchaV2Task, SkipCap};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let task = RecaptchaV2Task::new(
        "6Le-wvkSAAAAAPBMRTvw0Q4Muexq9bi0DJwx_mJ-",
        "https://example.com/login",
    );
    let solution = client.recaptcha_v2(task).await?;
    let token = solution.answer; // send it in the g-recaptcha-response field
    println!("{token}");
    Ok(())
}
});

example!(recaptcha_v2_proxy {
use skipcap::{ProxyType, RecaptchaV2Task, SkipCap, TaskProxy};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("user", "pass");
    let task = RecaptchaV2Task::new(
        "6Le-wvkSAAAAAPBMRTvw0Q4Muexq9bi0DJwx_mJ-",
        "https://example.com/login",
    )
    .task_proxy(proxy);
    let token = client.recaptcha_v2(task).await?.answer;
    println!("{token}");
    Ok(())
}
});

example!(recaptcha_v3 {
use skipcap::{RecaptchaV3Task, SkipCap};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let task = RecaptchaV3Task::new(
        "6LcR_okUAAAAAPYrPe-HK_0RULO1aZM15ENyM-Mf",
        "https://example.com/checkout",
        "submit",
    );
    let token = client.recaptcha_v3(task).await?.answer;
    println!("{token}");
    Ok(())
}
});

example!(turnstile {
use skipcap::{SkipCap, TurnstileTask};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let task = TurnstileTask::new("1x00000000000000000000AA", "https://example.com/signup");
    let solution = client.turnstile(task).await?;
    let token = solution.answer; // send it in the cf-turnstile-response field
    let user_agent = solution.user_agent; // send the token with this User-Agent
    println!("{token} {user_agent:?}");
    Ok(())
}
});

example!(challenge_page {
use skipcap::{ProxyType, SkipCap, TaskProxy, TurnstileTask};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("user", "pass");
    let task = TurnstileTask::new("0x4AAAAAAADnPIDROrmt1Wwj", "https://example.com/")
        .page_data("3gAFo2l2MbhOYk...")
        .data("kEiFZbS0...")
        .action("managed")
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) ...")
        .task_proxy(proxy);
    let token = client.turnstile(task).await?.answer;
    println!("{token}");
    Ok(())
}
});

example!(aws_waf {
use skipcap::{AwsWafTask, ProxyType, SkipCap, TaskProxy};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("user", "pass");
    let task = AwsWafTask::new("https://example.com/", proxy)
        .key("challenge-key")
        .iv("challenge-iv")
        .context("challenge-context")
        .challenge_script("https://example.com/challenge.js")
        .captcha_script("https://example.com/captcha.js")
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) ...");
    let solution = client.aws_waf(task).await?;
    println!("{} {:?}", solution.answer, solution.user_agent);
    Ok(())
}
});

example!(hcaptcha {
use skipcap::{HCaptchaEnterprisePayload, HCaptchaTask, ProxyType, SkipCap, TaskProxy};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let proxy = TaskProxy::new(ProxyType::Http, "203.0.113.7", 8080).credentials("user", "pass");
    let task = HCaptchaTask::new(
        "10000000-ffff-ffff-ffff-000000000001",
        "https://example.com/register",
    )
    .task_proxy(proxy)
    .is_invisible(false)
    .enterprise_payload(HCaptchaEnterprisePayload::new().rqdata("rqdata-value"))
    .domain("hcaptcha.com")
    .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) ...")
    .fallback_to_actual_ua(true);
    let solution = client.hcaptcha(task).await?;
    println!("{} {:?} {:?}", solution.answer, solution.user_agent, solution.resp_key);
    Ok(())
}
});

example!(akamai_web {
use skipcap::{AkamaiFamily, AkamaiMaterial, AkamaiWebTask, SkipCap};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let material = AkamaiMaterial::new(AkamaiFamily::SensorV3)
        .profile("mac154")
        .script_url("https://example.com/sensor.js")
        .script("window._example = 1;");
    let task = AkamaiWebTask::new("https://example.com/", material)
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/154.0.0.0 Safari/537.36")
        .accept_language("en-US,en;q=0.9");
    let solution = client.akamai_web(task).await?;
    println!("{}", solution.answer);
    Ok(())
}
});

example!(any_task {
use skipcap::{RecaptchaV2Task, SkipCap, Task};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let task: Task = RecaptchaV2Task::new(
        "6Le-wvkSAAAAAPBMRTvw0Q4Muexq9bi0DJwx_mJ-",
        "https://example.com/login",
    )
    .into();
    let client = SkipCap::new()?;
    let solution = client.solve(task).await?;
    println!("{}", solution.answer);
    Ok(())
}
});

example!(deadline {
use std::time::Duration;

use skipcap::{SkipCap, SolveOptions, TextTask};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let options = SolveOptions::new().deadline(Duration::from_secs(20));
    let solution = client.solve_with(TextTask::new("What is 5 + 3?"), options).await?;
    println!("{}", solution.answer);
    Ok(())
}
});

example!(submit_and_wait {
use skipcap::{SkipCap, TurnstileTask};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let task = TurnstileTask::new("1x00000000000000000000AA", "https://example.com/signup");
    let task_id = client.submit(task).await?;
    // ... other work ...
    let solution = client.wait(&task_id).await?;
    println!("{}", solution.answer);
    Ok(())
}
});

example!(poll_with_interval {
use std::time::Duration;

use skipcap::{RecaptchaV2Task, SkipCap, WaitOptions};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let task = RecaptchaV2Task::new(
        "6Le-wvkSAAAAAPBMRTvw0Q4Muexq9bi0DJwx_mJ-",
        "https://example.com/login",
    );
    let task_id = client.submit(task).await?;
    let options = WaitOptions::new().interval(Duration::from_secs(5));
    let solution = client.wait_with(&task_id, options).await?;
    println!("{}", solution.answer);
    Ok(())
}
});

example!(result_with_wait {
use std::time::Duration;

use skipcap::{SkipCap, TextTask};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let task_id = client.submit(TextTask::new("What is 5 + 3?")).await?;
    match client.result_with_wait(&task_id, Duration::from_secs(30)).await? {
        Some(solution) => println!("{}", solution.answer),
        None => println!("still being solved"),
    }
    Ok(())
}
});

example!(report {
use skipcap::{RecaptchaV2Task, SkipCap, Verdict};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let task = RecaptchaV2Task::new(
        "6Le-wvkSAAAAAPBMRTvw0Q4Muexq9bi0DJwx_mJ-",
        "https://example.com/login",
    );
    let solution = client.recaptcha_v2(task).await?;
    let accepted = false; // what the site said about the token
    let verdict = if accepted { Verdict::Good } else { Verdict::Bad };
    client.report(&solution.task_id, verdict).await?;
    Ok(())
}
});

example!(balance {
use skipcap::SkipCap;

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let balance = client.balance().await?;
    if !balance.limited {
        println!("the account is not limited by a balance");
        return Ok(());
    }
    // Every sum is a string such as "10.0700"; the bonus fields are None without a bonus.
    println!("available: {:?}", balance.available); // what new tasks may cost
    println!("real: {:?}", balance.real); // the money you paid in
    println!("bonus: {:?}", balance.bonus); // bonus money, spent after real
    println!("frozen: {:?}", balance.frozen); // the part of real set aside for a refund you asked for
    println!("bonus expires at: {:?}", balance.bonus_expires_at); // RFC 3339
    println!("expiring then: {:?}", balance.bonus_expiring); // unused remainder of the bonus with the nearest expiry
    Ok(())
}
});

example!(errors {
use skipcap::{ApiErrorKind, Error, ImageTask, SkipCap, codes};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    match client.image(ImageTask::from_path("captcha.png")).await {
        Ok(solution) => println!("{}", solution.answer),
        Err(Error::TaskFailed { code, .. }) if code == codes::ERROR_CAPTCHA_UNSOLVABLE => {
            println!("the image could not be read");
        }
        Err(Error::TaskFailed { code, .. }) => println!("task failed: {code}"),
        Err(Error::Api(error)) if error.kind() == ApiErrorKind::QuotaExceeded => {
            println!("the quota of this API key is used up");
        }
        Err(Error::Api(error)) if error.kind() == ApiErrorKind::InsufficientBalance => {
            println!("top up the balance in the dashboard");
        }
        Err(error) => return Err(error),
    }
    Ok(())
}
});

example!(configuration {
use std::time::Duration;

use skipcap::{SkipCap, Timeouts, reqwest};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let http = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all("http://proxy.example.com:3128")?)
        .build()?;
    let mut timeouts = Timeouts::default();
    timeouts.image_deadline = Duration::from_secs(40);
    let client = SkipCap::builder()
        .api_key("YOUR_API_KEY") // default: SKIPCAP_API_KEY
        .base_url("https://api.skipcap.io") // default: SKIPCAP_BASE_URL, then this
        .timeouts(timeouts)
        .attempts(2)
        .http_client(http)
        .build()?;
    println!("{client:?}");
    Ok(())
}
});

example!(many_tasks {
use skipcap::{ImageTask, RecaptchaV2Task, SkipCap};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let v2 = RecaptchaV2Task::new(
        "6Le-wvkSAAAAAPBMRTvw0Q4Muexq9bi0DJwx_mJ-",
        "https://example.com/login",
    );
    let (image, token) = tokio::join!(
        client.image(ImageTask::from_path("captcha.png")),
        client.recaptcha_v2(v2),
    );
    println!("{} {}", image?.answer, token?.answer.len());
    Ok(())
}
});
