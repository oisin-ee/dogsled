use crate::reply::CommonError;
use axum::{
    extract::FromRequestParts,
    http::{header::AUTHORIZATION, request::Parts},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use loco_rs::app::AppContext;
use serde::Deserialize;
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
pub struct Supabase {
    pub issuer: String,
    pub publishable_key: String,
    pub client: reqwest::Client,
    keys: moka::future::Cache<(), JwkSet>,
}
impl Supabase {
    pub fn new(url: String, publishable_key: String) -> Result<Self, reqwest::Error> {
        Ok(Self {
            issuer: format!("{}/auth/v1", url.trim_end_matches('/')),
            publishable_key,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()?,
            keys: moka::future::Cache::builder()
                .max_capacity(1)
                .time_to_live(Duration::from_secs(60))
                .build(),
        })
    }

    /// Check one session token: ES256, a known key, the issuer, the audience
    /// and the expiry with zero leeway, then the live user of the token.
    /// A token that fails is unauthorized; an unreachable Auth is unavailable.
    pub async fn verify(&self, token: &str) -> Result<Verified, CommonError> {
        let header = decode_header(token).map_err(|_| CommonError::unauthorized())?;
        if header.alg != Algorithm::ES256 {
            return Err(CommonError::unauthorized());
        }
        let kid = header.kid.ok_or_else(CommonError::unauthorized)?;
        let keys = self
            .keys
            .try_get_with((), async {
                self.client
                    .get(format!("{}/.well-known/jwks.json", self.issuer))
                    .send()
                    .await?
                    .error_for_status()?
                    .json::<JwkSet>()
                    .await
            })
            .await
            .map_err(|_| CommonError::unavailable())?;
        let jwk = keys.find(&kid).ok_or_else(CommonError::unauthorized)?;
        let key = DecodingKey::from_jwk(jwk).map_err(|_| CommonError::unavailable())?;
        let mut validation = Validation::new(Algorithm::ES256);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&["authenticated"]);
        validation.set_required_spec_claims(&["iss", "aud", "exp", "sub"]);
        validation.leeway = 0;
        let claims = decode::<Verified>(token, &key, &validation)
            .map_err(|_| CommonError::unauthorized())?
            .claims;
        let response = self
            .client
            .get(format!("{}/user", self.issuer))
            .bearer_auth(token)
            .header("apikey", &self.publishable_key)
            .send()
            .await
            .map_err(|_| CommonError::unavailable())?;
        if response.status().is_client_error() {
            return Err(CommonError::unauthorized());
        }
        let user = response
            .error_for_status()
            .map_err(|_| CommonError::unavailable())?
            .json::<LiveUser>()
            .await
            .map_err(|_| CommonError::unavailable())?;
        if user.id != claims.sub {
            return Err(CommonError::unauthorized());
        }
        Ok(claims)
    }
}

/// The identity of a verified session token.
#[derive(Clone, Debug, Deserialize)]
pub struct Verified {
    pub sub: String,
    pub email: String,
    /// Unix seconds.
    pub exp: u64,
}

#[derive(Deserialize)]
struct LiveUser {
    id: String,
}

/// A signed-in owner: a verified session whose email is in `settings.gateway.owners`.
pub struct Owner(pub Verified);

impl Owner {
    /// Verify a token, then require an owner's email.
    pub async fn admit(ctx: &AppContext, token: &str) -> Result<Self, CommonError> {
        let auth = ctx
            .shared_store
            .get::<Arc<Supabase>>()
            .ok_or_else(CommonError::unavailable)?;
        let gateway = ctx
            .shared_store
            .get::<Arc<crate::gateway::Gateway>>()
            .ok_or_else(CommonError::unavailable)?;
        let verified = auth.verify(token).await?;
        if !gateway.is_owner(&verified.email) {
            return Err(CommonError::forbidden());
        }
        Ok(Self(verified))
    }
}

impl FromRequestParts<AppContext> for Owner {
    type Rejection = CommonError;
    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &AppContext,
    ) -> Result<Self, Self::Rejection> {
        Self::admit(ctx, bearer(parts)?).await
    }
}

/// Exactly one well-formed `Authorization: Bearer <token>` header.
fn bearer(parts: &Parts) -> Result<&str, CommonError> {
    let mut values = parts.headers.get_all(AUTHORIZATION).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return Err(CommonError::unauthorized());
    };
    let header = value.to_str().map_err(|_| CommonError::unauthorized())?;
    let mut fields = header.split_whitespace();
    if !fields
        .next()
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("Bearer"))
    {
        return Err(CommonError::unauthorized());
    }
    let token = fields.next().ok_or_else(CommonError::unauthorized)?;
    if fields.next().is_some() {
        return Err(CommonError::unauthorized());
    }
    Ok(token)
}
