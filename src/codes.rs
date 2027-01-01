//! Error codes of the SkipCap API.
//!
//! [`Error::code`](crate::Error::code) returns one of these strings. A code that
//! is not listed here still comes through as a plain string.

// Access
pub const MISSING_AUTH: &str = "missing_auth";
pub const INVALID_AUTH_FORMAT: &str = "invalid_auth_format";
pub const INVALID_API_KEY: &str = "invalid_api_key";
pub const IP_NOT_ALLOWED: &str = "ip_not_allowed";
pub const INSUFFICIENT_SCOPE: &str = "insufficient_scope";

// Request
pub const INVALID_JSON: &str = "invalid_json";
pub const MISSING_TYPE: &str = "missing_type";
pub const INVALID_TYPE: &str = "invalid_type";
pub const UNSUPPORTED_TYPE: &str = "unsupported_type";
pub const EMPTY_IMAGE: &str = "empty_image";
pub const EMPTY_TEXT: &str = "empty_text";
pub const INVALID_IMAGE: &str = "invalid_image";
pub const IMAGE_TOO_LARGE: &str = "image_too_large";
pub const MISSING_RECAPTCHA_PARAMS: &str = "missing_recaptcha_params";
pub const INVALID_RECAPTCHA_ACTION: &str = "invalid_recaptcha_action";
pub const INVALID_RECAPTCHA_PARAMS: &str = "invalid_recaptcha_params";
pub const INVALID_PAGE_URL: &str = "invalid_page_url";
pub const UNSUPPORTED_RECAPTCHA_OPTION: &str = "unsupported_recaptcha_option";
pub const MISSING_TURNSTILE_PARAMS: &str = "missing_turnstile_params";
pub const INVALID_TURNSTILE_PARAMS: &str = "invalid_turnstile_params";
pub const FORBIDDEN_TURNSTILE_DESTINATION: &str = "forbidden_turnstile_destination";
pub const INVALID_PARAMS: &str = "invalid_params";
pub const INVALID_PROXY: &str = "invalid_proxy";
pub const MISSING_TASK_ID: &str = "missing_task_id";
pub const INVALID_WAIT: &str = "invalid_wait";
pub const INVALID_IDEMPOTENCY_KEY: &str = "invalid_idempotency_key";
pub const IDEMPOTENCY_CONFLICT: &str = "idempotency_conflict";
pub const INVALID_REPORT_RESULT: &str = "invalid_report_result";
pub const MISSING_AKAMAI_PARAMS: &str = "missing_akamai_params";
pub const UNSUPPORTED_FLOW_FAMILY: &str = "unsupported_flow_family";
pub const ERROR_RECAPTCHA_PARAMS: &str = "ERROR_RECAPTCHA_PARAMS";
pub const ERROR_TURNSTILE_PARAMS: &str = "ERROR_TURNSTILE_PARAMS";

// Task
pub const TASK_NOT_FOUND: &str = "task_not_found";
pub const SOLVE_TIMEOUT: &str = "solve_timeout";
pub const ERROR_CAPTCHA_UNSOLVABLE: &str = "ERROR_CAPTCHA_UNSOLVABLE";
pub const ERROR_TURNSTILE_TIMEOUT: &str = "ERROR_TURNSTILE_TIMEOUT";
pub const ERROR_BAD_PROXY: &str = "ERROR_BAD_PROXY";
pub const PROXY_UNREACHABLE: &str = "proxy_unreachable";
pub const ERROR_TURNSTILE_CHALLENGE_PARAMS_REQUIRED: &str =
    "ERROR_TURNSTILE_CHALLENGE_PARAMS_REQUIRED";
pub const TASK_NOT_COMPLETED: &str = "task_not_completed";
pub const REPORT_WINDOW_EXPIRED: &str = "report_window_expired";
pub const AKAMAI_ERROR: &str = "akamai_error";
pub const AKAMAI_CONTEXT_EXPIRED: &str = "akamai_context_expired";
pub const AKAMAI_CONTEXT_INVALID: &str = "akamai_context_invalid";
pub const AKAMAI_SCRIPT_UNAVAILABLE: &str = "akamai_script_unavailable";
pub const RUNTIME_FAILED: &str = "runtime_failed";
pub const SOLVER_DEADLINE_EXCEEDED: &str = "solver_deadline_exceeded";

// Limits
pub const QUOTA_EXCEEDED: &str = "quota_exceeded";
pub const INSUFFICIENT_BALANCE: &str = "insufficient_balance";
pub const ERROR_RATE_LIMIT: &str = "ERROR_RATE_LIMIT";
pub const QUOTA_UNAVAILABLE: &str = "quota_unavailable";

// Availability
pub const NO_SLOT_AVAILABLE: &str = "no_slot_available";
pub const IDEMPOTENCY_UNAVAILABLE: &str = "idempotency_unavailable";
pub const BALANCE_UNAVAILABLE: &str = "balance_unavailable";
pub const INTERNAL_ERROR: &str = "internal_error";
pub const UNKNOWN_STATUS: &str = "unknown_status";
pub const SOLVER_NOT_CONFIGURED: &str = "solver_not_configured";
pub const RECAPTCHA_NOT_CONFIGURED: &str = "recaptcha_not_configured";
pub const TURNSTILE_NOT_CONFIGURED: &str = "turnstile_not_configured";
pub const AWS_WAF_NOT_CONFIGURED: &str = "aws_waf_not_configured";
pub const HCAPTCHA_NOT_CONFIGURED: &str = "hcaptcha_not_configured";
pub const AKAMAI_NOT_CONFIGURED: &str = "akamai_not_configured";
pub const ERROR_NO_SLOT_AVAILABLE: &str = "ERROR_NO_SLOT_AVAILABLE";
pub const ERROR_INTERNAL_ERROR: &str = "ERROR_INTERNAL_ERROR";

/// Every code above.
pub const ALL: &[&str] = &[
    MISSING_AUTH,
    INVALID_AUTH_FORMAT,
    INVALID_API_KEY,
    IP_NOT_ALLOWED,
    INSUFFICIENT_SCOPE,
    INVALID_JSON,
    MISSING_TYPE,
    INVALID_TYPE,
    UNSUPPORTED_TYPE,
    EMPTY_IMAGE,
    EMPTY_TEXT,
    INVALID_IMAGE,
    IMAGE_TOO_LARGE,
    MISSING_RECAPTCHA_PARAMS,
    INVALID_RECAPTCHA_ACTION,
    INVALID_RECAPTCHA_PARAMS,
    INVALID_PAGE_URL,
    UNSUPPORTED_RECAPTCHA_OPTION,
    MISSING_TURNSTILE_PARAMS,
    INVALID_TURNSTILE_PARAMS,
    FORBIDDEN_TURNSTILE_DESTINATION,
    INVALID_PARAMS,
    INVALID_PROXY,
    MISSING_TASK_ID,
    INVALID_WAIT,
    INVALID_IDEMPOTENCY_KEY,
    IDEMPOTENCY_CONFLICT,
    INVALID_REPORT_RESULT,
    MISSING_AKAMAI_PARAMS,
    UNSUPPORTED_FLOW_FAMILY,
    ERROR_RECAPTCHA_PARAMS,
    ERROR_TURNSTILE_PARAMS,
    TASK_NOT_FOUND,
    SOLVE_TIMEOUT,
    ERROR_CAPTCHA_UNSOLVABLE,
    ERROR_TURNSTILE_TIMEOUT,
    ERROR_BAD_PROXY,
    PROXY_UNREACHABLE,
    ERROR_TURNSTILE_CHALLENGE_PARAMS_REQUIRED,
    TASK_NOT_COMPLETED,
    REPORT_WINDOW_EXPIRED,
    AKAMAI_ERROR,
    AKAMAI_CONTEXT_EXPIRED,
    AKAMAI_CONTEXT_INVALID,
    AKAMAI_SCRIPT_UNAVAILABLE,
    RUNTIME_FAILED,
    SOLVER_DEADLINE_EXCEEDED,
    QUOTA_EXCEEDED,
    INSUFFICIENT_BALANCE,
    ERROR_RATE_LIMIT,
    QUOTA_UNAVAILABLE,
    NO_SLOT_AVAILABLE,
    IDEMPOTENCY_UNAVAILABLE,
    BALANCE_UNAVAILABLE,
    INTERNAL_ERROR,
    UNKNOWN_STATUS,
    SOLVER_NOT_CONFIGURED,
    RECAPTCHA_NOT_CONFIGURED,
    TURNSTILE_NOT_CONFIGURED,
    AWS_WAF_NOT_CONFIGURED,
    HCAPTCHA_NOT_CONFIGURED,
    AKAMAI_NOT_CONFIGURED,
    ERROR_NO_SLOT_AVAILABLE,
    ERROR_INTERNAL_ERROR,
];

/// Reasons of a failed task after which a new task may help.
pub(crate) const RESEND: &[&str] = &[
    ERROR_CAPTCHA_UNSOLVABLE,
    ERROR_TURNSTILE_TIMEOUT,
    ERROR_INTERNAL_ERROR,
    ERROR_NO_SLOT_AVAILABLE,
    RUNTIME_FAILED,
    SOLVER_DEADLINE_EXCEEDED,
];

/// 503 answers sent before a task is created, so even a request without an
/// idempotency key may be sent again.
pub(crate) const BEFORE_TASK_503: &[&str] = &[
    NO_SLOT_AVAILABLE,
    QUOTA_UNAVAILABLE,
    IDEMPOTENCY_UNAVAILABLE,
];
