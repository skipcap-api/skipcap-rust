#![doc = include_str!("../README.md")]

mod akamai;
mod balance;
mod client;
mod clock;
pub mod codes;
mod error;
mod flow;
mod http;
mod task;

pub use balance::Balance;
pub use client::{
    Billing, DEFAULT_BASE_URL, SkipCap, SkipCapBuilder, Solution, SolveOptions, SubmitOptions,
    Timeouts, Verdict, WaitOptions,
};
/// The HTTP client crate this one uses, for [`SkipCapBuilder::http_client`].
pub use reqwest;

pub use akamai::{
    AkamaiFamily, AkamaiMaterial, AkamaiScriptUnit, AkamaiSecCptChallenge, AkamaiWebTask,
    AkamaiXhrOverride,
};
pub use error::{AkamaiFailure, ApiError, ApiErrorKind, Error, Result};
pub use task::{
    AwsWafTask, GridTask, HCaptchaEnterprisePayload, HCaptchaTask, Image, ImageTask, Numeric,
    ProxyType, RecaptchaV2Task, RecaptchaV3Task, Task, TaskProxy, TextTask, TurnstileTask,
};

#[cfg(test)]
mod tests;
