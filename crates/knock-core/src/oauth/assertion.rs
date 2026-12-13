//! private_key_jwt client authentication (RFC 7523, OpenID Connect Core 9).

use super::config::OauthConfig;
use jsonwebtoken::{Algorithm, AlgorithmFamily, EncodingKey, Header};
use serde_json::json;

pub const ASSERTION_TYPE: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";

/// Assertions live this long; providers reject long-lived ones.
const LIFETIME: i64 = 60;

fn algorithm(name: &str, pem: &str) -> Result<Algorithm, String> {
    let a = match name.trim().to_ascii_uppercase().as_str() {
        "" => {
            // Pick from the key when not set.
            if pem.contains("BEGIN EC PRIVATE KEY") {
                Algorithm::ES256
            } else {
                Algorithm::RS256
            }
        }
        "RS256" => Algorithm::RS256,
        "RS384" => Algorithm::RS384,
        "RS512" => Algorithm::RS512,
        "PS256" => Algorithm::PS256,
        "PS384" => Algorithm::PS384,
        "PS512" => Algorithm::PS512,
        "ES256" => Algorithm::ES256,
        "ES384" => Algorithm::ES384,
        "EDDSA" => Algorithm::EdDSA,
        other => return Err(format!("algorithm '{other}' is not supported for client assertions; use RS256, PS256, ES256, ES384 or EdDSA")),
    };
    Ok(a)
}

fn load_key(value: &str) -> Result<String, String> {
    let v = value.trim();
    if v.is_empty() {
        return Err("no private key set. Store the PEM as a secret, e.g. {{secret.privateKey}}, or give an absolute path to the key file".into());
    }
    if v.contains("-----BEGIN") {
        return Ok(if !v.contains('\n') && v.contains("\\n") { v.replace("\\n", "\n") } else { v.to_string() });
    }
    let path = if let Some(rest) = v.strip_prefix("~/") {
        std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(rest)).unwrap_or_else(|| v.into())
    } else {
        std::path::PathBuf::from(v)
    };
    if !path.is_absolute() {
        return Err(format!("'{v}' is neither a PEM key nor an absolute path"));
    }
    std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Builds and signs the client assertion for a call to `audience`.
pub fn build(c: &OauthConfig, audience: &str) -> Result<String, String> {
    crate::auth::jwt::ensure_provider();
    let pem = load_key(&c.private_key)?;
    let alg = algorithm(&c.assertion_alg, &pem)?;
    let family = alg.family();
    let key = match family {
        AlgorithmFamily::Rsa => EncodingKey::from_rsa_pem(pem.as_bytes()),
        AlgorithmFamily::Ec => EncodingKey::from_ec_pem(pem.as_bytes()),
        AlgorithmFamily::Ed => EncodingKey::from_ed_pem(pem.as_bytes()),
        AlgorithmFamily::Hmac => unreachable!(),
    }
    .map_err(|e| format!("the private key does not fit {alg:?}: {e}. RSA keys sign RS*/PS*, EC keys ES256/ES384, Ed25519 keys EdDSA"))?;
    let mut header = Header::new(alg);
    if !c.key_id.is_empty() {
        header.kid = Some(c.key_id.clone());
    }
    let now = chrono::Utc::now().timestamp();
    let aud = if c.assertion_audience.is_empty() { audience } else { &c.assertion_audience };
    let claims = json!({
        "iss": c.client_id,
        "sub": c.client_id,
        "aud": aud,
        "jti": uuid::Uuid::new_v4().to_string(),
        "iat": now,
        "exp": now + LIFETIME,
    });
    jsonwebtoken::encode(&header, &claims, &key).map_err(|e| format!("signing the client assertion failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AuthConfig;
    use crate::vars::Resolver;

    const EC_KEY: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg6HqovKj2QBL1y3bM
Ij6crQfoid6mS2bHqz7LBRl+jx+hRANCAAR/NSqNYcp8mhDHU1CkizmNHOBtpFf7
pjt65tbuc6xVlCEMPZUIEJvowEyCrcAyqC0SuYT2fCP6hBNQn8HilxkP
-----END PRIVATE KEY-----";

    fn cfg(fields: serde_json::Value) -> OauthConfig {
        let a: AuthConfig = serde_json::from_value(fields).unwrap();
        OauthConfig::from_auth(&a, &Resolver::default())
    }

    fn claims(jwt: &str) -> (serde_json::Value, serde_json::Value) {
        use base64::Engine;
        let d = |s: &str| serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).unwrap()).unwrap();
        let mut it = jwt.split('.');
        (d(it.next().unwrap()), d(it.next().unwrap()))
    }

    #[test]
    fn signs_with_ec_key() {
        let c = cfg(json!({ "type": "oauth2", "client_id": "app", "client_auth": "private_key_jwt",
            "private_key": EC_KEY, "assertion_alg": "ES256", "key_id": "k1" }));
        let jwt = build(&c, "https://sso.example.com/token").unwrap();
        let (h, p) = claims(&jwt);
        assert_eq!(h["alg"], "ES256");
        assert_eq!(h["kid"], "k1");
        assert_eq!(p["iss"], "app");
        assert_eq!(p["sub"], "app");
        assert_eq!(p["aud"], "https://sso.example.com/token");
        assert_eq!(p["exp"].as_i64().unwrap() - p["iat"].as_i64().unwrap(), LIFETIME);
    }

    #[test]
    fn audience_override() {
        let c = cfg(json!({ "type": "oauth2", "client_id": "app", "client_auth": "private_key_jwt",
            "private_key": EC_KEY, "assertion_alg": "ES256", "assertion_audience": "https://sso.example.com" }));
        let (_, p) = claims(&build(&c, "https://sso.example.com/token").unwrap());
        assert_eq!(p["aud"], "https://sso.example.com");
    }

    #[test]
    fn explains_problems() {
        let c = cfg(json!({ "type": "oauth2", "client_id": "app", "client_auth": "private_key_jwt" }));
        assert!(build(&c, "x").unwrap_err().contains("no private key"));
        let c = cfg(json!({ "type": "oauth2", "client_id": "app", "client_auth": "private_key_jwt",
            "private_key": EC_KEY, "assertion_alg": "RS256" }));
        assert!(build(&c, "x").unwrap_err().contains("does not fit"));
        let c = cfg(json!({ "type": "oauth2", "client_id": "app", "client_auth": "private_key_jwt",
            "private_key": "keys/client.pem" }));
        assert!(build(&c, "x").unwrap_err().contains("absolute path"));
    }
}
