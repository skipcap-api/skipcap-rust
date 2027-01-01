use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value, json};

use crate::task::{put, trimmed};
use crate::{Error, Result};

/// Akamai Web flow family.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AkamaiFamily {
    SensorV2,
    SensorV3,
    Sbsd,
    Interstitial,
    SecCpt,
    Custom(String),
}

impl AkamaiFamily {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::SensorV2 => "sensor_v2",
            Self::SensorV3 => "sensor_v3",
            Self::Sbsd => "sbsd",
            Self::Interstitial => "interstitial",
            Self::SecCpt => "sec_cpt",
            Self::Custom(name) => name.trim(),
        }
    }
}

/// Inline or external script unit executed sequentially for Akamai Web tasks.
#[derive(Clone)]
pub struct AkamaiScriptUnit {
    src: String,
    code: String,
}

impl AkamaiScriptUnit {
    pub fn new(src: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            src: src.into(),
            code: code.into(),
        }
    }
}

impl fmt::Debug for AkamaiScriptUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AkamaiScriptUnit")
            .field("src", &self.src)
            .field("code", &"[redacted]")
            .finish()
    }
}

/// Synthetic XHR/fetch response served while handling an Akamai Web step.
#[derive(Clone)]
pub struct AkamaiXhrOverride {
    url_contains: String,
    status: u16,
    body: String,
    content_type: Option<String>,
}

impl AkamaiXhrOverride {
    pub fn new(url_contains: impl Into<String>, status: u16, body: impl Into<String>) -> Self {
        Self {
            url_contains: url_contains.into(),
            status,
            body: body.into(),
            content_type: None,
        }
    }

    pub fn content_type(mut self, value: impl Into<String>) -> Self {
        self.content_type = Some(value.into());
        self
    }
}

impl fmt::Debug for AkamaiXhrOverride {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AkamaiXhrOverride")
            .field("url_contains", &"[redacted]")
            .field("status", &self.status)
            .field("body", &"[redacted]")
            .field("content_type", &self.content_type)
            .finish()
    }
}

/// Structured `sec_cpt` proof-of-work challenge parameters.
#[derive(Clone)]
pub struct AkamaiSecCptChallenge {
    token: String,
    timestamp: i64,
    nonce: String,
    difficulty: u32,
    count: u8,
    timeout_ms: Option<u32>,
    duration_sec: Option<u32>,
    cpu: Option<bool>,
}

impl AkamaiSecCptChallenge {
    pub fn new(
        token: impl Into<String>,
        timestamp: i64,
        nonce: impl Into<String>,
        difficulty: u32,
        count: u8,
    ) -> Self {
        Self {
            token: token.into(),
            timestamp,
            nonce: nonce.into(),
            difficulty,
            count,
            timeout_ms: None,
            duration_sec: None,
            cpu: None,
        }
    }

    pub fn timeout_ms(mut self, value: u32) -> Self {
        self.timeout_ms = Some(value);
        self
    }

    pub fn duration_sec(mut self, value: u32) -> Self {
        self.duration_sec = Some(value);
        self
    }

    pub fn cpu(mut self, value: bool) -> Self {
        self.cpu = Some(value);
        self
    }
}

impl fmt::Debug for AkamaiSecCptChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AkamaiSecCptChallenge")
            .field("token", &"[redacted]")
            .field("timestamp", &self.timestamp)
            .field("nonce", &"[redacted]")
            .field("difficulty", &self.difficulty)
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

/// Challenge inputs supplied by your client for Akamai Web payload generation.
///
/// Cookie setters (`abck`, `bmsz`, `sbsd_o`, `uuid`) distinguish omitted (`None`)
/// from an explicit empty string (`""`), which signals removal.
#[derive(Clone)]
pub struct AkamaiMaterial {
    family: AkamaiFamily,
    profile: Option<String>,
    script_url: Option<String>,
    client_ip: Option<String>,
    abck: Option<String>,
    bmsz: Option<String>,
    sbsd_o: Option<String>,
    uuid: Option<String>,
    script: Option<String>,
    script_hash: Option<String>,
    context: Option<String>,
    script_units: Option<Vec<AkamaiScriptUnit>>,
    xhr_overrides: Option<Vec<AkamaiXhrOverride>>,
    sec_cpt_challenge: Option<AkamaiSecCptChallenge>,
    sec_cpt_cookie: Option<String>,
    timer_ticks: Option<u32>,
    mouse_rounds: Option<u32>,
    interaction_rounds: Option<u32>,
    capture_aux_xhr: Option<bool>,
    emit_judge_probe: Option<bool>,
}

impl AkamaiMaterial {
    pub fn new(family: AkamaiFamily) -> Self {
        Self {
            family,
            profile: None,
            script_url: None,
            client_ip: None,
            abck: None,
            bmsz: None,
            sbsd_o: None,
            uuid: None,
            script: None,
            script_hash: None,
            context: None,
            script_units: None,
            xhr_overrides: None,
            sec_cpt_challenge: None,
            sec_cpt_cookie: None,
            timer_ticks: None,
            mouse_rounds: None,
            interaction_rounds: None,
            capture_aux_xhr: None,
            emit_judge_probe: None,
        }
    }

    pub fn profile(mut self, value: impl Into<String>) -> Self {
        self.profile = Some(value.into());
        self
    }

    pub fn script_url(mut self, value: impl Into<String>) -> Self {
        self.script_url = Some(value.into());
        self
    }

    pub fn client_ip(mut self, value: impl Into<String>) -> Self {
        self.client_ip = Some(value.into());
        self
    }

    pub fn abck(mut self, value: impl Into<String>) -> Self {
        self.abck = Some(value.into());
        self
    }

    pub fn bmsz(mut self, value: impl Into<String>) -> Self {
        self.bmsz = Some(value.into());
        self
    }

    pub fn sbsd_o(mut self, value: impl Into<String>) -> Self {
        self.sbsd_o = Some(value.into());
        self
    }

    pub fn uuid(mut self, value: impl Into<String>) -> Self {
        self.uuid = Some(value.into());
        self
    }

    pub fn script(mut self, value: impl Into<String>) -> Self {
        self.script = Some(value.into());
        self
    }

    pub fn script_hash(mut self, value: impl Into<String>) -> Self {
        self.script_hash = Some(value.into());
        self
    }

    pub fn context(mut self, value: impl Into<String>) -> Self {
        self.context = Some(value.into());
        self
    }

    pub fn script_units(mut self, value: Vec<AkamaiScriptUnit>) -> Self {
        self.script_units = Some(value);
        self
    }

    pub fn xhr_overrides(mut self, value: Vec<AkamaiXhrOverride>) -> Self {
        self.xhr_overrides = Some(value);
        self
    }

    pub fn sec_cpt_challenge(mut self, value: AkamaiSecCptChallenge) -> Self {
        self.sec_cpt_challenge = Some(value);
        self
    }

    pub fn sec_cpt_cookie(mut self, value: impl Into<String>) -> Self {
        self.sec_cpt_cookie = Some(value.into());
        self
    }

    pub fn timer_ticks(mut self, value: u32) -> Self {
        self.timer_ticks = Some(value);
        self
    }

    pub fn mouse_rounds(mut self, value: u32) -> Self {
        self.mouse_rounds = Some(value);
        self
    }

    pub fn interaction_rounds(mut self, value: u32) -> Self {
        self.interaction_rounds = Some(value);
        self
    }

    pub fn capture_aux_xhr(mut self, value: bool) -> Self {
        self.capture_aux_xhr = Some(value);
        self
    }

    pub fn emit_judge_probe(mut self, value: bool) -> Self {
        self.emit_judge_probe = Some(value);
        self
    }
}

impl fmt::Debug for AkamaiMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AkamaiMaterial")
            .field("family", &self.family)
            .field("profile", &self.profile)
            .field("script_url", &self.script_url)
            .field("client_ip", &self.client_ip)
            .field("abck_set", &self.abck.is_some())
            .field("bmsz_set", &self.bmsz.is_some())
            .field("sbsd_o_set", &self.sbsd_o.is_some())
            .field("uuid_set", &self.uuid.is_some())
            .field("script_set", &self.script.is_some())
            .field("script_hash", &self.script_hash)
            .field("context_set", &self.context.is_some())
            .field(
                "script_units",
                &self.script_units.as_ref().map_or(0, Vec::len),
            )
            .field(
                "xhr_overrides",
                &self.xhr_overrides.as_ref().map_or(0, Vec::len),
            )
            .field("sec_cpt_cookie_set", &self.sec_cpt_cookie.is_some())
            .finish_non_exhaustive()
    }
}

/// Akamai Web payload generation (`sensor_v2`, `sensor_v3`, `sbsd`,
/// `interstitial`, or `sec_cpt`).
///
/// `page_url` is required for non-`sec_cpt` flows. When `material.context` or
/// `material.sec_cpt_challenge` is set, a failed task is not sent again
/// automatically.
#[derive(Clone)]
pub struct AkamaiWebTask {
    page_url: String,
    material: Box<AkamaiMaterial>,
    user_agent: Option<String>,
    accept_language: Option<String>,
    cookies: Option<BTreeMap<String, String>>,
}

impl AkamaiWebTask {
    pub fn new(page_url: impl Into<String>, material: AkamaiMaterial) -> Self {
        Self {
            page_url: page_url.into(),
            material: Box::new(material),
            user_agent: None,
            accept_language: None,
            cookies: None,
        }
    }

    pub fn sec_cpt(material: AkamaiMaterial) -> Self {
        Self::new("", material)
    }

    pub fn user_agent(mut self, value: impl Into<String>) -> Self {
        self.user_agent = Some(value.into());
        self
    }

    pub fn accept_language(mut self, value: impl Into<String>) -> Self {
        self.accept_language = Some(value.into());
        self
    }

    pub fn cookies(mut self, value: BTreeMap<String, String>) -> Self {
        self.cookies = Some(value);
        self
    }

    pub(crate) fn is_resendable(&self) -> bool {
        !self
            .material
            .context
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty())
            && self.material.sec_cpt_challenge.is_none()
    }
}

impl fmt::Debug for AkamaiWebTask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AkamaiWebTask")
            .field("page_url", &self.page_url)
            .field("user_agent", &self.user_agent)
            .field("cookies", &self.cookies.as_ref().map_or(0, |c| c.len()))
            .field("material", &self.material)
            .finish()
    }
}

pub(crate) fn encode_akamai_body(task: &AkamaiWebTask, kind: &str) -> Result<Value> {
    let m = &task.material;
    let family = m.family.as_str();
    if family.is_empty() {
        return Err(Error::InvalidArgument(
            "material.family must not be empty".to_owned(),
        ));
    }
    let page_url = task.page_url.trim();
    if family != "sec_cpt" && page_url.is_empty() {
        return Err(Error::InvalidArgument(
            "page_url must not be empty".to_owned(),
        ));
    }
    let mut mat = Map::new();
    mat.insert("family".to_owned(), family.into());
    put(&mut mat, "profile", trimmed(m.profile.as_deref()));
    put(&mut mat, "script_url", trimmed(m.script_url.as_deref()));
    put(&mut mat, "client_ip", trimmed(m.client_ip.as_deref()));
    if let Some(abck) = &m.abck {
        mat.insert("abck".to_owned(), abck.clone().into());
    }
    if let Some(bmsz) = &m.bmsz {
        mat.insert("bmsz".to_owned(), bmsz.clone().into());
    }
    if let Some(sbsd_o) = &m.sbsd_o {
        mat.insert("sbsd_o".to_owned(), sbsd_o.clone().into());
    }
    if let Some(uuid) = &m.uuid {
        mat.insert("uuid".to_owned(), uuid.clone().into());
    }
    if let Some(script) = &m.script {
        mat.insert("script".to_owned(), script.clone().into());
    }
    put(&mut mat, "script_hash", trimmed(m.script_hash.as_deref()));
    put(&mut mat, "context", trimmed(m.context.as_deref()));
    if let Some(units) = &m.script_units {
        if units.len() > 32 {
            return Err(Error::InvalidArgument(
                "material.script_units allows at most 32 items".to_owned(),
            ));
        }
        if !units.is_empty() {
            let mut encoded_units = Vec::with_capacity(units.len());
            for unit in units {
                let src = unit.src.trim();
                if unit.code.trim().is_empty() {
                    return Err(Error::InvalidArgument(
                        "script_units code must not be empty".to_owned(),
                    ));
                }
                encoded_units.push(json!({"src": src, "code": unit.code}));
            }
            mat.insert("script_units".to_owned(), Value::Array(encoded_units));
        }
    }
    if let Some(overrides) = &m.xhr_overrides {
        if overrides.len() > 32 {
            return Err(Error::InvalidArgument(
                "material.xhr_overrides allows at most 32 items".to_owned(),
            ));
        }
        if !overrides.is_empty() {
            let mut encoded_ov = Vec::with_capacity(overrides.len());
            for ov in overrides {
                let url_contains = ov.url_contains.trim();
                if url_contains.is_empty() {
                    return Err(Error::InvalidArgument(
                        "xhr_overrides url_contains must not be empty".to_owned(),
                    ));
                }
                if !(100..=599).contains(&ov.status) {
                    return Err(Error::InvalidArgument(
                        "xhr_overrides status must be from 100 to 599".to_owned(),
                    ));
                }
                let mut entry = Map::new();
                entry.insert("url_contains".to_owned(), url_contains.into());
                entry.insert("status".to_owned(), ov.status.into());
                entry.insert("body".to_owned(), ov.body.clone().into());
                put(
                    &mut entry,
                    "content_type",
                    trimmed(ov.content_type.as_deref()),
                );
                encoded_ov.push(Value::Object(entry));
            }
            mat.insert("xhr_overrides".to_owned(), Value::Array(encoded_ov));
        }
    }
    if let Some(ch) = &m.sec_cpt_challenge {
        let token = ch.token.trim();
        let nonce = ch.nonce.trim();
        if token.is_empty() || nonce.is_empty() {
            return Err(Error::InvalidArgument(
                "sec_cpt_challenge token and nonce must not be empty".to_owned(),
            ));
        }
        if ch.timestamp < 1
            || !(1..=50_000).contains(&ch.difficulty)
            || !(1..=4).contains(&ch.count)
            || ch.timeout_ms.is_some_and(|v| v > 5000)
            || ch.duration_sec.is_some_and(|v| v > 30)
        {
            return Err(Error::InvalidArgument(
                "sec_cpt_challenge parameters are out of range".to_owned(),
            ));
        }
        let mut encoded_ch = Map::new();
        encoded_ch.insert("token".to_owned(), token.into());
        encoded_ch.insert("timestamp".to_owned(), ch.timestamp.into());
        encoded_ch.insert("nonce".to_owned(), nonce.into());
        encoded_ch.insert("difficulty".to_owned(), ch.difficulty.into());
        encoded_ch.insert("count".to_owned(), ch.count.into());
        put(&mut encoded_ch, "timeout_ms", ch.timeout_ms);
        put(&mut encoded_ch, "duration_sec", ch.duration_sec);
        put(&mut encoded_ch, "cpu", ch.cpu);
        mat.insert("sec_cpt_challenge".to_owned(), Value::Object(encoded_ch));
    }
    let sec_cpt_cookie = trimmed(m.sec_cpt_cookie.as_deref());
    if family == "sec_cpt" && (m.sec_cpt_challenge.is_none() || sec_cpt_cookie.is_none()) {
        return Err(Error::InvalidArgument(
            "sec_cpt requires sec_cpt_challenge and sec_cpt_cookie".to_owned(),
        ));
    }
    put(&mut mat, "sec_cpt_cookie", sec_cpt_cookie);
    put(&mut mat, "timer_ticks", m.timer_ticks);
    put(&mut mat, "mouse_rounds", m.mouse_rounds);
    put(&mut mat, "interaction_rounds", m.interaction_rounds);
    put(&mut mat, "capture_aux_xhr", m.capture_aux_xhr);
    put(&mut mat, "emit_judge_probe", m.emit_judge_probe);

    let mut root = Map::new();
    root.insert("type".to_owned(), kind.into());
    if !page_url.is_empty() {
        root.insert("page_url".to_owned(), page_url.into());
    }
    put(&mut root, "user_agent", trimmed(task.user_agent.as_deref()));
    put(
        &mut root,
        "accept_language",
        trimmed(task.accept_language.as_deref()),
    );
    if let Some(cookies) = &task.cookies {
        let mut clean = Map::new();
        for (k, v) in cookies {
            let key = k.trim();
            if !key.is_empty() {
                clean.insert(key.to_owned(), v.clone().into());
            }
        }
        if !clean.is_empty() {
            root.insert("cookies".to_owned(), Value::Object(clean));
        }
    }
    root.insert("material".to_owned(), Value::Object(mat));
    Ok(Value::Object(root))
}
