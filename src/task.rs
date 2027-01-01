use std::fmt;
use std::path::PathBuf;

use base64::Engine as _;
use serde_json::{Map, Value, json};

use crate::akamai::AkamaiWebTask;
use crate::{Error, Result};

/// An image of a task: bytes, a file, or a Base64 string.
#[derive(Clone)]
pub enum Image {
    Bytes(Vec<u8>),
    /// Read when the task is sent.
    Path(PathBuf),
    Base64(String),
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(bytes) => write!(f, "Bytes({} bytes)", bytes.len()),
            Self::Path(path) => f.debug_tuple("Path").field(path).finish(),
            Self::Base64(text) => write!(f, "Base64({} chars)", text.len()),
        }
    }
}

impl Image {
    async fn base64(&self) -> Result<String> {
        let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(match self {
            Self::Bytes(bytes) => encode(bytes),
            Self::Path(path) => encode(&tokio::fs::read(path).await?),
            Self::Base64(text) => text.clone(),
        })
    }
}

/// Which characters the answer of an image or text CAPTCHA has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Numeric {
    Any,
    DigitsOnly,
    LettersOnly,
    /// Only digits or only letters.
    DigitsOrLetters,
    /// Both digits and letters.
    DigitsAndLetters,
}

impl Numeric {
    fn wire(self) -> u8 {
        match self {
            Self::Any => 0,
            Self::DigitsOnly => 1,
            Self::LettersOnly => 2,
            Self::DigitsOrLetters => 3,
            Self::DigitsAndLetters => 4,
        }
    }
}

/// Hints shared by image and text CAPTCHAs.
#[derive(Debug, Clone, Default)]
struct TextHints {
    case_sensitive: Option<bool>,
    numeric: Option<Numeric>,
    phrase: Option<bool>,
    calc: Option<bool>,
    instructions: Option<String>,
    language: Option<String>,
}

impl TextHints {
    fn options(&self) -> Map<String, Value> {
        let mut options = Map::new();
        put(&mut options, "case_sensitive", self.case_sensitive);
        put(&mut options, "numeric", self.numeric.map(Numeric::wire));
        put(&mut options, "phrase", self.phrase);
        put(&mut options, "calc", self.calc);
        put(&mut options, "instructions", self.instructions.clone());
        put(&mut options, "language", self.language.clone());
        options
    }
}

pub(crate) fn put(options: &mut Map<String, Value>, name: &str, value: Option<impl Into<Value>>) {
    if let Some(value) = value {
        options.insert(name.to_owned(), value.into());
    }
}

fn with_options(mut body: Map<String, Value>, options: Map<String, Value>) -> Value {
    if !options.is_empty() {
        body.insert("options".to_owned(), Value::Object(options));
    }
    Value::Object(body)
}

fn fields<const N: usize>(pairs: [(&str, Value); N]) -> Map<String, Value> {
    pairs
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

macro_rules! text_hint_setters {
    () => {
        /// The answer is case-sensitive.
        pub fn case_sensitive(mut self, value: bool) -> Self {
            self.hints.case_sensitive = Some(value);
            self
        }

        pub fn numeric(mut self, value: Numeric) -> Self {
            self.hints.numeric = Some(value);
            self
        }

        /// The answer may have several words.
        pub fn phrase(mut self, value: bool) -> Self {
            self.hints.phrase = Some(value);
            self
        }

        /// The CAPTCHA is a math expression; the answer is its result.
        pub fn calc(mut self, value: bool) -> Self {
            self.hints.calc = Some(value);
            self
        }

        /// An extra instruction, up to 140 characters.
        pub fn instructions(mut self, value: impl Into<String>) -> Self {
            self.hints.instructions = Some(value.into());
            self
        }

        /// The language of the CAPTCHA, such as `en` or `ru`.
        pub fn language(mut self, value: impl Into<String>) -> Self {
            self.hints.language = Some(value.into());
            self
        }
    };
}

/// Read the text in an image.
#[derive(Debug, Clone)]
pub struct ImageTask {
    image: Image,
    hints: TextHints,
}

impl ImageTask {
    pub fn new(image: Image) -> Self {
        Self {
            image,
            hints: TextHints::default(),
        }
    }

    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self::new(Image::Bytes(bytes.into()))
    }

    /// The file is read when the task is sent.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        Self::new(Image::Path(path.into()))
    }

    pub fn from_base64(text: impl Into<String>) -> Self {
        Self::new(Image::Base64(text.into()))
    }

    text_hint_setters!();
}

/// Answer a question given as text.
#[derive(Debug, Clone)]
pub struct TextTask {
    text: String,
    hints: TextHints,
}

impl TextTask {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            hints: TextHints::default(),
        }
    }

    text_hint_setters!();
}

/// Select the tiles of a grid image that match the instructions.
///
/// The answer lists the tiles, such as `click:1/4/7`, or is `click:none`.
#[derive(Debug, Clone)]
pub struct GridTask {
    image: Image,
    instructions: String,
    rows: Option<u32>,
    cols: Option<u32>,
    language: Option<String>,
}

impl GridTask {
    /// `instructions` is what to select, such as "Select all images with a bus".
    /// Empty or whitespace-only instructions fail the call before any request.
    pub fn new(image: Image, instructions: impl Into<String>) -> Self {
        Self {
            image,
            instructions: instructions.into(),
            rows: None,
            cols: None,
            language: None,
        }
    }

    pub fn from_bytes(bytes: impl Into<Vec<u8>>, instructions: impl Into<String>) -> Self {
        Self::new(Image::Bytes(bytes.into()), instructions)
    }

    /// The file is read when the task is sent.
    pub fn from_path(path: impl Into<PathBuf>, instructions: impl Into<String>) -> Self {
        Self::new(Image::Path(path.into()), instructions)
    }

    pub fn from_base64(text: impl Into<String>, instructions: impl Into<String>) -> Self {
        Self::new(Image::Base64(text.into()), instructions)
    }

    pub fn rows(mut self, value: u32) -> Self {
        self.rows = Some(value);
        self
    }

    pub fn cols(mut self, value: u32) -> Self {
        self.cols = Some(value);
        self
    }

    pub fn language(mut self, value: impl Into<String>) -> Self {
        self.language = Some(value.into());
        self
    }
}

/// The protocol of a [`TaskProxy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyType {
    Http,
    Https,
    Socks4,
    Socks5,
}

impl ProxyType {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks4 => "socks4",
            Self::Socks5 => "socks5",
        }
    }
}

/// Your proxy to solve a task through.
///
/// Not the proxy of your own connection to the API: set that one on the
/// `reqwest::Client` you pass to [`SkipCapBuilder::http_client`](crate::SkipCapBuilder::http_client).
/// `Debug` does not show the login and password.
#[derive(Clone)]
pub struct TaskProxy {
    kind: ProxyType,
    host: String,
    port: u16,
    credentials: Option<(String, String)>,
}

impl fmt::Debug for TaskProxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskProxy")
            .field("kind", &self.kind)
            .field("host", &self.host)
            .field("port", &self.port)
            .field(
                "credentials",
                &self.credentials.as_ref().map(|_| "<hidden>"),
            )
            .finish()
    }
}

impl TaskProxy {
    /// `host` must not be empty or whitespace-only, and `port` is 1 to 65535;
    /// invalid values fail the call before any request (or [`validate`](Self::validate)).
    pub fn new(kind: ProxyType, host: impl Into<String>, port: u16) -> Self {
        Self {
            kind,
            host: host.into(),
            port,
            credentials: None,
        }
    }

    /// The login and password, if the proxy needs them. Both empty count as
    /// none; only one of them empty fails the call before any request.
    pub fn credentials(mut self, login: impl Into<String>, password: impl Into<String>) -> Self {
        self.credentials = Some((login.into(), password.into()));
        self
    }

    /// Checks local proxy fields (`host`, `port`, and `credentials`) before
    /// sending a request.
    pub fn validate(&self) -> Result<()> {
        if self.host.trim().is_empty() {
            return Err(Error::InvalidArgument(
                "task proxy host must not be empty".to_owned(),
            ));
        }
        if self.port == 0 {
            return Err(Error::InvalidArgument(
                "task proxy port must be from 1 to 65535".to_owned(),
            ));
        }
        if let Some((login, password)) = &self.credentials {
            if login.is_empty() != password.is_empty() {
                return Err(Error::InvalidArgument(
                    "task proxy needs both login and password, or neither".to_owned(),
                ));
            }
        }
        Ok(())
    }

    /// Only what is cheap to check here; the API checks the rest.
    fn body(&self) -> Result<Value> {
        self.validate()?;
        let mut proxy = fields([
            ("type", self.kind.as_str().into()),
            ("host", self.host.clone().into()),
            ("port", self.port.into()),
        ]);
        if let Some((login, password)) = &self.credentials {
            if !login.is_empty() {
                proxy.insert("login".to_owned(), login.clone().into());
                proxy.insert("password".to_owned(), password.clone().into());
            }
        }
        Ok(Value::Object(proxy))
    }
}

fn proxy_body(proxy: Option<&TaskProxy>) -> Result<Option<Value>> {
    proxy.map(TaskProxy::body).transpose()
}

pub(crate) fn trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// reCAPTCHA v2, including reCAPTCHA Enterprise checkbox keys.
#[derive(Debug, Clone)]
pub struct RecaptchaV2Task {
    site_key: String,
    page_url: String,
    task_proxy: Option<TaskProxy>,
}

impl RecaptchaV2Task {
    pub fn new(site_key: impl Into<String>, page_url: impl Into<String>) -> Self {
        Self {
            site_key: site_key.into(),
            page_url: page_url.into(),
            task_proxy: None,
        }
    }

    /// Your proxy to solve the task through.
    pub fn task_proxy(mut self, value: TaskProxy) -> Self {
        self.task_proxy = Some(value);
        self
    }
}

/// reCAPTCHA v3, including reCAPTCHA Enterprise score keys.
#[derive(Debug, Clone)]
pub struct RecaptchaV3Task {
    site_key: String,
    page_url: String,
    action: String,
}

impl RecaptchaV3Task {
    /// `action` is the value the page passes to `grecaptcha.execute`.
    pub fn new(
        site_key: impl Into<String>,
        page_url: impl Into<String>,
        action: impl Into<String>,
    ) -> Self {
        Self {
            site_key: site_key.into(),
            page_url: page_url.into(),
            action: action.into(),
        }
    }
}

/// Cloudflare Turnstile: a token for a widget or for a challenge page.
///
/// For a challenge page set [`page_data`](Self::page_data), [`data`](Self::data),
/// [`action`](Self::action) and [`user_agent`](Self::user_agent) from that page.
/// These values are valid once, so a failed challenge task is not sent again.
#[derive(Debug, Clone)]
pub struct TurnstileTask {
    site_key: String,
    page_url: String,
    action: Option<String>,
    data: Option<String>,
    page_data: Option<String>,
    user_agent: Option<String>,
    task_proxy: Option<TaskProxy>,
}

impl TurnstileTask {
    pub fn new(site_key: impl Into<String>, page_url: impl Into<String>) -> Self {
        Self {
            site_key: site_key.into(),
            page_url: page_url.into(),
            action: None,
            data: None,
            page_data: None,
            user_agent: None,
            task_proxy: None,
        }
    }

    pub fn action(mut self, value: impl Into<String>) -> Self {
        self.action = Some(value.into());
        self
    }

    /// The `cData` value of the widget or the challenge page.
    pub fn data(mut self, value: impl Into<String>) -> Self {
        self.data = Some(value.into());
        self
    }

    /// The `chlPageData` value of a challenge page.
    pub fn page_data(mut self, value: impl Into<String>) -> Self {
        self.page_data = Some(value.into());
        self
    }

    /// Optional. Does not change the User-Agent the token is obtained with;
    /// use `solution.user_agent` from the answer if you need a matching one.
    pub fn user_agent(mut self, value: impl Into<String>) -> Self {
        self.user_agent = Some(value.into());
        self
    }

    /// Your proxy to solve the task through.
    pub fn task_proxy(mut self, value: TaskProxy) -> Self {
        self.task_proxy = Some(value);
        self
    }
}

/// AWS WAF: a token for a site protected by AWS WAF.
///
/// For a challenge response pass [`key`](Self::key), [`iv`](Self::iv) and
/// [`context`](Self::context) together; leaving all three empty requests a
/// token for the URL only. [`challenge_script`](Self::challenge_script),
/// [`captcha_script`](Self::captcha_script) and [`user_agent`](Self::user_agent)
/// are optional. Unlike Turnstile, `user_agent` is applied when obtaining the
/// token, and the effective User-Agent is returned in `solution.user_agent`.
/// Challenge parameters (`key`, `iv`, `context`) are valid once, so a failed
/// task that includes them is not sent again automatically.
#[derive(Clone)]
pub struct AwsWafTask {
    website_url: String,
    task_proxy: TaskProxy,
    key: Option<String>,
    iv: Option<String>,
    context: Option<String>,
    challenge_script: Option<String>,
    captcha_script: Option<String>,
    user_agent: Option<String>,
}

impl fmt::Debug for AwsWafTask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AwsWafTask")
            .field("website_url", &self.website_url)
            .field("task_proxy", &self.task_proxy)
            .field("key", &self.key.as_ref().map(|_| "[redacted]"))
            .field("iv", &self.iv.as_ref().map(|_| "[redacted]"))
            .field("context", &self.context.as_ref().map(|_| "[redacted]"))
            .field("challenge_script", &self.challenge_script)
            .field("captcha_script", &self.captcha_script)
            .field("user_agent", &self.user_agent)
            .finish()
    }
}

impl AwsWafTask {
    /// `website_url` must not be empty or whitespace-only. `task_proxy` is
    /// required and validated before any request.
    pub fn new(website_url: impl Into<String>, task_proxy: TaskProxy) -> Self {
        Self {
            website_url: website_url.into(),
            task_proxy,
            key: None,
            iv: None,
            context: None,
            challenge_script: None,
            captcha_script: None,
            user_agent: None,
        }
    }

    pub fn key(mut self, value: impl Into<String>) -> Self {
        self.key = Some(value.into());
        self
    }

    pub fn iv(mut self, value: impl Into<String>) -> Self {
        self.iv = Some(value.into());
        self
    }

    pub fn context(mut self, value: impl Into<String>) -> Self {
        self.context = Some(value.into());
        self
    }

    pub fn challenge_script(mut self, value: impl Into<String>) -> Self {
        self.challenge_script = Some(value.into());
        self
    }

    pub fn captcha_script(mut self, value: impl Into<String>) -> Self {
        self.captcha_script = Some(value.into());
        self
    }

    /// Optional. Applied when obtaining the token; the effective User-Agent
    /// is returned in `solution.user_agent`.
    pub fn user_agent(mut self, value: impl Into<String>) -> Self {
        self.user_agent = Some(value.into());
        self
    }

    pub(crate) fn has_challenge_params(&self) -> bool {
        trimmed(self.key.as_deref()).is_some()
            || trimmed(self.iv.as_deref()).is_some()
            || trimmed(self.context.as_deref()).is_some()
    }
}

/// Optional hCaptcha Enterprise payload. Passing it in [`HCaptchaTask`] enables
/// Enterprise mode; `rqdata` is optional. `Debug` does not show `rqdata`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct HCaptchaEnterprisePayload {
    rqdata: Option<String>,
}

impl fmt::Debug for HCaptchaEnterprisePayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HCaptchaEnterprisePayload")
            .field("rqdata", &self.rqdata.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

impl HCaptchaEnterprisePayload {
    pub fn new() -> Self {
        Self::default()
    }

    /// Optional Enterprise `rqdata` string.
    pub fn rqdata(mut self, value: impl Into<String>) -> Self {
        self.rqdata = Some(value.into());
        self
    }
}

/// hCaptcha: a token for a standard, invisible or Enterprise widget.
///
/// `site_key` (a UUID) and `website_url` must not be empty or whitespace-only.
/// `task_proxy` is optional: without it the token is obtained directly; pass
/// it for a specific IP, which is recommended for Enterprise `rqdata` tasks.
/// `enterprise_payload` enables Enterprise mode. `user_agent` is applied when
/// obtaining the token, and the effective User-Agent is returned in
/// `solution.user_agent`. Hash fragments in `website_url` are ignored by the
/// API.
#[derive(Debug, Clone)]
pub struct HCaptchaTask {
    site_key: String,
    website_url: String,
    task_proxy: Option<TaskProxy>,
    is_invisible: Option<bool>,
    enterprise_payload: Option<HCaptchaEnterprisePayload>,
    domain: Option<String>,
    user_agent: Option<String>,
    fallback_to_actual_ua: Option<bool>,
}

impl HCaptchaTask {
    /// `site_key` (a UUID) and `website_url` must not be empty or
    /// whitespace-only; invalid values fail the call before any request.
    pub fn new(site_key: impl Into<String>, website_url: impl Into<String>) -> Self {
        Self {
            site_key: site_key.into(),
            website_url: website_url.into(),
            task_proxy: None,
            is_invisible: None,
            enterprise_payload: None,
            domain: None,
            user_agent: None,
            fallback_to_actual_ua: None,
        }
    }

    /// Optional. Without a proxy the token is obtained directly; a proxy is
    /// recommended for Enterprise `rqdata` tasks.
    pub fn task_proxy(mut self, value: TaskProxy) -> Self {
        self.task_proxy = Some(value);
        self
    }

    pub fn is_invisible(mut self, value: bool) -> Self {
        self.is_invisible = Some(value);
        self
    }

    /// Passing a payload enables Enterprise mode.
    pub fn enterprise_payload(mut self, value: HCaptchaEnterprisePayload) -> Self {
        self.enterprise_payload = Some(value);
        self
    }

    pub fn domain(mut self, value: impl Into<String>) -> Self {
        self.domain = Some(value.into());
        self
    }

    /// Optional. Applied when obtaining the token; the effective User-Agent is
    /// returned in `solution.user_agent`.
    pub fn user_agent(mut self, value: impl Into<String>) -> Self {
        self.user_agent = Some(value.into());
        self
    }

    /// Whether the effective User-Agent may fall back when a custom
    /// `user_agent` cannot be applied verbatim. Defaults to `true`.
    pub fn fallback_to_actual_ua(mut self, value: bool) -> Self {
        self.fallback_to_actual_ua = Some(value);
        self
    }
}

/// A task of any kind, for [`SkipCap::solve`](crate::SkipCap::solve) and
/// [`SkipCap::submit`](crate::SkipCap::submit).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Task {
    Image(ImageTask),
    Text(TextTask),
    Grid(GridTask),
    RecaptchaV2(RecaptchaV2Task),
    RecaptchaV3(RecaptchaV3Task),
    Turnstile(TurnstileTask),
    AwsWaf(AwsWafTask),
    HCaptcha(HCaptchaTask),
    AkamaiWeb(AkamaiWebTask),
}

impl From<ImageTask> for Task {
    fn from(task: ImageTask) -> Self {
        Self::Image(task)
    }
}

impl From<TextTask> for Task {
    fn from(task: TextTask) -> Self {
        Self::Text(task)
    }
}

impl From<GridTask> for Task {
    fn from(task: GridTask) -> Self {
        Self::Grid(task)
    }
}

impl From<RecaptchaV2Task> for Task {
    fn from(task: RecaptchaV2Task) -> Self {
        Self::RecaptchaV2(task)
    }
}

impl From<RecaptchaV3Task> for Task {
    fn from(task: RecaptchaV3Task) -> Self {
        Self::RecaptchaV3(task)
    }
}

impl From<TurnstileTask> for Task {
    fn from(task: TurnstileTask) -> Self {
        Self::Turnstile(task)
    }
}

impl From<AwsWafTask> for Task {
    fn from(task: AwsWafTask) -> Self {
        Self::AwsWaf(task)
    }
}

impl From<HCaptchaTask> for Task {
    fn from(task: HCaptchaTask) -> Self {
        Self::HCaptcha(task)
    }
}

impl From<AkamaiWebTask> for Task {
    fn from(task: AkamaiWebTask) -> Self {
        Self::AkamaiWeb(task)
    }
}

impl Task {
    /// The wire name of the task kind.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Image(_) => "image",
            Self::Text(_) => "text",
            Self::Grid(_) => "grid",
            Self::RecaptchaV2(_) => "recaptcha_v2",
            Self::RecaptchaV3(_) => "recaptcha_v3",
            Self::Turnstile(_) => "turnstile",
            Self::AwsWaf(_) => "aws_waf",
            Self::HCaptcha(_) => "hcaptcha",
            Self::AkamaiWeb(_) => "akamai_web",
        }
    }

    /// Image, text and grid get the short deadline.
    pub(crate) fn is_quick(&self) -> bool {
        matches!(self, Self::Image(_) | Self::Text(_) | Self::Grid(_))
    }

    /// Challenge parameters are valid for one attempt only.
    pub(crate) fn is_resendable(&self) -> bool {
        match self {
            Self::Turnstile(task) => !task.page_data.as_deref().is_some_and(|v| !v.is_empty()),
            Self::AwsWaf(task) => !task.has_challenge_params(),
            Self::AkamaiWeb(task) => task.is_resendable(),
            _ => true,
        }
    }

    /// The JSON body of `POST /api/solve` and `POST /api/submit`.
    pub(crate) async fn body(&self) -> Result<Value> {
        let kind = self.kind();
        Ok(match self {
            Self::Image(task) => with_options(
                fields([
                    ("type", kind.into()),
                    ("image", task.image.base64().await?.into()),
                ]),
                task.hints.options(),
            ),
            Self::Text(task) => with_options(
                fields([("type", kind.into()), ("text", task.text.clone().into())]),
                task.hints.options(),
            ),
            Self::Grid(task) => {
                if task.instructions.trim().is_empty() {
                    return Err(Error::InvalidArgument(
                        "grid instructions must not be empty".to_owned(),
                    ));
                }
                let mut options = Map::new();
                options.insert("instructions".to_owned(), task.instructions.clone().into());
                put(&mut options, "rows", task.rows);
                put(&mut options, "cols", task.cols);
                put(&mut options, "language", task.language.clone());
                with_options(
                    fields([
                        ("type", kind.into()),
                        ("image", task.image.base64().await?.into()),
                    ]),
                    options,
                )
            }
            Self::RecaptchaV2(task) => {
                let mut options = Map::new();
                put(&mut options, "proxy", proxy_body(task.task_proxy.as_ref())?);
                with_options(
                    fields([
                        ("type", kind.into()),
                        ("site_key", task.site_key.clone().into()),
                        ("page_url", task.page_url.clone().into()),
                    ]),
                    options,
                )
            }
            Self::RecaptchaV3(task) => json!({
                "type": kind,
                "site_key": task.site_key,
                "page_url": task.page_url,
                "options": {"action": task.action},
            }),
            Self::Turnstile(task) => {
                let mut options = Map::new();
                put(&mut options, "action", task.action.clone());
                put(&mut options, "data", task.data.clone());
                put(
                    &mut options,
                    "page_data",
                    task.page_data.clone().filter(|v| !v.is_empty()),
                );
                put(&mut options, "user_agent", task.user_agent.clone());
                put(&mut options, "proxy", proxy_body(task.task_proxy.as_ref())?);
                with_options(
                    fields([
                        ("type", kind.into()),
                        ("site_key", task.site_key.clone().into()),
                        ("page_url", task.page_url.clone().into()),
                    ]),
                    options,
                )
            }
            Self::AwsWaf(task) => {
                let website_url = task.website_url.trim();
                if website_url.is_empty() {
                    return Err(Error::InvalidArgument(
                        "website_url must not be empty".to_owned(),
                    ));
                }
                let key = trimmed(task.key.as_deref());
                let iv = trimmed(task.iv.as_deref());
                let context = trimmed(task.context.as_deref());
                let challenge_count = usize::from(key.is_some())
                    + usize::from(iv.is_some())
                    + usize::from(context.is_some());
                if challenge_count != 0 && challenge_count != 3 {
                    return Err(Error::InvalidArgument(
                        "key, iv and context must all be provided together or all omitted"
                            .to_owned(),
                    ));
                }
                let mut options = Map::new();
                options.insert("proxy".to_owned(), task.task_proxy.body()?);
                put(&mut options, "key", key);
                put(&mut options, "iv", iv);
                put(&mut options, "context", context);
                put(
                    &mut options,
                    "challenge_script",
                    trimmed(task.challenge_script.as_deref()),
                );
                put(
                    &mut options,
                    "captcha_script",
                    trimmed(task.captcha_script.as_deref()),
                );
                put(
                    &mut options,
                    "user_agent",
                    trimmed(task.user_agent.as_deref()),
                );
                with_options(
                    fields([("type", kind.into()), ("website_url", website_url.into())]),
                    options,
                )
            }
            Self::HCaptcha(task) => {
                let site_key = task.site_key.trim();
                if site_key.is_empty() {
                    return Err(Error::InvalidArgument(
                        "site_key must not be empty".to_owned(),
                    ));
                }
                let website_url = task.website_url.trim();
                if website_url.is_empty() {
                    return Err(Error::InvalidArgument(
                        "website_url must not be empty".to_owned(),
                    ));
                }
                let mut options = Map::new();
                put(&mut options, "proxy", proxy_body(task.task_proxy.as_ref())?);
                put(&mut options, "is_invisible", task.is_invisible);
                if let Some(payload) = &task.enterprise_payload {
                    let mut enterprise = Map::new();
                    put(
                        &mut enterprise,
                        "rqdata",
                        trimmed(payload.rqdata.as_deref()),
                    );
                    options.insert("enterprise_payload".to_owned(), Value::Object(enterprise));
                }
                put(&mut options, "domain", trimmed(task.domain.as_deref()));
                put(
                    &mut options,
                    "user_agent",
                    trimmed(task.user_agent.as_deref()),
                );
                put(
                    &mut options,
                    "fallback_to_actual_ua",
                    task.fallback_to_actual_ua,
                );
                with_options(
                    fields([
                        ("type", kind.into()),
                        ("site_key", site_key.into()),
                        ("website_url", website_url.into()),
                    ]),
                    options,
                )
            }
            Self::AkamaiWeb(task) => crate::akamai::encode_akamai_body(task, kind)?,
        })
    }
}
