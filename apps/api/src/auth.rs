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
}
#[derive(Clone, Deserialize)]
struct Claims {
    sub: String,
    email: String,
}
#[derive(Deserialize)]
struct LiveUser {
    id: String,
}
pub struct Auth {
    pub email: String,
}
impl FromRequestParts<AppContext> for Auth {
    type Rejection = CommonError;
    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &AppContext,
    ) -> Result<Self, Self::Rejection> {
        if parts.headers.get_all(AUTHORIZATION).iter().count() != 1 {
            return Err(CommonError::unauthorized());
        }
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .ok_or_else(CommonError::unauthorized)?
            .to_str()
            .map_err(|_| CommonError::unauthorized())?;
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
        let auth = ctx
            .shared_store
            .get::<Arc<Supabase>>()
            .ok_or_else(CommonError::unavailable)?;
        let header = decode_header(token).map_err(|_| CommonError::unauthorized())?;
        if header.alg != Algorithm::ES256 {
            return Err(CommonError::unauthorized());
        }
        let kid = header.kid.ok_or_else(CommonError::unauthorized)?;
        let keys = auth
            .keys
            .try_get_with((), async {
                auth.client
                    .get(format!("{}/.well-known/jwks.json", auth.issuer))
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
        validation.set_issuer(&[&auth.issuer]);
        validation.set_audience(&["authenticated"]);
        validation.set_required_spec_claims(&["iss", "aud", "exp", "sub"]);
        validation.leeway = 0;
        let claims = decode::<Claims>(token, &key, &validation)
            .map_err(|_| CommonError::unauthorized())?
            .claims;
        let response = auth
            .client
            .get(format!("{}/user", auth.issuer))
            .bearer_auth(token)
            .header("apikey", &auth.publishable_key)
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
        Ok(Self {
            email: claims.email,
        })
    }
}
