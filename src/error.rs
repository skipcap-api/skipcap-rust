use std::fmt;
use std::time::Duration;

use serde_json::Value;

use crate::{Billing, codes};

/// A `Result` with [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Structured failure details returned for Akamai tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AkamaiFailure {
    pub code: String,
    pub disposition: String,
    pub retryable: bool,
}

/// Every error of this crate.
///
/// | Variant | When |
/// |---|---|
/// | [`Connection`](Error::Connection) | the request did not reach the API, or its answer did not come back |
/// | [`Timeout`](Error::Timeout) | a request took longer than its timeout; also a connection error |
/// | [`Api`](Error::Api) | the API answered with an error; [`ApiError::kind`] tells which |
/// | [`TaskFailed`](Error::TaskFailed) | the task finished without an answer |
/// | [`DeadlineExceeded`](Error::DeadlineExceeded) | the task did not finish before the deadline of the call |
/// | [`InvalidArgument`](Error::InvalidArgument) | the call or the client settings are not valid |
/// | [`Io`](Error::Io) | the image file could not be read |
///
/// No message contains the API key, the image, the task proxy or the answer.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The request did not reach the API, or its answer did not come back.
    #[error("{message}")]
    #[non_exhaustive]
    Connection { message: String },

    /// A request took longer than its timeout.
    #[error("{message}")]
    #[non_exhaustive]
    Timeout { message: String },

    /// The API answered with an error.
    #[error(transparent)]
    Api(Box<ApiError>),

    /// The task finished without an answer; `code` says why, such as
    /// [`ERROR_CAPTCHA_UNSOLVABLE`](crate::codes::ERROR_CAPTCHA_UNSOLVABLE).
    /// `billing` says whether the task was charged; `None` when the API did
    /// not say.
    #[error("task {task_id} failed: {code}")]
    #[non_exhaustive]
    TaskFailed {
        task_id: String,
        code: String,
        billing: Option<Billing>,
        akamai_failure: Option<Box<AkamaiFailure>>,
    },

    /// The task did not finish before the deadline of the call.
    ///
    /// `task_id` is `None` when the deadline passed before the API returned one.
    /// The task may still finish later; [`SkipCap::result`](crate::SkipCap::result)
    /// shows it. `source` is the last error while waiting, if any.
    #[error("{} did not finish before the deadline", subject(task_id.as_deref()))]
    #[non_exhaustive]
    DeadlineExceeded {
        task_id: Option<String>,
        #[source]
        source: Option<Box<Error>>,
    },

    /// The call or the client settings are not valid, such as a missing API key.
    #[error("{0}")]
    InvalidArgument(String),

    /// The image file could not be read.
    #[error("could not read the image file: {0}")]
    Io(#[from] std::io::Error),
}

fn subject(task_id: Option<&str>) -> String {
    task_id.map_or_else(|| "the task".to_owned(), |id| format!("task {id}"))
}

impl Error {
    /// The request did not reach the API: [`Connection`](Error::Connection) or
    /// [`Timeout`](Error::Timeout).
    pub fn is_connection(&self) -> bool {
        matches!(self, Self::Connection { .. } | Self::Timeout { .. })
    }

    pub fn is_timeout(&self) -> bool {
        matches!(self, Self::Timeout { .. })
    }

    /// The error code of an [`Api`](Error::Api) or [`TaskFailed`](Error::TaskFailed)
    /// error; compare it with the constants of [`codes`](crate::codes).
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Api(error) => error.code(),
            Self::TaskFailed { code, .. } => Some(code),
            _ => None,
        }
    }

    /// The task of a [`TaskFailed`](Error::TaskFailed) or
    /// [`DeadlineExceeded`](Error::DeadlineExceeded) error.
    pub fn task_id(&self) -> Option<&str> {
        match self {
            Self::TaskFailed { task_id, .. } => Some(task_id),
            Self::DeadlineExceeded { task_id, .. } => task_id.as_deref(),
            _ => None,
        }
    }

    /// Structured Akamai failure details when returned by the API.
    pub fn akamai_failure(&self) -> Option<&AkamaiFailure> {
        match self {
            Self::TaskFailed { akamai_failure, .. } => akamai_failure.as_deref(),
            Self::Api(error) => error.akamai_failure(),
            _ => None,
        }
    }

    /// A failure that does not end the wait for an existing task: no answer, a
    /// 5xx, or a 429 other than `quota_exceeded`.
    pub(crate) fn is_transient(&self) -> bool {
        match self {
            Self::Connection { .. } | Self::Timeout { .. } => true,
            Self::Api(error) => match error.status {
                429 => error.code() != Some(codes::QUOTA_EXCEEDED),
                status => status >= 500,
            },
            _ => false,
        }
    }

    /// The pause the API asked for before the next request.
    pub(crate) fn requested_pause(&self) -> Option<Duration> {
        match self {
            Self::Api(error) => error.requested_pause(),
            _ => None,
        }
    }

    pub(crate) fn deadline(task_id: Option<&str>, source: Option<Error>) -> Self {
        Self::DeadlineExceeded {
            task_id: task_id.map(str::to_owned),
            source: source.map(Box::new),
        }
    }
}

/// Which kind of error the API answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ApiErrorKind {
    /// HTTP 401: the API key is missing or not valid.
    Authentication,
    /// HTTP 429 `ERROR_RATE_LIMIT`: too many requests, slow down. Another 429 is
    /// [`Other`](Self::Other).
    RateLimit,
    /// HTTP 429 `quota_exceeded`: the quota of the API key is used up.
    QuotaExceeded,
    /// HTTP 400 or 422, or 409 `idempotency_conflict`: fix the request.
    InvalidRequest,
    /// HTTP 404: no such task for this API key.
    NotFound,
    /// HTTP 5xx, whatever its code.
    Server,
    /// Any other error answer, such as 403 or another 409.
    Other,
    // Added last, so the earlier variants keep their discriminants.
    /// HTTP 402 `insufficient_balance`: the balance is too low for this task;
    /// top up the balance in the dashboard. Another 402 is [`Other`](Self::Other).
    InsufficientBalance,
}

/// An error answer of the API.
#[derive(Clone)]
pub struct ApiError {
    kind: ApiErrorKind,
    status: u16,
    code: Option<String>,
    message: String,
    request_id: Option<String>,
    body: Value,
    retry_after: Option<Duration>,
    akamai_failure: Option<AkamaiFailure>,
}

/// Without the body: it is for code, not for logs.
impl fmt::Debug for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiError")
            .field("kind", &self.kind)
            .field("status", &self.status)
            .field("code", &self.code)
            .field("message", &self.message)
            .field("request_id", &self.request_id)
            .finish_non_exhaustive()
    }
}

impl ApiError {
    pub(crate) fn new(
        status: u16,
        code: Option<String>,
        message: String,
        request_id: Option<String>,
        body: Value,
        retry_after: Option<Duration>,
    ) -> Self {
        let kind = match (status, code.as_deref()) {
            (500.., _) => ApiErrorKind::Server,
            (401, _) => ApiErrorKind::Authentication,
            (429, Some(codes::ERROR_RATE_LIMIT)) => ApiErrorKind::RateLimit,
            (429, Some(codes::QUOTA_EXCEEDED)) => ApiErrorKind::QuotaExceeded,
            (402, Some(codes::INSUFFICIENT_BALANCE)) => ApiErrorKind::InsufficientBalance,
            (400 | 422, _) | (409, Some(codes::IDEMPOTENCY_CONFLICT)) => {
                ApiErrorKind::InvalidRequest
            }
            (404, _) => ApiErrorKind::NotFound,
            _ => ApiErrorKind::Other,
        };
        Self {
            kind,
            status,
            code,
            message,
            request_id,
            body,
            retry_after,
            akamai_failure: None,
        }
    }

    pub(crate) fn with_akamai_failure(mut self, failure: Option<AkamaiFailure>) -> Self {
        self.akamai_failure = failure;
        self
    }

    /// Structured Akamai failure details when returned by the API.
    pub fn akamai_failure(&self) -> Option<&AkamaiFailure> {
        self.akamai_failure.as_ref()
    }

    /// `Retry-After`, or 15 s for `ERROR_RATE_LIMIT` without it.
    pub(crate) fn requested_pause(&self) -> Option<Duration> {
        self.retry_after.or_else(|| {
            (self.code() == Some(codes::ERROR_RATE_LIMIT)).then_some(Duration::from_secs(15))
        })
    }

    pub fn kind(&self) -> ApiErrorKind {
        self.kind
    }

    /// The HTTP status.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The error code, a code unknown to this version as a plain string, or
    /// `None` when the answer had no code.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// The `X-Request-ID` of the answer; quote it when you contact support.
    pub fn request_id(&self) -> Option<&str> {
        self.request_id.as_deref()
    }

    /// The JSON body of the answer, or its raw text as a JSON string when it is
    /// not JSON.
    pub fn body(&self) -> &Value {
        &self.body
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HTTP {}", self.status)?;
        if let Some(code) = &self.code {
            write!(f, " {code}")?;
        }
        write!(f, ": {}", self.message)?;
        if let Some(id) = &self.request_id {
            write!(f, " (request ID {id})")?;
        }
        Ok(())
    }
}

impl std::error::Error for ApiError {}

impl From<ApiError> for Error {
    fn from(error: ApiError) -> Self {
        Self::Api(Box::new(error))
    }
}
