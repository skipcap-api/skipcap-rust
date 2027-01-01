# Changelog

## 0.4.0

Akamai Web support.

- Add `AkamaiFamily`, `AkamaiMaterial`, `AkamaiScriptUnit`,
  `AkamaiSecCptChallenge`, `AkamaiXhrOverride`, `AkamaiWebTask`, and
  `SkipCap::akamai_web()` for Akamai Web tasks (`type: "akamai_web"`),
  supporting `sensor_v2`, `sensor_v3`, `sbsd`, `interstitial`, and `sec_cpt`
  flows.
- Add `AkamaiFailure` and `akamai_failure()` on `Error` and `ApiError`, plus
  Akamai error codes (`MISSING_AKAMAI_PARAMS`, `UNSUPPORTED_FLOW_FAMILY`,
  `AKAMAI_NOT_CONFIGURED`, `AKAMAI_ERROR`, `AKAMAI_CONTEXT_EXPIRED`,
  `AKAMAI_CONTEXT_INVALID`, `AKAMAI_SCRIPT_UNAVAILABLE`, `RUNTIME_FAILED`,
  `SOLVER_DEADLINE_EXCEEDED`).
- Keep sensitive Akamai session cookies, script sources, `xhr_overrides`,
  `context`, and `sec_cpt` inputs out of `Debug` output and error
  messages/bodies.

## 0.3.0

hCaptcha support.

- Add `HCaptchaTask`, `HCaptchaEnterprisePayload` and `SkipCap::hcaptcha()` for hCaptcha token tasks (`type: "hcaptcha"`), with required `site_key` (UUID) and `website_url`, optional `TaskProxy` (no proxy needed by default), `is_invisible`, `enterprise_payload` (`rqdata`), `domain`, `user_agent` and `fallback_to_actual_ua`.
- Add `Solution::resp_key` for the optional hCaptcha Enterprise response key (`metadata.resp_key`).
- Add `codes::HCAPTCHA_NOT_CONFIGURED` (`hcaptcha_not_configured`).

## 0.2.0

AWS WAF support and security hardening.

- Add `AwsWafTask` and `SkipCap::aws_waf()` for AWS WAF token tasks (`type: "aws_waf"`), with required `TaskProxy`, optional `key`/`iv`/`context` (all three together or all omitted; single-use when set), `challenge_script`, `captcha_script`, and applied `user_agent`.
- Add `codes::AWS_WAF_NOT_CONFIGURED` (`aws_waf_not_configured`) and `codes::INVALID_PARAMS` (`invalid_params`).
- Redact structured JSON credential fields (`password`, `proxy_password`, `login`, etc.) in error messages regardless of secret length.

## 0.1.1

Contract alignment and reliability fixes.

- Require `instructions` in `GridTask::new`, `from_bytes`, `from_path`, and
  `from_base64` (matching the API requirement for non-empty
  `options.instructions` on `grid` tasks); removed the optional
  `.instructions(...)` setter.
- Return `Error::DeadlineExceeded` when a failure or 5xx/503 occurs past the
  deadline with `idempotency(false)`.
- Reject non-`http`/`https` or hostless `base_url` values in
  `SkipCapBuilder::build()` and validate `TaskProxy` upfront.
- Align `page_data=""` handling, `client_page_failure*` billing reasons, and
  HTTP 504 handling without `task_id`.

## 0.1.0

First release.

- `task_proxy` takes a `TaskProxy`
  (`ProxyType`, host, port, optional `credentials(login, password)`).
  `RecaptchaV2Task` and `TurnstileTask` have it;
  `RecaptchaV3Task` has no proxy. An empty host, port 0, or only one of
  login and password empty is an `Error::InvalidArgument` before any request
  (or via `TaskProxy::validate()`). The login and password are kept out of
  errors and `Debug`.
- Error code `codes::PROXY_UNREACHABLE` (`proxy_unreachable`): the task proxy
  did not work. The task is not sent again.
- `Solution::billing` and the `billing` field of `Error::TaskFailed`: a
  `Billing` with `charged` and `reason`, or `None` when the API did not say.
- `balance()` reads the balance of the account (`GET /api/balance`): a
  `Balance` with `limited`, `real`, `bonus`, `frozen`, `available`,
  `bonus_expires_at` and `bonus_expiring`; sums are decimal strings as sent, so
  no digit is lost. A balance too low for a task is an `Error::Api` of kind
  `ApiErrorKind::InsufficientBalance` (HTTP 402 `insufficient_balance`), never
  retried. Codes `codes::INSUFFICIENT_BALANCE`, `codes::BALANCE_UNAVAILABLE` (a
  balance read is retried after it), `codes::INSUFFICIENT_SCOPE` and
  `codes::IP_NOT_ALLOWED`.
- `balance()` returns too many balance reads (`ERROR_RATE_LIMIT`) at once, with
  no repeat, unless the answer has `Retry-After`. An HTTP 402 is final even
  when its body breaks off: never repeated, code `insufficient_balance`.

- `SkipCap` client with `image`, `text`, `grid`, `recaptcha_v2`,
  `recaptcha_v3`, `turnstile`, `solve`, `submit`, `result`, `wait` and
  `report`, plus `solve_with`, `submit_with`, `result_with_wait` and
  `wait_with` for settings of one call.
- One `Error` enum: `Connection`, `Timeout`, `Api` (with `ApiErrorKind`),
  `TaskFailed`, `DeadlineExceeded`, `InvalidArgument`, `Io`.
- Defaults: timeouts 5 s (connect), 75 s (requests that wait for the answer),
  30 s (other requests); deadlines 70 s (image, text, grid), 300 s (reCAPTCHA,
  Turnstile, `wait()`), 180 s (`wait_with()` with an interval); 2 retries per
  request; 2 tasks per `solve()`.
- While waiting for a task, temporary errors do not end the wait; only the
  deadline, a request error or a failed task does.
- The HTTP client the SDK creates follows no redirects; errors and `Debug`
  output never carry the API key, the task proxy, the image or the answer.
- Requires Rust 1.85 or newer.
