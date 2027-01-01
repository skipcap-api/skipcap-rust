# SkipCap for Rust

The official Rust client for the [SkipCap](https://skipcap.io) CAPTCHA solving
API: image and text CAPTCHAs, grids, reCAPTCHA v2 and v3 (including
Enterprise), Cloudflare Turnstile, AWS WAF, hCaptcha and Akamai Web, in one call each.

- One method call per CAPTCHA. You get the answer as soon as it is ready,
  without writing a polling loop.
- Async, on tokio and reqwest with rustls.
- Temporary errors are retried for you, without creating a second task.
- One `Error` enum with a variant per kind of failure.

Requires Rust 1.85 or newer.

## Install

Add to your `Cargo.toml`:

```toml
[dependencies]
skipcap = { git = "https://github.com/skipcap-api/skipcap-rust", tag = "v0.4.0" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

## Quick start

Get an API key in your SkipCap dashboard and put it into the `SKIPCAP_API_KEY`
environment variable, or pass it with `SkipCap::builder().api_key(...)`.

```rust,no_run
use skipcap::{ImageTask, SkipCap};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let solution = client.image(ImageTask::from_path("captcha.png")).await?;
    println!("{}", solution.answer);
    Ok(())
}
```

Every method returns a `Solution`:

| Field | What it is |
|---|---|
| `task_id` | ID of the task, for `report()` and support |
| `answer` | the text, the grid tiles or the token |
| `solve_time_ms` | how long solving took, when known |
| `user_agent` | Turnstile, AWS WAF and hCaptcha: the User-Agent to send the token with |
| `resp_key` | hCaptcha Enterprise: the response key returned alongside the token, or `None` |
| `request_id` | ID of the API response; quote it when you contact support |
| `metadata` | every other detail the API returned |
| `billing` | whether the task was charged: a `Billing` with `charged` and `reason`; `None` when the API did not say |

`billing.reason` is `None` for an ordinary task. `client_proxy_failure` means
the proxy you passed did not work, so the task is free;
`client_proxy_failure_limit` means it did not work, but its free failures are
used up, so the task is charged.
`client_page_failure` and `client_page_failure_limit` mean the same for
the page you passed when it turned out wrong once opened (its site key
was not found or did not match, or it led to another host). A reason this version does not know yet still
comes through as a plain string.

## Task types

### Image

Give the image as bytes (`ImageTask::from_bytes`), a file
(`ImageTask::from_path`, read when the task is sent) or a Base64 string
(`ImageTask::from_base64`).

```rust,no_run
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
```

Options: `case_sensitive`, `numeric` (any characters, digits only, letters
only, only digits or only letters, both), `phrase` (several words), `calc` (the
answer is the result of a math expression), `instructions`, `language` (such as
`en` or `ru`).

### Text

```rust,no_run
use skipcap::{SkipCap, TextTask};

#[tokio::main]
async fn main() -> Result<(), skipcap::Error> {
    let client = SkipCap::new()?;
    let solution = client.text(TextTask::new("What is 5 + 3?")).await?;
    println!("{}", solution.answer);
    Ok(())
}
```

`TextTask` takes the same options as `ImageTask`.

### Grid

```rust,no_run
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
```

`instructions` is required; an empty or whitespace-only instruction fails with
`Error::InvalidArgument` before any request.

### reCAPTCHA v2

reCAPTCHA v2 and reCAPTCHA Enterprise checkbox keys.

```rust,no_run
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
```

Some sites do not show the check to every address or country. If the task does
not find the widget on a page that opens for you, pass your own proxy:

```rust,no_run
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
```

`TaskProxy` takes a `ProxyType` (`Http`, `Https`, `Socks4` or `Socks5`), the
host, the port (1 to 65535) and, if the proxy needs them, the login and
password together with `credentials` (both empty count as none). An empty
host, port 0 or only one of the login and password empty is an
`Error::InvalidArgument` before any request (or via `TaskProxy::validate()`). The API refuses a proxy it cannot use with code
`invalid_proxy` (`codes::INVALID_PROXY`); if the proxy does not work for the
task, the task fails with `Error::TaskFailed` and code `proxy_unreachable`
(`codes::PROXY_UNREACHABLE`) and the SDK does not resubmit it. Check the
`billing` field of the error (`charged` and `reason`) to see whether it was charged.
`task_proxy` is a parameter of the task, not the proxy of your own connection
to the API; that one is set on the HTTP client (see
[Configuration](#configuration)).

### reCAPTCHA v3

reCAPTCHA v3 and reCAPTCHA Enterprise score keys. The action is the value the
page passes to `grecaptcha.execute`.

```rust,no_run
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
```

### Cloudflare Turnstile

```rust,no_run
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
```

For a Cloudflare challenge page, pass the values of that page: `page_data`
(`chlPageData`), `data` (`cData`) and `action`. `user_agent` is optional and
does not change the User-Agent the token is obtained with; use
`solution.user_agent` from the answer if you need a matching one. These values
are valid once, so a failed challenge task is not sent again automatically.

```rust,no_run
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
```

`task_proxy` is your proxy, the same `TaskProxy` as for
[reCAPTCHA v2](#recaptcha-v2).

### AWS WAF

`website_url` and `task_proxy` are required. Leave `key`, `iv` and `context`
empty to request a token for the URL only, or pass all three together for a
challenge response (partial sets fail with `Error::InvalidArgument` before any
request). `challenge_script`, `captcha_script` and `user_agent` are optional.
Unlike Turnstile, `user_agent` is applied when obtaining the token; the
effective User-Agent is returned in `solution.user_agent`. Challenge
parameters (`key`, `iv`, `context`) are valid once, so a failed task that
includes them is never retried as a new task (transport retries for the initial
request reuse the same `Idempotency-Key` so at most one task is created).

```rust,no_run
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
```

### hCaptcha

`site_key` (the widget UUID) and `website_url` are required. `task_proxy` is
optional: without it the token is obtained directly; pass it for a specific IP
(which is recommended for Enterprise `rqdata` tasks). `is_invisible` marks an
invisible widget. Pass an `HCaptchaEnterprisePayload` with `enterprise_payload`
to enable Enterprise mode, with an optional `rqdata` string. `domain` (up to 253
bytes), `user_agent` (up to 512 bytes, applied when obtaining the token) and
`fallback_to_actual_ua` (default `true`) are optional. The effective User-Agent
is returned in `solution.user_agent`, and an Enterprise response key, when
returned, in `solution.resp_key`. Hash fragments in `website_url` are ignored
by the API.

```rust,no_run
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
```

### Akamai Web

Pass `page_url` and `AkamaiMaterial` (with `AkamaiFamily`, `script_url`,
`script`, `script_units`, `xhr_overrides`, or `sec_cpt_challenge` and
`sec_cpt_cookie` for `sec_cpt`). When `material.context` or
`material.sec_cpt_challenge` is set, a failed task is not sent again
automatically.

```rust,no_run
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
```

### Any task with `solve()`

The methods above call `solve()`, which takes a task of any kind. Build the task
in one place and solve it in another:

```rust,no_run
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
```

## How waiting works

`solve()` and the task methods send the task and wait for the answer in the same
request. If the answer is not ready within the request, the client keeps
waiting for the same task, and returns as soon as the answer is ready. It never
sends a second task while waiting.

The wait ends with the deadline of the call: 70 seconds for image, text and
grid tasks, 300 seconds for reCAPTCHA, Turnstile, AWS WAF, hCaptcha and Akamai Web. Then
`Error::DeadlineExceeded` is returned. For image, text and grid tasks, if the
task does not finish within the server wait, it fails with `Error::TaskFailed`
and code `solve_timeout` (`codes::SOLVE_TIMEOUT`). Set your own deadline with
`solve_with()`:

```rust,no_run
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
```

If your deadline is shorter than the time the task needs, the task may still be
solved after the call has given up. `result(task_id)` shows it.

When a task fails for a reason that a new task can fix, `solve()` sends one more
task after 10 seconds. `SolveOptions::attempts(1)` turns this off; `attempts(3)`
allows three tasks in all.

Dropping the future of a call stops it at once. A task that the API has already
created goes on.

## Submit now, wait later

To do other work while a task is being solved, create it with `submit()` and
wait for it with `wait()`. `wait()` returns as soon as the answer is ready:

```rust,no_run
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
```

If you prefer to poll, pass an interval: the client then asks every interval,
for up to 180 seconds unless you set a deadline.

```rust,no_run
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
```

`result(task_id)` asks once: it returns `Some(Solution)`, or `None` while the
task is still being solved. `result_with_wait(task_id, wait)` waits up to
`wait` (60 seconds at most) for the answer before it returns `None`.

```rust,no_run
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
```

## Report whether the answer worked

After you have used the answer, tell SkipCap whether the site accepted it. Send
the report within 5 minutes after the task is solved; a new report for the same
task replaces the previous one. The client never sends a report by itself.

```rust,no_run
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
```

## Balance

`balance()` reads the balance of your account in US dollars. It is free and
creates no task.

```rust,no_run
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
```

Sums are decimal strings with four fraction digits, exactly as the API sent
them. Parse them with a decimal type, never a float. A task is created when
its price is not above `available`; when it is, solving and submitting fail
with an `ApiErrorKind::InsufficientBalance` error. An account that a balance
does not limit has `limited` false and every other field `None`. A key without
the right to read the balance gets an API error with HTTP 403
`insufficient_scope`. Too many balance reads from one address in a minute are
refused with an `ApiErrorKind::RateLimit` error; `balance()` returns it at
once, without a repeat, unless the API names a pause in `Retry-After`.

## Errors

Every method returns `Result<_, skipcap::Error>`:

| Variant | When |
|---|---|
| `Error::Connection` | the request did not reach the API |
| `Error::Timeout` | a request took longer than its timeout |
| `Error::Api` | the API answered with an error: a boxed `ApiError`, `kind()` tells which |
| `Error::TaskFailed` | the task was not solved; `code` says why |
| `Error::DeadlineExceeded` | the task did not finish before the deadline |
| `Error::InvalidArgument` | the call or the client settings are not valid, such as no API key |
| `Error::Io` | the image file could not be read |

`ApiErrorKind` is one of:

| Kind | When |
|---|---|
| `Authentication` | 401: the API key is missing or not valid |
| `RateLimit` | 429 `ERROR_RATE_LIMIT`: too many requests |
| `QuotaExceeded` | 429 `quota_exceeded`: the quota is used up |
| `InsufficientBalance` | 402 `insufficient_balance`: the balance is too low for this task; top up the balance in the dashboard |
| `InvalidRequest` | 400, 422, 409 `idempotency_conflict`: fix the request |
| `NotFound` | 404: no such task |
| `Server` | 5xx, whatever its code |
| `Other` | any other error answer, such as a 429 without a code or a redirect |

- `ApiError` has `status()`, `code()`, `message()`, `request_id()` and `body()`.
- `Error::TaskFailed` has `task_id`, `code`, such as
  `ERROR_CAPTCHA_UNSOLVABLE`, and `billing`, as in `Solution`.
- `Error::DeadlineExceeded` has `task_id` and, as `source`, the last error while
  waiting.
- `Error::is_connection()` is true for both `Connection` and `Timeout`.
- "Still being solved" is never an error.

Compare codes with the constants of `skipcap::codes`. A code that this version
does not know yet still comes through as a plain string.

```rust,no_run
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
```

Error messages and `Debug` output never contain your API key, the image, the
login and password of the task proxy or the answer.

### What is retried

Each request is retried up to 2 times after a short pause when the error is
temporary: no connection, a timeout, too many requests (after 15 seconds), or a
temporary server error. A `Retry-After` header is respected. Every new task
carries an `Idempotency-Key`, the same one in each retry of the request, so a
retry never creates a second task. Pass `SolveOptions::idempotency_key()` or
`SubmitOptions::idempotency_key()` to use your own key.

While the client waits for the answer of a task, temporary errors do not end
the wait: it keeps waiting for the same task until the deadline, with a pause
after each error. The wait ends early only on an invalid request, a wrong API
key, an unknown task, `quota_exceeded`, or a failed task.

Never retried: `quota_exceeded`, `insufficient_balance`, invalid requests (400, 422), a wrong API key
(401), conflicts (409, such as one `Idempotency-Key` used for two different
tasks) and task types that are not available right now.

## Configuration

```rust,no_run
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
```

- `http_client` is your own `reqwest::Client`, for a proxy to the API, custom
  TLS or connection limits. `skipcap::reqwest` is the version this crate uses.
  The client the SDK creates follows no redirects, so a request is never sent
  again to another address; a client you pass in keeps its own redirect policy.
- `idempotency(false)` turns off the `Idempotency-Key` of new tasks. Then a
  request that may have created a task is not sent again.
- Cloning a `SkipCap` is cheap and shares its connection.
  `client.with_timeouts(...)?` returns a client with other timeouts that shares
  the connection too.
- The client sends `User-Agent: skipcap-rust/<version>` and nothing else about
  your machine. It has no telemetry, no logging and no global state.

### Timeouts and deadlines

A timeout limits one whole HTTP request. A deadline covers a whole call with
all its requests and pauses.

| `Timeouts` field | Default | Covers |
|---|---|---|
| `connect` | 5 s | connecting to the API, when the client creates its own `reqwest::Client` |
| `long_request` | 75 s | a request that waits for the answer (`solve`, `result_with_wait`); keep it at 65–75 s, below 10 s it is refused |
| `request` | 30 s | every other request |
| `image_deadline` | 70 s | `solve()` of image, text and grid tasks |
| `token_deadline` | 300 s | `solve()` of reCAPTCHA, Turnstile, AWS WAF, hCaptcha and Akamai Web, and `wait()` without an interval |
| `poll_deadline` | 180 s | `wait_with()` with an interval |

Change them for one client with `Timeouts`, for one call with
`SolveOptions::deadline()` or `WaitOptions::deadline()`, or for a group of calls
with `client.with_timeouts(...)`.

## Many tasks at once

A `SkipCap` is cheap to clone and safe to use from many tasks at once; the
client sets no limit on concurrent requests. Its methods take `&self`, so calls
can run side by side:

```rust,no_run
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
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
