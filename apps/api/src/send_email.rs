use axum::{
    body::Bytes,
    http::{HeaderMap, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use loco_rs::prelude::*;
use serde::Deserialize;
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

/// Why the hook refused a request. The message names the failed step only:
/// the secret, headers and payload must never reach the logs.
#[derive(Debug, thiserror::Error)]
enum HookError {
    #[error("email hook settings missing")]
    SettingsMissing,
    #[error(
        "SEND_EMAIL_HOOK_SECRET must be v1,whsec_ followed by base64 encoding of 24 to 64 bytes"
    )]
    SecretFormat(#[source] Option<base64::DecodeError>),
    #[error("webhook header {0} is missing, repeated, empty or not visible ASCII")]
    Header(
        &'static str,
        #[source] Option<axum::http::header::ToStrError>,
    ),
    #[error("webhook timestamp is not a whole number of seconds")]
    Timestamp(#[source] Option<std::num::ParseIntError>),
    #[error("system clock is before the Unix epoch")]
    Clock(#[source] std::time::SystemTimeError),
    #[error("webhook timestamp is outside the five-minute window")]
    Stale,
    #[error("signing key has an invalid length")]
    KeyLength(#[source] hmac::digest::InvalidLength),
    #[error("no webhook signature matches")]
    Signature,
}

fn signing_key(ctx: &AppContext) -> std::result::Result<Vec<u8>, HookError> {
    let settings = ctx
        .config
        .settings
        .as_ref()
        .ok_or(HookError::SettingsMissing)?;
    let secret = settings
        .get("send_email_hook_secret")
        .and_then(serde_json::Value::as_str)
        .ok_or(HookError::SettingsMissing)?;
    let encoded = secret
        .strip_prefix("v1,whsec_")
        .ok_or(HookError::SecretFormat(None))?;
    let key = STANDARD
        .decode(encoded)
        .map_err(|error| HookError::SecretFormat(Some(error)))?;
    if !(24..=64).contains(&key.len()) {
        return Err(HookError::SecretFormat(None));
    }
    Ok(key)
}

/// Check the format of `settings.send_email_hook_secret`, for the start.
pub fn check_secret(ctx: &AppContext) -> Result<()> {
    signing_key(ctx)
        .map(drop)
        .map_err(|error| Error::Message(error.to_string()))
}

fn header<'a>(
    headers: &'a HeaderMap,
    name: &'static str,
) -> std::result::Result<&'a str, HookError> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .ok_or(HookError::Header(name, None))?
        .to_str()
        .map_err(|error| HookError::Header(name, Some(error)))?;
    if values.next().is_some() || value.is_empty() {
        return Err(HookError::Header(name, None));
    }
    Ok(value)
}

fn verify(headers: &HeaderMap, body: &[u8], key: &[u8]) -> std::result::Result<(), HookError> {
    let id = header(headers, "webhook-id")?;
    if id.contains('.') {
        return Err(HookError::Header("webhook-id", None));
    }
    let timestamp = header(headers, "webhook-timestamp")?;
    if !timestamp.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(HookError::Timestamp(None));
    }
    let sent = timestamp
        .parse::<u64>()
        .map_err(|error| HookError::Timestamp(Some(error)))?;
    // This clock only bounds signature freshness; no timestamp is persisted.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(HookError::Clock)?;
    if now.as_secs().abs_diff(sent) > 300 {
        return Err(HookError::Stale);
    }
    let signatures = header(headers, "webhook-signature")?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(HookError::KeyLength)?;
    mac.update(id.as_bytes());
    mac.update(b".");
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    // A malformed or non-matching entry only means that entry does not match;
    // another entry can still carry the current signature.
    let matched = signatures
        .split(' ')
        .filter_map(|entry| entry.strip_prefix("v1,"))
        .filter_map(|signature| match STANDARD.decode(signature) {
            Ok(signature) => Some(signature),
            Err(error) => {
                tracing::debug!(%error, "email hook signature entry is not base64");
                None
            }
        })
        // HMAC's verify_slice compares the digest in constant time.
        .any(|signature| match mac.clone().verify_slice(&signature) {
            Ok(()) => true,
            Err(hmac::digest::MacError) => false,
        });
    if matched {
        Ok(())
    } else {
        Err(HookError::Signature)
    }
}

#[derive(Deserialize)]
struct Payload {
    user: User,
    email_data: EmailData,
}
#[derive(Deserialize)]
struct User {
    email: String,
}
#[derive(Deserialize)]
struct EmailData {
    token_hash: String,
    redirect_to: String,
    email_action_type: String,
}

/// The sender address of the sign-in email, from `settings.mail_from`.
pub fn sender(ctx: &AppContext) -> Result<String> {
    ctx.config
        .settings
        .as_ref()
        .and_then(|settings| settings.get("mail_from"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|sender| !sender.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| Error::Message("settings.mail_from is missing or empty".into()))
}

pub async fn send(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let key = signing_key(&ctx).map_err(Error::wrap)?;
    if verify(&headers, &body, &key).is_err() {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }
    let payload: Payload = match serde_json::from_slice(&body) {
        Ok(payload) => payload,
        Err(_) => return Ok(StatusCode::BAD_REQUEST.into_response()),
    };
    if !matches!(
        payload.email_data.email_action_type.as_str(),
        "signup" | "magiclink"
    ) || payload.email_data.token_hash.is_empty()
    {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    }
    let auth = ctx
        .shared_store
        .get::<std::sync::Arc<crate::auth::Supabase>>()
        .ok_or_else(|| Error::Message("Auth settings missing".into()))?;
    let mut url = reqwest::Url::parse(&format!("{}/verify", auth.issuer)).map_err(Error::wrap)?;
    url.query_pairs_mut()
        .append_pair("token", &payload.email_data.token_hash)
        .append_pair("type", &payload.email_data.email_action_type)
        .append_pair("redirect_to", &payload.email_data.redirect_to);
    let mailer = ctx
        .mailer
        .as_ref()
        .ok_or_else(|| Error::Message("Mailer missing".into()))?;
    let email = loco_rs::mailer::Email {
        from: Some(sender(&ctx)?),
        to: payload.user.email,
        subject: "Sign in".into(),
        text: format!("Sign in: {url}"),
        ..Default::default()
    };
    mailer.mail(&email).await?;
    format::json(serde_json::json!({}))
}
