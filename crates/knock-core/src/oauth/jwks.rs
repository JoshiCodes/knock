//! ID token signature check against the provider's JWKS.

use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
use std::str::FromStr;

/// "valid", "invalid", or why the signature could not be checked.
pub fn verify(jwt: &str, alg: &str, kid: Option<&str>, set: &serde_json::Value) -> String {
    crate::auth::jwt::ensure_provider();
    let Ok(set) = serde_json::from_value::<JwkSet>(set.clone()) else {
        return "not checked (JWKS unreadable)".into();
    };
    let Ok(algorithm) = Algorithm::from_str(alg) else {
        return format!("not checked (algorithm {alg})");
    };
    if matches!(algorithm, Algorithm::HS256 | Algorithm::HS384 | Algorithm::HS512) {
        return "not checked (HMAC-signed, needs the client secret)".into();
    }
    let jwk = match kid {
        Some(k) => set.find(k),
        None => set.keys.first(),
    };
    let Some(jwk) = jwk else {
        return format!("invalid (no key with kid {} in the JWKS)", kid.unwrap_or("?"));
    };
    let Ok(key) = DecodingKey::from_jwk(jwk) else {
        return "not checked (unsupported key type)".into();
    };
    let mut v = Validation::new(algorithm);
    v.validate_exp = false;
    v.validate_aud = false;
    v.validate_nbf = false;
    v.required_spec_claims.clear();
    match decode::<serde_json::Value>(jwt, &key, &v) {
        Ok(_) => "valid".into(),
        Err(e) if matches!(e.kind(), jsonwebtoken::errors::ErrorKind::InvalidSignature) => "invalid".into(),
        Err(e) => format!("not checked ({e})"),
    }
}
