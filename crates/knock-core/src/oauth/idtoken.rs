//! ID token checks (OIDC Core 3.1.3.7): iss, aud, azp, exp, iat, nonce,
//! at_hash, and the signature against the provider's JWKS.

use base64::Engine;
use serde_json::{Map, Value};

pub fn decode_part(part: &str) -> Option<Value> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(part.trim_end_matches('='))
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn claims(jwt: &str) -> Option<Map<String, Value>> {
    let mut parts = jwt.split('.');
    let _header = parts.next()?;
    match decode_part(parts.next()?)? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

pub fn header(jwt: &str) -> Option<Map<String, Value>> {
    match decode_part(jwt.split('.').next()?)? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

#[derive(Debug, Default, serde::Serialize)]
pub struct Report {
    pub checks: Vec<String>,
    pub errors: Vec<String>,
    /// "valid", "invalid", or why it was not checked.
    pub signature: String,
}

pub fn validate(
    jwt: &str,
    issuer: &str,
    client_id: &str,
    nonce: Option<&str>,
    access_token: Option<&str>,
    skew: i64,
    jwks: Option<&Value>,
) -> Report {
    let mut r = Report::default();
    let (Some(h), Some(c)) = (header(jwt), claims(jwt)) else {
        r.errors.push("not a readable JWT".into());
        r.signature = "not checked".into();
        return r;
    };
    let now = chrono::Utc::now().timestamp() + skew;

    let iss = c.get("iss").and_then(|v| v.as_str()).unwrap_or("");
    if issuer.is_empty() {
        r.checks.push("iss not compared (no issuer configured)".into());
    } else if iss.trim_end_matches('/') == issuer.trim_end_matches('/') {
        r.checks.push("iss ok".into());
    } else {
        r.errors.push(format!("iss is \"{iss}\", expected \"{issuer}\""));
    }

    let aud: Vec<String> = match c.get("aud") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => vec![],
    };
    if aud.iter().any(|a| a == client_id) {
        r.checks.push("aud ok".into());
    } else {
        r.errors.push(format!("aud {:?} does not contain the client id \"{client_id}\"", aud));
    }
    if aud.len() > 1 {
        match c.get("azp").and_then(|v| v.as_str()) {
            Some(azp) if azp == client_id => r.checks.push("azp ok".into()),
            Some(azp) => r.errors.push(format!("azp is \"{azp}\", expected \"{client_id}\"")),
            None => r.checks.push("azp missing (allowed)".into()),
        }
    }

    match c.get("exp").and_then(|v| v.as_i64()) {
        Some(exp) if exp > now - 30 => r.checks.push("not expired".into()),
        Some(exp) => r.errors.push(format!("expired {} s ago", now - exp)),
        None => r.errors.push("exp is missing".into()),
    }
    if let Some(iat) = c.get("iat").and_then(|v| v.as_i64()) {
        if iat > now + 60 {
            r.errors.push(format!("iat is {} s in the future; check the clocks", iat - now));
        }
    }

    match (nonce, c.get("nonce").and_then(|v| v.as_str())) {
        (Some(want), Some(got)) if want == got => r.checks.push("nonce ok".into()),
        (Some(_), Some(_)) => r.errors.push("nonce does not match the login request".into()),
        (Some(_), None) => r.errors.push("nonce missing".into()),
        (None, _) => {}
    }

    let alg = h.get("alg").and_then(|v| v.as_str()).unwrap_or("");
    if let (Some(at), Some(want)) = (access_token, c.get("at_hash").and_then(|v| v.as_str())) {
        use sha2::Digest;
        let digest: Vec<u8> = match &alg[alg.len().saturating_sub(3)..] {
            "384" => sha2::Sha384::digest(at.as_bytes()).to_vec(),
            "512" => sha2::Sha512::digest(at.as_bytes()).to_vec(),
            _ => sha2::Sha256::digest(at.as_bytes()).to_vec(),
        };
        let got = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&digest[..digest.len() / 2]);
        if got == want {
            r.checks.push("at_hash ok".into());
        } else {
            r.errors.push("at_hash does not match the access token".into());
        }
    }

    r.signature = match jwks {
        None => "not checked (no JWKS)".into(),
        Some(set) => super::jwks::verify(jwt, alg, h.get("kid").and_then(|v| v.as_str()), set),
    };
    if r.signature.starts_with("invalid") {
        r.errors.push("signature does not verify against the provider's JWKS".into());
    } else if r.signature == "valid" {
        r.checks.push("signature ok".into());
    }
    r
}
