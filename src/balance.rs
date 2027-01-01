//! The balance of the account.

use reqwest::Method;
use serde_json::{Map, Value};

use crate::client::SkipCap;
use crate::error::Result;
use crate::http::{Request, Retry};

/// The balance of the account in US dollars.
///
/// Sums are decimal strings with four fraction digits, such as `"1.2345"`,
/// exactly as the API sent them: parse them with a decimal type, never a
/// float. An account that a balance does not limit has `limited` false and
/// every other field `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Balance {
    /// False for an account that a balance does not limit; it has no sums.
    pub limited: bool,
    /// The money you paid in.
    pub real: Option<String>,
    /// Bonus money, spent after `real`.
    pub bonus: Option<String>,
    /// The part of `real` set aside for a refund you asked for.
    pub frozen: Option<String>,
    /// What new tasks may cost: a task is created when its price is not above
    /// `available`.
    pub available: Option<String>,
    /// When the bonus that expires first expires, in RFC 3339 (UTC); `None`
    /// without a bonus.
    pub bonus_expires_at: Option<String>,
    /// The unused remainder of the bonus with the nearest expiry
    /// (`bonus_expires_at`); what is not spent by then expires. `None` without
    /// a bonus.
    pub bonus_expiring: Option<String>,
}

/// `^[0-9]+\.[0-9]{4}$`, the format of every sum in the API contract.
fn is_sum(text: &str) -> bool {
    text.split_once('.').is_some_and(|(whole, fraction)| {
        !whole.is_empty()
            && fraction.len() == 4
            && whole
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
    })
}

/// `YYYY-MM-DDThh:mm:ss[.fraction](Z|±hh:mm)`, each field in its range, the same
/// rule in every SDK: no calendar check (2027-02-30 passes). Bytes only, so text
/// that is not ASCII is refused without slicing inside a character.
fn is_rfc3339(text: &str) -> bool {
    let b = text.as_bytes();
    let num = |at: usize, len: usize, max: u32| -> Option<u32> {
        let part = b.get(at..at + len)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let n = part.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0'));
        (n <= max).then_some(n)
    };
    let at = |i: usize, c: u8| b.get(i) == Some(&c);
    let date_time = num(0, 4, 9999).is_some()
        && at(4, b'-')
        && num(5, 2, 12).is_some_and(|m| m >= 1)
        && at(7, b'-')
        && num(8, 2, 31).is_some_and(|d| d >= 1)
        && at(10, b'T')
        && num(11, 2, 23).is_some()
        && at(13, b':')
        && num(14, 2, 59).is_some()
        && at(16, b':')
        && num(17, 2, 59).is_some();
    if !date_time {
        return false;
    }
    let mut i = 19;
    if at(i, b'.') {
        let digits = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return false;
        }
        i += 1 + digits;
    }
    match b.get(i) {
        Some(b'Z') => b.len() == i + 1,
        Some(b'+' | b'-') => {
            b.len() == i + 6
                && num(i + 1, 2, 23).is_some()
                && at(i + 3, b':')
                && num(i + 4, 2, 59).is_some()
        }
        _ => false,
    }
}

/// An answer of `GET /api/balance`; `None` when it is not one.
fn balance_of(body: &Map<String, Value>) -> Option<Balance> {
    // Sums in another currency would be misread as dollars.
    if body.get("currency")?.as_str()? != "USD" {
        return None;
    }
    if !body.get("limited")?.as_bool()? {
        return Some(Balance::default());
    }
    let sum = |name: &str| {
        body.get(name)
            .and_then(Value::as_str)
            .filter(|text| is_sum(text))
            .map(str::to_owned)
    };
    let optional = |name: &str| match body.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(_) => None,
    };
    let bonus_expires_at = optional("bonus_expires_at")?;
    let bonus_expiring = optional("bonus_expiring")?;
    // The expiry and its sum come together, or neither does.
    match (&bonus_expires_at, &bonus_expiring) {
        (None, None) => {}
        (Some(at), Some(sum)) if is_rfc3339(at) && is_sum(sum) => {}
        _ => return None,
    }
    Some(Balance {
        limited: true,
        real: Some(sum("real")?),
        bonus: Some(sum("bonus")?),
        frozen: Some(sum("frozen")?),
        available: Some(sum("available")?),
        bonus_expires_at,
        bonus_expiring,
    })
}

impl SkipCap {
    /// Read the balance of the account. It is free and creates no task.
    ///
    /// When the balance is too low for a task, solving and submitting fail with
    /// [`ApiErrorKind::InsufficientBalance`](crate::ApiErrorKind::InsufficientBalance).
    pub async fn balance(&self) -> Result<Balance> {
        let request = Request {
            method: Method::GET,
            path: "/api/balance",
            query: Vec::new(),
            body: None,
            idempotency_key: None,
            timeout: self.timeouts.request,
            extra_secrets: &[],
        };
        let reply = self
            .transport
            .call(request, Retry::Safe, None, None)
            .await?;
        reply
            .json
            .as_ref()
            .and_then(Value::as_object)
            .and_then(balance_of)
            .ok_or_else(|| reply.unexpected())
    }
}
